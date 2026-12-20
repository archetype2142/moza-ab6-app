//! DCS World's force feedback, relayed as one JSON line per parsed vJoy operation (docs/dcs-contract.md §2).
//!
//! Units as on the wire: magnitudes DirectInput (−10000…10000), times ms, directions hundredths of a degree
//! (0–35999, polar, where the force comes from, 0 = forward), gains 0–255. Defaults for missing keys are the
//! ones Sources/Fly/DCSForce.swift uses: 0, except where a field is an `Option` (the reader's own default applies)
//! and `axes` (3).

/// `"type"` of a `new` line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EffectKind {
    Constant,
    Ramp,
    Square,
    Sine,
    Triangle,
    SawUp,
    SawDown,
    Spring,
    Damper,
    Inertia,
    Friction,
}

impl EffectKind {
    pub const ALL: [EffectKind; 11] = [
        EffectKind::Constant,
        EffectKind::Ramp,
        EffectKind::Square,
        EffectKind::Sine,
        EffectKind::Triangle,
        EffectKind::SawUp,
        EffectKind::SawDown,
        EffectKind::Spring,
        EffectKind::Damper,
        EffectKind::Inertia,
        EffectKind::Friction,
    ];

    pub fn name(self) -> &'static str {
        match self {
            EffectKind::Constant => "constant",
            EffectKind::Ramp => "ramp",
            EffectKind::Square => "square",
            EffectKind::Sine => "sine",
            EffectKind::Triangle => "triangle",
            EffectKind::SawUp => "sawup",
            EffectKind::SawDown => "sawdown",
            EffectKind::Spring => "spring",
            EffectKind::Damper => "damper",
            EffectKind::Inertia => "inertia",
            EffectKind::Friction => "friction",
        }
    }

    pub fn from_name(s: &str) -> Option<EffectKind> {
        EffectKind::ALL.into_iter().find(|k| k.name() == s)
    }

    /// Spring, damper, inertia, friction: per-axis condition effects.
    pub fn is_condition(self) -> bool {
        matches!(self, EffectKind::Spring | EffectKind::Damper | EffectKind::Inertia | EffectKind::Friction)
    }

    pub fn is_periodic(self) -> bool {
        matches!(
            self,
            EffectKind::Square | EffectKind::Sine | EffectKind::Triangle | EffectKind::SawUp | EffectKind::SawDown
        )
    }
}

/// `{"op":"device","cmd":…}`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceCmd {
    Reset,
    StopAll,
    Pause,
    Continue,
    Enable,
    /// Trim ignores this one: on the AB6 it would also switch off the base's own centring spring.
    Disable,
    /// A command this crate doesn't know (kept so the line still counts as a sign of life).
    Other(String),
}

impl DeviceCmd {
    pub fn name(&self) -> &str {
        match self {
            DeviceCmd::Reset => "reset",
            DeviceCmd::StopAll => "stopall",
            DeviceCmd::Pause => "pause",
            DeviceCmd::Continue => "continue",
            DeviceCmd::Enable => "enable",
            DeviceCmd::Disable => "disable",
            DeviceCmd::Other(s) => s,
        }
    }

    pub fn from_name(s: &str) -> DeviceCmd {
        match s {
            "reset" => DeviceCmd::Reset,
            "stopall" => DeviceCmd::StopAll,
            "pause" => DeviceCmd::Pause,
            "continue" => DeviceCmd::Continue,
            "enable" => DeviceCmd::Enable,
            "disable" => DeviceCmd::Disable,
            other => DeviceCmd::Other(other.to_string()),
        }
    }
}

/// One `{"t":"ffb",…}` line: the operation, plus everything else the line carried (the relay's `"type"` on every
/// per-effect line, `"raw"` on `effect`, `"loops"` on `stop`, …), kept so the line re-encodes unchanged.
#[derive(Clone, Debug, PartialEq)]
pub struct FfbLine {
    pub op: FfbOp,
    pub extra: crate::Extra,
}

impl FfbLine {
    /// The effect type the line names: a `new` line's type, or the relay's `"type"` on other per-effect lines.
    pub fn effect_type(&self) -> Option<EffectKind> {
        match &self.op {
            FfbOp::New { kind, .. } => *kind,
            _ => self.extra.get("type").and_then(|v| v.as_str()).and_then(EffectKind::from_name),
        }
    }
}

impl From<FfbOp> for FfbLine {
    fn from(op: FfbOp) -> FfbLine {
        FfbLine { op, extra: crate::Extra::default() }
    }
}

impl std::ops::Deref for FfbLine {
    type Target = FfbOp;
    fn deref(&self) -> &FfbOp {
        &self.op
    }
}

/// One `{"t":"ffb",…}` operation. Every line, whatever its op, is a sign of life for the 1.5 s relay timeout.
#[derive(Clone, Debug, PartialEq)]
pub enum FfbOp {
    /// `new`: an effect block was created. `kind` is None for a type this crate doesn't know (DCSForce ignores
    /// those).
    New { id: i64, kind: Option<EffectKind> },
    /// `effect`: the effect report. `dur` −1 (or ≥ 65535) = infinite. `gain` None = full (255).
    Effect { id: i64, dur: f64, gain: Option<f64>, dir: f64, axes: i64, delay: f64 },
    /// `constant`: `mag`.
    Constant { id: i64, mag: f64 },
    /// `ramp`: `start`, `end`.
    Ramp { id: i64, start: f64, end: f64 },
    /// `periodic`: `mag`, `offset`, `phase` (hundredths of a degree), `period` (ms).
    Periodic { id: i64, mag: f64, offset: f64, phase: f64, period: f64 },
    /// `condition` for one axis (0 X, 1 Y). `psat`/`nsat` None = full.
    Condition { id: i64, axis: i64, cp: f64, pos: f64, neg: f64, psat: Option<f64>, nsat: Option<f64>, dead: f64 },
    /// `envelope`.
    Envelope { id: i64, attack: f64, attack_ms: f64, fade: f64, fade_ms: f64 },
    /// `start` (or `solo`: stop all others first). `loops` None = 1.
    Start { id: i64, loops: Option<i64>, solo: bool },
    Stop { id: i64 },
    Free { id: i64 },
    Device(DeviceCmd),
    /// Device gain 0–255.
    Gain(f64),
    /// `hb`: every 0.5 s while DCS has the vJoy device.
    Heartbeat,
    /// An op this crate doesn't know: still a sign of life.
    Unknown(String),
}

impl FfbOp {
    /// The effect block id, for per-effect ops.
    pub fn id(&self) -> Option<i64> {
        match self {
            FfbOp::New { id, .. }
            | FfbOp::Effect { id, .. }
            | FfbOp::Constant { id, .. }
            | FfbOp::Ramp { id, .. }
            | FfbOp::Periodic { id, .. }
            | FfbOp::Condition { id, .. }
            | FfbOp::Envelope { id, .. }
            | FfbOp::Start { id, .. }
            | FfbOp::Stop { id }
            | FfbOp::Free { id } => Some(*id),
            _ => None,
        }
    }
}
