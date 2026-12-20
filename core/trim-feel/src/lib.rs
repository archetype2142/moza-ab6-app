//! The force engine (docs/core-plan.md §2 trim-feel): pure, deterministic, no I/O, clocks or threads.
//!
//! A line-by-line port of the Mac app's live force path, which wins wherever the older Windows port
//! (`windows/src/{feel,force}.rs`) differs:
//! - `flight`: Sources/Fly/FlightSim.swift (`tick`'s live decision, `follow`, `followAutopilot`, `liveEffects`,
//!   `forces` with every branch, `springs`, `buffetLevel`)
//! - `hold`: Sources/Model+Hold.swift (trim hold, envelope, shake guard) and ForceFeedback.swift `stream()`'s
//!   hold-vs-strength split
//! - `dcs`: Sources/Fly/DCSForce.swift (DCS FFB synthesis, fed `FfbOp`s)
//! - `travel`: Sources/Model+Travel.swift (usable-travel shaping and the finder)
//! - `profile`: Sources/Fly/AircraftFeel.swift and `SimFeel`/`FeelSettings`
//!
//! In the Mac app two timers drive this: FlightSim's (100 Hz) makes `simForce` and the input loop's `tickForce`
//! (120 Hz) mixes it. [`Feel::tick`] runs both in that order on one clock; [`Feel::flight_step`] and
//! [`Feel::hold_step`] are the two halves, for replaying recordings that captured the two loops separately.

#![allow(clippy::manual_clamp)] // Swift's max(lo, min(hi, v)), kept as written

pub mod dcs;
pub mod drive;
pub mod gate;
pub mod flight;
pub mod guard;
pub mod hold;
pub mod profile;
pub mod rng;
pub mod travel;
pub mod v2;

pub use dcs::DcsFfb;
pub use drive::{Drive, DriveInput, DriveStatus};
pub use flight::{in_menu, DemoInput, FeelOptions, LiveFeel, Note, Parts, Sources};
pub use hold::{magnitudes, mix, HoldState, StreamMagnitudes};
pub use profile::{FeelSettings, SimFeel};
pub use travel::{TravelLimits, TravelProbe, TravelStep};
pub use trim_proto::{FfbOp, SimData};
pub use v2::V2;

use flight::{Flight, FlightIn};
use hold::HoldIn;
use rng::Rng;
use serde::{Deserialize, Serialize};

/// Everything one tick reads. The stick is the travel-shaped one; the clock is the caller's (seconds, any epoch,
/// but the same one passed to [`Feel::apply_ffb`]).
#[derive(Clone, Debug, PartialEq)]
pub struct FeelInput {
    pub t: f64,
    pub dt: f64,
    /// −1…1, +right, +back (travel-shaped: `TravelLimits::shape`).
    pub stick: [f64; 2],
    /// Before travel shaping (for the travel finder and the recording; the force itself never reads it).
    pub stick_raw: [f64; 2],
    /// The newest packet (`SimLink.latest`), repeated between packets.
    pub sim: Option<SimData>,
    /// The packet is under 0.6 s old (`SimLink.fresh`).
    pub sim_fresh: bool,
    pub settings: FeelSettings,
    pub profile: SimFeel,
    /// `feel.centerX/Y`: Trim's own trim point.
    pub trim_point: [f64; 2],
    pub force_on: bool,
    /// Stop force (`forceHalted`).
    pub halted: bool,
    /// The base is connected.
    pub connected: bool,
    /// "Feel the sim" (`model.feelSim`).
    pub feel_sim: bool,
    /// "Autopilot moves the stick" (`model.apMovesStick`).
    pub ap_moves_stick: bool,
    /// A Swift demo is flying (None in live use).
    pub demo: Option<DemoInput>,
    /// "Stick follows sim trim" (Trim's own, not in the Swift): live MSFS moves the stick's resting centre with the
    /// sim's elevator and aileron trim, by the profile's `trim_pitch`/`trim_roll`. The stick must then go to the sim
    /// relative to `FeelOutput::stick_centre`, or the sim counts the trim twice. The app's default is on; off here,
    /// so an input built without it behaves as before.
    pub trim_follow: bool,
    /// Trim follow's ratio (0…1): 1 = 1:1 with the sim's trim in full-travel units ("Full", the default), less for a
    /// "Custom" share (MOZA suggests 0.2). The autopilot following the stick wins over trim follow: while it flies
    /// the stick, the hold doesn't pull to the trim centre (the centre still tracks the trim, for the hand-back).
    pub trim_follow_ratio: f64,
    /// Trim's own MSFS options (dynamic pressure, travel shrinking with speed).
    pub options: FeelOptions,
    /// Drive (the base as a gear shifter): the car's controls. While it's Some, the car makes the force and nothing
    /// flies, live or demo.
    pub drive: Option<DriveInput>,
}

impl Default for FeelInput {
    fn default() -> FeelInput {
        FeelInput {
            t: 0.0, dt: 0.01, stick: [0.0; 2], stick_raw: [0.0; 2], sim: None, sim_fresh: false,
            settings: FeelSettings::default(), profile: SimFeel::default(), trim_point: [0.0; 2], force_on: true,
            halted: false, connected: true, feel_sim: true, ap_moves_stick: true, demo: None,
            trim_follow: false,
            trim_follow_ratio: 1.0,
            options: FeelOptions::default(),
            drive: None,
        }
    }
}

/// What the screens and the force log read (FlightSim's published state and the values `dumpLive` writes).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub live_now: bool,
    pub live_fresh: bool,
    pub live: Option<LiveFeel>,
    /// Why live force is held off (shake guard), for the MSFS page.
    pub live_note: Option<String>,
    /// The sim's autopilot is moving the stick (the stick's pitch and roll go to the PC as centred then).
    pub ap_flying: bool,
    pub ap_taken_over: bool,
    /// The sim's autopilot is on (live), even when Trim doesn't move the stick for it.
    pub ap_on: bool,
    pub ap_goal: V2,
    pub ghost_on: bool,
    pub takeover: f64,
    pub takeover_note: String,
    pub speed: f64,
    pub load: f64,
    pub aoa: f64,
    pub stall: f64,
    pub turb: f64,
    pub buffet: f64,
    /// The readout's weights: 1 + springs × 2.2.
    pub pitch_weight: f64,
    pub roll_weight: f64,
    pub envelope: f64,
    pub rolled: f64,
    pub ground_level: f64,
    pub engine_level: f64,
    pub dcs_active: bool,
    pub dcs_lines: u64,
    pub dcs_running: usize,
    /// Trim follow's centre (stick units, +right, +back): where the stick rests from the sim's trim.
    pub trim_centre: V2,
    /// Elevator droop's push and the stick shaker's level, for the MSFS page.
    pub droop: f64,
    pub shaker: f64,
    /// The Drive car, while it drives.
    pub drive: Option<DriveStatus>,
}

/// One tick's result.
#[derive(Clone, Debug, PartialEq)]
pub struct FeelOutput {
    /// −1…1 before strength (`f`, already enveloped).
    pub stream: [f64; 2],
    /// The trim hold, base torque units (`hf`).
    pub hold: [f64; 2],
    /// Send the stream this tick (else, if `end_stream`, zero and stop it).
    pub streaming: bool,
    pub end_stream: bool,
    /// `forceNow` = stream + hold, for display.
    pub force_now: [f64; 2],
    /// The flight force before the mixer (`simForce`), None when nothing flies.
    pub sim_force: Option<[f64; 2]>,
    /// What DCS's relayed effects asked for this tick.
    pub dcs: Option<[f64; 2]>,
    pub parts: Parts,
    /// The force by source, for a live graph: `stream + hold == sources.total() × envelope` (see `Sources`).
    pub sources: Sources,
    pub notes: Vec<Note>,
    /// The shake guard is holding force off.
    pub shake_guard: bool,
    /// Where the stick rests with no hand on it, from the sim's trim (trim follow; [0, 0] when it doesn't follow).
    /// The stick sender sends `stick − stick_centre` to the sim, so the trim isn't counted twice.
    pub stick_centre: [f64; 2],
    pub status: Status,
}

/// What a recorded mixer sample fixes (see `Feel::hold_step_with`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MixFixed {
    pub dt: Option<f64>,
    pub sim_force: Option<[f64; 2]>,
    pub live_now: bool,
    /// Mix this DCS force (Some(None) = none) instead of the engine's own.
    pub dcs: Option<Option<[f64; 2]>>,
}

/// All filter and phase state.
#[derive(Clone, Debug)]
pub struct Feel {
    rng: Rng,
    flight: Flight,
    drive: Drive,
    /// The last flight half ran the Drive car.
    driving: bool,
    hold: HoldState,
    dcs: DcsFfb,
    shake_guard_until: f64,
    sim_force: Option<V2>,
    notes: Vec<Note>,
    /// The non-finite guard: the last good clock, what was zeroed since the last output, and whether this run of
    /// bad ticks has been noted.
    last_t: f64,
    bad: Vec<&'static str>,
    bad_noted: bool,
}

impl Feel {
    pub fn new(seed: u64) -> Feel {
        Feel {
            rng: Rng::new(seed),
            flight: Flight::default(),
            drive: Drive::default(),
            driving: false,
            hold: HoldState::default(),
            dcs: DcsFfb::new(),
            shake_guard_until: 0.0,
            sim_force: None,
            notes: Vec::new(),
            last_t: 0.0,
            bad: Vec::new(),
            bad_noted: false,
        }
    }

    /// One DCS force-feedback line, as it arrives (same clock as `FeelInput::t`).
    pub fn apply_ffb(&mut self, now: f64, op: &FfbOp) {
        self.dcs.apply(now, op);
    }

    pub fn dcs(&self) -> &DcsFfb {
        &self.dcs
    }

    /// What the last `flight_step` made: `simForce` and its parts (parts are zero when it made none).
    pub fn last_flight(&self) -> (Option<[f64; 2]>, Parts) {
        (self.sim_force.map(V2::arr), if self.sim_force.is_some() { self.flight.parts } else { Parts::default() })
    }

    /// The mixer's state, to start a replay from the middle of a session (a recording starts wherever the user
    /// switched it on).
    pub fn hold_state_mut(&mut self) -> &mut HoldState {
        &mut self.hold
    }

    /// Live MSFS/DCS is driving the force (FlightSim.liveNow).
    pub fn live_now(&self) -> bool {
        self.flight.live_now
    }

    pub fn shake_guard_until(&self) -> f64 {
        self.shake_guard_until
    }

    /// The flight half (FlightSim's tick) then the mixer half (the input loop's `tickForce`).
    pub fn tick(&mut self, i: &FeelInput) -> FeelOutput {
        self.flight_step(i);
        self.hold_step(i)
    }

    /// FlightSim's tick: makes `simForce` from the sim (or the demo). Its notes come out of the next `hold_step`.
    pub fn flight_step(&mut self, i: &FeelInput) {
        let cleaned = guard::clean_input(i, self.last_t);
        let i = match &cleaned {
            Some((c, bad)) => {
                self.bad.extend(bad);
                c
            }
            None => i,
        };
        if let Some(d) = &i.drive {
            // the car drives the lever: nothing flies, live or demo
            if self.flight.live_now || self.flight.ghost_on {
                self.flight = Flight::default();
            }
            self.sim_force = Some(self.drive.step(d, i.dt, &mut self.rng));
            self.driving = true;
            return;
        }
        self.driving = false;
        let fi = FlightIn {
            t: i.t,
            dt: i.dt,
            stick: i.stick.into(),
            sim: i.sim.as_ref(),
            fresh: i.sim_fresh,
            feel_sim: i.feel_sim,
            ap_moves_stick: i.ap_moves_stick,
            connected: i.connected,
            force_on: i.force_on,
            halted: i.halted,
            profile: &i.profile,
            demo: i.demo.as_ref(),
            hold_vel: self.hold.vel,
            shake_guard_until: self.shake_guard_until,
            dcs_active: self.dcs.active(i.t),
            trim_follow: i.trim_follow,
            trim_follow_ratio: i.trim_follow_ratio,
            options: i.options,
        };
        self.sim_force = self.flight.step(&fi, &mut self.rng, &mut self.notes);
        // a non-finite force means non-finite state: start the flight side afresh (live comes back next tick, the
        // envelope ramps it in)
        if self.sim_force.is_some_and(|f| !f.is_finite()) || !self.flight.force.is_finite() {
            self.flight = Flight::default();
            self.sim_force = None;
            self.bad.push("flight state");
        }
    }

    /// The input loop's `tickForce`: the trim hold, the envelope, the shake guard and DCS, mixed with the last
    /// `simForce`.
    pub fn hold_step(&mut self, i: &FeelInput) -> FeelOutput {
        self.hold_step_with(i, None)
    }

    /// `hold_step` with what a Swift recording's tick line fixes from outside: its dt, the `simForce` the Swift
    /// FlightSim had made (from its own timer), and whether it was live. For replaying the mixer exactly.
    pub fn hold_step_with(&mut self, i: &FeelInput, fixed: Option<MixFixed>) -> FeelOutput {
        let cleaned = guard::clean_input(i, self.last_t);
        let i = match &cleaned {
            Some((c, bad)) => {
                for b in bad {
                    if !self.bad.contains(b) {
                        self.bad.push(b);
                    }
                }
                c
            }
            None => i,
        };
        self.last_t = i.t;
        let fixed = fixed.map(|mut m| {
            if m.sim_force.as_mut().is_some_and(guard::clean_pair) | m.dcs.flatten().is_some_and(|d| !V2::from(d).is_finite()) {
                self.bad.push("recorded force");
            }
            m.dcs = m.dcs.map(|d| d.map(|v| V2::from(v).finite().arr()));
            m
        });
        if let Some(m) = fixed {
            self.sim_force = m.sim_force.map(V2::from);
        }
        // FlightSim calls model.setForce(true) as live begins, and the mixer sees it on the same sample
        let force_on = i.force_on || (fixed.is_none() && i.connected && !i.halted && self.notes.contains(&Note::WantForceOn));
        let o = self.hold.tick(
            HoldIn {
                now: i.t,
                pos: i.stick.into(),
                force_on,
                halted: i.halted,
                connected: i.connected,
                trim_point: i.trim_point.into(),
                live_now: fixed.map(|m| m.live_now).unwrap_or(self.flight.live_now),
                sim_force: self.sim_force,
                dcs: &mut self.dcs,
                dt: fixed.and_then(|m| m.dt),
                dcs_fixed: fixed.and_then(|m| m.dcs).map(|d| d.map(V2::from)),
                // the autopilot (or a ghost) flying the stick wins over trim follow
                live_centre: if self.flight.ghost_on { V2::default() } else { self.flight.trim_centre },
                driving: self.driving,
            },
            &mut self.shake_guard_until,
        );
        // the mixer's own state gone non-finite: start it afresh (the envelope ramps back in)
        let fresh = [o.stream, o.hold, o.force_now].iter().all(|v| v.is_finite()) && self.hold.integral.is_finite()
            && self.hold.target.is_finite() && self.hold.vel.is_finite() && self.hold.envelope.is_finite();
        // by source: the flight's parts (a replay's recorded force as `other`), DCS's, the ±0.9 clamp, the hold
        let mut sources = match (fresh, fixed.is_some(), self.sim_force) {
            // Drive: the engine, the road, and the gearbox (grinding, clunks, a stall) as `other`
            (true, false, Some(_)) if self.driving => {
                let [engine, road, gearbox] = self.drive.parts();
                Sources { engine, ground: road, other: gearbox, spring: self.drive.gate_part(), ..Sources::default() }
            }
            (true, false, Some(sf)) => {
                let mut s = self.flight.sources;
                s.other = sf - s.total();
                s
            }
            (true, true, Some(sf)) => Sources { other: sf, ..Sources::default() },
            _ => Sources::default(),
        };
        if fresh {
            sources.dcs = o.sim_raw - self.sim_force.unwrap_or_default();
            sources.scale_sim(flight::clamp_ratio(o.sim_raw, o.sim_raw.clamp(-0.9, 0.9)));
            sources.hold = o.hold_raw;
        }
        let o = if fresh {
            o
        } else {
            self.hold = HoldState::default();
            self.bad.push("hold state");
            hold::HoldOut { stream: V2::default(), hold: V2::default(), force_now: V2::default(), sim_raw: V2::default(),
                            hold_raw: V2::default(), ..o }
        };
        let mut notes = std::mem::take(&mut self.notes);
        if o.want_force_on && !notes.contains(&Note::WantForceOn) {
            notes.push(Note::WantForceOn);
        }
        if o.shake_guard_fired {
            notes.push(Note::ShakeGuard);
        }
        let f = &self.flight;
        let sp = f.springs(&i.profile);
        let status = Status {
            live_now: f.live_now,
            live_fresh: f.live_fresh,
            live: f.live,
            live_note: f.live_note.map(String::from),
            ap_flying: f.ap_flying,
            ap_taken_over: f.ap_taken_over,
            ap_on: f.live_now && f.ap_on,
            ap_goal: f.ap_goal,
            ghost_on: f.ghost_on,
            takeover: f.takeover,
            takeover_note: f.takeover_note.clone(),
            speed: f.speed,
            load: f.load,
            aoa: f.aoa,
            stall: f.stall,
            turb: f.turb,
            buffet: f.buffet_level(),
            pitch_weight: 1.0 + sp.y * 2.2,
            roll_weight: 1.0 + sp.x * 2.2,
            envelope: self.hold.envelope,
            rolled: f.rolled,
            ground_level: f.ground_level,
            engine_level: f.engine_level,
            dcs_active: self.dcs.active(i.t),
            dcs_lines: self.dcs.count(),
            dcs_running: self.dcs.running_effects(),
            trim_centre: f.trim_centre,
            droop: f.droop,
            shaker: f.shaker_level,
            drive: i.drive.is_some().then(|| self.drive.status().clone()),
        };
        let mut out = FeelOutput {
            stream: o.stream.arr(),
            hold: o.hold.arr(),
            streaming: o.streaming,
            end_stream: o.end_stream,
            force_now: o.force_now.arr(),
            sim_force: self.sim_force.map(V2::arr),
            dcs: o.dcs.map(V2::arr),
            parts: if self.sim_force.is_some() { self.flight.parts } else { Parts::default() },
            sources,
            notes,
            shake_guard: i.t < self.shake_guard_until,
            stick_centre: self.flight.trim_centre.arr(),
            status,
        };
        // the last line of defence: nothing non-finite leaves
        let mut bad_out = false;
        for v in [&mut out.stream, &mut out.hold, &mut out.force_now, &mut out.stick_centre] {
            bad_out |= guard::clean_pair(v);
        }
        for v in [&mut out.sim_force, &mut out.dcs].into_iter().flatten() {
            bad_out |= guard::clean_pair(v);
        }
        bad_out |= guard::clean_parts(&mut out.parts);
        if out.sources.named().iter().any(|(_, v)| !v.is_finite()) {
            out.sources = Sources::default();
            bad_out = true;
        }
        if bad_out {
            self.bad.push("output");
        }
        if self.bad.is_empty() {
            self.bad_noted = false;
        } else {
            if !self.bad_noted {
                out.notes.push(Note::NonFinite(self.bad.join(", ")));
                self.bad_noted = true;
            }
            self.bad.clear();
        }
        out
    }
}

#[cfg(test)]
mod tests;
