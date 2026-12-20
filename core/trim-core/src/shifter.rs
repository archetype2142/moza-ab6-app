//! The base as a gear shifter (MOZA's work mode 1): which gear is in, where each gear sits in the gate, and the
//! gate drawn for each layout.
//!
//! From giantorth/AZOM `docs/protocol/devices/ab9-shifter.md` (verified by owners on AB9s, "the same" on the AB6):
//! the gear is a held HID button, B00 = reverse, B01…B08 = gears 1…8, B12 = sequential push (down), B13 = pull
//! (up); no gear button held is neutral, and the button map doesn't change with the layout. The layout only
//! decides where each gear sits. The gates are AZOM's `Devices/Ab9GateLayouts.cs` (49097ba, 2026-11-18), drawn to
//! match PitHouse's layout icons, with its one firmware variant: 5+R layout 2 is R 2 4 over 1 3 5 from 1.1.6.2.
//! In shifter mode the AB6 reports no lever position (X and Y sit at centre), only the gear.

use crate::types::StickState;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const LAYOUT_NAMES: [&str; 10] =
    ["5+R, layout 1", "5+R, layout 2", "R+5", "R+6", "6+R, layout 1", "6+R, layout 2", "7+R, layout 1", "7+R, layout 2", "R+8", "Sequential"];

pub const SEQUENTIAL: i32 = 9;

/// Forward gears in a layout.
pub fn gears(layout: i32) -> u8 {
    match layout {
        0..=2 => 5,
        3..=5 | SEQUENTIAL => 6,
        6 | 7 => 7,
        _ => 8,
    }
}

/// The gear the base's buttons say is in (H-pattern layouts): -1 reverse, 0 neutral, 1…8.
pub fn gear_from_buttons(st: &StickState, layout: i32) -> i8 {
    if st.is_pressed(0) {
        return -1;
    }
    let top = gears(layout).min(8);
    (1..=top).find(|g| st.is_pressed(*g as u32)).map(|g| g as i8).unwrap_or(0)
}

/// Sequential: B12 push = down, B13 pull = up.
pub const SEQ_DOWN: u32 = 12;
pub const SEQ_UP: u32 = 13;

/// One slot of the gate (stick units, + right, + back: forward is negative y).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub gear: i8,
    pub x: f64,
    pub y: f64,
}

/// Columns of (forward, back) gears.
pub type Col = (Option<i8>, Option<i8>);

/// An H-pattern layout's columns, left to right (None for sequential).
pub fn columns(layout: i32, firmware: &str) -> Option<Vec<Col>> {
    let (slots, _) = nominal(layout, firmware);
    if layout == SEQUENTIAL || !(0..=8).contains(&layout) {
        return None;
    }
    let mut xs: Vec<f64> = slots.iter().map(|s| s.x).collect();
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    Some(
        xs.iter()
            .map(|x| {
                let at = |top: bool| slots.iter().find(|s| (s.x - x).abs() < 1e-6 && (s.y < 0.0) == top).map(|s| s.gear);
                (at(true), at(false))
            })
            .collect(),
    )
}

/// Trim's own gate for a layout, for Drive with the base in stick mode.
pub fn virtual_gate(layout: i32, firmware: &str) -> trim_feel::gate::Gate {
    let cols = columns(layout, firmware).unwrap_or_else(|| columns(0, firmware).unwrap_or_default());
    trim_feel::gate::Gate::new(&cols)
}

/// The gate for a layout (PitHouse's, via AZOM), and whether a source vouches for it (all H-patterns do).
pub fn nominal(layout: i32, firmware: &str) -> (Vec<Slot>, bool) {
    let r = Some(-1);
    let g = |n: i8| Some(n);
    let new_fw = firmware_at_least(firmware, [1, 1, 6, 2]);
    let (cols, vouched): (Vec<Col>, bool) = match layout {
        0 => (vec![(g(1), g(2)), (g(3), g(4)), (g(5), r)], true),
        1 if new_fw => (vec![(r, g(1)), (g(2), g(3)), (g(4), g(5))], true),
        1 => (vec![(g(1), g(2)), (g(3), g(4)), (r, g(5))], true),
        2 => (vec![(r, None), (g(1), g(2)), (g(3), g(4)), (g(5), None)], true),
        3 => (vec![(r, None), (g(1), g(2)), (g(3), g(4)), (g(5), g(6))], true),
        4 => (vec![(g(1), g(2)), (g(3), g(4)), (g(5), g(6)), (None, r)], true),
        5 => (vec![(g(1), g(2)), (g(3), g(4)), (g(5), g(6)), (r, None)], true),
        6 => (vec![(g(1), g(2)), (g(3), g(4)), (g(5), g(6)), (g(7), r)], true),
        7 => (vec![(g(1), g(2)), (g(3), g(4)), (g(5), g(6)), (r, g(7))], true),
        8 => (vec![(r, None), (g(1), g(2)), (g(3), g(4)), (g(5), g(6)), (g(7), g(8))], true),
        _ => {
            // sequential: pull (back) for up, push (forward) for down
            return (vec![Slot { gear: 1, x: 0.0, y: 0.6 }, Slot { gear: -1, x: 0.0, y: -0.6 }], false);
        }
    };
    let n = cols.len() as f64;
    let mut out = vec![];
    for (c, (top, bottom)) in cols.iter().enumerate() {
        let x = if n > 1.0 { -0.6 + 1.2 * c as f64 / (n - 1.0) } else { 0.0 };
        if let Some(gr) = top {
            out.push(Slot { gear: *gr, x, y: -0.7 });
        }
        if let Some(gr) = bottom {
            out.push(Slot { gear: *gr, x, y: 0.7 });
        }
    }
    (out, vouched)
}

fn firmware_at_least(fw: &str, min: [u32; 4]) -> bool {
    let parts: Vec<u32> = fw.split('.').filter_map(|p| p.trim().parse().ok()).collect();
    if parts.is_empty() {
        return true; // unknown: assume a current base
    }
    for (i, m) in min.iter().enumerate() {
        let p = parts.get(i).copied().unwrap_or(0);
        if p != *m {
            return p > *m;
        }
    }
    true
}

/// Where the driver's own shifting has found each gear, per layout ("5+R, layout 2" → gear → [x, y]).
pub type Learned = BTreeMap<String, BTreeMap<String, [f64; 2]>>;

/// Learns a gear's slot from where the lever rests while its button is held.
#[derive(Clone, Debug, Default)]
pub struct Learner {
    gear: i8,
    since: f64,
    prev: [f64; 2],
    prev_t: f64,
}

impl Learner {
    /// Returns a slot to store when the lever has sat still in a gear for a moment.
    pub fn step(&mut self, gear: i8, pos: [f64; 2], now: f64) -> Option<(i8, [f64; 2])> {
        let dt = (now - self.prev_t).max(1e-3);
        let speed = ((pos[0] - self.prev[0]).powi(2) + (pos[1] - self.prev[1]).powi(2)).sqrt() / dt;
        self.prev = pos;
        self.prev_t = now;
        if gear != self.gear {
            self.gear = gear;
            self.since = now;
            return None;
        }
        // the AB6 reports no lever position in shifter mode (X/Y sit at centre): only a lever that's really off
        // centre is worth learning
        let off_centre = (pos[0] * pos[0] + pos[1] * pos[1]).sqrt() > 0.25;
        if gear == 0 || !off_centre || now - self.since < 0.25 || speed > 0.4 || !pos.iter().all(|v| v.is_finite()) {
            return None;
        }
        Some((gear, pos))
    }
}

/// Folds a resting position into the learned slot; true when it moved enough to be worth saving.
pub fn learn(learned: &mut Learned, layout: i32, gear: i8, pos: [f64; 2]) -> bool {
    let name = LAYOUT_NAMES.get(layout as usize).copied().unwrap_or("?").to_string();
    let slots = learned.entry(name).or_default();
    let key = gear.to_string();
    match slots.get_mut(&key) {
        None => {
            slots.insert(key, pos);
            true
        }
        Some(s) => {
            let next = [s[0] + (pos[0] - s[0]) * 0.1, s[1] + (pos[1] - s[1]) * 0.1];
            let moved = ((next[0] - s[0]).powi(2) + (next[1] - s[1]).powi(2)).sqrt() > 0.01;
            *s = next;
            moved
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(buttons: &[u32]) -> StickState {
        let mut s = StickState::default();
        for b in buttons {
            s.buttons |= 1u128 << b;
        }
        s
    }

    #[test]
    fn buttons_name_the_gear() {
        assert_eq!(gear_from_buttons(&st(&[]), 1), 0);
        assert_eq!(gear_from_buttons(&st(&[0]), 1), -1);
        assert_eq!(gear_from_buttons(&st(&[3]), 1), 3);
        assert_eq!(gear_from_buttons(&st(&[6]), 1), 0, "no 6th in a 5-speed");
        assert_eq!(gear_from_buttons(&st(&[8]), 8), 8);
    }

    #[test]
    fn every_layout_has_every_gear_once() {
        for l in 0..9 {
            let (slots, _) = nominal(l, "1.1.10.2");
            let mut want: Vec<i8> = (1..=gears(l) as i8).collect();
            want.push(-1);
            let mut got: Vec<i8> = slots.iter().map(|s| s.gear).collect();
            got.sort();
            want.sort();
            assert_eq!(got, want, "layout {l}");
        }
    }

    #[test]
    fn virtual_gate_has_the_layouts_columns() {
        let g = virtual_gate(4, "1.1.10.2"); // 6+R layout 1: 1/2 3/4 5/6 -/R
        assert_eq!(g.n, 4);
        assert_eq!(g.cols[3], [trim_feel::gate::NONE, -1]);
        assert_eq!(g.cols[0], [1, 2]);
        let g = virtual_gate(1, "1.1.10.2"); // 5+R layout 2, new firmware: R 2 4 over 1 3 5
        assert_eq!(g.cols[0], [-1, 1]);
    }

    #[test]
    fn six_plus_r_has_reverse_where_pithouse_draws_it() {
        let r = |l| nominal(l, "1.1.10.2").0.into_iter().find(|s| s.gear == -1).unwrap();
        assert!(r(4).y > 0.0 && r(4).x > 0.0, "6+R layout 1: R bottom right");
        assert!(r(5).y < 0.0 && r(5).x > 0.0, "6+R layout 2: R top right");
        assert!(r(7).y < 0.0 && r(7).x > 0.0, "7+R layout 2: R top right, 7 under it");
    }

    #[test]
    fn firmware_redraw_of_5r_layout_2() {
        let (new, v) = nominal(1, "1.1.10.2");
        assert!(v);
        let r = new.iter().find(|s| s.gear == -1).unwrap();
        assert!(r.y < 0.0 && r.x < 0.0, "R top left on new firmware");
        let (old, _) = nominal(1, "1.1.5.2");
        let r = old.iter().find(|s| s.gear == -1).unwrap();
        assert!(r.y < 0.0 && r.x > 0.0, "R top right before 1.1.6.2");
    }

    #[test]
    fn learns_only_a_settled_lever() {
        let mut l = Learner::default();
        assert!(l.step(2, [0.1, 0.7], 0.0).is_none());
        assert!(l.step(2, [0.1, 0.7], 0.1).is_none(), "not yet a quarter second");
        assert_eq!(l.step(2, [0.1, 0.7], 0.3), Some((2, [0.1, 0.7])));
        let mut c = Learner::default();
        c.step(3, [0.0, 0.0], 0.0);
        assert!(c.step(3, [0.0, 0.0], 0.5).is_none(), "a lever reported at centre teaches nothing");
        assert!(l.step(2, [0.5, 0.7], 0.31).is_none(), "moving");
        let mut m = Learned::new();
        assert!(learn(&mut m, 1, 2, [0.1, 0.7]));
        assert!(!learn(&mut m, 1, 2, [0.1, 0.7]));
    }
}
