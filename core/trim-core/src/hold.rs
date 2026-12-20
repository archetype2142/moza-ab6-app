//! Trim's continuous force (Model+Hold.swift): the trim hold (the stick rests where the pilot trimmed it) plus the
//! sim's force, mixed and sent every feel tick. Everything is capped and ramped: nothing arrives as a jolt, and the
//! base's force gate or Stop force silences it at once. A shake guard cuts force when the stick swings back and
//! forth fast (a force loop fighting itself).
//!
//! Stand-in until trim-feel's `Feel::tick` (which owns the hold and the shake guard per docs/core-plan.md) lands;
//! then trim-core passes the trim point in and takes `hold` and `shake_guard` out.

pub type V2 = [f64; 2];

fn add(a: V2, b: V2) -> V2 { [a[0] + b[0], a[1] + b[1]] }
fn sub(a: V2, b: V2) -> V2 { [a[0] - b[0], a[1] - b[1]] }
fn mul(a: V2, k: f64) -> V2 { [a[0] * k, a[1] * k] }
fn len(a: V2) -> f64 { (a[0] * a[0] + a[1] * a[1]).sqrt() }
fn clamp(a: V2, m: f64) -> V2 { [a[0].clamp(-m, m), a[1].clamp(-m, m)] }

#[derive(Clone, Debug, Default)]
pub struct Hold {
    target: V2,
    integral: V2,
    last_pos: V2,
    vel: V2,
    last_time: f64,
    pub envelope: f64,
    pub streaming: bool,
    reversals: Vec<f64>,
    last_sign: V2,
    acc: V2,
    last_vel: V2,
    pub shake_guard_until: f64,
}

pub struct HoldIn {
    pub now: f64,
    /// Usable-travel stick, -1…1, + right and + back.
    pub pos: V2,
    pub force_on: bool,
    pub halted: bool,
    pub connected: bool,
    /// Trim's own trim point; None when not trimmed (or live sim data is driving).
    pub trim: Option<V2>,
    /// The sim's (or a demo's) push, -1…1, before the envelope.
    pub sim: Option<V2>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HoldOut {
    /// What to stream: None = stop streaming (once), Some = push and hold.
    pub stream: Option<(V2, V2)>,
    pub end_stream: bool,
    pub force_now: V2,
    pub shake_guard: bool,
}

impl Hold {
    pub fn velocity(&self) -> V2 { self.vel }
    pub fn acceleration(&self) -> V2 { self.acc }

    pub fn tick(&mut self, i: &HoldIn) -> HoldOut {
        let dt = if self.last_time == 0.0 { 1.0 / 250.0 } else { (i.now - self.last_time).min(0.05) };
        self.last_time = i.now;
        let pos = i.pos;
        self.vel = add(mul(self.vel, 0.8), mul(sub(pos, self.last_pos), 0.2 / dt.max(0.001)));
        self.last_pos = pos;

        let mut guard = false;
        for axis in 0..2 {
            let v = self.vel[axis];
            if v.abs() <= 2.0 {
                continue;
            }
            let s = if v > 0.0 { 1.0 } else { -1.0 };
            if self.last_sign[axis] != 0.0 && s != self.last_sign[axis] {
                self.reversals.push(i.now);
            }
            self.last_sign[axis] = s;
        }
        self.reversals.retain(|t| i.now - t <= 1.0);
        if self.reversals.len() >= 8 {
            self.reversals.clear();
            self.envelope = 0.0;
            self.shake_guard_until = i.now + 2.0;
            guard = true;
        }
        self.acc = add(mul(self.acc, 0.85), mul(sub(self.vel, self.last_vel), 0.15 / dt.max(0.001)));
        self.last_vel = self.vel;

        let trimmed = i.trim.is_some();
        let active = i.force_on && !i.halted && i.connected && (trimmed || i.sim.is_some()) && i.now >= self.shake_guard_until;
        self.envelope = if active { (self.envelope + dt / 0.8).min(1.0) } else { (self.envelope - dt / 0.25).max(0.0) };

        // the trim point glides, so a big drag on the pad never yanks the stick
        let goal = i.trim.unwrap_or([0.0, 0.0]);
        let d = sub(goal, self.target);
        let step = 1.4 * dt;
        self.target = if len(d) <= step { goal } else { add(self.target, mul(d, step / len(d))) };

        // the hold is in the base's own torque units, capped at 0.6 of it
        let mut hf = [0.0, 0.0];
        if trimmed || len(self.target) > 0.01 {
            let err = sub(self.target, pos);
            if len(err) < 0.6 {
                self.integral = add(self.integral, mul(err, dt * 1.6));
            }
            self.integral = clamp(self.integral, 0.45);
            hf = sub(add(add(mul(self.target, 0.3), mul(err, 0.75)), self.integral), mul(self.vel, 0.12));
            hf = clamp(hf, 0.6);
        } else {
            self.integral = mul(self.integral, 0.9);
        }
        let f = mul(clamp(i.sim.unwrap_or([0.0, 0.0]), 0.9), self.envelope);
        let hf = mul(hf, self.envelope);

        let mut out = HoldOut { force_now: add(f, hf), shake_guard: guard || i.now < self.shake_guard_until, ..Default::default() };
        if self.envelope > 0.0 {
            out.stream = Some((f, hf));
            self.streaming = true;
        } else if self.streaming {
            out.end_stream = true;
            self.streaming = false;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(now: f64, sim: Option<V2>) -> HoldIn {
        HoldIn { now, pos: [0.0, 0.0], force_on: true, halted: false, connected: true, trim: None, sim }
    }

    #[test]
    fn ramps_in_and_out_and_never_exceeds_caps() {
        let mut h = Hold::default();
        let mut t = 0.0;
        let mut last = HoldOut::default();
        for _ in 0..500 {
            t += 0.004;
            last = h.tick(&input(t, Some([2.0, -2.0])));
        }
        let (push, _) = last.stream.unwrap();
        assert!((push[0] - 0.9).abs() < 1e-9 && (push[1] + 0.9).abs() < 1e-9);
        let mut ended = false;
        for _ in 0..200 {
            t += 0.004;
            ended |= h.tick(&input(t, None)).end_stream;
        }
        assert!(ended);
        assert_eq!(h.envelope, 0.0);
    }

    #[test]
    fn halted_means_nothing() {
        let mut h = Hold::default();
        let mut i = input(0.004, Some([0.5, 0.5]));
        i.halted = true;
        assert!(h.tick(&i).stream.is_none());
    }
}
