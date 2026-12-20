//! The base's own settings and lights over its serial port (serial.rs), the Mac's Model+Base.swift and
//! Model+Lights.swift: opened when the stick appears (retrying ~30 s while the base measures its travel), every
//! setting read once and remembered as the original, writes debounced and read back, Stop closing the base's
//! own force gate.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::hid::Stick;
use crate::serial::{key_leds, Info, Param, Serial};
use crate::{data_dir, log};

#[derive(Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct GripLight {
    pub color: [u8; 3],
    pub brightness: u8,
    pub effect: u8,
    pub source: u8,
}

#[derive(Default)]
pub struct BaseState {
    pub ready: bool,
    pub opening: bool,
    pub values: BTreeMap<&'static str, i64>,
    pub original: BTreeMap<String, i64>,
    pub info: Info,
    pub error: Option<String>,
    pub keys: [Option<[u8; 3]>; 8],
    pub row_effect: [Option<u8>; 2],
    pub row_brightness: [Option<u8>; 2],
    pub grip: [Option<GripLight>; 2],
    pub lights_ready: bool,
    pub light_note: Option<String>,
    pub calibration: Option<i64>,
    pub calibration_note: Option<String>,
}

pub struct Base {
    pub serial: Arc<Serial>,
    pub state: Mutex<BaseState>,
    /// Stop pressed: the gate stays closed until Resume.
    halted: AtomicBool,
    generations: Mutex<HashMap<String, u64>>,
    next_gen: AtomicU64,
    toggled: Mutex<HashSet<u8>>,
}

fn originals_path() -> std::path::PathBuf {
    data_dir("APPDATA").join("base-original.json")
}

impl Base {
    pub fn new() -> Arc<Base> {
        Arc::new(Base {
            serial: Serial::new(),
            state: Mutex::new(BaseState::default()),
            halted: AtomicBool::new(false),
            generations: Mutex::new(HashMap::new()),
            next_gen: AtomicU64::new(1),
            toggled: Mutex::new(HashSet::new()),
        })
    }

    fn st(&self) -> std::sync::MutexGuard<'_, BaseState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn ready(&self) -> bool {
        self.st().ready
    }

    /// Follows the stick: opens the settings port when it appears, closes it when it goes, refreshes the
    /// base's info every 5 s.
    pub fn start(self: &Arc<Self>, stick: Arc<Stick>) {
        let me = self.clone();
        std::thread::Builder::new()
            .name("base".into())
            .spawn(move || {
                let mut attempts = 0u32;
                let mut info_at = Instant::now();
                loop {
                    let connected = stick.connected.load(Ordering::SeqCst);
                    let open = me.serial.is_open();
                    if !connected {
                        if open || me.ready() {
                            me.serial.close();
                            let mut s = me.st();
                            s.ready = false;
                            s.lights_ready = false;
                            s.error = None;
                        }
                        attempts = 0;
                    } else if !open {
                        if me.ready() {
                            me.st().ready = false;
                            log("base: the settings port closed");
                            attempts = 0;
                        }
                        if attempts < 15 {
                            attempts += 1;
                            me.st().opening = true;
                            if me.serial.open() {
                                me.st().opening = false;
                                me.read_all();
                            } else {
                                let mut s = me.st();
                                s.opening = attempts < 15;
                                s.error = Some(if attempts < 15 {
                                    "Waiting for the base's settings port…".into()
                                } else {
                                    "Couldn't reach the base's settings port. Is MOZA Cockpit holding it?".into()
                                });
                            }
                        }
                    } else if info_at.elapsed() > Duration::from_secs(5) && me.st().calibration.is_none() {
                        info_at = Instant::now();
                        let i = me.serial.info();
                        if !i.firmware.is_empty() {
                            me.st().info = i;
                        }
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
            })
            .ok();
    }

    fn read_all(&self) {
        let mut values = BTreeMap::new();
        for p in Param::ALL {
            if let Some(v) = self.serial.get(p) {
                values.insert(p.key(), v);
            }
        }
        let info = self.serial.info();
        log(&format!(
            "base: firmware {} temp {:?} calibration {:?}; {}",
            info.firmware,
            info.mcu_temp,
            info.calibration,
            values.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")
        ));
        // the first values ever read are the originals Restore goes back to
        let original: BTreeMap<String, i64> = match std::fs::read(originals_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            Some(o) => o,
            None => {
                let o: BTreeMap<String, i64> = values.iter().map(|(k, v)| (k.to_string(), *v)).collect();
                if !o.is_empty() {
                    let _ = std::fs::write(originals_path(), serde_json::to_vec_pretty(&o).unwrap_or_default());
                }
                o
            }
        };
        let halted = self.halted.load(Ordering::SeqCst);
        {
            let mut s = self.st();
            s.ready = !values.is_empty();
            s.error = if values.is_empty() { Some("The base didn't answer.".into()) } else { None };
            s.values = values;
            s.original = original;
            s.info = info;
        }
        // Stop was pressed before the port opened: close the gate now
        if halted {
            self.write(Param::ForceGate, 1, 0);
        }
        self.read_lights();
    }

    // ---- settings ----

    /// Runs `work` after `delay` unless another call with the same key came in meanwhile.
    fn later(self: &Arc<Self>, key: String, delay: Duration, work: impl FnOnce(&Arc<Base>) + Send + 'static) {
        let g = self.next_gen.fetch_add(1, Ordering::SeqCst);
        self.generations.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone(), g);
        let me = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            if me.generations.lock().unwrap_or_else(|e| e.into_inner()).get(&key) == Some(&g) {
                work(&me);
            }
        });
    }

    fn write(&self, p: Param, v: i64, _delay_ms: u64) -> bool {
        let me_halted = &self.halted;
        let ok = if p == Param::ForceGate {
            self.serial.set(p, v)
        } else {
            self.serial.set_safely(p, v, || !me_halted.load(Ordering::SeqCst))
        };
        let mut s = self.st();
        if ok {
            s.values.insert(p.key(), v);
            s.error = None;
        } else {
            s.error = Some(if p == Param::ForceGate && v == 1 {
                "The base didn't confirm the stop. Switch it off if it keeps pushing.".into()
            } else {
                "The base didn't take that change. Try again.".into()
            });
            // show what it really holds
            if let Some(real) = self.serial.get(p) {
                s.values.insert(p.key(), real);
            }
        }
        ok
    }

    /// Shows the new value at once; writes it ~120 ms after the last change, then reads it back.
    pub fn set(self: &Arc<Self>, p: Param, v: i64) {
        if !self.ready() {
            return;
        }
        let (lo, hi) = p.range();
        let v = v.clamp(lo, hi);
        self.st().values.insert(p.key(), v);
        self.later(format!("param.{}", p.key()), Duration::from_millis(120), move |me| {
            me.write(p, v, 0);
        });
    }

    /// The emergency stop's second half: the base's own output gate, closed at once (no debounce).
    pub fn halt(self: &Arc<Self>) {
        self.halted.store(true, Ordering::SeqCst);
        if !self.ready() {
            return;
        }
        self.generations.lock().unwrap_or_else(|e| e.into_inner()).remove("param.force_gate");
        self.st().values.insert(Param::ForceGate.key(), 1);
        let me = self.clone();
        std::thread::spawn(move || {
            me.write(Param::ForceGate, 1, 0);
        });
    }

    pub fn resume(self: &Arc<Self>) {
        self.halted.store(false, Ordering::SeqCst);
        if self.ready() {
            self.set(Param::ForceGate, 0);
        }
    }

    pub fn gate_closed(&self) -> bool {
        self.st().values.get(Param::ForceGate.key()) == Some(&1)
    }

    /// Back to the values read the first time Trim met this base (not the gate, work mode).
    pub fn restore(self: &Arc<Self>) {
        let (orig, now) = {
            let s = self.st();
            (s.original.clone(), s.values.clone())
        };
        for (k, v) in orig {
            let Some(p) = Param::from_key(&k) else { continue };
            if matches!(p, Param::ForceGate | Param::WorkMode) || now.get(p.key()) == Some(&v) {
                continue;
            }
            self.set(p, v);
        }
    }

    /// Runs the base's motor calibration and follows it. About a minute; the stick moves by itself.
    pub fn calibrate(self: &Arc<Self>, before: impl FnOnce() + Send + 'static) {
        {
            let mut s = self.st();
            if !s.ready || s.calibration.is_some() {
                return;
            }
            s.calibration = Some(0);
            s.calibration_note = None;
        }
        let me = self.clone();
        std::thread::spawn(move || {
            before();
            log("base: motor calibration started (asked for in the window)");
            let started = Instant::now();
            let (mut last, mut misses) = (0i64, 0);
            if me.serial.start_motor_calibration() {
                while started.elapsed() < Duration::from_secs(120) {
                    std::thread::sleep(Duration::from_millis(500));
                    let Some(p) = me.serial.motor_calibration_progress() else {
                        misses += 1;
                        if misses > 10 {
                            break;
                        }
                        continue;
                    };
                    misses = 0;
                    last = p;
                    me.st().calibration = Some(p.min(100));
                    if p >= 100 {
                        break;
                    }
                }
            }
            let secs = started.elapsed().as_secs();
            let note = if last >= 100 {
                format!("Motor calibrated in {secs} s.")
            } else if last == 0 {
                "The base didn't start calibrating. Nothing changed.".into()
            } else {
                format!("Calibration stopped at {last}%. Run it again with the stick free.")
            };
            log(&format!("base: {note}"));
            let mut s = me.st();
            s.calibration = None;
            s.calibration_note = Some(note);
        });
    }

    // ---- lights ----

    pub fn read_lights(&self) {
        let mut keys = [None; 8];
        for n in 1..=8u8 {
            let (strip, leds) = key_leds(n);
            keys[n as usize - 1] = self.serial.base_led(strip, leds[0]);
        }
        let row_effect = [self.serial.base_row(105, 1), self.serial.base_row(105, 2)];
        let row_brightness = [self.serial.base_row(103, 1), self.serial.base_row(103, 2)];
        let mut grip = [None, None];
        for part in 0..2u8 {
            let Some(c) = self.serial.grip_light(99, part).filter(|c| c.len() >= 3) else { continue };
            let mut l = GripLight { color: [c[0], c[1], c[2]], brightness: 15, effect: 1, source: 0 };
            if let Some(v) = self.serial.grip_light(98, part).and_then(|v| v.first().copied()) {
                l.brightness = v;
            }
            if let Some(v) = self.serial.grip_light(100, part).and_then(|v| v.first().copied()) {
                l.effect = v;
            }
            if let Some(v) = self.serial.grip_light(101, part).and_then(|v| v.first().copied()) {
                l.source = v;
            }
            grip[part as usize] = Some(l);
        }
        let mut s = self.st();
        s.lights_ready = keys.iter().any(|k| k.is_some()) || grip.iter().any(|g| g.is_some());
        s.keys = keys;
        s.row_effect = row_effect;
        s.row_brightness = row_brightness;
        s.grip = grip;
    }

    fn light_result(&self, ok: bool) {
        self.st().light_note = if ok { None } else { Some("The stick didn't confirm that change. Try again.".into()) };
    }

    pub fn set_key(self: &Arc<Self>, n: u8, c: [u8; 3]) {
        if !(1..=8).contains(&n) {
            return;
        }
        self.st().keys[n as usize - 1] = Some(c);
        self.toggled.lock().unwrap_or_else(|e| e.into_inner()).remove(&n);
        self.later(format!("key{n}"), Duration::from_millis(80), move |me| {
            let (strip, leds) = key_leds(n);
            let ok = leds.iter().all(|l| me.serial.set_base_led(strip, *l, c));
            me.light_result(ok);
        });
    }

    pub fn set_all_keys(self: &Arc<Self>, c: [u8; 3]) {
        self.st().keys = [Some(c); 8];
        self.toggled.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.later("keys".into(), Duration::from_millis(80), move |me| {
            me.serial.set_base_led(1, 0, c);
            me.serial.set_base_led(2, 0, c);
            let ok = me.serial.base_led(1, 1) == Some(c) && me.serial.base_led(2, 1) == Some(c);
            me.light_result(ok);
        });
    }

    /// row 0 or 1, or None for both rows in one command (their effects start together).
    pub fn set_row_effect(self: &Arc<Self>, row: Option<usize>, e: u8) {
        if e > 5 {
            return;
        }
        {
            let mut s = self.st();
            match row {
                Some(r) if r < 2 => s.row_effect[r] = Some(e),
                _ => s.row_effect = [Some(e); 2],
            }
        }
        let strip = row.map(|r| r as u8 + 1).unwrap_or(0);
        self.later(format!("rowfx{strip}"), Duration::from_millis(80), move |me| {
            // flowing needs the flowing style; everything else changes brightness
            let ok = me.serial.set_base_row(104, strip, if e == 3 { 0 } else { 1 }) && me.serial.set_base_row(105, strip, e);
            me.light_result(ok);
        });
    }

    pub fn set_row_brightness(self: &Arc<Self>, row: Option<usize>, v: u8) {
        let v = v.min(15);
        {
            let mut s = self.st();
            match row {
                Some(r) if r < 2 => s.row_brightness[r] = Some(v),
                _ => s.row_brightness = [Some(v); 2],
            }
        }
        let strip = row.map(|r| r as u8 + 1).unwrap_or(0);
        self.later(format!("rowbr{strip}"), Duration::from_millis(80), move |me| {
            let ok = me.serial.set_base_row(103, strip, v);
            me.light_result(ok);
        });
    }

    pub fn set_grip(self: &Arc<Self>, part: usize, l: GripLight) {
        let old = {
            let mut s = self.st();
            let Some(old) = s.grip.get(part).copied().flatten() else { return };
            s.grip[part] = Some(l);
            old
        };
        let p = part as u8;
        self.later(format!("grip{part}"), Duration::from_millis(80), move |me| {
            let mut ok = true;
            if l.color != old.color {
                ok &= me.serial.set_grip_light(99, p, &l.color);
            }
            if l.brightness != old.brightness {
                ok &= me.serial.set_grip_light(98, p, &[l.brightness.min(15)]);
            }
            if l.effect != old.effect {
                ok &= me.serial.set_grip_light(100, p, &[l.effect.min(3)]);
            }
            if l.source != old.source {
                ok &= me.serial.set_grip_light(101, p, &[l.source.min(2)]);
            }
            me.light_result(ok);
        });
    }

    /// A press light or the autopilot light: one write per LED, merged if the same key changes again at once.
    fn write_key(self: &Arc<Self>, n: u8, c: [u8; 3]) {
        self.later(format!("press{n}"), Duration::from_millis(5), move |me| {
            let (strip, leds) = key_leds(n);
            for l in leds {
                me.serial.send_base_led(strip, l, c);
            }
        });
    }

    fn normal(&self, n: u8) -> Option<[u8; 3]> {
        let s = self.st();
        if !s.lights_ready {
            return None;
        }
        s.keys.get(n as usize - 1).copied().flatten()
    }

    /// Base button n went down or up, with its press-light setting.
    pub fn key_light(self: &Arc<Self>, n: u8, down: bool, l: &PressLight) {
        let Some(normal) = self.normal(n) else { return };
        match l.mode.as_str() {
            "held" => self.write_key(n, if down { l.color } else { normal }),
            "toggle" if down => {
                let on = {
                    let mut t = self.toggled.lock().unwrap_or_else(|e| e.into_inner());
                    if !t.remove(&n) {
                        t.insert(n);
                        true
                    } else {
                        false
                    }
                };
                self.write_key(n, if on { l.color } else { normal });
            }
            _ => {}
        }
    }

    /// The sim's autopilot on a base button: green while it's engaged, the button's own colour otherwise.
    pub fn autopilot_light(self: &Arc<Self>, n: u8, on: bool) {
        if let Some(normal) = self.normal(n) {
            self.write_key(n, if on { [40, 255, 70] } else { normal });
        }
    }

    pub fn json(&self) -> Value {
        let s = self.st();
        let moved = [Param::RestRoll, Param::RestPitch].iter().any(|p| s.values.get(p.key()).map_or(false, |v| *v != 100));
        let changed = s.original.iter().any(|(k, v)| k != "force_gate" && k != "work_mode" && s.values.get(k.as_str()).map_or(false, |x| x != v));
        json!({
            "ready": s.ready,
            "opening": s.opening,
            "port": self.serial.port_name(),
            "values": s.values,
            "original": s.original,
            "changed": changed,
            "rest_moved": moved,
            "info": s.info,
            "error": s.error,
            "lights": {
                "ready": s.lights_ready,
                "keys": s.keys,
                "row_effect": s.row_effect,
                "row_brightness": s.row_brightness,
                "grip": s.grip,
                "note": s.light_note,
            },
            "calibration": s.calibration,
            "calibration_note": s.calibration_note,
            "toggled": self.toggled.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect::<Vec<_>>(),
        })
    }
}

/// What a base button's light does on a press: light up while held, or switch colour each press.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct PressLight {
    pub mode: String,
    pub color: [u8; 3],
}
