//! The real base: trim-base's `Base` behind trim-core's `Device`. A thread of its own reads HID input at the base's
//! ~1 kHz (blocking reads with a short timeout) and keeps the latest; when the base goes, its effects are forgotten
//! and the thread looks for it again every second. Every write goes through trim-base and its safety gate.

use crate::device::{Device, FfbStatus};
use crate::types::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use trim_base::lights::{GripPart, RowSetting};
use trim_base::{Base, StickInput};

pub struct BaseDevice {
    base: Mutex<Option<Arc<Base>>>,
    latest: Mutex<StickState>,
    connected: AtomicBool,
    strength: Mutex<f64>,
    stop: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl BaseDevice {
    pub fn start() -> Arc<BaseDevice> {
        let d = Arc::new(BaseDevice {
            base: Mutex::new(None),
            latest: Mutex::new(StickState::default()),
            connected: AtomicBool::new(false),
            strength: Mutex::new(0.35),
            stop: AtomicBool::new(false),
        });
        let me = d.clone();
        let _ = std::thread::Builder::new().name("trim hid".into()).spawn(move || me.run());
        d
    }

    fn run(&self) {
        while !self.stop.load(Ordering::SeqCst) {
            let Some(b) = self.base() else {
                match Base::open() {
                    Ok(b) => {
                        *lock(&self.base) = Some(Arc::new(b));
                        self.connected.store(true, Ordering::SeqCst);
                    }
                    Err(_) => std::thread::sleep(Duration::from_secs(1)),
                }
                continue;
            };
            match b.read_input(10) {
                Ok(Some(s)) => {
                    *lock(&self.latest) = convert(s);
                }
                Ok(None) => {}
                Err(e) => {
                    crate::log(&format!("base: input stopped ({e}); looking for it again"));
                    b.forget_effects();
                    b.close_settings();
                    *lock(&self.base) = None;
                    *lock(&self.latest) = StickState::default();
                    self.connected.store(false, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    }

    fn base(&self) -> Option<Arc<Base>> {
        lock(&self.base).clone()
    }
}

impl Drop for BaseDevice {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn convert(s: trim_base::StickState) -> StickState {
    StickState { axes: s.axes, hat: s.hat, buttons: s.buttons[0] as u128 | (s.buttons[1] as u128) << 64 }
}

fn rgb(c: trim_base::Rgb) -> Rgb {
    Rgb { r: c.r, g: c.g, b: c.b }
}

fn their_rgb(c: Rgb) -> trim_base::Rgb {
    trim_base::Rgb::new(c.r, c.g, c.b)
}

/// trim-core's BaseParam to trim-base's, by variant. (2026-12-20: this went through the keys, but trim-core's are the
/// Mac app's camelCase UserDefaults names and trim-base's are snake_case, so it panicked on the real base.)
fn param(p: BaseParam) -> trim_base::BaseParam {
    use trim_base::BaseParam as B;
    match p {
        BaseParam::Overall => B::Overall,
        BaseParam::MaxTorque => B::MaxTorque,
        BaseParam::Spring => B::Spring,
        BaseParam::Damper => B::Damper,
        BaseParam::Inertia => B::Inertia,
        BaseParam::Friction => B::Friction,
        BaseParam::GameGain => B::GameGain,
        BaseParam::StrengthRoll => B::StrengthRoll,
        BaseParam::StrengthPitch => B::StrengthPitch,
        BaseParam::RestRoll => B::RestRoll,
        BaseParam::RestPitch => B::RestPitch,
        BaseParam::AdaptiveCentering => B::AdaptiveCentering,
        BaseParam::ForceGate => B::ForceGate,
        BaseParam::WorkMode => B::WorkMode,
        BaseParam::ShifterLayout => B::ShifterLayout,
        BaseParam::ShiftAssist => B::ShiftAssist,
        BaseParam::ShiftResistance => B::ShiftResistance,
    }
}

fn row_setting(cmd: u8) -> Option<RowSetting> {
    Some(match cmd {
        103 => RowSetting::Brightness,
        104 => RowSetting::EffectStyle,
        105 => RowSetting::Effect,
        _ => return None,
    })
}

fn part(p: u8) -> GripPart {
    if p == 0 { GripPart::Status } else { GripPart::Toggle }
}

fn grip(l: &GripLight) -> trim_base::GripLight {
    trim_base::GripLight { color: their_rgb(l.color), brightness: l.brightness, effect: l.effect, source: l.source }
}

impl Device for BaseDevice {
    fn connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }
    fn product_name(&self) -> String {
        "MOZA AB6".into()
    }
    fn state(&self) -> StickState {
        *lock(&self.latest)
    }
    fn take_report_count(&self) -> u32 {
        self.base().map(|b| b.reports_per_sec()).unwrap_or(0)
    }

    fn enable_force(&self, strength: f64) {
        *lock(&self.strength) = strength;
        if let Some(b) = self.base() {
            b.enable_force(strength);
        }
    }
    fn set_strength(&self, strength: f64) {
        *lock(&self.strength) = strength;
    }
    fn stream(&self, push: [f64; 2], hold: [f64; 2]) {
        let s = *lock(&self.strength);
        if let Some(b) = self.base() {
            b.stream(push, hold, s);
        }
    }
    fn end_stream(&self) {
        if let Some(b) = self.base() {
            b.end_stream();
        }
    }
    fn stop_all(&self) {
        if let Some(b) = self.base() {
            b.stop_all();
        }
    }
    fn pulse(&self, x: f64, y: f64, ms: u16) {
        if let Some(b) = self.base() {
            b.pulse(x, y, ms);
        }
    }
    fn hand_over(&self, to_game: bool) {
        if let Some(b) = self.base() {
            if to_game { b.hand_over() } else { b.take_back() }
        }
    }
    fn ffb_status(&self) -> FfbStatus {
        let Some(b) = self.base() else { return FfbStatus::default() };
        let f = b.ffb_status();
        FfbStatus {
            enabled: f.enabled,
            streaming: f.streaming,
            blocks: f.blocks.map(|b| format!("{}/{}/{}", b.left, b.right, b.pitch)).unwrap_or_else(|| "nil".into()),
            last_sent: format!("{:?}", f.sent),
            sends: f.sends,
            failures: f.failures,
            error: f.error,
        }
    }

    fn open_serial(&self) -> bool {
        self.base().is_some_and(|b| b.open_settings().is_ok())
    }
    fn close_serial(&self) {
        if let Some(b) = self.base() {
            b.close_settings();
        }
    }
    fn get(&self, p: BaseParam) -> Option<i32> {
        self.base()?.get(param(p))
    }
    fn set(&self, p: BaseParam, v: i32) -> bool {
        let Some(b) = self.base() else { return false };
        let r = match (p, v) {
            (BaseParam::ForceGate, 1) => b.halt(),
            (BaseParam::ForceGate, 0) => b.resume(),
            _ => b.set(param(p), v),
        };
        if let Err(e) = &r {
            crate::log(&format!("base: set {} {v}: {e}", p.key()));
        }
        r.is_ok()
    }
    fn info(&self) -> BaseInfo {
        let Some(b) = self.base() else { return BaseInfo::default() };
        let i = b.info();
        BaseInfo { firmware: i.firmware, mcu_temp: i.mcu_temp, calibration: i.calibration.map(|c| c as i32) }
    }
    fn travel_settings(&self) -> String {
        self.base().map(|b| b.read_travel_settings().text()).unwrap_or_default()
    }
    fn start_motor_calibration(&self) {
        if let Some(b) = self.base() {
            let _ = b.start_motor_calibration();
        }
    }
    fn motor_calibration_progress(&self) -> Option<i32> {
        self.base()?.motor_calibration_progress().ok()
    }

    fn key_color(&self, button: u8) -> Option<Rgb> {
        self.base()?.key_color(button).ok().map(rgb)
    }
    fn set_key_color(&self, button: u8, c: Rgb) -> bool {
        self.base().is_some_and(|b| b.set_key_color(button, their_rgb(c)).is_ok())
    }
    fn send_key_color(&self, button: u8, c: Rgb) {
        if let Some(b) = self.base() {
            let _ = b.send_key_color(button, their_rgb(c));
        }
    }
    fn set_all_keys(&self, c: Rgb) -> bool {
        self.base().is_some_and(|b| b.set_led(1, 0, their_rgb(c)).is_ok() && b.set_led(2, 0, their_rgb(c)).is_ok())
    }
    fn row(&self, cmd: u8, strip: u8) -> Option<i32> {
        self.base()?.row(row_setting(cmd)?, strip).ok().map(|v| v as i32)
    }
    fn set_row(&self, cmd: u8, strip: u8, v: i32) -> bool {
        let (Some(b), Some(s)) = (self.base(), row_setting(cmd)) else { return false };
        u8::try_from(v).is_ok_and(|v| b.set_row(s, strip, v).is_ok())
    }
    fn grip_light(&self, p: u8) -> Option<GripLight> {
        let l = self.base()?.grip_light(part(p)).ok()?;
        Some(GripLight { color: rgb(l.color), brightness: l.brightness, effect: l.effect, source: l.source })
    }
    fn set_grip_light(&self, p: u8, l: &GripLight, old: &GripLight) -> bool {
        self.base().is_some_and(|b| b.set_grip_light(part(p), &grip(l), Some(&grip(old))).is_ok())
    }

    fn grip_axis_raw(&self, axis: u8) -> Option<i32> {
        self.base()?.grip_axis_raw(axis).ok()
    }
    fn grip_calibrate(&self, axis: u8, start: bool) {
        if axis != trim_base::input::GRIP_TWIST_SENSOR {
            return;
        }
        if let Some(b) = self.base() {
            let _ = b.grip_twist_calibration(start);
        }
    }
}
