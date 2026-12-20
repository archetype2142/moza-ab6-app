//! The sims on the PC → trim-proto messages (docs/core-plan.md §2 trim-sims).
//! - [`dcs`]: the Export.lua UDP packet (docs/dcs-contract.md §1), on any platform.
//! - [`msfs`] (Windows only): SimConnect, ported from remote-desk host/src/sim_win.rs.
//!
//! Both produce exactly the messages the Mac gets through PC Viewer today, so trim-link's `Local` (sims on this
//! machine) and `Remote` (sims on the PC) hand trim-core the same thing.

pub mod addon_ap;
pub mod dcs;
#[cfg(windows)]
pub mod msfs;

use std::sync::Mutex;

/// Sim events Trim may send (the Mac through PC Viewer, Windows to SimConnect directly) (`{"t":"se","e":NAME,"v":n}` on the input channels, viewer_win.rs): the autopilot
/// panel, gear, flaps, brakes, lights, pause. Anything else is refused.
pub const EVENTS: &[&str] = &[
    "AP_MASTER", "AP_HDG_HOLD", "AP_ALT_HOLD", "AP_VS_HOLD", "AP_NAV1_HOLD", "AP_APR_HOLD", "FLIGHT_LEVEL_CHANGE",
    "AP_PANEL_SPEED_HOLD", "YAW_DAMPER_TOGGLE", "HEADING_BUG_INC", "HEADING_BUG_DEC", "HEADING_BUG_SET",
    "AP_ALT_VAR_INC", "AP_ALT_VAR_DEC", "AP_ALT_VAR_SET_ENGLISH", "AP_VS_VAR_INC", "AP_VS_VAR_DEC",
    "AP_VS_VAR_SET_ENGLISH", "AP_SPD_VAR_INC", "AP_SPD_VAR_DEC", "GEAR_TOGGLE", "FLAPS_INCR", "FLAPS_DECR",
    "PARKING_BRAKES", "TOGGLE_NAV_LIGHTS", "TOGGLE_BEACON_LIGHTS", "STROBES_TOGGLE", "LANDING_LIGHTS_TOGGLE",
    "TOGGLE_TAXI_LIGHTS", "PAUSE_TOGGLE", "ELEV_TRIM_UP", "ELEV_TRIM_DN", "COM_STBY_RADIO_SWAP", "NAV1_RADIO_SWAP",
    // the Mac's start-up panel (the _SET forms take a value, for aircraft that ignore the toggles)
    "TOGGLE_MASTER_BATTERY", "TOGGLE_MASTER_ALTERNATOR", "TOGGLE_AVIONICS_MASTER", "TOGGLE_ELECT_FUEL_PUMP",
    "MAGNETO_OFF", "MAGNETO_RIGHT", "MAGNETO_LEFT", "MAGNETO_BOTH", "MAGNETO_START",
    "MIXTURE_RICH", "MIXTURE_LEAN", "MIXTURE_INCR", "MIXTURE_DECR", "FUEL_SELECTOR_ALL",
    "PITOT_HEAT_TOGGLE", "ENGINE_AUTO_START", "ENGINE_AUTO_SHUTDOWN",
    "MASTER_BATTERY_SET", "ALTERNATOR_SET", "AVIONICS_MASTER_SET", "PITOT_HEAT_SET", "MIXTURE_SET",
    // fuel pump candidates (TOGGLE_ELECT_FUEL_PUMP did nothing in the MSFS 2024 C172 G1000); FUELSYSTEM_PUMP_TOGGLE
    // takes the pump's index as its value
    "FUEL_PUMP", "TOGGLE_ELECT_FUEL_PUMP1", "ELECT_FUEL_PUMP1_SET", "FUELSYSTEM_PUMP_TOGGLE",
    // the base's levers sent straight to the sim (0..16383; the AXIS_ forms take -16383..16383)
    "THROTTLE_SET", "THROTTLE1_SET", "AXIS_THROTTLE_SET", "MIXTURE1_SET", "AXIS_MIXTURE_SET",
    // the EFB: set the altimeter to the local pressure
    "BAROMETRIC",
    // the EFB's airport frequencies into COM1 standby (Hz)
    "COM_STBY_RADIO_SET_HZ",
];
use trim_proto::{Message, SimEvent};

/// A sim source on this machine.
pub trait Sim: Send {
    /// Every message that arrived since the last poll (never blocks).
    fn poll(&mut self) -> Vec<Message>;
    /// A sim event from Trim (autopilot, gear, …). Sims without events ignore it.
    fn event(&mut self, _e: &SimEvent) {}
}

/// All the sims this platform has: DCS (listening on [`trim_proto::PORT_DCS_TRIM`]) everywhere, MSFS on Windows.
/// A sim whose port is taken is left out (and logged).
pub fn all() -> Vec<Box<dyn Sim>> {
    let mut v: Vec<Box<dyn Sim>> = Vec::new();
    match dcs::Dcs::bind(trim_proto::PORT_DCS_TRIM) {
        Ok(d) => v.push(Box::new(d)),
        Err(e) => log(&format!("dcs: can't listen on 127.0.0.1:{} for DCS's export: {e}", trim_proto::PORT_DCS_TRIM)),
    }
    #[cfg(windows)]
    v.push(Box::new(msfs::Msfs::start()));
    v
}

type Logger = Box<dyn Fn(&str) + Send>;
static LOGGER: Mutex<Option<Logger>> = Mutex::new(None);

/// Where the sims' and links' log lines go (the app's log file). Until set they go to stderr.
pub fn set_logger(f: impl Fn(&str) + Send + 'static) {
    *LOGGER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
}

/// A line to the same log (trim-link uses it too).
pub fn log(s: &str) {
    match LOGGER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some(f) => f(s),
        None => eprintln!("{s}"),
    }
}

static JOY: Mutex<String> = Mutex::new(String::new());

/// What the stick is on this PC ("vjoy 1", "xbox", "none", "moza", …), sent in every sim packet's `joy` as the
/// agent does today. Empty until set.
pub fn set_joy(kind: &str) {
    *JOY.lock().unwrap_or_else(|e| e.into_inner()) = kind.to_string();
}

pub(crate) fn joy() -> String {
    JOY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
