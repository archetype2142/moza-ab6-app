//! Trim's own H-gate, made of force, for Drive with the base in stick mode: walls around the neutral rail and the
//! gear channels, a notch to push through on the way into a gear and a pull into the slot past it, and a soft
//! spring in neutral toward the middle of the rail. The gear is read from where the stick sits.
//!
//! Stick units, + right, + back (forward is negative y). Forces the same way: + pushes right, + pushes back.

use crate::v2::V2;
use serde::{Deserialize, Serialize};

/// No gear at this end of a column.
pub const NONE: i8 = i8::MIN;
/// Half the width of the rail and of each channel.
pub const HALF: f64 = 0.07;
/// How far forward or back a gear sits from the rail.
pub const THROW: f64 = 0.62;
/// The outermost columns' x.
pub const SPAN: f64 = 0.6;
/// Wall stiffness: force per stick unit past a wall.
const WALL_K: f64 = 6.0;
/// The most the gate pushes.
pub const MAX: f64 = 0.85;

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

/// The gate's state: the gear it has let in.
#[derive(Clone, Debug, Default)]
pub struct GateFeel {
    pub gear: i8,
    last: Option<V2>,
    vel: V2,
}

/// Fraction of the throw where a gear goes in, and where it comes out again.
const IN_AT: f64 = 0.72;
const OUT_AT: f64 = 0.5;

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
        let mut f = V2::default();

        // the walls, damped so the lever doesn't chatter against them
        let (q, inside) = g.nearest(p);
        if !inside {
            let d = q - p;
            let n = d * (1.0 / d.length().max(1e-9));
            let into_wall = -(self.vel.x * n.x + self.vel.y * n.y);
            f += d * WALL_K + n * (0.06 * into_wall.max(0.0));
        }

        // along a channel: a light return before the notch, the notch, then a pull into the slot
        let depth = p.y.abs() / THROW;
        let away = if p.y < 0.0 { -1.0 } else { 1.0 }; // toward the slot end
        match g.column(p) {
            Some(c) if p.y.abs() > HALF && g.cols[c][if p.y < 0.0 { 0 } else { 1 }] != NONE => {
                let along = if depth < 0.38 {
                    -0.10 * (depth / 0.38)
                } else if depth < 0.62 {
                    -0.34 * (std::f64::consts::PI * (depth - 0.38) / 0.24).sin()
                } else {
                    0.30 * ((depth - 0.62) / 0.2).clamp(0.0, 1.0)
                };
                f.y += along * away;
                // keep the lever in the middle of its channel
                f.x += (g.col_x(c) - p.x) * 2.5;
            }
            _ => {
                // neutral: centre of the rail, a soft pull toward the middle columns
                if p.y.abs() <= HALF * 1.5 {
                    f.y += -p.y * 2.0;
                    let mid = 0.5 * (g.col_x(0) + g.col_x(g.n.max(1) as usize - 1));
                    f.x += ((mid - p.x) * 0.35).clamp(-0.12, 0.12);
                }
            }
        }

        // the gear: in past IN_AT of the throw, out again under OUT_AT
        let here = g.column(p).and_then(|c| {
            let end = if p.y < 0.0 { 0 } else { 1 };
            let gear = g.cols[c][end];
            (gear != NONE).then_some(gear)
        });
        if self.gear != 0 {
            let still = g.slot(self.gear).is_some_and(|s| (p.x - s.x).abs() <= HALF * 1.6 && p.y * s.y > 0.0 && depth >= OUT_AT);
            if !still {
                self.gear = 0;
            }
        }
        if self.gear == 0 && depth >= IN_AT {
            if let Some(gear) = here {
                self.gear = gear;
            }
        }
        if grinding && depth > 0.3 {
            // the gears won't mesh: the lever is shoved back toward neutral
            f.y -= 0.35 * away;
        }

        let len = f.length();
        if len > MAX {
            f *= MAX / len;
        }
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

    #[test]
    fn inside_the_rail_only_a_soft_centring() {
        let g = h5();
        let mut s = GateFeel::default();
        let (gear, f) = s.step(&g, V2::new(0.0, 0.0), 0.004, false);
        assert_eq!(gear, 0);
        assert!(f.length() < 0.01, "{f:?}");
    }

    #[test]
    fn walls_push_back_into_the_gate() {
        let g = h5();
        let mut s = GateFeel::default();
        // between columns 1 and 3, forward of the rail: pushed back toward the rail or a channel
        let (_, f) = s.step(&g, V2::new(-0.3, -0.3), 0.004, false);
        assert!(f.length() > 0.5, "{f:?}");
        // left of the leftmost column on the rail: pushed right
        let mut s = GateFeel::default();
        let (_, f) = s.step(&g, V2::new(-0.8, 0.0), 0.004, false);
        assert!(f.x > 0.5);
    }

    #[test]
    fn gears_go_in_deep_and_come_out_shallow() {
        let g = h5();
        let mut s = GateFeel::default();
        assert_eq!(s.step(&g, V2::new(-0.6, -0.3), 0.004, false).0, 0, "not yet through the notch");
        assert_eq!(s.step(&g, V2::new(-0.6, -0.55), 0.004, false).0, 1);
        assert_eq!(s.step(&g, V2::new(-0.6, -0.35), 0.004, false).0, 1, "still in above OUT_AT");
        assert_eq!(s.step(&g, V2::new(-0.6, -0.2), 0.004, false).0, 0);
        assert_eq!(s.step(&g, V2::new(0.6, 0.6), 0.004, false).0, -1, "reverse bottom right");
    }

    #[test]
    fn the_notch_resists_then_pulls_in() {
        let g = h5();
        let mut s = GateFeel::default();
        let (_, mid) = s.step(&g, V2::new(0.0, -0.31), 0.004, false); // half way through the notch, forward
        assert!(mid.y > 0.2, "resists, pushing back toward neutral: {mid:?}");
        let mut s = GateFeel::default();
        let (_, deep) = s.step(&g, V2::new(0.0, -0.55), 0.004, false);
        assert!(deep.y < -0.1, "pulls on into the slot: {deep:?}");
    }

    #[test]
    fn a_missing_end_is_a_wall() {
        let g = Gate::new(&[(Some(-1), None), (Some(1), Some(2))]);
        let mut s = GateFeel::default();
        let (gear, f) = s.step(&g, V2::new(-0.6, 0.4), 0.004, false);
        assert_eq!(gear, 0);
        assert!(f.y < -0.5, "no back channel under reverse: {f:?}");
    }
}
