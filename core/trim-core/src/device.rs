//! What trim-core needs from the base. The real one is trim-base (`base_adapter.rs`); `FakeDevice` stands in for
//! tests and for `TRIM_FAKE_BASE=1`, so a test build never opens the real base. Every write to the real base goes
//! through trim-base and its safety blocklist; nothing here builds a frame of its own.

use crate::types::*;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The force channel's state, for the log and the screens (`Snapshot.ffb`, sampled once a second).
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
pub struct FfbStatus {
    pub enabled: bool,
    pub streaming: bool,
    pub blocks: String,
    pub last_sent: String,
    pub sends: u64,
    pub failures: u64,
    pub error: Option<String>,
}

pub trait Device: Send + Sync {
    // ---- HID input (the base's own thread keeps the latest) ----
    fn connected(&self) -> bool;
    fn product_name(&self) -> String;
    fn state(&self) -> StickState;
    /// Input reports since the last call.
    fn take_report_count(&self) -> u32;
    /// Seconds since the last input report (since the base opened, before the first). The loop's watchdog stops
    /// force when it grows: the stick's position is only as fresh as this. Infinite when there's no base.
    fn input_age(&self) -> f64;

    // ---- force (USB PID) ----
    /// Starts Trim's effect channel (Device Reset once per launch, never actuators off).
    fn enable_force(&self, strength: f64);
    fn set_strength(&self, strength: f64);
    /// Roll/pitch push −1…1 (scaled by strength) and the hold in the base's torque units.
    fn stream(&self, push: [f64; 2], hold: [f64; 2]);
    fn end_stream(&self);
    fn stop_all(&self);
    /// A short push (the Force page's bump test).
    fn pulse(&self, x: f64, y: f64, ms: u16);
    /// A game drives the base itself (DCS on the same PC): Trim sends nothing until handed back.
    fn hand_over(&self, to_game: bool);
    fn ffb_status(&self) -> FfbStatus;

    // ---- serial settings ----
    fn open_serial(&self) -> bool;
    fn close_serial(&self);
    fn get(&self, p: BaseParam) -> Option<i32>;
    /// Writes and reads back; false when the base didn't confirm.
    fn set(&self, p: BaseParam, v: i32) -> bool;
    fn info(&self) -> BaseInfo;
    /// The read-only travel settings, as text for the travel log.
    fn travel_settings(&self) -> String;
    fn start_motor_calibration(&self);
    fn motor_calibration_progress(&self) -> Option<i32>;

    // ---- lights ----
    /// Base button 1–8's colour (its first LED).
    fn key_color(&self, button: u8) -> Option<Rgb>;
    /// Both LEDs of a base button, read back.
    fn set_key_color(&self, button: u8, c: Rgb) -> bool;
    /// Both LEDs, no read-back (press lights, the autopilot light: fast).
    fn send_key_color(&self, button: u8, c: Rgb);
    /// Every LED on both strips.
    fn set_all_keys(&self, c: Rgb) -> bool;
    /// A row's setting (103 brightness, 104 effect style, 105 effect); strip 1 = buttons 1–4, 2 = 5–8.
    fn row(&self, cmd: u8, strip: u8) -> Option<i32>;
    /// strip 0 = both rows in one command (their effects start together). Read back.
    fn set_row(&self, cmd: u8, strip: u8, v: i32) -> bool;
    /// part 0 the status light, 1 the TGL button.
    fn grip_light(&self, part: u8) -> Option<GripLight>;
    /// Writes what differs from `old`, read back.
    fn set_grip_light(&self, part: u8, l: &GripLight, old: &GripLight) -> bool;

    // ---- the grip ----
    fn grip_axis_raw(&self, axis: u8) -> Option<i32>;
    fn grip_calibrate(&self, axis: u8, start: bool);
}

/// A base that isn't there: connected, centred, every setting answered from memory. Never touches hardware.
pub struct FakeDevice {
    started: Instant,
    inner: Mutex<Fake>,
}

#[derive(Default)]
struct Fake {
    /// Set by tests; None = a gentle wander so a screen shows life.
    state: Option<StickState>,
    connected: bool,
    params: HashMap<BaseParam, i32>,
    leds: HashMap<(u8, u8), Rgb>,
    rows: HashMap<(u8, u8), i32>,
    grip: HashMap<(u8, u8), Vec<u8>>,
    force_on: bool,
    streaming: bool,
    sends: u64,
    last: ([f64; 2], [f64; 2]),
    calibration: Option<Instant>,
    /// Every write, for tests ("set overall 70", "led 1/0 255,0,0"…).
    pub writes: Vec<String>,
    reports: u32,
    /// Tests: the input stalls (no reports) from this moment.
    frozen: Option<Instant>,
    handed: bool,
    /// Tests: enabling the force channel takes this long (a real Device Reset and effect setup take a while).
    enable_delay: Duration,
    /// Tests: the MCU temperature the base reports (Some(31.5) at start).
    temp: Option<Option<f64>>,
}

impl FakeDevice {
    pub fn new() -> FakeDevice {
        let mut f = Fake { connected: true, ..Default::default() };
        for (p, v) in [
            (BaseParam::Overall, 70), (BaseParam::MaxTorque, 100), (BaseParam::Spring, 50), (BaseParam::Damper, 30),
            (BaseParam::Inertia, 10), (BaseParam::Friction, 10), (BaseParam::GameGain, 100), (BaseParam::StrengthRoll, 100),
            (BaseParam::StrengthPitch, 100), (BaseParam::RestRoll, 100), (BaseParam::RestPitch, 100),
            (BaseParam::AdaptiveCentering, 1), (BaseParam::ForceGate, 0), (BaseParam::WorkMode, 0),
            (BaseParam::ShifterLayout, 0), (BaseParam::ShiftAssist, 50), (BaseParam::ShiftResistance, 50),
        ] {
            f.params.insert(p, v);
        }
        for n in 1..=8u8 {
            let (strip, leds) = base_key_leds(n);
            for l in leds {
                f.leds.insert((strip, l), Rgb { r: 255, g: 140, b: 20 });
            }
        }
        for s in [1u8, 2] {
            f.rows.insert((105, s), RowEffect::Steady.raw());
            f.rows.insert((103, s), 12);
        }
        for part in [0u8, 1] {
            f.grip.insert((99, part), vec![255, 255, 255]);
            f.grip.insert((98, part), vec![15]);
            f.grip.insert((100, part), vec![1]);
            f.grip.insert((101, part), vec![0]);
        }
        FakeDevice { started: Instant::now(), inner: Mutex::new(f) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Fake> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tests: put the stick somewhere (and stop the wander).
    pub fn set_state(&self, s: StickState) {
        self.lock().state = Some(s);
    }
    pub fn set_connected(&self, on: bool) {
        self.lock().connected = on;
    }
    /// Tests: the HID input stalls (true) or resumes (false), with the base still connected.
    pub fn set_input_frozen(&self, frozen: bool) {
        self.lock().frozen = frozen.then(Instant::now);
    }
    /// Tests: make enable_force slow, to open the window a concurrent Stop force could fall into.
    pub fn set_enable_delay(&self, d: Duration) {
        self.lock().enable_delay = d;
    }
    /// Tests: what the base says its MCU temperature is (None: it doesn't answer).
    pub fn set_mcu_temp(&self, t: Option<f64>) {
        self.lock().temp = Some(t);
    }
    pub fn streaming(&self) -> bool {
        self.lock().streaming
    }
    pub fn force_enabled(&self) -> bool {
        self.lock().force_on
    }
    pub fn writes(&self) -> Vec<String> {
        self.lock().writes.clone()
    }
    pub fn last_stream(&self) -> ([f64; 2], [f64; 2]) {
        self.lock().last
    }
}

impl Default for FakeDevice {
    fn default() -> Self {
        FakeDevice::new()
    }
}

impl Device for FakeDevice {
    fn connected(&self) -> bool {
        self.lock().connected
    }
    fn product_name(&self) -> String {
        "MOZA AB6 (fake)".into()
    }
    fn state(&self) -> StickState {
        let mut f = self.lock();
        f.reports += 1;
        if let Some(s) = f.state {
            return s;
        }
        let t = self.started.elapsed().as_secs_f64();
        let mut s = StickState { axes: [32768; 8], hat: None, buttons: 0 };
        s.axes[0] = (32767.5 + 6000.0 * (t * 0.7).sin()) as u16;
        s.axes[1] = (32767.5 + 4000.0 * (t * 0.45).cos()) as u16;
        s
    }
    fn take_report_count(&self) -> u32 {
        let mut f = self.lock();
        std::mem::take(&mut f.reports).max(1000)
    }
    fn input_age(&self) -> f64 {
        let f = self.lock();
        if !f.connected {
            return f64::INFINITY;
        }
        f.frozen.map_or(0.0, |t| t.elapsed().as_secs_f64())
    }

    fn enable_force(&self, _strength: f64) {
        let delay = self.lock().enable_delay;
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        let mut f = self.lock();
        f.force_on = true;
        f.writes.push("force on".into());
    }
    fn set_strength(&self, _strength: f64) {}
    fn stream(&self, push: [f64; 2], hold: [f64; 2]) {
        let mut f = self.lock();
        // as trim-base: nothing goes out while the channel is off or a game has the base
        if !f.force_on || f.handed {
            return;
        }
        f.streaming = true;
        f.sends += 1;
        f.last = (push, hold);
    }
    fn end_stream(&self) {
        let mut f = self.lock();
        f.streaming = false;
        f.last = ([0.0; 2], [0.0; 2]);
    }
    fn stop_all(&self) {
        let mut f = self.lock();
        f.writes.push("stop all".into());
        f.force_on = false;
        f.streaming = false;
        f.last = ([0.0; 2], [0.0; 2]);
        f.writes.push("stop all".into());
    }
    fn pulse(&self, x: f64, y: f64, ms: u16) {
        self.lock().writes.push(format!("pulse {x:.2} {y:.2} {ms}"));
    }
    fn hand_over(&self, to_game: bool) {
        let mut f = self.lock();
        f.writes.push(format!("hand over {to_game}"));
        // as trim-base: handing over frees Trim's effects and disables the channel; taking back doesn't enable it
        f.handed = to_game;
        if to_game {
            f.force_on = false;
            f.streaming = false;
        }
    }
    fn ffb_status(&self) -> FfbStatus {
        let f = self.lock();
        FfbStatus {
            enabled: f.force_on,
            streaming: f.streaming,
            blocks: "fake".into(),
            last_sent: format!("{:?}", f.last),
            sends: f.sends,
            failures: 0,
            error: None,
        }
    }

    fn open_serial(&self) -> bool {
        self.lock().connected
    }
    fn close_serial(&self) {}
    fn get(&self, p: BaseParam) -> Option<i32> {
        self.lock().params.get(&p).copied()
    }
    fn set(&self, p: BaseParam, v: i32) -> bool {
        let (lo, hi) = p.range();
        if v < lo || v > hi {
            return false;
        }
        let mut f = self.lock();
        f.params.insert(p, v);
        f.writes.push(format!("set {} {v}", p.key()));
        true
    }
    fn info(&self) -> BaseInfo {
        BaseInfo { firmware: "fake 1.0".into(), mcu_temp: self.lock().temp.unwrap_or(Some(31.5)), calibration: Some(2) }
    }
    fn travel_settings(&self) -> String {
        "fake base: no travel settings".into()
    }
    fn start_motor_calibration(&self) {
        let mut f = self.lock();
        f.calibration = Some(Instant::now());
        f.writes.push("motor calibration".into());
    }
    fn motor_calibration_progress(&self) -> Option<i32> {
        let f = self.lock();
        f.calibration.map(|t| ((t.elapsed().as_secs_f64() / 3.0) * 100.0).min(100.0) as i32)
    }

    fn key_color(&self, button: u8) -> Option<Rgb> {
        let (strip, leds) = base_key_leds(button);
        self.lock().leds.get(&(strip, leds[0])).copied()
    }
    fn set_key_color(&self, button: u8, c: Rgb) -> bool {
        let (strip, leds) = base_key_leds(button);
        let mut f = self.lock();
        for l in leds {
            f.leds.insert((strip, l), c);
            f.writes.push(format!("led {strip}/{l} {},{},{}", c.r, c.g, c.b));
        }
        true
    }
    fn send_key_color(&self, button: u8, c: Rgb) {
        self.set_key_color(button, c);
    }
    fn set_all_keys(&self, c: Rgb) -> bool {
        let mut f = self.lock();
        for strip in [1, 2] {
            for l in 1..=8 {
                f.leds.insert((strip, l), c);
            }
            f.writes.push(format!("led {strip}/0 {},{},{}", c.r, c.g, c.b));
        }
        true
    }
    fn row(&self, cmd: u8, strip: u8) -> Option<i32> {
        self.lock().rows.get(&(cmd, strip)).copied()
    }
    fn set_row(&self, cmd: u8, strip: u8, v: i32) -> bool {
        let mut f = self.lock();
        for s in if strip == 0 { vec![1, 2] } else { vec![strip] } {
            f.rows.insert((cmd, s), v);
        }
        f.writes.push(format!("row {cmd} {strip} {v}"));
        true
    }
    fn grip_light(&self, part: u8) -> Option<GripLight> {
        let f = self.lock();
        let g = |cmd| f.grip.get(&(cmd, part)).cloned();
        Some(GripLight {
            color: Rgb::from_bytes(&g(99)?)?,
            brightness: g(98)?.first().copied()?,
            effect: g(100)?.first().copied()?,
            source: g(101)?.first().copied()?,
        })
    }
    fn set_grip_light(&self, part: u8, l: &GripLight, old: &GripLight) -> bool {
        let mut f = self.lock();
        for (cmd, new, was) in [
            (99u8, l.color.bytes().to_vec(), old.color.bytes().to_vec()),
            (98, vec![l.brightness], vec![old.brightness]),
            (100, vec![l.effect], vec![old.effect]),
            (101, vec![l.source], vec![old.source]),
        ] {
            if new != was {
                f.writes.push(format!("grip {cmd} {part} {new:?}"));
                f.grip.insert((cmd, part), new);
            }
        }
        true
    }

    fn grip_axis_raw(&self, _axis: u8) -> Option<i32> {
        let t = self.started.elapsed().as_secs_f64();
        Some(2225 + (3.0 * (t * 13.0).sin()) as i32)
    }
    fn grip_calibrate(&self, axis: u8, start: bool) {
        self.lock().writes.push(format!("grip calibrate {axis} {start}"));
    }
}
