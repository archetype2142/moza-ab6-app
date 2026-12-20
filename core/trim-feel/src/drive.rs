//! Drive: a small car for the base as a gear shifter (MOZA's shifter mode: the base's own firmware makes the gates
//! and detents, and the gear arrives as a held button). The car, its engine and gearbox, and what it puts through
//! the lever: the engine's shake, the road, the limiter, grinding a gear, a clunk as a gear goes in.
//!
//! Everything here is vibration around zero. The lever's position belongs to the base's gates, so nothing here
//! ever leans on it with a steady push.

use crate::rng::Rng;
use crate::v2::{clamp, clamp01, V2};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// What the driver does this tick.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DriveInput {
    /// 0…1.
    pub throttle: f64,
    /// 0…1.
    pub brake: f64,
    /// The clutch pedal: 0 up (engaged) … 1 down.
    pub clutch: f64,
    /// The car works the clutch itself (pulling away, changing gear, stopping).
    pub auto_clutch: bool,
    /// The lever: -1 reverse, 0 neutral, 1…8.
    pub lever: i8,
    /// Forward gears in the base's layout (5…8).
    pub gears: u8,
    /// Counts up each time the driver turns the key; a change starts the engine.
    pub ignition: u32,
    /// Counts up each time the driver asks for the car back at rest.
    pub reset: u32,
    /// The lever's position (stick units, + right, + back), for the direction of a gear's clunk.
    pub stick: [f64; 2],
    /// How hard the lever shakes, 0…2 (1 as made).
    pub shake: f64,
    /// Trim's own gate, for the base in stick mode: the gear comes from where `stick` sits, and `lever` is ignored.
    pub gate: Option<crate::gate::Gate>,
}

impl Default for DriveInput {
    fn default() -> DriveInput {
        DriveInput {
            throttle: 0.0, brake: 0.0, clutch: 0.0, auto_clutch: false, lever: 0, gears: 5, ignition: 0, reset: 0,
            stick: [0.0; 2], shake: 1.0, gate: None,
        }
    }
}

/// What the screens show.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DriveStatus {
    pub rpm: f64,
    pub idle_rpm: f64,
    pub redline_rpm: f64,
    pub max_rpm: f64,
    pub speed_kmh: f64,
    /// The gear actually in (the lever can be in a gear that wouldn't go in: grinding).
    pub gear: i8,
    pub lever: i8,
    pub gears: u8,
    pub engine_on: bool,
    pub cranking: bool,
    pub limiter: bool,
    pub grinding: bool,
    /// How much the clutch is engaged, 0 free … 1 locked.
    pub clutch: f64,
    pub throttle: f64,
    /// The shift lights, 0…1.
    pub shift_light: f64,
    pub distance_m: f64,
    /// The 0–100 km/h run under way (seconds so far).
    pub run_time: Option<f64>,
    pub last_0_100: Option<f64>,
    pub best_0_100: Option<f64>,
    pub last_quarter: Option<f64>,
    pub best_quarter: Option<f64>,
    /// The last gear change: 0…1 and a word on it. `shift_seq` counts them.
    pub shift_quality: f64,
    pub shift_note: String,
    pub shift_seq: u32,
    /// Something that happened (stalled, over-revved, a grind): `event_seq` counts them.
    pub event: String,
    pub event_seq: u32,
    /// How hard the lever is shaking, 0…1, for the screen.
    pub shake: f64,
}

const IDLE: f64 = 880.0;
const REDLINE: f64 = 6800.0;
const LIMITER: f64 = 7000.0;
const STALL: f64 = 380.0;
const FINAL: f64 = 3.9;
const WHEEL_R: f64 = 0.32;
const MASS: f64 = 1350.0;
const ENGINE_I: f64 = 0.18;
const CLUTCH_NM: f64 = 520.0;
const REVERSE: f64 = 3.4;
/// The most the shakes may push, of the force after strength: firm, as the base's own gates hold the lever hard,
/// and always around zero.
pub const CAP: f64 = 1.0;

fn ratios(gears: u8) -> &'static [f64] {
    match gears {
        0..=5 => &[3.50, 2.10, 1.45, 1.10, 0.88],
        6 => &[3.60, 2.19, 1.52, 1.17, 0.95, 0.79],
        7 => &[3.80, 2.40, 1.70, 1.30, 1.05, 0.88, 0.75],
        _ => &[4.20, 2.70, 1.90, 1.45, 1.17, 0.98, 0.84, 0.72],
    }
}

/// Engine torque at full throttle (Nm): a warm 2-litre four.
fn torque(rpm: f64) -> f64 {
    const CURVE: [(f64, f64); 8] =
        [(0.0, 0.40), (1000.0, 0.62), (2000.0, 0.80), (3500.0, 0.95), (4500.0, 1.0), (5500.0, 0.96), (6500.0, 0.85), (7200.0, 0.74)];
    let r = clamp(rpm, 0.0, 7200.0);
    let mut k = CURVE[CURVE.len() - 1].1;
    for w in CURVE.windows(2) {
        if r <= w[1].0 {
            k = w[0].1 + (w[1].1 - w[0].1) * (r - w[0].0) / (w[1].0 - w[0].0);
            break;
        }
    }
    320.0 * k
}

fn rpm_of(w: f64) -> f64 {
    w * 60.0 / (2.0 * PI)
}

fn w_of(rpm: f64) -> f64 {
    rpm * 2.0 * PI / 60.0
}

/// The car, the engine and the lever's shake.
#[derive(Clone, Debug)]
pub struct Drive {
    w_e: f64,
    v: f64,
    gear: i8,
    lever: i8,
    engine_on: bool,
    crank: f64,
    cut: bool,
    grinding: bool,
    grind_for: f64,
    /// The auto clutch's own disengage after a lever change.
    auto_shift: f64,
    auto_e: f64,
    lever_at: f64,
    e: f64,
    /// A gear went in and its quality is judged as the clutch bites.
    judge: Option<(f64, f64)>,
    left_gear_at: f64,
    t: f64,
    ignition: u32,
    reset: u32,
    started: bool,
    // vibration
    phase: f64,
    lim_phase: f64,
    grind_phase: f64,
    road: V2,
    next_joint: f64,
    joint: f64,
    clunk: f64,
    clunk_dir: V2,
    clunk_size: f64,
    stall_shudder: f64,
    /// The car's lurch after a bad gear change: time left and size.
    shunt: f64,
    shunt_size: f64,
    lugging: bool,
    prev_stick: V2,
    stick_vel: V2,
    // runs
    run_from: Option<(f64, f64)>,
    /// The last tick's shake by source: engine, road, gearbox.
    parts: [V2; 3],
    /// Trim's gate: its state, and its last push.
    gate_feel: crate::gate::GateFeel,
    gate_part: V2,
    quarter_done: bool,
    status: DriveStatus,
}

impl Default for Drive {
    fn default() -> Drive {
        Drive {
            w_e: 0.0,
            v: 0.0,
            gear: 0,
            lever: 0,
            engine_on: false,
            crank: 0.0,
            cut: false,
            grinding: false,
            grind_for: 0.0,
            auto_shift: 0.0,
            auto_e: 0.0,
            lever_at: 0.0,
            e: 1.0,
            judge: None,
            left_gear_at: 0.0,
            t: 0.0,
            ignition: 0,
            reset: 0,
            started: false,
            phase: 0.0,
            lim_phase: 0.0,
            grind_phase: 0.0,
            road: V2::default(),
            next_joint: 25.0,
            joint: 0.0,
            clunk: 0.0,
            clunk_dir: V2::new(0.0, 1.0),
            clunk_size: 0.0,
            stall_shudder: 0.0,
            shunt: 0.0,
            shunt_size: 0.0,
            lugging: false,
            prev_stick: V2::default(),
            stick_vel: V2::default(),
            run_from: None,
            parts: [V2::default(); 3],
            gate_feel: Default::default(),
            gate_part: V2::default(),
            quarter_done: false,
            status: DriveStatus { idle_rpm: IDLE, redline_rpm: REDLINE, max_rpm: 8000.0, gears: 5, ..DriveStatus::default() },
        }
    }
}

impl Drive {
    /// The last tick's shake by source: engine (with the starter, limiter and clutch judder), road, gearbox
    /// (grinding, a gear's clunk, a stall).
    pub fn parts(&self) -> [V2; 3] {
        self.parts
    }

    /// The last tick's push from Trim's gate (walls, notches, neutral).
    pub fn gate_part(&self) -> V2 {
        self.gate_part
    }

    pub fn status(&self) -> &DriveStatus {
        &self.status
    }

    fn event(&mut self, s: &str) {
        self.status.event = s.to_string();
        self.status.event_seq = self.status.event_seq.wrapping_add(1);
    }

    fn k(&self, gear: i8, gears: u8) -> f64 {
        let r = ratios(gears);
        match gear {
            -1 => -REVERSE * FINAL,
            g if g >= 1 && (g as usize) <= r.len() => r[g as usize - 1] * FINAL,
            _ => 0.0,
        }
    }

    /// One tick: the car moves on, and the lever's shake comes back (stick units, before strength).
    pub fn step(&mut self, i: &DriveInput, dt: f64, rng: &mut Rng) -> V2 {
        let dt = clamp(dt, 0.0, 0.05);
        // Trim's own gate: the gear from where the stick sits, and the gate's walls and notches
        let mut gate_force = V2::default();
        let mut owned;
        let i = match &i.gate {
            Some(g) => {
                let (gear, f) = self.gate_feel.step(g, i.stick.into(), dt, self.grinding);
                gate_force = f;
                owned = *i;
                owned.lever = gear;
                &owned
            }
            None => {
                self.gate_feel.reset();
                i
            }
        };
        if !self.started {
            // the counters as they stand when Drive starts are the baseline
            // a reset asked before Drive started is old news; a key turned as it starts is the first start
            self.started = true;
            self.reset = i.reset;
            self.prev_stick = i.stick.into();
            self.lever = i.lever;
        }
        self.t += dt;
        let gears = i.gears.clamp(5, 8);
        let lever = if i.lever > gears as i8 { 0 } else { i.lever.max(-1) };
        if i.reset != self.reset {
            self.reset = i.reset;
            let keep = (self.status.best_0_100, self.status.best_quarter, self.status.shift_seq, self.status.event_seq);
            let gate_feel = std::mem::take(&mut self.gate_feel);
            *self = Drive { started: true, ignition: i.ignition, reset: i.reset, lever, prev_stick: i.stick.into(), gate_feel, ..Drive::default() };
            (self.status.best_0_100, self.status.best_quarter, self.status.shift_seq, self.status.event_seq) = keep;
        }
        let stick = if V2::from(i.stick).is_finite() { V2::from(i.stick) } else { self.prev_stick };
        if dt > 0.0 {
            self.stick_vel = self.stick_vel * 0.7 + (stick - self.prev_stick) / dt * 0.3;
        }
        self.prev_stick = stick;

        // the key
        if i.ignition != self.ignition {
            self.ignition = i.ignition;
            if !self.engine_on && self.crank <= 0.0 {
                self.crank = 0.9;
            }
        }

        // the lever and the gearbox
        if lever != self.lever {
            if self.gear != 0 && lever != self.gear {
                self.left_gear_at = self.t;
            }
            self.lever = lever;
            self.lever_at = self.t;
            self.auto_shift = if i.auto_clutch { 0.25 } else { 0.0 };
            if lever == 0 {
                self.gear = 0;
                self.grinding = false;
            }
        }
        let pedal_e = clamp01(((1.0 - clamp01(i.clutch)) - 0.25) / 0.55).powf(1.5);
        if self.lever != self.gear && self.lever != 0 {
            let k_new = self.k(self.lever, gears);
            let w_d = self.v / WHEEL_R * k_new;
            let wrong_way = (self.lever == -1 && self.v > 1.5) || (self.lever > 0 && self.v < -1.5);
            let clutch_down = pedal_e < 0.12 || (i.auto_clutch && self.auto_shift > 0.0) || (i.auto_clutch && self.v.abs() < 0.5);
            let still = !self.engine_on && self.v.abs() < 0.3;
            let matched = (self.w_e - w_d).abs() < 25.0 && i.throttle < 0.4 && self.engine_on;
            if !wrong_way && (clutch_down || still || matched) {
                self.gear = self.lever;
                self.grinding = false;
                self.grind_for = 0.0;
                self.clunk = 0.07;
                self.clunk_size = 0.8;
                let v = self.stick_vel;
                self.clunk_dir = if v.length() > 0.2 { v * (-1.0 / v.length()) } else { V2::new(0.0, 1.0) };
                // over-rev: the new gear would spin the engine far past the limiter
                if self.engine_on && rpm_of(w_d.abs()) > LIMITER + 300.0 {
                    self.event("Over-rev: that gear is too low for this speed");
                    self.clunk_size = 1.0;
                    self.shunt = 0.7;
                    self.shunt_size = 1.0;
                }
                // pulling away isn't a gear change to judge
                if self.v.abs() > 1.0 {
                    self.judge = Some((self.t, if matched && !clutch_down { -1.0 } else { 0.0 }));
                }
            } else if !self.grinding && self.engine_on {
                self.grinding = true;
                self.event(if wrong_way { "Grinding: stop before changing direction" } else { "Grinding: press the clutch to change gear" });
            }
        }
        if self.grinding {
            self.grind_for += dt;
        }
        self.auto_shift = (self.auto_shift - dt).max(0.0);

        // the clutch
        let rpm = rpm_of(self.w_e);
        let mut e = pedal_e;
        if i.auto_clutch {
            let k = self.k(self.gear, gears);
            // on the move, it holds the clutch until the revs meet the new gear (it blips for a downshift)
            if self.auto_shift <= 0.0 && k != 0.0 && self.v.abs() > 4.0 && self.t - self.lever_at < 0.45
                && rpm_of((self.w_e - self.v / WHEEL_R * k).abs()) > 450.0 && self.auto_e < 0.5
            {
                self.auto_shift = 0.004;
            }
            let launching = self.v.abs() < 4.0 && self.gear != 0;
            let mut auto = if self.auto_shift > 0.0 {
                0.0
            } else if launching && self.engine_on {
                // let it bite as the revs rise, and let go before it stalls
                clamp01((rpm - 1050.0) / 1100.0)
            } else {
                1.0
            };
            if self.engine_on && k != 0.0 && rpm < 800.0 && self.v.abs() < 6.0 {
                auto = 0.0;
            }
            // it lets the clutch out over a quarter of a second, as a good foot would
            // (quickly once the revs already match)
            let matched = k != 0.0 && rpm_of((self.w_e - self.v / WHEEL_R * k).abs()) < 450.0 && self.v.abs() > 4.0;
            let ramp = if matched { 0.06 } else { 0.25 };
            self.auto_e = if auto < self.auto_e { auto } else { (self.auto_e + dt / ramp).min(auto) };
            e = e.min(self.auto_e);
        }
        if self.gear == 0 {
            e = 0.0;
        }
        self.e = e;

        // the engine and the car, in small steps
        let k = self.k(self.gear, gears);
        let n = (dt / 0.0005).ceil().max(1.0) as usize;
        let h = dt / n as f64;
        let mut clutch_nm = 0.0;
        for _ in 0..n {
            let rpm = rpm_of(self.w_e);
            if rpm > LIMITER {
                self.cut = true;
            } else if rpm < LIMITER - 250.0 {
                self.cut = false;
            }
            let idle_thr = clamp((IDLE + 120.0 - rpm) / 400.0, 0.0, 0.3);
            let lifted = i.auto_clutch && self.auto_shift > 0.0;
            let blip = if k != 0.0 { clamp01((self.v / WHEEL_R * k - self.w_e) / 60.0) } else { 0.0 };
            // on the move the auto clutch brings the throttle back with the clutch, so the revs don't flare
            let fade = if i.auto_clutch && self.v.abs() > 4.0 && k != 0.0 { self.auto_e } else { 1.0 };
            let thr = if self.engine_on && !self.cut { (if lifted { blip } else { clamp01(i.throttle) * fade }).max(idle_thr) } else { 0.0 };
            let friction = 12.0 + 0.0035 * rpm + 20.0 * (1.0 - thr) * (rpm / 7000.0);
            let starter = if self.crank > 0.0 && rpm < 350.0 { 70.0 } else { 0.0 };
            let te = thr * torque(rpm) - friction * self.w_e.signum() + starter;
            let w_d = self.v / WHEEL_R * k;
            let cap = CLUTCH_NM * e;
            let tc = if k == 0.0 { 0.0 } else { clamp((self.w_e - w_d) * 60.0, -cap, cap) };
            clutch_nm = tc;
            self.w_e = (self.w_e + (te - tc) / ENGINE_I * h).max(0.0);
            let drive = tc * k / WHEEL_R;
            let resist = 160.0 + 0.42 * self.v * self.v + clamp01(i.brake) * 11500.0;
            if self.v.abs() < 0.05 && drive.abs() <= resist {
                self.v = 0.0;
            } else {
                let dir = if self.v.abs() < 0.05 { drive.signum() } else { self.v.signum() };
                self.v += (drive - resist * dir) / MASS * h;
                if self.v.signum() != dir && dir != 0.0 && self.v != 0.0 && drive.abs() <= resist {
                    self.v = 0.0;
                }
            }
        }
        let _ = clutch_nm;
        let rpm = rpm_of(self.w_e);

        // starting and stalling
        if self.crank > 0.0 {
            self.crank -= dt;
            if self.crank <= 0.0 {
                self.engine_on = true;
                self.w_e = self.w_e.max(w_of(IDLE + 300.0));
            }
        }
        if self.engine_on && rpm_of(self.w_e) < STALL {
            self.engine_on = false;
            self.stall_shudder = 0.7;
            self.event("Stalled: press E to start, with the clutch down or in neutral");
        }

        // the gear change's quality, judged as the clutch bites
        if let Some((at, flag)) = self.judge {
            if e > 0.5 || flag < 0.0 || self.t - at > 2.5 {
                self.judge = None;
                let w_d = self.v / WHEEL_R * k;
                let miss = rpm_of((self.w_e - w_d).abs());
                let q = if flag < 0.0 { 1.0 } else { clamp01(1.0 - miss / 2200.0) };
                let gap = at - self.left_gear_at;
                self.status.shift_quality = q;
                self.status.shift_note = if flag < 0.0 {
                    "Clutchless and rev-matched. Show-off.".into()
                } else if q > 0.8 {
                    if gap < 0.45 && self.left_gear_at > 0.0 { "Quick, clean shift".into() } else { "Clean shift".into() }
                } else if q > 0.5 {
                    "A bit of a jolt".into()
                } else {
                    "Rough: let the revs settle or blip the throttle".into()
                };
                self.status.shift_seq = self.status.shift_seq.wrapping_add(1);
                if q < 0.8 && self.v.abs() > 1.0 {
                    // a knock, then the car lurching on its mounts
                    self.clunk = 0.12;
                    self.clunk_size = 0.6 + 0.4 * (1.0 - q);
                    self.clunk_dir = V2::new(0.0, 1.0);
                    self.shunt = 0.6;
                    self.shunt_size = self.shunt_size.max(0.4 + 0.6 * (1.0 - q));
                }
            }
        }

        // runs: 0–100 km/h and the quarter mile, from a standstill
        let kmh = self.v.abs() * 3.6;
        self.status.distance_m += self.v.abs() * dt;
        match self.run_from {
            None if self.v.abs() < 0.3 && i.throttle > 0.1 && self.gear != 0 && self.engine_on => {
                self.run_from = Some((self.t, self.status.distance_m));
                self.quarter_done = false;
                self.status.run_time = Some(0.0);
            }
            Some((t0, d0)) => {
                let el = self.t - t0;
                if self.status.run_time.is_some() {
                    self.status.run_time = Some(el);
                    if kmh >= 100.0 {
                        self.status.last_0_100 = Some(el);
                        if self.status.best_0_100.is_none_or(|b| el < b) {
                            self.status.best_0_100 = Some(el);
                        }
                        self.status.run_time = None;
                    }
                }
                if !self.quarter_done && self.status.distance_m - d0 >= 402.3 {
                    self.quarter_done = true;
                    self.status.last_quarter = Some(el);
                    if self.status.best_quarter.is_none_or(|b| el < b) {
                        self.status.best_quarter = Some(el);
                    }
                }
                if self.v.abs() < 0.3 && (i.throttle < 0.05 || el > 1.0) && el > 0.5 {
                    self.run_from = None;
                    self.status.run_time = None;
                }
            }
            None => {}
        }

        // the lever's shake, by source: engine (with the starter, limiter and clutch judder), road, gearbox
        let mut out = V2::default();
        let mut road_part = V2::default();
        let mut box_part = V2::default();
        let spin = clamp01(rpm / IDLE);
        if self.engine_on || self.w_e > 1.0 {
            let rn = clamp01((rpm - IDLE) / (REDLINE - IDLE));
            let hz = 9.0 + 18.0 * rn;
            self.phase = (self.phase + 2.0 * PI * hz * dt) % (2.0 * PI);
            let rough = if rpm < IDLE + 200.0 { 1.0 } else { 0.0 };
            let mut amp = 0.22 + 0.12 * rough + 0.22 * rn * rn + 0.10 * clamp01(i.throttle);
            if self.gear == 0 {
                amp *= 1.3;
            }
            amp *= spin;
            out += V2::new(self.phase.sin(), 0.45 * (self.phase + 1.3).sin()) * amp;
        }
        if self.crank > 0.0 {
            let c = (self.t * 2.0 * PI * 11.0).sin();
            out += V2::new(0.35 * c, 0.2 * c);
        }
        if self.cut && self.engine_on {
            self.lim_phase = (self.lim_phase + 2.0 * PI * 11.0 * dt) % (2.0 * PI);
            out += V2::new(if self.lim_phase.sin() > 0.0 { 0.55 } else { -0.55 }, 0.0);
        }
        if self.grinding {
            self.grind_phase = (self.grind_phase + 2.0 * PI * (46.0 + 6.0 * rng.uniform()) * dt) % (2.0 * PI);
            let fade = if self.grind_for > 2.0 { 0.5 } else { 1.0 };
            let s = self.grind_phase.sin();
            box_part += V2::new(0.8 * s, 0.5 * (self.grind_phase * 1.5).sin()) * fade + rng.randn2() * 0.1;
        }
        let speed = self.v.abs();
        if speed > 0.3 {
            let level = 0.07 + 0.2 * clamp01(speed / 40.0);
            self.road = self.road * 0.85 + rng.randn2() * (level * 0.15 * 2.4);
            road_part += self.road;
            if self.status.distance_m >= self.next_joint {
                self.next_joint = self.status.distance_m + 22.0 + 8.0 * rng.uniform();
                self.joint = 0.03;
            }
        }
        if self.joint > 0.0 {
            let p = 1.0 - self.joint / 0.03;
            road_part += V2::new(0.0, 0.5 * (p * PI).sin() * clamp01(speed / 15.0));
            self.joint -= dt;
        }
        if self.e > 0.2 && self.e < 0.9 && self.gear != 0 && i.throttle > 0.2 && self.v.abs() < 8.0 {
            out += V2::new(0.0, 0.3 * (self.t * 2.0 * PI * 9.0).sin());
        }
        // lugging: too high a gear for the revs, under load
        let lug = self.engine_on && self.gear > 0 && self.e > 0.9 && rpm < 1400.0 && i.throttle > 0.3;
        if lug {
            if !self.lugging {
                self.event("Lugging: shift down");
            }
            let size = 0.3 + 0.45 * clamp01((1400.0 - rpm) / 500.0);
            box_part += V2::new(0.4, 1.0) * (size * (self.t * 2.0 * PI * 7.0).sin());
        }
        self.lugging = lug;
        if self.shunt > 0.0 {
            let age = 0.6f64.max(self.shunt) - self.shunt;
            box_part += V2::new(0.0, self.shunt_size * (-age * 5.0).exp() * (age * 2.0 * PI * 5.0).sin());
            self.shunt -= dt;
        } else {
            self.shunt_size = 0.0;
        }
        if self.clunk > 0.0 {
            let total = if self.clunk_size > 0.85 { 0.12 } else { 0.07 };
            let p = clamp01(1.0 - self.clunk / total);
            box_part += self.clunk_dir * (self.clunk_size * (p * PI).sin());
            self.clunk -= dt;
        }
        if self.stall_shudder > 0.0 {
            let p = 1.0 - self.stall_shudder / 0.7;
            box_part += V2::new(0.0, 0.9 * (1.0 - p) * (p * 2.0 * PI * 4.0).sin());
            self.stall_shudder -= dt;
        }
        // with Trim's gate the shakes share the force with the gate's walls: gentler, so the lever stays in its slot
        let gain = clamp(i.shake, 0.0, 2.0) * if i.gate.is_some() { 0.4 } else { 1.0 };
        let mut parts = [out * gain, road_part * gain, box_part * gain];
        let total = parts[0] + parts[1] + parts[2];
        let len = total.length();
        let k = if len > CAP { CAP / len } else { 1.0 };
        for p in parts.iter_mut() {
            *p = (*p * k).finite();
        }
        self.parts = parts;
        self.gate_part = gate_force;
        let out = parts[0] + parts[1] + parts[2] + gate_force;

        let st = &mut self.status;
        st.rpm = rpm;
        st.speed_kmh = kmh;
        st.gear = self.gear;
        st.lever = self.lever;
        st.gears = gears;
        st.engine_on = self.engine_on;
        st.cranking = self.crank > 0.0;
        st.limiter = self.cut && self.engine_on;
        st.grinding = self.grinding;
        st.clutch = self.e;
        st.throttle = clamp01(i.throttle);
        st.shift_light = clamp01((rpm - 0.80 * REDLINE) / (0.18 * REDLINE));
        st.shake = clamp01(out.length() / 0.8);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(d: &mut Drive, i: &DriveInput, secs: f64) -> f64 {
        let mut rng = Rng::new(3);
        let mut peak: f64 = 0.0;
        let n = (secs / 0.004) as usize;
        for _ in 0..n {
            let f = d.step(i, 0.004, &mut rng);
            assert!(f.is_finite());
            assert!(f.length() <= CAP + crate::gate::MAX * 1.5);
            peak = peak.max(f.length());
        }
        peak
    }

    fn started() -> (Drive, DriveInput) {
        let mut d = Drive::default();
        let mut i = DriveInput { gears: 6, auto_clutch: true, ..DriveInput::default() };
        run(&mut d, &i, 0.1);
        i.ignition = 1;
        run(&mut d, &i, 1.5);
        assert!(d.status().engine_on, "the engine starts in neutral");
        (d, i)
    }

    #[test]
    fn idles_and_shakes_gently() {
        let (mut d, i) = started();
        let peak = run(&mut d, &i, 2.0);
        let rpm = d.status().rpm;
        assert!((700.0..1200.0).contains(&rpm), "idle at {rpm}");
        assert!(peak > 0.3 && peak < 0.8, "idle shake {peak}");
    }

    #[test]
    fn pulls_away_and_runs_0_100_with_auto_clutch() {
        let (mut d, mut i) = started();
        i.lever = 1;
        i.throttle = 1.0;
        run(&mut d, &i, 2.5);
        assert!(d.status().engine_on, "no stall pulling away");
        assert!(d.status().speed_kmh > 20.0, "moving: {}", d.status().speed_kmh);
        for g in 2..=4 {
            i.lever = g;
            run(&mut d, &i, 3.0);
        }
        assert!(d.status().best_0_100.is_some_and(|t| t > 4.0 && t < 20.0), "0–100 in {:?}", d.status().best_0_100);
        assert!(!d.status().grinding);
    }

    #[test]
    fn grinds_without_the_clutch_and_stalls_if_you_dump_it() {
        let (mut d, mut i) = started();
        i.auto_clutch = false;
        i.lever = 1;
        run(&mut d, &i, 0.3);
        assert!(d.status().grinding, "1st without the clutch grinds");
        assert_eq!(d.status().gear, 0);
        i.clutch = 1.0;
        run(&mut d, &i, 0.3);
        assert_eq!(d.status().gear, 1, "with the clutch down it goes in");
        assert!(!d.status().grinding);
        i.clutch = 0.0; // dumped at idle
        run(&mut d, &i, 1.5);
        assert!(!d.status().engine_on, "dumping the clutch at idle stalls");
    }

    #[test]
    fn trims_gate_shifts_from_the_stick() {
        let (mut d, mut i) = started();
        i.gate = Some(crate::gate::Gate::new(&[(Some(1), Some(2)), (Some(3), Some(4)), (Some(5), Some(-1))]));
        i.stick = [-0.36, -0.1];
        run(&mut d, &i, 0.2);
        i.stick = [-0.36, -0.4]; // first: left, forward
        i.throttle = 1.0;
        run(&mut d, &i, 3.0);
        assert_eq!(d.status().gear, 1);
        assert!(d.status().speed_kmh > 20.0, "{}", d.status().speed_kmh);
        assert!(d.gate_part().y < 0.0, "held into the slot");
        i.stick = [-0.36, 0.0]; // back to neutral
        run(&mut d, &i, 0.3);
        assert_eq!(d.status().lever, 0);
    }

    #[test]
    fn a_bad_shift_kicks_hard() {
        let (mut d, mut i) = started();
        i.lever = 1;
        i.throttle = 1.0;
        run(&mut d, &i, 3.0);
        // straight to 2nd with no lift and the clutch dumped: manual, at high revs
        i.auto_clutch = false;
        i.clutch = 1.0;
        i.lever = 0;
        run(&mut d, &i, 0.1);
        i.lever = 2;
        run(&mut d, &i, 0.1);
        i.clutch = 0.0;
        let peak = run(&mut d, &i, 0.6);
        assert!(peak > 0.8, "a dumped clutch at high revs kicks: {peak}");
        assert!(d.status().shift_quality < 0.8);
    }

    #[test]
    fn lugging_shudders() {
        let (mut d, mut i) = started();
        i.lever = 1;
        i.throttle = 1.0;
        run(&mut d, &i, 2.0);
        i.lever = 5; // far too tall
        run(&mut d, &i, 1.5);
        assert!(d.status().event.starts_with("Lugging") || !d.status().engine_on, "{}", d.status().event);
    }

    #[test]
    fn the_limiter_cuts_in_neutral() {
        let (mut d, mut i) = started();
        i.throttle = 1.0;
        run(&mut d, &i, 3.0);
        assert!(d.status().rpm < LIMITER + 300.0);
        assert!(d.status().rpm > REDLINE - 600.0);
    }

    #[test]
    fn nothing_without_the_engine_but_the_road() {
        let mut d = Drive::default();
        let i = DriveInput { gears: 5, ..DriveInput::default() };
        let peak = run(&mut d, &i, 1.0);
        assert!(peak < 1e-9, "a parked car is still");
    }
}
