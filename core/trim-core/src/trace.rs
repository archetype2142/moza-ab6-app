//! The live force graph: the last 10 s of Trim's force on roll and pitch, sampled at 30 Hz into fixed rings (no
//! allocation in the feel tick), and what's making the force right now, by source. Screens read it with
//! `Core::force_trace()` at their own pace (the Force page polls at 30 Hz while it's open).
//!
//! The sources are trim-feel's `FeelOutput::sources` (they add up to the force before the envelope), scaled by the
//! envelope and the thermal factor, so they add up to the force shown.

use crate::api::{ForceSource, ForceTrace};

/// 10 s at 30 Hz.
pub const LEN: usize = 300;
pub const PERIOD: f64 = 1.0 / 30.0;

/// The rows of the breakdown, in order.
pub const SOURCES: [&str; 10] = [
    "Spring & trim hold", "Stall buffet & shaker", "Ground", "Engine", "Air loads", "Turbulence", "Weapons", "Rotor",
    "DCS", "Recorded sim force",
];

pub struct Trace {
    roll: [f32; LEN],
    pitch: [f32; LEN],
    /// The next slot to write.
    head: usize,
    filled: usize,
    last: f64,
    /// The latest breakdown, [x, y] per row of `SOURCES`.
    now: [[f32; 2]; SOURCES.len()],
}

impl Default for Trace {
    fn default() -> Self {
        Trace { roll: [0.0; LEN], pitch: [0.0; LEN], head: 0, filled: 0, last: f64::NEG_INFINITY, now: [[0.0; 2]; SOURCES.len()] }
    }
}

fn f(v: f64) -> f32 {
    if v.is_finite() { v.clamp(-4.0, 4.0) as f32 } else { 0.0 }
}

impl Trace {
    /// One feel tick: keeps a sample every `PERIOD`. `k` scales the sources to what went out (envelope × thermal
    /// factor).
    pub fn tick(&mut self, now: f64, force: [f64; 2], out: &trim_feel::FeelOutput, k: f64) {
        if now - self.last < PERIOD {
            return;
        }
        // keep the 30 Hz cadence on average (the feel tick's 4 ms doesn't divide it), restart it after a gap
        self.last = if now - self.last < 2.0 * PERIOD { self.last + PERIOD } else { now };
        self.roll[self.head] = f(force[0]);
        self.pitch[self.head] = f(force[1]);
        self.head = (self.head + 1) % LEN;
        self.filled = (self.filled + 1).min(LEN);
        let src = &out.sources;
        let v = |x: trim_feel::V2| [f(x.x * k), f(x.y * k)];
        self.now = [
            v(src.spring + src.hold),
            v(src.stall),
            v(src.ground),
            v(src.engine),
            v(src.aero),
            v(src.turbulence),
            v(src.weapons),
            v(src.rotor),
            v(src.dcs),
            v(src.other),
        ];
    }

    /// Oldest first.
    pub fn read(&self) -> ForceTrace {
        let start = (self.head + LEN - self.filled) % LEN;
        let idx = (0..self.filled).map(|i| (start + i) % LEN);
        ForceTrace {
            period: PERIOD,
            roll: idx.clone().map(|i| self.roll[i]).collect(),
            pitch: idx.map(|i| self.pitch[i]).collect(),
            sources: SOURCES
                .iter()
                .zip(self.now)
                .map(|(name, [x, y])| ForceSource { name: name.to_string(), x: x as f64, y: y as f64 })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A quiet tick's output (FeelOutput has no Default).
    fn blank() -> trim_feel::FeelOutput {
        trim_feel::Feel::new(1).tick(&trim_feel::FeelInput::default())
    }

    #[test]
    fn keeps_the_last_ten_seconds_at_30_hz_oldest_first() {
        let mut t = Trace::default();
        let out = blank();
        // 12 s of 250 Hz ticks
        for i in 0..3000 {
            let now = i as f64 * 0.004;
            t.tick(now, [now / 10.0, -now / 10.0], &out, 1.0);
        }
        let r = t.read();
        assert_eq!(r.roll.len(), LEN);
        assert!(r.roll.windows(2).all(|w| w[1] > w[0]), "oldest first");
        assert!((r.roll[LEN - 1] as f64 - 1.1996).abs() < 0.01, "the newest is now: {}", r.roll[LEN - 1]);
        assert!((r.roll[0] as f64 - 0.2).abs() < 0.01, "the oldest is 10 s back: {}", r.roll[0]);
        assert_eq!(r.pitch[0], -r.roll[0]);
        assert_eq!(r.sources.len(), SOURCES.len());
    }

    #[test]
    fn the_breakdown_follows_the_sources_and_never_carries_a_nan() {
        let mut t = Trace::default();
        let mut out = blank();
        out.sources.stall = trim_feel::V2::new(0.1, 0.3);
        out.sources.spring = trim_feel::V2::new(0.2, 0.0);
        out.sources.hold = trim_feel::V2::new(0.1, -0.3);
        out.sources.turbulence = trim_feel::V2::new(f64::NAN, 0.0);
        out.sources.dcs = trim_feel::V2::new(0.05, 0.0);
        t.tick(1.0, [f64::NAN, 0.5], &out, 0.5);
        let r = t.read();
        let row = |n: &str| r.sources.iter().find(|s| s.name == n).unwrap().clone();
        assert!((row("Stall buffet & shaker").y - 0.15).abs() < 1e-6, "scaled by k");
        assert!((row("Spring & trim hold").x - 0.15).abs() < 1e-6 && (row("Spring & trim hold").y + 0.15).abs() < 1e-6);
        assert!((row("DCS").x - 0.025).abs() < 1e-6);
        assert_eq!(row("Turbulence").x, 0.0, "NaN shown as 0");
        assert_eq!(r.roll, vec![0.0]);
    }
}
