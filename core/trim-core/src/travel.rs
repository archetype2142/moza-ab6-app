//! The usable-travel finder (Model+Travel.swift). The AB6 gets much stiffer at about three quarters of the range its
//! sensor reports; the motors push the stick out in each direction in turn (through the trim hold, capped at 0.6
//! of the base's torque) and Trim notes where it stops. That point then counts as full deflection. About 16 s,
//! hands off.

use crate::state::State;
use crate::types::TravelLimits;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Dir {
    Forward,
    Back,
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub struct TravelProbe {
    pub order: [Dir; 4],
    pub index: usize,
    /// 0 pushing out, 1 settling back to centre
    pub phase: u8,
    pub phase_start: f64,
    pub samples: Vec<f64>,
    pub found: TravelLimits,
    pub saved_trim: [f64; 2],
    /// The limits in use before the finder started (put back on cancel).
    pub saved_travel: TravelLimits,
}

fn set_trim(s: &mut State, x: f64, y: f64) {
    s.settings.feel.center_x = x.clamp(-1.0, 1.0);
    s.settings.feel.center_y = y.clamp(-1.0, 1.0);
    s.config_rev += 1;
}

fn aim(s: &mut State) {
    let Some(p) = s.travel_probe.clone() else { return };
    if p.phase != 0 || p.index >= p.order.len() {
        set_trim(s, 0.0, 0.0);
        return;
    }
    let (x, y) = match p.order[p.index] {
        Dir::Forward => (0.0, -1.0),
        Dir::Back => (0.0, 1.0),
        Dir::Left => (-1.0, 0.0),
        Dir::Right => (1.0, 0.0),
    };
    set_trim(s, x, y);
}

pub fn can_find(s: &State) -> bool {
    s.connected && !s.halted() && !s.calibrating() && !s.handed_over && !s.live_now && s.travel_probe.is_none()
}

/// Starts the finder. The caller switches force on.
pub fn start(s: &mut State, now: f64) -> bool {
    if !can_find(s) {
        return false;
    }
    s.travel_probe = Some(TravelProbe {
        order: [Dir::Forward, Dir::Back, Dir::Left, Dir::Right],
        index: 0,
        phase: 0,
        phase_start: now,
        samples: vec![],
        found: TravelLimits::default(),
        saved_trim: [s.settings.feel.center_x, s.settings.feel.center_y],
        saved_travel: s.settings.travel.clone(),
    });
    // measure on the raw sensor
    s.settings.travel = TravelLimits::default();
    aim(s);
    true
}

pub fn cancel(s: &mut State) {
    let Some(p) = s.travel_probe.take() else { return };
    s.settings.travel = p.saved_travel;
    set_trim(s, p.saved_trim[0], p.saved_trim[1]);
}

/// Every feel tick, with the raw (unshaped) roll and pitch.
pub fn tick(s: &mut State, now: f64, raw: [f64; 2]) {
    let Some(mut p) = s.travel_probe.clone() else { return };
    if s.halted() || !s.force_on || s.live_now {
        cancel(s);
        return;
    }
    let t = now - p.phase_start;
    if p.phase == 0 {
        // the trim point glides out, the stick follows and the integral builds; read the last 0.5 s
        if t > 2.6 {
            let v = p.order[p.index];
            p.samples.push(if matches!(v, Dir::Left | Dir::Right) { raw[0] } else { raw[1] }.abs());
        }
        if t > 3.1 {
            let reach = if p.samples.is_empty() { 1.0 } else { p.samples.iter().sum::<f64>() / p.samples.len() as f64 };
            let lim = reach.clamp(0.5, 1.0);
            match p.order[p.index] {
                Dir::Forward => p.found.forward = lim,
                Dir::Back => p.found.back = lim,
                Dir::Left => p.found.left = lim,
                Dir::Right => p.found.right = lim,
            }
            p.samples.clear();
            p.phase = 1;
            p.phase_start = now;
            s.travel_probe = Some(p);
            set_trim(s, 0.0, 0.0);
            return;
        }
    } else if t > 1.3 {
        p.index += 1;
        p.phase = 0;
        p.phase_start = now;
        if p.index >= p.order.len() {
            s.travel_probe = None;
            s.settings.travel = p.found;
            set_trim(s, p.saved_trim[0], p.saved_trim[1]);
            s.changed();
            return;
        }
        s.travel_probe = Some(p);
        aim(s);
        return;
    }
    s.travel_probe = Some(p);
}

/// 0…1 through the finder, for the progress bar.
pub fn progress(s: &State) -> Option<f64> {
    let p = s.travel_probe.as_ref()?;
    Some(((p.index as f64 + if p.phase == 0 { 0.0 } else { 0.8 }) / p.order.len() as f64).min(1.0))
}
