//! The values a screen sees and sends. Every type here crosses the FFI (UniFFI records and enums when the `ffi`
//! feature is on) and is saved in the settings file (serde), so names stay stable.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

macro_rules! record {
    ($($item:item)*) => { $(
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(feature = "ffi", derive(uniffi::Record))]
        $item
    )* };
}
macro_rules! fenum {
    ($($item:item)*) => { $(
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
        $item
    )* };
}

// ---- the stick ---------------------------------------------------------------------------------------------

/// One reading of the stick as the base reports it (HID input report 0x01).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct StickState {
    /// X, Y, Z, Rx, Ry, Rz, Slider, Dial: 0…65535, 32767 is centre.
    pub axes: [u16; 8],
    /// 0…7 clockwise from up; None when centred.
    pub hat: Option<u8>,
    /// 128 buttons, bit n = button n+1.
    pub buttons: u128,
}

impl StickState {
    pub fn is_pressed(&self, n: u32) -> bool {
        n < 128 && self.buttons & (1u128 << n) != 0
    }
    pub fn pressed(&self) -> Vec<u32> {
        (0..128).filter(|n| self.is_pressed(*n)).collect()
    }
    /// -1…1 around centre.
    pub fn normalized(&self, axis: usize) -> f64 {
        (self.axes[axis] as f64 - 32767.5) / 32767.5
    }
    /// A button id or a hat direction (ids from `HAT_BASE`).
    pub fn control_pressed(&self, id: u32) -> bool {
        if id >= HAT_BASE {
            self.hat == Some((id - HAT_BASE) as u8)
        } else {
            self.is_pressed(id)
        }
    }
}

/// Hat directions are bindable like buttons: ids 200–207, clockwise from up.
pub const HAT_BASE: u32 = 200;

record! {
    /// The stick for a screen.
    pub struct StickView {
        pub axes: Vec<u16>,
        pub hat: Option<u8>,
        pub buttons_lo: u64,
        pub buttons_hi: u64,
    }

    /// Lowest and highest raw value seen on an axis this session.
    pub struct AxisRange { pub lo: u16, pub hi: u16 }
}

impl From<&StickState> for StickView {
    fn from(s: &StickState) -> Self {
        StickView { axes: s.axes.to_vec(), hat: s.hat, buttons_lo: s.buttons as u64, buttons_hi: (s.buttons >> 64) as u64 }
    }
}

// ---- buttons -----------------------------------------------------------------------------------------------

record! {
    /// A key with modifiers. `code` is the platform's own key code (a macOS virtual key code on the Mac, a Windows
    /// virtual-key code on Windows); `mods` is 1 Ctrl, 2 Alt/Option, 4 Shift, 8 Cmd/Win.
    pub struct KeyCombo {
        pub code: u16,
        pub mods: u8,
        pub label: String,
    }

    pub struct MacroStep {
        pub id: String,
        pub key: KeyCombo,
        /// How long the key is held, then the pause before the next step, in milliseconds.
        pub hold_ms: u32,
        pub gap_ms: u32,
    }

    pub struct Profile {
        pub id: String,
        pub name: String,
        /// Apps this profile follows (bundle ids on the Mac, exe names on Windows). Empty = "Everywhere".
        pub apps: Vec<String>,
        pub app_names: Vec<String>,
        pub bindings: HashMap<u32, Action>,
    }
}

pub const MOD_CTRL: u8 = 1;
pub const MOD_ALT: u8 = 2;
pub const MOD_SHIFT: u8 = 4;
pub const MOD_CMD: u8 = 8;

impl KeyCombo {
    pub fn display(&self) -> String {
        let mut s = String::new();
        if self.mods & MOD_CTRL != 0 { s += "⌃"; }
        if self.mods & MOD_ALT != 0 { s += "⌥"; }
        if self.mods & MOD_SHIFT != 0 { s += "⇧"; }
        if self.mods & MOD_CMD != 0 { s += "⌘"; }
        s + &self.label
    }
}

fenum! {
    #[derive(Copy, Eq, Hash)]
    #[serde(rename_all = "snake_case")]
    pub enum MouseAction { Left, Right, Middle, ScrollUp, ScrollDown }

    /// What a stick button does besides being a joystick button.
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum Action {
        /// Nothing from Trim: games that read the stick see the button.
        Joystick,
        /// Held for as long as the button is.
        Key { combo: KeyCombo },
        Mouse { action: MouseAction },
        /// Played once on each press.
        Macro { steps: Vec<MacroStep> },
        /// A sim event (sent to the sim through the link) on each press.
        Sim { event: String, value: i64 },
    }
}

impl MouseAction {
    pub fn title(&self) -> &'static str {
        match self {
            MouseAction::Left => "Left click",
            MouseAction::Right => "Right click",
            MouseAction::Middle => "Middle click",
            MouseAction::ScrollUp => "Scroll up",
            MouseAction::ScrollDown => "Scroll down",
        }
    }
}

impl Action {
    pub fn summary(&self) -> String {
        match self {
            Action::Joystick => "Joystick button".into(),
            Action::Key { combo } => combo.display(),
            Action::Mouse { action } => action.title().into(),
            Action::Macro { steps } if steps.is_empty() => "Empty macro".into(),
            Action::Macro { steps } => steps.iter().map(|s| s.key.display()).collect::<Vec<_>>().join(" · "),
            Action::Sim { event, .. } => event.clone(),
        }
    }
}

impl Profile {
    pub fn everywhere() -> Profile {
        Profile { id: new_id(), name: "Everywhere".into(), apps: vec![], app_names: vec![], bindings: HashMap::new() }
    }
}

/// A random id in UUID form (the Mac app's profile ids are UUIDs; any unique string works).
pub fn new_id() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut parts = [0u64; 2];
    for p in parts.iter_mut() {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        *p = h.finish();
    }
    let b: Vec<u8> = parts.iter().flat_map(|p| p.to_be_bytes()).collect();
    let hex: String = b.iter().map(|x| format!("{x:02X}")).collect();
    format!("{}-{}-4{}-{}-{}", &hex[0..8], &hex[8..12], &hex[13..16], &hex[16..20], &hex[20..32])
}

// ---- lights ------------------------------------------------------------------------------------------------

record! {
    #[derive(Copy, Eq, Hash, Default)]
    pub struct Rgb { pub r: u8, pub g: u8, pub b: u8 }

    /// One of the grip's two lights: 0 the status light on top, 1 the lit TGL button.
    pub struct GripLight {
        pub color: Rgb,
        /// 0–15
        pub brightness: u8,
        /// 0 off, 1 steady, 2 breathing, 3 strobe
        pub effect: u8,
        /// 0 manual (Trim), 1 telemetry (games), 2 device
        pub source: u8,
    }

    /// What a base button's light does on a press.
    pub struct KeyPressLight { pub mode: PressMode, pub color: Rgb }
}

impl Rgb {
    pub fn bytes(&self) -> [u8; 3] { [self.r, self.g, self.b] }
    pub fn from_bytes(b: &[u8]) -> Option<Rgb> {
        (b.len() >= 3).then(|| Rgb { r: b[0], g: b[1], b: b[2] })
    }
}

impl Default for GripLight {
    fn default() -> Self { GripLight { color: Rgb { r: 255, g: 255, b: 255 }, brightness: 15, effect: 1, source: 0 } }
}

fenum! {
    #[derive(Copy, Eq, Hash)]
    #[serde(rename_all = "snake_case")]
    pub enum PressMode { Held, Toggle }

    /// The AB6's own row effects, as MOZA's command table lists them for the BA2.
    #[derive(Copy, Eq, Hash)]
    #[serde(rename_all = "snake_case")]
    pub enum RowEffect { Steady, Breathing, DynamicBreathing, Blinking, Flowing, Off }
}

impl RowEffect {
    pub fn raw(&self) -> i32 {
        match self {
            RowEffect::Blinking => 0,
            RowEffect::Breathing => 1,
            RowEffect::DynamicBreathing => 2,
            RowEffect::Flowing => 3,
            RowEffect::Steady => 4,
            RowEffect::Off => 5,
        }
    }
    pub fn from_raw(v: i32) -> Option<RowEffect> {
        Some(match v {
            0 => RowEffect::Blinking,
            1 => RowEffect::Breathing,
            2 => RowEffect::DynamicBreathing,
            3 => RowEffect::Flowing,
            4 => RowEffect::Steady,
            5 => RowEffect::Off,
            _ => return None,
        })
    }
}

/// Where each AB6 button's two LEDs are. Mapped on the user's AB6 (2026-12-19): strip 1 runs from button 4 to
/// button 1, strip 2 from button 8 to button 5, two LEDs per button.
pub fn base_key_leds(button: u8) -> (u8, [u8; 2]) {
    let strip = if button <= 4 { 1 } else { 2 };
    let pair = if button <= 4 { 4 - button } else { 8 - button };
    (strip, [pair * 2 + 1, pair * 2 + 2])
}

// ---- the base's own settings -------------------------------------------------------------------------------

fenum! {
    /// Settings the base keeps in its own memory (MOZA's serial protocol, docs/moza-protocol.md).
    #[derive(Copy, Eq, Hash, PartialOrd, Ord)]
    #[serde(rename_all = "camelCase")]
    pub enum BaseParam {
        Overall, MaxTorque, Spring, Damper, Inertia, Friction, GameGain, StrengthRoll, StrengthPitch,
        RestRoll, RestPitch, AdaptiveCentering, ForceGate, WorkMode, ShifterLayout, ShiftAssist, ShiftResistance,
    }
}

impl BaseParam {
    pub const ALL: [BaseParam; 17] = [
        BaseParam::Overall, BaseParam::MaxTorque, BaseParam::Spring, BaseParam::Damper, BaseParam::Inertia,
        BaseParam::Friction, BaseParam::GameGain, BaseParam::StrengthRoll, BaseParam::StrengthPitch, BaseParam::RestRoll,
        BaseParam::RestPitch, BaseParam::AdaptiveCentering, BaseParam::ForceGate, BaseParam::WorkMode,
        BaseParam::ShifterLayout, BaseParam::ShiftAssist, BaseParam::ShiftResistance,
    ];
    /// The name the Mac app saved it under ("overall", "maxTorque", …).
    pub fn key(&self) -> &'static str {
        match self {
            BaseParam::Overall => "overall",
            BaseParam::MaxTorque => "maxTorque",
            BaseParam::Spring => "spring",
            BaseParam::Damper => "damper",
            BaseParam::Inertia => "inertia",
            BaseParam::Friction => "friction",
            BaseParam::GameGain => "gameGain",
            BaseParam::StrengthRoll => "strengthRoll",
            BaseParam::StrengthPitch => "strengthPitch",
            BaseParam::RestRoll => "restRoll",
            BaseParam::RestPitch => "restPitch",
            BaseParam::AdaptiveCentering => "adaptiveCentering",
            BaseParam::ForceGate => "forceGate",
            BaseParam::WorkMode => "workMode",
            BaseParam::ShifterLayout => "shifterLayout",
            BaseParam::ShiftAssist => "shiftAssist",
            BaseParam::ShiftResistance => "shiftResistance",
        }
    }
    pub fn from_key(k: &str) -> Option<BaseParam> {
        BaseParam::ALL.iter().copied().find(|p| p.key() == k)
    }
    pub fn range(&self) -> (i32, i32) {
        match self {
            BaseParam::RestRoll | BaseParam::RestPitch => (25, 175),
            BaseParam::AdaptiveCentering | BaseParam::ForceGate | BaseParam::WorkMode => (0, 1),
            BaseParam::ShifterLayout => (0, 9),
            _ => (0, 100),
        }
    }
}

record! {
    pub struct BaseValue { pub param: BaseParam, pub value: i32 }

    #[derive(Default)]
    pub struct BaseInfo {
        pub firmware: String,
        pub mcu_temp: Option<f64>,
        /// 0 never, 1 running, 2 done, 3 failed
        pub calibration: Option<i32>,
    }

    /// Motor temperature protection (thermal.rs): Trim's force is full up to `full_below` °C, fades linearly to 50%
    /// at `half_at`, and stops at `stop_at`. Trim only scales its own output; nothing is written to the base.
    #[derive(Copy)]
    #[serde(default, rename_all = "camelCase")]
    pub struct ThermalLimits { pub full_below: f64, pub half_at: f64, pub stop_at: f64 }

    /// Motor temperature protection now, for the Force page and the status line.
    #[derive(Default)]
    pub struct ThermalStatus {
        /// The base's MCU temperature, °C (None: not read yet).
        pub temp: Option<f64>,
        /// How much of Trim's force goes out, 0…1.
        pub factor: f64,
        /// The reading is over 30 s old while force is on (force left as it was).
        pub stale: bool,
        /// What to say ("Base warm (52 °C): Trim's force at 65%."), None when nothing.
        pub note: Option<String>,
    }
}

// ---- feel --------------------------------------------------------------------------------------------------

record! {
    /// Trim's own effects channel. 0…1 each; center is the trim point (-1…1).
    #[serde(default, rename_all = "camelCase")]
    pub struct FeelSettings {
        /// Trim's effects strength, the master
        pub strength: f64,
        pub spring: f64,
        pub damper: f64,
        pub friction: f64,
        pub inertia: f64,
        pub center_x: f64,
        pub center_y: f64,
    }

    /// How flight turns into force: the knobs of an aircraft profile. Mirrors trim-feel's SimFeel (the Mac app's
    /// names, saved as camelCase).
    #[serde(default, rename_all = "camelCase")]
    pub struct SimFeel {
        pub g_weight: f64,
        pub speed_weight: f64,
        pub roll_share: f64,
        pub turbulence: f64,
        pub buffet: f64,
        pub guns: f64,
        pub ground: f64,
        pub engine: f64,
        pub systems: f64,
        pub centring: f64,
        pub g_range: f64,
        pub stall_on_warning: bool,
        /// trim-feel's MSFS effects (0 = off; a profile saved before them has them off): trim follow (pitch, roll),
        /// elevator droop, stick shaker, brake shudder, nosewheel shimmy, rate damping.
        pub trim_pitch: f64,
        pub trim_roll: f64,
        pub droop: f64,
        pub shaker: f64,
        pub brakes: f64,
        pub shimmy: f64,
        pub rate_damping: f64,
        /// More of trim-feel's per-profile effects (0 = off): the shaker's AoA and rate, buffet onset and stall AoA,
        /// rotor, prop diameter (prop wash), transonic buffet and its Mach, DCS store/countermeasure kicks.
        pub shaker_aoa: f64,
        pub shaker_hz: f64,
        pub onset_aoa: f64,
        pub stall_aoa: f64,
        pub rotor: f64,
        pub prop_diameter: f64,
        pub transonic: f64,
        pub transonic_mach: f64,
        pub weapons: f64,
    }

    /// Usable travel: where the base's wall sits in each direction, a fraction of the sensor's half range
    /// (0.5…1, 1 = no scaling).
    #[serde(default)]
    pub struct TravelLimits { pub left: f64, pub right: f64, pub forward: f64, pub back: f64 }
}

impl Default for FeelSettings {
    fn default() -> Self {
        FeelSettings { strength: 0.35, spring: 0.5, damper: 0.15, friction: 0.05, inertia: 0.0, center_x: 0.0, center_y: 0.0 }
    }
}

impl Default for SimFeel {
    fn default() -> Self {
        SimFeel {
            g_weight: 0.6, speed_weight: 0.4, roll_share: 0.45, turbulence: 0.7, buffet: 0.7, guns: 0.5, ground: 0.6,
            engine: 0.4, systems: 0.6, centring: 0.5, g_range: 6.5, stall_on_warning: true, trim_pitch: 0.0,
            trim_roll: 0.0, droop: 0.0, shaker: 0.0, brakes: 0.0, shimmy: 0.0, rate_damping: 0.0,
            shaker_aoa: 0.0, shaker_hz: 0.0, onset_aoa: 0.0, stall_aoa: 0.0, rotor: 0.0, prop_diameter: 0.0, transonic: 0.0, transonic_mach: 0.0, weapons: 0.0,
        }
    }
}

impl Default for TravelLimits {
    fn default() -> Self { TravelLimits { left: 1.0, right: 1.0, forward: 1.0, back: 1.0 } }
}

impl TravelLimits {
    pub fn is_full(&self) -> bool { *self == TravelLimits::default() }
    /// Raw sensor value → usable value, roll (axis 0) or pitch (axis 1; + is back). The wall is full deflection.
    pub fn shape(&self, raw: u16, axis: usize) -> u16 {
        let v = (raw as f64 - 32767.5) / 32767.5;
        let lim = if axis == 0 { if v < 0.0 { self.left } else { self.right } } else if v < 0.0 { self.forward } else { self.back };
        let u = (v / lim.max(0.5)).clamp(-1.0, 1.0);
        (u * 32767.5 + 32767.5).round().clamp(0.0, 65535.0) as u16
    }
}

/// Twist with the deadzone taken out, rescaled so a full twist still reaches the ends.
pub fn shape_twist(v: u16, dz: f64) -> u16 {
    if !(dz > 0.0 && dz < 1.0) {
        return v;
    }
    let x = (v as f64 - 32767.5) / 32767.5;
    let m = x.abs().min(1.0);
    let y = if m <= dz { 0.0 } else { (m - dz) / (1.0 - dz) * if x < 0.0 { -1.0 } else { 1.0 } };
    (y * 32767.5 + 32767.5).round().clamp(0.0, 65535.0) as u16
}

fenum! {
    /// Guided twist calibration on the MHG grip.
    pub enum TwistCal {
        Idle,
        /// Hands off: measuring twist at rest before anything changes.
        Resting { progress: f64 },
        /// Grip sensor 2 so far, and its value at rest.
        Calibrating { min: i32, max: i32, now: i32, rest: i32 },
        Done { text: String },
        Failed { text: String },
    }
}

record! {
    /// An aircraft profile for the picker.
    pub struct AircraftChoice { pub id: String, pub name: String, pub detail: String }

    /// One part of the force for the log and the readout, -1…1 per axis.
    pub struct ForcePart { pub name: String, pub x: f64, pub y: f64 }
}

// trim-feel has the same two settings types (without the FFI and serde derives the app's need)
impl From<&FeelSettings> for trim_feel::FeelSettings {
    fn from(f: &FeelSettings) -> Self {
        trim_feel::FeelSettings { strength: f.strength, spring: f.spring, damper: f.damper, friction: f.friction,
            inertia: f.inertia, center_x: f.center_x, center_y: f.center_y }
    }
}

impl From<&SimFeel> for trim_feel::SimFeel {
    fn from(f: &SimFeel) -> Self {
        trim_feel::SimFeel { g_weight: f.g_weight, speed_weight: f.speed_weight, roll_share: f.roll_share,
            turbulence: f.turbulence, buffet: f.buffet, guns: f.guns, ground: f.ground, engine: f.engine,
            systems: f.systems, centring: f.centring, g_range: f.g_range, stall_on_warning: f.stall_on_warning,
            trim_pitch: f.trim_pitch, trim_roll: f.trim_roll, droop: f.droop, shaker: f.shaker, brakes: f.brakes,
            shimmy: f.shimmy, rate_damping: f.rate_damping, shaker_aoa: f.shaker_aoa, shaker_hz: f.shaker_hz, onset_aoa: f.onset_aoa, stall_aoa: f.stall_aoa, rotor: f.rotor, prop_diameter: f.prop_diameter, transonic: f.transonic, transonic_mach: f.transonic_mach, weapons: f.weapons }
    }
}

impl From<&trim_feel::SimFeel> for SimFeel {
    fn from(f: &trim_feel::SimFeel) -> Self {
        SimFeel { g_weight: f.g_weight, speed_weight: f.speed_weight, roll_share: f.roll_share,
            turbulence: f.turbulence, buffet: f.buffet, guns: f.guns, ground: f.ground, engine: f.engine,
            systems: f.systems, centring: f.centring, g_range: f.g_range, stall_on_warning: f.stall_on_warning,
            trim_pitch: f.trim_pitch, trim_roll: f.trim_roll, droop: f.droop, shaker: f.shaker, brakes: f.brakes,
            shimmy: f.shimmy, rate_damping: f.rate_damping, shaker_aoa: f.shaker_aoa, shaker_hz: f.shaker_hz, onset_aoa: f.onset_aoa, stall_aoa: f.stall_aoa, rotor: f.rotor, prop_diameter: f.prop_diameter, transonic: f.transonic, transonic_mach: f.transonic_mach, weapons: f.weapons }
    }
}
