//! The Mac app's flight recordings (Sources/Model+Record.swift, ~/Library/Logs/Trim/recordings/*.jsonl): the
//! format the recordings in core-plan §2 are made in. One JSON object per line, `k` says which:
//!
//! ```text
//! cfg   {t, feel, simFeel, aircraft}      at the start and whenever a setting changes
//! sim   {t, obj}                          each packet SimLink took in, as it arrived (status packets too)
//! ffb   {t, o}                            each DCS force line, as it arrived
//! tick  {t, dt, pos, raw, trim, trimmed, on, halted, live, sim, dcs, out, hold, env}   one per tickForce (~120 Hz)
//! ```
//!
//! `tick.sim` is the `simForce` FlightSim made on its own timer (the latest, not one made on that tick), so the
//! replay checks two things separately:
//! - **the mixer, exactly**: each tick runs `tickForce` (`Feel::hold_step_with`) with the recorded dt, stick, trim,
//!   flags and the recorded `sim` and `dcs` forces; `out`, `hold` and `env` must match within 1e-6. The DCS
//!   synthesis (`DcsFfb`, fed the `ffb` lines) is compared with the recorded `dcs` within 1e-3 (the Swift stamps
//!   effects with its own clock a few microseconds after the line's `t`, which moves a periodic effect's phase).
//! - **the flight force, statistically**: FlightSim (`Feel::flight_step`) runs once per tick on the packets as they
//!   arrived, and its force is compared with the recorded `sim`: whether there is one, its slow part (the mean
//!   per 0.5 s: springs, G, the autopilot's push, thumps) within 0.02, and its fast part (what's left: buffet, hum,
//!   noise) by RMS per 5 s window within 20%. Swift's `randn()` is unseeded and its timer runs apart from the mixer,
//!   so nothing finer is possible.
//!
//! A recording starts wherever the user switched it on, so the mixer's state is taken from the recording: the
//! envelope and stick on the first tick, and the trim hold's integral solved from the recorded hold once the stick
//! speed has settled (`warmup`, 0.5 s). Ticks inside the warm-up aren't compared.

use crate::format::ReadError;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use trim_feel::{Feel, FeelInput, FeelSettings, MixFixed, SimFeel, V2};
use trim_proto::Message;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Cfg {
    pub t: f64,
    #[serde(default)]
    pub feel: FeelSettings,
    #[serde(default, rename = "simFeel")]
    pub sim_feel: SimFeel,
    #[serde(default)]
    pub aircraft: String,
    /// "Stick follows sim trim" (trim-core's recorder; the Swift has none, so absent = off).
    #[serde(default, rename = "trimFollow")]
    pub trim_follow: bool,
    /// Its ratio, 0…1 (absent = 1, "Full").
    #[serde(default = "one", rename = "trimFollowRatio")]
    pub trim_follow_ratio: f64,
    /// trim-core's recorder: `FeelOptions` with its own snake_case keys (absent: the defaults).
    #[serde(default)]
    pub options: Option<trim_feel::FeelOptions>,
}

fn one() -> f64 {
    1.0
}

/// One `tickForce` sample.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Tick {
    pub t: f64,
    pub dt: f64,
    /// Travel-shaped stick, −1…1, +right, +back.
    pub pos: [f64; 2],
    #[serde(default)]
    pub raw: [f64; 2],
    #[serde(default)]
    pub trim: [f64; 2],
    #[serde(default)]
    pub trimmed: bool,
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub halted: bool,
    #[serde(default)]
    pub live: bool,
    /// FlightSim's latest `simForce`, before the clamp; None when nil.
    #[serde(default)]
    pub sim: Option<[f64; 2]>,
    /// DCS's synthesised force; None when nil.
    #[serde(default)]
    pub dcs: Option<[f64; 2]>,
    /// The stream force after the ±0.9 clamp and the envelope (`f`).
    pub out: [f64; 2],
    /// The trim hold's torque (`hf`).
    pub hold: [f64; 2],
    pub env: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SwiftLine {
    Cfg(Cfg),
    /// A packet as SimLink received it (telemetry, the agent's status, games…).
    Sim { t: f64, obj: Value },
    /// A DCS force line as it arrived.
    Ffb { t: f64, o: Value },
    Tick(Tick),
}

impl SwiftLine {
    pub fn t(&self) -> f64 {
        match self {
            SwiftLine::Cfg(c) => c.t,
            SwiftLine::Sim { t, .. } | SwiftLine::Ffb { t, .. } => *t,
            SwiftLine::Tick(k) => k.t,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwiftRecording {
    /// In time order (the recorder writes from several threads; `t` sorts them).
    pub lines: Vec<SwiftLine>,
    /// Lines with a `k` this reader doesn't know (skipped).
    pub unknown: usize,
}

impl SwiftRecording {
    pub fn ticks(&self) -> impl Iterator<Item = &Tick> {
        self.lines.iter().filter_map(|l| if let SwiftLine::Tick(k) = l { Some(k) } else { None })
    }
}

/// True when the text looks like the Mac app's recorder wrote it (no trim-replay header; `cfg` lines or tick
/// lines with `pos`).
pub fn is_swift_recording(text: &str) -> bool {
    for s in text.lines().map(str::trim).filter(|s| !s.is_empty() && !s.starts_with('#')).take(50) {
        let Ok(v) = serde_json::from_str::<Value>(s) else { return false };
        if v.get("trim_replay").is_some() {
            return false;
        }
        match v.get("k").and_then(Value::as_str) {
            Some("cfg") => return true,
            Some("tick") if v.get("pos").is_some() => return true,
            Some("sim") if v.get("obj").is_some() => return true,
            Some("ffb") if v.get("o").is_some() => return true,
            _ => {}
        }
    }
    false
}

pub fn read_swift(text: &str) -> Result<SwiftRecording, ReadError> {
    let mut rec = SwiftRecording::default();
    for (n, raw) in text.lines().enumerate() {
        let s = raw.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let err = |e: serde_json::Error| ReadError { line: n + 1, message: e.to_string() };
        let v: Value = serde_json::from_str(s).map_err(err)?;
        let t = v.get("t").and_then(Value::as_f64).unwrap_or(0.0);
        let line = match v.get("k").and_then(Value::as_str) {
            Some("cfg") => SwiftLine::Cfg(serde_json::from_value(v).map_err(err)?),
            Some("tick") => SwiftLine::Tick(serde_json::from_value(v).map_err(err)?),
            Some("sim") => SwiftLine::Sim { t, obj: v.get("obj").cloned().unwrap_or(Value::Null) },
            Some("ffb") => SwiftLine::Ffb { t, o: v.get("o").cloned().unwrap_or(Value::Null) },
            _ => {
                rec.unknown += 1;
                continue;
            }
        };
        rec.lines.push(line);
    }
    // stable: lines with the same t keep the file's order
    rec.lines.sort_by(|a, b| a.t().total_cmp(&b.t()));
    Ok(rec)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwiftTolerance {
    /// out, hold, env
    pub mixer: f64,
    pub dcs: f64,
    /// Seconds from the first tick before comparing (the mixer's state settles).
    pub warmup: f64,
    /// Window for the flight force's slow part, seconds, and the allowed difference of its mean per axis.
    pub slow_window: f64,
    pub slow: f64,
    /// Plus this many times the window's own noise (the RMS of what's left after its mean): two independent noise
    /// draws don't average to the same mean in a short window.
    pub slow_noise: f64,
    /// Seconds after the start (and after the trim point last moved) before the trim hold is compared: its glide
    /// toward a new trim point takes up to ~2 s and isn't in the recording.
    pub hold_settle: f64,
    /// Window for the fast part's RMS, seconds, the allowed relative difference, and the floor below which a
    /// window passes.
    pub fast_window: f64,
    pub fast: f64,
    pub fast_floor: f64,
    /// Allowed fraction of ticks where one side has a flight force and the other none (timer phase at the edges).
    pub presence: f64,
}

impl Default for SwiftTolerance {
    fn default() -> SwiftTolerance {
        SwiftTolerance { mixer: 1e-6, dcs: 1e-3, warmup: 0.5, slow_window: 1.0, slow: 0.02, slow_noise: 0.8,
                         hold_settle: 2.1, fast_window: 5.0, fast: 0.20,
                         fast_floor: 1e-3, presence: 0.02 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TickFailure {
    pub t: f64,
    pub key: &'static str,
    pub recorded: Option<[f64; 2]>,
    pub replayed: Option<[f64; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwiftReport {
    pub ticks: usize,
    pub compared: usize,
    pub packets: usize,
    pub status_packets: usize,
    pub ffb_lines: usize,
    pub mixer_max: BTreeMap<&'static str, f64>,
    pub mixer_failures: Vec<TickFailure>,
    pub mixer_failed: usize,
    /// Ticks whose trim hold was compared (after `hold_settle`).
    pub hold_compared: usize,
    pub dcs_compared: usize,
    pub dcs_max: f64,
    pub dcs_failed: usize,
    /// The DCS comparison started at a `device reset` (else at the start: effects made before the recording
    /// began would be missing, and the recorded force is what gets mixed either way).
    pub dcs_from_reset: bool,
    /// Ticks where the recorded `live` differs from the replay's.
    pub live_mismatch: usize,
    /// Ticks where exactly one side had a flight force.
    pub presence_mismatch: usize,
    /// Demo ticks (a force while not live): not compared with the flight.
    pub demo_ticks: usize,
    pub flight_compared: usize,
    /// (window start, recorded mean, replayed mean) for the slow windows over tolerance.
    pub slow_failures: Vec<(f64, [f64; 2], [f64; 2])>,
    pub slow_windows: usize,
    /// The largest mean difference, scaled to `slow` (the tolerance without noise).
    pub slow_max: f64,
    /// The largest mean difference as a fraction of what its window allows.
    pub slow_worst: f64,
    /// (window start, recorded RMS, replayed RMS) for the fast windows over tolerance.
    pub fast_failures: Vec<(f64, f64, f64)>,
    pub fast_windows: usize,
    pub fast_worst: f64,
    presence_limit: f64,
}

impl SwiftReport {
    pub fn mixer_passed(&self) -> bool {
        self.mixer_failed == 0
    }
    pub fn dcs_passed(&self) -> bool {
        self.dcs_failed == 0
    }
    pub fn flight_passed(&self) -> bool {
        self.slow_failures.is_empty() && self.fast_failures.is_empty()
            && (self.presence_mismatch as f64) <= self.presence_limit * self.compared.max(1) as f64
    }
    pub fn passed(&self) -> bool {
        self.mixer_passed() && self.dcs_passed() && self.flight_passed()
    }
    pub fn summary(&self) -> String {
        let ok = |b: bool| if b { "PASS" } else { "FAIL" };
        let mut s = format!("{} ticks ({} compared after the warm-up), {} packets (+{} status), {} DCS lines: {}\n",
                            self.ticks, self.compared, self.packets, self.status_packets, self.ffb_lines, ok(self.passed()));
        s += &format!("  mixer  {}: {} failed, hold compared on {};", ok(self.mixer_passed()), self.mixer_failed, self.hold_compared);
        for (k, e) in &self.mixer_max {
            s += &format!(" {k} {e:.1e}");
        }
        s += &format!("\n  dcs    {}: {} compared{}, max error {:.1e}, {} failed\n", ok(self.dcs_passed()), self.dcs_compared,
                      if self.dcs_from_reset { " from a reset" } else { "" }, self.dcs_max, self.dcs_failed);
        s += &format!("  flight {}: {} ticks; presence differs on {}, live on {}, {} demo ticks skipped\n", ok(self.flight_passed()),
                      self.flight_compared, self.presence_mismatch, self.live_mismatch, self.demo_ticks);
        s += &format!("         slow: {} windows, {} over, worst at {:.0}% of its allowance\n", self.slow_windows, self.slow_failures.len(), self.slow_worst * 100.0);
        s += &format!("         fast: {} windows, {} over, worst {:.1}%\n", self.fast_windows, self.fast_failures.len(), self.fast_worst * 100.0);
        for f in self.mixer_failures.iter().take(8) {
            s += &format!("  t {:.3} {}: recorded {:?} replayed {:?}\n", f.t, f.key, f.recorded, f.replayed);
        }
        s
    }
}

fn err2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

/// Replays a Mac app recording through `Feel::new(seed)` and compares (see the module doc).
pub fn check_swift(rec: &SwiftRecording, seed: u64, tol: SwiftTolerance) -> SwiftReport {
    let mut r = SwiftReport { presence_limit: tol.presence, ..SwiftReport::default() };
    let mut feel = Feel::new(seed);
    let mut i = FeelInput { feel_sim: true, ap_moves_stick: true, connected: true, ..FeelInput::default() };
    let mut ingest = trim_link::Ingest::new();
    let mut latest_at: Option<f64> = None;
    let mut first: Option<f64> = None;
    let mut hold_ready = false;
    let mut trim_since = f64::NEG_INFINITY;
    let mut last_trim: Option<[f64; 2]> = None;
    let mut dcs_from: Option<f64> = None;
    let mut saw_reset = false;
    // flight samples: (t, recorded, replayed)
    let mut flight: Vec<(f64, V2, V2)> = vec![];

    for line in &rec.lines {
        match line {
            SwiftLine::Cfg(c) => {
                i.settings = c.feel;
                i.profile = c.sim_feel;
                i.trim_follow = c.trim_follow;
                i.trim_follow_ratio = c.trim_follow_ratio;
                i.options = c.options.unwrap_or_default();
            }
            SwiftLine::Sim { t, obj } => {
                let bytes = serde_json::to_vec(obj).unwrap_or_default();
                for m in trim_proto::decode_packet(&bytes) {
                    match m {
                        Message::Telemetry(tel) => {
                            if let Some(tel) = ingest.accept(*t, tel) {
                                i.sim = Some(tel.sim);
                                latest_at = Some(*t);
                                r.packets += 1;
                            }
                        }
                        Message::HostStatus(_) => r.status_packets += 1,
                        _ => {}
                    }
                }
            }
            SwiftLine::Ffb { t, o } => {
                let bytes = serde_json::to_vec(o).unwrap_or_default();
                for m in trim_proto::decode_packet(&bytes) {
                    if let Message::Ffb(op) = m {
                        if !saw_reset && o.get("op").and_then(Value::as_str) == Some("device") && o.get("cmd").and_then(Value::as_str) == Some("reset") {
                            saw_reset = true;
                            dcs_from = Some(*t);
                        }
                        feel.apply_ffb(*t, &op);
                        r.ffb_lines += 1;
                    }
                }
            }
            SwiftLine::Tick(k) => {
                r.ticks += 1;
                i.t = k.t;
                i.dt = k.dt;
                i.stick = k.pos;
                i.stick_raw = k.raw;
                i.trim_point = k.trim;
                i.force_on = k.on;
                i.halted = k.halted;
                i.sim_fresh = latest_at.map(|a| k.t - a < 0.6).unwrap_or(false);
                // FlightSim, on the packets as they came
                feel.flight_step(&i);
                let (ours, _) = feel.last_flight();
                let live_ours = feel.live_now();
                // the mixer, exactly
                let o = feel.hold_step_with(&i, Some(MixFixed { dt: Some(k.dt), sim_force: k.sim, live_now: k.live, dcs: Some(k.dcs) }));
                let t0 = *first.get_or_insert(k.t);
                if last_trim != Some(k.trim) {
                    last_trim = Some(k.trim);
                    trim_since = k.t;
                }
                if r.ticks == 1 {
                    // take the mixer's state from the recording
                    let h = feel.hold_state_mut();
                    h.envelope = k.env;
                    h.last_pos = k.pos.into();
                    h.vel = V2::default();
                    h.last_time = k.t;
                    h.target = if k.trimmed { k.trim.into() } else { V2::default() };
                    h.streaming = k.env > 0.0;
                    continue;
                }
                if k.t - t0 < tol.warmup {
                    continue;
                }
                // the trim hold: once its target has surely glided to the trim point (or back to centre), take the
                // integral from the recorded hold: hf/env = target·0.3 + err·0.75 + I − vel·0.12
                let mut check_hold = hold_ready;
                if !hold_ready && k.t - t0.max(trim_since) >= tol.hold_settle {
                    let h = feel.hold_state_mut();
                    h.target = if k.trimmed { k.trim.into() } else { V2::default() };
                    if !k.trimmed {
                        hold_ready = true;
                    } else if k.env > 0.01 {
                        let pre = V2::from(k.hold) * (1.0 / k.env);
                        let err = h.target - V2::from(k.pos);
                        let i = pre - h.target * 0.3 - err * 0.75 + h.vel * 0.12;
                        if pre.x.abs() < 0.6 - 1e-9 && pre.y.abs() < 0.6 - 1e-9 && i.x.abs() <= 0.45 && i.y.abs() <= 0.45 {
                            h.integral = i;
                            hold_ready = true;
                        }
                    }
                }
                r.compared += 1;
                if check_hold {
                    r.hold_compared += 1;
                }
                for (key, rec_v, got) in [("out", k.out, o.stream), ("hold", k.hold, o.hold)] {
                    if key == "hold" && !std::mem::take(&mut check_hold) {
                        continue;
                    }
                    let e = err2(rec_v, got);
                    let m = r.mixer_max.entry(key).or_insert(0.0);
                    *m = m.max(e);
                    if e > tol.mixer {
                        r.mixer_failed += 1;
                        if r.mixer_failures.len() < 50 {
                            r.mixer_failures.push(TickFailure { t: k.t, key, recorded: Some(rec_v), replayed: Some(got) });
                        }
                    }
                }
                let e = (k.env - o.status.envelope).abs();
                let m = r.mixer_max.entry("env").or_insert(0.0);
                *m = m.max(e);
                if e > tol.mixer {
                    r.mixer_failed += 1;
                    if r.mixer_failures.len() < 50 {
                        r.mixer_failures.push(TickFailure { t: k.t, key: "env", recorded: Some([k.env, 0.0]), replayed: Some([o.status.envelope, 0.0]) });
                    }
                }
                // the DCS synthesis
                if dcs_from.map(|f| k.t >= f).unwrap_or(!saw_reset) && (k.dcs.is_some() || o.dcs.is_some()) {
                    r.dcs_compared += 1;
                    let e = match (k.dcs, o.dcs) {
                        (Some(a), Some(b)) => err2(a, b),
                        (None, None) => 0.0,
                        _ => f64::INFINITY,
                    };
                    r.dcs_max = r.dcs_max.max(e);
                    if e > tol.dcs {
                        r.dcs_failed += 1;
                    }
                }
                // the flight force
                if live_ours != k.live {
                    r.live_mismatch += 1;
                }
                match (k.sim, ours) {
                    (Some(_), None) | (None, Some(_)) => {
                        if !k.live && k.sim.is_some() {
                            r.demo_ticks += 1;
                        } else {
                            r.presence_mismatch += 1;
                        }
                    }
                    (Some(a), Some(b)) if k.live => {
                        r.flight_compared += 1;
                        flight.push((k.t, a.into(), b.into()));
                    }
                    _ => {}
                }
            }
        }
    }
    r.dcs_from_reset = saw_reset;
    compare_flight(&mut r, &flight, tol);
    r
}

fn compare_flight(r: &mut SwiftReport, samples: &[(f64, V2, V2)], tol: SwiftTolerance) {
    let Some(t0) = samples.first().map(|s| s.0) else { return };
    // slow: mean per window
    let mut slow: BTreeMap<i64, (usize, V2, V2)> = BTreeMap::new();
    for (t, a, b) in samples {
        let e = slow.entry(((t - t0) / tol.slow_window).floor() as i64).or_default();
        e.0 += 1;
        e.1 += *a;
        e.2 += *b;
    }
    let mean: BTreeMap<i64, (V2, V2)> = slow.iter().filter(|(_, v)| v.0 >= 5)
        .map(|(w, (n, a, b))| (*w, (*a * (1.0 / *n as f64), *b * (1.0 / *n as f64)))).collect();
    // each window's noise: the RMS left after its mean, the larger side
    let mut noise: BTreeMap<i64, (usize, f64, f64)> = BTreeMap::new();
    for (t, a, b) in samples {
        let w = ((t - t0) / tol.slow_window).floor() as i64;
        let Some((ma, mb)) = mean.get(&w) else { continue };
        let e = noise.entry(w).or_default();
        e.0 += 1;
        e.1 += (*a - *ma).length_squared();
        e.2 += (*b - *mb).length_squared();
    }
    for (w, (a, b)) in &mean {
        r.slow_windows += 1;
        let d = (a.x - b.x).abs().max((a.y - b.y).abs());
        let sigma = noise.get(w).map(|(n, x, y)| (x / *n as f64).sqrt().max((y / *n as f64).sqrt())).unwrap_or(0.0);
        let allowed = tol.slow + tol.slow_noise * sigma;
        r.slow_max = r.slow_max.max(d / allowed * tol.slow);
        r.slow_worst = r.slow_worst.max(d / allowed);
        if d > allowed {
            r.slow_failures.push((t0 + *w as f64 * tol.slow_window, a.arr(), b.arr()));
        }
    }
    // fast: what's left after each side's own slow mean, RMS per window
    let mut fast: BTreeMap<i64, (usize, f64, f64)> = BTreeMap::new();
    for (t, a, b) in samples {
        let ws = ((t - t0) / tol.slow_window).floor() as i64;
        let Some((ma, mb)) = mean.get(&ws) else { continue };
        let e = fast.entry(((t - t0) / tol.fast_window).floor() as i64).or_default();
        e.0 += 1;
        e.1 += (*a - *ma).length_squared();
        e.2 += (*b - *mb).length_squared();
    }
    for (w, (n, a, b)) in fast {
        if n < 50 {
            continue;
        }
        r.fast_windows += 1;
        let (ra, rb) = ((a / n as f64).sqrt(), (b / n as f64).sqrt());
        let m = ra.max(rb);
        if m < tol.fast_floor {
            continue;
        }
        let rel = (ra - rb).abs() / m;
        r.fast_worst = r.fast_worst.max(rel);
        if rel > tol.fast {
            r.fast_failures.push((t0 + w as f64 * tol.fast_window, ra, rb));
        }
    }
}

/// Writes a SYNTHETIC recording in the Mac app's format, as its recorder would have written it had Swift run
/// exactly like trim-feel (`Feel::new(seed)` makes every number). `from` drops what comes earlier (seconds after
/// the first line), as a recording switched on mid-flight. For tests of the reader and the comparison only.
pub fn emit_synthetic(rec: &crate::format::Recording, seed: u64, from: f64) -> String {
    use crate::format::Kind;
    use serde_json::json;
    let mut out = String::new();
    let mut push = |v: Value| {
        out.push_str(&serde_json::to_string(&v).expect("json"));
        out.push('\n');
    };
    let mut feel = Feel::new(seed);
    let mut i = crate::runner::initial_input();
    let t_start = rec.lines.first().map(|l| l.t).unwrap_or(0.0);
    let (mut last_t, mut hold_last): (Option<f64>, Option<f64>) = (None, None);
    let mut cfg_sent: Option<(FeelSettings, SimFeel)> = None;
    let mut was_fresh = false;
    let mut seq = 0;
    for l in &rec.lines {
        crate::runner::apply_inputs(&mut i, l);
        i.t = l.t;
        let on = l.t - t_start >= from;
        match l.k {
            Kind::Ffb => {
                let v = l.line.clone().unwrap_or(Value::Null);
                for m in trim_proto::decode_packet(&serde_json::to_vec(&v).unwrap_or_default()) {
                    if let Message::Ffb(op) = m {
                        feel.apply_ffb(l.t, &op);
                    }
                }
                if on {
                    push(json!({"k": "ffb", "t": l.t, "o": v}));
                }
            }
            Kind::Tick => {
                i.dt = l.dt.unwrap_or_else(|| last_t.map(|p| l.t - p).unwrap_or(0.01));
                last_t = Some(l.t);
                let hold_dt = hold_last.map(|p| (l.t - p).min(0.05)).unwrap_or(1.0 / 120.0);
                hold_last = Some(l.t);
                if on && cfg_sent != Some((i.settings, i.profile)) {
                    cfg_sent = Some((i.settings, i.profile));
                    push(json!({"k": "cfg", "t": l.t, "feel": i.settings, "simFeel": i.profile, "aircraft": "synthetic"}));
                }
                // a packet arrives on this line (or the data just came back): SimLink's onPacket
                let packet = (l.sim.is_some() || (i.sim_fresh && !was_fresh)) && i.sim_fresh;
                was_fresh = i.sim_fresh;
                if on && packet {
                    if let Some(d) = &i.sim {
                        seq += 1;
                        let mut obj = json!({"sim": d, "s": 1, "n": seq});
                        if d.source == trim_proto::Source::Dcs {
                            obj["src"] = json!("dcs");
                        }
                        push(json!({"k": "sim", "t": l.t, "obj": obj}));
                    }
                }
                let o = feel.tick(&i);
                if on {
                    let live = o.status.live_now;
                    push(json!({
                        "k": "tick", "t": l.t, "dt": hold_dt, "pos": i.stick, "raw": i.stick_raw, "trim": i.trim_point,
                        "trimmed": trim_feel::hold::is_trimmed(i.trim_point.into(), live), "on": i.force_on,
                        "halted": i.halted, "live": live, "sim": o.sim_force, "dcs": o.dcs, "out": o.stream,
                        "hold": o.hold, "env": o.status.envelope,
                    }));
                }
            }
            Kind::Flight | Kind::Hold => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_recorders_lines_in_time_order() {
        let text = r#"{"k":"cfg","t":10.0,"feel":{"strength":0.4,"spring":0.5,"damper":0.15,"friction":0.05,"inertia":0,"centerX":0,"centerY":0},"simFeel":{"gWeight":0.8,"centring":0.6},"aircraft":"fa18"}
{"k":"tick","t":10.02,"dt":0.0083,"pos":[0.1,-0.2],"raw":[0.12,-0.25],"trim":[0,0],"trimmed":false,"on":true,"halted":false,"live":true,"sim":[0.01,-0.3],"dcs":null,"out":[0.008,-0.24],"hold":[0,0],"env":0.8}
{"k":"sim","t":10.01,"obj":{"sim":{"ias":300,"g":2.1,"gnd":0},"s":5,"n":77}}
{"k":"sim","t":10.015,"obj":{"sim":{"st":"MSFS isn't running"}}}
{"k":"ffb","t":10.03,"o":{"t":"ffb","op":"hb"}}
{"k":"later","t":10.04}
"#;
        assert!(is_swift_recording(text));
        assert!(!is_swift_recording("{\"trim_replay\":1}\n{\"k\":\"tick\",\"t\":1}"));
        let r = read_swift(text).unwrap();
        assert_eq!(r.unknown, 1);
        let ts: Vec<f64> = r.lines.iter().map(SwiftLine::t).collect();
        assert_eq!(ts, vec![10.0, 10.01, 10.015, 10.02, 10.03]);
        let SwiftLine::Cfg(c) = &r.lines[0] else { panic!() };
        assert_eq!((c.feel.strength, c.sim_feel.g_weight, c.sim_feel.centring, c.sim_feel.g_range), (0.4, 0.8, 0.6, 6.5));
        let k = r.ticks().next().unwrap();
        assert_eq!((k.sim, k.dcs, k.env, k.live), (Some([0.01, -0.3]), None, 0.8, true));
        // replaying it: one packet, one status packet skipped, one DCS line
        let rep = check_swift(&r, 1, SwiftTolerance::default());
        assert_eq!((rep.packets, rep.status_packets, rep.ffb_lines, rep.ticks), (1, 1, 1, 1));
        // the Swift's cfg has no trim follow or options: off, and the defaults
        assert!(!c.trim_follow && c.trim_follow_ratio == 1.0 && c.options.is_none());
    }

    #[test]
    fn reads_trim_cores_cfg_extras() {
        let line = r#"{"k":"cfg","t":1.0,"trimFollow":true,"trimFollowRatio":0.2,"options":{"dyn_pressure":false,"travel_shrink":true,"rate_damping":false}}"#;
        let r = read_swift(line).unwrap();
        let SwiftLine::Cfg(c) = &r.lines[0] else { panic!() };
        assert!(c.trim_follow && c.trim_follow_ratio == 0.2);
        assert_eq!(c.options, Some(trim_feel::FeelOptions { dyn_pressure: false, travel_shrink: true, rate_damping: false }));
        // a key missing inside options takes its default
        let r = read_swift(r#"{"k":"cfg","t":1.0,"options":{"travel_shrink":true}}"#).unwrap();
        let SwiftLine::Cfg(c) = &r.lines[0] else { panic!() };
        assert_eq!(c.options, Some(trim_feel::FeelOptions { travel_shrink: true, ..Default::default() }));
    }
}
