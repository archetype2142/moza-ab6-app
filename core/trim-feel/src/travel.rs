//! Usable travel (Sources/Model+Travel.swift). The AB6 gets much stiffer at about three quarters of the range its
//! sensor reports. Trim measures where that wall sits in each direction and treats it as full deflection: the
//! stick reaches 100% at the wall, and pushing through it stays at 100%.
//!
//! `TravelLimits::shape` is the per-sample shaping. `TravelProbe` is the finder as a pure state machine: the
//! caller sets the trim point it asks for and saves the limits it returns (UserDefaults/settings stay in the app).

use crate::v2::V2;
use serde::{Deserialize, Serialize};

/// Each a fraction of the sensor's half range, 0.5…1. 1 = no scaling. Swift's JSON keys.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TravelLimits {
    pub left: f64,
    pub right: f64,
    pub forward: f64,
    pub back: f64,
}

impl Default for TravelLimits {
    fn default() -> TravelLimits {
        TravelLimits { left: 1.0, right: 1.0, forward: 1.0, back: 1.0 }
    }
}

impl TravelLimits {
    pub fn is_full(&self) -> bool {
        *self == TravelLimits::default()
    }

    /// Raw sensor value (u16) → usable value (u16), roll (axis 0) or pitch (axis 1; + is back).
    pub fn shape(&self, raw: u16, axis: usize) -> u16 {
        let v = (raw as f64 - 32767.5) / 32767.5;
        let lim = if axis == 0 { if v < 0.0 { self.left } else { self.right } } else if v < 0.0 { self.forward } else { self.back };
        let u = crate::v2::clamp(v / lim.max(0.5), -1.0, 1.0);
        // Swift's `.rounded()` is half away from zero, like Rust's `round`
        (u * 32767.5 + 32767.5).round().min(65535.0).max(0.0) as u16
    }

    /// `StickState.normalized` of a u16 axis value.
    pub fn normalized(raw: u16) -> f64 {
        (raw as f64 - 32767.5) / 32767.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dir {
    Forward,
    Back,
    Left,
    Right,
}

/// What the finder wants done after a sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TravelStep {
    /// Keep going; nothing to change.
    Continue,
    /// Set the trim point (`setTrim`).
    SetTrim(V2),
    /// Finished: save these limits and put the trim point back.
    Done { limits: TravelLimits, trim: V2 },
    /// Force went away (Stop force, force off, live MSFS): restore the saved limits and this trim point.
    Cancelled { trim: V2 },
}

/// One run of the travel finder (`TravelProbe`). About 16 s, hands off.
#[derive(Clone, Debug, PartialEq)]
pub struct TravelProbe {
    pub order: Vec<Dir>,
    pub index: usize,
    pub phase: u8, // 0 pushing out, 1 settling back to centre
    pub phase_start: f64,
    pub samples: Vec<f64>,
    pub found: TravelLimits,
    pub saved_trim: V2,
}

impl TravelProbe {
    /// `findTravel`: measure on the raw sensor (the caller clears the limits), starting forward. Returns the probe
    /// and the trim point to set.
    pub fn start(now: f64, saved_trim: V2) -> (TravelProbe, V2) {
        let p = TravelProbe {
            order: vec![Dir::Forward, Dir::Back, Dir::Left, Dir::Right],
            index: 0,
            phase: 0,
            phase_start: now,
            samples: Vec::new(),
            found: TravelLimits::default(),
            saved_trim,
        };
        let aim = p.aim();
        (p, aim)
    }

    /// `aimProbe`
    fn aim(&self) -> V2 {
        if self.phase != 0 || self.index >= self.order.len() {
            return V2::new(0.0, 0.0);
        }
        match self.order[self.index] {
            Dir::Forward => V2::new(0.0, -1.0),
            Dir::Back => V2::new(0.0, 1.0),
            Dir::Left => V2::new(-1.0, 0.0),
            Dir::Right => V2::new(1.0, 0.0),
        }
    }

    /// `tickTravel(now:raw:)` with the raw (unshaped) roll and pitch. `force_ok` = force on, not halted, not live.
    pub fn tick(&mut self, now: f64, raw: V2, force_ok: bool) -> TravelStep {
        if !force_ok {
            return TravelStep::Cancelled { trim: self.saved_trim };
        }
        let t = now - self.phase_start;
        if self.phase == 0 {
            // the trim point glides out (~0.7 s), the stick follows and the integral builds; read the last 0.5 s
            if t > 2.6 {
                let v = self.order[self.index];
                self.samples.push(if v == Dir::Left || v == Dir::Right { raw.x.abs() } else { raw.y.abs() });
            }
            if t > 3.1 {
                let reach = if self.samples.is_empty() { 1.0 } else { self.samples.iter().sum::<f64>() / self.samples.len() as f64 };
                let lim = crate::v2::clamp(reach, 0.5, 1.0).max(0.5);
                match self.order[self.index] {
                    Dir::Forward => self.found.forward = lim,
                    Dir::Back => self.found.back = lim,
                    Dir::Left => self.found.left = lim,
                    Dir::Right => self.found.right = lim,
                }
                self.samples.clear();
                self.phase = 1;
                self.phase_start = now;
                return TravelStep::SetTrim(V2::new(0.0, 0.0));
            }
        } else if t > 1.3 {
            self.index += 1;
            self.phase = 0;
            self.phase_start = now;
            if self.index >= self.order.len() {
                return TravelStep::Done { limits: self.found, trim: self.saved_trim };
            }
            return TravelStep::SetTrim(self.aim());
        }
        TravelStep::Continue
    }

    /// 0…1 through the finder, for the progress bar.
    pub fn progress(&self) -> f64 {
        ((self.index as f64 + if self.phase == 0 { 0.0 } else { 0.8 }) / self.order.len() as f64).min(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_scales_each_direction_and_clips_at_the_wall() {
        let full = TravelLimits::default();
        assert!(full.is_full());
        for raw in [0u16, 1000, 32767, 32768, 50000, 65535] {
            assert_eq!(full.shape(raw, 0), raw);
        }
        let l = TravelLimits { left: 0.5, right: 0.8, forward: 0.73, back: 1.0 };
        assert!(!l.is_full());
        // half way left with a 0.5 limit is full left
        assert_eq!(l.shape(16000, 0), 0);
        // 0.4 right with 0.8 → 0.5
        let raw = (0.4 * 32767.5 + 32767.5f64).round() as u16;
        assert!((TravelLimits::normalized(l.shape(raw, 0)) - 0.5).abs() < 1e-4);
        // forward is pitch negative; past the wall stays at the end
        assert_eq!(l.shape(0, 1), 0);
        assert_eq!(l.shape(65535, 1), 65535);
        // limits below 0.5 count as 0.5
        let tiny = TravelLimits { left: 0.1, ..TravelLimits::default() };
        assert_eq!(tiny.shape(16000, 0), 0);
        let j: TravelLimits = serde_json::from_str(r#"{"left":0.7,"forward":0.75}"#).unwrap();
        assert_eq!((j.left, j.right, j.forward, j.back), (0.7, 1.0, 0.75, 1.0));
    }

    #[test]
    fn probe_runs_four_directions() {
        let saved = V2::new(0.1, 0.2);
        let (mut p, aim) = TravelProbe::start(0.0, saved);
        assert_eq!(aim, V2::new(0.0, -1.0));
        let reach = [0.73, 0.9, 0.6, 0.3]; // forward, back, left, right (0.3 → 0.5)
        let mut t = 0.0;
        let mut trims = vec![];
        let done = loop {
            t += 0.01;
            let r = reach[p.index.min(3)];
            let raw = match p.order[p.index.min(3)] {
                Dir::Forward => V2::new(0.0, -r),
                Dir::Back => V2::new(0.0, r),
                Dir::Left => V2::new(-r, 0.0),
                Dir::Right => V2::new(r, 0.0),
            };
            match p.tick(t, raw, true) {
                TravelStep::Continue => {}
                TravelStep::SetTrim(v) => trims.push(v),
                TravelStep::Done { limits, trim } => break (limits, trim),
                TravelStep::Cancelled { .. } => panic!("cancelled"),
            }
            assert!(t < 30.0);
        };
        assert!((done.0.forward - 0.73).abs() < 1e-9);
        assert!((done.0.back - 0.9).abs() < 1e-9);
        assert!((done.0.left - 0.6).abs() < 1e-9);
        assert_eq!(done.0.right, 0.5);
        assert_eq!(done.1, saved);
        assert_eq!(trims, vec![V2::new(0.0, 0.0), V2::new(0.0, 1.0), V2::new(0.0, 0.0), V2::new(-1.0, 0.0),
                               V2::new(0.0, 0.0), V2::new(1.0, 0.0), V2::new(0.0, 0.0)]);
        assert!(t > 4.0 * 4.4 - 0.1 && t < 4.0 * 4.4 + 0.2, "about 16 s: {t}");
    }

    #[test]
    fn probe_cancels_and_reports_progress() {
        let (mut p, _) = TravelProbe::start(0.0, V2::new(0.3, 0.0));
        assert_eq!(p.progress(), 0.0);
        for k in 1..=320 {
            p.tick(k as f64 * 0.01, V2::new(0.0, -0.8), true);
        }
        assert_eq!(p.phase, 1);
        assert!((p.progress() - 0.2).abs() < 1e-12);
        assert_eq!(p.tick(3.3, V2::new(0.0, 0.0), false), TravelStep::Cancelled { trim: V2::new(0.3, 0.0) });
    }
}
