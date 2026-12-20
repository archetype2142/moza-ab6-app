//! Live MSFS force: a port of the Mac app's live path in Sources/Fly/FlightSim.swift (follow, followAutopilot,
//! liveEffects, forces) and the mixer in Sources/Model+Hold.swift (envelope, shake guard). The demos and the
//! HUD aren't here: on Windows only the real sim drives the stick.
//!
//! Everything is capped and ramped: the envelope brings force in over 0.8 s and out over 0.25 s, so nothing
//! arrives as a jolt; a stick swinging back and forth fast cuts everything for a while (the shake guard).

use crate::feel::SimFeel;
use serde_json::Value;

pub type V2 = [f64; 2];

fn add(a: V2, b: V2) -> V2 { [a[0] + b[0], a[1] + b[1]] }
fn sub(a: V2, b: V2) -> V2 { [a[0] - b[0], a[1] - b[1]] }
fn mul(a: V2, k: f64) -> V2 { [a[0] * k, a[1] * k] }
fn len(a: V2) -> f64 { (a[0] * a[0] + a[1] * a[1]).sqrt() }
fn dot(a: V2, b: V2) -> f64 { a[0] * b[0] + a[1] * b[1] }
fn clampv(a: V2, lo: f64, hi: f64) -> V2 { [a[0].clamp(lo, hi), a[1].clamp(lo, hi)] }
fn clamp01(v: f64) -> f64 { v.clamp(0.0, 1.0) }
const ZERO: V2 = [0.0, 0.0];

/// One packet of the sim's numbers that the force needs (keys as remote-desk's sim_win.rs sends them).
#[derive(Clone, Default, Debug)]
pub struct SimData {
    pub ias: f64, pub g: f64, pub aoa: f64, pub stall_aoa: f64,
    pub stall_warning: bool, pub overspeed: bool,
    pub bank: f64, pub vs: f64,
    pub ax: f64, pub ay: f64, pub az: f64,
    pub on_ground: bool, pub gear_pct: f64, pub flaps: f64,
    pub rpm: f64, pub n1: f64, pub throttle: f64, pub starter: Option<bool>,
    pub autopilot: bool,
    pub elevator: f64, pub aileron: f64, pub yoke_x: f64, pub yoke_y: f64,
    pub vs1: f64, pub vc: f64, pub vne: f64,
    pub alt_ft: f64, pub agl_ft: f64, pub ground_kt: f64,
    pub title: String,
    pub engine_type: Option<i64>,
    pub flying: Option<bool>,
}

impl SimData {
    /// From the packet's "sim" object; None for a status-only packet ({"st": ...}).
    pub fn from(d: &Value) -> Option<SimData> {
        d.get("ias")?;
        let n = |k: &str| d.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
        let o = |k: &str| d.get(k).and_then(|v| v.as_f64());
        let b = |k: &str| n(k) > 0.5;
        let mut s = SimData {
            ias: n("ias"), g: o("g").unwrap_or(1.0), aoa: n("aoa"), stall_aoa: n("stall_aoa"),
            stall_warning: b("stall"), overspeed: b("over"),
            bank: n("bank"), vs: n("vs"),
            ax: n("ax"), ay: n("ay"), az: n("az"),
            on_ground: b("gnd"), gear_pct: n("gear_pct"), flaps: n("flaps"),
            rpm: n("rpm"), n1: n("n1"), throttle: n("thr"), starter: o("starter").map(|v| v > 0.5),
            autopilot: b("ap"),
            elevator: n("elev"), aileron: n("ail"), yoke_x: n("yoke_x"), yoke_y: n("yoke_y"),
            vs1: n("vs1"), vc: n("vc"), vne: n("vne"),
            alt_ft: n("alt"), agl_ft: n("agl"), ground_kt: n("gs"),
            title: d.get("title").and_then(|v| v.as_str()).unwrap_or("").trim().to_string(),
            engine_type: o("eng_type").map(|v| v as i64),
            flying: d.get("flying").and_then(|v| v.as_bool()),
        };
        if d.get("menu").and_then(|v| v.as_bool()) == Some(true) {
            s.flying = Some(false);
        }
        Some(s)
    }
}

/// A small fast random source (xorshift) and Gaussian noise for the rumble and chop.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn randn(&mut self) -> f64 {
        let u = self.next().max(1e-12);
        let v = self.next();
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
    }
    fn n2(&mut self) -> V2 { [self.randn(), self.randn()] }
}

#[derive(Clone, Copy)]
struct LiveFeel { speed: f64, onset: f64, flutter: f64 }

/// What the window shows about the force.
#[derive(Clone, serde::Serialize, Default)]
pub struct ForceReadout {
    pub live: bool,
    pub why_not: String,
    pub envelope: f64,
    pub force: V2,
    pub stick: V2,
    pub ap_flying: bool,
    pub buffet: f64,
    pub turbulence: f64,
    pub note: Option<String>,
    pub parts: Vec<(String, V2)>,
}

pub struct Model {
    rng: Rng,
    t: f64,
    // the aircraft
    speed: f64, load: f64, aoa: f64, stall: f64, turb: f64,
    gust: V2, jolt: V2,
    live: Option<LiveFeel>,
    pub live_now: bool,
    live_fresh: bool,
    live_data: Option<SimData>,
    frozen_since: Option<f64>,
    acc_primed: bool, acc_trend: V2, acc_fast: V2, acc_hp_trend: V2, acc_power: f64,
    chop_noise: V2,
    was_on_ground: bool, air_vs: f64,
    last_gear: f64, last_flaps: f64, gear_moving: f64, flaps_moving: f64,
    rumble: V2, engine_rough: V2, tyre_buzz: V2, jet_roar: V2, airframe: V2, seam_kick: V2,
    rolled: f64, next_seam: f64, mains_at: f64, engine_phase: f64,
    live_hold_until: f64,
    // the autopilot flying the stick
    pub ap_flying: bool, ap_taken_over: bool,
    ghost_on: bool, ghost_target: Option<V2>, ghost_stick: V2, ghost_push: V2, ghost_i: V2, ghost_vel: V2, takeover: f64,
    // the mixer (Model+Hold)
    hold_vel: V2, last_pos: V2, envelope: f64, streaming: bool, reversals: Vec<f64>, last_sign: V2,
    pub shake_guard_until: f64,
    note: Option<(String, f64)>,
    parts: Vec<(String, V2)>,
    pub readout: ForceReadout,
}

/// What `tick` decided: the push to stream (None: end the stream) and whether force wants to be on.
pub struct Out {
    pub push: Option<V2>,
    pub wants_force: bool,
}

impl Model {
    pub fn new() -> Model {
        Model {
            rng: Rng(0x9E37_79B9_7F4A_7C15),
            t: 0.0,
            speed: 0.0, load: 1.0, aoa: 0.0, stall: 0.0, turb: 0.0, gust: ZERO, jolt: ZERO,
            live: None, live_now: false, live_fresh: false, live_data: None, frozen_since: None,
            acc_primed: false, acc_trend: ZERO, acc_fast: ZERO, acc_hp_trend: ZERO, acc_power: 0.0,
            chop_noise: ZERO, was_on_ground: true, air_vs: 0.0,
            last_gear: 0.0, last_flaps: 0.0, gear_moving: 0.0, flaps_moving: 0.0,
            rumble: ZERO, engine_rough: ZERO, tyre_buzz: ZERO, jet_roar: ZERO, airframe: ZERO, seam_kick: ZERO,
            rolled: 0.0, next_seam: 4.0, mains_at: 0.0, engine_phase: 0.0, live_hold_until: 0.0,
            ap_flying: false, ap_taken_over: false,
            ghost_on: false, ghost_target: None, ghost_stick: ZERO, ghost_push: ZERO, ghost_i: ZERO, ghost_vel: ZERO, takeover: 0.0,
            hold_vel: ZERO, last_pos: ZERO, envelope: 0.0, streaming: false, reversals: Vec::new(), last_sign: ZERO,
            shake_guard_until: 0.0, note: None, parts: Vec::new(), readout: ForceReadout::default(),
        }
    }

    fn set_note(&mut self, s: &str) {
        self.note = Some((s.to_string(), self.t + 6.0));
    }

    /// One step, ~100 Hz. `now` in seconds; `data` is the newest packet and whether it's fresh (< 0.6 s old).
    /// `force_ok`: the base is connected, force is switched on and not stopped.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(&mut self, now: f64, dt: f64, stick: V2, data: Option<(&SimData, bool)>, feel: &SimFeel,
                feel_sim: bool, ap_moves_stick: bool, force_ok: bool) -> Out {
        self.t = now;
        let dt = dt.clamp(0.001, 0.05);

        // the stick's own speed, for the shake guard and the autopilot's take-over check (Model+Hold)
        self.hold_vel = add(mul(self.hold_vel, 0.8), mul(sub(stick, self.last_pos), 0.2 / dt.max(0.001)));
        self.last_pos = stick;
        for axis in 0..2 {
            let v = self.hold_vel[axis];
            if v.abs() <= 2.0 { continue; }
            let s = if v > 0.0 { 1.0 } else { -1.0 };
            if self.last_sign[axis] != 0.0 && s != self.last_sign[axis] { self.reversals.push(now); }
            self.last_sign[axis] = s;
        }
        self.reversals.retain(|t| now - t <= 1.0);
        if self.reversals.len() >= 8 {
            self.reversals.clear();
            self.envelope = 0.0;
            self.shake_guard_until = now + 2.0;
            crate::log("force: the stick started to oscillate; force off for 10 s");
        }

        // live whenever fresh data is coming from a flight. MSFS 2024's menus and pause screen still say "in
        // flight", but every body acceleration reads exactly zero and G near zero: that's "not flying".
        let still = data.map(|(d, _)| d.ax == 0.0 && d.ay == 0.0 && d.az == 0.0 && d.g.abs() < 0.3).unwrap_or(false);
        if still { if self.frozen_since.is_none() { self.frozen_since = Some(now); } } else { self.frozen_since = None; }
        let frozen = self.frozen_since.map(|s| now - s > 0.4).unwrap_or(false);
        let fresh = data.map(|(_, f)| f).unwrap_or(false);
        let flying = data.map(|(d, _)| d.flying != Some(false)).unwrap_or(false);
        let want_live = feel_sim && fresh && flying && !frozen;
        let why_not = if !feel_sim { "Feel the sim is off" } else if data.is_none() { "No data from MSFS yet" }
            else if !fresh { "MSFS data stopped (paused, loading or closed)" } else if !flying || frozen { "MSFS is in its menus or paused" }
            else { "" };
        if want_live != self.live_now {
            self.live_now = want_live;
            if want_live {
                self.live = None; self.acc_primed = false; self.acc_power = 0.0;
                if let Some((d, _)) = data { self.was_on_ground = d.on_ground; self.last_gear = d.gear_pct; self.last_flaps = d.flaps; }
            } else {
                self.live = None; self.live_fresh = false; self.live_data = None;
                if self.ap_flying { self.ap_flying = false; self.ghost_on = false; self.ghost_target = None; }
            }
        }
        if self.live_now {
            self.follow(dt, stick, data.map(|(d, _)| d), fresh, feel, ap_moves_stick);
        }
        // the shake guard cut a live session: hold off for 10 s rather than straight back into the same loop
        if self.live_now && now < self.shake_guard_until && self.live_hold_until < self.shake_guard_until {
            self.live_hold_until = now + 10.0;
        }
        let sim = if self.live_now && self.live_fresh && now >= self.live_hold_until {
            Some(self.forces(dt, stick, feel))
        } else {
            None
        };

        // the mixer: ramp in over 0.8 s, out over 0.25 s
        let active = force_ok && sim.is_some() && now >= self.shake_guard_until;
        self.envelope = if active { (self.envelope + dt / 0.8).min(1.0) } else { (self.envelope - dt / 0.25).max(0.0) };
        let f = mul(clampv(sim.unwrap_or(ZERO), -0.9, 0.9), self.envelope);
        let push = if self.envelope > 0.0 {
            self.streaming = true;
            Some(f)
        } else {
            self.streaming = false;
            None
        };

        let note = match &self.note { Some((s, until)) if *until > now => Some(s.clone()), _ => None };
        let held = if self.live_now && now < self.live_hold_until { Some("The stick started to oscillate, so force is off for a few seconds.".to_string()) } else { None };
        self.readout = ForceReadout {
            live: self.live_now,
            why_not: why_not.to_string(),
            envelope: self.envelope,
            force: f,
            stick,
            ap_flying: self.ap_flying,
            buffet: self.buffet_level(),
            turbulence: self.turb,
            note: held.or(note),
            parts: self.parts.clone(),
        };
        Out { push, wants_force: self.live_now }
    }

    /// Live MSFS: the feel inputs come from the sim (FlightSim.follow).
    fn follow(&mut self, dt: f64, stick: V2, data: Option<&SimData>, fresh: bool, feel: &SimFeel, ap_moves_stick: bool) {
        let (Some(d), true) = (data, fresh) else {
            // no data: everything settles, nothing is pushed
            self.live_fresh = false;
            self.turb += (0.0 - self.turb) * (dt * 2.0).min(1.0);
            self.stall += (0.0 - self.stall) * (dt * 2.0).min(1.0);
            self.gust = mul(self.gust, (-dt / 0.3).exp());
            if let Some(l) = self.live { self.live = Some(LiveFeel { speed: l.speed, onset: 0.0, flutter: 0.0 }); }
            return;
        };
        self.live_fresh = true;
        self.live_data = Some(d.clone());
        let k = (dt * 25.0).min(1.0); // ~40 ms: smooths the steps between 30-60 Hz packets

        self.speed += (d.ias * 0.5144 - self.speed) * k;
        self.load += (d.g.clamp(-6.0, 12.0) - self.load) * k;
        self.aoa += (d.aoa - self.aoa) * k;

        // feel: the aircraft's own numbers in the demos' scale
        let v_ref = if d.vc > 30.0 { d.vc } else if d.vs1 > 20.0 { d.vs1 * 2.4 } else { 120.0 };
        let feel_speed = 160.0 * d.ias / v_ref;
        let (mut onset, mut stalled) = (0.0, 0.0);
        if !d.on_ground && d.ias > 25.0 {
            if d.stall_aoa > 2.0 {
                let r = d.aoa / d.stall_aoa;
                if feel.stall_on_warning {
                    onset = clamp01((r - 0.9) / 0.4) * if d.stall_warning { 1.0 } else { 0.4 };
                    stalled = if d.stall_warning { clamp01((r - 1.0) / 0.15) } else { 0.0 };
                } else {
                    onset = clamp01((r - 0.8) / 0.2);
                    stalled = clamp01((r - 1.0) / 0.15);
                }
            } else {
                onset = clamp01((d.aoa - 12.0) / 4.0);
                stalled = clamp01((d.aoa - 16.0) / 3.0);
            }
            if d.stall_warning { onset = onset.max(0.5); }
        }
        self.stall += (stalled - self.stall) * (dt * 4.0).min(1.0);
        let mut flutter: f64 = if d.overspeed { 0.6 } else { 0.0 };
        if d.vne > 30.0 { flutter = flutter.max(clamp01((d.ias - d.vne) / (0.08 * d.vne))); }
        let was = self.live.unwrap_or(LiveFeel { speed: feel_speed, onset: 0.0, flutter: 0.0 });
        self.live = Some(LiveFeel {
            speed: was.speed + (feel_speed - was.speed) * k,
            onset: was.onset + (onset - was.onset) * (dt * 8.0).min(1.0),
            flutter: was.flutter + (flutter - was.flutter) * (dt * 8.0).min(1.0),
        });

        // bumps: only quick jolts count (roughly 2-10 Hz), two high-pass stages
        let a = [d.ax, d.ay];
        if !self.acc_primed { self.acc_trend = a; self.acc_fast = a; self.acc_hp_trend = ZERO; self.acc_primed = true; }
        self.acc_fast = add(self.acc_fast, mul(sub(a, self.acc_fast), (dt / 0.025).min(1.0)));
        self.acc_trend = add(self.acc_trend, mul(sub(self.acc_fast, self.acc_trend), (dt / 0.1).min(1.0)));
        let hp1 = sub(self.acc_fast, self.acc_trend);
        self.acc_hp_trend = add(self.acc_hp_trend, mul(sub(hp1, self.acc_hp_trend), (dt / 0.1).min(1.0)));
        let hp = sub(hp1, self.acc_hp_trend);
        self.acc_power += (dot(hp, hp) - self.acc_power) * (dt / 0.4).min(1.0);
        self.turb = clamp01((self.acc_power.sqrt() - 2.5) / 8.0); // ft/sÂ²: below ~0.1 G of jolt, nothing
        self.gust = clampv([hp[0] * 0.6 / 25.0, -hp[1] / 25.0], -1.0, 1.0);

        // touchdown: one thump, sized by the sink rate just before (capped)
        if !d.on_ground { self.air_vs = d.vs; }
        if d.on_ground && !self.was_on_ground && self.air_vs < -60.0 {
            self.jolt = add(self.jolt, mul([0.0, -(-self.air_vs / 2500.0).min(0.2)], (feel.ground * 1.5).min(1.0)));
        }
        self.was_on_ground = d.on_ground;

        self.follow_autopilot(d, dt, stick, ap_moves_stick);
        self.jolt = mul(self.jolt, (-dt / 0.12).exp());
    }

    /// With the sim's autopilot on, the stick flies itself to where the autopilot has the elevator and ailerons
    /// (soft and rate-limited). Grab it and it's yours until the autopilot is cycled. Signs: elevator + (trailing
    /// edge up) is stick back, aileron + is stick right; if the stick moves the wrong way, flip them here.
    fn follow_autopilot(&mut self, d: &SimData, dt: f64, stick: V2, ap_moves_stick: bool) {
        if !d.autopilot { self.ap_taken_over = false; }
        if self.ap_flying && !self.ghost_on {
            // forces() let go: the pilot took over
            self.ap_taken_over = true;
            self.ap_flying = false;
            self.ghost_target = None;
        }
        let want = ap_moves_stick && d.autopilot && !self.ap_taken_over;
        if want {
            // "position" should be âˆ’1â€¦1; if the sim sends Â±16384 instead, scale it
            let unit = |v: f64| if v.abs() > 1.5 { v / 16384.0 } else { v };
            let g = 2.0;
            let goal = [(unit(d.aileron) * g).clamp(-0.5, 0.5), (unit(d.elevator) * g).clamp(-0.5, 0.5)];
            if !self.ap_flying {
                self.ghost_stick = stick; self.ghost_push = ZERO; self.ghost_i = ZERO; self.takeover = 0.0; self.ghost_vel = ZERO;
                self.ap_flying = true;
                self.ghost_on = true;
            }
            let delta = sub(goal, self.ghost_stick);
            let step = 1.0 * dt;
            self.ghost_stick = if len(delta) <= step { goal } else { add(self.ghost_stick, mul(delta, step / len(delta))) };
            self.ghost_target = Some(self.ghost_stick);
        } else if self.ap_flying {
            self.ap_flying = false;
            self.ghost_on = false;
            self.ghost_target = None;
        }
    }

    fn buffet_level(&self) -> f64 {
        match self.live { Some(l) => l.onset.max(self.stall).max(l.flutter), None => 0.0 }
    }

    /// The live-only effects: runway, engine, gear and flaps. Each is small and capped.
    fn live_effects(&mut self, d: &SimData, dt: f64, f: &SimFeel, t: f64) -> V2 {
        let mut out = ZERO;
        let r = self.rng.n2();
        self.rumble = add(self.rumble, add(mul(self.rumble, -dt / 0.025), mul(r, dt.sqrt() * 9.0)));
        let r = self.rng.n2();
        self.tyre_buzz = add(self.tyre_buzz, add(mul(self.tyre_buzz, -dt / 0.008), mul(r, dt.sqrt() * 16.0)));
        self.seam_kick = mul(self.seam_kick, (-dt / 0.045).exp());
        let mut ground = ZERO;
        if d.on_ground && d.ground_kt > 1.0 {
            let s = (d.ground_kt / 60.0).min(1.0);
            ground = add(ground, mul([self.tyre_buzz[0] * 0.5, self.tyre_buzz[1]], (0.04 + 0.11 * s) * f.ground));
            self.rolled += d.ground_kt * 0.5144 * dt;
            if self.rolled >= self.next_seam {
                let x = self.rng.randn() * 0.3;
                self.seam_kick = add(self.seam_kick, mul([x, -1.0], (0.07 + 0.09 * s) * f.ground));
                self.mains_at = self.rolled + 1.7;
                self.next_seam = self.rolled + 5.0 + self.rng.next() * 3.0;
            }
            if self.mains_at > 0.0 && self.rolled >= self.mains_at {
                let x = self.rng.randn() * 0.3;
                self.seam_kick = add(self.seam_kick, mul([x, -0.7], (0.06 + 0.08 * s) * f.ground));
                self.mains_at = 0.0;
            }
            ground = add(ground, self.seam_kick);
        } else {
            self.seam_kick = ZERO;
            self.mains_at = 0.0;
        }
        out = add(out, ground);

        // engine: a piston's firing beat (softer at a slow idle), a shudder while cranking and catching; a
        // turbine's whine and roar, the afterburner as a heavy rumble
        let k = f.engine * 1.4;
        let r = self.rng.n2();
        self.engine_rough = add(self.engine_rough, add(mul(self.engine_rough, -dt / 0.012), mul(r, dt.sqrt() * 8.0)));
        let mut eng = ZERO;
        if d.n1 < 1.0 && (d.rpm > 30.0 || d.starter == Some(true)) {
            let hz = (d.rpm / 120.0).clamp(3.0, 22.0);
            self.engine_phase = (self.engine_phase + dt * 2.0 * std::f64::consts::PI * hz) % (2.0 * std::f64::consts::PI);
            let spin = (d.rpm / 300.0).min(1.0);
            let catching = if d.starter == Some(true) { 1.0 } else { ((450.0 - d.rpm) / 300.0).clamp(0.0, 1.0) * spin };
            let freq_scale = (hz / 20.0).powf(1.5).clamp(0.12, 1.0);
            let beat = (0.16 + 0.12 * d.throttle) * spin * k * freq_scale * self.engine_phase.sin();
            let rough = (0.02 + 0.22 * catching) * k;
            eng = add(eng, mul([0.45, 1.0], beat));
            eng = add(eng, mul([self.engine_rough[0] * 0.6, self.engine_rough[1]], rough));
        } else if d.n1 > 5.0 {
            let r = self.rng.n2();
            self.jet_roar = add(self.jet_roar, add(mul(self.jet_roar, -dt / 0.02), mul(r, dt.sqrt() * 10.0)));
            let p = ((d.n1 - 60.0) / 40.0).clamp(0.0, 1.0);
            let whine = (t * 2.0 * std::f64::consts::PI * 19.0).sin() * 0.04 * (0.3 + d.n1 / 100.0) * k;
            let ab = if d.throttle > 0.9 { ((d.throttle - 0.9) / 0.08).min(1.0) * 0.16 } else { 0.0 };
            let roar = (0.10 * p + ab) * k;
            eng = add(eng, mul([0.3, 1.0], whine));
            eng = add(eng, mul([self.jet_roar[0] * 0.5, self.jet_roar[1]], roar));
        }
        let el = len(eng);
        if el > 0.45 { eng = mul(eng, 0.45 / el); }
        out = add(out, eng);

        // gear and flaps: a rumble while they move, a clunk as the gear locks, buffet from gear in the wind
        let gear_rate = (d.gear_pct - self.last_gear).abs() / dt.max(0.001);
        self.gear_moving += ((if gear_rate > 0.02 { 1.0 } else { 0.0 }) - self.gear_moving) * (dt * 6.0).min(1.0);
        if (self.last_gear < 0.98 && d.gear_pct >= 0.98) || (self.last_gear > 0.02 && d.gear_pct <= 0.02) {
            self.jolt = add(self.jolt, [0.0, 0.07 * f.systems]);
        }
        self.last_gear = d.gear_pct;
        let flap_rate = (d.flaps - self.last_flaps).abs() / dt.max(0.001);
        self.flaps_moving += ((if flap_rate > 0.01 { 1.0 } else { 0.0 }) - self.flaps_moving) * (dt * 6.0).min(1.0);
        self.last_flaps = d.flaps;
        let windy = if d.on_ground { 0.0 } else { (self.live.map(|l| l.speed).unwrap_or(0.0) / 160.0).min(1.0) };
        let shake = self.gear_moving * 0.035 + self.flaps_moving * 0.02 + if d.gear_pct > 0.5 { 0.012 * windy } else { 0.0 };
        out = add(out, mul([self.rumble[0] * 0.5, self.rumble[1]], shake * f.systems));
        out
    }

    /// The live force (FlightSim.forces, live branches). x: + pushes right, y: + pushes back.
    fn forces(&mut self, dt: f64, stick: V2, f: &SimFeel) -> V2 {
        let t = self.t;
        let mut out = ZERO;

        if let (true, Some(target)) = (self.ghost_on, self.ghost_target) {
            // the stick flies itself: a soft, well-damped hold toward where the autopilot has the surfaces
            let err = sub(target, stick);
            self.ghost_i = clampv(add(self.ghost_i, mul(err, dt * 1.1)), -0.6, 0.6);
            let want = sub(add(add(mul(target, 0.6), mul(err, 0.8)), self.ghost_i), mul(self.hold_vel, 0.18));
            let d = sub(want, self.ghost_push);
            let step = 1.6 * dt;
            self.ghost_push = if len(d) <= step { want } else { add(self.ghost_push, mul(d, step / len(d))) };
            out = add(out, self.ghost_push);
            // the pilot takes over by moving the stick away from where it's being taken (or holding it far off)
            self.ghost_vel = add(self.ghost_vel, mul(sub(self.hold_vel, self.ghost_vel), (dt / 0.15).min(1.0)));
            let fighting = len(err) > 0.35 && dot(self.ghost_vel, err) < -0.4;
            let held_off = len(err) > 0.7;
            self.takeover = if fighting { self.takeover + dt } else if held_off { self.takeover + dt * 0.25 } else { (self.takeover - dt).max(0.0) };
            if self.takeover > 0.4 {
                self.ghost_on = false;
                self.ghost_target = None;
                self.set_note("You have control. Fly it out from here.");
                crate::log("force: pilot took the stick from the autopilot");
            }
        } else if let Some(l) = self.live {
            // the force builds over the whole travel, and pulling G loads the stick by itself
            let c = f.centring / 0.5;
            let sf = (((l.speed / 160.0) * (l.speed / 160.0) - 0.2) / 1.3).clamp(0.0, 1.0);
            let slack = 1.0 - 0.75 * self.stall;
            let kx = (0.15 * c + 0.3 * (f.speed_weight / 0.4) * (f.roll_share / 0.45) * sf) * slack;
            let ky = (0.2 * c + 0.3 * (f.speed_weight / 0.4) * sf) * slack;
            let flying = self.live_data.as_ref().map(|d| !d.on_ground && d.ias > 40.0).unwrap_or(false);
            let per_g = if flying { 0.45 * (f.g_weight / 0.6) * ((self.load - 1.0) / f.g_range.max(1.0)).clamp(-0.25, 1.0) * slack } else { 0.0 };
            out = add(out, [-kx * stick[0], -ky * stick[1] - per_g]);
            // breakout: a fly-by-wire stick (and a heavy yoke) takes a definite push to leave centre
            let bo = (f.centring - 0.35).max(0.0) * 0.2;
            if bo > 0.0 { out = sub(out, mul([(stick[0] / 0.06).tanh(), (stick[1] / 0.06).tanh()], bo * slack)); }
        }
        let held = out;

        // turbulence: quick light taps that follow the jolts, never a slow shove
        let r = self.rng.n2();
        self.chop_noise = add(self.chop_noise, add(mul(self.chop_noise, -dt / 0.03), mul(r, dt.sqrt() * 8.0)));
        let bumps = clampv(mul(add(mul([self.chop_noise[0] * 0.5, self.chop_noise[1]], 0.08), mul(self.gust, 0.1)), self.turb * (f.turbulence / 0.7)), -0.15, 0.15);
        out = add(out, bumps);

        // buffet and flutter: a fast shudder, mostly in pitch
        let b = self.buffet_level();
        if b > 0.0 {
            let s = (t * 2.0 * std::f64::consts::PI * 14.5).sin() * 0.7 + (t * 2.0 * std::f64::consts::PI * 9.2).sin() * 0.3;
            out = add(out, mul([s * 0.4, s], b * 0.5 * f.buffet));
        }

        let mut fx = ZERO;
        if let Some(d) = self.live_data.clone() {
            fx = clampv(self.live_effects(&d, dt, f, t), -0.25, 0.25);
        }
        out = add(out, fx);

        // the airframe: a faint hum that grows with speed, so the stick never feels dead
        let hum = (t * 2.0 * std::f64::consts::PI * 23.0).sin() * 0.025 * (self.live.map(|l| l.speed).unwrap_or(0.0) / 220.0).min(1.5);
        out = add(out, [hum * 0.5, hum]);
        // air loads rattle the airframe as dynamic pressure builds
        if let Some(d) = self.live_data.as_ref() {
            if !d.on_ground {
                let ias = d.ias;
                let r = self.rng.n2();
                self.airframe = add(self.airframe, add(mul(self.airframe, -dt / 0.015), mul(r, dt.sqrt() * 11.0)));
                let q = (ias / 350.0) * (ias / 350.0);
                let size = 0.03 * (q - 0.3).clamp(0.0, 2.5) * (f.turbulence / 0.5);
                out = add(out, mul([self.airframe[0] * 0.5, self.airframe[1]], size));
            }
        }
        out = add(out, self.jolt);
        self.parts = vec![("hold/AP".into(), held), ("bumps".into(), bumps), ("effects".into(), fx), ("jolt".into(), self.jolt), ("total".into(), out)];
        out
    }
}
