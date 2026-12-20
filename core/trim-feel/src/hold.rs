//! Trim's continuous force (Sources/Model+Hold.swift): the trim hold (the stick rests where the pilot trimmed it)
//! plus whatever the flight side adds, mixed every input sample. Everything is capped and ramped: nothing arrives
//! as a jolt, and the force gate or Stop force silences it at once. Also the shake guard, and the hold-vs-strength
//! split of ForceFeedback.swift `stream()`.

use crate::dcs::DcsFfb;
use crate::v2::{clamp, glide, V2, ZERO};
use serde::{Deserialize, Serialize};

/// `HoldState`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HoldState {
    pub target: V2, // where the trim point has glided to so far
    pub integral: V2,
    pub last_pos: V2,
    pub vel: V2,
    pub last_time: f64,
    pub envelope: f64, // 0…1, ramps force in and out
    pub streaming: bool,
    pub reversals: Vec<f64>, // times the stick's direction flipped at speed
    pub last_sign: V2,
    pub acc: V2,
    pub last_vel: V2,
}

/// What the input loop gives the mixer each sample.
pub struct HoldIn<'a> {
    pub now: f64,
    /// The stick, travel-shaped, −1…1.
    pub pos: V2,
    pub force_on: bool,
    pub halted: bool,
    pub connected: bool,
    pub trim_point: V2,
    /// Live MSFS drives the stick: Trim's own trim hold is off (the sim's trim counts then).
    pub live_now: bool,
    /// The flight side's force (`simForce`), None when nothing flies.
    pub sim_force: Option<V2>,
    pub dcs: &'a mut DcsFfb,
    /// The sample's dt when it is known already (a Swift recording's `dt`); None = from `now` as tickForce does.
    pub dt: Option<f64>,
    /// Mix this DCS force instead of the one computed here (a Swift recording's `dcs`, which may come from effects
    /// created before the recording began). The DcsFfb still runs, and `HoldOut::dcs` is still its own.
    pub dcs_fixed: Option<Option<V2>>,
    /// Trim follow's centre while live MSFS drives (ZERO when it doesn't follow): the hold keeps the stick there
    /// against the base's own centring spring, as the trim hold does for Trim's own trim point. Not in the Swift.
    pub live_centre: V2,
    /// Drive is shaking the lever on purpose: the shake guard only trips on a much bigger, faster swing.
    pub driving: bool,
}

/// What the mixer decided.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HoldOut {
    /// −1…1 per axis before strength (`f`).
    pub stream: V2,
    /// The trim hold, in the base's own torque units (`hf`).
    pub hold: V2,
    /// `forceNow`: f + hf, for display.
    pub force_now: V2,
    /// Send the stream this sample (envelope > 0).
    pub streaming: bool,
    /// The stream just ended: zero and stop the three stream effects (`ffb.endStream()`).
    pub end_stream: bool,
    /// The shake guard fired on this sample.
    pub shake_guard_fired: bool,
    /// DCS's relay is live while force is off: switch force on (`setForce(true)`).
    pub want_force_on: bool,
    /// Before the envelope: the sim force with DCS's added, unclamped, and the hold (for `Sources`).
    pub sim_raw: V2,
    pub hold_raw: V2,
    /// What DCS asked for this sample (None while the relay is quiet or force is off).
    pub dcs: Option<V2>,
}

/// `isTrimmed`: Trim's own trim hold is on.
pub fn is_trimmed(trim_point: V2, live_now: bool) -> bool {
    (trim_point.x.abs() > 0.01 || trim_point.y.abs() > 0.01) && !live_now
}

/// `setTrim`: up to full deflection (with usable travel measured, 1 is the base's wall).
pub fn clamp_trim(x: f64, y: f64) -> V2 {
    V2::new(clamp(x, -1.0, 1.0), clamp(y, -1.0, 1.0))
}

impl HoldState {
    /// `tickForce(now:)`. `shake_guard_until` is the model's, read and written here as in the Swift.
    pub fn tick(&mut self, i: HoldIn, shake_guard_until: &mut f64) -> HoldOut {
        let now = i.now;
        let mut out = HoldOut::default();
        let h = self;
        let dt = i.dt.unwrap_or(if h.last_time == 0.0 { 1.0 / 120.0 } else { (now - h.last_time).min(0.05) });
        h.last_time = now;
        let pos = i.pos;
        h.vel = h.vel * 0.8 + (pos - h.last_pos) / dt.max(0.001) * 0.2;
        h.last_pos = pos;

        // shake guard: a stick swinging back and forth fast, many times a second, means a force loop is fighting
        // itself. Cut everything at once and hold off for a moment.
        for axis in 0..2 {
            let v = h.vel.get(axis);
            if v.abs() <= if i.driving { 6.0 } else { 2.0 } {
                continue;
            }
            let s = if v > 0.0 { 1.0 } else { -1.0 };
            if h.last_sign.get(axis) != 0.0 && s != h.last_sign.get(axis) {
                h.reversals.push(now);
            }
            h.last_sign.set(axis, s);
        }
        h.reversals.retain(|t| now - t <= 1.0);
        if h.reversals.len() >= if i.driving { 30 } else { 8 } {
            h.reversals.clear();
            h.envelope = 0.0;
            *shake_guard_until = now + 2.0;
            out.shake_guard_fired = true;
        }

        // DCS's own force feedback, when the PC relays it. Like live MSFS, it switches Trim effects on by itself;
        // Stop force still wins.
        let mut force_on = i.force_on;
        if !force_on && !i.halted && i.connected && i.dcs.active(now) {
            out.want_force_on = true;
            force_on = true; // setForce(true) takes effect at once in the Swift
        }
        h.acc = h.acc * 0.85 + (h.vel - h.last_vel) / dt.max(0.001) * 0.15;
        h.last_vel = h.vel;
        let dcs = if force_on && !i.halted { i.dcs.force(now, pos, h.vel, h.acc) } else { None };
        if i.halted {
            i.dcs.clear();
        }
        out.dcs = dcs;
        let dcs = i.dcs_fixed.unwrap_or(dcs);
        let mut sim = i.sim_force;
        if let Some(d) = dcs {
            sim = Some(sim.unwrap_or(ZERO) + d);
        }
        let trimmed = is_trimmed(i.trim_point, i.live_now);
        // trim follow (Trim's own): live, the sim's trim is the trim point
        let following = i.live_now && (i.live_centre.x.abs() > 0.01 || i.live_centre.y.abs() > 0.01);
        let holding = trimmed || following;
        let active = force_on && !i.halted && i.connected && (holding || sim.is_some()) && now >= *shake_guard_until;
        h.envelope = if active { (h.envelope + dt / 0.8).min(1.0) } else { (h.envelope - dt / 0.25).max(0.0) };

        // the trim point glides, so a big drag on the pad never yanks the stick
        let goal = if trimmed { i.trim_point } else if following { i.live_centre } else { ZERO };
        h.target = glide(h.target, goal, 1.4 * dt);

        // The hold is in the base's own torque units (not scaled by the Trim effects slider): it has to beat the
        // base's centring spring to reach the trim point. Capped at 0.6 of the base's torque.
        let mut hf = ZERO;
        if holding || h.target.length() > 0.01 {
            let err = h.target - pos;
            // a spring centred on the trim point, plus a feed-forward and an integral that learn the push which
            // cancels the base's own centring spring. The integral only freezes when the stick is far from where it
            // should be (the pilot is holding it away on purpose), so it can't wind up against a hand.
            if err.length() < 0.6 {
                h.integral += err * dt * 1.6;
            }
            h.integral = h.integral.clamp(-0.45, 0.45);
            hf = h.target * 0.3 + err * 0.75 + h.integral - h.vel * 0.12;
            hf = hf.clamp(-0.6, 0.6);
        } else {
            h.integral *= 0.9;
        }
        out.sim_raw = sim.unwrap_or(ZERO);
        out.hold_raw = hf;
        let mut f = sim.unwrap_or(ZERO).clamp(-0.9, 0.9);
        f *= h.envelope;
        hf *= h.envelope;

        if h.envelope > 0.0 {
            out.streaming = true;
            h.streaming = true;
        } else if h.streaming {
            out.end_stream = true;
            h.streaming = false;
        }
        out.stream = f;
        out.hold = hf;
        out.force_now = f + hf;
        out
    }
}

/// The three stream magnitudes (left, right, pitch) in the PID report's i16 units, from ForceFeedback `stream()`:
/// the Trim force is clamped and scaled by strength, the hold is added after strength in the base's own units,
/// and roll is split across a left-pushing and a right-pushing polar constant force (pitch positive = forward).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamMagnitudes {
    pub left: i32,
    pub right: i32,
    pub pitch: i32,
}

/// The total push per axis, −1…1 in base torque (before the i16 scaling): `clamp(x)·strength + hold`.
pub fn mix(stream: V2, hold: V2, strength: f64) -> V2 {
    let fx = clamp(stream.x, -1.0, 1.0) * strength + hold.x;
    let fy = clamp(stream.y, -1.0, 1.0) * strength + hold.y;
    V2::new(fx, fy).finite()
}

/// `stream()`'s magnitudes: `Int(max(-1, min(1, f)) * 32767)`, truncating toward zero like Swift's `Int(_:)`.
pub fn magnitudes(stream: V2, hold: V2, strength: f64) -> StreamMagnitudes {
    let v = mix(stream, hold, strength);
    let mag = |f: f64| (clamp(f, -1.0, 1.0) * 32767.0) as i32;
    let l = if v.x < 0.0 { mag(-v.x) } else { 0 };
    let r = if v.x > 0.0 { mag(v.x) } else { 0 };
    let p = -mag(v.y);
    StreamMagnitudes { left: l, right: r, pitch: p }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rig {
        h: HoldState,
        until: f64,
        dcs: DcsFfb,
    }
    impl Rig {
        fn new() -> Rig {
            Rig { h: HoldState::default(), until: 0.0, dcs: DcsFfb::new() }
        }
        fn step(&mut self, now: f64, pos: V2, trim: V2, sim: Option<V2>) -> HoldOut {
            self.h.tick(HoldIn { now, pos, force_on: true, halted: false, connected: true, trim_point: trim,
                                 live_now: false, sim_force: sim, dcs: &mut self.dcs, dt: None, dcs_fixed: None, live_centre: ZERO, driving: false }, &mut self.until)
        }
    }

    #[test]
    fn envelope_ramps_in_over_0_8_s_and_out_over_0_25_s() {
        let mut r = Rig::new();
        let mut t = 100.0;
        let o = r.step(t, ZERO, ZERO, Some(V2::new(0.5, -0.5)));
        assert!((r.h.envelope - (1.0 / 120.0) / 0.8).abs() < 1e-12, "first dt is 1/120");
        assert!((o.stream.x - 0.5 * r.h.envelope).abs() < 1e-12);
        assert!(o.streaming);
        for _ in 0..100 {
            t += 0.01;
            r.step(t, ZERO, ZERO, Some(V2::new(0.5, -0.5)));
        }
        assert_eq!(r.h.envelope, 1.0);
        // sim force over 0.9 is capped
        t += 0.01;
        let o = r.step(t, ZERO, ZERO, Some(V2::new(2.0, -2.0)));
        assert_eq!(o.stream, V2::new(0.9, -0.9));
        // nothing to send: ramps out in 0.25 s and ends the stream once
        let mut ended = 0;
        for _ in 0..30 {
            t += 0.01;
            let o = r.step(t, ZERO, ZERO, None);
            ended += o.end_stream as i32;
        }
        assert_eq!(r.h.envelope, 0.0);
        assert_eq!(ended, 1);
        // dt is capped at 0.05
        r.step(t + 1.0, ZERO, ZERO, Some(V2::new(0.1, 0.0)));
        assert!((r.h.envelope - 0.05 / 0.8).abs() < 1e-12);
    }

    #[test]
    fn trim_hold_glides_and_pushes_toward_the_point() {
        let mut r = Rig::new();
        let mut t = 10.0;
        let trim = V2::new(0.0, 0.5);
        let mut o = HoldOut::default();
        for _ in 0..30 {
            o = r.step(t, ZERO, trim, None);
            t += 0.01;
        }
        // the target glides at 1.4 per second
        assert!((r.h.target.y - (1.0 / 120.0 + 29.0 * 0.01) * 1.4).abs() < 1e-9, "{:?}", r.h.target);
        assert!(o.hold.y > 0.0 && o.hold.x == 0.0);
        assert_eq!(o.stream, ZERO);
        // the hold is capped at 0.6 even far off
        for _ in 0..200 {
            o = r.step(t, V2::new(0.0, -1.0), trim, None);
            t += 0.01;
        }
        assert!(o.hold.y <= 0.6 + 1e-12);
        assert!((o.hold.y - 0.6).abs() < 1e-9);
        // held far off (|err| ≥ 0.6) the integral doesn't wind
        let i0 = r.h.integral;
        r.step(t, V2::new(0.0, -1.0), trim, None);
        assert_eq!(r.h.integral, i0);
    }

    #[test]
    fn trim_off_while_live_and_integral_decays() {
        assert!(is_trimmed(V2::new(0.02, 0.0), false));
        assert!(!is_trimmed(V2::new(0.02, 0.0), true));
        assert!(!is_trimmed(V2::new(0.01, -0.01), false));
        assert_eq!(clamp_trim(2.0, -3.0), V2::new(1.0, -1.0));
        let mut r = Rig::new();
        r.h.integral = V2::new(0.4, 0.4);
        r.step(1.0, ZERO, ZERO, None);
        assert!((r.h.integral.x - 0.36).abs() < 1e-12);
    }

    #[test]
    fn shake_guard_trips_on_eight_fast_reversals() {
        let mut r = Rig::new();
        let mut t = 5.0;
        let mut fired = false;
        let mut i = 0;
        // a stick swinging ±0.5 at ~8 Hz: well over 2/s
        while t < 6.0 && !fired {
            let pos = V2::new(if (i / 6) % 2 == 0 { 0.5 } else { -0.5 }, 0.0);
            let o = r.step(t, pos, ZERO, Some(V2::new(0.3, 0.0)));
            fired = o.shake_guard_fired;
            t += 1.0 / 120.0;
            i += 1;
        }
        assert!(fired, "the guard fires within a second");
        assert!((r.until - (t - 1.0 / 120.0 + 2.0)).abs() < 1e-9);
        assert_eq!(r.h.envelope, 0.0);
        // no force until it passes
        let o = r.step(t + 0.5, ZERO, ZERO, Some(V2::new(0.3, 0.0)));
        assert_eq!(o.stream, ZERO);
        // slow movement never counts
        let mut r = Rig::new();
        for k in 0..600 {
            let o = r.step(k as f64 / 120.0 + 1.0, V2::new((k as f64 * 0.05).sin() * 0.5, 0.0), ZERO, None);
            assert!(!o.shake_guard_fired);
        }
    }

    #[test]
    fn dcs_relay_switches_force_on_and_adds_in() {
        use trim_proto::{EffectKind, FfbOp};
        let mut r = Rig::new();
        r.dcs.apply(9.9, &FfbOp::New { id: 1, kind: Some(EffectKind::Constant) });
        r.dcs.apply(9.9, &FfbOp::Effect { id: 1, dur: -1.0, gain: None, dir: 0.0, axes: 3, delay: 0.0 });
        r.dcs.apply(9.9, &FfbOp::Constant { id: 1, mag: 5000.0 });
        r.dcs.apply(9.9, &FfbOp::Start { id: 1, loops: None, solo: false });
        let o = r.h.tick(HoldIn { now: 10.0, pos: ZERO, force_on: false, halted: false, connected: true,
                                  trim_point: ZERO, live_now: true, sim_force: Some(V2::new(0.1, 0.0)),
                                  dcs: &mut r.dcs, dt: None, dcs_fixed: None, live_centre: ZERO, driving: false }, &mut r.until);
        assert!(o.want_force_on);
        assert_eq!(o.dcs, Some(V2::new(0.0, 0.5)));
        assert!(o.streaming);
        let e = r.h.envelope;
        assert!((o.stream.x - 0.1 * e).abs() < 1e-12 && (o.stream.y - 0.5 * e).abs() < 1e-12);
        // Stop force clears the relay's effects
        r.h.tick(HoldIn { now: 10.01, pos: ZERO, force_on: true, halted: true, connected: true, trim_point: ZERO,
                          live_now: true, sim_force: None, dcs: &mut r.dcs, dt: None, dcs_fixed: None, live_centre: ZERO, driving: false }, &mut r.until);
        assert_eq!(r.dcs.running_effects(), 0);
    }

    #[test]
    fn stream_split_strength_and_hold() {
        // ForceFeedback.stream: fx = clamp(x)·strength + hx; roll on two polar effects; pitch negated
        let m = magnitudes(V2::new(0.5, 0.5), V2::new(0.1, -0.2), 0.4);
        assert_eq!(m, StreamMagnitudes { left: 0, right: (0.3f64 * 32767.0) as i32, pitch: 0 });
        let m = magnitudes(V2::new(-2.0, -1.0), V2::new(-0.2, 0.0), 0.35);
        assert_eq!(m.left, ((0.35f64 + 0.2) * 32767.0) as i32);
        assert_eq!(m.right, 0);
        assert_eq!(m.pitch, (0.35f64 * 32767.0) as i32);
        // the total clamps at full torque
        let m = magnitudes(V2::new(1.0, 1.0), V2::new(0.6, 0.6), 1.0);
        assert_eq!((m.right, m.pitch), (32767, -32767));
        assert_eq!(mix(V2::new(3.0, 0.0), ZERO, 0.5), V2::new(0.5, 0.0));
    }
}
