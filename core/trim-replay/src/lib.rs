//! Recorded flights, golden outputs and the replay harness (docs/core-plan.md §2 trim-replay).
//!
//! SKELETON from core-proto-link. core-feel owns this crate; the recording format (JSONL, one line per tick: t,
//! stick, sim, settings, profile, output) is theirs to define. `SimData` (de)serializes as the wire's `"sim"`
//! object, so a recorded tick's `sim` can be written by Swift as the packet it received.

pub use trim_proto::SimData;

/// One recorded tick. Placeholder: core-feel defines the fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tick {
    pub t: f64,
    pub sim: Option<SimData>,
}

/// Reads a JSONL recording.
pub fn read_recording(_jsonl: &str) -> Vec<Tick> {
    todo!()
}
