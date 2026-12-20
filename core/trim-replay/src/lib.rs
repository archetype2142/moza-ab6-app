//! Recorded flights, golden outputs and the replay harness (docs/core-plan.md §2 trim-replay).
//!
//! - [`format`]: the JSONL recording format (FORMAT.md), reader and writer
//! - [`runner`]: feeds a recording through `trim_feel::Feel`
//! - [`golden`]: compares a recording's outputs with a replay (1e-6 deterministic, RMS per 1 s window for noise)
//! - [`swift`]: the Mac app's own recordings (Sources/Model+Record.swift): read, replay, compare
//! - [`synth`]: SYNTHETIC recordings for unit tests (never flown, never sent to Trim's ports)

pub mod format;
pub mod golden;
pub mod runner;
pub mod swift;
pub mod synth;

pub use format::{read_recording, write_recording, Header, Kind, Line, Out, ReadError, Recording};
pub use golden::{check, compare, Report, Tolerance};
pub use runner::{record_outputs, replay, Step};
pub use trim_proto::SimData;
pub use swift::{check_swift, is_swift_recording, read_swift, SwiftRecording, SwiftReport, SwiftTolerance};
