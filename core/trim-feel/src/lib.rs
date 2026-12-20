//! The force engine (docs/core-plan.md §2 trim-feel): pure functions, deterministic, no I/O, clocks or threads.
//!
//! SKELETON from core-proto-link: the public API of §2 with `todo!()` bodies. core-feel owns this crate and fills
//! in every type below; the placeholder structs (FeelSettings, SimFeel, Parts, Note) are theirs to define.

pub use trim_proto::{FfbOp, SimData};

/// The user's feel settings (strengths, centring, …). Placeholder: core-feel defines the fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeelSettings {}

/// An aircraft's feel profile (Fly/AircraftFeel.swift). Placeholder: core-feel defines the fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SimFeel {}

/// The force broken into its parts, for the log (hold, bumps, effects, jolt, engine…). Placeholder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts {}

/// Something the engine wants the UI or log to know. Placeholder.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {}

pub struct FeelInput {
    pub t: f64,
    pub dt: f64,
    /// −1…1, +right, +back.
    pub stick: [f64; 2],
    pub stick_raw: [f64; 2],
    pub sim: Option<SimData>,
    pub sim_fresh: bool,
    pub dcs_ffb: Option<[f64; 2]>,
    pub settings: FeelSettings,
    pub profile: SimFeel,
    pub trim_point: [f64; 2],
    pub force_on: bool,
    pub halted: bool,
}

pub struct FeelOutput {
    /// −1…1 before strength.
    pub stream: [f64; 2],
    /// Base torque units.
    pub hold: [f64; 2],
    pub parts: Parts,
    pub notes: Vec<Note>,
    pub shake_guard: bool,
}

/// All filter and phase state.
pub struct Feel {}

impl Feel {
    pub fn new(_seed: u64) -> Self {
        todo!()
    }

    pub fn tick(&mut self, _i: &FeelInput) -> FeelOutput {
        todo!()
    }
}

/// DCS FFB synthesis: a small state machine fed `FfbOp`s, queried by `Feel::tick`.
pub struct DcsFfb {}

impl DcsFfb {
    pub fn new() -> Self {
        todo!()
    }

    pub fn apply(&mut self, _now: f64, _op: &FfbOp) {
        todo!()
    }
}

impl Default for DcsFfb {
    fn default() -> Self {
        Self::new()
    }
}
