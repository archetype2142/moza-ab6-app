//! Force through the base's standard USB PID reports (the path DirectInput games use). Ported from
//! Sources/Device/ForceFeedback.swift and reconciled with windows/src/ffb.rs. Report layouts are the AB6's own
//! descriptor's (docs/moza-protocol.md); every report goes out through [`crate::gate`].
//!
//! Measured on the AB6 (2026-12-19): a polar constant force moves roll only, and its angle is where the force comes
//! from (90° pushes the stick left); a constant force enabled on the Y axis alone moves pitch, positive pushing
//! forward. So Trim streams three endless constant effects: roll-left (polar 9000), roll-right (polar 27000), and
//! pitch (Y only, signed).
//!
//! Safety:
//! - [`Ffb::stop_all`] is always one call away and runs on drop.
//! - Device Control 0x02 (actuators off) is never sent (the gate refuses it anyway): it takes the base's own
//!   centring spring with it.
//! - Crash release, from Trim for Windows: the stream effects run 3 s at a time and are restarted every second
//!   while Trim streams, instead of "infinite". If Trim dies or hangs mid-push, the base lets go within 3 s.
//! - Once per launch, the first `enable` sends a PID Device Reset: leftover effects from earlier runs pinned the
//!   stick forward on 2026-12-20.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::device::HidDevice;
use crate::gate;
use crate::safety::pid;

/// Each stream effect's duration: how long the base keeps pushing if Trim stops talking.
pub const EFFECT_MS: u16 = 3000;
/// The longest test push: `pulse` caps its length here, whatever the caller asks.
pub const MAX_PULSE_MS: u16 = 1000;
/// How often the stream effects are restarted while streaming.
pub const REFRESH: Duration = Duration::from_millis(1000);
/// After the base refuses effects twice running, wait this long before asking again.
pub const RETRY_AFTER: Duration = Duration::from_secs(3);
/// The base needs a moment after a Device Reset.
pub const RESET_SETTLE: Duration = Duration::from_millis(150);
/// Polar directions: where the force comes from.
pub const DIR_PUSH_LEFT: u16 = 9000;
pub const DIR_PUSH_RIGHT: u16 = 27000;
/// Set Effect's axes byte: bit 0 X, bit 1 Y, bit 2 use the polar direction.
pub const AXES_POLAR: u8 = 0b111;
pub const AXES_Y: u8 = 0b010;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamBlocks {
    pub left: u8,
    pub right: u8,
    pub pitch: u8,
}

/// What the force layer is doing, for the force log and the Fly page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FfbStatus {
    pub enabled: bool,
    pub streaming: bool,
    pub handed_over: bool,
    pub blocks: Option<StreamBlocks>,
    /// The last magnitudes sent: left, right, pitch.
    pub sent: [i32; 3],
    pub sends: u64,
    pub failures: u64,
    pub error: Option<String>,
}

struct Inner {
    enabled: bool,
    /// The once-per-launch Device Reset has been sent.
    wiped: bool,
    /// Another program (DCS) drives the base: Trim sends nothing until `take_back`.
    handed_over: bool,
    strength: f64,
    blocks: Option<StreamBlocks>,
    running: bool,
    started: Instant,
    sent: [i32; 3],
    retry_at: Instant,
    roll_pulse: Option<u8>,
    pitch_pulse: Option<u8>,
    sends: u64,
    failures: u64,
    last_error: Option<String>,
}

pub struct Ffb {
    hid: Option<Arc<dyn HidDevice>>,
    inner: Mutex<Inner>,
    settle: Duration,
}

fn i16le(v: i32) -> [u8; 2] {
    (v.clamp(-32768, 32767) as i16).to_le_bytes()
}

/// −1…1 to a PID magnitude.
fn mag(f: f64) -> i32 {
    (f.clamp(-1.0, 1.0) * 32767.0) as i32
}

impl Ffb {
    /// `hid` None: a base opened without HID (the probe); every call does nothing.
    pub fn new(hid: Option<Arc<dyn HidDevice>>) -> Ffb {
        let now = Instant::now();
        Ffb {
            hid,
            inner: Mutex::new(Inner {
                enabled: false,
                wiped: false,
                handed_over: false,
                strength: 0.35,
                blocks: None,
                running: false,
                started: now,
                sent: [0; 3],
                retry_at: now,
                roll_pulse: None,
                pitch_pulse: None,
                sends: 0,
                failures: 0,
                last_error: None,
            }),
            settle: RESET_SETTLE,
        }
    }

    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn with_settle(mut self, d: Duration) -> Ffb {
        self.settle = d;
        self
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, i: &mut Inner, r: &[u8]) -> bool {
        let Some(hid) = &self.hid else { return false };
        match gate::pid_output(hid.as_ref(), r) {
            Ok(()) => true,
            Err(e) => {
                i.last_error = Some(format!("Report 0x{:02X}: {e}", r[0]));
                false
            }
        }
    }

    fn stream_send(&self, i: &mut Inner, r: &[u8]) {
        i.sends += 1;
        if !self.send(i, r) {
            i.failures += 1;
        }
    }

    /// Starts Trim's effect channel. Never turns the motors off and never touches the base's own feel.
    pub fn enable(&self, strength: f64) {
        let mut i = self.lock();
        if i.handed_over || self.hid.is_none() {
            return;
        }
        if !i.enabled {
            if !i.wiped {
                self.reset_effects(&mut i);
                i.wiped = true;
            }
            self.send(&mut i, &[pid::DEVICE_CONTROL, pid::DC_STOP_ALL]); // anything a game left running
            self.send(&mut i, &[pid::DEVICE_CONTROL, pid::DC_ENABLE_ACTUATORS]); // on at power-up anyway
            self.send(&mut i, &[pid::DEVICE_GAIN, 255]);
            i.enabled = true;
        }
        i.strength = strength.clamp(0.0, 1.0);
    }

    pub fn enabled(&self) -> bool {
        self.lock().enabled
    }

    /// Every effect stops at once and the stream magnitudes go to zero. The motors stay powered, so the base keeps
    /// its own centring. Safe from any thread, any number of times.
    pub fn stop_all(&self) {
        let mut i = self.lock();
        if self.hid.is_none() {
            return;
        }
        self.send(&mut i, &[pid::DEVICE_CONTROL, pid::DC_STOP_ALL]);
        if let Some(b) = i.blocks {
            for blk in [b.left, b.right, b.pitch] {
                self.send(&mut i, &[pid::SET_CONSTANT, blk, 0, 0]);
            }
        }
        i.enabled = false;
        i.running = false; // the blocks stay allocated; the next stream restarts them
        i.sent = [0; 3];
    }

    /// The continuous force. `roll_pitch`: x + pushes right, y + pushes back (towards the pilot), each −1…1 before
    /// `strength`. `hold` is added after strength, in the base's own torque units (the trim hold).
    pub fn stream(&self, roll_pitch: [f64; 2], hold: [f64; 2], strength: f64) {
        self.stream_at(roll_pitch, hold, strength, Instant::now());
    }

    pub(crate) fn stream_at(&self, roll_pitch: [f64; 2], hold: [f64; 2], strength: f64, now: Instant) {
        let mut i = self.lock();
        if !i.enabled || i.handed_over || self.hid.is_none() {
            return;
        }
        i.strength = strength.clamp(0.0, 1.0);
        let b = match i.blocks {
            Some(b) => b,
            None => match self.make_stream(&mut i, now) {
                Some(b) => b,
                None => return,
            },
        };
        let fx = roll_pitch[0].clamp(-1.0, 1.0) * i.strength + hold[0];
        let fy = roll_pitch[1].clamp(-1.0, 1.0) * i.strength + hold[1];
        let l = if fx < 0.0 { mag(-fx) } else { 0 };
        let r = if fx > 0.0 { mag(fx) } else { 0 };
        let p = -mag(fy); // + magnitude pushes forward
        if !i.running || now.saturating_duration_since(i.started) >= REFRESH {
            // restart with the new magnitudes in one go
            i.sent = [l, r, p];
            self.restart_stream(&mut i, b, now);
            return;
        }
        let new = [l, r, p];
        for (k, blk) in [b.left, b.right, b.pitch].into_iter().enumerate() {
            if new[k] != i.sent[k] {
                let m = i16le(new[k]);
                self.stream_send(&mut i, &[pid::SET_CONSTANT, blk, m[0], m[1]]);
            }
        }
        i.sent = new;
    }

    /// Zero and stop the continuous forces (they start again on the next `stream`). Keeps the blocks: freeing and
    /// re-making them can run the base's pool dry.
    pub fn end_stream(&self) {
        let mut i = self.lock();
        let Some(b) = i.blocks else { return };
        for blk in [b.left, b.right, b.pitch] {
            self.send(&mut i, &[pid::SET_CONSTANT, blk, 0, 0]);
            self.send(&mut i, &[pid::EFFECT_OP, blk, 3, 0]);
        }
        i.sent = [0; 3];
        i.running = false;
    }

    /// A short push, −1…1 per axis (x + right, y + back), scaled by the current strength, 1 to
    /// [`MAX_PULSE_MS`] ms long. The Force page's test push.
    pub fn pulse(&self, x: f64, y: f64, ms: u16) {
        let ms = ms.clamp(1, MAX_PULSE_MS);
        let mut i = self.lock();
        if !i.enabled || i.handed_over || self.hid.is_none() {
            return;
        }
        let s = i.strength;
        if x.abs() > 0.001 {
            let Some(b) = i.roll_pulse.or_else(|| self.create(&mut i)) else { return };
            i.roll_pulse = Some(b);
            self.set_effect(&mut i, b, ms, if x < 0.0 { DIR_PUSH_LEFT } else { DIR_PUSH_RIGHT }, AXES_POLAR);
            let m = i16le(mag(x.abs().min(1.0) * s));
            self.send(&mut i, &[pid::SET_CONSTANT, b, m[0], m[1]]);
            self.send(&mut i, &[pid::EFFECT_OP, b, 1, 1]);
        }
        if y.abs() > 0.001 {
            let Some(b) = i.pitch_pulse.or_else(|| self.create(&mut i)) else { return };
            i.pitch_pulse = Some(b);
            self.set_effect(&mut i, b, ms, 0, AXES_Y);
            let m = i16le(mag(-y.clamp(-1.0, 1.0) * s));
            self.send(&mut i, &[pid::SET_CONSTANT, b, m[0], m[1]]);
            self.send(&mut i, &[pid::EFFECT_OP, b, 1, 1]);
        }
    }

    /// A game (DCS) drives the base through DirectInput: stop and free only Trim's own effects, then send nothing
    /// until `take_back`. Never a Device Reset or Stop All here: either would cut the game's own force.
    pub fn hand_over(&self) {
        let mut i = self.lock();
        if i.handed_over {
            return;
        }
        if let Some(b) = i.blocks.take() {
            for blk in [b.left, b.right, b.pitch] {
                self.send(&mut i, &[pid::SET_CONSTANT, blk, 0, 0]);
                self.send(&mut i, &[pid::EFFECT_OP, blk, 3, 0]);
                self.send(&mut i, &[pid::BLOCK_FREE, blk]);
            }
        }
        for blk in [i.roll_pulse.take(), i.pitch_pulse.take()].into_iter().flatten() {
            self.send(&mut i, &[pid::EFFECT_OP, blk, 3, 0]);
            self.send(&mut i, &[pid::BLOCK_FREE, blk]);
        }
        i.enabled = false;
        i.running = false;
        i.sent = [0; 3];
        i.handed_over = true;
    }

    /// The game is gone. It may have left effects behind, so the next `enable` clears the base's effects once.
    pub fn take_back(&self) {
        let mut i = self.lock();
        if i.handed_over {
            i.handed_over = false;
            i.wiped = false;
        }
    }

    /// The base was unplugged: its effects went with it; the next `enable` resets once more.
    pub fn forget(&self) {
        let mut i = self.lock();
        i.blocks = None;
        i.roll_pulse = None;
        i.pitch_pulse = None;
        i.running = false;
        i.enabled = false;
        i.wiped = false;
        i.sent = [0; 3];
    }

    pub fn status(&self) -> FfbStatus {
        let i = self.lock();
        FfbStatus {
            enabled: i.enabled,
            streaming: i.running,
            handed_over: i.handed_over,
            blocks: i.blocks,
            sent: i.sent,
            sends: i.sends,
            failures: i.failures,
            error: i.last_error.clone(),
        }
    }

    /// Makes the three stream effects. If the base refuses (its pool full of leftovers, or still busy after a
    /// reset), frees what it got, resets the base's effects and tries once more; failing that, waits 3 s before
    /// asking again rather than ~100 times a second (a whole flight went by with no force on 2026-12-20).
    fn make_stream(&self, i: &mut Inner, now: Instant) -> Option<StreamBlocks> {
        if now < i.retry_at {
            return None;
        }
        if let Some(b) = self.try_make(i) {
            return Some(b);
        }
        self.reset_effects(i);
        if let Some(b) = self.try_make(i) {
            i.last_error = None;
            return Some(b);
        }
        i.retry_at = now + RETRY_AFTER;
        None
    }

    fn try_make(&self, i: &mut Inner) -> Option<StreamBlocks> {
        let mut made = Vec::with_capacity(3);
        for _ in 0..3 {
            match self.create(i) {
                Some(b) => made.push(b),
                None => {
                    for m in made {
                        self.send(i, &[pid::BLOCK_FREE, m]); // don't leave half a set allocated
                    }
                    return None;
                }
            }
        }
        let b = StreamBlocks { left: made[0], right: made[1], pitch: made[2] };
        i.blocks = Some(b);
        i.running = false;
        Some(b)
    }

    /// HID PID Device Reset: frees every effect the base holds, then actuators on at full device gain.
    fn reset_effects(&self, i: &mut Inner) {
        self.send(i, &[pid::DEVICE_CONTROL, pid::DC_RESET]);
        std::thread::sleep(self.settle);
        i.blocks = None;
        i.roll_pulse = None;
        i.pitch_pulse = None;
        i.running = false;
        i.sent = [0; 3];
        self.send(i, &[pid::DEVICE_CONTROL, pid::DC_STOP_ALL]);
        self.send(i, &[pid::DEVICE_CONTROL, pid::DC_ENABLE_ACTUATORS]);
        self.send(i, &[pid::DEVICE_GAIN, 255]);
    }

    fn restart_stream(&self, i: &mut Inner, b: StreamBlocks, now: Instant) {
        self.set_effect(i, b.left, EFFECT_MS, DIR_PUSH_LEFT, AXES_POLAR);
        self.set_effect(i, b.right, EFFECT_MS, DIR_PUSH_RIGHT, AXES_POLAR);
        self.set_effect(i, b.pitch, EFFECT_MS, 0, AXES_Y);
        for blk in [b.left, b.right, b.pitch] {
            self.stream_send(i, &[pid::EFFECT_OP, blk, 1, 1]);
        }
        // magnitudes survive a restart only if re-sent
        let sent = i.sent;
        for (k, blk) in [b.left, b.right, b.pitch].into_iter().enumerate() {
            let m = i16le(sent[k]);
            self.stream_send(i, &[pid::SET_CONSTANT, blk, m[0], m[1]]);
        }
        i.running = true;
        i.started = now;
    }

    /// Feature 0x21 asks for a new constant effect; feature 0x22 (Block Load) answers with its block index and
    /// status 1 = success.
    fn create(&self, i: &mut Inner) -> Option<u8> {
        let hid = self.hid.as_ref()?;
        if let Err(e) = gate::pid_feature(hid.as_ref(), &[pid::CREATE_EFFECT, pid::ET_CONSTANT, 0, 0]) {
            i.last_error = Some(format!("The base didn't accept a new effect: {e}"));
            return None;
        }
        let mut buf = [0u8; 64];
        buf[0] = pid::BLOCK_LOAD;
        match hid.get_feature(&mut buf) {
            Ok(n) if n >= 3 && buf[2] == 1 && (1..=pid::MAX_BLOCK).contains(&buf[1]) => Some(buf[1]),
            other => {
                i.last_error = Some(format!("The base refused a new effect (Block Load {:?}).", other.map(|n| buf[..n.min(5)].to_vec())));
                None
            }
        }
    }

    fn set_effect(&self, i: &mut Inner, b: u8, duration_ms: u16, direction: u16, axes: u8) {
        let mut r = Vec::with_capacity(pid::SET_EFFECT_LEN);
        r.extend([pid::SET_EFFECT, b, pid::ET_CONSTANT]);
        r.extend(duration_ms.to_le_bytes()); // 0xFFFF would be infinite
        r.extend(0u16.to_le_bytes()); // trigger repeat interval
        r.extend(0u16.to_le_bytes()); // sample period (device default)
        r.extend(0u16.to_le_bytes()); // start delay
        r.push(255); // effect gain (Trim's strength scales the magnitudes)
        r.push(0xFF); // trigger button: none
        r.push(axes);
        r.extend(direction.to_le_bytes());
        r.extend(0u16.to_le_bytes());
        r.extend(0u16.to_le_bytes()); // type-specific block offsets
        r.extend(0u16.to_le_bytes());
        debug_assert_eq!(r.len(), pid::SET_EFFECT_LEN);
        self.stream_send(i, &r);
    }
}

impl Drop for Ffb {
    fn drop(&mut self) {
        let enabled = self.lock().enabled;
        if enabled {
            self.stop_all();
        }
    }
}
