//! STAND-IN for trim-proto's `SimData` and `FfbOp` until the core/proto-link skeleton is merged into this branch.
//! Only the fields the force engine reads, named after the Swift's `SimData` (Sources/Fly/SimLink.swift) in
//! snake case, in the sim's own units and signs. When trim-proto lands this module becomes a re-export (or a
//! thin conversion) and nothing else in trim-feel changes.

use serde::{Deserialize, Serialize};

/// One packet of live flight data (the fields `FlightSim.follow`, `liveEffects` and `forces` read).
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct SimData {
    pub ias: f64,
    pub g: f64,
    pub aoa: f64,
    pub stall_aoa: f64,
    pub stall_warning: bool,
    pub overspeed: bool,
    pub bank: f64,
    pub vs: f64,
    /// Body accelerations, ft/s²: x lateral, y vertical, z along the nose.
    pub ax: f64,
    pub ay: f64,
    pub az: f64,
    pub on_ground: bool,
    pub gear_pct: f64,
    pub flaps: f64,
    pub rpm: f64,
    pub n1: f64,
    pub throttle: f64,
    pub starter: Option<bool>,
    pub autopilot: bool,
    /// The control surfaces (−1…1): where the autopilot has them when it flies.
    pub elevator: f64,
    pub aileron: f64,
    /// Design speeds, knots (0 when the aircraft doesn't say).
    pub vs1: f64,
    pub vc: f64,
    pub vne: f64,
    pub ground_kt: f64,
    pub title: String,
    /// In flight (true) or in the menus (false); None until the PC has said.
    pub flying: Option<bool>,
    /// "msfs" or "dcs".
    pub source: String,
}

impl Default for SimData {
    fn default() -> SimData {
        SimData {
            ias: 0.0, g: 1.0, aoa: 0.0, stall_aoa: 0.0, stall_warning: false, overspeed: false, bank: 0.0, vs: 0.0,
            ax: 0.0, ay: 0.0, az: 0.0, on_ground: false, gear_pct: 0.0, flaps: 0.0, rpm: 0.0, n1: 0.0, throttle: 0.0,
            starter: None, autopilot: false, elevator: 0.0, aileron: 0.0, vs1: 0.0, vc: 0.0, vne: 0.0, ground_kt: 0.0,
            title: String::new(), flying: None, source: "msfs".into(),
        }
    }
}

/// One parsed DCS force-feedback operation (docs/dcs-contract.md §2). `None` where the Swift tests the key for
/// nil; plain numbers where it reads a missing key as 0.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum FfbOp {
    New { id: i64, kind: String },
    Effect { id: i64, dur: f64, gain: Option<f64>, dir: f64, axes: Option<i64>, delay: f64 },
    Constant { id: i64, mag: f64 },
    Ramp { id: i64, start: f64, end: f64 },
    Periodic { id: i64, mag: f64, offset: f64, phase: f64, period: f64 },
    Condition { id: i64, axis: Option<i64>, cp: f64, pos: f64, neg: f64, psat: Option<f64>, nsat: Option<f64>, dead: f64 },
    Envelope { id: i64, attack: f64, attack_ms: f64, fade: f64, fade_ms: f64 },
    Start { id: i64, loops: Option<i64> },
    Solo { id: i64, loops: Option<i64> },
    Stop { id: i64 },
    Free { id: i64 },
    Device { cmd: String },
    Gain { gain: f64 },
    /// "hb" and any op Trim doesn't know: only keeps the relay alive.
    Heartbeat,
}
