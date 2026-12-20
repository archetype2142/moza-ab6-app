//! DCS World's own force feedback, relayed from the PC (docs/dcs-contract.md §2): a port of
//! Sources/Fly/DCSForce.swift without the socket. Every effect is computed here into one roll + pitch force that
//! goes out through Trim's continuous stream, with strength, Stop force and the shake guard still in charge.
//!
//! Conventions: DirectInput units (-10000…10000). Polar direction is where the force comes from, 0 = forward:
//! 9000 pushes the stick left, 0 pushes it back, 18000 pushes it forward. A one-axis effect on X is polar 9000, on Y
//! polar 18000. Output: x + pushes right, y + pushes back, −1…1 before strength.
//!
//! The clock is the caller's: `apply` and `force` take `now` (seconds), so a replay is exact.

use crate::proto::FfbOp;
use crate::v2::{V2, ZERO};
use std::collections::BTreeMap;
use std::f64::consts::PI;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Constant, Ramp, Square, Sine, Triangle, SawUp, SawDown, Spring, Damper, Inertia, Friction,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        Some(match s {
            "constant" => Kind::Constant,
            "ramp" => Kind::Ramp,
            "square" => Kind::Square,
            "sine" => Kind::Sine,
            "triangle" => Kind::Triangle,
            "sawup" => Kind::SawUp,
            "sawdown" => Kind::SawDown,
            "spring" => Kind::Spring,
            "damper" => Kind::Damper,
            "inertia" => Kind::Inertia,
            "friction" => Kind::Friction,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Condition {
    pub cp: f64,
    pub pos: f64,
    pub neg: f64,
    pub psat: f64,
    pub nsat: f64,
    pub dead: f64,
}

impl Default for Condition {
    fn default() -> Condition {
        Condition { cp: 0.0, pos: 0.0, neg: 0.0, psat: 1.0, nsat: 1.0, dead: 0.0 }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Effect {
    pub kind: Kind,
    pub duration: Option<f64>, // seconds; None = infinite
    pub gain: f64,
    pub dir: f64, // degrees, where the force comes from
    pub axes: i64,
    pub delay: f64,
    pub magnitude: f64, // constant; periodic amplitude
    pub ramp_start: f64,
    pub ramp_end: f64,
    pub offset: f64,
    pub phase: f64,
    pub period: f64,
    pub cond: [Condition; 2],
    pub attack: f64,
    pub attack_time: f64,
    pub fade: f64,
    pub fade_time: f64,
    pub running: bool,
    pub started_at: f64,
    pub loops: i64,
}

impl Effect {
    pub fn new(kind: Kind) -> Effect {
        Effect {
            kind, duration: None, gain: 1.0, dir: 0.0, axes: 3, delay: 0.0, magnitude: 0.0, ramp_start: 0.0,
            ramp_end: 0.0, offset: 0.0, phase: 0.0, period: 0.05, cond: [Condition::default(); 2], attack: 1.0,
            attack_time: 0.0, fade: 1.0, fade_time: 0.0, running: false, started_at: 0.0, loops: 1,
        }
    }
}

/// The relayed effects, as DCS last set them.
#[derive(Clone, Debug)]
pub struct DcsFfb {
    effects: BTreeMap<i64, Effect>,
    device_gain: f64,
    paused: bool,
    /// When the last line arrived (heartbeats included); -inf before the first.
    last_line: f64,
    lines: u64,
}

impl Default for DcsFfb {
    fn default() -> DcsFfb {
        DcsFfb { effects: BTreeMap::new(), device_gain: 1.0, paused: false, last_line: f64::NEG_INFINITY, lines: 0 }
    }
}

/// DirectInput units to −1…1.
fn di(v: f64) -> f64 {
    (v / 10000.0).min(1.0).max(-1.0)
}

impl DcsFfb {
    pub fn new() -> DcsFfb {
        DcsFfb::default()
    }

    /// True while DCS is sending (a line, heartbeats included, in the last 1.5 s).
    pub fn active(&self, now: f64) -> bool {
        now - self.last_line < 1.5
    }
    pub fn count(&self) -> u64 {
        self.lines
    }
    pub fn running_effects(&self) -> usize {
        self.effects.values().filter(|e| e.running).count()
    }
    pub fn effect(&self, id: i64) -> Option<&Effect> {
        self.effects.get(&id)
    }

    /// Stops and forgets every relayed effect (Stop force, or the relay went quiet).
    pub fn clear(&mut self) {
        self.effects.clear();
    }

    /// One line from the relay (`DCSForce.apply`).
    pub fn apply(&mut self, op: &FfbOp, now: f64) {
        self.last_line = now;
        self.lines += 1;
        match op {
            FfbOp::New { id, kind } => {
                if let Some(k) = Kind::parse(kind) {
                    self.effects.insert(*id, Effect::new(k));
                }
            }
            FfbOp::Effect { id, dur, gain, dir, axes, delay } => {
                let Some(e) = self.effects.get_mut(id) else { return };
                e.duration = if *dur < 0.0 || *dur >= 65535.0 { None } else { Some(dur / 1000.0) };
                e.gain = match gain { None => 1.0, Some(g) => (g / 255.0).min(1.0).max(0.0) };
                e.dir = dir / 100.0;
                e.axes = axes.unwrap_or(3);
                e.delay = delay / 1000.0;
            }
            FfbOp::Constant { id, mag } => {
                if let Some(e) = self.effects.get_mut(id) {
                    e.magnitude = di(*mag);
                }
            }
            FfbOp::Ramp { id, start, end } => {
                if let Some(e) = self.effects.get_mut(id) {
                    e.ramp_start = di(*start);
                    e.ramp_end = di(*end);
                }
            }
            FfbOp::Periodic { id, mag, offset, phase, period } => {
                let Some(e) = self.effects.get_mut(id) else { return };
                e.magnitude = di(*mag).abs();
                e.offset = di(*offset);
                e.phase = phase / 36000.0;
                e.period = (period / 1000.0).max(0.002);
            }
            FfbOp::Condition { id, axis, cp, pos, neg, psat, nsat, dead } => {
                let axis = axis.unwrap_or(0);
                let Some(e) = self.effects.get_mut(id) else { return };
                if axis != 0 && axis != 1 {
                    return;
                }
                e.cond[axis as usize] = Condition {
                    cp: di(*cp),
                    pos: di(*pos),
                    neg: di(*neg),
                    psat: psat.map(|v| di(v).abs()).unwrap_or(1.0),
                    nsat: nsat.map(|v| di(v).abs()).unwrap_or(1.0),
                    dead: di(*dead).abs(),
                };
            }
            FfbOp::Envelope { id, attack, attack_ms, fade, fade_ms } => {
                let Some(e) = self.effects.get_mut(id) else { return };
                e.attack = di(*attack).abs();
                e.attack_time = attack_ms / 1000.0;
                e.fade = di(*fade).abs();
                e.fade_time = fade_ms / 1000.0;
            }
            FfbOp::Start { id, loops } | FfbOp::Solo { id, loops } => {
                if matches!(op, FfbOp::Solo { .. }) {
                    for e in self.effects.values_mut() {
                        e.running = false;
                    }
                }
                if let Some(e) = self.effects.get_mut(id) {
                    e.running = true;
                    e.started_at = now;
                    e.loops = loops.unwrap_or(1).max(1);
                }
            }
            FfbOp::Stop { id } => {
                if let Some(e) = self.effects.get_mut(id) {
                    e.running = false;
                }
            }
            FfbOp::Free { id } => {
                self.effects.remove(id);
            }
            FfbOp::Device { cmd } => match cmd.as_str() {
                "reset" => {
                    self.effects.clear();
                    self.paused = false;
                }
                "stopall" => {
                    for e in self.effects.values_mut() {
                        e.running = false;
                    }
                }
                "pause" => self.paused = true,
                "continue" => self.paused = false,
                // enable/disable: Trim never turns the AB6's actuators off (it takes the base's own spring with them)
                _ => {}
            },
            FfbOp::Gain { gain } => self.device_gain = (gain / 255.0).min(1.0).max(0.0),
            FfbOp::Heartbeat => {} // only refreshes last_line
        }
    }

    /// The force DCS is asking for right now. `pos` −1…1 (x + right, y + back), `vel` and `acc` per second.
    /// None while the relay is quiet.
    pub fn force(&mut self, now: f64, pos: V2, vel: V2, acc: V2) -> Option<V2> {
        if now - self.last_line >= 1.5 {
            if !self.effects.is_empty() {
                self.effects.clear();
            }
            return None;
        }
        if self.paused {
            return Some(ZERO);
        }
        let mut total = ZERO;
        for e in self.effects.values_mut() {
            if !e.running {
                continue;
            }
            let mut t = now - e.started_at - e.delay;
            if t < 0.0 {
                continue;
            }
            if let Some(d) = e.duration {
                if t >= d * e.loops as f64 {
                    e.running = false;
                    continue;
                }
                t %= d.max(0.001);
            }
            total += value(e, t, pos, vel, acc) * e.gain;
        }
        Some(total * self.device_gain)
    }
}

fn value(e: &Effect, t: f64, pos: V2, vel: V2, acc: V2) -> V2 {
    match e.kind {
        Kind::Spring | Kind::Damper | Kind::Inertia | Kind::Friction => {
            // per axis, like DirectInput: the metric is position, speed, acceleration or the sign of speed
            let mut out = ZERO;
            for axis in 0..2 {
                if e.axes & (1 << axis) == 0 {
                    continue;
                }
                let c = e.cond[axis];
                let m = match e.kind {
                    Kind::Spring => pos.get(axis),
                    Kind::Damper => vel.get(axis) / 4.0, // ~4 travel/s counts as full speed
                    Kind::Inertia => acc.get(axis) / 40.0,
                    _ => (vel.get(axis) / 0.15).min(1.0).max(-1.0), // friction: soft sign of the speed
                };
                let d = m - c.cp;
                let mut f = 0.0;
                if d > c.dead {
                    f = -c.psat.min(c.pos * (d - c.dead));
                } else if d < -c.dead {
                    f = c.nsat.min(-c.neg * (d + c.dead));
                }
                out.set(axis, f);
            }
            out
        }
        _ => {
            let mut mag = match e.kind {
                Kind::Constant => e.magnitude,
                Kind::Ramp => {
                    let d = e.duration.unwrap_or(1.0);
                    e.ramp_start + (e.ramp_end - e.ramp_start) * (t / d.max(0.001)).min(1.0)
                }
                _ => {
                    let p = (t / e.period + e.phase) % 1.0;
                    let w = match e.kind {
                        Kind::Square => if p < 0.5 { 1.0 } else { -1.0 },
                        Kind::Sine => (p * 2.0 * PI).sin(),
                        Kind::Triangle => if p < 0.5 { 4.0 * p - 1.0 } else { 3.0 - 4.0 * p },
                        Kind::SawUp => 2.0 * p - 1.0,
                        _ => 1.0 - 2.0 * p, // sawdown
                    };
                    e.offset + e.magnitude * w
                }
            };
            mag *= envelope(e, t);
            let deg = if e.axes == 1 { 90.0 } else if e.axes == 2 { 180.0 } else { e.dir };
            let r = deg * PI / 180.0;
            V2::new(-r.sin(), r.cos()) * mag
        }
    }
}

fn envelope(e: &Effect, t: f64) -> f64 {
    let mut k = 1.0;
    if e.attack_time > 0.0 && t < e.attack_time {
        k = e.attack + (1.0 - e.attack) * t / e.attack_time;
    }
    if let Some(d) = e.duration {
        if e.fade_time > 0.0 && t > d - e.fade_time {
            k = k.min(e.fade + (1.0 - e.fade) * (d - t) / e.fade_time);
        }
    }
    k
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(f: &mut DcsFfb, id: i64, kind: &str, now: f64) {
        f.apply(&FfbOp::New { id, kind: kind.into() }, now);
    }
    fn effect(f: &mut DcsFfb, id: i64, dur: f64, dir: f64, axes: Option<i64>, now: f64) {
        f.apply(&FfbOp::Effect { id, dur, gain: Some(255.0), dir, axes, delay: 0.0 }, now);
    }
    fn start(f: &mut DcsFfb, id: i64, now: f64) {
        f.apply(&FfbOp::Start { id, loops: None }, now);
    }
    fn close(a: V2, b: V2) -> bool {
        (a - b).length() < 1e-9
    }

    #[test]
    fn quiet_relay_gives_none_and_forgets() {
        let mut f = DcsFfb::new();
        assert!(f.force(0.0, ZERO, ZERO, ZERO).is_none());
        new(&mut f, 1, "constant", 10.0);
        assert!(f.active(11.0));
        assert!(!f.active(11.5));
        assert!(f.force(11.0, ZERO, ZERO, ZERO).is_some());
        assert!(f.force(11.6, ZERO, ZERO, ZERO).is_none());
        assert!(f.effect(1).is_none(), "a quiet relay clears every effect");
        f.apply(&FfbOp::Heartbeat, 20.0);
        assert!(f.active(20.1));
        assert_eq!(f.count(), 2);
    }

    #[test]
    fn constant_directions() {
        // 9000 pushes left, 0 pushes back, 18000 pushes forward; axes 1 is X (90°), axes 2 is Y (180°)
        let mut f = DcsFfb::new();
        new(&mut f, 1, "constant", 0.0);
        effect(&mut f, 1, -1.0, 9000.0, Some(3), 0.0);
        f.apply(&FfbOp::Constant { id: 1, mag: 5000.0 }, 0.0);
        start(&mut f, 1, 0.0);
        assert!(close(f.force(0.1, ZERO, ZERO, ZERO).unwrap(), V2::new(-0.5, 0.0)));
        effect(&mut f, 1, -1.0, 0.0, Some(3), 0.2);
        assert!(close(f.force(0.3, ZERO, ZERO, ZERO).unwrap(), V2::new(0.0, 0.5)));
        effect(&mut f, 1, -1.0, 0.0, Some(2), 0.4);
        assert!(close(f.force(0.5, ZERO, ZERO, ZERO).unwrap(), V2::new(0.0, -0.5)));
        effect(&mut f, 1, -1.0, 0.0, Some(1), 0.6);
        assert!(close(f.force(0.7, ZERO, ZERO, ZERO).unwrap(), V2::new(-0.5, 0.0)));
        // magnitudes clamp to ±10000
        f.apply(&FfbOp::Constant { id: 1, mag: -30000.0 }, 0.8);
        assert!(close(f.force(0.9, ZERO, ZERO, ZERO).unwrap(), V2::new(1.0, 0.0)));
    }

    #[test]
    fn gains_scale() {
        let mut f = DcsFfb::new();
        new(&mut f, 1, "constant", 0.0);
        f.apply(&FfbOp::Effect { id: 1, dur: -1.0, gain: Some(127.5), dir: 18000.0, axes: Some(3), delay: 0.0 }, 0.0);
        f.apply(&FfbOp::Constant { id: 1, mag: 10000.0 }, 0.0);
        f.apply(&FfbOp::Gain { gain: 127.5 }, 0.0);
        start(&mut f, 1, 0.0);
        let v = f.force(0.1, ZERO, ZERO, ZERO).unwrap();
        assert!((v.y + 0.25).abs() < 1e-9, "{v:?}");
        // missing gain = full
        f.apply(&FfbOp::Effect { id: 1, dur: -1.0, gain: None, dir: 18000.0, axes: Some(3), delay: 0.0 }, 0.2);
        assert!((f.force(0.3, ZERO, ZERO, ZERO).unwrap().y + 0.5).abs() < 1e-9);
    }

    #[test]
    fn spring_condition_per_axis() {
        let mut f = DcsFfb::new();
        new(&mut f, 2, "spring", 0.0);
        effect(&mut f, 2, -1.0, 0.0, Some(3), 0.0);
        f.apply(&FfbOp::Condition { id: 2, axis: Some(0), cp: 0.0, pos: 6000.0, neg: 6000.0, psat: Some(10000.0), nsat: Some(10000.0), dead: 0.0 }, 0.0);
        f.apply(&FfbOp::Condition { id: 2, axis: Some(1), cp: 1000.0, pos: 10000.0, neg: 10000.0, psat: Some(2000.0), nsat: None, dead: 500.0 }, 0.0);
        start(&mut f, 2, 0.0);
        let v = f.force(0.1, V2::new(0.5, 0.5), ZERO, ZERO).unwrap();
        assert!((v.x + 0.3).abs() < 1e-9, "{v:?}");
        assert!((v.y + 0.2).abs() < 1e-9, "saturates at psat: {v:?}");
        let v = f.force(0.2, V2::new(-0.5, -0.5), ZERO, ZERO).unwrap();
        assert!((v.x - 0.3).abs() < 1e-9);
        assert!((v.y - 0.55).abs() < 1e-9, "-1*(−0.6+0.05) = 0.55 below nsat 1: {v:?}");
        // inside the dead band: nothing
        let v = f.force(0.3, V2::new(0.0, 0.12), ZERO, ZERO).unwrap();
        assert!(v.y.abs() < 1e-12);
        // a bad axis is ignored
        f.apply(&FfbOp::Condition { id: 2, axis: Some(2), cp: 0.0, pos: 0.0, neg: 0.0, psat: None, nsat: None, dead: 0.0 }, 0.4);
        assert_eq!(f.effect(2).unwrap().cond[0].pos, 0.6);
    }

    #[test]
    fn damper_inertia_friction_metrics() {
        let mut f = DcsFfb::new();
        for (id, k) in [(1, "damper"), (2, "inertia"), (3, "friction")] {
            new(&mut f, id, k, 0.0);
            effect(&mut f, id, -1.0, 0.0, Some(1), 0.0);
            f.apply(&FfbOp::Condition { id, axis: Some(0), cp: 0.0, pos: 10000.0, neg: 10000.0, psat: None, nsat: None, dead: 0.0 }, 0.0);
        }
        start(&mut f, 1, 0.0);
        let v = f.force(0.1, ZERO, V2::new(2.0, 9.0), V2::new(20.0, 0.0)).unwrap();
        assert!((v.x + 0.5).abs() < 1e-9 && v.y == 0.0, "damper: vel/4, X only: {v:?}");
        f.apply(&FfbOp::Solo { id: 2, loops: None }, 0.1);
        let v = f.force(0.2, ZERO, V2::new(2.0, 0.0), V2::new(20.0, 0.0)).unwrap();
        assert!((v.x + 0.5).abs() < 1e-9, "inertia: acc/40: {v:?}");
        f.apply(&FfbOp::Solo { id: 3, loops: None }, 0.2);
        let v = f.force(0.3, ZERO, V2::new(-0.075, 0.0), ZERO).unwrap();
        assert!((v.x - 0.5).abs() < 1e-9, "friction: soft sign: {v:?}");
    }

    #[test]
    fn periodic_waves_and_duration_loops() {
        let mut f = DcsFfb::new();
        new(&mut f, 1, "square", 0.0);
        effect(&mut f, 1, 100.0, 0.0, Some(3), 0.0); // 0.1 s
        f.apply(&FfbOp::Periodic { id: 1, mag: 4000.0, offset: 1000.0, phase: 0.0, period: 40.0 }, 0.0);
        f.apply(&FfbOp::Start { id: 1, loops: Some(2) }, 1.0);
        let at = |f: &mut DcsFfb, t: f64| f.force(t, ZERO, ZERO, ZERO).unwrap().y;
        assert!((at(&mut f, 1.005) - 0.5).abs() < 1e-9); // first half: offset + mag
        assert!((at(&mut f, 1.025) + 0.3).abs() < 1e-9); // second half: offset − mag
        assert!((at(&mut f, 1.105) - 0.5).abs() < 1e-9); // second loop
        assert_eq!(at(&mut f, 1.2), 0.0); // done after two loops
        assert!(!f.effect(1).unwrap().running);
        // sine / triangle / saws at a quarter period
        for (k, want) in [("sine", 1.0), ("triangle", 0.0), ("sawup", -0.5), ("sawdown", 0.5)] {
            let mut f = DcsFfb::new();
            new(&mut f, 1, k, 0.0);
            effect(&mut f, 1, -1.0, 0.0, Some(3), 0.0);
            f.apply(&FfbOp::Periodic { id: 1, mag: 10000.0, offset: 0.0, phase: 0.0, period: 100.0 }, 0.0);
            start(&mut f, 1, 0.0);
            let v = at(&mut f, 0.025);
            assert!((v - want).abs() < 1e-9, "{k}: {v}");
        }
    }

    #[test]
    fn ramp_and_envelope() {
        let mut f = DcsFfb::new();
        new(&mut f, 1, "ramp", 0.0);
        effect(&mut f, 1, 1000.0, 0.0, Some(3), 0.0);
        f.apply(&FfbOp::Ramp { id: 1, start: 0.0, end: 10000.0 }, 0.0);
        f.apply(&FfbOp::Envelope { id: 1, attack: 0.0, attack_ms: 200.0, fade: 0.0, fade_ms: 200.0 }, 0.0);
        start(&mut f, 1, 0.0);
        let y = |f: &mut DcsFfb, t: f64| f.force(t, ZERO, ZERO, ZERO).unwrap().y;
        assert!((y(&mut f, 0.1) - 0.1 * 0.5).abs() < 1e-9); // ramp 0.1, attack half way
        assert!((y(&mut f, 0.5) - 0.5).abs() < 1e-9);
        assert!((y(&mut f, 0.9) - 0.9 * 0.5).abs() < 1e-9); // fading
    }

    #[test]
    fn device_commands_and_free() {
        let mut f = DcsFfb::new();
        new(&mut f, 1, "constant", 0.0);
        effect(&mut f, 1, -1.0, 0.0, Some(3), 0.0);
        f.apply(&FfbOp::Constant { id: 1, mag: 10000.0 }, 0.0);
        start(&mut f, 1, 0.0);
        f.apply(&FfbOp::Device { cmd: "pause".into() }, 0.1);
        assert_eq!(f.force(0.2, ZERO, ZERO, ZERO), Some(ZERO));
        f.apply(&FfbOp::Device { cmd: "continue".into() }, 0.3);
        assert_eq!(f.force(0.4, ZERO, ZERO, ZERO).unwrap().y, 1.0);
        f.apply(&FfbOp::Device { cmd: "disable".into() }, 0.5); // ignored
        assert_eq!(f.running_effects(), 1);
        f.apply(&FfbOp::Device { cmd: "stopall".into() }, 0.6);
        assert_eq!(f.running_effects(), 0);
        f.apply(&FfbOp::Free { id: 1 }, 0.7);
        assert!(f.effect(1).is_none());
        new(&mut f, 2, "bogus", 0.8);
        assert!(f.effect(2).is_none());
        new(&mut f, 3, "spring", 0.8);
        f.apply(&FfbOp::Device { cmd: "reset".into() }, 0.9);
        assert!(f.effect(3).is_none());
    }

    #[test]
    fn delay_and_zero_duration() {
        let mut f = DcsFfb::new();
        new(&mut f, 1, "constant", 0.0);
        f.apply(&FfbOp::Effect { id: 1, dur: -1.0, gain: None, dir: 0.0, axes: None, delay: 500.0 }, 0.0);
        f.apply(&FfbOp::Constant { id: 1, mag: 10000.0 }, 0.0);
        start(&mut f, 1, 0.0);
        assert_eq!(f.force(0.4, ZERO, ZERO, ZERO).unwrap().y, 0.0);
        assert_eq!(f.force(0.6, ZERO, ZERO, ZERO).unwrap().y, 1.0);
        // a missing "dur" reads as 0 ms in the Swift: the effect ends at once
        f.apply(&FfbOp::Effect { id: 1, dur: 0.0, gain: None, dir: 0.0, axes: None, delay: 0.0 }, 0.7);
        assert_eq!(f.force(0.8, ZERO, ZERO, ZERO).unwrap().y, 0.0);
    }
}
