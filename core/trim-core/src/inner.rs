//! The core's commands and its slow device work (Model.swift, Model+Base.swift, Model+Lights.swift,
//! AircraftFeel.swift's choice, Model+Twist.swift). Device calls never happen under the state lock.

use crate::api::*;
use crate::device::Device;
use crate::settings::Store;
use crate::state::State;
use crate::types::*;
use crate::writer::Writer;
use crate::{aircraft, travel};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use trim_proto::{Message, SimEvent};

pub struct Inner {
    pub state: Mutex<State>,
    pub device: Arc<dyn Device>,
    pub host: Arc<dyn Host>,
    pub writer: Writer,
    pub store: Store,
    pub log_dir: PathBuf,
    pub started: Instant,
    pub stop: AtomicBool,
    /// Messages for the link, sent by the loop thread (which owns the link).
    pub outbox: Mutex<Vec<Message>>,
    pub macros: Mutex<Option<Sender<Vec<MacroStep>>>>,
    /// The twist at rest before the current calibration.
    pub twist_before: Mutex<Option<crate::twist::TwistRest>>,
}

const AP_GREEN: Rgb = Rgb { r: 40, g: 255, b: 70 };

impl Inner {
    pub fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn send(&self, m: Message) {
        self.outbox.lock().unwrap_or_else(|e| e.into_inner()).push(m);
    }

    pub fn save_now(&self) {
        let s = {
            let mut st = self.lock();
            if !st.dirty {
                return;
            }
            st.dirty = false;
            st.settings.clone()
        };
        if let Err(e) = self.store.save(&s) {
            crate::log(&format!("settings: couldn't save {}: {e}", self.store.path.display()));
        }
    }

    // ---- commands -------------------------------------------------------------------------------------------

    pub fn command(self: &Arc<Self>, c: Command) {
        match c {
            Command::SetForce { on } => self.set_force(on),
            Command::StopForce => self.stop_force(),
            Command::HaltForce => self.halt_force(),
            Command::ResumeForce => self.resume_force(),
            Command::SetFeel { feel } => {
                let (on, strength) = {
                    let mut s = self.lock();
                    let mut f = feel;
                    f.center_x = f.center_x.clamp(-1.0, 1.0);
                    f.center_y = f.center_y.clamp(-1.0, 1.0);
                    s.settings.feel = f;
                    s.changed();
                    (s.force_on, s.settings.feel.strength)
                };
                if on {
                    self.device.set_strength(strength);
                }
            }
            Command::SetTrim { x, y } => {
                let mut s = self.lock();
                s.settings.feel.center_x = x.clamp(-1.0, 1.0);
                s.settings.feel.center_y = y.clamp(-1.0, 1.0);
                s.changed();
            }
            Command::DemoForce { demo } => {
                self.lock().demo = demo;
            }
            Command::Drive { controls } => {
                let mut s = self.lock();
                if controls.is_none() {
                    s.drive_status = None;
                }
                s.drive = controls;
            }
            Command::DriveGateLayout { layout } => {
                let mut s = self.lock();
                s.settings.drive_gate_layout = layout.clamp(0, 8);
                s.changed();
            }
            Command::ForgetGate { layout } => {
                let mut s = self.lock();
                if let Some(name) = crate::shifter::LAYOUT_NAMES.get(layout.clamp(0, 9) as usize) {
                    s.settings.shifter_gates.remove(*name);
                    s.changed();
                }
            }
            Command::Pulse { x, y, ms } => {
                let ok = { let s = self.lock(); s.connected && !s.halted() };
                if ok {
                    self.device.pulse(x.clamp(-1.0, 1.0), y.clamp(-1.0, 1.0), ms.min(1000));
                }
            }
            Command::SetSimFeel { feel } => {
                let mut s = self.lock();
                aircraft::tune(&mut s.settings, feel);
                s.changed();
            }
            Command::PickAircraft { id } => {
                let mut s = self.lock();
                let st = &mut *s;
                st.aircraft.pick(&mut st.settings, &id);
                s.changed();
            }
            Command::ResetAircraftFeel => {
                let mut s = self.lock();
                aircraft::reset(&mut s.settings);
                s.changed();
            }
            Command::SetFollowSimTrimRatio { ratio } => {
                let mut s = self.lock();
                s.settings.follow_sim_trim_ratio = if ratio.is_finite() { ratio.clamp(0.0, 1.0) } else { 1.0 };
                s.changed();
            }
            Command::SetFlag { flag, on } => {
                let mut s = self.lock();
                let st = &mut s.settings;
                match flag {
                    Flag::FeelSim => st.feel_sim = on,
                    Flag::SendStick => st.send_stick = on,
                    Flag::ApMovesStick => st.ap_moves_stick = on,
                    Flag::LeversToSim => st.levers_to_sim = on,
                    Flag::ReverseSlider => st.reverse_slider = on,
                    Flag::ReverseDial => st.reverse_dial = on,
                    Flag::FlySound => st.fly_sound = on,
                    Flag::ThumbAsHat => st.thumb_as_hat = on,
                    Flag::FollowSimTrim => st.follow_sim_trim = on,
                    Flag::DynPressure => st.dyn_pressure = on,
                    Flag::TravelShrink => st.travel_shrink = on,
                    Flag::BindingsOn => st.bindings_on = on,
                    Flag::RowsLinked => {
                        drop(s);
                        return self.set_rows_linked(on);
                    }
                }
                s.changed();
                if flag == Flag::SendStick && !on {
                    drop(s);
                    self.send(Message::Stick(trim_proto::StickFrame::RELEASED));
                }
            }
            Command::SetSimApButton { button } => {
                let old = {
                    let mut s = self.lock();
                    let old = s.settings.sim_ap_button;
                    s.settings.sim_ap_button = button.filter(|n| (1..=8).contains(n));
                    s.changed();
                    old
                };
                if let Some(n) = old.filter(|o| Some(*o) != button) {
                    self.ap_light(n, false);
                }
                self.lock().sim.ap_shown = None;
            }
            Command::SetBase { param, value } => {
                if param == BaseParam::ForceGate && value == 1 {
                    self.halt_force();
                } else if param == BaseParam::ForceGate {
                    self.resume_force();
                } else {
                    self.set_base(param, value);
                }
            }
            Command::RestoreBase => self.restore_base(),
            Command::CalibrateMotor => self.calibrate_motor(),
            Command::StartTwistCal => crate::twist::start(self),
            Command::FinishTwistCal => crate::twist::finish(self),
            Command::CancelTwistCal => crate::twist::cancel(self),
            Command::FindTravel => {
                let now = self.now();
                let start = { travel::start(&mut self.lock(), now) };
                if start && !self.lock().force_on {
                    self.set_force(true);
                }
            }
            Command::CancelTravel => travel::cancel(&mut self.lock()),
            Command::ResetTravel => {
                let mut s = self.lock();
                s.settings.travel = TravelLimits::default();
                s.changed();
            }
            Command::StartTeaching => {
                let mut s = self.lock();
                let st = &mut *s;
                st.teach.start(&mut st.settings.input_map);
                s.changed();
            }
            Command::TeachOne { key } => {
                let mut s = self.lock();
                if s.connected {
                    s.teach.one(&key);
                }
            }
            Command::SkipTeach => self.lock().teach.skip(),
            Command::BackTeach => {
                let mut s = self.lock();
                let st = &mut *s;
                st.teach.back(&mut st.settings.input_map);
                s.changed();
            }
            Command::StopTeaching => self.lock().teach.stop(),
            Command::SetButtonName { id, name } => {
                let mut s = self.lock();
                if name.is_empty() {
                    s.settings.button_names.remove(&id);
                } else {
                    s.settings.button_names.insert(id, name);
                }
                s.know(id);
                s.changed();
            }
            Command::SetAxisName { axis, name } => {
                let mut s = self.lock();
                if name.is_empty() {
                    s.settings.axis_names.remove(&axis);
                } else {
                    s.settings.axis_names.insert(axis, name);
                }
                s.changed();
            }
            Command::ForgetButton { id } => {
                let mut s = self.lock();
                s.settings.known_buttons.retain(|b| *b != id);
                s.settings.button_names.remove(&id);
                s.changed();
            }
            Command::SetAction { profile, id, action } => {
                let mut s = self.lock();
                let Some(p) = s.settings.profiles.iter_mut().find(|p| p.id == profile) else { return };
                if action == Action::Joystick {
                    p.bindings.remove(&id);
                } else {
                    p.bindings.insert(id, action);
                }
                s.know(id);
                s.changed();
            }
            Command::AddProfile { app_id, name } => {
                let mut s = self.lock();
                if s.settings.profiles.iter().any(|p| p.apps.contains(&app_id)) {
                    return;
                }
                let p = Profile { id: new_id(), name: name.clone(), apps: vec![app_id.clone()], app_names: vec![name], bindings: Default::default() };
                if s.last_app.as_ref().is_some_and(|(id, _)| *id == app_id) {
                    s.active_profile = p.id.clone();
                }
                s.settings.profiles.push(p);
                s.changed();
            }
            Command::DeleteProfile { id } => {
                let mut s = self.lock();
                let Some(i) = s.settings.profiles.iter().position(|p| p.id == id).filter(|i| *i > 0) else { return };
                s.settings.profiles.remove(i);
                if s.active_profile == id {
                    s.active_profile = s.settings.profiles[0].id.clone();
                }
                s.changed();
            }
            Command::UpdateProfile { profile } => {
                let mut s = self.lock();
                if let Some(p) = s.settings.profiles.iter_mut().find(|p| p.id == profile.id) {
                    *p = profile;
                    s.changed();
                }
            }
            Command::FrontmostApp { id, name } => {
                let mut s = self.lock();
                let p = crate::bindings::profile_for_app(&s.settings.profiles, &id);
                s.last_app = Some((id, name));
                if p != s.active_profile {
                    s.active_profile = p;
                    s.config_rev += 1;
                }
            }
            Command::ReadLights => self.read_lights(),
            Command::SetKeyColor { button, color } => self.set_key_color(button, color),
            Command::SetAllKeys { color } => self.set_all_keys(color),
            Command::SetRowEffect { row, effect } => self.set_row_effect(row, effect),
            Command::SetRowBrightness { row, value } => self.set_row_brightness(row, value),
            Command::SetPressLight { button, light } => self.set_press_light(button, light),
            Command::SetAllPressLights { mode, color } => {
                for n in 1..=8 {
                    self.set_press_light(n, mode.map(|mode| KeyPressLight { mode, color }));
                }
            }
            Command::SetGrip { part, light } => self.set_grip(part, light),
            Command::SetInput { key, id } => {
                let mut s = self.lock();
                if key.is_empty() || key.len() > 24 {
                    return;
                }
                match id {
                    Some(id) => {
                        s.settings.input_map.retain(|_, v| *v != id);
                        s.settings.input_map.insert(key, id);
                        s.know(id);
                    }
                    None => {
                        s.settings.input_map.remove(&key);
                    }
                }
                s.changed();
            }
            Command::HandOver { to_game } => {
                let was = std::mem::replace(&mut self.lock().handed_over, to_game);
                if was != to_game {
                    self.device.hand_over(to_game);
                    crate::log(if to_game { "force: handed to the game (DCS)" } else { "force: the game closed; Trim drives force again" });
                    if !to_game {
                        self.take_back_force();
                    }
                }
            }
            Command::SetRecording { on } => {
                let mut s = self.lock();
                if !on {
                    if let Some(r) = s.recorder.take() {
                        crate::log(&format!("record: stopped ({} lines) {}", r.lines, r.file.display()));
                    }
                } else if s.recorder.is_none() {
                    let name = if s.live_now { s.sim.latest.as_ref().map(|d| d.title.clone()).unwrap_or_default() } else { "no-sim".into() };
                    match crate::recorder::Recorder::start(&self.log_dir.join("recordings"), &name) {
                        Ok(r) => {
                            crate::log(&format!("record: started {}", r.file.display()));
                            s.recorder = Some(r);
                        }
                        Err(e) => crate::log(&format!("record: can't start ({e})")),
                    }
                }
            }
            Command::SimEvent { name, value } => self.send(Message::Event(SimEvent::new(name, value))),
        }
    }

    // ---- force ----------------------------------------------------------------------------------------------

    pub fn set_force(&self, on: bool) {
        if !on {
            self.stop_effects();
            let mut s = self.lock();
            s.force_on = false;
            s.force_error = self.device.ffb_status().error;
            return;
        }
        let strength = {
            let s = self.lock();
            // never reset the base under a game that drives it, after Stop force, or while it calibrates
            if !s.force_allowed() {
                return;
            }
            s.settings.feel.strength
        };
        self.device.enable_force(strength);
        let mut s = self.lock();
        // Stop force (or a calibration, or a hand-over) may have come in while the base was enabling: it wins
        if !s.force_allowed() {
            drop(s);
            self.stop_effects();
            return;
        }
        s.force_on = true;
        s.force_error = self.device.ffb_status().error;
    }

    /// DCS closed while Trim's force was on: trim-base's hand-over disabled the channel, so enable it again as on a
    /// fresh start (Device Reset, re-armed by take_back); trim-feel's envelope ramps the force back in.
    fn take_back_force(&self) {
        let strength = {
            let s = self.lock();
            if !s.force_on || !s.force_allowed() {
                return;
            }
            s.settings.feel.strength
        };
        self.device.enable_force(strength);
        crate::log("force: re-enabled after the game (ramps back in)");
        let mut s = self.lock();
        if !s.force_allowed() {
            s.force_on = false;
            drop(s);
            self.stop_effects();
        }
    }

    pub fn stop_force(&self) {
        self.stop_effects();
        self.lock().force_on = false;
    }

    /// Stops Trim's effects, except while a game drives the base: trim-base's hand-over already freed Trim's own
    /// effects, and a Stop All would cut the game's (DCS's DirectInput) force too. Only Stop force (Ctrl+.) sends
    /// Stop All regardless.
    pub fn stop_effects(&self) {
        if !self.lock().handed_over {
            self.device.stop_all();
        }
    }

    /// The emergency stop: Trim's effects off and the gate closed at once (no debounce). The halt flag goes up
    /// first and force_on down in the same breath, so nothing that switches force on in between (the DCS relay,
    /// live MSFS) can leave it on.
    pub fn halt_force(&self) {
        {
            let mut s = self.lock();
            s.halt = true;
            s.force_on = false;
        }
        // the one stop that also cuts a game's force: the pilot asked for everything off
        self.device.stop_all();
        self.writer.cancel("base:forceGate");
        self.lock().base.insert(BaseParam::ForceGate, 1);
        crate::log("force: stopped (Stop force)");
        if !self.device.set(BaseParam::ForceGate, 1) {
            self.lock().base_error = Some("The base didn't confirm the stop. Switch it off if it keeps pushing.".into());
        }
    }

    /// The pilot's Resume after Stop force: the only thing that clears the halt.
    pub fn resume_force(self: &Arc<Self>) {
        self.lock().halt = false;
        crate::log("force: resumed (it ramps back in)");
        self.set_base(BaseParam::ForceGate, 0);
    }

    // ---- the base's own settings ------------------------------------------------------------------------------

    /// Shows the new value at once; writes it ~120 ms after the last change (read back by trim-base).
    pub fn set_base(self: &Arc<Self>, p: BaseParam, value: i32) {
        let (lo, hi) = p.range();
        let value = value.clamp(lo, hi);
        self.lock().base.insert(p, value);
        let me = self.clone();
        self.writer.schedule(&format!("base:{}", p.key()), Duration::from_millis(120), move || {
            let ok = me.device.set(p, value);
            me.lock().base_error = (!ok).then(|| "The base didn't take that change. Try again.".to_string());
        });
    }

    pub fn restore_base(self: &Arc<Self>) {
        let todo: Vec<(BaseParam, i32)> = {
            let s = self.lock();
            s.settings
                .base_original
                .iter()
                .filter_map(|(k, v)| Some((BaseParam::from_key(k)?, *v)))
                .filter(|(p, v)| s.base.get(p) != Some(v))
                .filter(|(p, _)| !matches!(p, BaseParam::ForceGate | BaseParam::WorkMode | BaseParam::ShifterLayout))
                .collect()
        };
        for (p, v) in todo {
            self.set_base(p, v);
        }
    }

    /// The base appeared: open its settings port, retrying for ~30 s (right after power-on it is still measuring
    /// its travel and the port doesn't answer).
    pub fn open_base(self: &Arc<Self>) {
        let me = self.clone();
        let _ = std::thread::Builder::new().name("trim base open".into()).spawn(move || {
            for attempt in 0..16 {
                if me.stop.load(Ordering::SeqCst) || !me.lock().connected {
                    return;
                }
                if me.device.open_serial() {
                    me.base_opened();
                    return;
                }
                me.lock().serial_ready = false;
                if attempt < 15 {
                    me.lock().base_error = Some("Waiting for the base's settings port…".into());
                    std::thread::sleep(Duration::from_secs(2));
                } else {
                    me.lock().base_error = Some("Couldn't reach the base's settings port.".into());
                }
            }
        });
    }

    fn base_opened(self: &Arc<Self>) {
        let mut values = std::collections::HashMap::new();
        for p in BaseParam::ALL {
            if let Some(v) = self.device.get(p) {
                values.insert(p, v);
            }
        }
        let info = self.device.info();
        let travel = self.device.travel_settings();
        let empty = values.is_empty();
        let rest: Vec<BaseParam> = [BaseParam::RestRoll, BaseParam::RestPitch]
            .into_iter()
            .filter(|p| values.get(p).copied().unwrap_or(100) != 100)
            .collect();
        // Stop force survives the port (re)opening: a base that came back with its gate open is closed again
        let reclose = self.lock().halt && values.get(&BaseParam::ForceGate) != Some(&1);
        if reclose && self.device.set(BaseParam::ForceGate, 1) {
            values.insert(BaseParam::ForceGate, 1);
        }
        {
            let mut s = self.lock();
            s.travel_settings = travel;
            s.base = values.clone();
            s.base_info = info;
            s.serial_ready = !empty;
            s.base_error = empty.then(|| "The base didn't answer.".to_string());
            if s.settings.base_original.is_empty() && !empty {
                s.settings.base_original = values.iter().map(|(p, v)| (p.key().to_string(), *v)).collect();
                s.changed();
            }
        }
        if !empty {
            self.read_lights();
        }
        // the old trim pad wrote MOZA's "initial position compensation", which isn't a trim: back to 100
        for p in rest {
            self.set_base(p, 100);
        }
        // every 5 s: the base's info, and the travel log
        let me = self.clone();
        let _ = std::thread::Builder::new().name("trim base info".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            if me.stop.load(Ordering::SeqCst) || !me.lock().serial_ready {
                return;
            }
            me.write_travel_log();
            let i = me.device.info();
            if !i.firmware.is_empty() {
                me.lock().base_info = i;
            }
        });
    }

    pub fn close_base(&self) {
        self.lock().serial_ready = false;
        let d = self.device.clone();
        std::thread::spawn(move || d.close_serial());
    }

    /// base-travel.txt: the travel settings plus how far each stick axis has gone this session.
    fn write_travel_log(&self) {
        let (settings, ranges) = {
            let s = self.lock();
            (s.travel_settings.clone(), s.axis_range)
        };
        let mut lines = vec![crate::clock(), settings, String::new()];
        for (i, name) in [(0, "roll"), (1, "pitch")] {
            if let Some((lo, hi)) = ranges[i] {
                let f = |v: u16| (v as f64 - 32767.5) / 32767.5;
                lines.push(format!("{name} reached {:.3} … {:.3} (raw {lo} … {hi})", f(lo), f(hi)));
            }
        }
        let _ = std::fs::create_dir_all(&self.log_dir);
        let _ = std::fs::write(self.log_dir.join("base-travel.txt"), lines.join("\n"));
    }

    /// Runs the base's motor calibration and follows its progress. About a minute; the stick moves itself.
    pub fn calibrate_motor(self: &Arc<Self>) {
        {
            let mut s = self.lock();
            if !s.serial_ready || s.calibration_progress.is_some() {
                return;
            }
            s.calibration_progress = Some(0);
            s.calibration_note = None;
        }
        self.stop_force();
        let me = self.clone();
        std::thread::spawn(move || {
            let started = Instant::now();
            me.device.start_motor_calibration();
            let (mut last, mut misses) = (0, 0);
            while started.elapsed() < Duration::from_secs(120) {
                std::thread::sleep(Duration::from_millis(500));
                let Some(p) = me.device.motor_calibration_progress() else {
                    misses += 1;
                    if misses > 10 {
                        break;
                    }
                    continue;
                };
                misses = 0;
                last = p;
                me.lock().calibration_progress = Some(p.min(100));
                if p >= 100 {
                    break;
                }
            }
            let secs = started.elapsed().as_secs();
            let mut s = me.lock();
            s.calibration_progress = None;
            s.calibration_note = Some(if last >= 100 {
                format!("Motor calibrated in {secs} s.")
            } else if last == 0 {
                "The base didn't start calibrating. Nothing changed.".into()
            } else {
                format!("Calibration stopped at {last}%. Run it again with the stick free.")
            });
        });
    }

    // ---- lights ---------------------------------------------------------------------------------------------

    /// Reads every light on the base and grip.
    pub fn read_lights(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::spawn(move || {
            let d = &me.device;
            let mut keys = [None; 8];
            for n in 1..=8u8 {
                keys[n as usize - 1] = d.key_color(n);
            }
            let effects = [1u8, 2].map(|s| d.row(105, s).and_then(RowEffect::from_raw));
            let brightness = [1u8, 2].map(|s| d.row(103, s));
            let grip = [0u8, 1].map(|part| d.grip_light(part));
            let mut s = me.lock();
            s.lights.ready = keys.iter().any(|k| k.is_some()) || grip.iter().any(|g| g.is_some());
            s.lights.key_colors = keys;
            s.lights.row_effects = effects;
            s.lights.row_brightness = brightness;
            s.lights.grip = grip;
        });
    }

    /// Coalesces fast changes into one write per target, off the loop and the UI.
    fn debounce_light(self: &Arc<Self>, key: &str, delay_ms: u64, work: impl FnOnce(&dyn Device) -> bool + Send + 'static) {
        let me = self.clone();
        self.writer.schedule(&format!("light:{key}"), Duration::from_millis(delay_ms), move || {
            let ok = work(&*me.device);
            me.lock().lights.note = (!ok).then(|| "The stick didn't confirm that change. Try again.".to_string());
        });
    }

    pub fn set_key_color(self: &Arc<Self>, n: u8, c: Rgb) {
        if !(1..=8).contains(&n) {
            return;
        }
        {
            let mut s = self.lock();
            s.lights.key_colors[n as usize - 1] = Some(c);
            s.lights.toggled.remove(&n);
        }
        self.debounce_light(&format!("key{n}"), 80, move |d| d.set_key_color(n, c));
    }

    pub fn set_all_keys(self: &Arc<Self>, c: Rgb) {
        {
            let mut s = self.lock();
            s.lights.key_colors = [Some(c); 8];
            s.lights.toggled.clear();
        }
        self.debounce_light("keys", 80, move |d| d.set_all_keys(c) && d.key_color(1) == Some(c) && d.key_color(5) == Some(c));
    }

    pub fn set_row_effect(self: &Arc<Self>, row: u8, e: RowEffect) {
        if row > 1 {
            return;
        }
        if self.lock().settings.rows_linked {
            return self.set_both_rows(e);
        }
        self.lock().lights.row_effects[row as usize] = Some(e);
        // flowing needs the flowing style; everything else changes brightness
        self.debounce_light(&format!("rowfx{row}"), 80, move |d| {
            d.set_row(104, row + 1, if e == RowEffect::Flowing { 0 } else { 1 }) && d.set_row(105, row + 1, e.raw())
        });
    }

    /// One command for both rows, so breathing, blinking and flowing run in step.
    fn set_both_rows(self: &Arc<Self>, e: RowEffect) {
        self.lock().lights.row_effects = [Some(e); 2];
        self.debounce_light("rowfx", 80, move |d| {
            d.set_row(104, 0, if e == RowEffect::Flowing { 0 } else { 1 }) && d.set_row(105, 0, e.raw())
        });
    }

    pub fn set_rows_linked(self: &Arc<Self>, on: bool) {
        let (e, b) = {
            let mut s = self.lock();
            s.settings.rows_linked = on;
            s.changed();
            (s.lights.row_effects[0], s.lights.row_brightness[0])
        };
        if !on {
            return;
        }
        // bring row 2 in line with row 1, and restart both together
        self.set_both_rows(e.unwrap_or(RowEffect::Steady));
        if let Some(b) = b {
            self.set_row_brightness(0, b);
        }
    }

    pub fn set_row_brightness(self: &Arc<Self>, row: u8, v: i32) {
        if row > 1 {
            return;
        }
        let v = v.clamp(0, 15);
        if self.lock().settings.rows_linked {
            self.lock().lights.row_brightness = [Some(v); 2];
            return self.debounce_light("rowbr", 80, move |d| d.set_row(103, 0, v));
        }
        self.lock().lights.row_brightness[row as usize] = Some(v);
        self.debounce_light(&format!("rowbr{row}"), 80, move |d| d.set_row(103, row + 1, v));
    }

    /// A HID button went down: its base button's press light, if it has one.
    pub fn key_light_pressed(self: &Arc<Self>, hid: u32) {
        let w = {
            let mut s = self.lock();
            if !s.lights.ready {
                return;
            }
            let Some(n) = crate::teach::base_button(&s.settings.input_map, hid) else { return };
            let (Some(l), Some(normal)) = (s.settings.key_press_lights.get(&n).cloned(), s.lights.key_colors[n as usize - 1]) else { return };
            match l.mode {
                PressMode::Held => (n, l.color),
                PressMode::Toggle => {
                    let on = !s.lights.toggled.remove(&n);
                    if on {
                        s.lights.toggled.insert(n);
                    }
                    (n, if on { l.color } else { normal })
                }
            }
        };
        self.write_key(w.0, w.1);
    }

    pub fn key_light_released(self: &Arc<Self>, hid: u32) {
        let w = {
            let s = self.lock();
            if !s.lights.ready {
                return;
            }
            let Some(n) = crate::teach::base_button(&s.settings.input_map, hid) else { return };
            match (s.settings.key_press_lights.get(&n), s.lights.key_colors[n as usize - 1]) {
                (Some(l), Some(normal)) if l.mode == PressMode::Held => (n, normal),
                _ => return,
            }
        };
        self.write_key(w.0, w.1);
    }

    /// One write per LED, no read-back; fast changes to the same button merge.
    fn write_key(self: &Arc<Self>, n: u8, c: Rgb) {
        self.debounce_light(&format!("press{n}"), 5, move |d| {
            d.send_key_color(n, c);
            true
        });
    }

    /// The sim's autopilot on a base button: green while engaged, the button's own colour otherwise.
    pub fn ap_light(self: &Arc<Self>, n: u8, on: bool) {
        let normal = {
            let s = self.lock();
            if !s.lights.ready || !(1..=8).contains(&n) {
                return;
            }
            s.lights.key_colors[n as usize - 1]
        };
        if let Some(normal) = normal {
            self.write_key(n, if on { AP_GREEN } else { normal });
        }
    }

    pub fn set_press_light(self: &Arc<Self>, n: u8, l: Option<KeyPressLight>) {
        if !(1..=8).contains(&n) {
            return;
        }
        let restore = {
            let mut s = self.lock();
            let toggle = l.as_ref().is_some_and(|l| l.mode == PressMode::Toggle);
            match &l {
                Some(l) => s.settings.key_press_lights.insert(n, l.clone()),
                None => s.settings.key_press_lights.remove(&n),
            };
            s.changed();
            if !toggle && s.lights.toggled.remove(&n) { s.lights.key_colors[n as usize - 1] } else { None }
        };
        if let Some(c) = restore {
            self.write_key(n, c);
        }
    }

    pub fn set_grip(self: &Arc<Self>, part: u8, l: GripLight) {
        let old = {
            let mut s = self.lock();
            let Some(old) = s.lights.grip.get(part as usize).cloned().flatten() else { return };
            s.lights.grip[part as usize] = Some(l.clone());
            old
        };
        self.debounce_light(&format!("grip{part}"), 80, move |d| d.set_grip_light(part, &l, &old));
    }
}
