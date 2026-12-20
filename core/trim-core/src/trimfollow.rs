//! "Stick follows sim trim", the sender's half. With it on, trim-feel moves the spring's centre with the sim's
//! elevator and aileron trim, so the stick rests where the trim puts it. MSFS adds its own trim to the joystick it
//! reads, so the stick sent to the PC must be measured from that moved centre: a stick resting aft at nose-up trim
//! reads as neutral elevator, or the trim would count twice.
//!
//! The centre is in the stick's own units: (raw − 32767.5) / 32767.5 per axis, [roll, pitch], roll positive right,
//! pitch positive back (high raw). The sender glides its copy at most `RATE` per second, so a trim change (or switching the
//! setting) never jumps the sent axis; the result is clamped to the axis' range. With the centre at 0 the bytes are
//! exactly today's.

/// The most the sender's centre moves per second (full scale is 1).
pub const RATE: f64 = 1.0;

const HALF: f64 = 32767.5;

#[derive(Debug, Default)]
pub struct TrimFollow {
    /// The centre the sender measures from now, [roll, pitch].
    pub centre: [f64; 2],
    last: Option<f64>,
}

impl TrimFollow {
    /// Moves the sender's centre toward `target` (0 when the setting is off or nothing is live), at most `RATE` a
    /// second, and returns it.
    pub fn step(&mut self, target: [f64; 2], now: f64) -> [f64; 2] {
        let dt = self.last.map_or(0.0, |t| (now - t).clamp(0.0, 0.1));
        self.last = Some(now);
        let max = RATE * dt;
        for (c, t) in self.centre.iter_mut().zip(target) {
            *c += (t.clamp(-1.0, 1.0) - *c).clamp(-max, max);
        }
        self.centre
    }

    /// Roll and pitch (axes 0 and 1) measured from the centre. Untouched where the centre is 0, so with nothing
    /// trimmed the bytes are exactly the stick's.
    pub fn apply(&self, axes: &mut [u32; 8]) {
        for (a, &c) in axes.iter_mut().zip(&self.centre) {
            if c != 0.0 {
                *a = (*a as f64 - c * HALF).round().clamp(0.0, 65535.0) as u32;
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
        let mut f = TrimFollow { centre: [0.0, 0.3], last: None };
        let mut a = [32768, raw(0.3), 0, 0, 0, 0, 0, 0];
        f.step([0.0, 0.3], 0.0);
        f.apply(&mut a);
        assert_eq!(a[1], 32768, "pitch centred");
        assert_eq!(a[0], 32768, "roll untouched");
        // and full forward stays full forward; aft runs out sooner (MSFS's trim adds the rest)
        let mut a = [32768, 0, 0, 0, 0, 0, 0, 0];
        f.apply(&mut a);
        assert_eq!(a[1], 0, "clamped");
        let mut a = [32768, 65535, 0, 0, 0, 0, 0, 0];
        f.apply(&mut a);
        assert_eq!(a[1], raw(0.7));
    }

    #[test]
    fn a_trim_change_glides_and_never_jumps_the_sent_axis() {
        let mut f = TrimFollow::default();
        let stick = raw(0.0);
        let mut prev = stick;
        let mut t = 0.0;
        f.step([0.0, 0.0], t);
        // the sim trims full nose-up at once: the centre moves at most RATE a second (100 Hz ticks)
        for _ in 0..150 {
            t += 0.01;
            f.step([0.0, 0.5], t);
            let mut a = [32768, stick, 0, 0, 0, 0, 0, 0];
            f.apply(&mut a);
            let step = (a[1] as f64 - prev as f64).abs() / HALF;
            assert!(step <= RATE * 0.01 + 1e-4, "step {step}");
            prev = a[1];
        }
        assert!((f.centre[1] - 0.5).abs() < 1e-9, "reached the trim in time");
        // a long gap between ticks (a stall, sleep) is no licence to jump either
        f.step([0.0, -0.5], t + 5.0);
        assert!((f.centre[1] - 0.4).abs() < 1e-9);
    }
}
