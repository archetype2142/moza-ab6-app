//! The core's state behind one lock: the settings and everything learnt this session.

use crate::aircraft::AircraftState;
use crate::settings::Settings;
use crate::teach::Teach;
use crate::travel::TravelProbe;
use crate::types::*;
use std::collections::{BTreeSet, HashMap};
use trim_proto::{EfbAirport, EfbData, EfbNearby, GameList, SimData};

#[derive(Default)]
pub struct SimState {
    pub latest: Option<SimData>,
    pub latest_json: Option<String>,
    /// Core time of the newest packet.
    pub latest_at: f64,
    pub ever: bool,
    pub host_status: Option<(String, f64)>,
    /// When the agent last said MOZA Cockpit removed Trim's line from DCS's Export.lua (`"dcs_export_missing"`).
    pub dcs_export_missing: Option<f64>,
    pub packets: u64,
    pub counted: u64,
    pub counted_from: f64,
    pub per_sec: f64,
    pub games: Option<GameList>,
    /// When the newest games list came (it repeats every few seconds while the agent runs).
    pub games_at: f64,
    pub efb: Option<EfbData>,
    pub near: Option<Vec<EfbNearby>>,
    pub airports: HashMap<String, EfbAirport>,
    /// The autopilot as the light last showed it: None while no live data comes in.
    pub ap_shown: Option<bool>,
}

impl SimState {
    pub fn fresh(&self, now: f64) -> bool {
        self.latest.is_some() && now - self.latest_at < 0.6
    }
}

#[derive(Default)]
pub struct Lights {
    pub ready: bool,
    pub key_colors: [Option<Rgb>; 8],
    pub grip: [Option<GripLight>; 2],
    pub row_effects: [Option<RowEffect>; 2],
    pub row_brightness: [Option<i32>; 2],
    pub toggled: BTreeSet<u8>,
    pub note: Option<String>,
}

pub struct State {
    pub settings: Settings,
    pub config_rev: u64,
    /// Settings changed since the last save.
    pub dirty: bool,

    // the stick
    pub connected: bool,
    pub product: String,
    pub reports_per_sec: u32,
    pub stick: StickState,
    pub raw_xy: [f64; 2],
    pub axis_range: [Option<(u16, u16)>; 8],
    pub last_press: HashMap<u32, f64>,
    pub teach: Teach,
    pub active_profile: String,
    pub last_app: Option<(String, String)>,

    // force
    pub force_on: bool,
    pub force_error: Option<String>,
    pub force_now: [f64; 2],
    pub shake_guard: bool,
    /// DCS drives the base (Command::HandOver).
    pub handed_over: bool,
    /// Stop force (⌘. / Ctrl+.): set first by `halt_force`, cleared only by the pilot's Resume. Its own flag: the
    /// base's gate value (`base[ForceGate]`) is re-read whenever the settings port opens and can't be trusted to
    /// keep it.
    pub halt: bool,
    /// When the base's temperature was last read (Inner::now seconds).
    pub temp_at: Option<f64>,
    pub thermal: crate::types::ThermalStatus,
    /// The live force graph's rings (fixed size).
    pub trace: crate::trace::Trace,
    pub ffb: crate::device::FfbStatus,
    /// "Record this flight" (recorder.rs): written by the loop under this lock.
    pub recorder: Option<crate::recorder::Recorder>,
    pub demo: Option<crate::api::DemoState>,
    pub feel: crate::api::FeelStatus,
    /// trim-feel's own status, for the force log.
    pub feel_raw: trim_feel::Status,
    pub live_now: bool,
    pub ap_flying: bool,
    pub dcs_active: bool,
    pub parts: Vec<ForcePart>,

    // the base
    pub serial_ready: bool,
    pub base: HashMap<BaseParam, i32>,
    pub base_info: BaseInfo,
    pub base_error: Option<String>,
    pub calibration_progress: Option<i32>,
    pub calibration_note: Option<String>,
    pub travel_settings: String,
    pub twist: TwistCal,
    pub lights: Lights,
    pub travel_probe: Option<TravelProbe>,

    pub sim: SimState,
    pub aircraft: AircraftState,
}

impl State {
    pub fn new(settings: Settings) -> State {
        let active = settings.profiles.first().map(|p| p.id.clone()).unwrap_or_default();
        State {
            settings,
            config_rev: 1,
            dirty: false,
            connected: false,
            product: String::new(),
            reports_per_sec: 0,
            stick: StickState::default(),
            raw_xy: [0.0; 2],
            axis_range: [None; 8],
            last_press: HashMap::new(),
            teach: Teach::default(),
            active_profile: active,
            last_app: None,
            force_on: false,
            force_error: None,
            force_now: [0.0; 2],
            shake_guard: false,
            handed_over: false,
            halt: false,
            temp_at: None,
            thermal: Default::default(),
            trace: Default::default(),
            ffb: Default::default(),
            recorder: None,
            demo: None,
            feel: Default::default(),
            feel_raw: Default::default(),
            live_now: false,
            ap_flying: false,
            dcs_active: false,
            parts: vec![],
            serial_ready: false,
            base: HashMap::new(),
            base_info: BaseInfo::default(),
            base_error: None,
            calibration_progress: None,
            calibration_note: None,
            travel_settings: String::new(),
            twist: TwistCal::Idle,
            lights: Lights::default(),
            travel_probe: None,
            sim: SimState::default(),
            aircraft: AircraftState::default(),
        }
    }

    /// Settings changed: bump the revision screens watch and save soon.
    pub fn changed(&mut self) {
        self.config_rev += 1;
        self.dirty = true;
    }

    /// Stop force is in effect: nothing switches force on until the pilot resumes.
    pub fn halted(&self) -> bool {
        self.halt
    }

    /// The base is calibrating its motors: no force from Trim, from any path, until it ends.
    pub fn calibrating(&self) -> bool {
        self.calibration_progress.is_some()
    }

    /// Whether anything may switch force on now (the toggle, live MSFS, the DCS relay, the travel finder).
    pub fn force_allowed(&self) -> bool {
        self.connected && !self.handed_over && !self.halt && !self.calibrating()
    }

    /// Trim's own trim hold is in use. Off while live sim data drives the stick.
    pub fn trimmed(&self) -> bool {
        let f = &self.settings.feel;
        (f.center_x.abs() > 0.01 || f.center_y.abs() > 0.01) && !self.live_now
    }

    pub fn know(&mut self, n: u32) {
        if !self.settings.known_buttons.contains(&n) {
            self.settings.known_buttons.push(n);
            self.settings.known_buttons.sort_unstable();
            self.changed();
        }
    }

    /// An axis counts as present once it has moved more than a sliver this session.
    pub fn axis_live(&self, i: usize) -> bool {
        self.axis_range[i].is_some_and(|(lo, hi)| hi as i32 - lo as i32 > 1300)
    }
}
