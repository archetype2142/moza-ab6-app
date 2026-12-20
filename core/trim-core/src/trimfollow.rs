//! "Stick follows sim trim", the sender's half. With it on, trim-feel moves the spring's centre with the sim's
//! elevator and aileron trim (`FeelOutput::stick_centre`), so the stick rests where the trim puts it. MSFS adds its
//! own trim to the joystick it reads, so the stick sent to the PC must be measured from that moved centre: a stick
//! resting aft at nose-up trim reads as neutral elevator, or the trim would count twice.
//!
//! The centre is in the stick's own units: (raw − 32767.5) / 32767.5 per axis, [roll, pitch], roll positive right,
//! pitch positive back (high raw), as `FeelInput::stick`. Each side of the centre is stretched to the full range,
//! (v − c) / (1 − c) above it and (v − c) / (1 + c) below, so full stick still reaches full deflection. trim-feel
//! glides the centre (1.4 travel/s, back to 0 when live ends or the setting is off); the sender's copy is rate
//! limited again at `RATE` as a guard, so the sent axis never jumps. With the centre at 0 the bytes are exactly the
//! stick's.

/// The most the sender's centre moves per second (full scale is 1). Above trim-feel's 1.4, so it tracks it exactly.
pub const RATE: f64 = 2.0;

const HALF: f64 = 32767.5;

#[derive(Debug, Default)]
pub struct TrimFollow {
    /// The centre the sender measures from now, [roll, pitch].
    pub centre: [f64; 2],
    last: Option<f64>,
}

impl TrimFollow {
    /// Moves the sender's centre toward `target` (trim-feel's `stick_centre`), at most `RATE` a second, and
    /// returns it.
    pub fn step(&mut self, target: [f64; 2], now: f64) -> [f64; 2] {
        let dt = self.last.map_or(0.0, |t| now - t);
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) } else { 0.0 };
        self.last = Some(now);
        let max = RATE * dt;
        for (c, t) in self.centre.iter_mut().zip(target) {
            // a centre that isn't a number counts as none (never as full travel)
            let t = if t.is_finite() { t.clamp(-0.9, 0.9) } else { 0.0 };
            if !c.is_finite() {
                *c = 0.0;
            }
            *c += (t - *c).clamp(-max, max);
        }
        self.centre
    }

    /// Roll and pitch (axes 0 and 1) measured from the centre, each side stretched to the full range. Untouched
    /// where the centre is 0, so with nothing trimmed the bytes are exactly the stick's.
    pub fn apply(&self, axes: &mut [u32; 8]) {
        for (a, &c) in axes.iter_mut().zip(&self.centre) {
            if c != 0.0 && c.is_finite() && c.abs() < 1.0 {
                let v = (*a as f64 - HALF) / HALF;
                let rel = if v >= c { (v - c) / (1.0 - c) } else { (v - c) / (1.0 + c) };
                *a = (HALF + rel.clamp(-1.0, 1.0) * HALF).round() as u32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(v: f64) -> u32 {
        (HALF + v * HALF).round() as u32
    }

    #[test]
    fn centre_zero_sends_the_stick_unchanged() {
        let mut f = TrimFollow::default();
        for t in 0..50 {
            f.step([0.0, 0.0], t as f64 * 0.01);
        }
        for a in [[0u32, 65535, 1, 2, 3, 4, 5, 6], [32768, 32767, 9, 9, 9, 9, 9, 9], [12345, 54321, 0, 0, 0, 0, 0, 0]] {
            let mut b = a;
            f.apply(&mut b);
            assert_eq!(a, b);
        }
    }

    #[test]
    fn a_stick_resting_at_the_trimmed_centre_reads_neutral() {
        let f = TrimFollow { centre: [0.0, 0.3], last: None };
        let mut a = [32768, raw(0.3), 0, 0, 0, 0, 0, 0];
        f.apply(&mut a);
        assert_eq!(a[1], 32768, "pitch centred");
        assert_eq!(a[0], 32768, "roll untouched");
        // full travel still reaches full deflection both ways, and halfway aft of the centre is half aft
        for (stick, sent) in [(65535, 65535), (0, 0), (raw(0.65), raw(0.5))] {
            let mut a = [32768, stick, 0, 0, 0, 0, 0, 0];
            f.apply(&mut a);
            assert_eq!(a[1], sent, "stick {stick}");
        }
        // roll the same way, left trim
        let f = TrimFollow { centre: [-0.2, 0.0], last: None };
        let mut a = [raw(-0.2), 32768, 0, 0, 0, 0, 0, 0];
        f.apply(&mut a);
        assert_eq!(a[0], 32768);
    }

    #[test]
    fn a_centre_that_isnt_a_number_is_no_centre() {
        let mut f = TrimFollow::default();
        for (i, bad) in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY].into_iter().enumerate() {
            f.step([bad, bad], i as f64 * 0.01);
            assert_eq!(f.centre, [0.0, 0.0]);
        }
        // and one that got in anyway changes nothing
        let f = TrimFollow { centre: [f64::NAN, f64::INFINITY], last: None };
        let mut a = [12345, 54321, 0, 0, 0, 0, 0, 0];
        f.apply(&mut a);
        assert_eq!(a[..2], [12345, 54321]);
    }

    #[test]
    fn a_trim_change_glides_and_never_jumps_the_sent_axis() {
        let mut f = TrimFollow::default();
        let stick = raw(0.0);
        let mut prev = stick;
        let mut t = 0.0;
        f.step([0.0, 0.0], t);
        // the centre jumps (worse than trim-feel ever does): the sent axis moves at most RATE a second (100 Hz)
        for _ in 0..50 {
            t += 0.01;
            f.step([0.0, 0.5], t);
            let mut a = [32768, stick, 0, 0, 0, 0, 0, 0];
            f.apply(&mut a);
            let step = (a[1] as f64 - prev as f64).abs() / HALF;
            assert!(step <= RATE * 0.01 + 1e-4, "step {step}");
            prev = a[1];
        }
        assert!((f.centre[1] - 0.5).abs() < 1e-9, "reached the trim in time");
        // trim-feel's own 1.4/s glide is followed exactly
        let mut c = 0.5;
        for _ in 0..20 {
            t += 0.01;
            c -= 0.014;
            assert!((f.step([0.0, c], t)[1] - c).abs() < 1e-9);
        }
        // a long gap between ticks (a stall, sleep) is no licence to jump either
        let before = f.centre[1];
        f.step([0.0, -0.5], t + 5.0);
        assert!((f.centre[1] - (before - RATE * 0.1)).abs() < 1e-9);
    }
}
