//! Golden comparison: a recording's outputs (what Swift, or an earlier trim-feel, produced) against a replay.
//!
//! - Deterministic outputs (no random draw anywhere in their history) must match within `det` (1e-6):
//!   `hold`, `dcs`, whether `sim_force` is null, and the parts `held`, `buffet`, `hum`, `jolt`.
//! - Outputs with random noise in them are compared by RMS per window (1 s), within `rms` (5%) of the larger
//!   (`Tolerance::default`, for a replay with the same RNG; see `independent_noise` for Swift against Rust):
//!   `stream`, `sim_force`, and the parts `bumps`, `effects`, `airframe`, `rattle`, `log_total`, `total`.

use crate::format::{Out, Recording};
use crate::runner::Step;
use std::collections::BTreeMap;

/// (`controls`, `shaker` and `wheels` are Trim's own MSFS effects; recordings made before them lack the keys, which
/// are then skipped.)
pub const DETERMINISTIC_PARTS: &[&str] = &["held", "buffet", "hum", "jolt", "controls", "shaker", "wheels", "rotor", "aero"];
pub const RANDOM_PARTS: &[&str] = &["bumps", "effects", "airframe", "rattle", "log_total", "total"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerance {
    /// Absolute, per component, for the deterministic outputs.
    pub det: f64,
    /// Window length for the RMS comparison, seconds.
    pub window: f64,
    /// Relative RMS difference allowed per window (of the larger RMS).
    pub rms: f64,
    /// Below this RMS (in both) a window passes: there's nothing to compare.
    pub rms_floor: f64,
    /// Windows with fewer samples are skipped (the ragged end of a recording).
    pub min_samples: usize,
    /// Windows per comparison: their RMS ratios are averaged (geometric mean) before the `rms` test. 1 = each
    /// window on its own.
    pub group: usize,
}

impl Default for Tolerance {
    /// The plan's numbers: 1e-6, and 5% RMS per 1 s window.
    fn default() -> Tolerance {
        Tolerance { det: 1e-6, window: 1.0, rms: 0.05, rms_floor: 1e-4, min_samples: 10, group: 1 }
    }
}

impl Tolerance {
    /// For noise from two different random sources (Swift's `Double.random` against trim-feel's seeded RNG). The
    /// noise processes are short-correlated (8–30 ms), so two independent draws of the same process differ by ~20%
    /// RMS in a 1 s window (up to 50% where the noise is faint), and a window that straddles a change of level (the
    /// DCS relay starting, the wheels leaving the runway) is decided by its short loud part. So: RMS per 1 s window
    /// as planned, then the geometric mean of the ratios over 5 windows, within 30%. Measured on the synthetic
    /// recordings: no failure in 30 seeds each, and 1.5× the noise still fails nearly every group. The
    /// deterministic outputs keep 1e-6.
    pub fn independent_noise() -> Tolerance {
        Tolerance { det: 1e-6, window: 1.0, rms: 0.30, rms_floor: 1e-4, min_samples: 10, group: 5 }
    }

    /// Same seed, same engine: everything must match (the synthetic goldens).
    pub fn exact() -> Tolerance {
        Tolerance { det: 1e-9, window: 1.0, rms: 1e-9, rms_floor: 0.0, min_samples: 1, group: 1 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DetFailure {
    pub index: usize,
    pub t: f64,
    pub key: String,
    pub recorded: Option<[f64; 2]>,
    pub replayed: Option<[f64; 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowResult {
    pub key: String,
    pub start: f64,
    pub samples: usize,
    pub recorded: f64,
    pub replayed: f64,
    /// How far apart, as a fraction of the larger: 1 − e^−|mean ln(replayed/recorded)| over the group's windows.
    pub rel: f64,
    pub pass: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub compared_lines: usize,
    /// Largest deterministic error seen per key.
    pub det_max: BTreeMap<String, f64>,
    pub det_failures: Vec<DetFailure>,
    pub windows: Vec<WindowResult>,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.det_failures.is_empty() && self.windows.iter().all(|w| w.pass)
    }
    pub fn failed_windows(&self) -> impl Iterator<Item = &WindowResult> {
        self.windows.iter().filter(|w| !w.pass)
    }
    /// A short human summary.
    pub fn summary(&self) -> String {
        let mut s = format!("{} lines compared: {}\n", self.compared_lines, if self.passed() { "PASS" } else { "FAIL" });
        for (k, e) in &self.det_max {
            s += &format!("  {k:<10} max error {e:.3e}\n");
        }
        let mut by_key: BTreeMap<&str, (usize, usize, f64)> = BTreeMap::new();
        for w in &self.windows {
            let e = by_key.entry(&w.key).or_default();
            e.0 += 1;
            e.1 += (!w.pass) as usize;
            e.2 = e.2.max(w.rel);
        }
        for (k, (n, bad, worst)) in by_key {
            s += &format!("  {k:<10} {n} windows, {bad} over, worst {:.1}%\n", worst * 100.0);
        }
        for f in self.det_failures.iter().take(10) {
            s += &format!("  line {} t {:.3} {}: recorded {:?} replayed {:?}\n", f.index + 1, f.t, f.key, f.recorded, f.replayed);
        }
        s
    }
}

fn vec_err(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

/// The (key, value) pairs a line recorded, split by class. `None` value = recorded as null.
fn det_values(o: &Out) -> Vec<(String, Option<[f64; 2]>)> {
    let mut v = vec![];
    if let Some(h) = o.hold {
        v.push(("hold".into(), Some(h)));
    }
    if let Some(d) = o.dcs {
        v.push(("dcs".into(), d));
    }
    for k in DETERMINISTIC_PARTS {
        if let Some(p) = o.parts.get(*k) {
            v.push((format!("parts.{k}"), Some(*p)));
        }
    }
    v
}

fn random_values(o: &Out) -> Vec<(String, [f64; 2])> {
    let mut v = vec![];
    if let Some(s) = o.stream {
        v.push(("stream".into(), s));
    }
    if let Some(Some(s)) = o.sim_force {
        v.push(("sim_force".into(), s));
    }
    for k in RANDOM_PARTS {
        if let Some(p) = o.parts.get(*k) {
            v.push((format!("parts.{k}"), *p));
        }
    }
    v
}

/// Compares the recording's outputs with a replay of it (`runner::replay`).
pub fn compare(rec: &Recording, steps: &[Step], tol: Tolerance) -> Report {
    let mut r = Report::default();
    // key → (recorded, replayed) samples per window
    // (samples, recorded Σv², replayed Σv², samples where either side is non-zero)
    let mut sums: BTreeMap<(String, i64), (usize, f64, f64, usize)> = BTreeMap::new();
    let t0 = rec.lines.first().map(|l| l.t).unwrap_or(0.0);
    for s in steps {
        let Some(want) = rec.lines[s.index].out.as_ref() else { continue };
        r.compared_lines += 1;
        let got_det: BTreeMap<String, Option<[f64; 2]>> = det_values(&s.out).into_iter().collect();
        for (k, w) in det_values(want) {
            let Some(g) = got_det.get(&k).copied() else { continue };
            let err = match (w, g) {
                (Some(a), Some(b)) => vec_err(a, b),
                (None, None) => 0.0,
                _ => f64::INFINITY,
            };
            let m = r.det_max.entry(k.clone()).or_insert(0.0);
            *m = m.max(err);
            if err > tol.det {
                r.det_failures.push(DetFailure { index: s.index, t: s.t, key: k, recorded: w, replayed: g });
            }
        }
        // sim_force null-ness is deterministic
        if let (Some(w), Some(g)) = (want.sim_force, s.out.sim_force) {
            if w.is_some() != g.is_some() {
                r.det_failures.push(DetFailure { index: s.index, t: s.t, key: "sim_force (null)".into(), recorded: w, replayed: g });
            }
        }
        let got_rand: BTreeMap<String, [f64; 2]> = random_values(&s.out).into_iter().collect();
        let win = ((s.t - t0) / tol.window).floor() as i64;
        for (k, w) in random_values(want) {
            let Some(g) = got_rand.get(&k) else { continue };
            let e = sums.entry((k, win)).or_default();
            e.0 += 1;
            e.1 += w[0] * w[0] + w[1] * w[1];
            e.2 += g[0] * g[0] + g[1] * g[1];
            e.3 += (w != [0.0, 0.0] || *g != [0.0, 0.0]) as usize;
        }
    }
    // a key's fullest window, to skip the ragged ends (a window half the length has twice the spread)
    let mut fullest: BTreeMap<String, usize> = BTreeMap::new();
    for ((key, _), (n, ..)) in &sums {
        let e = fullest.entry(key.clone()).or_default();
        *e = (*e).max(*n);
    }
    // per window: RMS each side; then per group of windows, the geometric mean of their RMS ratios, so each
    // window counts the same however loud (a level change inside a long window would let its loud part decide)
    struct Group {
        start: f64,
        n: usize,
        a2: f64,
        b2: f64,
        logs: Vec<f64>,
        lopsided: bool,
    }
    let mut groups: BTreeMap<(String, i64), Group> = BTreeMap::new();
    let per = tol.group.max(1) as i64;
    for ((key, win), (n, a, b, active)) in sums {
        // the ragged ends, too few samples, or noise on for under half the window (too little of it for an RMS;
        // a window silent on both sides still counts, and passes)
        if n * 2 < fullest[&key] || n < tol.min_samples || (active > 0 && active * 2 < n) {
            continue;
        }
        let (ra, rb) = ((a / n as f64).sqrt(), (b / n as f64).sqrt());
        let g = groups.entry((key, win.div_euclid(per))).or_insert(Group {
            start: t0 + (win.div_euclid(per) * per) as f64 * tol.window, n: 0, a2: 0.0, b2: 0.0, logs: vec![], lopsided: false,
        });
        g.n += n;
        g.a2 += a;
        g.b2 += b;
        if ra.max(rb) >= tol.rms_floor && ra.max(rb) > 0.0 {
            if ra == 0.0 || rb == 0.0 {
                g.lopsided = true;
            } else {
                g.logs.push((rb / ra).ln());
            }
        }
    }
    for ((key, _), g) in groups {
        let rel = if g.lopsided {
            1.0
        } else if g.logs.is_empty() {
            0.0
        } else {
            1.0 - (-(g.logs.iter().sum::<f64>() / g.logs.len() as f64).abs()).exp()
        };
        let (ra, rb) = ((g.a2 / g.n as f64).sqrt(), (g.b2 / g.n as f64).sqrt());
        r.windows.push(WindowResult { key, start: g.start, samples: g.n, recorded: ra, replayed: rb, rel, pass: rel <= tol.rms });
    }
    r
}

/// Replays a recording with `seed` and compares (the whole golden test in one call).
pub fn check(rec: &Recording, seed: u64, tol: Tolerance) -> Report {
    let steps = crate::runner::replay(rec, seed);
    compare(rec, &steps, tol)
}
