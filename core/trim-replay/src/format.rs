//! The recording format: JSONL, one JSON object per line. See `core/trim-replay/FORMAT.md`.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use trim_feel::{DemoInput, FeelSettings, SimData, SimFeel};

pub const VERSION: u32 = 1;

/// The first line.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Header {
    /// Format version (1).
    pub trim_replay: u32,
    pub name: String,
    /// Who wrote it: "swift" (the Mac app's recorder), "rust" (trim-core), "synthetic".
    pub source: String,
    /// Made up for unit tests, never flown. Synthetic recordings are never sent to Trim's live ports.
    pub synthetic: bool,
    /// The RNG seed the outputs came from, when they came from trim-feel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// What a line asks the runner to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// One whole `Feel::tick` (trim-core, synthetic).
    Tick,
    /// The Mac app's FlightSim timer (~100 Hz): `Feel::flight_step`.
    Flight,
    /// The Mac app's input loop `tickForce` (~120 Hz): `Feel::hold_step`.
    Hold,
    /// One DCS force-feedback line arrived (`"line"` is the `{"t":"ffb",…}` object as received).
    Ffb,
}

/// Distinguishes a key that is absent (keep the previous value) from one that is `null` (set to none).
fn some<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Ok(Some(Option::<T>::deserialize(d)?))
}

/// One line after the header. Every input is sticky: absent means "same as the line before".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub k: Kind,
    /// Seconds, the recorder's clock (any epoch; the Mac app uses `Date.timeIntervalSinceReferenceDate`).
    pub t: f64,
    /// The flight step's dt (FlightSim's `now - lastTick` before its clamp). Default: t − the previous t.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dt: Option<f64>,
    /// Travel-shaped stick, −1…1, +right, +back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stick: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stick_raw: Option<[f64; 2]>,
    /// The newest packet's `"sim"` object as received (wire keys, with `"src":"dcs"` for DCS); `null` = none.
    /// Write it on the line where a new packet arrived; it stays until the next.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "some")]
    pub sim: Option<Option<SimData>>,
    /// `SimLink.fresh`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fresh: Option<bool>,
    /// `FeelSettings` with the Swift's keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<FeelSettings>,
    /// The current aircraft's `SimFeel` with the Swift's keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<SimFeel>,
    /// `feel.centerX/Y`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force_on: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connected: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feel_sim: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ap_moves_stick: Option<bool>,
    /// A demo's state; `null` = no demo.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "some")]
    pub demo: Option<Option<DemoInput>>,
    /// For `"k":"ffb"`: the line as received.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<Value>,
    /// What the recorder's engine produced on this line, for the golden comparison.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<Out>,
}

impl Line {
    pub fn new(k: Kind, t: f64) -> Line {
        Line {
            k, t, dt: None, stick: None, stick_raw: None, sim: None, fresh: None, settings: None, profile: None,
            trim: None, force_on: None, halted: None, connected: None, feel_sim: None, ap_moves_stick: None,
            demo: None, line: None, out: None,
        }
    }
}

/// A line's outputs. Every field is optional: compare what was recorded.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Out {
    /// Hold lines: `f` (−1…1 before strength).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<[f64; 2]>,
    /// Hold lines: `hf` (base torque units).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold: Option<[f64; 2]>,
    /// Flight lines: `simForce`; `null` when nothing flew.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "some")]
    pub sim_force: Option<Option<[f64; 2]>>,
    /// What DCS's relayed effects asked for; `null` while quiet.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "some")]
    pub dcs: Option<Option<[f64; 2]>>,
    /// The flight force's parts by name: held, bumps, buffet, rattle, effects, hum, airframe, jolt, log_total, total.
    /// (The Mac app's force log names: "hold/AP" = held, "total" = log_total.)
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, [f64; 2]>,
}

/// A whole recording.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recording {
    pub header: Header,
    pub lines: Vec<Line>,
}

#[derive(Debug)]
pub struct ReadError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ReadError {}

/// Reads a JSONL recording. Blank lines and lines starting with `#` or `//` are skipped. The header is optional
/// (a recording without one gets a default header).
pub fn read_recording(jsonl: &str) -> Result<Recording, ReadError> {
    let mut rec = Recording::default();
    let mut first = true;
    for (n, raw) in jsonl.lines().enumerate() {
        let s = raw.trim();
        if s.is_empty() || s.starts_with('#') || s.starts_with("//") {
            continue;
        }
        let v: Value = serde_json::from_str(s).map_err(|e| ReadError { line: n + 1, message: e.to_string() })?;
        if first && v.get("trim_replay").is_some() {
            rec.header = serde_json::from_value(v).map_err(|e| ReadError { line: n + 1, message: e.to_string() })?;
            if rec.header.trim_replay > VERSION {
                return Err(ReadError { line: n + 1, message: format!("format version {} is newer than {VERSION}", rec.header.trim_replay) });
            }
            first = false;
            continue;
        }
        first = false;
        let line: Line = serde_json::from_value(v).map_err(|e| ReadError { line: n + 1, message: e.to_string() })?;
        rec.lines.push(line);
    }
    Ok(rec)
}

/// Writes a recording as JSONL (header first, one line each, trailing newline).
pub fn write_recording(rec: &Recording) -> String {
    let mut s = serde_json::to_string(&rec.header).expect("header serializes");
    s.push('\n');
    for l in &rec.lines {
        s.push_str(&serde_json::to_string(l).expect("line serializes"));
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_sticky_lines_nulls_and_comments() {
        let text = r#"{"trim_replay":1,"name":"t","source":"swift","synthetic":false}
# a comment
{"k":"flight","t":1.0,"dt":0.01,"stick":[0.1,-0.2],"sim":{"ias":120,"g":1.2,"gnd":false,"stall":true,"title":"C172"},"fresh":true,"profile":{"gWeight":0.8},"settings":{"strength":0.5}}
{"k":"hold","t":1.008,"out":{"stream":[0.01,0.02],"hold":[0,0],"parts":{"held":[0.1,0.2]}}}
{"k":"flight","t":1.02,"sim":null,"out":{"sim_force":null}}
{"k":"ffb","t":1.03,"line":{"t":"ffb","op":"hb"}}
"#;
        let r = read_recording(text).unwrap();
        assert_eq!(r.header.source, "swift");
        assert_eq!(r.lines.len(), 4);
        let l = &r.lines[0];
        let sim = l.sim.as_ref().unwrap().as_ref().unwrap();
        assert_eq!((sim.ias, sim.g, sim.stall_warning, sim.title.as_str()), (120.0, 1.2, true, "C172"));
        assert_eq!(l.profile.unwrap().g_weight, 0.8);
        assert_eq!(l.profile.unwrap().centring, 0.5, "missing knobs default like the Swift");
        assert_eq!(l.settings.unwrap().strength, 0.5);
        assert!(r.lines[1].sim.is_none(), "absent: keep");
        assert_eq!(r.lines[2].sim, Some(None), "null: none");
        assert_eq!(r.lines[2].out.as_ref().unwrap().sim_force, Some(None));
        assert_eq!(r.lines[1].out.as_ref().unwrap().parts["held"], [0.1, 0.2]);
        assert_eq!(r.lines[3].k, Kind::Ffb);
        // round trip
        let again = read_recording(&write_recording(&r)).unwrap();
        assert_eq!(again, r);
    }

    #[test]
    fn errors_name_the_line() {
        let e = read_recording("{\"k\":\"tick\",\"t\":1}\n{oops}\n").unwrap_err();
        assert_eq!(e.line, 2);
        let e = read_recording("{\"trim_replay\":9}\n").unwrap_err();
        assert!(e.message.contains("newer"));
        assert!(read_recording("{\"k\":\"nope\",\"t\":1}").is_err());
    }

    #[test]
    fn header_is_optional() {
        let r = read_recording("{\"k\":\"tick\",\"t\":1}").unwrap();
        assert_eq!(r.header, Header::default());
        assert_eq!(r.lines.len(), 1);
    }
}
