//! The AB6 + MHG as one thing: HID input, the PID force stream, and the settings port. All writes to the base go
//! through here, and from here through the safety gate.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::device::{HidDevice, SerialLink};
use crate::ffb::{Ffb, FfbStatus};
use crate::input::{parse_report, StickState, GRIP_TWIST_SENSOR};
use crate::lights::{key_leds, GripLight, GripPart, GripSetting, Rgb, RowSetting};
use crate::param::BaseParam;
use crate::safety::{self, group, Outgoing, BASE, GRIP};
use crate::serial::{Serial, PROBE_TIMEOUT, READ_BACK_DELAY, REPLY_TIMEOUT};
use crate::{hw, Error, Result, StickInput};

/// Firmware, temperature, travel calibration status.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BaseInfo {
    /// "1.1.10.2"
    pub firmware: String,
    /// °C
    pub mcu_temp: Option<f64>,
    /// Travel calibration (GET 0x82, read only): 0 never, 1 running, 2 done, 3 failed.
    pub calibration: Option<u8>,
}

/// The settings that shape the stick's travel, all GETs from MOZA's table (docs/moza-protocol.md, "Travel
/// shaping"). Raw value bytes, None where the base didn't answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TravelSettings {
    /// roll+, roll−, pitch+, pitch−: deadzone, input bound, output bound. `[225, 16, axis, k]`
    pub spring_curve: [[Option<Vec<u8>>; 3]; 4],
    /// roll, pitch: centre, border. `[151|152, 1|2]`
    pub deadband: [[Option<Vec<u8>>; 2]; 2],
    /// X, Y: input bound, output bound. `[15, axis, 33|34]`
    pub hid_bounds: [[Option<Vec<u8>>; 2]; 2],
    /// `[225, 19]`
    pub spring_centre: Option<Vec<u8>>,
}

impl TravelSettings {
    pub const SPRING_AXES: [(u8, &'static str); 4] = [(0, "roll+"), (16, "roll-"), (1, "pitch+"), (17, "pitch-")];
    pub const DEADBAND: [(u8, &'static str); 2] = [(151, "roll"), (152, "pitch")];
    pub const HID_AXES: [(u8, &'static str); 2] = [(0, "X"), (1, "Y")];

    /// Every GET it takes, in order.
    pub fn commands() -> Vec<Vec<u8>> {
        let mut c = Vec::new();
        for (axis, _) in Self::SPRING_AXES {
            for k in 0..3 {
                c.push(vec![225, 16, axis, k]);
            }
        }
        for (cmd, _) in Self::DEADBAND {
            c.push(vec![cmd, 1]);
            c.push(vec![cmd, 2]);
        }
        for (axis, _) in Self::HID_AXES {
            c.push(vec![15, axis, 33]);
            c.push(vec![15, axis, 34]);
        }
        c.push(vec![225, 19]);
        c
    }

    /// The lines Trim logs to base-travel.txt (the Mac app's format).
    pub fn text(&self) -> String {
        fn show(v: &Option<Vec<u8>>) -> String {
            v.as_ref().map_or("no reply".into(), |b| b.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" "))
        }
        let mut out = Vec::new();
        for (i, (_, name)) in Self::SPRING_AXES.iter().enumerate() {
            let s = &self.spring_curve[i];
            out.push(format!(
                "spring curve {name}: deadzone {}  input bound {}  output bound {}",
                show(&s[0]),
                show(&s[1]),
                show(&s[2])
            ));
        }
        for (i, (_, name)) in Self::DEADBAND.iter().enumerate() {
            out.push(format!("travel deadband {name}: centre {}  border {}", show(&self.deadband[i][0]), show(&self.deadband[i][1])));
        }
        for (i, (_, name)) in Self::HID_AXES.iter().enumerate() {
            out.push(format!("HID curve {name}: input bound {}  output bound {}", show(&self.hid_bounds[i][0]), show(&self.hid_bounds[i][1])));
        }
        out.push(format!("spring centre: {}", show(&self.spring_centre)));
        out.join("\n")
    }
}

struct InputState {
    raw: StickState,
    count: u32,
    window_start: Instant,
    last_rate: u32,
}

/// How the settings port is (re)opened.
enum SerialSource {
    /// Find and open a real port.
    Hardware,
    /// A fixed link handed in (the fake); no reopening.
    Given,
}

pub struct Base {
    hid: Option<Arc<dyn HidDevice>>,
    pub(crate) ffb: Ffb,
    serial: Mutex<Option<Arc<Serial>>>,
    source: SerialSource,
    read_only: bool,
    input: Mutex<InputState>,
    twist_deadzone: Mutex<f64>,
    /// Stop pressed: the force gate stays closed until `resume`.
    halted: AtomicBool,
    /// Held while the force gate is opened or closed together with a decision about `halted`: `halt` closing it,
    /// `resume` opening it, and `set` checking `halted` and reopening it, so a settings write can never reopen the
    /// gate just after a halt. Never held across an Ffb call.
    gate: Mutex<()>,
    /// Tests: runs inside `set` after it decided to reopen the gate, before the reopen goes out.
    #[cfg(test)]
    pub(crate) before_reopen: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl Base {
    /// Opens the base: HID (required) and the settings port (tried once; see [`Base::open_settings`]).
    pub fn open() -> Result<Base> {
        let hid = hw::open_hid()?;
        let b = Base::new(Some(hid), None, SerialSource::Hardware, false);
        let _ = b.open_settings();
        Ok(b)
    }

    /// The settings port alone, read-only: every write is refused before it reaches the gate's rules. No HID, so no
    /// force. For the probe.
    pub fn open_read_only() -> Result<Base> {
        let b = Base::new(None, None, SerialSource::Hardware, true);
        b.open_settings()?;
        Ok(b)
    }

    /// A base over devices handed in (the fake, or a test double in another crate).
    pub fn from_devices(hid: Option<Arc<dyn HidDevice>>, serial: Option<Box<dyn SerialLink>>, read_only: bool) -> Base {
        let s = serial.map(|l| Arc::new(Serial::new(l, read_only)));
        Base::new(hid, s, SerialSource::Given, read_only)
    }

    fn new(hid: Option<Arc<dyn HidDevice>>, serial: Option<Arc<Serial>>, source: SerialSource, read_only: bool) -> Base {
        Base {
            ffb: Ffb::new(hid.clone()),
            hid,
            serial: Mutex::new(serial),
            source,
            read_only,
            input: Mutex::new(InputState { raw: StickState::default(), count: 0, window_start: Instant::now(), last_rate: 0 }),
            twist_deadzone: Mutex::new(0.0),
            halted: AtomicBool::new(false),
            gate: Mutex::new(()),
            #[cfg(test)]
            before_reopen: Mutex::new(None),
        }
    }

    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn with_fast_reset(mut self) -> Base {
        self.ffb = Ffb::new(self.hid.clone()).with_settle(Duration::ZERO);
        self
    }

    fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ---- the settings port ----

    /// Opens the settings port if it isn't open: the first MOZA serial port that answers the firmware request.
    /// Right after power-on the base shows on USB while it still measures its travel and its port doesn't answer
    /// for up to ~30 s: call this again every couple of seconds until it does.
    pub fn open_settings(&self) -> Result<()> {
        if self.settings_open() {
            return Ok(());
        }
        let SerialSource::Hardware = self.source else { return Err(Error::NoSettingsPort) };
        for name in hw::serial_candidates() {
            let Ok(link) = hw::open_serial(&name) else { continue };
            let s = Serial::new(link, self.read_only);
            if s.firmware(PROBE_TIMEOUT).is_ok() {
                *Self::lock(&self.serial) = Some(Arc::new(s));
                return Ok(());
            }
        }
        Err(Error::NoSettingsPort)
    }

    pub fn settings_open(&self) -> bool {
        Self::lock(&self.serial).as_ref().is_some_and(|s| s.is_open())
    }

    pub fn close_settings(&self) {
        if let Some(s) = Self::lock(&self.serial).take() {
            s.close();
        }
    }

    fn serial(&self) -> Result<Arc<Serial>> {
        let g = Self::lock(&self.serial);
        match g.as_ref() {
            Some(s) if s.is_open() => Ok(s.clone()),
            _ => Err(Error::NoSettingsPort),
        }
    }

    pub fn has_hid(&self) -> bool {
        self.hid.is_some()
    }

    // ---- input ----

    /// Reads one input report, waiting up to `timeout_ms`. Ok(None) on timeout or a report that isn't 0x01. The
    /// input loop (trim-core) calls this on its own thread at the base's ~1 kHz.
    pub fn read_input(&self, timeout_ms: i32) -> Result<Option<StickState>> {
        let hid = self.hid.as_ref().ok_or(Error::NoBase)?;
        let mut buf = [0u8; 64];
        let n = hid.read_input(&mut buf, timeout_ms).map_err(Error::io)?;
        let Some(s) = parse_report(&buf[..n]) else { return Ok(None) };
        let mut i = Self::lock(&self.input);
        i.raw = s;
        i.count += 1;
        let now = Instant::now();
        let dt = now.saturating_duration_since(i.window_start);
        if dt >= Duration::from_secs(1) {
            i.last_rate = (i.count as f64 / dt.as_secs_f64()).round() as u32;
            i.count = 0;
            i.window_start = now;
        }
        drop(i);
        Ok(Some(s.with_twist_deadzone(self.twist_deadzone())))
    }

    /// The latest reading as the base sent it, no twist deadzone.
    pub fn raw_state(&self) -> StickState {
        Self::lock(&self.input).raw
    }

    /// Trim's own twist deadzone (fraction of half travel), sized by the twist calibration from the rest wobble.
    pub fn set_twist_deadzone(&self, dz: f64) {
        *Self::lock(&self.twist_deadzone) = if dz.is_finite() { dz.clamp(0.0, 0.5) } else { 0.0 };
    }

    pub fn twist_deadzone(&self) -> f64 {
        *Self::lock(&self.twist_deadzone)
    }

    // ---- force ----

    /// Starts Trim's effect channel (the first time per launch: a PID Device Reset clears leftover effects).
    pub fn enable_force(&self, strength: f64) {
        self.ffb.enable(strength);
    }

    /// roll_pitch: −1…1 each (x + right, y + back) before strength; hold: added after, in base torque units.
    pub fn stream(&self, roll_pitch: [f64; 2], hold: [f64; 2], strength: f64) {
        self.ffb.stream(roll_pitch, hold, strength);
    }

    pub fn end_stream(&self) {
        self.ffb.end_stream();
    }

    /// Every Trim effect stops at once; the motors stay powered so the base keeps its own centring.
    pub fn stop_all(&self) {
        self.ffb.stop_all();
    }

    /// A short test push, at most [`crate::ffb::MAX_PULSE_MS`] long whatever `ms` asks.
    pub fn pulse(&self, x: f64, y: f64, ms: u16) {
        self.ffb.pulse(x, y, ms);
    }

    /// A game drives the base: free Trim's effects and send nothing until `take_back`.
    pub fn hand_over(&self) {
        self.ffb.hand_over();
    }

    pub fn take_back(&self) {
        self.ffb.take_back();
    }

    /// The base went away: its effects went with it.
    pub fn forget_effects(&self) {
        self.ffb.forget();
    }

    pub fn ffb_status(&self) -> FfbStatus {
        self.ffb.status()
    }

    /// The emergency stop: the base's own force gate closes first (the stick goes loose; one serial write, no
    /// wait on the force loop, which can hold the Ffb for a reset), then Trim's effects stop. The gate stays
    /// closed until `resume`. Effects are stopped even when the settings port is gone.
    pub fn halt(&self) -> Result<()> {
        // seen at once by a `set` about to reopen the gate; the lock orders this close after any reopen in flight
        self.halted.store(true, Ordering::SeqCst);
        let closed = {
            let _g = Self::lock(&self.gate);
            self.serial().and_then(|s| s.set(BaseParam::ForceGate, 1))
        };
        self.ffb.stop_all();
        closed
    }

    pub fn resume(&self) -> Result<()> {
        let _g = Self::lock(&self.gate);
        self.halted.store(false, Ordering::SeqCst);
        self.serial()?.set(BaseParam::ForceGate, 0)
    }

    pub fn halted(&self) -> bool {
        self.halted.load(Ordering::SeqCst)
    }

    // ---- settings ----

    pub fn get(&self, p: BaseParam) -> Option<i32> {
        self.serial().ok()?.get(p).ok()
    }

    /// Every documented setting the base answered.
    pub fn read_all(&self) -> Vec<(BaseParam, i32)> {
        BaseParam::documented_all().filter_map(|p| self.get(p).map(|v| (p, v))).collect()
    }

    /// Writes one setting and reads it back. One that shapes the force goes in with the base's force gate closed,
    /// and the gate goes back to how it was (unless Stop was pressed meanwhile): the motors never act on a
    /// half-written value. Values outside the documented range are refused, not clamped.
    pub fn set(&self, p: BaseParam, v: i32) -> Result<()> {
        // refuse before touching the gate
        safety::check(&Outgoing::Serial { group: group::SET, device: BASE, payload: &p.set_payload(v) })?;
        if self.read_only {
            return Err(safety::Refusal::ReadOnly.into());
        }
        let s = self.serial()?;
        if p == BaseParam::ForceGate {
            let _g = Self::lock(&self.gate);
            if v == 0 {
                self.halted.store(false, Ordering::SeqCst);
            }
            return s.set(p, v);
        }
        if !p.shapes_force() {
            return s.set(p, v);
        }
        let was_open = s.get(BaseParam::ForceGate)? == 0;
        if was_open {
            s.set(BaseParam::ForceGate, 1)?;
        }
        let r = s.set(p, v);
        if was_open {
            // the check and the reopen under one lock: a halt either lands before (and the gate stays closed) or
            // waits and closes it again after
            let _g = Self::lock(&self.gate);
            if !self.halted() {
                #[cfg(test)]
                if let Some(h) = Self::lock(&self.before_reopen).as_ref() {
                    h();
                }
                let reopened = s.set(BaseParam::ForceGate, 0);
                r?;
                return reopened;
            }
        }
        r
    }

    pub fn info(&self) -> BaseInfo {
        let mut i = BaseInfo::default();
        let Ok(s) = self.serial() else { return i };
        if let Ok(fw) = s.firmware(REPLY_TIMEOUT) {
            i.firmware = fw;
        }
        if let Ok(t) = s.request(group::STATUS, BASE, &[0x04], &[], REPLY_TIMEOUT) {
            if t.len() >= 3 {
                i.mcu_temp = Some(u16::from_be_bytes([t[1], t[2]]) as f64 / 100.0);
            }
        }
        if let Ok(c) = s.read(&[0x82]) {
            i.calibration = c.last().copied();
        }
        i
    }

    /// Reads (never writes) the settings that shape the stick's travel.
    pub fn read_travel_settings(&self) -> TravelSettings {
        let mut t = TravelSettings::default();
        let Ok(s) = self.serial() else { return t };
        let r = |cmd: &[u8]| s.read(cmd).ok();
        for (i, (axis, _)) in TravelSettings::SPRING_AXES.iter().enumerate() {
            for k in 0..3u8 {
                t.spring_curve[i][k as usize] = r(&[225, 16, *axis, k]);
            }
        }
        for (i, (cmd, _)) in TravelSettings::DEADBAND.iter().enumerate() {
            t.deadband[i] = [r(&[*cmd, 1]), r(&[*cmd, 2])];
        }
        for (i, (axis, _)) in TravelSettings::HID_AXES.iter().enumerate() {
            t.hid_bounds[i] = [r(&[15, *axis, 33]), r(&[15, *axis, 34])];
        }
        t.spring_centre = r(&[225, 19]);
        t
    }

    // ---- motor calibration ----

    /// Motor (cogging torque) calibration: SET 0xC2 = 0x0000, captured from MOZA Cockpit on an AB9 (not yet
    /// verified on an AB6). The motors sweep the stick for ~53 s; it must be free. Trim's force stops first. Only
    /// on the user's request.
    pub fn start_motor_calibration(&self) -> Result<()> {
        self.ffb.stop_all();
        self.serial()?.send(group::SET, BASE, &[0xC2, 0x00, 0x00])
    }

    /// GET 0xC2: 0 → 100 while it runs.
    pub fn motor_calibration_progress(&self) -> Result<i32> {
        let v = self.serial()?.read(&[0xC2])?;
        if v.len() < 2 {
            return Err(Error::NoReply);
        }
        Ok(u16::from_be_bytes([v[0], v[1]]) as i32)
    }

    // ---- base button lights ----

    /// One LED's colour: GET `[102, strip 1|2, led 1–8]`.
    pub fn led(&self, strip: u8, led: u8) -> Result<Rgb> {
        let v = self.serial()?.read(&[102, strip, led])?;
        Rgb::from_slice(&v).ok_or(Error::NoReply)
    }

    /// Sets an LED (led 0 = the whole strip) and reads it back (not possible for led 0).
    pub fn set_led(&self, strip: u8, led: u8, c: Rgb) -> Result<()> {
        self.send_led(strip, led, c)?;
        if led == 0 {
            return Ok(());
        }
        std::thread::sleep(READ_BACK_DELAY);
        let got = self.led(strip, led)?;
        if got == c { Ok(()) } else { Err(Error::NotConfirmed { wanted: rgb_i32(c), got: Some(rgb_i32(got)) }) }
    }

    /// Fire and forget, for press lights: no read-back, so a press shows within a frame.
    pub fn send_led(&self, strip: u8, led: u8, c: Rgb) -> Result<()> {
        let [r, g, b] = c.bytes();
        self.serial()?.send(group::SET, BASE, &[102, strip, led, r, g, b])
    }

    /// Base button 1–8's colour (its first LED).
    pub fn key_color(&self, button: u8) -> Result<Rgb> {
        let (strip, leds) = key_leds(button).ok_or_else(|| bad_arg("button", button))?;
        self.led(strip, leds[0])
    }

    /// Both LEDs of base button 1–8, read back.
    pub fn set_key_color(&self, button: u8, c: Rgb) -> Result<()> {
        let (strip, leds) = key_leds(button).ok_or_else(|| bad_arg("button", button))?;
        for l in leds {
            self.set_led(strip, l, c)?;
        }
        Ok(())
    }

    /// Both LEDs of base button 1–8, no read-back (press lights, the autopilot light).
    pub fn send_key_color(&self, button: u8, c: Rgb) -> Result<()> {
        let (strip, leds) = key_leds(button).ok_or_else(|| bad_arg("button", button))?;
        for l in leds {
            self.send_led(strip, l, c)?;
        }
        Ok(())
    }

    /// A row's setting: strip 1 = buttons 1–4, 2 = 5–8.
    pub fn row(&self, setting: RowSetting, strip: u8) -> Result<u8> {
        let v = self.serial()?.read(&[setting.cmd(), strip])?;
        v.last().copied().ok_or(Error::NoReply)
    }

    /// Sets a row's setting (strip 0 = both rows in one command, so their effects start together) and reads it back
    /// per strip.
    pub fn set_row(&self, setting: RowSetting, strip: u8, v: u8) -> Result<()> {
        self.serial()?.send(group::SET, BASE, &[setting.cmd(), strip, v])?;
        std::thread::sleep(READ_BACK_DELAY);
        let strips: &[u8] = if strip == 0 { &[1, 2] } else { std::slice::from_ref(&strip) };
        for s in strips {
            let got = self.row(setting, *s)?;
            if got != v {
                return Err(Error::NotConfirmed { wanted: v as i32, got: Some(got as i32) });
            }
        }
        Ok(())
    }

    // ---- grip lights ----

    fn grip_read(&self, setting: GripSetting, part: GripPart) -> Result<Vec<u8>> {
        // a colour GET of the status light takes one extra 0 byte
        let extra: &[u8] = if setting == GripSetting::Color && part == GripPart::Status { &[0] } else { &[] };
        self.serial()?.grip_read(setting.cmd(), part as u8, extra, REPLY_TIMEOUT)
    }

    /// All four settings of one grip light. Err if the colour doesn't read; the others keep their defaults if
    /// they don't.
    pub fn grip_light(&self, part: GripPart) -> Result<GripLight> {
        let c = self.grip_read(GripSetting::Color, part)?;
        let mut l = GripLight { color: Rgb::from_slice(&c).ok_or(Error::NoReply)?, ..GripLight::default() };
        if let Some(v) = self.grip_read(GripSetting::Brightness, part).ok().and_then(|v| v.first().copied()) {
            l.brightness = v;
        }
        if let Some(v) = self.grip_read(GripSetting::Effect, part).ok().and_then(|v| v.first().copied()) {
            l.effect = v;
        }
        if let Some(v) = self.grip_read(GripSetting::Source, part).ok().and_then(|v| v.first().copied()) {
            l.source = v;
        }
        Ok(l)
    }

    /// One grip light setting, read back.
    pub fn set_grip(&self, part: GripPart, setting: GripSetting, value: &[u8]) -> Result<()> {
        let mut p = vec![setting.cmd(), part as u8];
        p.extend_from_slice(value);
        self.serial()?.send(group::GRIP_SET, GRIP, &p)?;
        std::thread::sleep(READ_BACK_DELAY);
        let got = self.grip_read(setting, part)?;
        if got.get(..value.len()) == Some(value) {
            Ok(())
        } else {
            Err(Error::NotConfirmed { wanted: bytes_i32(value), got: Some(bytes_i32(&got)) })
        }
    }

    /// Writes only what differs from `old` (or everything if `old` is None), each read back.
    pub fn set_grip_light(&self, part: GripPart, l: &GripLight, old: Option<&GripLight>) -> Result<()> {
        let mut first_err = None;
        let mut put = |s: GripSetting, v: &[u8], same: bool| {
            if !same {
                if let Err(e) = self.set_grip(part, s, v) {
                    first_err.get_or_insert(e);
                }
            }
        };
        put(GripSetting::Color, &l.color.bytes(), old.is_some_and(|o| o.color == l.color));
        put(GripSetting::Brightness, &[l.brightness], old.is_some_and(|o| o.brightness == l.brightness));
        put(GripSetting::Effect, &[l.effect], old.is_some_and(|o| o.effect == l.effect));
        put(GripSetting::Source, &[l.source], old.is_some_and(|o| o.source == l.source));
        first_err.map_or(Ok(()), Err)
    }

    // ---- grip twist ----

    /// The grip's raw sensor (StickGet_AxisRawData `[5, sensor]`): 0, 1 the mini stick, 2 the twist (~120 counts of
    /// travel around ~2225).
    pub fn grip_axis_raw(&self, sensor: u8) -> Result<i32> {
        let v = self.serial()?.grip_read(5, sensor, &[], Duration::from_millis(200))?;
        if v.len() < 2 {
            return Err(Error::NoReply);
        }
        Ok(u16::from_be_bytes([v[0], v[1]]) as i32)
    }

    /// The grip's twist calibration (StickCtrl_Axis2Calib `[6, 1 start | 0 stop]`). The grip takes the twist's centre
    /// from where it is when calibration starts: start only with the grip at rest in the middle, hands off.
    pub fn grip_twist_calibration(&self, start: bool) -> Result<()> {
        self.serial()?.send(group::GRIP_CTRL, GRIP, &[4 + GRIP_TWIST_SENSOR, start as u8])
    }
}

impl StickInput for Base {
    fn state(&self) -> StickState {
        self.raw_state().with_twist_deadzone(self.twist_deadzone())
    }

    fn reports_per_sec(&self) -> u32 {
        let i = Self::lock(&self.input);
        // a stalled stick reads 0, not the last good second
        if Instant::now().saturating_duration_since(i.window_start) > Duration::from_secs(2) { 0 } else { i.last_rate }
    }
}

fn rgb_i32(c: Rgb) -> i32 {
    (c.r as i32) << 16 | (c.g as i32) << 8 | c.b as i32
}

fn bytes_i32(b: &[u8]) -> i32 {
    b.iter().take(4).fold(0i32, |a, x| a << 8 | *x as i32)
}

fn bad_arg(what: &str, v: u8) -> Error {
    Error::Refused(safety::Refusal::OutOfRange(format!("{what} {v}")))
}
