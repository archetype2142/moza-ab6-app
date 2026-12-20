//! The UI API: `Snapshot` (everything a screen draws, polled at display rate), `Config` (what the user set; fetched
//! again only when `Snapshot::config_rev` changes), `Command` (everything a screen can ask), and `Host` (the few
//! things only the platform can do: key and mouse output).

use crate::types::*;
use std::collections::HashMap;

macro_rules! record {
    ($($item:item)*) => { $(
        #[derive(Clone, Debug, PartialEq)]
        #[cfg_attr(feature = "ffi", derive(uniffi::Record))]
        $item
    )* };
}

record! {
    /// How the core starts.
    pub struct CoreConfig {
        /// settings.json lives here (the platform's app-support folder for Trim).
        pub data_dir: String,
        /// msfs-force.txt, base-travel.txt, the twist logs.
        pub log_dir: String,
        /// No real base: a fake one (TRIM_FAKE_BASE=1, tests). Never opens HID or serial.
        pub fake_base: bool,
        /// How the sims are reached: Remote (PC Viewer's UDP ports, the Mac), Local (sims on this machine, Windows),
        /// or Off (no ports at all: test builds).
        pub link: LinkKind,
        /// The Mac app's UserDefaults keys (settings::MAC_KEYS) as one JSON object, imported once when there is no
        /// settings.json yet.
        pub mac_defaults_json: Option<String>,
        /// The Windows app's own settings.json from before trim-core, imported once the same way.
        pub windows_settings_json: Option<String>,
        /// Start with the base handed to a game (DCS.exe already running on Windows): Trim never resets the base
        /// under it. `Command::HandOver` changes it later.
        pub handed_over: bool,
    }

    /// The Practice demo's flight, for the force engine (trim-feel's DemoInput): the demo's own flight model stays
    /// in the UI app and sends this every tick while it flies.
    pub struct DemoState {
        /// m/s
        pub speed: f64,
        /// G
        pub load: f64,
        /// degrees
        pub aoa: f64,
        /// 0…1
        pub stall: f64,
        /// 0…1
        pub turb: f64,
        pub gust_x: f64,
        pub gust_y: f64,
        pub jolt_x: f64,
        pub jolt_y: f64,
        pub afterburner: bool,
        /// Guns selected and a trigger held.
        pub guns_firing: bool,
        /// The "Hands off" demo: Trim flies the stick to the ghost target.
        pub ghost: bool,
        pub ghost_target: Option<GhostTarget>,
    }

    pub struct GhostTarget { pub x: f64, pub y: f64 }

    /// What the force engine is doing, for the Fly and MSFS pages (trim-feel's Status).
    #[derive(Default)]
    pub struct FeelStatus {
        /// Why live force is held off (the shake guard), for the MSFS page.
        pub live_note: Option<String>,
        pub ghost_on: bool,
        pub speed: f64,
        pub load: f64,
        pub aoa: f64,
        pub stall: f64,
        pub turb: f64,
        pub buffet: f64,
        pub pitch_weight: f64,
        pub roll_weight: f64,
        pub envelope: f64,
        /// The flight force before the mixer, -1…1 (the demo's stick-force readout).
        pub sim_force_x: f64,
        pub sim_force_y: f64,
        /// "Stick follows sim trim": where the stick rests from the sim's trim (stick units, +right, +back).
        pub trim_centre_x: f64,
        pub trim_centre_y: f64,
        /// Elevator droop's push and the stick shaker's level (MSFS).
        pub droop: f64,
        pub shaker: f64,
        /// Things to tell the pilot ("You have control…"), each once.
        pub notes: Vec<String>,
        /// Counts up with each tick that brought notes, so a screen shows each note once.
        pub notes_seq: u64,
    }

    /// One reading of the sim, for screens: the wire's "sim" object as JSON (Swift parses it into SimData as
    /// before), its age, and the link's status.
    pub struct SimView {
        pub json: Option<String>,
        pub age: Option<f64>,
        pub status: String,
        pub packets: u64,
        pub per_sec: f64,
        pub title: String,
        pub source: String,
        /// The newest games list and EFB objects, as JSON.
        pub games_json: Option<String>,
        pub efb_json: Option<String>,
        pub near_json: Option<String>,
        pub airports_json: Option<String>,
    }

    /// The live state.
    pub struct Snapshot {
        /// Seconds since the core started (times below are on this clock).
        pub now: f64,
        pub config_rev: u64,
        pub connected: bool,
        pub product: String,
        pub reports_per_sec: u32,
        /// The stick after the twist deadzone and usable travel.
        pub stick: StickView,
        /// Roll and pitch straight from the sensor (-1…1, + right and + back).
        pub raw_x: f64,
        pub raw_y: f64,
        pub axis_range: Vec<Option<AxisRange>>,
        pub last_press: HashMap<u32, f64>,
        pub known_buttons: Vec<u32>,
        pub teach_index: Option<u32>,
        pub teach_only: Option<String>,
        pub teach_note: Option<String>,
        pub active_profile: String,
        pub last_app_id: Option<String>,
        pub last_app_name: Option<String>,
        // force
        pub force_on: bool,
        pub force_halted: bool,
        /// A game drives the base's force itself (DCS on Windows): Trim sends nothing until it's handed back.
        pub handed_over: bool,
        /// The force channel: effect blocks, the last magnitudes sent, sends and failures (once a second).
        pub ffb: crate::device::FfbStatus,
        /// The flight recording being written (its file), if "Record this flight" is on.
        pub recording: Option<String>,
        pub force_error: Option<String>,
        pub force_x: f64,
        pub force_y: f64,
        pub shake_guard: bool,
        /// Live sim data is driving the stick.
        pub live_now: bool,
        /// The sim's autopilot has the stick (it goes to the PC centred).
        pub ap_flying: bool,
        pub dcs_active: bool,
        pub parts: Vec<ForcePart>,
        pub feel: FeelStatus,
        // the base's own settings
        pub serial_ready: bool,
        pub base: Vec<BaseValue>,
        pub base_original: Vec<BaseValue>,
        pub base_info: BaseInfo,
        pub base_error: Option<String>,
        pub calibration_progress: Option<i32>,
        pub calibration_note: Option<String>,
        pub twist_cal: TwistCal,
        // lights
        pub lights_ready: bool,
        pub key_colors: Vec<Option<Rgb>>,
        pub grip_lights: Vec<Option<GripLight>>,
        pub row_effects: Vec<Option<RowEffect>>,
        pub row_brightness: Vec<Option<i32>>,
        pub key_toggled: Vec<u8>,
        pub light_note: Option<String>,
        // usable travel
        pub travel_progress: Option<f64>,
        pub can_find_travel: bool,
        pub sim: SimView,
        /// The base as a gear shifter (work mode 1): the gear and the gate. None in flight-stick mode.
        pub shifter: Option<ShifterView>,
        /// Trim's own gate, for Drive with the base in stick mode (None while the base is a shifter).
        pub virtual_gate: Option<ShifterView>,
        /// The Drive car, while Drive runs.
        pub drive: Option<DriveView>,
    }

    /// The base as a gear shifter.
    pub struct ShifterView {
        /// The base's layout setting (0–9) and its name.
        pub layout: i32,
        pub layout_name: String,
        pub sequential: bool,
        /// The gear the lever is in: -1 reverse, 0 neutral, 1…8.
        pub gear: i32,
        pub gears: i32,
        /// Every slot of the gate: learned from the driver's own shifting where it has been, else the usual
        /// pattern for the layout's name.
        pub slots: Vec<GateSlot>,
        /// A source vouches for the drawn pattern (only 5+R layout 2 on newer firmware does).
        pub pattern_vouched: bool,
        /// Trim's own gate (the base in stick mode), with the lever where the gate's force sees it.
        pub trim_gate: bool,
        pub lever_x: f64,
        pub lever_y: f64,
    }

    /// One gear's place in the gate (stick units, + right, + back).
    pub struct GateSlot {
        pub gear: i32,
        pub x: f64,
        pub y: f64,
        /// Found by shifting into it, not drawn from the layout's name.
        pub learned: bool,
    }

    /// The Drive car's controls, from the screen.
    pub struct DriveControls {
        /// 0…1 each.
        pub throttle: f64,
        pub brake: f64,
        /// The clutch pedal, 0 up … 1 down.
        pub clutch: f64,
        pub auto_clutch: bool,
        /// Count up to turn the key, and to put the car back at rest.
        pub ignition: u32,
        pub reset: u32,
        /// How hard the lever shakes, 0…2 (1 as made).
        pub shake: f64,
    }

    /// The Drive car, for the screen.
    pub struct DriveView {
        pub rpm: f64,
        pub idle_rpm: f64,
        pub redline_rpm: f64,
        pub max_rpm: f64,
        pub speed_kmh: f64,
        pub gear: i32,
        pub lever: i32,
        pub gears: i32,
        pub engine_on: bool,
        pub cranking: bool,
        pub limiter: bool,
        pub grinding: bool,
        pub clutch: f64,
        pub throttle: f64,
        pub shift_light: f64,
        pub distance_m: f64,
        pub run_time: Option<f64>,
        pub last_0_100: Option<f64>,
        pub best_0_100: Option<f64>,
        pub last_quarter: Option<f64>,
        pub best_quarter: Option<f64>,
        pub shift_quality: f64,
        pub shift_note: String,
        pub shift_seq: u32,
        pub event: String,
        pub event_seq: u32,
        pub shake: f64,
    }

    /// What the user set (settings.json).
    pub struct Config {
        pub rev: u64,
        pub button_names: HashMap<u32, String>,
        pub axis_names: HashMap<u32, String>,
        pub input_map: HashMap<String, u32>,
        pub profiles: Vec<Profile>,
        pub bindings_on: bool,
        pub feel: FeelSettings,
        pub sim_feel: SimFeel,
        pub aircraft: String,
        pub aircraft_picked: bool,
        pub aircraft_tuned: bool,
        pub aircraft_choices: Vec<AircraftChoice>,
        pub feel_sim: bool,
        pub send_stick: bool,
        pub ap_moves_stick: bool,
        pub levers_to_sim: bool,
        pub reverse_slider: bool,
        pub reverse_dial: bool,
        pub sim_ap_button: Option<u8>,
        pub twist_deadzone: f64,
        pub travel: TravelLimits,
        pub key_press_lights: HashMap<u8, KeyPressLight>,
        pub rows_linked: bool,
        pub fly_sound: bool,
        /// The POV mini stick also works the hat the PC sees (thumbhat.rs). On by default.
        pub thumb_as_hat: bool,
        /// "Stick follows sim trim" (MSFS): the spring's centre moves with the sim's trim, and the stick goes to the
        /// PC measured from it (trimfollow.rs). On by default.
        pub follow_sim_trim: bool,
        pub follow_sim_trim_ratio: f64,
        /// Speed feel from dynamic pressure (on by default) and travel that shrinks with speed (off by default).
        pub dyn_pressure: bool,
        pub travel_shrink: bool,
        pub teach_order: Vec<String>,
        /// The sim events a button can send (trim-sims' list; anything else is refused on the PC).
        pub sim_events: Vec<String>,
        pub settings_path: String,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum LinkKind {
    Remote,
    Local,
    Off,
}

/// On/off settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum Flag {
    FeelSim,
    SendStick,
    ApMovesStick,
    LeversToSim,
    ReverseSlider,
    ReverseDial,
    FlySound,
    ThumbAsHat,
    FollowSimTrim,
    DynPressure,
    TravelShrink,
    BindingsOn,
    RowsLinked,
}

/// Everything a screen can ask.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Enum))]
pub enum Command {
    // ---- force ----
    SetForce { on: bool },
    StopForce,
    /// The emergency stop: Trim's effects off and the base's output gate closed, at once.
    HaltForce,
    ResumeForce,
    SetFeel { feel: FeelSettings },
    SetTrim { x: f64, y: f64 },
    /// The Practice demo's push (the demo's flight model stays in the UI app), -1…1 + right and + back; None when no
    /// demo is flying. Goes through the same envelope, caps and gate as everything else.
    /// None when no demo is flying.
    DemoForce { demo: Option<DemoState> },
    /// Drive: the car's controls while it runs; None stops it.
    Drive { controls: Option<DriveControls> },
    /// Forget where the driver's shifting found each gear for a layout (0–9), so the gate redraws from its name.
    ForgetGate { layout: i32 },
    /// The layout (0–8) of Trim's own gate for Drive in stick mode.
    DriveGateLayout { layout: i32 },
    /// A short push to feel the direction (the Force page's bump test), -1…1.
    Pulse { x: f64, y: f64, ms: u16 },
    // ---- aircraft ----
    SetSimFeel { feel: SimFeel },
    PickAircraft { id: String },
    ResetAircraftFeel,
    // ---- settings ----
    SetFlag { flag: Flag, on: bool },
    /// "Stick follows sim trim": how much of the sim's trim, 0…1 (1 "Full", 0.2 MOZA's suggested "Custom").
    SetFollowSimTrimRatio { ratio: f64 },
    SetSimApButton { button: Option<u8> },
    // ---- the base ----
    SetBase { param: BaseParam, value: i32 },
    RestoreBase,
    CalibrateMotor,
    StartTwistCal,
    FinishTwistCal,
    CancelTwistCal,
    FindTravel,
    CancelTravel,
    ResetTravel,
    // ---- the stick's layout and names ----
    StartTeaching,
    TeachOne { key: String },
    SkipTeach,
    BackTeach,
    StopTeaching,
    /// What a physical control is ("data.up", "base3"), or forget it: for a screen that runs its own teach pass.
    SetInput { key: String, id: Option<u32> },
    SetButtonName { id: u32, name: String },
    SetAxisName { axis: u32, name: String },
    ForgetButton { id: u32 },
    // ---- buttons ----
    SetAction { profile: String, id: u32, action: Action },
    AddProfile { app_id: String, name: String },
    DeleteProfile { id: String },
    UpdateProfile { profile: Profile },
    /// The app in front changed (the Mac's NSWorkspace; Windows' foreground window).
    FrontmostApp { id: String, name: String },
    // ---- lights ----
    ReadLights,
    SetKeyColor { button: u8, color: Rgb },
    SetAllKeys { color: Rgb },
    SetRowEffect { row: u8, effect: RowEffect },
    SetRowBrightness { row: u8, value: i32 },
    SetPressLight { button: u8, light: Option<KeyPressLight> },
    SetAllPressLights { mode: Option<PressMode>, color: Rgb },
    SetGrip { part: u8, light: GripLight },
    /// A game takes the base's force over (true) or gives it back (false): DCS.exe on Windows, which drives the
    /// base through DirectInput. Trim's effects are freed and nothing is sent until it's given back.
    HandOver { to_game: bool },
    /// "Record this flight": the tick inputs and outputs, packets and DCS lines to `<log dir>/recordings` (trim-replay
    /// FORMAT.md §1). Stops by itself after 15 minutes.
    SetRecording { on: bool },
    // ---- the sim ----
    SimEvent { name: String, value: i64 },
}

/// What only the platform can do. Called from the core's threads: keep it short and thread-safe.
#[cfg_attr(feature = "ffi", uniffi::export(with_foreign))]
pub trait Host: Send + Sync {
    /// A key down or up (`code` is the platform's key code, `mods` 1 Ctrl, 2 Alt, 4 Shift, 8 Cmd/Win).
    fn key(&self, code: u16, mods: u8, down: bool);
    /// A mouse button down or up, or one wheel step (on down only).
    fn mouse(&self, action: MouseAction, down: bool);
}

/// A host that does nothing (tests, and Windows before its own is attached).
pub struct NoHost;

impl Host for NoHost {
    fn key(&self, _code: u16, _mods: u8, _down: bool) {}
    fn mouse(&self, _action: MouseAction, _down: bool) {}
}
