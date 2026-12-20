//! Guided twist calibration on the MHG grip (Model+Twist.swift).
//!
//! Measured on this grip (2026-12-19): the twist is grip sensor 2, whose whole travel is only ~120 raw counts with
//! ±7 of noise at rest. The grip takes the twist's centre from where sensor 2 is when calibration starts, so
//! calibration starts only with the grip at rest in the middle, hands off, right after the rest measurement; each
//! calibration then sizes Trim's own twist deadzone from the wobble it measures at rest.

use crate::inner::Inner;
use crate::types::TwistCal;
use std::sync::Arc;
use std::time::{Duration, Instant};

const AXIS: u8 = 2;
const REST_MAX_SPREAD: i32 = 25;
const REST_SECONDS: f64 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub struct TwistRest {
    pub mean: f64,
    pub sd: f64,
    pub jumps: usize,
    pub raw_mid: i32,
    pub raw_spread: i32,
    pub max_dev: f64,
}

impl TwistRest {
    fn text(&self) -> String {
        format!("reads {:+.1}%, sd {:.0}, {} jumps", (self.mean - 32767.5) / 327.675, self.sd, self.jumps)
    }
}

/// The deadzone that hides this much wobble at rest: 10% over the furthest stray, in 0.5% steps, 1–10%.
pub fn deadzone_for(rest: &TwistRest) -> f64 {
    ((rest.max_dev * 1.1 * 200.0).ceil() / 200.0).clamp(0.01, 0.10)
}

/// Twist (HID Rz) at rest for `seconds`, ~200 Hz, with grip sensor 2 alongside for the log.
fn measure_rest(me: &Inner, tag: &str, progress: &dyn Fn(f64) -> bool) -> Option<TwistRest> {
    let (mut rz, mut raws, mut log) = (vec![], vec![], String::from("t,hidRz,raw2\n"));
    let t0 = Instant::now();
    let mut i = 0;
    while t0.elapsed().as_secs_f64() < REST_SECONDS {
        let v = me.device.state().axes[5] as f64;
        rz.push(v);
        let mut raw = String::new();
        if i % 8 == 0 {
            if let Some(r) = me.device.grip_axis_raw(AXIS) {
                raw = r.to_string();
                raws.push(r);
            }
        }
        log += &format!("{:.3},{v:.0},{raw}\n", t0.elapsed().as_secs_f64());
        if i % 20 == 0 && !progress(t0.elapsed().as_secs_f64() / REST_SECONDS) {
            return None;
        }
        i += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = std::fs::create_dir_all(&me.log_dir);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let _ = std::fs::write(me.log_dir.join(format!("twist-rest-{tag}-{stamp}.csv")), log);
    let n = rz.len().max(1) as f64;
    let mean = rz.iter().sum::<f64>() / n;
    let sd = (rz.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n).sqrt();
    let jumps = rz.windows(2).filter(|w| (w[0] - w[1]).abs() > 300.0).count();
    raws.sort_unstable();
    let max_dev = rz.iter().map(|x| (x - 32767.5).abs() / 32767.5).fold(0.0, f64::max);
    Some(TwistRest {
        mean,
        sd,
        jumps,
        raw_mid: raws.get(raws.len() / 2).copied().unwrap_or(-1),
        raw_spread: if raws.is_empty() { 0 } else { raws[raws.len() - 1] - raws[0] },
        max_dev,
    })
}

fn resting(c: &TwistCal) -> bool {
    matches!(c, TwistCal::Resting { .. })
}

/// Step 1: hands off for a few seconds to measure twist at rest; with the grip still and centred, start calibrating.
pub fn start(me: &Arc<Inner>) {
    {
        let mut s = me.lock();
        if !s.serial_ready || matches!(s.twist, TwistCal::Resting { .. } | TwistCal::Calibrating { .. }) {
            return;
        }
        s.twist = TwistCal::Resting { progress: 0.0 };
    }
    let me = me.clone();
    std::thread::spawn(move || {
        let before = measure_rest(&me, "before", &|p| {
            let mut s = me.lock();
            if !resting(&s.twist) {
                return false;
            }
            s.twist = TwistCal::Resting { progress: p };
            true
        });
        let Some(before) = before else { return };
        if before.raw_mid <= 0 || before.raw_spread > REST_MAX_SPREAD {
            let mut s = me.lock();
            if resting(&s.twist) {
                s.twist = TwistCal::Failed {
                    text: if before.raw_mid > 0 {
                        format!("The grip moved while Trim was measuring it at rest (by {}). Nothing was changed. Let go of it completely and try again.", before.raw_spread)
                    } else {
                        "The grip didn't answer. Nothing was changed.".into()
                    },
                };
            }
            return;
        }
        if !resting(&me.lock().twist) {
            return;
        }
        *me.twist_before.lock().unwrap_or_else(|e| e.into_inner()) = Some(before.clone());
        me.device.grip_calibrate(AXIS, true);
        {
            let mut s = me.lock();
            if !resting(&s.twist) {
                drop(s);
                me.device.grip_calibrate(AXIS, false);
                return;
            }
            let r = before.raw_mid;
            s.twist = TwistCal::Calibrating { min: r, max: r, now: r, rest: r };
        }
        // follow sensor 2 while the pilot twists
        loop {
            let v = me.device.grip_axis_raw(AXIS);
            {
                let mut s = me.lock();
                let TwistCal::Calibrating { min, max, now, rest } = s.twist.clone() else { return };
                let x = v.unwrap_or(now);
                s.twist = TwistCal::Calibrating { min: min.min(x), max: max.max(x), now: x, rest };
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    });
}

/// The pilot has let the grip settle in the middle and let go: end calibration, then measure twist at rest again.
pub fn finish(me: &Arc<Inner>) {
    let range = {
        let mut s = me.lock();
        let TwistCal::Calibrating { min, max, .. } = s.twist else { return };
        s.twist = TwistCal::Done { text: "Saving… keep your hands off the grip.".into() };
        (max - min).max(0)
    };
    let before = me.twist_before.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let me = me.clone();
    std::thread::spawn(move || {
        me.device.grip_calibrate(AXIS, false);
        std::thread::sleep(Duration::from_millis(800));
        let after = measure_rest(&me, "after", &|_| true);
        let mut text = format!("Calibrated over a twist range of {range}.");
        let mut s = me.lock();
        if let (Some(before), Some(after)) = (before, after) {
            text += &format!("\nTwist at rest, before: {}. After: {}.", before.text(), after.text());
            text += if after.sd < before.sd * 0.8 {
                " Steadier."
            } else if after.sd > before.sd * 1.2 {
                " Not steadier: the sensor itself is noisy."
            } else {
                " About the same."
            };
            if (after.mean - 32767.5).abs() > 3277.0 {
                text += "\nTwist doesn't rest in the middle yet: run it again, hands off until it asks you to twist.";
            } else {
                let dz = deadzone_for(&after);
                s.settings.twist_deadzone = dz;
                s.changed();
                text += &format!(
                    "\nAt rest it still wobbles up to ±{:.1}%, so Trim now ignores twist within ±{:.1}% of the middle.",
                    after.max_dev * 100.0,
                    dz * 100.0
                );
            }
        }
        s.twist = TwistCal::Done { text };
    });
}

/// Cancel mid-way: stop the grip's calibration if it started, so it keeps what it had.
pub fn cancel(me: &Arc<Inner>) {
    let started = {
        let mut s = me.lock();
        let started = matches!(s.twist, TwistCal::Calibrating { .. });
        s.twist = TwistCal::Idle;
        started
    };
    if started {
        let d = me.device.clone();
        std::thread::spawn(move || d.grip_calibrate(AXIS, false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadzone_rounds_up_in_half_percent_steps() {
        let r = TwistRest { mean: 0.0, sd: 0.0, jumps: 0, raw_mid: 0, raw_spread: 0, max_dev: 0.065 };
        assert!((deadzone_for(&r) - 0.075).abs() < 1e-12);
        let r = TwistRest { max_dev: 0.0, ..r };
        assert_eq!(deadzone_for(&r), 0.01);
    }
}
