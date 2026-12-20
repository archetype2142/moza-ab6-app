//! The flight side of the force (Sources/Fly/FlightSim.swift), ported line by line: the live-MSFS/DCS path
//! (`follow`, `followAutopilot`, `liveEffects`), the live-or-demo decision in `tick`, and `forces` with all of its
//! branches. The demos' own flight model (`fly`, World3D, weapons, HUD attitude and camera) stays in Swift: when a
//! demo runs it hands its state in as [`DemoInput`] and the force comes from the same `forces` as in the Swift.
//!
//! Every `randn()` and `Double.random` draws from the engine's seeded [`Rng`], in the Swift's order.

use crate::profile::SimFeel;
use crate::rng::Rng;
use crate::v2::{clamp, clamp01, glide, V2, ZERO};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;
use trim_proto::{SimData, SimState, Source};

/// `FlightSim.LiveFeel`: what the forces read instead of the demo's own speed and stall maths.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveFeel {
    pub speed: f64,
    pub onset: f64,
    pub flutter: f64,
}

/// A Swift demo's state for this tick (what its `fly()` and `direct()` left in FlightSim).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DemoInput {
    /// Which press of Start this is: a new number starts the demo afresh (FlightSim.start()); after
    /// `Note::DemoStopped` the same run is ignored until the next Start, as in the Swift.
    pub run: u32,
    /// m/s
    pub speed: f64,
    /// G
    pub load: f64,
    /// degrees
    pub aoa: f64,
    /// 0…1
    pub stall: f64,
    /// 0…1
    pub turb: f64,
    pub gust: V2,
    pub jolt: V2,
    pub afterburner: bool,
    /// Guns selected and a trigger held.
    pub guns_firing: bool,
    /// The "Hands off" demo: Trim flies the stick to `ghost_target`.
    pub ghost: bool,
    pub ghost_target: Option<V2>,
}

/// One of the parts of the flight force, for the log (`parts` and more).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Parts {
    /// The spring, G and breakout, or the autopilot's push ("hold/AP").
    pub held: V2,
    pub bumps: V2,
    pub buffet: V2,
    /// Demo only: the afterburner rattle and the guns.
    pub rattle: V2,
    /// Runway, engine, gear and flaps, after their ±0.25 clamp.
    pub effects: V2,
    pub hum: V2,
    pub airframe: V2,
    pub jolt: V2,
    /// MSFS effects beyond the Swift (0 when the profile's knobs are off): elevator droop and rate damping.
    pub controls: V2,
    /// The stick shaker.
    pub shaker: V2,
    /// Brake shudder and nosewheel shimmy.
    pub wheels: V2,
    /// Helicopters: translational lift, vortex ring state, blade slap.
    pub rotor: V2,
    /// Air loads beyond the Swift: transonic buffet, spoiler/speedbrake buffet, an open canopy in the wind.
    pub aero: V2,
    /// What the Swift's force log calls "total": everything above before the hum, airframe and jolt.
    pub log_total: V2,
    /// The whole flight force (`simForce`), before the mixer.
    pub total: V2,
}

/// Things the flight side tells the app (Swift calls into the model or sets a caption here).
/// Where the force comes from, per source (Trim's own, for a live force graph). Fixed-size, no allocation.
///
/// The sources add up to what the mixer sends before the envelope and Strength: `stream + hold == total() ×
/// envelope` (the sender then scales every source but `hold` by Strength). Each clamp on the way (the effects'
/// ±0.25, the sim force's ±0.9) scales the sources under it per axis, so they still add up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sources {
    /// Trim's flight spring (centring, airspeed and G, breakout, travel walls), the autopilot's push, and the
    /// control loads (elevator droop and prop wash, the braking push, rate damping).
    pub spring: V2,
    /// The trim hold toward the trim point or the followed sim trim, in the base's own units.
    pub hold: V2,
    /// DCS's own force feedback, relayed.
    pub dcs: V2,
    /// Stall and overspeed buffet, and the stick shaker.
    pub stall: V2,
    /// The ground: tyre rumble, paving seams, the surface's texture, brake shudder, nosewheel shimmy, touchdowns.
    pub ground: V2,
    /// The engine: piston beat and roughness, turbine whine and roar, the afterburner's rattle.
    pub engine: V2,
    /// Air loads: transonic, spoiler/speedbrake and canopy buffet, gear and flaps moving or out, the gear's clunk.
    pub aero: V2,
    /// Guns firing, and the kicks of stores, chaff and flares.
    pub weapons: V2,
    /// A helicopter's rotor.
    pub rotor: V2,
    /// Turbulence and the airframe: gusts and chop, the airframe's rattle and hum, a demo's jolts.
    pub turbulence: V2,
    /// What the parts above don't account for: a replay's recorded sim force (≈0 in a live tick).
    pub other: V2,
}

impl Sources {
    /// Every source added up.
    pub fn total(&self) -> V2 {
        self.spring + self.hold + self.dcs + self.stall + self.ground + self.engine + self.aero + self.weapons
            + self.rotor + self.turbulence + self.other
    }
    /// The sim-side sources (all but `hold`) scaled per axis.
    pub fn scale_sim(&mut self, k: V2) {
        for v in [&mut self.spring, &mut self.dcs, &mut self.stall, &mut self.ground, &mut self.engine, &mut self.aero,
                  &mut self.weapons, &mut self.rotor, &mut self.turbulence, &mut self.other] {
            *v = V2::new(v.x * k.x, v.y * k.y);
        }
    }
    /// The sources as (name, value) pairs, in field order.
    pub fn named(&self) -> [(&'static str, V2); 11] {
        [("spring", self.spring), ("hold", self.hold), ("dcs", self.dcs), ("stall", self.stall), ("ground", self.ground),
         ("engine", self.engine), ("aero", self.aero), ("weapons", self.weapons), ("rotor", self.rotor),
         ("turbulence", self.turbulence), ("other", self.other)]
    }
}

/// Per axis, how much a clamp kept: `kept / raw` (1 where raw is 0 or not finite).
pub fn clamp_ratio(raw: V2, kept: V2) -> V2 {
    let r = |a: f64, b: f64| if a != 0.0 && a.is_finite() && b.is_finite() { b / a } else { 1.0 };
    V2::new(r(raw.x, kept.x), r(raw.y, kept.y))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Note {
    /// Live began (true) or ended (false).
    Live(bool),
    /// Switch Trim's effects on (`model.setForce(true)`): live just began, or the DCS relay is talking.
    WantForceOn,
    /// The sim's aircraft title changed (`model.aircraftTitleChanged`): pick its profile.
    AircraftTitle(String),
    /// Trim's own: the autopilot is on but this aircraft's AP doesn't move the stick (`SimData::ap_moves_stick`
    /// false: the sidestick Airbus add-ons), so Trim leaves the stick to the pilot. The reason, once per aircraft.
    ApFollowOff(String),
    /// The pilot took the stick from the autopilot or the Hands-off demo: "You have control. Fly it out from here."
    TookControl,
    /// The shake guard fired: force is cut for 2 s (and live force held off for 10 s).
    ShakeGuard,
    /// A demo was flying when the shake guard fired: stop it ("Stopped: the stick started to oscillate…").
    DemoStopped,
    /// Trim's own: NaN or ±∞ turned up (in what the text names: input fields, "flight state", "hold state",
    /// "output") and was zeroed, never sent as force. Once per run of bad ticks, for the log.
    NonFinite(String),
}

/// What `Flight::step` needs from outside.
pub struct FlightIn<'a> {
    pub t: f64,
    pub dt: f64,
    pub stick: V2,
    pub sim: Option<&'a SimData>,
    pub fresh: bool,
    pub feel_sim: bool,
    pub ap_moves_stick: bool,
    pub connected: bool,
    pub force_on: bool,
    pub halted: bool,
    pub profile: &'a SimFeel,
    pub demo: Option<&'a DemoInput>,
    /// `model.hold.vel`, from the last input sample.
    pub hold_vel: V2,
    pub shake_guard_until: f64,
    pub dcs_active: bool,
    /// "Stick follows sim trim": the live spring's centre follows the sim's elevator and aileron trim (MSFS only).
    pub trim_follow: bool,
    /// Trim follow's ratio: 1 = the centre moves 1:1 with ELEVATOR/AILERON TRIM PCT in full-travel units (as MOZA's
    /// firmware does on the AB6), 0.2 = a fifth of that. "Full" is 1, "Custom" any 0…1, "Off" is `trim_follow` false.
    pub trim_follow_ratio: f64,
    pub options: FeelOptions,
}

/// Trim's own MSFS options beyond the Swift (settings; `Default` is the behaviour before them, except where a
/// default is noted: the sim's own numbers replacing a guess).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeelOptions {
    /// Speed stiffness from DYNAMIC PRESSURE (against the pressure at the aircraft's reference speed) instead of
    /// (IAS/Vref)², when the sim sends it. On by default; without the value it is today's formula.
    pub dyn_pressure: bool,
    /// The stick's travel shrinks with speed (a stiff wall closing in from ~Vref to 1.57 × Vref, pitch to 0.58 of
    /// travel, roll to 0.79). Off by default.
    pub travel_shrink: bool,
    /// Rate damping from the sim's body rates. Off by default until the PC agents' "rate check" confirms the rot_*
    /// signs in a real flight (MSFS) and mission (DCS): a flipped axis would turn damping into anti-damping and push
    /// the stick along with the motion.
    pub rate_damping: bool,
}

impl Default for FeelOptions {
    fn default() -> FeelOptions {
        FeelOptions { dyn_pressure: true, travel_shrink: false, rate_damping: false }
    }
}

/// ELEVATOR TRIM PCT and AILERON TRIM PCT's signs, as the stick's: + nose-up trim moves the resting stick back,
/// + aileron trim moves it right. Assumed from the events (ELEV_TRIM_UP raises it); to be checked in MSFS.
pub const TRIM_SIGN: V2 = V2 { x: 1.0, y: 1.0 };
/// Trim follow moves the stick's centre at most this far: 0.9 of travel (1:1 up to 90% trim). trim-core's sender
/// stretches each side by 1/(1 ∓ centre), so the centre must stay short of the wall; the two caps match.
pub const TRIM_FOLLOW_CAP: f64 = 0.9;
/// How fast the centre moves: the trim hold's glide (1.4 travel/s), so a trim runaway never yanks the stick.
pub const TRIM_FOLLOW_RATE: f64 = 1.4;

/// MSFS's menus or its pause, where the packet's numbers are made up (281 kt, overspeed on, the aircraft at 0°, 0°):
/// no live force and no autopilot follow then. True when
/// - the PC says so: SimData's `menu` (the agent's `"menu"` key, or `"flying": false`), as SimLink.swift reads it.
///   Its third part, the still check (every body acceleration exactly 0 and G near 0), is left to `Flight::step`'s
///   `frozen`, which waits 0.4 s as FlightSim.swift does, so one still packet in real flight doesn't drop live;
/// - or the position is within 0.5° of 0°, 0° in both latitude and longitude, as the PC agent's own check
///   (trim-sims msfs.rs, "nowhere"); an agent that doesn't send `menu` yet is caught this way. Only a position that
///   is present counts: DCS and older packets without `lat`/`lon` are never "nowhere".
/// - or the sim itself says it isn't flying (`state`: paused, menu, a cinematic, crashed), at once. Without `state`
///   (DCS, older agents) the guesses above are all there is; with it they stay as the fallback for MSFS 2024's
///   screens that still report a running sim.
pub fn in_menu(d: &SimData) -> bool {
    let still = d.ax == 0.0 && d.ay == 0.0 && d.az == 0.0 && d.g.abs() < 0.3;
    let nowhere = d.lat.is_some_and(|v| v.abs() < 0.5) && d.lon.is_some_and(|v| v.abs() < 0.5);
    let not_flying = d.state.is_some_and(|s| s != SimState::Flying);
    (d.menu && !still) || nowhere || not_flying
}

pub const LIVE_HELD_NOTE: &str = "The stick started to oscillate, so force is off for a few seconds.";

/// FlightSim's force state.
#[derive(Clone, Debug)]
pub struct Flight {
    pub speed: f64, // m/s
    pub load: f64,  // G
    pub aoa: f64,   // degrees
    pub stall: f64, // 0…1
    pub turb: f64,  // 0…1, current turbulence
    pub gust: V2,
    pub jolt: V2,
    pub afterburner: bool,
    pub running: bool,
    pub(crate) demo_ghost: bool,
    /// The demo run flying now, and the last one the shake guard stopped.
    pub(crate) demo_run: Option<u32>,
    pub(crate) stopped_run: Option<u32>,
    pub live: Option<LiveFeel>,
    pub live_fresh: bool,
    pub live_now: bool,
    pub live_data: Option<SimData>,
    pub(crate) acc_trend: V2,
    pub(crate) acc_power: f64,
    pub(crate) acc_primed: bool,
    pub(crate) last_title: String,
    /// The autopilot is on (the sim says so), whether or not Trim moves the stick for it.
    pub ap_on: bool,
    /// The aircraft whose "AP follow off" reason was last noted.
    ap_off_noted: String,
    pub(crate) frozen_since: Option<f64>,
    pub(crate) acc_fast: V2,
    pub(crate) acc_hp_trend: V2,
    pub(crate) chop_noise: V2,
    pub parts: Parts,
    pub(crate) was_on_ground: bool,
    pub(crate) air_vs: f64,
    pub(crate) last_gear_pct: f64,
    pub(crate) last_flaps: f64,
    pub(crate) gear_moving: f64,
    pub(crate) flaps_moving: f64,
    pub(crate) rumble: V2,
    pub(crate) engine_rough: V2,
    pub(crate) tyre_buzz: V2,
    pub(crate) jet_roar: V2,
    pub(crate) airframe: V2,
    /// DCS is sending its own force feedback: Trim's own shakes step back (see `forces`).
    pub dcs_driving: bool,
    pub(crate) seam_kick: V2,
    pub rolled: f64, // metres rolled on the ground, for the paving seams
    pub(crate) next_seam: f64,
    pub(crate) mains_at: f64,
    pub ground_level: f64,
    pub(crate) engine_phase: f64,
    pub engine_level: f64, // last engine shake size, for the log
    pub live_hold_until: f64,
    pub live_note: Option<&'static str>,
    pub ap_flying: bool,
    pub ap_taken_over: bool,
    pub ghost_target: Option<V2>,
    pub(crate) ghost_stick: V2,
    pub takeover: f64,
    pub(crate) ghost_vel: V2,
    pub takeover_note: String,
    pub ap_ail: f64,
    pub ap_elev: f64,
    pub ap_goal: V2,
    pub ghost_on: bool,
    pub(crate) ghost_push: V2,
    pub(crate) ghost_i: V2,
    pub force: V2,
    /// Trim follow: where the live spring centres now (stick units, glided), ZERO when it doesn't follow.
    pub trim_centre: V2,
    /// Elevator droop's push (+ back), smoothed.
    pub droop: f64,
    /// Rate damping's push, smoothed.
    pub damping: V2,
    /// The braking deceleration's push (+ back; braking pushes forward), smoothed.
    pub decel: f64,
    /// The stick shaker's on-level (0…1), and the wheel effects' phases.
    pub shaker_level: f64,
    pub(crate) shudder_phase: f64,
    pub(crate) shimmy_phase: f64,
    pub(crate) blade_phase: f64,
    /// Contact-point compression last seen per leg (0 nose/tail, 1, 2 the mains).
    pub(crate) legs: [f64; 3],
    /// The jolt's share from the ground (touchdowns), the gear's clunk and the weapons' kicks, decaying with it.
    jolt_ground: V2,
    jolt_aero: V2,
    jolt_weapons: V2,
    /// The live effects before their ±0.25 clamp: ground, engine, gear and flaps.
    fx_parts: [V2; 3],
    /// The surface's texture from per-leg compression: each leg's low-passed compression, and the roughness.
    comp_lp: [Option<f64>; 3],
    pub(crate) rough: f64,
    /// This tick's force, by source (the flight side; `Feel` adds the hold, DCS and the clamps).
    pub sources: Sources,
    /// Weapon counters last seen: gun rounds, stores, chaff, flares; and the gun firing until.
    pub(crate) counters: [Option<i64>; 4],
    pub(crate) guns_until: f64,
}

impl Default for Flight {
    fn default() -> Flight {
        Flight {
            speed: 170.0, load: 1.0, aoa: 2.0, stall: 0.0, turb: 0.0, gust: ZERO, jolt: ZERO, afterburner: false,
            running: false, demo_ghost: false, demo_run: None, stopped_run: None, live: None, live_fresh: false, live_now: false, live_data: None,
            acc_trend: ZERO, acc_power: 0.0, acc_primed: false, last_title: String::new(), frozen_since: None,
            ap_on: false, ap_off_noted: String::new(),
            acc_fast: ZERO, acc_hp_trend: ZERO, chop_noise: ZERO, parts: Parts::default(), was_on_ground: true,
            air_vs: 0.0, last_gear_pct: 0.0, last_flaps: 0.0, gear_moving: 0.0, flaps_moving: 0.0, rumble: ZERO,
            engine_rough: ZERO, tyre_buzz: ZERO, jet_roar: ZERO, airframe: ZERO, dcs_driving: false, seam_kick: ZERO, rolled: 0.0,
            next_seam: 4.0, mains_at: 0.0, ground_level: 0.0, engine_phase: 0.0, engine_level: 0.0,
            live_hold_until: 0.0, live_note: None, ap_flying: false, ap_taken_over: false, ghost_target: None,
            ghost_stick: ZERO, takeover: 0.0, ghost_vel: ZERO, takeover_note: "none".into(), ap_ail: 0.0,
            ap_elev: 0.0, ap_goal: ZERO, ghost_on: false, ghost_push: ZERO, ghost_i: ZERO, force: ZERO,
            trim_centre: ZERO, droop: 0.0, damping: ZERO, decel: 0.0, shaker_level: 0.0, shudder_phase: 0.0, shimmy_phase: 0.0, blade_phase: 0.0, legs: [0.0; 3], counters: [None; 4], guns_until: f64::NEG_INFINITY,
            jolt_ground: ZERO, jolt_aero: ZERO, jolt_weapons: ZERO, fx_parts: [ZERO; 3], comp_lp: [None; 3], rough: 0.0,
            sources: Sources::default(),
        }
    }
}

impl Flight {
    /// The force-relevant part of `FlightSim.tick()`: decide live, follow the sim (or take the demo's state),
    /// the shake-guard hold-off, and `forces`. Returns `simForce` (None when nothing flies).
    pub fn step(&mut self, i: &FlightIn, rng: &mut Rng, notes: &mut Vec<Note>) -> Option<V2> {
        let now = i.t;
        let dt = i.dt.max(0.001).min(0.03);
        let stick = i.stick;

        // a demo starting or stopping (FlightSim.start / stop). A run the shake guard stopped stays stopped.
        let demo = i.demo.filter(|d| Some(d.run) != self.stopped_run);
        match (self.running, demo) {
            (running, Some(d)) if !running || self.demo_run != Some(d.run) => {
                self.running = true;
                self.demo_run = Some(d.run);
                if i.connected && !i.force_on && !i.halted {
                    notes.push(Note::WantForceOn);
                }
                self.demo_ghost = d.ghost;
                self.ghost_on = d.ghost;
                self.takeover = 0.0;
                self.ghost_stick = stick;
                self.ghost_push = ZERO;
                self.ghost_i = ZERO;
            }
            (true, None) => self.stop_demo(),
            _ => {}
        }

        // live MSFS whenever its data is coming and no demo is flying. MSFS 2024's menus and the pause screen still
        // say "in flight", but every body acceleration reads exactly zero and G near zero: that's "not flying".
        let still = i.sim.map(|d| d.ax == 0.0 && d.ay == 0.0 && d.az == 0.0 && d.g.abs() < 0.3).unwrap_or(false);
        if still {
            if self.frozen_since.is_none() {
                self.frozen_since = Some(now);
            }
        } else {
            self.frozen_since = None;
        }
        let frozen = self.frozen_since.map(|s| now - s > 0.4).unwrap_or(false);
        // MSFS's menus and pause, said by the PC (`menu`) or told by the position (0°, 0°): see `in_menu`
        let menu = i.sim.is_some_and(in_menu);
        // SimLink.fresh is `latest != nil && age < 0.6`
        let want_live = !self.running && i.feel_sim && i.fresh && i.sim.is_some() && i.sim.map(|d| d.flying != Some(false)).unwrap_or(true) && !frozen && !menu;
        if want_live != self.live_now {
            self.live_now = want_live;
            notes.push(Note::Live(want_live));
            if want_live {
                if i.connected && !i.force_on && !i.halted {
                    notes.push(Note::WantForceOn);
                }
                self.live = None;
                self.acc_primed = false;
                self.acc_power = 0.0;
                self.was_on_ground = i.sim.map(|d| d.on_ground).unwrap_or(true);
                self.last_gear_pct = i.sim.map(|d| d.gear_pct).unwrap_or(0.0);
                self.last_flaps = i.sim.map(|d| d.flaps).unwrap_or(0.0);
            } else {
                self.live = None;
                self.live_fresh = false;
                self.live_data = None;
                if self.ap_flying {
                    self.ap_flying = false;
                    self.ghost_on = false;
                    self.ghost_target = None;
                }
            }
        }
        if !self.live_now {
            self.trim_centre = glide(self.trim_centre, ZERO, TRIM_FOLLOW_RATE * dt);
            self.droop = 0.0;
            self.damping = ZERO;
            self.decel = 0.0;
            self.shaker_level = 0.0;
        }
        if self.live_now {
            self.follow(dt, i, notes);
        } else if let (true, Some(d)) = (self.running, demo) {
            // the demo's fly() ran in Swift: take what it left
            self.speed = d.speed;
            self.load = d.load;
            self.aoa = d.aoa;
            self.stall = d.stall;
            self.turb = d.turb;
            self.gust = d.gust;
            self.jolt = d.jolt;
            (self.jolt_ground, self.jolt_aero, self.jolt_weapons) = (ZERO, ZERO, ZERO);
            self.afterburner = d.afterburner;
            if self.ghost_on {
                self.ghost_target = d.ghost_target;
            }
        }
        if self.running && now < i.shake_guard_until {
            self.stopped_run = self.demo_run;
            self.stop_demo();
            notes.push(Note::DemoStopped);
        }
        // the shake guard cut a live session: hold off for 10 s rather than straight back into the same loop
        if self.live_now && now < i.shake_guard_until && self.live_hold_until < i.shake_guard_until {
            self.live_hold_until = now + 10.0;
        }
        self.live_note = if self.live_now && now < self.live_hold_until { Some(LIVE_HELD_NOTE) } else { None };
        // live: force only while fresh data arrives; when it stops (paused, PC Viewer closed) the base ramps it out
        if self.running || (self.live_now && self.live_fresh && now >= self.live_hold_until) {
            Some(self.forces(dt, i, rng, notes))
        } else {
            self.force = ZERO;
            None
        }
    }

    /// FlightSim.stop()
    fn stop_demo(&mut self) {
        self.running = false;
        self.demo_run = None;
        self.demo_ghost = false;
        self.ghost_on = false;
        self.ghost_target = None;
    }

    /// Live MSFS: the feel inputs come from the sim instead of the demo flight model (`follow`). The HUD's attitude,
    /// position and camera stay in Swift.
    fn follow(&mut self, dt: f64, i: &FlightIn, notes: &mut Vec<Note>) {
        let (Some(d), true) = (i.sim, i.fresh) else {
            // no data: everything settles, nothing is pushed
            self.live_fresh = false;
            self.turb += (0.0 - self.turb) * (dt * 2.0).min(1.0);
            self.stall += (0.0 - self.stall) * (dt * 2.0).min(1.0);
            self.gust *= (-dt / 0.3).exp();
            if let Some(l) = self.live {
                self.live = Some(LiveFeel { speed: l.speed, onset: 0.0, flutter: 0.0 });
            }
            return;
        };
        self.live_fresh = true;
        self.live_data = Some(d.clone());
        if d.title != self.last_title {
            self.last_title = d.title.clone();
            notes.push(Note::AircraftTitle(d.title.clone()));
        }
        let f = i.profile;
        let k = (dt * 25.0).min(1.0); // ~40 ms: smooths the steps between 30-60 Hz packets

        self.speed += (d.ias * 0.5144 - self.speed) * k;
        self.load += (clamp(d.g, -6.0, 12.0) - self.load) * k;
        self.aoa += (d.aoa - self.aoa) * k;
        self.afterburner = false;

        // feel: the aircraft's own numbers in the demos' scale
        let v_ref = if d.vc > 30.0 { d.vc } else if d.vs1 > 20.0 { d.vs1 * 2.4 } else { 120.0 };
        let mut feel_speed = 160.0 * d.ias / v_ref;
        // Trim's own option (not in the Swift): the sim's dynamic pressure against the pressure at v_ref
        if let (true, Some(q)) = (i.options.dyn_pressure, d.dyn_pressure) {
            feel_speed = 160.0 * (q.max(0.0) / q_at_kt(v_ref)).sqrt();
        }
        let (mut onset, mut stalled) = (0.0, 0.0);
        if !d.on_ground && d.ias > 25.0 {
            if d.stall_aoa > 2.0 {
                // a fighter flies well past the wing's book stall angle (the F/A-18 pulls 20°+ happily), so the stick
                // only goes light when the sim itself calls a stall; past the angle without it, a light buffet
                let r = d.aoa / d.stall_aoa;
                if f.stall_on_warning {
                    onset = clamp01((r - 0.9) / 0.4) * if d.stall_warning { 1.0 } else { 0.4 };
                    stalled = if d.stall_warning { clamp01((r - 1.0) / 0.15) } else { 0.0 };
                } else {
                    onset = clamp01((r - 0.8) / 0.2);
                    stalled = clamp01((r - 1.0) / 0.15);
                }
            } else if f.stall_aoa > f.onset_aoa && f.onset_aoa > 0.0 {
                // Trim's own (not in the Swift): the profile's onset and stall AoA, for sims that give none (DCS)
                onset = clamp01((d.aoa - f.onset_aoa) / (f.stall_aoa - f.onset_aoa));
                stalled = clamp01((d.aoa - f.stall_aoa) / 3.0);
            } else {
                onset = clamp01((d.aoa - 12.0) / 4.0);
                stalled = clamp01((d.aoa - 16.0) / 3.0);
            }
            if d.stall_warning {
                onset = onset.max(0.5);
            }
        }
        self.stall += (stalled - self.stall) * (dt * 4.0).min(1.0);
        let mut flutter = if d.overspeed { 0.6 } else { 0.0 };
        if d.vne > 30.0 {
            flutter = f64::max(flutter, clamp01((d.ias - d.vne) / (0.08 * d.vne)));
        }
        let was = self.live.unwrap_or(LiveFeel { speed: feel_speed, onset: 0.0, flutter: 0.0 });
        self.live = Some(LiveFeel {
            speed: was.speed + (feel_speed - was.speed) * k,
            onset: was.onset + (onset - was.onset) * (dt * 8.0).min(1.0),
            flutter: was.flutter + (flutter - was.flutter) * (dt * 8.0).min(1.0),
        });

        // bumps: the body's lateral and vertical accelerations, two high-pass stages so only quick jolts count
        // (roughly 2-10 Hz): the pilot's own pulls and rolls build over half a second or more and leave almost
        // nothing (2026-12-20, F/A-18 at 590 kt).
        let a = V2::new(d.ax, d.ay);
        if !self.acc_primed {
            self.acc_trend = a;
            self.acc_fast = a;
            self.acc_hp_trend = ZERO;
            self.acc_primed = true;
        }
        self.acc_fast += (a - self.acc_fast) * (dt / 0.025).min(1.0); // smooths the steps between packets
        self.acc_trend += (self.acc_fast - self.acc_trend) * (dt / 0.1).min(1.0);
        let hp1 = self.acc_fast - self.acc_trend;
        self.acc_hp_trend += (hp1 - self.acc_hp_trend) * (dt / 0.1).min(1.0);
        let hp = hp1 - self.acc_hp_trend;
        self.acc_power += (hp.length_squared() - self.acc_power) * (dt / 0.4).min(1.0);
        self.turb = clamp01((self.acc_power.sqrt() - 2.5) / 8.0); // ft/s²: below ~0.1 G of jolt, nothing
        self.gust = (V2::new(hp.x * 0.6, -hp.y) / 25.0).clamp(-1.0, 1.0);

        // touchdown: one thump, sized by the sink rate just before (capped)
        if !d.on_ground {
            self.air_vs = d.vs;
        }
        // Trim's own: with the sim's contact-point compression, each leg thumps as it touches (below)
        let per_leg = [d.contact_compress_0, d.contact_compress_1, d.contact_compress_2].iter().any(Option::is_some);
        if d.on_ground && !self.was_on_ground && self.air_vs < -60.0 && !per_leg {
            let j = V2::new(0.0, -(0.2f64.min(-self.air_vs / 2500.0))) * (f.ground * 1.5).min(1.0);
            self.jolt += j;
            self.jolt_ground += j;
        }
        self.was_on_ground = d.on_ground;
        if per_leg {
            self.leg_touchdowns(d, f);
        }
        self.weapon_kicks(d, f, i.t);

        self.follow_autopilot(d, dt, i, notes);
        self.follow_msfs(d, dt, k, i);

        let decay = (-dt / 0.12).exp();
        self.jolt *= decay;
        self.jolt_ground *= decay;
        self.jolt_aero *= decay;
        self.jolt_weapons *= decay;
    }

    /// Trim's own MSFS additions (not in the Swift): the trim-follow centre, elevator droop and the shaker's level.
    /// All off for DCS, and each off while its profile knob is 0.
    fn follow_msfs(&mut self, d: &SimData, dt: f64, k: f64, i: &FlightIn) {
        let f = i.profile;
        let msfs = d.source == Source::Msfs;
        // trim follow: the sim's trim (−1…1) as a stick offset, 1:1 × the ratio × the profile's share (0 for a
        // fly-by-wire stick), capped, gliding like the trim hold. A pause or the menus end live, and the centre
        // glides home (`step`); it glides back out when flying resumes.
        let goal = if msfs && i.trim_follow {
            let r = clamp01(i.trim_follow_ratio);
            V2::new(d.trim_aileron * TRIM_SIGN.x * f.trim_roll * r, d.trim_elevator * TRIM_SIGN.y * f.trim_pitch * r)
                .clamp(-TRIM_FOLLOW_CAP, TRIM_FOLLOW_CAP)
        } else {
            ZERO
        };
        self.trim_centre = glide(self.trim_centre, goal, TRIM_FOLLOW_RATE * dt);
        // droop: the elevator's weight pulls the stick aft until airflow over the tail holds it up; prop wash
        // (throttle, with the engine running) counts like airspeed. Gone by the stall speed.
        let droop = if msfs && f.droop > 0.0 { droop_push(d, f.droop, f.prop_diameter) } else { 0.0 };
        self.droop += (droop - self.droop) * k;
        // rate damping: the stick resists the aircraft's own pitch and roll rate, as air loads do (scaled by
        // dynamic pressure against the aircraft's reference speed)
        let damping = match (msfs && i.options.rate_damping && f.rate_damping > 0.0, body_rates(d)) {
            (true, Some(rates)) => damping_push(rates, d, f.rate_damping),
            _ => ZERO,
        };
        self.damping += (damping - self.damping) * k;
        // braking: the deceleration pushes the stick forward, on the ground (the brakes knob sizes it)
        let decel = if msfs && f.brakes > 0.0 && d.on_ground { decel_push(d, f.brakes) } else { 0.0 };
        self.decel += (decel - self.decel) * k;
        // the shaker runs while the sim's stall warning is on, or from the profile's own shaker AoA, in the air
        // (shakers are inhibited on the ground)
        let at_aoa = f.shaker_aoa > 0.0 && d.aoa >= f.shaker_aoa && d.ias > 25.0;
        let shaking = msfs && f.shaker > 0.0 && (d.stall_warning || at_aoa) && !d.on_ground;
        self.shaker_level += ((if shaking { 1.0 } else { 0.0 }) - self.shaker_level) * (dt / 0.03).min(1.0);
        if !shaking && self.shaker_level < 1e-3 {
            self.shaker_level = 0.0; // the motor stops
        }
    }

    /// With the sim's autopilot on, the stick flies itself to where the autopilot has the elevator and ailerons
    /// (`followAutopilot`). Grab it and it's yours until the autopilot is cycled. Signs: elevator + (trailing edge
    /// up) is stick back, aileron + is stick right.
    fn follow_autopilot(&mut self, d: &SimData, dt: f64, i: &FlightIn, notes: &mut Vec<Note>) {
        self.ap_on = d.autopilot;
        // the aircraft's say (Trim's own): a sidestick Airbus's AP never moves the stick, so neither does Trim. The
        // AP state and the takeover reset still follow the sim; the stick stays the pilot's and the hold acts as with
        // the AP off (a Fenix light test reading "engaged" for a moment moves nothing).
        let aircraft_moves = d.ap_moves_stick.unwrap_or(true);
        if i.ap_moves_stick && !aircraft_moves && d.autopilot && self.ap_off_noted != d.title {
            self.ap_off_noted = d.title.clone();
            notes.push(Note::ApFollowOff("sidestick aircraft".into()));
        }
        if !d.autopilot {
            self.ap_taken_over = false;
        }
        if self.ap_flying && !self.ghost_on {
            // forces() let go: the pilot took over
            self.ap_taken_over = true;
            self.ap_flying = false;
            self.ghost_target = None;
        }
        // on the ground too; the ±0.5 clamp keeps a ground AP's full deflection gentle
        let want = i.ap_moves_stick && aircraft_moves && d.autopilot && !self.ap_taken_over;
        if want {
            // "position" should be −1…1; if the sim sends ±16384 instead, scale it
            let unit = |v: f64| if v.abs() > 1.5 { v / 16384.0 } else { v };
            // the stick shows the AP's surfaces, doubled so the corrections can be felt and seen, capped at half travel
            self.ap_ail = unit(d.aileron);
            self.ap_elev = unit(d.elevator);
            let g = 2.0;
            let goal = V2::new(clamp(self.ap_ail * g, -0.5, 0.5), clamp(self.ap_elev * g, -0.5, 0.5));
            self.ap_goal = goal;
            if !self.ap_flying {
                self.ghost_stick = i.stick;
                self.ghost_push = ZERO;
                self.ghost_i = ZERO;
                self.takeover = 0.0;
                self.ghost_vel = ZERO;
                self.ap_flying = true;
                self.ghost_on = true;
            }
            self.ghost_stick = glide(self.ghost_stick, goal, 1.0 * dt);
            self.ghost_target = Some(self.ghost_stick);
        } else if self.ap_flying {
            self.ap_flying = false;
            self.ghost_on = false;
            self.ghost_target = None;
        }
    }

    /// The live-only effects: runway, engine, gear and flaps (`liveEffects`). Each is small and capped; the final
    /// clamp and the envelope still apply.
    fn live_effects(&mut self, d: &SimData, dt: f64, f: &SimFeel, t: f64, rng: &mut Rng) -> V2 {
        let mut out = ZERO;
        // runway: a fine quick tyre rumble (~0.05 at a 10 kt taxi to ~0.15 on the takeoff roll) and the thud-thud
        // of the paving joints every 5–8 m, nose wheel then main wheels 1.7 m later
        self.rumble += (-self.rumble / 0.025) * dt + rng.randn2() * dt.sqrt() * 9.0; // about unit size (gear and flaps)
        self.tyre_buzz += (-self.tyre_buzz / 0.008) * dt + rng.randn2() * dt.sqrt() * 16.0;
        self.seam_kick *= (-dt / 0.045).exp();
        // Trim's own: the surface's texture from the sim's per-leg compression, when it sends it (else as the Swift)
        let texture = self.surface_texture(d, dt);
        let mut ground = ZERO;
        if d.on_ground && d.ground_kt > 1.0 {
            let s = (d.ground_kt / 60.0).min(1.0);
            // rough ground: the rumble up to 3×, the paving joints fading out (grass has none), each leg's bumps
            let (rough, seams) = match texture {
                Some((m, _)) => (m, clamp01(2.0 - m)),
                None => (1.0, 1.0),
            };
            ground += V2::new(self.tyre_buzz.x * 0.5, self.tyre_buzz.y) * (0.04 + 0.11 * s) * f.ground * rough;
            self.rolled += d.ground_kt * 0.5144 * dt;
            if self.rolled >= self.next_seam {
                let x = rng.randn() * 0.3;
                self.seam_kick += V2::new(x, -1.0) * (0.07 + 0.09 * s) * f.ground * seams;
                self.mains_at = self.rolled + 1.7;
                self.next_seam = self.rolled + 5.0 + rng.range(0.0, 3.0);
            }
            if self.mains_at > 0.0 && self.rolled >= self.mains_at {
                let x = rng.randn() * 0.3;
                self.seam_kick += V2::new(x, -0.7) * (0.06 + 0.08 * s) * f.ground * seams;
                self.mains_at = 0.0;
            }
            ground += self.seam_kick;
            if let Some((_, bumps)) = texture {
                ground += (bumps * TEXTURE_GAIN * f.ground).clamp(-0.15, 0.15);
            }
        } else {
            self.seam_kick = ZERO;
            self.mains_at = 0.0;
        }
        if self.dcs_driving {
            ground *= 0.6;
        }
        self.ground_level = ground.length();
        out += ground;
        // engine, at the default Engine setting (0.4): piston: the firing beat (half the shaft rate, 3–22 Hz), soft
        // at a slow idle and strongest at full power, plus an uneven roughness, and a big irregular shudder only for
        // the starter and an engine spinning up or dying below ~450 rpm. Turbine: a fine whine, a deep roar from ~60%
        // N1, and the afterburner (throttle past ~90%) as a heavy rumble.
        let k = f.engine * 1.4; // the Engine slider at 100% gives ~0.22 at idle, ~0.39 at full power
        self.engine_rough += (-self.engine_rough / 0.012) * dt + rng.randn2() * dt.sqrt() * 8.0;
        let mut eng = ZERO;
        if d.n1 < 1.0 && (d.rpm > 30.0 || d.starter == Some(true)) {
            let hz = clamp(d.rpm / 120.0, 3.0, 22.0);
            self.engine_phase = (self.engine_phase + dt * 2.0 * PI * hz) % (2.0 * PI);
            let spin = (d.rpm / 300.0).min(1.0);
            let catching = if d.starter == Some(true) { 1.0 } else { clamp01((450.0 - d.rpm) / 300.0) * spin };
            let freq_scale = clamp((hz / 20.0).powf(1.5), 0.12, 1.0);
            let beat = (0.16 + 0.12 * d.throttle) * spin * k * freq_scale * self.engine_phase.sin();
            let rough_size = (0.02 + 0.22 * catching) * k;
            eng += V2::new(0.45, 1.0) * beat;
            eng += V2::new(self.engine_rough.x * 0.6, self.engine_rough.y) * rough_size;
        } else if d.n1 > 5.0 {
            self.jet_roar += (-self.jet_roar / 0.02) * dt + rng.randn2() * dt.sqrt() * 10.0;
            let p = clamp01((d.n1 - 60.0) / 40.0);
            let whine = (t * 2.0 * PI * 19.0).sin() * 0.04 * (0.3 + d.n1 / 100.0) * k;
            let ab = if d.throttle > 0.9 { ((d.throttle - 0.9) / 0.08).min(1.0) * 0.16 } else { 0.0 };
            let roar_size = (0.10 * p + ab) * k;
            eng += V2::new(0.3, 1.0) * whine;
            eng += V2::new(self.jet_roar.x * 0.5, self.jet_roar.y) * roar_size;
        }
        // DCS: its modules shake the stick themselves (engine, guns, stall), so Trim's engine is only a trace
        if self.dcs_driving {
            eng *= 0.15;
        }
        let eng_len = eng.length();
        if eng_len > 0.45 {
            eng *= 0.45 / eng_len;
        }
        self.engine_level = eng_len.min(0.45);
        out += eng;
        self.fx_parts[0] = ground;
        self.fx_parts[1] = eng;
        // gear and flaps: a rumble while they move, a clunk as the gear locks, and buffet from gear hanging in the wind
        let gear_rate = (d.gear_pct - self.last_gear_pct).abs() / dt.max(0.001);
        self.gear_moving += ((if gear_rate > 0.02 { 1.0 } else { 0.0 }) - self.gear_moving) * (dt * 6.0).min(1.0);
        if (self.last_gear_pct < 0.98 && d.gear_pct >= 0.98) || (self.last_gear_pct > 0.02 && d.gear_pct <= 0.02) {
            self.jolt += V2::new(0.0, 0.07 * f.systems);
            self.jolt_aero += V2::new(0.0, 0.07 * f.systems);
        }
        self.last_gear_pct = d.gear_pct;
        let flap_rate = (d.flaps - self.last_flaps).abs() / dt.max(0.001);
        self.flaps_moving += ((if flap_rate > 0.01 { 1.0 } else { 0.0 }) - self.flaps_moving) * (dt * 6.0).min(1.0);
        self.last_flaps = d.flaps;
        let windy = if d.on_ground { 0.0 } else { (self.live.map(|l| l.speed).unwrap_or(0.0) / 160.0).min(1.0) };
        let shake = self.gear_moving * 0.035 + self.flaps_moving * 0.02 + if d.gear_pct > 0.5 { 0.012 * windy } else { 0.0 };
        let systems = V2::new(self.rumble.x * 0.5, self.rumble.y) * shake * f.systems;
        out += systems;
        self.fx_parts[2] = systems;
        out
    }

    /// The surface's texture (Trim's own) from CONTACT POINT COMPRESSION: each leg's compression high-passed
    /// (~0.12 s) is that wheel riding over a bump; their RMS, smoothed over ~0.3 s, is the roughness. Returns the
    /// rumble's multiplier (1 smooth … 3 rough) and the legs' bumps (unscaled), or None without per-leg data. A leg
    /// in the air, or just touching down, restarts its filter (the touchdown thump is `leg_touchdowns`').
    fn surface_texture(&mut self, d: &SimData, dt: f64) -> Option<(f64, V2)> {
        let comps = [d.contact_compress_0, d.contact_compress_1, d.contact_compress_2];
        if comps.iter().all(Option::is_none) {
            self.comp_lp = [None; 3];
            self.rough = 0.0;
            return None;
        }
        let k = (dt / 0.12).min(1.0);
        let (mut bumps, mut sq, mut n) = (ZERO, 0.0, 0.0);
        for (leg, c) in comps.iter().enumerate() {
            let Some(c) = c.filter(|c| c.is_finite()) else {
                self.comp_lp[leg] = None;
                continue;
            };
            let lp = match self.comp_lp[leg] {
                Some(lp) if lp >= 0.01 && c >= 0.01 => lp,
                _ => c,
            };
            let hp = c - lp;
            self.comp_lp[leg] = Some(lp + hp * k);
            bumps += LEG_DIR[leg] * hp;
            sq += hp * hp;
            n += 1.0;
        }
        let rms = if n > 0.0 { (sq / n).sqrt() } else { 0.0 };
        self.rough += (rms - self.rough) * (dt / 0.3).min(1.0);
        Some((1.0 + clamp(self.rough / ROUGH_REF, 0.0, 2.0), bumps))
    }

    /// Extra spring stiffness per axis (0…1+), from G and airspeed (`springs()`).
    pub fn springs(&self, f: &SimFeel) -> V2 {
        let s = self.live.map(|l| l.speed).unwrap_or(self.speed);
        let q = 2.2f64.min((s / 160.0) * (s / 160.0));
        let from_speed = f.speed_weight * 0.0f64.max(q - 0.3) * 0.8;
        let from_g = f.g_weight * clamp((self.load - 1.0) / 6.0, 0.0, 1.3) * 1.2;
        let slack = 1.0 - 0.75 * self.stall;
        let k = V2::new((from_speed * f.roll_share * 1.2) * slack, (from_speed + from_g) * slack);
        // live MSFS: never less than a gentle centring, even parked (the airflow springs build on top of it)
        if self.live.is_some() {
            return k.max(V2::splat(0.5 * f.centring));
        }
        k
    }

    /// `buffetLevel`
    pub fn buffet_level(&self) -> f64 {
        if let Some(l) = self.live {
            return l.onset.max(self.stall).max(l.flutter);
        }
        let onset = clamp01((self.aoa - 11.0) / 5.0);
        let flutter = clamp01((self.speed - 275.0) / 40.0);
        onset.max(self.stall).max(flutter)
    }

    /// `forces(dt, model)`: the flight force. x: + pushes right, y: + pushes back.
    fn forces(&mut self, dt: f64, i: &FlightIn, rng: &mut Rng, notes: &mut Vec<Note>) -> V2 {
        self.dcs_driving = self.live_now && i.dcs_active;
        self.fx_parts = [ZERO; 3];
        let f = i.profile;
        let t = i.t;
        let stick = i.stick;
        let mut out = ZERO;
        let mut live_spring = false;

        if let (true, Some(target)) = (self.ghost_on, self.ghost_target) {
            // the stick flies itself: a soft, well-damped hold toward where Trim wants it, the push rate-limited too
            let err = target - stick;
            // the integral slowly finds whatever push the base's own spring needs
            self.ghost_i = (self.ghost_i + err * dt * 1.1).clamp(-0.6, 0.6);
            let want = target * 0.6 + err * 0.8 + self.ghost_i - i.hold_vel * 0.18;
            self.ghost_push = glide(self.ghost_push, want, 1.6 * dt);
            out += self.ghost_push;
            // the pilot takes over by moving the stick away from where Trim is taking it (or holding it far off);
            // the smoothed speed keeps the engine's shake from reading as a grab
            self.ghost_vel += (i.hold_vel - self.ghost_vel) * (dt / 0.15).min(1.0);
            let fighting = err.length() > 0.35 && self.ghost_vel.dot(err) < -0.4;
            let held_off = err.length() > 0.7;
            self.takeover = if fighting { self.takeover + dt } else if held_off { self.takeover + dt * 0.25 } else { 0.0f64.max(self.takeover - dt) };
            if self.takeover > 0.4 {
                self.takeover_note = format!("{} err {:.2},{:.2} vel {:.2},{:.2}", if fighting { "fighting" } else { "held off" },
                                             err.x, err.y, self.ghost_vel.x, self.ghost_vel.y);
                self.ghost_on = false;
                self.ghost_target = None;
                notes.push(Note::TookControl);
            }
        } else if self.dcs_driving {
            // DCS is driving the stick's feel itself (its own FFB, relayed): its springs, trim and forces replace
            // Trim's spring and G model. Trim's own shakes below step back so the two don't pile up (2026-12-20: the
            // Su-25T shook constantly): engine to 15%, turbulence to 30%, buffet and the airframe hum and rattle off.
            // The runway stays at 60%: DCS has none.
        } else if let (true, Some(l)) = (self.live_now, self.live) {
            // live: the force builds over the whole travel, and G stiffens the stick as well as pushing it back:
            // stiffness = centring + speed + G, the spring progressive, a smaller per-G push on top. F/A-18 as tuned:
            // ~0.15 for a light pull at 1 G, ~0.75 holding 4 G, the 0.9 ceiling from ~5 G.
            let c = f.centring / 0.5;
            let sf = clamp01(((l.speed / 160.0) * (l.speed / 160.0) - 0.2) / 1.3);
            let slack = 1.0 - 0.75 * self.stall;
            let flying = self.live_data.as_ref().map(|d| !d.on_ground && d.ias > 40.0).unwrap_or(false);
            let gw = f.g_weight / 0.6;
            let g_load = if flying { clamp((self.load - 1.0) / 1.0f64.max(f.g_range), -0.25, 1.3) } else { 0.0 };
            let g_stiff = 0.5 * gw * 0.0f64.max(g_load);
            let kx = (0.15 * c + 0.3 * (f.speed_weight / 0.4) * (f.roll_share / 0.45) * sf + g_stiff * (f.roll_share / 0.45) * 0.4) * slack;
            let ky = (0.2 * c + 0.3 * (f.speed_weight / 0.4) * sf + g_stiff) * slack;
            let per_g = 0.25 * gw * g_load * slack;
            let prog = |v: f64| v * (1.0 + 0.9 * v.abs());
            // trim follow (Trim's own, not in the Swift): the spring centres where the sim's trim puts the stick
            let rel = stick - self.trim_centre;
            out += V2::new(-kx * prog(rel.x), -ky * prog(rel.y) - per_g);
            // breakout: a fly-by-wire stick (and a heavy yoke) takes a definite push to leave centre (F/A-18 ≈ 0.05)
            let bo = 0.0f64.max(f.centring - 0.35) * 0.2;
            if bo > 0.0 {
                out -= V2::new((rel.x / 0.06).tanh(), (rel.y / 0.06).tanh()) * bo * slack;
            }
            live_spring = true;
            // Trim's own option: the travel shrinks with speed (a stiff wall), pitch to 0.58, roll to 0.79
            if i.options.travel_shrink {
                let shrink = clamp01((l.speed / 160.0 - 1.0) / 0.57);
                let wall = |v: f64, limit: f64| -3.0 * (v.abs() - limit).max(0.0) * v.signum();
                out += V2::new(wall(stick.x, 1.0 - 0.21 * shrink), wall(stick.y, 1.0 - 0.42 * shrink));
            }
        } else {
            // heavier controls: a spring on top of the base's own, scaled by G and speed
            let k = self.springs(f);
            out -= V2::new(k.x * stick.x, k.y * stick.y) * 3.0;
        }
        let held = out;

        // turbulence: gusts push the stick around, chop taps it
        let chop = (t * 2.0 * PI * 11.3 + (t * 3.1).sin() * 2.0).sin() * 0.11;
        let mut bumps = (self.gust * 0.5 + V2::new(chop * 0.7, chop * 1.3)) * self.turb * f.turbulence * 2.2;
        if self.live_now {
            // live: quick light taps that follow the jolts, never a slow shove
            self.chop_noise += (-self.chop_noise / 0.03) * dt + rng.randn2() * dt.sqrt() * 8.0; // about unit size
            bumps = (V2::new(self.chop_noise.x * 0.5, self.chop_noise.y) * 0.08 + self.gust * 0.1) * self.turb * (f.turbulence / 0.7);
            bumps = bumps.clamp(-0.15, 0.15);
            if self.dcs_driving {
                bumps *= 0.3;
            }
        }
        out += bumps;

        // buffet and flutter: a fast shudder, mostly in pitch
        let b = if self.dcs_driving { 0.0 } else { self.buffet_level() };
        let mut buffet = ZERO;
        if b > 0.0 {
            let s = (t * 2.0 * PI * 14.5).sin() * 0.7 + (t * 2.0 * PI * 9.2).sin() * 0.3;
            buffet = V2::new(s * 0.4, s) * b * 0.5 * f.buffet;
            out += buffet;
        }

        // the afterburner's rattle and the guns (demos)
        let mut rattle = ZERO;
        if self.afterburner {
            let a = (t * 2.0 * PI * 31.0).sin() * 0.5 + (t * 2.0 * PI * 17.5).sin() * 0.5;
            rattle += V2::new(a * 0.015, a * 0.03);
        }
        let afterburner = rattle;
        if self.running && demo_guns(i) {
            let r = if (t * 2.0 * PI * 18.0).sin() > 0.0 { 1.0 } else { -1.0 };
            rattle += V2::new(rng.randn() * 0.03, r * 0.1 + 0.04) * f.guns * 1.4;
        }
        out += rattle;

        let mut fx = ZERO;
        if self.live_now {
            if let Some(d) = self.live_data.take() {
                fx = self.live_effects(&d, dt, f, t, rng).clamp(-0.25, 0.25);
                self.live_data = Some(d);
            }
        }
        out += fx;

        // Trim's own MSFS additions (not in the Swift), each zero while its profile knob is 0
        let (mut controls, mut shaker, mut wheels, mut rotor, mut aero) = (ZERO, ZERO, ZERO, ZERO, ZERO);
        if self.live_now {
            if let Some(d) = self.live_data.take() {
                aero = self.aero_effects(&d, f, t);
                // the gun, when DCS's own force feedback doesn't already carry it
                if !self.dcs_driving && t < self.guns_until && f.weapons > 0.0 {
                    let r = if (t * 2.0 * PI * 18.0).sin() > 0.0 { 1.0 } else { -1.0 };
                    let gun = V2::new((t * 2.0 * PI * 23.0).sin() * 0.02, r * 0.07 + 0.03) * f.weapons;
                    rattle += gun; // the gun is the rattle part, as in the demos
                    out += gun;
                }
                self.live_data = Some(d);
            }
        }
        // helicopters (any sim): the rotor's effects; DCS's own force feedback present, they step back like the bumps
        if self.live_now && f.rotor > 0.0 {
            if let Some(d) = self.live_data.take() {
                rotor = self.rotor_effects(&d, dt, f.rotor, t) * if self.dcs_driving { 0.3 } else { 1.0 };
                self.live_data = Some(d);
            }
        }
        if self.live_now && !self.dcs_driving {
            if live_spring {
                controls = (V2::new(0.0, self.droop + self.decel) + self.damping).clamp(-0.2, 0.2);
            }
            shaker = shaker_force(t, self.shaker_level, f.shaker, f.shaker_hz);
            if let Some(d) = self.live_data.take() {
                wheels = self.wheel_effects(&d, dt, f, t);
                self.live_data = Some(d);
            }
        }
        out += controls + shaker + wheels + rotor + aero;
        let mid_total = out;

        // the airframe: a faint hum that grows with speed, so the stick never feels dead
        let hum = if self.dcs_driving { 0.0 } else { (t * 2.0 * PI * 23.0).sin() * 0.025 * 1.5f64.min(self.live.map(|l| l.speed).unwrap_or(self.speed) / 220.0) };
        let hum_v = V2::new(hum * 0.5, hum);
        out += hum_v;
        // live: air loads rattle the airframe as dynamic pressure builds (fast and low shakes; slow and high doesn't)
        let mut airframe = ZERO;
        if self.live_now && !self.dcs_driving {
            if let Some(d) = self.live_data.as_ref().filter(|d| !d.on_ground) {
                let ias = d.ias;
                self.airframe += (-self.airframe / 0.015) * dt + rng.randn2() * dt.sqrt() * 11.0;
                let q = (ias / 350.0) * (ias / 350.0);
                let size = 0.03 * 2.5f64.min(0.0f64.max(q - 0.3)) * (f.turbulence / 0.5);
                airframe = V2::new(self.airframe.x * 0.5, self.airframe.y) * size;
                out += airframe;
            }
        }

        out += self.jolt;
        self.force = out;
        // by source: the live effects' clamp scales its three parts per axis
        let [g, e, s] = self.fx_parts;
        let k = clamp_ratio(g + e + s, fx);
        let per = |v: V2| V2::new(v.x * k.x, v.y * k.y);
        let other_jolt = self.jolt - self.jolt_ground - self.jolt_aero - self.jolt_weapons;
        self.sources = Sources {
            spring: held + controls,
            stall: buffet + shaker,
            ground: per(g) + wheels + self.jolt_ground,
            engine: per(e) + afterburner,
            aero: aero + per(s) + self.jolt_aero,
            weapons: rattle - afterburner + self.jolt_weapons,
            rotor,
            turbulence: bumps + hum_v + airframe + other_jolt,
            ..Sources::default()
        };
        self.parts = Parts { held, bumps, buffet, rattle, effects: fx, hum: hum_v, airframe, jolt: self.jolt, controls,
                             shaker, wheels, rotor, aero, log_total: mid_total, total: out };
        out
    }
}

impl Flight {
    /// Brake shudder and nosewheel shimmy (Trim's own, MSFS only), on the ground. Phases advance with their
    /// frequency, so a changing speed never jumps.
    fn wheel_effects(&mut self, d: &SimData, dt: f64, f: &SimFeel, t: f64) -> V2 {
        if d.source != Source::Msfs || !d.on_ground || d.ground_kt <= 1.0 || (f.brakes <= 0.0 && f.shimmy <= 0.0) {
            return ZERO;
        }
        let gs = d.ground_kt;
        let mut out = ZERO;
        // brake shudder: the brakes' judder, quicker with speed (12–30 Hz), size from brake pressure × groundspeed.
        // The parking brake counts as full brakes (moving with it set).
        let (left, right) = brake_pedals(d);
        let brake = left.max(right).max(if d.parking_brake { 1.0 } else { 0.0 });
        if f.brakes > 0.0 && brake > 0.0 {
            let hz = (12.0 + 0.25 * gs).min(30.0);
            self.shudder_phase = (self.shudder_phase + dt * 2.0 * PI * hz) % (2.0 * PI);
            let level = clamp01(brake) * clamp01(gs / 40.0);
            let uneven = 0.7 + 0.3 * (t * 2.0 * PI * 3.3).sin();
            // one brake harder than the other twists the stick a little in roll
            let s = self.shudder_phase.sin() * 0.1 * f.brakes * level * uneven;
            out += V2::new(s * (0.2 + 0.3 * (right - left)), s);
        }
        // shimmy: the nose wheel's wobble, in roll, from 5 kt, full from 12 to 50 kt, gone by 80 kt and when the nose
        // wheel lifts
        if f.shimmy > 0.0 && nose_on_ground(d) != Some(false) {
            let bell = clamp01((gs - 5.0) / 7.0) * clamp01((80.0 - gs) / 30.0);
            let hz = 12.0 + 3.0 * clamp01(gs / 80.0);
            self.shimmy_phase = (self.shimmy_phase + dt * 2.0 * PI * hz) % (2.0 * PI);
            let beat = 0.6 + 0.4 * (t * 2.0 * PI * 0.7).sin();
            out += V2::new(self.shimmy_phase.sin() * 0.06 * f.shimmy * bell * beat, 0.0);
        }
        out.clamp(-0.2, 0.2)
    }
}

impl Flight {
    /// A helicopter's rotor through the cyclic (Trim's own), in the air, `size` from the profile:
    /// - translational lift: a 2-per-rev shudder as the airspeed passes ~10–40 kt (MOZA: 5–20 m/s), most at 15–25;
    /// - vortex ring state: sinking faster than 500 ft/min below ~30 kt, a heavy irregular low shake (3–7 Hz);
    /// - blade slap: descending (or pulling G) at 40–100 kt, a sharp knock twice per rev.
    ///
    /// The rotor turns at ~11 Hz two-per-rev (the UH-1H's 324 rpm, two blades) until the sims send rotor RPM.
    fn rotor_effects(&mut self, d: &SimData, dt: f64, size: f64, t: f64) -> V2 {
        if d.on_ground {
            return ZERO;
        }
        let ias = d.ias.max(0.0);
        // two blades: twice the rotor's rpm, from the sim when it sends it
        let hz = d.rotor_rpm.filter(|r| *r > 50.0).map(|r| r / 60.0 * 2.0).unwrap_or(ROTOR_2REV_HZ);
        self.blade_phase = (self.blade_phase + dt * 2.0 * PI * hz) % (2.0 * PI);
        let two_rev = self.blade_phase.sin();
        let mut out = ZERO;
        let etl = clamp01((ias - 10.0) / 6.0) * clamp01((40.0 - ias) / 15.0);
        if etl > 0.0 {
            out += V2::new(two_rev * 0.7, two_rev * 0.5) * 0.08 * etl;
        }
        let vrs = clamp01((-d.vs - 500.0) / 800.0) * clamp01((30.0 - ias) / 15.0);
        if vrs > 0.0 {
            let w = |hz: f64, p: f64| (t * 2.0 * PI * hz + p).sin();
            let lurch = V2::new(w(3.1, 0.0) * 0.6 + w(7.3, 1.0) * 0.4, w(4.7, 2.0) * 0.6 + w(5.9, 0.5) * 0.4);
            out += lurch * 0.12 * vrs;
        }
        let speed_band = clamp01((ias - 40.0) / 10.0) * clamp01((100.0 - ias) / 15.0);
        let slap = speed_band * clamp01(clamp01((-d.vs - 200.0) / 500.0) + clamp01((d.g - 1.5) / 1.0));
        if slap > 0.0 {
            let knock = two_rev.max(0.0).powi(8);
            out += V2::new(knock * 0.3, knock) * 0.07 * slap;
        }
        (out * size).clamp(-0.2, 0.2)
    }
}

impl Flight {
    /// Air loads beyond the Swift (any sim, each zero without its data):
    /// - transonic buffet: from the profile's Mach (or MACH MAX OPERATE − 0.05, else 0.8) rising over 0.15 Mach, full
    ///   to Mach 1.0, gone by 1.1; 18 + 29 Hz, mostly pitch. DCS's own force feedback driving: 30%;
    /// - spoilers or speedbrake out: a rumble (11 + 18 Hz) growing with their extension × dynamic pressure;
    /// - the canopy open in the wind: a slow shake (6.5 + 9 Hz) growing with airspeed.
    ///
    /// The last two are sized by the profile's systems knob, at full size in DCS too (its force feedback makes
    /// neither).
    fn aero_effects(&mut self, d: &SimData, f: &SimFeel, t: f64) -> V2 {
        let w = |hz: f64| (t * 2.0 * PI * hz).sin();
        let mut out = ZERO;
        if let (true, Some(m)) = (f.transonic > 0.0, d.mach) {
            let m0 = if f.transonic_mach > 0.0 {
                f.transonic_mach
            } else {
                d.mmo.filter(|x| *x > 0.3).map(|x| x - 0.05).unwrap_or(0.8)
            };
            let level = clamp01((m - m0) / 0.15) * clamp01((1.1 - m) / 0.1);
            if level > 0.0 {
                let s = w(18.0) * 0.6 + w(29.0) * 0.4;
                out += V2::new(s * 0.35, s) * 0.08 * f.transonic * level * if self.dcs_driving { 0.3 } else { 1.0 };
            }
        }
        let v_ref = if d.vc > 30.0 { d.vc } else if d.vs1 > 20.0 { d.vs1 * 2.4 } else { 120.0 };
        let q = ((d.ias.max(0.0) / v_ref) * (d.ias.max(0.0) / v_ref)).min(1.5);
        let spoilers = d.spoiler_handle.or_else(|| match (d.spoiler_left, d.spoiler_right) {
            (None, None) => None,
            (l, r) => Some(l.unwrap_or(0.0).max(r.unwrap_or(0.0))),
        });
        let brakes = clamp01(spoilers.unwrap_or(0.0).max(d.speedbrake.unwrap_or(0.0)));
        if brakes > 0.0 && !d.on_ground {
            let s = w(11.3) * 0.6 + w(17.9) * 0.4;
            out += V2::new(s * 0.4, s) * 0.05 * f.systems * brakes * q;
        }
        let canopy = clamp01(d.canopy.unwrap_or(0.0));
        if canopy > 0.0 {
            let s = w(6.5) * 0.6 + w(9.1) * 0.4;
            out += V2::new(s * 0.6, s) * 0.04 * f.systems * canopy * clamp01(d.ias / 120.0);
        }
        out.clamp(-0.2, 0.2)
    }

    /// Per-leg touchdowns (CONTACT POINT COMPRESSION): each leg thumps as it first compresses, sized like the
    /// Swift's single thump by the sink rate just before. The nose (or tail) wheel thumps in pitch; the mains split
    /// between pitch and a twist in roll (1 left, 2 right: a left main first rolls the stick left).
    fn leg_touchdowns(&mut self, d: &SimData, f: &SimFeel) {
        let now = [d.contact_compress_0, d.contact_compress_1, d.contact_compress_2];
        let size = 0.2f64.min(-self.air_vs / 2500.0).max(0.0) * (f.ground * 1.5).min(1.0);
        for (leg, c) in now.iter().enumerate() {
            let Some(c) = *c else { continue };
            if self.legs[leg] < 0.01 && c >= 0.01 && self.air_vs < -60.0 {
                let j = LEG_DIR[leg] * size;
                self.jolt += j;
                self.jolt_ground += j;
            }
            self.legs[leg] = c;
        }
    }

    /// DCS's weapon counters: a store released kicks the stick (the aircraft lightens), a flare or chaff drop
    /// taps it, and falling gun rounds mean the gun is firing (its rattle, in `forces`). DCS's own force feedback
    /// makes none of the kicks, so they come at full size.
    fn weapon_kicks(&mut self, d: &SimData, f: &SimFeel, t: f64) {
        let now = [d.gun_rounds, d.stores, d.chaff, d.flares];
        for (k, (was, n)) in self.counters.iter().zip(now).enumerate() {
            let (Some(was), Some(n)) = (*was, n) else { continue };
            if n >= was || f.weapons <= 0.0 {
                continue;
            }
            // a salvo kicks harder than one release: √(how many), up to 2×
            let many = ((was - n) as f64).sqrt().min(2.0);
            match k {
                0 => self.guns_until = t + 0.15,
                1 => {
                    let j = V2::new(0.0, 0.10 * f.weapons * many);
                    self.jolt += j;
                    self.jolt_weapons += j;
                }
                _ => {
                    let j = V2::new(if k == 2 { -0.02 } else { 0.02 }, 0.03) * f.weapons * many;
                    self.jolt += j;
                    self.jolt_weapons += j;
                }
            }
        }
        self.counters = now;
    }
}

/// Which way each leg's thump or bump pushes the stick: the nose (or tail) wheel in pitch, the mains split between
/// pitch and a twist in roll (1 left, 2 right: a left main rolls the stick left). + y pushes back.
const LEG_DIR: [V2; 3] = [V2 { x: 0.0, y: -0.6 }, V2 { x: -0.3, y: -0.5 }, V2 { x: 0.3, y: -0.5 }];

/// The surface's texture: a leg's compression high-pass (0…1 of its stroke) of this RMS counts as rough (grass,
/// a rough strip), and pushes the stick by `TEXTURE_GAIN` per unit. Guesses until real per-leg recordings arrive.
pub const ROUGH_REF: f64 = 0.01;
pub const TEXTURE_GAIN: f64 = 2.0;

/// A two-bladed rotor's two-per-rev, Hz (324 rpm).
pub const ROTOR_2REV_HZ: f64 = 324.0 / 60.0 * 2.0;

/// The toe brakes (BRAKE LEFT/RIGHT POSITION, 0…1); 0 when the packet doesn't say.
fn brake_pedals(d: &SimData) -> (f64, f64) {
    (clamp01(d.brake_left.unwrap_or(0.0)), clamp01(d.brake_right.unwrap_or(0.0)))
}

/// The nose wheel on the ground (GEAR IS ON GROUND:0); None when the packet doesn't say.
fn nose_on_ground(d: &SimData) -> Option<bool> {
    d.nose_on_ground
}

/// MSFS's body rates (ROTATION VELOCITY BODY X, Z) turned into the stick's sense: x + rolling right, y + pitching
/// up. Assumed to share PLANE PITCH/BANK DEGREES' signs (+ nose down, + left wing down), so both flip; to be checked
/// in MSFS (`RATE_SIGN`).
pub const RATE_SIGN: V2 = V2 { x: -1.0, y: -1.0 };

/// The aircraft's pitch and roll rates, deg/s, in the stick's sense; None when the packet lacks them.
fn body_rates(d: &SimData) -> Option<V2> {
    Some(V2::new(d.rot_z? * RATE_SIGN.x, d.rot_x? * RATE_SIGN.y))
}

/// Rate damping's push for `rates` (deg/s, x + rolling right, y + pitching up): against the rotation, full at
/// 90°/s of roll and 30°/s of pitch, × dynamic pressure against the aircraft's reference speed (VC, else 2.4 × VS1,
/// else 120 kt; up to 1.5×), × 0.15 × the knob.
pub fn damping_push(rates: V2, d: &SimData, size: f64) -> V2 {
    let v_ref = if d.vc > 30.0 { d.vc } else if d.vs1 > 20.0 { d.vs1 * 2.4 } else { 120.0 };
    let q = ((d.ias.max(0.0) / v_ref) * (d.ias.max(0.0) / v_ref)).min(1.5);
    let r = V2::new(rates.x / 90.0, rates.y / 30.0).clamp(-1.0, 1.0);
    r * (-0.15 * size * q)
}

/// The braking deceleration's push (+ back): forward, from 1.5 ft/s² of deceleration along the nose (rolling drag
/// is less) to full at 10 ft/s² (≈0.3 G, hard braking), × 0.12 × the brakes knob.
pub fn decel_push(d: &SimData, size: f64) -> f64 {
    if d.ground_kt <= 1.0 {
        return 0.0;
    }
    let decel = (-d.az).max(0.0);
    -0.12 * size * clamp01((decel - 1.5) / 8.5)
}

/// Dynamic pressure, pounds per square foot, at `kt` equivalent airspeed (sea-level density).
pub fn q_at_kt(kt: f64) -> f64 {
    let fps = kt * 1.687_81;
    0.5 * 0.002_376_9 * fps * fps
}

/// The propeller's wash over the tail, as an airspeed² (kt²): momentum theory's far-wake gain 2T/(ρA) from PROP
/// THRUST and the profile's diameter (and AMBIENT DENSITY, else sea level). None without both.
pub fn prop_wash_kt2(d: &SimData, diameter: f64) -> Option<f64> {
    let thrust = d.prop_thrust?;
    if diameter <= 0.0 {
        return None;
    }
    let rho = d.density.filter(|r| *r > 0.1).unwrap_or(1.225);
    let area = PI * (diameter / 2.0) * (diameter / 2.0);
    let ms2 = 2.0 * thrust.max(0.0) * 4.448_22 / (rho * area);
    Some(ms2 * 1.943_84 * 1.943_84)
}

/// Elevator droop's push (+ back): `size` × the share of the tail not yet held up by airflow. Airflow is airspeed
/// plus prop wash, against the stall speed (VS1, else 50 kt). The wash comes from PROP THRUST and the propeller's
/// diameter when the sim sends it; otherwise up to 0.8 of the stall speed's worth at full throttle, with the engine
/// running.
pub fn droop_push(d: &SimData, size: f64, prop_diameter: f64) -> f64 {
    let v_fly = if d.vs1 > 20.0 { d.vs1 } else { 50.0 };
    let running = d.rpm > 300.0 || d.n1 > 20.0;
    let wash2 = prop_wash_kt2(d, prop_diameter).unwrap_or_else(|| {
        let wash = if running { 0.8 * clamp01(d.throttle) * v_fly } else { 0.0 };
        wash * wash
    });
    let v2 = d.ias.max(0.0) * d.ias.max(0.0) + wash2;
    let held = clamp01(v2 / (v_fly * v_fly));
    0.15 * size * (1.0 - held)
}

/// The stick shaker: a near-square rattle at `hz` (5…30, 0 = 26), mostly fore and aft, at `level` (0…1) × the
/// profile's `size`.
pub fn shaker_force(t: f64, level: f64, size: f64, hz: f64) -> V2 {
    if level <= 0.0 || size <= 0.0 {
        return ZERO;
    }
    let hz = if hz > 0.0 { hz.clamp(5.0, 30.0) } else { 26.0 };
    let s = (3.0 * (t * 2.0 * PI * hz).sin()).tanh() / 3.0f64.tanh();
    V2::new(0.15 * s, s) * 0.12 * size * level
}

fn demo_guns(i: &FlightIn) -> bool {
    i.demo.map(|d| d.guns_firing).unwrap_or(false)
}
