//! Flight recordings for the golden tests (core/trim-replay/FORMAT.md §1, the Swift app's Model+Record.swift):
//! while "Record this flight" is on, every feel tick goes to a JSONL file in `<log dir>/recordings`, with the
//! packets and DCS force lines that drove it and the settings in force. Nothing here changes what the stick does.
//!
//! Lines, one JSON object each, `k` says which (`t` is seconds since Apple's reference date, as the Swift wrote):
//!   cfg   {t, feel, simFeel, aircraft, feelSim, apMovesStick, connected}   at the start and when a setting changes
//!   sim   {t, obj}      each packet from the link, re-encoded byte for byte as it arrived (trim-proto's wire)
//!   ffb   {t, o}        each DCS force line as it arrived
//!   tick  {t, dt, pos, raw, trim, trimmed, on, halted, live, sim, dcs, out, hold, env}
//!         pos/raw: the stick (−1…1, +right, +back), shaped and raw; sim: the flight force before the mixer (null when
//!         none); dcs: DCS's synthesised force (null when none); out: the stream force after clamp and envelope;
//!         hold: the trim hold's torque; env: the force envelope
//! The core's ticks come every 4 ms rather than the Swift's ~8 ms: the reader takes each tick's own dt.

use serde_json::{json, Value};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// A recording stops by itself after this long, so a forgotten switch can't fill the disk.
pub const MAX_LENGTH: f64 = 15.0 * 60.0;

/// Seconds between 1970 and Apple's reference date (2001-01-01 UTC).
const APPLE_EPOCH: f64 = 978_307_200.0;

/// Now, in seconds since Apple's reference date (the Swift recorder's `t`).
pub fn apple_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0) - APPLE_EPOCH
}

pub struct Recorder {
    out: BufWriter<std::fs::File>,
    pub file: PathBuf,
    started: f64,
    cfg: Option<Value>,
    pub lines: u64,
}

impl Recorder {
    /// `name` (the aircraft, or "no-sim") goes into the file name after the UTC date and time.
    pub fn start(dir: &Path, name: &str) -> std::io::Result<Recorder> {
        std::fs::create_dir_all(dir)?;
        let safe: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '-' })
            .collect::<String>()
            .split('-')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let stamp = crate::clock(); // "YYYY-MM-DD HH:MM:SS +0000"
        let stamp: String = stamp.get(..19).unwrap_or(&stamp).replace(' ', "-").replace(':', "");
        let file = dir.join(format!("{stamp}-{}.jsonl", if safe.is_empty() { "flight" } else { &safe }));
        let f = std::fs::File::create(&file)?;
        Ok(Recorder { out: BufWriter::with_capacity(1 << 16, f), file, started: apple_now(), cfg: None, lines: 0 })
    }

    /// Past the 15-minute limit.
    pub fn expired(&self, t: f64) -> bool {
        t - self.started > MAX_LENGTH
    }

    pub fn write(&mut self, v: &Value) {
        if serde_json::to_writer(&mut self.out, v).is_ok() {
            let _ = self.out.write_all(b"\n");
            self.lines += 1;
        }
    }

    /// The settings line, written only when they changed since the last one.
    pub fn cfg(&mut self, t: f64, cfg: Value) {
        if self.cfg.as_ref() != Some(&cfg) {
            self.cfg = Some(cfg.clone());
            let mut line = json!({"k": "cfg", "t": t});
            if let (Some(o), Value::Object(c)) = (line.as_object_mut(), cfg) {
                o.extend(c);
            }
            self.write(&line);
        }
    }

    /// One message from the link: telemetry and status as `sim`, DCS force lines as `ffb`. Others aren't recorded.
    pub fn message(&mut self, t: f64, m: &trim_proto::Message) {
        use trim_proto::Message;
        let k = match m {
            Message::Telemetry(_) | Message::HostStatus(_) => "sim",
            Message::Ffb(_) => "ffb",
            _ => return,
        };
        let bytes = trim_proto::encode(m);
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else { return };
        let line = if k == "sim" { json!({"k": "sim", "t": t, "obj": v}) } else { json!({"k": "ffb", "t": t, "o": v}) };
        self.write(&line);
    }

    pub fn flush(&mut self) {
        let _ = self.out.flush();
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.flush();
    }
}
