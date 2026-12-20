//! Trim's own H-gate, made of force, for Drive with the base in stick mode: walls around the neutral rail and the
//! gear channels, a notch to push through on the way into a gear and a pull into the slot past it, and a soft
//! spring in neutral toward the middle of the rail. The gear is read from where the stick sits.
//!
//! Stick units, + right, + back (forward is negative y). Forces the same way: + pushes right, + pushes back.

use crate::v2::V2;
use serde::{Deserialize, Serialize};

fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

/// No gear at this end of a column.
pub const NONE: i8 = i8::MIN;
/// Half the width of the rail and of each channel.
pub const HALF: f64 = 0.05;
/// How far forward or back a gear sits from the rail.
pub const THROW: f64 = 0.55;
/// The outermost columns' x.
pub const SPAN: f64 = 0.45;
/// Wall stiffness: force per stick unit past a wall.
const WALL_K: f64 = 14.0;
/// The most the gate pushes.
pub const MAX: f64 = 0.9;

/// An H-pattern: up to five columns of [forward gear, back gear], left to right; -1 reverse, `NONE` empty.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gate {
    pub cols: [[i8; 2]; 5],
    pub n: u8,
}

impl Gate {
    /// From columns of (forward, back).
    pub fn new(cols: &[(Option<i8>, Option<i8>)]) -> Gate {
        let mut g = Gate { cols: [[NONE; 2]; 5], n: cols.len().min(5) as u8 };
        for (i, (t, b)) in cols.iter().take(5).enumerate() {
            g.cols[i] = [t.unwrap_or(NONE), b.unwrap_or(NONE)];
        }
        g
    }

    pub fn col_x(&self, c: usize) -> f64 {
        let n = self.n.max(1) as f64;
        if n > 1.0 { -SPAN + 2.0 * SPAN * c as f64 / (n - 1.0) } else { 0.0 }
    }

    fn rail(&self) -> (f64, f64) {
        (self.col_x(0) - HALF, self.col_x(self.n.max(1) as usize - 1) + HALF)
    }

    /// The open boxes: the rail, then each column's forward and back channel (x0, x1, y0, y1).
    fn boxes(&self) -> Vec<(f64, f64, f64, f64)> {
        let (x0, x1) = self.rail();
        let mut b = vec![(x0, x1, -HALF, HALF)];
        for c in 0..self.n as usize {
            let x = self.col_x(c);
            if self.cols[c][0] != NONE {
                b.push((x - HALF, x + HALF, -THROW - HALF, 0.0));
            }
            if self.cols[c][1] != NONE {
                b.push((x - HALF, x + HALF, 0.0, THROW + HALF));
            }
        }
        b
    }

    /// The nearest open point to `p`, and whether `p` is already inside.
    pub fn nearest(&self, p: V2) -> (V2, bool) {
        let mut best = (p, f64::INFINITY);
        for (x0, x1, y0, y1) in self.boxes() {
            let q = V2::new(p.x.clamp(x0, x1), p.y.clamp(y0, y1));
            let d = (q - p).length();
            if d < best.1 {
                best = (q, d);
            }
        }
        (best.0, best.1 < 1e-9)
    }

    /// The column the stick is in (within a channel's width), if any.
    pub fn column(&self, p: V2) -> Option<usize> {
        (0..self.n as usize).find(|c| (p.x - self.col_x(*c)).abs() <= HALF * 1.6)
    }

    /// Where a gear sits.
    pub fn slot(&self, gear: i8) -> Option<V2> {
        (0..self.n as usize).find_map(|c| {
            let x = self.col_x(c);
            if self.cols[c][0] == gear {
                Some(V2::new(x, -THROW))
            } else if self.cols[c][1] == gear {
                Some(V2::new(x, THROW))
            } else {
                None
            }
        })
    }
}

/// The gate's state: the channel the lever is in, and the gear it has let in.
#[derive(Clone, Debug, Default)]
pub struct GateFeel {
    pub gear: i8,
    /// The channel the lever went into from the rail (column, 0 forward | 1 back): the lever can only leave it
    /// back through the rail, like a real gate.
    channel: Option<(usize, usize)>,
    last: Option<V2>,
    vel: V2,
    /// The stick smoothed (~25 ms), so a shaking lever doesn't flick in and out of gear.
    smooth: Option<V2>,
}

/// Fraction of the throw where a gear goes in, and where it comes out again.
const IN_AT: f64 = 0.6;
const OUT_AT: f64 = 0.3;
/// The base's own centring spring in stick mode, force per stick unit, cancelled inside the gate so Trim's slots
/// hold. Measured on the user's AB6 (2026-12-20): about 1.0–1.4.
const BASE_SPRING: f64 = 1.0;

impl GateFeel {
    /// One tick: the gear in, and the gate's force. `grinding` kicks the lever back out toward neutral.
    pub fn step(&mut self, g: &Gate, p: V2, dt: f64, grinding: bool) -> (i8, V2) {
        if !(p.x.is_finite() && p.y.is_finite()) {
            return (self.gear, V2::default());
        }
        if let Some(l) = self.last {
            let v = (p - l) * (1.0 / dt.max(1e-3));
            self.vel = self.vel * 0.7 + v * 0.3;
        }
        self.last = Some(p);
        let ps = match self.smooth {
            Some(s) => s + (p - s) * clamp01(dt / 0.025),
            None => p,
        };
        self.smooth = Some(ps);

        // which channel: chosen as the lever leaves the rail, kept until it's back on the rail
        if ps.y.abs() <= HALF * 0.8 {
            self.channel = None;
        } else if self.channel.is_none() {
            let end = if ps.y < 0.0 { 0 } else { 1 };
            let c = (0..g.n.max(1) as usize)
                .min_by(|a, b| (ps.x - g.col_x(*a)).abs().partial_cmp(&(ps.x - g.col_x(*b)).abs()).unwrap())
                .unwrap_or(0);
            self.channel = Some((c, end));
        }

        // past the notch, cancel the base's own centring so a gear holds; before it, the base's spring helps
        // keep the lever in neutral
        let depth = p.y.abs() / THROW;
        let mut f = p * (BASE_SPRING * clamp01((depth - 0.45) / 0.2));

        // the walls: the rail, or the one channel the lever is in (a missing end is solid)
        let (x0, x1, y0, y1) = match self.channel {
            None => {
                let (a, b) = g.rail();
                (a, b, -HALF, HALF)
            }
            Some((c, end)) => {
                let x = g.col_x(c);
                let open = g.cols[c][end] != NONE;
                let reach = if open { THROW + HALF } else { HALF };
                if end == 0 { (x - HALF, x + HALF, -reach, HALF) } else { (x - HALF, x + HALF, -HALF, reach) }
            }
        };
        let q = V2::new(p.x.clamp(x0, x1), p.y.clamp(y0, y1));
        let d = q - p;
        if d.length() > 1e-9 {
            let n = d * (1.0 / d.length());
            let into_wall = -(self.vel.x * n.x + self.vel.y * n.y);
            f += d * WALL_K + n * (0.08 * into_wall.max(0.0));
        }

        let away = if p.y < 0.0 { -1.0 } else { 1.0 }; // toward the slot end
        match self.channel {
            Some((c, end)) if g.cols[c][end] != NONE => {
                // going in: a light return, the notch, then a pull into the slot; in gear: held in the slot until
                // pulled back past OUT_AT
                // out of neutral: a firm hold back toward the rail, building to the notch at 40%, then a pull in
                let along = if self.gear != 0 {
                    (0.45 + 1.5 * (1.0 - depth).max(0.0) * THROW).min(0.7)
                } else if depth < 0.25 {
                    -(0.3 + 0.1 * depth / 0.25)
                } else if depth < 0.5 {
                    -(0.4 + 0.15 * (std::f64::consts::PI * (depth - 0.25) / 0.25).sin())
                } else {
                    (0.4 + 1.5 * (1.0 - depth).max(0.0) * THROW).min(0.65)
                };
                f.y += along * away;
                f.x += (g.col_x(c) - p.x) * 4.0;
            }
            _ => {
                // neutral: held on the rail (a detent the shakes can't push the lever out of), a soft pull toward
                // the middle columns
                f.y += (-p.y * 10.0).clamp(-0.4, 0.4);
                let mid = 0.5 * (g.col_x(0) + g.col_x(g.n.max(1) as usize - 1));
                f.x += ((mid - p.x) * 0.5).clamp(-0.1, 0.1);
            }
        }

        // the gear: the channel's, in past IN_AT of the throw, out again under OUT_AT
        let sdepth = ps.y.abs() / THROW;
        let here = self.channel.and_then(|(c, end)| (g.cols[c][end] != NONE).then_some(g.cols[c][end]));
        if self.gear != 0 && (here != Some(self.gear) || sdepth < OUT_AT) {
            self.gear = 0;
        }
        if self.gear == 0 && sdepth >= IN_AT {
            if let Some(gear) = here {
                self.gear = gear;
            }
        }
        if grinding && depth > 0.3 {
            // the gears won't mesh: the lever is shoved back toward neutral
            f.y -= 0.35 * away;
        }

        // per axis, as the base takes it: a slot's hold mustn't be scaled down by its column's x
        let f = V2::new(f.x.clamp(-MAX, MAX), f.y.clamp(-MAX, MAX));
        (self.gear, f.finite())
    }

    pub fn reset(&mut self) {
        *self = GateFeel::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h5() -> Gate {
        Gate::new(&[(Some(1), Some(2)), (Some(3), Some(4)), (Some(5), Some(-1))])
    }

    /// Hold the stick at (x, y) in throw units for 0.2 s; the gear and the last force.
    fn hold(s: &mut GateFeel, g: &Gate, x: f64, y: f64) -> (i8, V2) {
        let mut out = (0, V2::default());
        for _ in 0..50 {
            out = s.step(g, V2::new(x * SPAN, y * THROW), 0.004, false);
        }
        out
    }

    #[test]
    fn neutral_only_a_soft_centring() {
        let (gear, f) = hold(&mut GateFeel::default(), &h5(), 0.0, 0.0);
        assert_eq!(gear, 0);
        assert!(f.length() < 0.01, "{f:?}");
    }

    #[test]
    fn gears_go_in_deep_and_come_out_shallow() {
        let g = h5();
        let mut s = GateFeel::default();
        assert_eq!(hold(&mut s, &g, -1.0, -0.4).0, 0, "not yet through the notch");
        assert_eq!(hold(&mut s, &g, -1.0, -0.8).0, 1);
        assert_eq!(hold(&mut s, &g, -1.0, -0.4).0, 1, "still in above OUT_AT");
        assert_eq!(hold(&mut s, &g, -1.0, -0.1).0, 0);
        hold(&mut s, &g, 1.0, 0.0);
        assert_eq!(hold(&mut s, &g, 1.0, 0.9).0, -1, "reverse bottom right");
    }

    #[test]
    fn first_to_third_only_through_neutral() {
        let g = h5();
        let mut s = GateFeel::default();
        hold(&mut s, &g, -1.0, -0.2);
        assert_eq!(hold(&mut s, &g, -1.0, -0.9).0, 1);
        // shoved straight right while deep in first: the channel's wall pushes back left, and it stays first
        let (gear, f) = hold(&mut s, &g, 0.0, -0.9);
        assert_eq!(gear, 1, "still first: the lever never left first's channel");
        assert!(f.x < -0.5, "first's wall pushes back: {f:?}");
    }

    #[test]
    fn the_notch_resists_then_pulls_in() {
        let g = h5();
        let mut s = GateFeel::default();
        let (_, mid) = hold(&mut s, &g, 0.0, -0.4);
        assert!(mid.y - (-0.4 * THROW * BASE_SPRING) > 0.15, "resists toward neutral: {mid:?}");
        let mut s = GateFeel::default();
        hold(&mut s, &g, 0.0, -0.3);
        let (_, deep) = hold(&mut s, &g, 0.0, -0.7);
        assert!(deep.y < -0.5, "pulls on into the slot: {deep:?}");
    }

    #[test]
    fn a_missing_end_is_a_wall() {
        let g = Gate::new(&[(Some(-1), None), (Some(1), Some(2))]);
        let mut s = GateFeel::default();
        let (gear, f) = hold(&mut s, &g, -1.0, 0.6);
        assert_eq!(gear, 0);
        assert!(f.y < -0.3, "no back channel under reverse: {f:?}");
    }

    #[test]
    fn a_gear_holds_through_shaking() {
        let g = h5();
        let mut s = GateFeel::default();
        hold(&mut s, &g, -1.0, -0.2);
        hold(&mut s, &g, -1.0, -0.9);
        assert_eq!(s.gear, 1);
        let mut held = true;
        for k in 0..500 {
            let y = -THROW * 0.55 + 0.06 * (k as f64 * 0.004 * 2.0 * std::f64::consts::PI * 20.0).sin();
            let (gear, f) = s.step(&g, V2::new(-SPAN, y), 0.004, false);
            held &= gear == 1 && f.y < -0.3;
        }
        assert!(held);
    }
}
