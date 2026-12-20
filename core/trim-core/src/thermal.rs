//! Motor temperature protection. MOZA's own software caps force by motor temperature; Trim reads the base's MCU
//! temperature (about 31 °C at idle) every few seconds. Trim never writes anything to the base for it: it only scales
//! its own force output down. Full force up to `full_below`, fading linearly to 50% at `half_at`, held at 50% above
//! that, and Trim's force stops at `stop_at` (and stays stopped until the base is 2 °C cooler).
//!
//! A reading older than `STALE` while force is on changes nothing (the last factor holds) but is said on the Force
//! page. Under the DCS hand-over the game's force isn't Trim's to scale: the page only warns.

use crate::types::ThermalLimits;

/// A reading older than this is stale (seconds).
pub const STALE: f64 = 30.0;
/// Once stopped, Trim's force comes back only this much below `stop_at` (°C).
pub const COOL_MARGIN: f64 = 2.0;
/// The factor rises (the base cooled) at most this much per second; it falls at once.
pub const RISE_RATE: f64 = 0.1;

impl Default for ThermalLimits {
    fn default() -> Self {
        ThermalLimits { full_below: 45.0, half_at: 55.0, stop_at: 60.0 }
    }
}

impl ThermalLimits {
    /// Sane limits: in order, with room between them. Anything else falls back to the defaults.
    pub fn checked(self) -> ThermalLimits {
        let ok = [self.full_below, self.half_at, self.stop_at].iter().all(|v| v.is_finite())
            && self.full_below >= 20.0
            && self.full_below < self.half_at
            && self.half_at <= self.stop_at
            && self.stop_at <= 90.0;
        if ok { self } else { ThermalLimits::default() }
    }
}

/// How much of Trim's force the base gets at `temp` (before the stop band's hysteresis).
pub fn factor(temp: f64, l: &ThermalLimits) -> f64 {
    if !temp.is_finite() {
        return 1.0;
    }
    if temp >= l.stop_at {
        0.0
    } else if temp <= l.full_below {
        1.0
    } else if temp >= l.half_at {
        0.5
    } else {
        1.0 - 0.5 * (temp - l.full_below) / (l.half_at - l.full_below)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Band {
    #[default]
    Normal,
    /// Above `full_below`: Trim's force scaled down.
    Warm,
    /// At or above `stop_at`: Trim's force stopped.
    Hot,
}

#[derive(Debug, Default)]
pub struct Thermal {
    pub band: Band,
    /// The factor in use (gliding up, falling at once).
    pub applied: f64,
    pub temp: Option<f64>,
    pub stale: bool,
    started: bool,
}

impl Thermal {
    /// One tick. `temp` is the latest reading and `age` how old it is (None: never read). Returns a line for the log
    /// when the band changed.
    pub fn update(&mut self, temp: Option<f64>, age: Option<f64>, force_on: bool, dt: f64, l: &ThermalLimits) -> Option<String> {
        if !self.started {
            self.started = true;
            self.applied = 1.0;
        }
        let l = l.checked();
        self.temp = temp.filter(|t| t.is_finite());
        let fresh = age.is_some_and(|a| a <= STALE);
        self.stale = force_on && self.temp.is_some() && !fresh;
        let Some(t) = self.temp.filter(|_| fresh) else {
            // never read, or stale: leave force as it is
            return None;
        };
        let band = match self.band {
            Band::Hot if t >= l.stop_at - COOL_MARGIN => Band::Hot,
            _ if t >= l.stop_at => Band::Hot,
            _ if t > l.full_below => Band::Warm,
            _ => Band::Normal,
        };
        let target = if band == Band::Hot { 0.0 } else { factor(t, &l).max(0.5) };
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) } else { 0.0 };
        self.applied = if target < self.applied { target } else { (self.applied + RISE_RATE * dt).min(target) };
        if band == self.band {
            return None;
        }
        self.band = band;
        Some(match band {
            Band::Normal => format!("thermal: base at {t:.0} °C, Trim's force back to full"),
            Band::Warm => format!("thermal: base warm ({t:.0} °C), Trim's force at {:.0}%", target * 100.0),
            Band::Hot => format!("thermal: base hot ({t:.0} °C), Trim's force stopped until it cools below {:.0} °C", l.stop_at - COOL_MARGIN),
        })
    }

    /// The factor for Trim's force now (1 when never read).
    pub fn scale(&self) -> f64 {
        if self.started { self.applied } else { 1.0 }
    }

    /// What the Force page says (None when there's nothing to say).
    pub fn note(&self, handed_over: bool, l: &ThermalLimits) -> Option<String> {
        let l = l.checked();
        let t = self.temp?;
        if self.stale {
            return Some(format!("Base temperature not read for over {STALE:.0} s ({t:.0} °C last): Trim's force left as it was."));
        }
        let who = |s: String| if handed_over { format!("{s} DCS drives the force now; Trim can't ease it.") } else { s };
        match self.band {
            Band::Normal => None,
            Band::Warm => Some(who(format!("Base warm ({t:.0} °C): Trim's force at {:.0}%.", factor(t, &l).max(0.5) * 100.0))),
            Band::Hot => Some(who(format!("Base hot ({t:.0} °C): Trim's force stopped until it cools below {:.0} °C.", l.stop_at - COOL_MARGIN))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_then_a_linear_fade_to_half_then_stop() {
        let l = ThermalLimits::default();
        assert_eq!(factor(31.0, &l), 1.0);
        assert_eq!(factor(45.0, &l), 1.0);
        assert!((factor(50.0, &l) - 0.75).abs() < 1e-12);
        assert!((factor(52.0, &l) - 0.65).abs() < 1e-12, "the parent's example");
        assert_eq!(factor(55.0, &l), 0.5);
        assert_eq!(factor(58.0, &l), 0.5);
        assert_eq!(factor(60.0, &l), 0.0);
        assert_eq!(factor(f64::NAN, &l), 1.0);
    }

    #[test]
    fn bands_with_a_cooling_margin_falling_at_once_rising_slowly() {
        let l = ThermalLimits::default();
        let mut th = Thermal::default();
        assert!(th.update(Some(31.0), Some(1.0), true, 0.01, &l).is_none());
        assert_eq!(th.scale(), 1.0);
        let line = th.update(Some(52.0), Some(1.0), true, 0.01, &l).unwrap();
        assert!(line.contains("warm (52 °C)") && line.contains("65%"), "{line}");
        assert!((th.scale() - 0.65).abs() < 1e-12, "falls at once");
        assert_eq!(th.note(false, &l).unwrap(), "Base warm (52 °C): Trim's force at 65%.");
        assert!(th.update(Some(61.0), Some(1.0), true, 0.01, &l).unwrap().contains("stopped"));
        assert_eq!(th.scale(), 0.0);
        // 59 °C: still stopped (back only below 58)
        assert!(th.update(Some(59.0), Some(1.0), true, 0.01, &l).is_none());
        assert_eq!(th.scale(), 0.0);
        assert_eq!(th.update(Some(57.0), Some(1.0), true, 0.01, &l).map(|_| th.band), Some(Band::Warm));
        // rising: no faster than RISE_RATE a second
        let before = th.scale();
        th.update(Some(57.0), Some(1.0), true, 0.1, &l);
        assert!((th.scale() - before - RISE_RATE * 0.1).abs() < 1e-12);
        for _ in 0..200 {
            th.update(Some(40.0), Some(1.0), true, 0.1, &l);
        }
        assert_eq!((th.band, th.scale()), (Band::Normal, 1.0));
    }

    #[test]
    fn a_stale_reading_changes_nothing_but_says_so() {
        let l = ThermalLimits::default();
        let mut th = Thermal::default();
        th.update(Some(52.0), Some(1.0), true, 0.01, &l);
        let f = th.scale();
        // 40 s old, and now reading 62: force left as it was
        assert!(th.update(Some(62.0), Some(40.0), true, 0.01, &l).is_none());
        assert_eq!(th.scale(), f);
        assert!(th.stale);
        assert!(th.note(false, &l).unwrap().starts_with("Base temperature not read for over 30 s"));
        // never read: full force, nothing to say
        let mut th = Thermal::default();
        th.update(None, None, true, 0.01, &l);
        assert_eq!((th.scale(), th.note(false, &l)), (1.0, None));
    }

    #[test]
    fn under_dcs_only_a_warning() {
        let l = ThermalLimits::default();
        let mut th = Thermal::default();
        th.update(Some(56.0), Some(1.0), false, 0.01, &l);
        assert!(th.note(true, &l).unwrap().contains("DCS drives the force now"));
    }

    #[test]
    fn nonsense_limits_fall_back_to_the_defaults() {
        let bad = ThermalLimits { full_below: 60.0, half_at: 50.0, stop_at: f64::NAN };
        assert_eq!(bad.checked(), ThermalLimits::default());
    }
}
