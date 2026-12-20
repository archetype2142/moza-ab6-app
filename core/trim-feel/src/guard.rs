//! Non-finite numbers never become force (Trim's own; the Swift had no such guard). Swift's and Rust's max/min
//! turn NaN into a limit, which on a live base is full force: so the clamps map NaN and ±∞ to 0 (`v2::clamp`), the
//! inputs are cleaned before a tick (`clean_input`), and the outputs are checked after it (`Feel::tick`).

use crate::profile::{FeelSettings, SimFeel};
use crate::v2::finite;
use crate::FeelInput;
use trim_proto::SimData;

/// Sets a non-finite `f64` to `to`; true when it did.
fn fix(v: &mut f64, to: f64) -> bool {
    if v.is_finite() {
        false
    } else {
        *v = to;
        true
    }
}

/// Sets a non-finite optional value to None; true when it did.
fn fix_opt(v: &mut Option<f64>) -> bool {
    if v.is_some_and(|x| !x.is_finite()) {
        *v = None;
        true
    } else {
        false
    }
}

/// The packet's numbers that trim-feel reads, NaN/±∞ cleaned: plain values to 0 (G to 1), optional ones to None.
/// Returns what it cleaned.
pub fn clean_sim(d: &mut SimData) -> Vec<&'static str> {
    let mut bad = vec![];
    if fix(&mut d.g, 1.0) {
        bad.push("g");
    }
    macro_rules! plain {
        ($($f:ident),*) => { $( if fix(&mut d.$f, 0.0) { bad.push(stringify!($f)); } )* };
    }
    macro_rules! opt {
        ($($f:ident),*) => { $( if fix_opt(&mut d.$f) { bad.push(stringify!($f)); } )* };
    }
    plain!(ias, aoa, stall_aoa, pitch, bank, heading, vs, ax, ay, az, gear_pct, flaps, rpm, n1, throttle, trim_elevator,
           trim_aileron, yoke_x, yoke_y, vs0, vs1, vc, vne, alt_ft, agl_ft, ground_kt, tas, elevator, aileron);
    opt!(lat, lon, brake_left, brake_right, rot_x, rot_y, rot_z, dyn_pressure, density, mach, mmo, spoiler_handle,
         spoiler_left, spoiler_right, prop_thrust, prop_rpm, contact_compress_0, contact_compress_1, contact_compress_2,
         speedbrake, canopy, rotor_rpm, beta);
    bad
}

/// A profile's knobs, NaN/±∞ to 0 (off).
fn clean_profile(f: &mut SimFeel) -> bool {
    let mut bad = false;
    for v in [&mut f.g_weight, &mut f.speed_weight, &mut f.roll_share, &mut f.turbulence, &mut f.buffet, &mut f.guns,
              &mut f.ground, &mut f.engine, &mut f.systems, &mut f.centring, &mut f.g_range, &mut f.trim_pitch,
              &mut f.trim_roll, &mut f.droop, &mut f.shaker, &mut f.brakes, &mut f.shimmy, &mut f.rate_damping,
              &mut f.shaker_aoa, &mut f.shaker_hz, &mut f.onset_aoa, &mut f.stall_aoa, &mut f.rotor,
              &mut f.prop_diameter, &mut f.transonic, &mut f.transonic_mach, &mut f.weapons] {
        bad |= fix(v, 0.0);
    }
    bad
}

fn clean_settings(s: &mut FeelSettings) -> bool {
    let mut bad = false;
    for v in [&mut s.strength, &mut s.spring, &mut s.damper, &mut s.friction, &mut s.inertia, &mut s.center_x,
              &mut s.center_y] {
        bad |= fix(v, 0.0);
    }
    bad
}

/// The input with every non-finite number cleaned, and the names of what was (empty: `i` was clean). A
/// non-finite clock takes `last_t`; a non-finite dt the default 10 ms.
pub fn clean_input(i: &FeelInput, last_t: f64) -> Option<(FeelInput, Vec<&'static str>)> {
    let mut c = i.clone();
    let mut bad = vec![];
    if fix(&mut c.t, if last_t.is_finite() { last_t } else { 0.0 }) {
        bad.push("t");
    }
    if fix(&mut c.dt, 0.01) {
        bad.push("dt");
    }
    for (name, v) in [("stick", &mut c.stick), ("stick_raw", &mut c.stick_raw), ("trim_point", &mut c.trim_point)] {
        if !v[0].is_finite() || !v[1].is_finite() {
            *v = [finite(v[0]), finite(v[1])];
            bad.push(name);
        }
    }
    if fix(&mut c.trim_follow_ratio, 0.0) {
        bad.push("trim_follow_ratio");
    }
    if clean_settings(&mut c.settings) {
        bad.push("settings");
    }
    if clean_profile(&mut c.profile) {
        bad.push("profile");
    }
    if let Some(d) = c.sim.as_mut() {
        bad.extend(clean_sim(d));
    }
    if c.demo.as_mut().is_some_and(clean_demo) {
        bad.push("demo");
    }
    if bad.is_empty() { None } else { Some((c, bad)) }
}

/// A demo's numbers, NaN/±∞ to 0. True when any were.
pub fn clean_demo(d: &mut crate::DemoInput) -> bool {
    let mut bad = false;
    for v in [&mut d.speed, &mut d.load, &mut d.aoa, &mut d.stall, &mut d.turb] {
        bad |= fix(v, 0.0);
    }
    for v in [&mut d.gust, &mut d.jolt] {
        if !v.is_finite() {
            *v = v.finite();
            bad = true;
        }
    }
    if d.ghost_target.is_some_and(|g| !g.is_finite()) {
        d.ghost_target = None;
        bad = true;
    }
    bad
}

/// Every part of the flight force; non-finite elements to 0. True when any were.
pub fn clean_parts(p: &mut crate::Parts) -> bool {
    let mut bad = false;
    for v in [&mut p.held, &mut p.bumps, &mut p.buffet, &mut p.rattle, &mut p.effects, &mut p.hum, &mut p.airframe,
              &mut p.jolt, &mut p.controls, &mut p.shaker, &mut p.wheels, &mut p.rotor, &mut p.aero, &mut p.log_total,
              &mut p.total] {
        if !v.is_finite() {
            *v = v.finite();
            bad = true;
        }
    }
    bad
}

/// A [x, y] output, non-finite elements to 0. True when any were.
pub fn clean_pair(v: &mut [f64; 2]) -> bool {
    if v[0].is_finite() && v[1].is_finite() {
        return false;
    }
    *v = [finite(v[0]), finite(v[1])];
    true
}
