//! Force feedback through the base's standard USB PID reports. A port of the Mac app's
//! Sources/Device/ForceFeedback.swift; report layouts come from the AB6's own HID descriptor:
//!   0x11 Set Effect · 0x15 Set Constant Force · 0x1A Effect Operation · 0x1B Block Free
//!   0x1C Device Control · 0x1D Device Gain · feature 0x21 Create New Effect · feature 0x22 Block Load
//!
//! Safety, as on the Mac:
//! - `stop_all` is always one call away: the Ctrl+. hotkey, the Stop button, quitting and panics all call it.
//! - Device Control 0x02 (actuators off) is never sent: on this base it takes its own centring spring with it.
//! - Every push is capped and ramped by the caller (force.rs); this layer only clamps to ±1.
//!
//! One deliberate change from the Mac: the three stream effects run for 3 s at a time and are restarted every
//! second while Trim streams, instead of running "infinite" (0xFFFF) and being restarted every 25 s. If Trim is
//! killed or hangs mid-push, the base lets go within 3 s on its own.

use crate::hid::Stick;
use crate::log;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CONSTANT: u8 = 1;
const EFFECT_MS: u16 = 3000;
const REFRESH: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy)]
struct Blocks {
    left: u8,
    right: u8,
    pitch: u8,
}

struct Inner {
    enabled: bool,
    wiped: bool,
    /// Another program (DCS) drives the base: Trim sends nothing until `take_back`.
    handed_over: bool,
    strength: f64,
    blocks: Option<Blocks>,
    running: bool,
    started: Instant,
    sent: (i32, i32, i32),
    retry_at: Instant,
    sends: u64,
    failures: u64,
    last_error: Option<String>,
}

pub struct Ffb {
    stick: Arc<Stick>,
    inner: Mutex<Inner>,
}

#[derive(Clone, serde::Serialize)]
pub struct FfbStatus {
    pub enabled: bool,
    pub streaming: bool,
    pub blocks: Option<[u8; 3]>,
    pub sent: [i32; 3],
    pub sends: u64,
    pub failures: u64,
    pub error: Option<String>,
}

fn i16le(v: i32) -> [u8; 2] {
    (v.clamp(-32768, 32767) as i16).to_le_bytes()
}
fn u16le(v: u32) -> [u8; 2] {
    (v.min(65535) as u16).to_le_bytes()
}

impl Ffb {
    pub fn new(stick: Arc<Stick>) -> Arc<Ffb> {
        let now = Instant::now();
        Arc::new(Ffb {
            stick,
            inner: Mutex::new(Inner {
                enabled: false,
                wiped: false,
                handed_over: false,
                strength: 0.35,
                blocks: None,
                running: false,
                started: now,
                sent: (0, 0, 0),
                retry_at: now,
                sends: 0,
                failures: 0,
                last_error: None,
            }),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, i: &mut Inner, r: &[u8]) -> bool {
        let ok = self.stick.set_output(r);
        if !ok {
            i.last_error = Some(format!("Report 0x{:02X} failed", r[0]));
        }
        ok
    }

    /// Starts Trim's effect channel. Never turns the motors off and never touches the base's own feel.
    pub fn enable(&self, strength: f64) {
        let mut i = self.lock();
        if i.handed_over {
            return;
        }
        if !i.enabled {
            if !i.wiped {
                // once per launch: clear every effect the base still holds (earlier runs, crashes, or another
                // program). One leftover pushed the stick forward whenever force came on (Mac, 2026-12-20).
                self.reset_effects(&mut i);
                i.wiped = true;
                log("ffb: device reset (effects cleared)");
            }
            self.send(&mut i, &[0x1C, 3]); // stop anything a game left running
            self.send(&mut i, &[0x1C, 1]); // actuators on (they are on at power-up)
            self.send(&mut i, &[0x1D, 255]);
            i.enabled = true;
        }
        i.strength = strength.clamp(0.0, 1.0);
    }

    pub fn set_strength(&self, s: f64) {
        self.lock().strength = s.clamp(0.0, 1.0);
    }

    pub fn enabled(&self) -> bool {
        self.lock().enabled
    }

    /// Every effect stops at once. The motors stay powered so the base keeps its own centring.
    pub fn stop_all(&self) {
        let mut i = self.lock();
        self.send(&mut i, &[0x1C, 3]);
        if let Some(b) = i.blocks {
            for blk in [b.left, b.right, b.pitch] {
                self.send(&mut i, &[0x15, blk, 0, 0]);
            }
        }
        i.enabled = false;
        i.running = false;
        i.sent = (0, 0, 0);
    }

    /// x: + pushes right, y: + pushes back (towards the pilot); each −1…1 before strength.
    pub fn stream(&self, x: f64, y: f64) {
        let mut i = self.lock();
        if !i.enabled || i.handed_over {
            return;
        }
        let b = match i.blocks {
            Some(b) => b,
            None => match self.make_stream(&mut i) {
                Some(b) => b,
                None => return,
            },
        };
        if !i.running || i.started.elapsed() > REFRESH {
            self.restart_stream(&mut i, b);
        }
        let fx = x.clamp(-1.0, 1.0) * i.strength;
        let fy = y.clamp(-1.0, 1.0) * i.strength;
        let mag = |f: f64| (f.clamp(-1.0, 1.0) * 32767.0) as i32;
        let l = if fx < 0.0 { mag(-fx) } else { 0 };
        let r = if fx > 0.0 { mag(fx) } else { 0 };
        let p = -mag(fy);
        if l != i.sent.0 { self.stream_send(&mut i, &[0x15, b.left, i16le(l)[0], i16le(l)[1]]); }
        if r != i.sent.1 { self.stream_send(&mut i, &[0x15, b.right, i16le(r)[0], i16le(r)[1]]); }
        if p != i.sent.2 { self.stream_send(&mut i, &[0x15, b.pitch, i16le(p)[0], i16le(p)[1]]); }
        i.sent = (l, r, p);
    }

    /// Zero and stop the continuous forces (they start again on the next `stream`).
    pub fn end_stream(&self) {
        let mut i = self.lock();
        let Some(b) = i.blocks else { return };
        for blk in [b.left, b.right, b.pitch] {
            self.send(&mut i, &[0x15, blk, 0, 0]);
            self.send(&mut i, &[0x1A, blk, 3, 0]);
        }
        i.sent = (0, 0, 0);
        i.running = false; // keep the blocks: freeing and re-making them can run the base's pool dry
    }

    pub fn status(&self) -> FfbStatus {
        let i = self.lock();
        FfbStatus {
            enabled: i.enabled,
            streaming: i.running,
            blocks: i.blocks.map(|b| [b.left, b.right, b.pitch]),
            sent: [i.sent.0, i.sent.1, i.sent.2],
            sends: i.sends,
            failures: i.failures,
            error: i.last_error.clone(),
        }
    }

    /// A game (DCS) drives the base through DirectInput: stop and free only Trim's own three effects, then send
    /// nothing until `take_back`. Never a Device Reset or Stop All here: either would cut the game's own force.
    pub fn hand_over(&self) {
        let mut i = self.lock();
        if i.handed_over {
            return;
        }
        if let Some(b) = i.blocks.take() {
            for blk in [b.left, b.right, b.pitch] {
                self.send(&mut i, &[0x15, blk, 0, 0]);
                self.send(&mut i, &[0x1A, blk, 3, 0]);
                self.send(&mut i, &[0x1B, blk]);
            }
            log(&format!("ffb: freed blocks {} {} {} for the game", b.left, b.right, b.pitch));
        }
        i.enabled = false;
        i.running = false;
        i.sent = (0, 0, 0);
        i.handed_over = true;
    }

    /// The game is gone. It may have left effects behind (a crash leaves them running), so the next `enable`
    /// clears the base's effects once before Trim drives force again.
    pub fn take_back(&self) {
        let mut i = self.lock();
        if i.handed_over {
            i.handed_over = false;
            i.wiped = false;
        }
    }

    pub fn handed_over(&self) -> bool {
        self.lock().handed_over
    }

    /// The base was unplugged: its effects are gone with it.
    pub fn forget(&self) {
        let mut i = self.lock();
        i.blocks = None;
        i.running = false;
        i.enabled = false;
        i.wiped = false;
        i.sent = (0, 0, 0);
    }

    fn stream_send(&self, i: &mut Inner, r: &[u8]) {
        i.sends += 1;
        if !self.stick.set_output(r) {
            i.failures += 1;
            i.last_error = Some(format!("Report 0x{:02X} failed", r[0]));
        }
    }

    /// Makes the three stream effects. If the base refuses, frees what it got, resets the base's effects and
    /// tries once more; failing that, waits 3 s before asking again.
    fn make_stream(&self, i: &mut Inner) -> Option<Blocks> {
        if Instant::now() < i.retry_at {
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
        i.retry_at = Instant::now() + Duration::from_secs(3);
        None
    }

    fn try_make(&self, i: &mut Inner) -> Option<Blocks> {
        let mut made = Vec::new();
        for _ in 0..3 {
            match self.create(i, CONSTANT) {
                Some(b) => made.push(b),
                None => {
                    for m in made {
                        self.send(i, &[0x1B, m]); // Block Free: don't leave half a set allocated
                    }
                    return None;
                }
            }
        }
        let b = Blocks { left: made[0], right: made[1], pitch: made[2] };
        log(&format!("ffb: stream effects in blocks {} {} {}", b.left, b.right, b.pitch));
        i.blocks = Some(b);
        i.running = false;
        Some(b)
    }

    /// HID PID Device Reset: frees every effect the base holds, then actuators back on at full device gain.
    fn reset_effects(&self, i: &mut Inner) {
        self.send(i, &[0x1C, 4]);
        std::thread::sleep(Duration::from_millis(150));
        i.blocks = None;
        i.running = false;
        i.sent = (0, 0, 0);
        self.send(i, &[0x1C, 3]);
        self.send(i, &[0x1C, 1]);
        self.send(i, &[0x1D, 255]);
    }

    fn restart_stream(&self, i: &mut Inner, b: Blocks) {
        self.set_effect(i, b.left, CONSTANT, EFFECT_MS, 9000, 0b111);
        self.set_effect(i, b.right, CONSTANT, EFFECT_MS, 27000, 0b111);
        self.set_effect(i, b.pitch, CONSTANT, EFFECT_MS, 0, 0b010);
        for blk in [b.left, b.right, b.pitch] {
            self.stream_send(i, &[0x1A, blk, 1, 1]);
        }
        // magnitudes survive a restart only if re-sent
        let (l, r, p) = i.sent;
        self.stream_send(i, &[0x15, b.left, i16le(l)[0], i16le(l)[1]]);
        self.stream_send(i, &[0x15, b.right, i16le(r)[0], i16le(r)[1]]);
        self.stream_send(i, &[0x15, b.pitch, i16le(p)[0], i16le(p)[1]]);
        i.running = true;
        i.started = Instant::now();
    }

    /// Feature 0x21 asks for a new effect; feature 0x22 answers with its block index.
    fn create(&self, i: &mut Inner, kind: u8) -> Option<u8> {
        if !self.stick.set_feature(&[0x21, kind, 0, 0]) {
            i.last_error = Some("The base didn't accept a new effect (Create New Effect failed).".into());
            return None;
        }
        let load = self.stick.get_feature(0x22);
        match load {
            Some(l) if l.len() >= 3 && l[2] == 1 && l[1] > 0 => Some(l[1]),
            other => {
                i.last_error = Some(format!("The base refused a new effect (Block Load {:?}).", other.map(|l| l[..l.len().min(5)].to_vec())));
                None
            }
        }
    }

    fn set_effect(&self, i: &mut Inner, b: u8, kind: u8, duration_ms: u16, direction: u16, axes: u8) {
        let mut r = vec![0x11, b, kind];
        r.extend(u16le(duration_ms as u32)); // 0xFFFF would be infinite
        r.extend(u16le(0)); // trigger repeat interval
        r.extend(u16le(0)); // sample period (device default)
        r.extend(u16le(0)); // start delay
        r.push(255); // effect gain (device gain does the scaling)
        r.push(0xFF); // trigger button: none
        r.push(axes); // bit 0 X, bit 1 Y, bit 2 use the polar direction
        r.extend(u16le(direction as u32));
        r.extend(u16le(0));
        r.extend(u16le(0));
        r.extend(u16le(0)); // type-specific block offsets
        self.stream_send(i, &r);
    }
}
