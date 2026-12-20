//! Microsoft Flight Simulator (2020/2024) through SimConnect, Windows only.
//!
//! Ported from remote-desk host/src/sim_win.rs (2026-12-20, branch dcs-world 4b9f842), the more complete of the
//! two copies (Trim for Windows' windows/src/sim.rs was a copy of it). It reads SimConnect (SimConnect.dll, loaded
//! at run time so the build needs no SDK) on its own thread and builds today's wire packets,
//! `{"sim": {...}, "n": seq, "s": session}` up to 60 times a second plus `"efb"`/`"near"`/`"apt"` when they change,
//! or `{"sim": {"st": "..."}}` every 2 s while MSFS isn't there. [`Msfs::poll`] decodes them with trim-proto, so
//! what comes out is exactly what the Mac gets through PC Viewer. Values are the sim's own, in its own sign
//! conventions (pitch negative nose up).
//!
//! The DLL is looked for: SIMCONNECT_DLL, next to the exe, the MSFS 2024 / 2020 SDK's default folders, a Python
//! venv next to the exe (the `SimConnect` pip package ships one), the remote-desk agent's copy in
//! %LOCALAPPDATA%\pc-waker, then the DLL search path.
//!
//! Differences from sim_win.rs: packets go to a channel instead of WebRTC data channels; `LAUNCH:<game>` events
//! are not handled here (launching games is the agent's / trim-core's job); the PC's stick kind is set with
//! [`crate::set_joy`]; status packets are held back while DCS sends (as sim_win.rs does) via [`crate::dcs::live`].

use crate::log;
use serde_json::{json, Map, Value};
use std::ffi::{c_char, c_void, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use trim_proto::{Message, SimEvent};

/// Where the SimConnect thread's packets go: the newest [`Msfs`]'s channel.
static SINK: Mutex<Option<Sender<String>>> = Mutex::new(None);
static STARTED: std::sync::Once = std::sync::Once::new();
/// The SimConnect reader. There is one SimConnect thread per process: starting a second `Msfs` moves the packets
/// to it.
pub struct Msfs {
    rx: Receiver<String>,
}

impl Msfs {
    /// Starts the SimConnect thread (it connects whenever MSFS runs, and keeps trying).
    pub fn start() -> Msfs {
        let (tx, rx) = channel();
        *SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        STARTED.call_once(|| {
            std::thread::Builder::new().name("simconnect".into()).spawn(run).ok();
        });
        Msfs { rx }
    }

    /// Whether SimConnect is connected to a running sim.
    pub fn connected(&self) -> bool {
        CONNECTED.load(Ordering::SeqCst)
    }
}

impl crate::Sim for Msfs {
    fn poll(&mut self) -> Vec<Message> {
        let mut out = Vec::new();
        while let Ok(s) = self.rx.try_recv() {
            out.extend(trim_proto::decode_packet(s.as_bytes()));
        }
        out
    }

    fn event(&mut self, e: &SimEvent) {
        event(&e.name, e.value);
    }
}

fn broadcast(s: &str) {
    let mut sink = SINK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tx) = sink.as_ref() {
        if tx.send(s.to_string()).is_err() {
            *sink = None; // the Msfs was dropped
        }
    }
}

fn anyone_listening() -> bool {
    SINK.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// (simvar, unit, key on the wire). Requested TAGGED, so a name this sim doesn't know only drops that one value.
const DATUMS: &[(&str, &str, &str)] = &[
    ("AIRSPEED INDICATED", "knots", "ias"),
    ("G FORCE", "GForce", "g"),
    ("INCIDENCE ALPHA", "degrees", "aoa"),
    ("STALL ALPHA", "degrees", "stall_aoa"),
    ("STALL WARNING", "bool", "stall"),
    ("OVERSPEED WARNING", "bool", "over"),
    ("PLANE PITCH DEGREES", "degrees", "pitch"),
    ("PLANE BANK DEGREES", "degrees", "bank"),
    ("PLANE HEADING DEGREES MAGNETIC", "degrees", "hdg"),
    ("VERTICAL SPEED", "feet per minute", "vs"),
    ("ACCELERATION BODY X", "feet per second squared", "ax"),
    ("ACCELERATION BODY Y", "feet per second squared", "ay"),
    ("ACCELERATION BODY Z", "feet per second squared", "az"),
    ("SIM ON GROUND", "bool", "gnd"),
    ("GEAR HANDLE POSITION", "bool", "gear"),
    ("GEAR TOTAL PCT EXTENDED", "percent over 100", "gear_pct"),
    ("TRAILING EDGE FLAPS LEFT PERCENT", "percent over 100", "flaps"),
    ("GENERAL ENG RPM:1", "rpm", "rpm"),
    ("TURB ENG N1:1", "percent", "n1"),
    ("GENERAL ENG THROTTLE LEVER POSITION:1", "percent over 100", "thr"),
    ("AUTOPILOT MASTER", "bool", "ap"),
    ("ELEVATOR TRIM PCT", "percent over 100", "trim_e"),
    ("AILERON TRIM PCT", "percent over 100", "trim_a"),
    ("YOKE X POSITION", "position", "yoke_x"),
    ("YOKE Y POSITION", "position", "yoke_y"),
    ("ELEVATOR POSITION", "position", "elev"),
    ("AILERON POSITION", "position", "ail"),
    ("DESIGN SPEED VS0", "knots", "vs0"),
    ("DESIGN SPEED VS1", "knots", "vs1"),
    ("DESIGN SPEED VC", "knots", "vc"),
    ("AIRSPEED BARBER POLE", "knots", "vne"),
    ("PLANE ALTITUDE", "feet", "alt"),
    ("PLANE ALT ABOVE GROUND", "feet", "agl"),
    ("GROUND VELOCITY", "knots", "gs"),
    ("AIRSPEED TRUE", "knots", "tas"),
    ("AUTOPILOT HEADING LOCK", "bool", "ap_hdg"),
    ("AUTOPILOT ALTITUDE LOCK", "bool", "ap_alt"),
    ("AUTOPILOT VERTICAL HOLD", "bool", "ap_vs"),
    ("AUTOPILOT NAV1 LOCK", "bool", "ap_nav"),
    ("AUTOPILOT APPROACH HOLD", "bool", "ap_apr"),
    ("AUTOPILOT FLIGHT LEVEL CHANGE", "bool", "ap_flc"),
    ("AUTOPILOT YAW DAMPER", "bool", "ap_yd"),
    ("AUTOPILOT HEADING LOCK DIR", "degrees", "ap_hdg_v"),
    ("AUTOPILOT ALTITUDE LOCK VAR", "feet", "ap_alt_v"),
    ("AUTOPILOT VERTICAL HOLD VAR", "feet per minute", "ap_vs_v"),
    ("AUTOPILOT AIRSPEED HOLD VAR", "knots", "ap_spd_v"),
    ("BRAKE PARKING POSITION", "bool", "pbrake"),
    ("LIGHT NAV", "bool", "l_nav"),
    ("LIGHT BEACON", "bool", "l_bcn"),
    ("LIGHT STROBE", "bool", "l_strb"),
    ("LIGHT LANDING", "bool", "l_land"),
    ("LIGHT TAXI", "bool", "l_taxi"),
    ("FLAPS HANDLE INDEX", "number", "flap_idx"),
    ("FLAPS NUM HANDLE POSITIONS", "number", "flap_n"),
    ("FUEL TOTAL QUANTITY", "gallons", "fuel"),
    ("AMBIENT WIND VELOCITY", "knots", "wind"),
    ("AMBIENT WIND DIRECTION", "degrees", "wind_dir"),
    // position and route (the Mac's moving map)
    ("PLANE LATITUDE", "degrees", "lat"),
    ("PLANE LONGITUDE", "degrees", "lon"),
    ("PLANE HEADING DEGREES TRUE", "degrees", "hdg_t"),
    ("GPS GROUND TRUE TRACK", "degrees", "trk"),
    ("MAGVAR", "degrees", "magvar"),
    ("GPS IS ACTIVE FLIGHT PLAN", "bool", "gps_fp"),
    ("GPS WP NEXT LAT", "degrees", "wp_next_lat"),
    ("GPS WP NEXT LON", "degrees", "wp_next_lon"),
    ("GPS WP PREV LAT", "degrees", "wp_prev_lat"),
    ("GPS WP PREV LON", "degrees", "wp_prev_lon"),
    ("GPS WP DISTANCE", "nautical miles", "wp_dist"),
    ("GPS WP BEARING", "degrees", "wp_brg"),
    ("GPS WP ETE", "seconds", "wp_ete"),
    ("GPS ETE", "seconds", "dest_ete"),
    ("GPS WP CROSS TRK", "nautical miles", "xtk"),
    // radios (the transponder arrives as BCO16 and is decoded below)
    ("COM ACTIVE FREQUENCY:1", "MHz", "com1"),
    ("COM STANDBY FREQUENCY:1", "MHz", "com1_sb"),
    ("NAV ACTIVE FREQUENCY:1", "MHz", "nav1"),
    ("NAV STANDBY FREQUENCY:1", "MHz", "nav1_sb"),
    ("TRANSPONDER CODE:1", "number", "xpdr"),
    // engines: fuel flow summed over up to four engines into "ff" (gal/h). Measured in pounds per hour and
    // divided by the fuel's weight per gallon: the GPH simvar read 30 for an F/A-18 at full power (2026-12-20)
    ("ENG FUEL FLOW PPH:1", "pounds per hour", "ff1"),
    ("ENG FUEL FLOW PPH:2", "pounds per hour", "ff2"),
    ("ENG FUEL FLOW PPH:3", "pounds per hour", "ff3"),
    ("ENG FUEL FLOW PPH:4", "pounds per hour", "ff4"),
    ("FUEL WEIGHT PER GALLON", "pounds", "fuel_lbgal"),
    ("GENERAL ENG OIL TEMPERATURE:1", "fahrenheit", "oil_t"),
    ("GENERAL ENG OIL PRESSURE:1", "psi", "oil_p"),
    ("FUEL TOTAL CAPACITY", "gallons", "fuel_cap"),
    // the start-up panel's switches and what they did
    ("ELECTRICAL MASTER BATTERY", "bool", "bat"),
    ("GENERAL ENG MASTER ALTERNATOR:1", "bool", "alt_sw"),
    ("AVIONICS MASTER SWITCH", "bool", "avionics"),
    ("GENERAL ENG FUEL PUMP SWITCH:1", "bool", "fuel_pump"),
    ("GENERAL ENG FUEL PUMP ON:1", "bool", "fuel_pump_on"),
    ("FUELSYSTEM PUMP SWITCH:1", "bool", "fs_pump1"),
    ("FUELSYSTEM PUMP SWITCH:2", "bool", "fs_pump2"),
    ("RECIP ENG LEFT MAGNETO:1", "bool", "mag_l"),
    ("RECIP ENG RIGHT MAGNETO:1", "bool", "mag_r"),
    ("GENERAL ENG STARTER:1", "bool", "starter"),
    ("GENERAL ENG MIXTURE LEVER POSITION:1", "percent over 100", "mixture"),
    ("PITOT HEAT", "bool", "pitot"),
    ("GENERAL ENG COMBUSTION:1", "bool", "running"),
    ("IS GEAR RETRACTABLE", "bool", "gear_retract"),
    ("ENGINE TYPE", "enum", "eng_type"),
    ("ELECTRICAL MAIN BUS VOLTAGE", "volts", "volts"),
    // for trim-feel's effects (brake shudder, rate damping, nosewheel shimmy): raw values, MSFS's signs
    ("BRAKE LEFT POSITION", "percent over 100", "brake_l"),
    ("BRAKE RIGHT POSITION", "percent over 100", "brake_r"),
    // rot_*: the contract is the wire angles' signs (+ nose going down, + yawing right, + rolling left wing down);
    // MSFS's raw signs are assumed to match, not yet checked live (flip here if they don't)
    ("ROTATION VELOCITY BODY X", "degrees per second", "rot_x"),
    ("ROTATION VELOCITY BODY Y", "degrees per second", "rot_y"),
    ("ROTATION VELOCITY BODY Z", "degrees per second", "rot_z"),
    ("GEAR IS ON GROUND:0", "bool", "nose_gnd"),
    // more for trim-feel, from what MOZA Cockpit reads (moza-msfs-compare.md); raw values, MSFS's signs
    ("DYNAMIC PRESSURE", "pounds per square foot", "q"),
    ("AMBIENT DENSITY", "kilograms per cubic meter", "rho"),
    ("AIRSPEED MACH", "mach", "mach"),
    ("MACH MAX OPERATE", "mach", "mmo"),
    ("RELATIVE WIND VELOCITY BODY X", "feet per second", "rw_x"),
    ("RELATIVE WIND VELOCITY BODY Y", "feet per second", "rw_y"),
    ("RELATIVE WIND VELOCITY BODY Z", "feet per second", "rw_z"),
    ("ELEVATOR DEFLECTION", "degrees", "elev_deg"),
    ("AILERON LEFT DEFLECTION", "degrees", "ail_l_deg"),
    ("AILERON RIGHT DEFLECTION", "degrees", "ail_r_deg"),
    ("SPOILERS HANDLE POSITION", "percent over 100", "spoil_h"),
    ("SPOILERS LEFT POSITION", "percent over 100", "spoil_l"),
    ("SPOILERS RIGHT POSITION", "percent over 100", "spoil_r"),
    ("PROP THRUST:1", "pounds", "prop_thr"),
    ("PROP RPM:1", "rpm", "prop_rpm"),
    ("CONTACT POINT COMPRESSION:0", "percent over 100", "comp0"),
    ("CONTACT POINT COMPRESSION:1", "percent over 100", "comp1"),
    ("CONTACT POINT COMPRESSION:2", "percent over 100", "comp2"),
    // the same keys as DCS sends for these
    ("CANOPY OPEN", "percent over 100", "canopy"),
    ("ROTOR RPM:1", "rpm", "rotor_rpm"),
    // the EX1 brakes include the keyboard's and buttons' braking; where the sim has them they replace brake_l/_r
    ("BRAKE LEFT POSITION EX1", "percent over 100", "brake_l_ex1"),
    ("BRAKE RIGHT POSITION EX1", "percent over 100", "brake_r_ex1"),
    // for "state" (with the system events below): a real-time cinematic, and whether the user is in an aircraft
    ("IS IN RTC", "bool", "rtc"),
    ("IS AIRCRAFT", "bool", "is_ac"),
    // add-on airliners' own autopilot-engaged L:vars, folded into "ap" by ADDON_AP below and then dropped from the
    // packet. An L:var the aircraft doesn't define reads 0, so these are only believed when the title matches.
    // FlyByWire A32NX: docs.flybywiresim.com/aircraft/a32nx/a32nx-api/a32nx-systems-api/ (read 2026-12-20):
    // A32NX_FMGC_{number}_AP_ENGAGED ("Indicates if the AP of this FMGC is engaged", Boolean) and the deprecated
    // A32NX_AUTOPILOT_ACTIVE ("Indicates if any Autopilot is engaged", 0/1)
    ("L:A32NX_FMGC_1_AP_ENGAGED", "number", "lv_fbw_ap1"),
    ("L:A32NX_FMGC_2_AP_ENGAGED", "number", "lv_fbw_ap2"),
    ("L:A32NX_AUTOPILOT_ACTIVE", "number", "lv_fbw_ap"),
    // Fenix A320 (AP1/AP2 pushbutton lights) and PMDG 737 (CMD A/B): MOZA Cockpit's own add-on AP list, as recorded by
    // the on-PC survey in moza-msfs-compare.md (2026-12-20); not in a public doc we could open
    ("L:I_FCU_AP1", "number", "lv_fenix_ap1"),
    ("L:I_FCU_AP2", "number", "lv_fenix_ap2"),
    ("L:ngx_MCP_CMDA", "number", "lv_pmdg_cmda"),
    ("L:ngx_MCP_CMDB", "number", "lv_pmdg_cmdb"),
    // not here, as no name could be confirmed: PMDG 777, iFly 737, FSLabs, INIBuilds, BBS 757
    // each engine, gathered into "eng": [{...}] up to NUMBER OF ENGINES (engine 1 also keeps the plain keys above)
    ("NUMBER OF ENGINES", "number", "n_eng"),
    ("GENERAL ENG RPM:1", "rpm", "e1_rpm"),
    ("TURB ENG N1:1", "percent", "e1_n1"),
    ("GENERAL ENG THROTTLE LEVER POSITION:1", "percent over 100", "e1_thr"),
    ("GENERAL ENG OIL TEMPERATURE:1", "fahrenheit", "e1_oilt"),
    ("GENERAL ENG OIL PRESSURE:1", "psi", "e1_oilp"),
    ("GENERAL ENG RPM:2", "rpm", "e2_rpm"),
    ("TURB ENG N1:2", "percent", "e2_n1"),
    ("GENERAL ENG THROTTLE LEVER POSITION:2", "percent over 100", "e2_thr"),
    ("GENERAL ENG OIL TEMPERATURE:2", "fahrenheit", "e2_oilt"),
    ("GENERAL ENG OIL PRESSURE:2", "psi", "e2_oilp"),
    ("GENERAL ENG RPM:3", "rpm", "e3_rpm"),
    ("TURB ENG N1:3", "percent", "e3_n1"),
    ("GENERAL ENG THROTTLE LEVER POSITION:3", "percent over 100", "e3_thr"),
    ("GENERAL ENG OIL TEMPERATURE:3", "fahrenheit", "e3_oilt"),
    ("GENERAL ENG OIL PRESSURE:3", "psi", "e3_oilp"),
    ("GENERAL ENG RPM:4", "rpm", "e4_rpm"),
    ("TURB ENG N1:4", "percent", "e4_n1"),
    ("GENERAL ENG THROTTLE LEVER POSITION:4", "percent over 100", "e4_thr"),
    ("GENERAL ENG OIL TEMPERATURE:4", "fahrenheit", "e4_oilt"),
    ("GENERAL ENG OIL PRESSURE:4", "psi", "e4_oilp"),
];

/// The Mac's EFB, once a second in its own tagged definition: fuel tanks, payload, weights, weather. Tank
/// quantities and payload weights can be set from the Mac ("SET:<key>" events, value in hundredths).
const EFB: &[(&str, &str, &str)] = &[
    ("FUEL TANK CENTER QUANTITY", "gallons", "tank_c"),
    ("FUEL TANK CENTER CAPACITY", "gallons", "tankcap_c"),
    ("FUEL TANK CENTER2 QUANTITY", "gallons", "tank_c2"),
    ("FUEL TANK CENTER2 CAPACITY", "gallons", "tankcap_c2"),
    ("FUEL TANK CENTER3 QUANTITY", "gallons", "tank_c3"),
    ("FUEL TANK CENTER3 CAPACITY", "gallons", "tankcap_c3"),
    ("FUEL TANK LEFT MAIN QUANTITY", "gallons", "tank_lm"),
    ("FUEL TANK LEFT MAIN CAPACITY", "gallons", "tankcap_lm"),
    ("FUEL TANK LEFT AUX QUANTITY", "gallons", "tank_la"),
    ("FUEL TANK LEFT AUX CAPACITY", "gallons", "tankcap_la"),
    ("FUEL TANK LEFT TIP QUANTITY", "gallons", "tank_lt"),
    ("FUEL TANK LEFT TIP CAPACITY", "gallons", "tankcap_lt"),
    ("FUEL TANK RIGHT MAIN QUANTITY", "gallons", "tank_rm"),
    ("FUEL TANK RIGHT MAIN CAPACITY", "gallons", "tankcap_rm"),
    ("FUEL TANK RIGHT AUX QUANTITY", "gallons", "tank_ra"),
    ("FUEL TANK RIGHT AUX CAPACITY", "gallons", "tankcap_ra"),
    ("FUEL TANK RIGHT TIP QUANTITY", "gallons", "tank_rt"),
    ("FUEL TANK RIGHT TIP CAPACITY", "gallons", "tankcap_rt"),
    ("FUEL TANK EXTERNAL1 QUANTITY", "gallons", "tank_x1"),
    ("FUEL TANK EXTERNAL1 CAPACITY", "gallons", "tankcap_x1"),
    ("FUEL TANK EXTERNAL2 QUANTITY", "gallons", "tank_x2"),
    ("FUEL TANK EXTERNAL2 CAPACITY", "gallons", "tankcap_x2"),
    ("PAYLOAD STATION COUNT", "number", "pl_n"),
    ("PAYLOAD STATION WEIGHT:1", "pounds", "pl_w1"),
    ("PAYLOAD STATION WEIGHT:2", "pounds", "pl_w2"),
    ("PAYLOAD STATION WEIGHT:3", "pounds", "pl_w3"),
    ("PAYLOAD STATION WEIGHT:4", "pounds", "pl_w4"),
    ("PAYLOAD STATION WEIGHT:5", "pounds", "pl_w5"),
    ("PAYLOAD STATION WEIGHT:6", "pounds", "pl_w6"),
    ("PAYLOAD STATION WEIGHT:7", "pounds", "pl_w7"),
    ("PAYLOAD STATION WEIGHT:8", "pounds", "pl_w8"),
    ("PAYLOAD STATION WEIGHT:9", "pounds", "pl_w9"),
    ("PAYLOAD STATION WEIGHT:10", "pounds", "pl_w10"),
    ("PAYLOAD STATION WEIGHT:11", "pounds", "pl_w11"),
    ("PAYLOAD STATION WEIGHT:12", "pounds", "pl_w12"),
    ("TOTAL WEIGHT", "pounds", "w_total"),
    ("EMPTY WEIGHT", "pounds", "w_empty"),
    ("MAX GROSS WEIGHT", "pounds", "w_max"),
    ("FUEL TOTAL QUANTITY WEIGHT", "pounds", "w_fuel"),
    ("CG PERCENT", "percent", "cg"),
    ("AMBIENT TEMPERATURE", "celsius", "oat"),
    ("AMBIENT PRESSURE", "inches of mercury", "p_inhg"),
    ("SEA LEVEL PRESSURE", "millibars", "qnh_mb"),
    ("AMBIENT VISIBILITY", "meters", "vis_m"),
    ("AMBIENT IN CLOUD", "bool", "in_cloud"),
    ("AMBIENT PRECIP STATE", "mask", "precip"),
    ("KOHLSMAN SETTING HG:1", "inches of mercury", "baro_set"),
    ("INDICATED ALTITUDE", "feet", "ind_alt"),
    ("PRESSURE ALTITUDE", "feet", "pres_alt"),
    ("DESIGN SPEED CLIMB", "knots", "v_climb"),
    ("DESIGN SPEED MIN ROTATION", "knots", "v_rot"),
    ("DESIGN TAKEOFF SPEED", "knots", "v_to"),
    ("DESIGN CRUISE ALT", "feet", "cruise_alt"),
    // what kind of aircraft this is (Trim picks its pages and force profile from these)
    ("IS TAIL DRAGGER", "bool", "tail_dragger"),
    ("SPOILER AVAILABLE", "bool", "spoiler_avail"),
    ("AUTOPILOT AVAILABLE", "bool", "ap_avail"),
    ("FLAPS NUM HANDLE POSITIONS", "number", "flap_positions"),
    ("NUMBER OF ENGINES", "number", "engines"),
    ("ENGINE TYPE", "enum", "engine_type"),
    ("IS GEAR RETRACTABLE", "bool", "retractable"),
];
const DEF_EFB: u32 = 3;
const REQ_EFB: u32 = 5;
const DEF_NAMES: u32 = 4;
const REQ_NAMES: u32 = 6;
/// One single-datum definition per settable EFB value, at DEF_SET_BASE + its index in EFB.
const DEF_SET_BASE: u32 = 100;
const STATIONS: usize = 12;

fn efb_settable(key: &str) -> bool {
    (key.starts_with("tank_")) || key.starts_with("pl_w")
}

static SETS: Mutex<Vec<(usize, f64)>> = Mutex::new(Vec::new());

/// Text simvars, once a second in their own (untagged) definition: (simvar, SimConnect string type, bytes, key).
const STRINGS: &[(&str, u32, usize, &str)] = &[
    ("TITLE", DATATYPE_STRING128, 128, "title"),
    ("ATC ID", DATATYPE_STRING32, 32, "atc_id"),
    ("GPS WP NEXT ID", DATATYPE_STRING32, 32, "wp_next"),
    ("GPS WP PREV ID", DATATYPE_STRING32, 32, "wp_prev"),
    ("CATEGORY", DATATYPE_STRING32, 32, "category"),
    ("ATC MODEL", DATATYPE_STRING32, 32, "atc_model"),
    ("ATC TYPE", DATATYPE_STRING32, 32, "atc_type"),
];
const DATATYPE_STRING32: u32 = 6;
const DATATYPE_STRING128: u32 = 8;
const DEF_STRINGS: u32 = 2;
const REQ_STRINGS: u32 = 3;
const PERIOD_SECOND: u32 = 4;

/// Keys with more than 3 decimals on the wire (positions: 0.001° is ~100 m).
const FINE: &[&str] = &["lat", "lon", "wp_next_lat", "wp_next_lon", "wp_prev_lat", "wp_prev_lon"];

/// TRANSPONDER CODE comes as BCO16 (0x7000 for 7000); decoded when every nibble is an octal digit, else taken as is.
fn squawk(v: f64) -> f64 {
    let n = v.max(0.0) as u32;
    if n <= 0xFFFF && (0..4).all(|i| (n >> (i * 4)) & 0xF <= 7) {
        ((n >> 12 & 0xF) * 1000 + (n >> 8 & 0xF) * 100 + (n >> 4 & 0xF) * 10 + (n & 0xF)) as f64
    } else {
        v
    }
}

/// Sim events the Mac may send (`{"t":"se","e":NAME,"v":n}` on the input channels, viewer_win.rs): the autopilot
/// panel, gear, flaps, brakes, lights, pause. Anything else is refused.
const EVENTS: &[&str] = &[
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
const EVENT_BASE: u32 = 100;

/// System events behind `"state"`, subscribed with these client event ids (below EVENT_BASE). Received as
/// SIMCONNECT_RECV_EVENT (FlightLoaded as _EVENT_FILENAME): uEventID at byte 16, dwData at 20.
const SYS_PAUSE: u32 = 10;
const SYS_SIM: u32 = 11;
const SYS_START: u32 = 12;
const SYS_STOP: u32 = 13;
const SYS_CRASHED: u32 = 14;
const SYS_LOADED: u32 = 15;
const SYS_EVENTS: &[(u32, &str)] = &[
    (SYS_PAUSE, "Pause_EX1"),
    (SYS_SIM, "Sim"),
    (SYS_START, "SimStart"),
    (SYS_STOP, "SimStop"),
    (SYS_CRASHED, "Crashed"),
    (SYS_LOADED, "FlightLoaded"),
];

/// Events waiting for the sim thread: (index in EVENTS, value).
static QUEUE: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

/// The Mac asked for a sim event. Unknown names are ignored; nothing queues while MSFS isn't connected.
fn event(name: &str, value: i64) {
    if !CONNECTED.load(Ordering::SeqCst) {
        return;
    }
    // not a sim event: the Mac's "read the route" button (saving the flight is how the route gets out of
    // MSFS 2024, and MSFS may adopt the saved file as its plan, so it only happens when asked)
    if name == "TRIM_READ_ROUTE" {
        ROUTE_REQUEST.store(true, Ordering::SeqCst);
        return;
    }
    // the EFB asking for an airport's runways and frequencies: "AIRPORT:UUBK"
    if let Some(icao) = name.strip_prefix("AIRPORT:") {
        let icao = icao.trim().to_ascii_uppercase();
        if !icao.is_empty() && icao.len() <= 8 && icao.chars().all(|c| c.is_ascii_alphanumeric()) {
            let mut q = APT_REQUESTS.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() < 16 && !q.contains(&icao) {
                q.push(icao);
            }
        }
        return;
    }
    // the EFB setting fuel or payload: "SET:tank_lm" with the value in hundredths
    if let Some(key) = name.strip_prefix("SET:") {
        match EFB.iter().position(|(_, _, k)| *k == key).filter(|_| efb_settable(key)) {
            Some(j) => {
                let mut q = SETS.lock().unwrap_or_else(|e| e.into_inner());
                if q.len() < 64 {
                    q.push((j, (value as f64 / 100.0).max(0.0)));
                }
            }
            None => log(&format!("sim: refused set {key:?}")),
        }
        return;
    }
    match EVENTS.iter().position(|e| *e == name) {
        Some(i) => {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if q.len() < 64 {
                q.push((i, value as i32 as u32));
            }
        }
        None => log(&format!("sim: refused event {name:?}")),
    }
}

static CONNECTED: AtomicBool = AtomicBool::new(false);
static ROUTE_REQUEST: AtomicBool = AtomicBool::new(false);

fn joy_kind() -> String {
    crate::joy()
}

// ---- SimConnect's C API (SimConnect.h), the few calls used ------------------------------------------------

type Handle = *mut c_void;
type FnOpen = unsafe extern "system" fn(*mut Handle, *const c_char, *mut c_void, u32, Handle, u32) -> i32;
type FnClose = unsafe extern "system" fn(Handle) -> i32;
type FnAdd = unsafe extern "system" fn(Handle, u32, *const c_char, *const c_char, u32, f32, u32) -> i32;
type FnRequest = unsafe extern "system" fn(Handle, u32, u32, u32, u32, u32, u32, u32, u32) -> i32;
type FnDispatch = unsafe extern "system" fn(Handle, *mut *mut u8, *mut u32) -> i32;
type FnLastId = unsafe extern "system" fn(Handle, *mut u32) -> i32;
type FnState = unsafe extern "system" fn(Handle, u32, *const c_char) -> i32;
type FnMapEvent = unsafe extern "system" fn(Handle, u32, *const c_char) -> i32;
type FnTransmit = unsafe extern "system" fn(Handle, u32, u32, u32, u32, u32) -> i32;
type FnSave = unsafe extern "system" fn(Handle, *const c_char, *const c_char, *const c_char, u32) -> i32;
type FnSetData = unsafe extern "system" fn(Handle, u32, u32, u32, u32, u32, *const c_void) -> i32;
type FnFacList = unsafe extern "system" fn(Handle, u32, u32) -> i32;
type FnFacDef = unsafe extern "system" fn(Handle, u32, *const c_char) -> i32;
type FnFacData = unsafe extern "system" fn(Handle, u32, u32, *const c_char, *const c_char) -> i32;
type FnSubscribe = unsafe extern "system" fn(Handle, u32, *const c_char) -> i32;

struct Api {
    open: FnOpen,
    close: FnClose,
    add: FnAdd,
    request: FnRequest,
    dispatch: FnDispatch,
    last_id: FnLastId,
    state: FnState,
    map_event: FnMapEvent,
    transmit: FnTransmit,
    save: Option<FnSave>,
    set_data: FnSetData,
    fac_list: Option<FnFacList>,
    fac_def: Option<FnFacDef>,
    fac_data: Option<FnFacData>,
    subscribe: Option<FnSubscribe>,
}

const DATATYPE_FLOAT64: u32 = 4;
const OBJECT_USER: u32 = 0;
const PERIOD_SIM_FRAME: u32 = 3;
const FLAG_TAGGED: u32 = 2;
const RECV_EXCEPTION: u32 = 1;
const RECV_OPEN: u32 = 2;
const RECV_QUIT: u32 = 3;
const RECV_EVENT: u32 = 4;
const RECV_EVENT_FILENAME: u32 = 6;
const RECV_SIMOBJECT_DATA: u32 = 8;
const RECV_SYSTEM_STATE: u32 = 15;
const RECV_AIRPORT_LIST: u32 = 18;
const RECV_FACILITY_DATA: u32 = 28;
const RECV_FACILITY_DATA_END: u32 = 29;
const REQ_APT_LIST: u32 = 7;
const DEF_FAC: u32 = 10;
/// Facility data requests: FAC_REQ_BASE + a counter.
const FAC_REQ_BASE: u32 = 1000;

/// What the facility definition asks for, in order. Field sizes from the SDK's facility tables: the parser checks
/// each record's size against these and logs a mismatch, so a wrong guess shows up in agent.log.
const FAC_FIELDS: &[&str] = &[
    "OPEN AIRPORT", "LATITUDE", "LONGITUDE", "ALTITUDE", "NAME", "N_RUNWAYS", "N_FREQUENCIES",
    "OPEN RUNWAY", "LATITUDE", "LONGITUDE", "ALTITUDE", "HEADING", "LENGTH", "WIDTH",
    "PRIMARY_NUMBER", "PRIMARY_DESIGNATOR", "SECONDARY_NUMBER", "SECONDARY_DESIGNATOR", "SURFACE", "CLOSE RUNWAY",
    "OPEN FREQUENCY", "TYPE", "FREQUENCY", "NAME", "CLOSE FREQUENCY",
    "CLOSE AIRPORT",
];
const FAC_AIRPORT_BYTES: usize = 8 * 3 + 32 + 4 + 4;
const FAC_RUNWAY_BYTES: usize = 8 * 3 + 4 * 3 + 4 * 5;
const FAC_FREQ_BYTES: usize = 4 + 4 + 64;

static APT_REQUESTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn rdf32(p: &[u8], off: usize) -> Option<f32> {
    p.get(off..off + 4).map(|b| f32::from_le_bytes(b.try_into().unwrap()))
}
fn rdstr(p: &[u8], off: usize, len: usize) -> String {
    let raw = p.get(off..(off + len).min(p.len())).unwrap_or(&[]);
    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).trim().to_string()
}
/// Great-circle distance (nm) and initial true bearing (°) from a to b.
fn dist_brg(la1: f64, lo1: f64, la2: f64, lo2: f64) -> (f64, f64) {
    let (p1, p2, dl) = (la1.to_radians(), la2.to_radians(), (lo2 - lo1).to_radians());
    let a = ((p2 - p1) / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    let d = 2.0 * a.sqrt().asin() * 3440.065;
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    (d, (y.atan2(x).to_degrees() + 360.0) % 360.0)
}
const UNUSED: u32 = 0xFFFF_FFFF;
const DEF: u32 = 1;
const REQ_DATA: u32 = 1;
const REQ_STATE: u32 = 2;
const REQ_PLAN: u32 = 4;

/// The loaded flight plan's waypoints, read from the .PLN file the sim names (system state "FlightPlan"):
/// SimConnect has simvars for the previous and next waypoint only. `<ATCWaypoint id="X">` ... `<WorldPosition>
/// N58° 6' 22.00",E38° 55' 44.00",+000423.00</WorldPosition>`.
fn read_plan(path: &str) -> Option<Vec<Value>> {
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
    let mut out = Vec::new();
    for chunk in text.split("<ATCWaypoint").skip(1) {
        let id = chunk.split("id=\"").nth(1).and_then(|r| r.split('"').next()).unwrap_or("").to_string();
        let Some(pos) = chunk.split("<WorldPosition>").nth(1).and_then(|r| r.split("</WorldPosition>").next()) else { continue };
        let mut parts = pos.split(',');
        let (Some(la), Some(lo)) = (parts.next().and_then(dms), parts.next().and_then(dms)) else { continue };
        out.push(json!({"id": id, "lat": (la * 1e6).round() / 1e6, "lon": (lo * 1e6).round() / 1e6}));
    }
    (out.len() >= 2).then_some(out)
}

/// The route in a saved flight (.FLT), which MSFS 2024 writes where it writes no .PLN: section
/// [ATC_RequestedFlightPlan.0], lines `waypoint.N=region, ident, , name, type, N58° 6.2833', E38° 55.8333', +000416.05, …`.
/// Types: A airport, I intersection, V VOR, N NDB, P pattern point (takeoff, final…), E top of climb / descent.
/// The map gets the real fixes (no P or E); `names` keeps every ident and name, to tell when the GPS's next
/// waypoint is still on this route.
fn read_flt(path: &str) -> Option<(Vec<Value>, Vec<String>, Value)> {
    let text = String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned();
    // the active plan when there is one (after the flight starts), else the requested one (in the menus)
    let has_active = text.lines().any(|l| l.trim().eq_ignore_ascii_case("[ATC_ActiveFlightPlan.0]"));
    let section = if has_active { "[ATC_ActiveFlightPlan.0]" } else { "[ATC_RequestedFlightPlan.0]" };
    let mut in_plan = false;
    let mut points: Vec<(u32, Value)> = Vec::new();
    let mut names = Vec::new();
    let mut plan = Map::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_plan = line.eq_ignore_ascii_case(section);
            continue;
        }
        // the plan's header: title=Staroselye Airport to Donetsk Airport, type=IFR, cruising_altitude=25000,
        // departure_id=UUBK, N58° …, departure_name=…, destination_id=…, destination_name=…
        if in_plan {
            if let Some((k, v)) = line.split_once('=') {
                let k = k.trim().to_ascii_lowercase();
                let first = v.split(',').next().unwrap_or("").trim();
                match k.as_str() {
                    "title" => { plan.insert("title".into(), json!(v.trim())); }
                    "type" => { plan.insert("type".into(), json!(first)); }
                    "cruising_altitude" => { plan.insert("cruise".into(), json!(first.parse::<f64>().unwrap_or(0.0))); }
                    "departure_id" => { plan.insert("dep".into(), json!(first)); }
                    "destination_id" => { plan.insert("dest".into(), json!(first)); }
                    "departure_name" => { plan.insert("dep_name".into(), json!(v.trim())); }
                    "destination_name" => { plan.insert("dest_name".into(), json!(v.trim())); }
                    _ => {}
                }
            }
        }
        if !in_plan || line.len() < 9 || !line[..9].eq_ignore_ascii_case("waypoint.") {
            continue;
        }
        let rest = &line[9..];
        let Some((idx, body)) = rest.split_once('=') else { continue };
        let Ok(idx) = idx.trim().parse::<u32>() else { continue };
        let f: Vec<&str> = body.split(',').map(str::trim).collect();
        if f.len() < 8 {
            continue;
        }
        let (ident, name, kind) = (f[1], f[3], f[4]);
        names.push(ident.to_string());
        names.push(name.to_string());
        // E (top of climb / descent) sits on the next fix's spot; P (takeoff, downwind, final…) shapes a VFR
        // route, so it stays with its kind for the map to draw small
        if kind == "E" {
            continue;
        }
        let (Some(la), Some(lo)) = (dms(f[5]), dms(f[6])) else { continue };
        let alt = f[7].trim_start_matches('+').parse::<f64>().unwrap_or(0.0).round();
        let label = if kind == "P" || ident.is_empty() { name.trim_start_matches("TT:ATC.VFR_PATTERN.") } else { ident };
        points.push((idx, json!({"id": label, "lat": (la * 1e6).round() / 1e6, "lon": (lo * 1e6).round() / 1e6,
                                 "alt": alt, "kind": kind})));
    }
    points.sort_by_key(|(i, _)| *i);
    (points.len() >= 2).then(|| (points.into_iter().map(|(_, v)| v).collect(), names, Value::Object(plan)))
}

/// "N58° 6' 22.00\"" → 58.106; S and W are negative.
fn dms(s: &str) -> Option<f64> {
    let s = s.trim();
    let sign = match s.chars().next()? { 'S' | 's' | 'W' | 'w' => -1.0, 'N' | 'n' | 'E' | 'e' => 1.0, _ => return None };
    let nums: Vec<f64> = s[1..]
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse().ok())
        .collect();
    let v = nums.first()? + nums.get(1).unwrap_or(&0.0) / 60.0 + nums.get(2).unwrap_or(&0.0) / 3600.0;
    Some(sign * v)
}

fn candidates() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("SIMCONNECT_DLL") {
        v.push(p);
    }
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        v.push(d.join("SimConnect.dll").display().to_string());
        v.push(d.join("venv\\Lib\\site-packages\\SimConnect\\SimConnect.dll").display().to_string());
    }
    for sdk in ["C:\\MSFS 2024 SDK", "C:\\MSFS SDK"] {
        v.push(format!("{sdk}\\SimConnect SDK\\lib\\SimConnect.dll"));
    }
    // the remote-desk PC agent's copy (MOZA Cockpit's x64 SimConnect.dll), if that agent is installed here
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        v.push(format!("{l}\\pc-waker\\SimConnect.dll"));
    }
    v.push("SimConnect.dll".into());
    v
}

fn load() -> Option<(Api, String)> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    for path in candidates() {
        if path.contains('\\') && !std::path::Path::new(&path).exists() {
            continue;
        }
        let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let lib = unsafe { LoadLibraryW(wide.as_ptr()) };
        if lib.is_null() {
            continue;
        }
        let sym = |name: &[u8]| unsafe { GetProcAddress(lib, name.as_ptr()) };
        macro_rules! f {
            ($n:literal) => {
                match sym(concat!($n, "\0").as_bytes()) {
                    Some(p) => unsafe { std::mem::transmute(p) },
                    None => {
                        log(&format!("sim: {path} has no {}", $n));
                        continue;
                    }
                }
            };
        }
        let api = Api {
            open: f!("SimConnect_Open"),
            close: f!("SimConnect_Close"),
            add: f!("SimConnect_AddToDataDefinition"),
            request: f!("SimConnect_RequestDataOnSimObject"),
            dispatch: f!("SimConnect_GetNextDispatch"),
            last_id: f!("SimConnect_GetLastSentPacketID"),
            state: f!("SimConnect_RequestSystemState"),
            map_event: f!("SimConnect_MapClientEventToSimEvent"),
            transmit: f!("SimConnect_TransmitClientEvent"),
            set_data: f!("SimConnect_SetDataOnSimObject"),
            fac_list: sym(b"SimConnect_RequestFacilitiesList_EX1\0").map(|p| unsafe { std::mem::transmute::<_, FnFacList>(p) }),
            fac_def: sym(b"SimConnect_AddToFacilityDefinition\0").map(|p| unsafe { std::mem::transmute::<_, FnFacDef>(p) }),
            fac_data: sym(b"SimConnect_RequestFacilityData\0").map(|p| unsafe { std::mem::transmute::<_, FnFacData>(p) }),
            save: sym(b"SimConnect_FlightSave\0").map(|p| unsafe { std::mem::transmute::<_, FnSave>(p) }),
            subscribe: sym(b"SimConnect_SubscribeToSystemEvent\0").map(|p| unsafe { std::mem::transmute::<_, FnSubscribe>(p) }),
        };
        return Some((api, path));
    }
    None
}

fn rd32(p: &[u8], off: usize) -> Option<u32> {
    p.get(off..off + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
}
fn rdf64(p: &[u8], off: usize) -> Option<f64> {
    p.get(off..off + 8).map(|b| f64::from_le_bytes(b.try_into().unwrap()))
}

/// The thread: load the DLL, connect to the sim (again whenever it goes), read, send.
fn run() {
    let session = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0) % 1_000_000_000) as u64;
    // (not while DCS is sending: "MSFS isn't running" would only confuse the Mac then)
    let status = |st: &str| {
        if !crate::dcs::live() {
            broadcast(&json!({"sim": {"st": st, "joy": joy_kind()}, "s": session}).to_string())
        }
    };
    let mut api = None;
    let mut told_missing = false;
    let mut seq: u64 = 0;
    loop {
        if !anyone_listening() {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        if api.is_none() {
            match load() {
                Some((a, path)) => {
                    log(&format!("sim: using {path}"));
                    api = Some(a);
                }
                None => {
                    if !told_missing {
                        told_missing = true;
                        log("sim: no SimConnect.dll found (set SIMCONNECT_DLL, or put one next to the exe)");
                    }
                    status("no SimConnect.dll on the PC");
                    std::thread::sleep(Duration::from_secs(2));
                    continue;
                }
            }
        }
        let a = api.as_ref().unwrap();
        match connect(a) {
            Some(h) => {
                log("sim: connected to the simulator");
                CONNECTED.store(true, Ordering::SeqCst);
                session_loop(a, h, session, &mut seq, &status);
                CONNECTED.store(false, Ordering::SeqCst);
                QUEUE.lock().unwrap_or_else(|e| e.into_inner()).clear();
                unsafe { (a.close)(h) };
                log("sim: disconnected");
            }
            None => {
                status("MSFS isn't running");
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }
}

fn connect(a: &Api) -> Option<Handle> {
    let mut h: Handle = std::ptr::null_mut();
    let name = CString::new("Trim force feedback").unwrap();
    let hr = unsafe { (a.open)(&mut h, name.as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut(), 0) };
    if hr < 0 || h.is_null() {
        return None;
    }
    // which packet added which simvar, so an exception names the simvar
    let mut sent: Vec<(u32, &str)> = Vec::new();
    for (i, (name, unit, _)) in DATUMS.iter().enumerate() {
        let n = CString::new(*name).unwrap();
        let u = CString::new(*unit).unwrap();
        unsafe { (a.add)(h, DEF, n.as_ptr(), u.as_ptr(), DATATYPE_FLOAT64, 0.0, i as u32) };
        let mut id = 0u32;
        unsafe { (a.last_id)(h, &mut id) };
        sent.push((id, name));
    }
    for (i, name) in EVENTS.iter().enumerate() {
        let n = CString::new(*name).unwrap();
        unsafe { (a.map_event)(h, EVENT_BASE + i as u32, n.as_ptr()) };
        let mut id = 0u32;
        unsafe { (a.last_id)(h, &mut id) };
        sent.push((id, name));
    }
    for (name, ty, _, _) in STRINGS {
        let n = CString::new(*name).unwrap();
        // strings take no unit (NULL, as in the SDK's samples)
        unsafe { (a.add)(h, DEF_STRINGS, n.as_ptr(), std::ptr::null(), *ty, 0.0, UNUSED) };
        let mut id = 0u32;
        unsafe { (a.last_id)(h, &mut id) };
        sent.push((id, name));
    }
    unsafe { (a.request)(h, REQ_STRINGS, DEF_STRINGS, OBJECT_USER, PERIOD_SECOND, 0, 0, 0, 0) };
    // the EFB: its numbers once a second, one definition per settable value, and the payload stations' names
    for (i, (name, unit, key)) in EFB.iter().enumerate() {
        let n = CString::new(*name).unwrap();
        let u = CString::new(*unit).unwrap();
        unsafe { (a.add)(h, DEF_EFB, n.as_ptr(), u.as_ptr(), DATATYPE_FLOAT64, 0.0, i as u32) };
        let mut id = 0u32;
        unsafe { (a.last_id)(h, &mut id) };
        sent.push((id, name));
        if efb_settable(key) {
            unsafe { (a.add)(h, DEF_SET_BASE + i as u32, n.as_ptr(), u.as_ptr(), DATATYPE_FLOAT64, 0.0, UNUSED) };
        }
    }
    unsafe { (a.request)(h, REQ_EFB, DEF_EFB, OBJECT_USER, PERIOD_SECOND, FLAG_TAGGED, 0, 0, 0) };
    for i in 1..=STATIONS {
        let n = CString::new(format!("PAYLOAD STATION NAME:{i}")).unwrap();
        unsafe { (a.add)(h, DEF_NAMES, n.as_ptr(), std::ptr::null(), DATATYPE_STRING32, 0.0, UNUSED) };
    }
    unsafe { (a.request)(h, REQ_NAMES, DEF_NAMES, OBJECT_USER, PERIOD_SECOND, 0, 0, 0, 0) };
    if let Some(def) = a.fac_def {
        for f in FAC_FIELDS {
            let n = CString::new(*f).unwrap();
            unsafe { def(h, DEF_FAC, n.as_ptr()) };
            let mut id = 0u32;
            unsafe { (a.last_id)(h, &mut id) };
            sent.push((id, f));
        }
    }
    if let Some(subscribe) = a.subscribe {
        for (id, name) in SYS_EVENTS {
            let n = CString::new(*name).unwrap();
            unsafe { subscribe(h, *id, n.as_ptr()) };
            let mut sid = 0u32;
            unsafe { (a.last_id)(h, &mut sid) };
            sent.push((sid, name));
        }
    }
    let hr = unsafe { (a.request)(h, REQ_DATA, DEF, OBJECT_USER, PERIOD_SIM_FRAME, FLAG_TAGGED, 0, 0, 0) };
    if hr < 0 {
        log(&format!("sim: data request refused (0x{hr:08x})"));
        unsafe { (a.close)(h) };
        return None;
    }
    *SENT.lock().unwrap_or_else(|e| e.into_inner()) = sent.into_iter().map(|(i, n)| (i, n.to_string())).collect();
    Some(h)
}

static SENT: Mutex<Vec<(u32, String)>> = Mutex::new(Vec::new());

fn session_loop(a: &Api, h: Handle, session: u64, seq: &mut u64, status: &dyn Fn(&str)) {
    let mut last_data = Instant::now();
    let mut last_sent = Instant::now() - Duration::from_secs(1);
    let mut last_status = Instant::now();
    let mut last_check = Instant::now();
    let mut flying: Option<bool> = None;
    let mut pending: Option<Map<String, Value>> = None;
    let mut texts: Map<String, Value> = Map::new();
    let state_name = CString::new("Sim").unwrap();
    let plan_name = CString::new("FlightPlan").unwrap();
    let (mut plan_path, mut plan_stamp) = (String::from("?"), None);
    let mut route: Option<Vec<Value>> = None;
    let mut route_v = 0u32;
    let mut last_route = Instant::now();
    // MSFS 2024 names no plan file ("FlightPlan" is just ".PLN"): save the flight, which writes a .PLN beside it
    let save_base = std::env::var("LOCALAPPDATA").map(|d| format!("{d}\\pc-waker\\trim-route")).unwrap_or_default();
    let mut save_sent: Option<Instant> = None;
    let mut save_tries = 0u32;
    let mut save_route_for = String::new();
    let mut route_names: Vec<String> = Vec::new();
    let mut still_since: Option<Instant> = None;
    let mut in_menu = false;
    // the system events: Pause_EX1's flags (0 = not paused), and Crashed until the next SimStart / FlightLoaded
    let mut pause_flags: u32 = 0;
    let mut crashed = false;
    // whether a flight is running for "state": the Sim state poll, sped up by the Sim/SimStart/SimStop events.
    // (`flying` stays the poll alone, as before, since it drives the "flying" key SimLink.swift reads)
    let mut sim_running: Option<bool> = None;
    let mut last_is_ac: Option<bool> = None;
    let mut last_state = "";
    let mut flying_since: Option<Instant> = None;
    let mut plan_meta: Option<Value> = None;
    let mut switches: std::collections::HashMap<&str, Option<f64>> = std::collections::HashMap::new();
    let mut last_mix: Option<f64> = None;
    let mut last_thr: Option<f64> = None;
    let mut efb_pending: Option<Map<String, Value>> = None;
    let mut station_names: Vec<String> = Vec::new();
    // airports: the nearest ones (every 30 s in flight) and full records asked for by the Mac or the plan
    let mut last_pos: Option<(f64, f64)> = None;
    let mut last_near = Instant::now() - Duration::from_secs(60);
    let mut apt_list: Vec<(String, f64, f64, f64)> = Vec::new();
    let mut near_pending: Option<Value> = None;
    let mut fac_next = FAC_REQ_BASE;
    let mut fac_open: std::collections::HashMap<u32, (String, Map<String, Value>, Vec<Value>, Vec<Value>)> =
        std::collections::HashMap::new();
    let mut apt_out: Vec<Value> = Vec::new();
    let mut fac_size_warned = false;
    let mut plan_airports = String::new();
    let mut ac_logged = String::new();
    let mut last_addon_ap: Option<(&str, bool)> = None;
    let mut last_lever_log = Instant::now() - Duration::from_secs(10);
    // in the menus the mission's planned route is the useful thing: read it every 15 s while there
    let mut last_menu_save = Instant::now() - Duration::from_secs(60);
    let mut menu_save = false;
    loop {
        // drain everything queued
        loop {
            let mut p: *mut u8 = std::ptr::null_mut();
            let mut n = 0u32;
            let hr = unsafe { (a.dispatch)(h, &mut p, &mut n) };
            if hr < 0 || p.is_null() || n < 12 {
                break;
            }
            let buf = unsafe { std::slice::from_raw_parts(p as *const u8, n as usize) };
            match rd32(buf, 8).unwrap_or(0) {
                RECV_QUIT => return,
                RECV_OPEN => {}
                RECV_EVENT | RECV_EVENT_FILENAME => {
                    let (id, data) = (rd32(buf, 16).unwrap_or(0), rd32(buf, 20).unwrap_or(0));
                    match id {
                        SYS_PAUSE => {
                            if data != pause_flags {
                                log(&format!("sim: Pause_EX1 {data}"));
                            }
                            pause_flags = data;
                        }
                        SYS_SIM => sim_running = Some(data != 0),
                        SYS_START => {
                            sim_running = Some(true);
                            crashed = false;
                        }
                        SYS_STOP => sim_running = Some(false),
                        SYS_CRASHED => {
                            log("sim: Crashed");
                            crashed = true;
                        }
                        SYS_LOADED => {
                            log(&format!("sim: FlightLoaded {}", rdstr(buf, 24, 260)));
                            crashed = false;
                        }
                        _ => {}
                    }
                }
                RECV_EXCEPTION => {
                    let (ex, send, idx) = (rd32(buf, 12).unwrap_or(0), rd32(buf, 16).unwrap_or(0), rd32(buf, 20).unwrap_or(0));
                    let what = SENT.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(i, _)| *i == send).map(|(_, n)| n.clone());
                    log(&format!("sim: exception {ex} on {} (parameter {idx})", what.unwrap_or_else(|| format!("packet {send}"))));
                }
                RECV_SYSTEM_STATE if rd32(buf, 12) == Some(REQ_PLAN) => {
                    let raw = buf.get(24..(24 + 260).min(buf.len())).unwrap_or(&[]);
                    let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                    let path = String::from_utf8_lossy(&raw[..end]).to_string();
                    let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                    if path != plan_path || stamp != plan_stamp {
                        plan_path = path.clone();
                        plan_stamp = stamp;
                        // MSFS 2024 names the flight's .FLT (MISSIONS\Custom\CustomFlight\CustomFlight.FLT), rewritten
                        // whenever the flight is set up in the menus; MSFS 2020 named a .PLN
                        let is_flt = path.to_ascii_lowercase().ends_with(".flt");
                        if is_flt {
                            let got = read_flt(&path);
                            route_names = got.as_ref().map(|(_, n, _)| n.clone()).unwrap_or_default();
                            plan_meta = got.as_ref().map(|(_, _, m)| m.clone());
                            route = got.map(|(r, _, _)| r);
                        } else {
                            route = if path.is_empty() { None } else { read_plan(&path) };
                            route_names.clear();
                            plan_meta = None;
                        }
                        route_v += 1;
                        last_route = Instant::now() - Duration::from_secs(60);
                        log(&format!("sim: flight plan {}: {}", if path.is_empty() { "(none)" } else { &path },
                            route.as_ref().map(|r| format!("{} waypoints", r.len())).unwrap_or_else(|| "no route read".into())));
                    }
                }
                RECV_SYSTEM_STATE => {
                    let now = rd32(buf, 16).map(|v| v != 0);
                    sim_running = now;
                    if now != flying {
                        flying = now;
                        log(&format!("sim: {}", if now == Some(true) { "in flight" } else { "not in flight" }));
                    }
                }
                RECV_AIRPORT_LIST if rd32(buf, 12) == Some(REQ_APT_LIST) => {
                    // header, then entries of ident[6] region[3] (fixed-size) and three f64: lat, lon, alt (m)
                    let (count, entry, out_of) =
                        (rd32(buf, 16).unwrap_or(0) as usize, rd32(buf, 20).unwrap_or(0), rd32(buf, 24).unwrap_or(1));
                    if entry == 0 {
                        apt_list.clear();
                    }
                    if count > 0 && buf.len() >= 28 {
                        let size = (buf.len() - 28) / count;
                        for k in 0..count {
                            let off = 28 + k * size;
                            if size < 24 + 6 {
                                break;
                            }
                            let id = rdstr(buf, off, 6);
                            let (Some(la), Some(lo), Some(al)) =
                                (rdf64(buf, off + size - 24), rdf64(buf, off + size - 16), rdf64(buf, off + size - 8)) else { continue };
                            if !id.is_empty() && la.abs() <= 90.0 && lo.abs() <= 180.0 {
                                apt_list.push((id, la, lo, al));
                            }
                        }
                    }
                    if entry + 1 >= out_of {
                        log(&format!("sim: airport list: {} airports in {} part(s)", apt_list.len(), out_of));
                        if let Some((pla, plo)) = last_pos {
                            let mut near: Vec<(f64, f64, &(String, f64, f64, f64))> =
                                apt_list.iter().map(|a| { let (d, b) = dist_brg(pla, plo, a.1, a.2); (d, b, a) }).collect();
                            near.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
                            near_pending = Some(Value::Array(near.iter().take(15).map(|(d, b, a)| json!({
                                "id": a.0, "lat": (a.1 * 1e5).round() / 1e5, "lon": (a.2 * 1e5).round() / 1e5,
                                "elev": (a.3 * 3.28084).round(), "dist": (d * 10.0).round() / 10.0, "brg": b.round(),
                            })).collect()));
                        }
                    }
                }
                RECV_FACILITY_DATA => {
                    // UserRequestId 12, UniqueRequestId 16, ParentUniqueRequestId 20, Type 24, IsListItem 28,
                    // ItemIndex 32, ListSize 36, data from 40
                    let req = rd32(buf, 12).unwrap_or(0);
                    let kind = rd32(buf, 24).unwrap_or(99);
                    let data = &buf[40.min(buf.len())..];
                    let want = match kind { 0 => FAC_AIRPORT_BYTES, 1 => FAC_RUNWAY_BYTES, 3 => FAC_FREQ_BYTES, _ => 0 };
                    if want > 0 && data.len() < want && !fac_size_warned {
                        fac_size_warned = true;
                        log(&format!("sim: facility record type {kind} has {} bytes, expected {want}", data.len()));
                    }
                    if let Some((_, apt, rwys, freqs)) = fac_open.get_mut(&req) {
                        match kind {
                            0 if data.len() >= FAC_AIRPORT_BYTES => {
                                apt.insert("lat".into(), json!(rdf64(data, 0).unwrap_or(0.0)));
                                apt.insert("lon".into(), json!(rdf64(data, 8).unwrap_or(0.0)));
                                apt.insert("elev".into(), json!((rdf64(data, 16).unwrap_or(0.0) * 3.28084).round()));
                                apt.insert("name".into(), json!(rdstr(data, 24, 32)));
                            }
                            1 if data.len() >= FAC_RUNWAY_BYTES => {
                                rwys.push(json!({
                                    "lat": rdf64(data, 0).unwrap_or(0.0), "lon": rdf64(data, 8).unwrap_or(0.0),
                                    "elev": (rdf64(data, 16).unwrap_or(0.0) * 3.28084).round(),
                                    "hdg": (rdf32(data, 24).unwrap_or(0.0) as f64 * 10.0).round() / 10.0,
                                    "len_ft": (rdf32(data, 28).unwrap_or(0.0) as f64 * 3.28084).round(),
                                    "wid_ft": (rdf32(data, 32).unwrap_or(0.0) as f64 * 3.28084).round(),
                                    "p_num": rd32(data, 36).unwrap_or(0), "p_des": rd32(data, 40).unwrap_or(0),
                                    "s_num": rd32(data, 44).unwrap_or(0), "s_des": rd32(data, 48).unwrap_or(0),
                                    "surface": rd32(data, 52).unwrap_or(0),
                                }));
                            }
                            3 if data.len() >= FAC_FREQ_BYTES => {
                                freqs.push(json!({
                                    "type": rd32(data, 0).unwrap_or(0), "hz": rd32(data, 4).unwrap_or(0),
                                    "name": rdstr(data, 8, 64),
                                }));
                            }
                            _ => {}
                        }
                    }
                }
                RECV_FACILITY_DATA_END => {
                    let req = rd32(buf, 12).unwrap_or(0);
                    if let Some((icao, mut apt, rwys, freqs)) = fac_open.remove(&req) {
                        log(&format!("sim: airport {icao}: {} runways, {} frequencies", rwys.len(), freqs.len()));
                        apt.insert("icao".into(), json!(icao));
                        apt.insert("runways".into(), Value::Array(rwys));
                        apt.insert("freqs".into(), Value::Array(freqs));
                        if apt_out.len() < 8 {
                            apt_out.push(Value::Object(apt));
                        }
                    }
                }
                RECV_SIMOBJECT_DATA if rd32(buf, 12) == Some(REQ_EFB) => {
                    let count = rd32(buf, 36).unwrap_or(0) as usize;
                    let mut e = Map::new();
                    let mut off = 40;
                    for _ in 0..count.min(EFB.len()) {
                        let (Some(id), Some(v)) = (rd32(buf, off), rdf64(buf, off + 4)) else { break };
                        off += 12;
                        if let Some((_, _, key)) = EFB.get(id as usize) {
                            if v.is_finite() {
                                e.insert((*key).into(), json!((v * 100.0).round() / 100.0));
                            }
                        }
                    }
                    e.insert("pl_names".into(), json!(station_names));
                    // what aircraft this is, logged once per change
                    let t = |k: &str| texts.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let f = |k: &str| e.get(k).and_then(|v| v.as_f64()).map_or("?".to_string(), |v| format!("{v}"));
                    let ac = format!(
                        "{:?}: category={:?} model={:?} type={:?} engines={} engine_type={} retract={} tail={} spoilers={} ap={} flaps={} stations={}",
                        t("title"), t("category"), t("atc_model"), t("atc_type"), f("engines"), f("engine_type"),
                        f("retractable"), f("tail_dragger"), f("spoiler_avail"), f("ap_avail"), f("flap_positions"), f("pl_n"));
                    if ac != ac_logged && !t("title").is_empty() {
                        log(&format!("sim: aircraft {ac}"));
                        ac_logged = ac;
                    }
                    efb_pending = Some(e);
                }
                RECV_SIMOBJECT_DATA if rd32(buf, 12) == Some(REQ_NAMES) => {
                    let mut off = 40;
                    station_names.clear();
                    for _ in 0..STATIONS {
                        let Some(raw) = buf.get(off..off + 32) else { break };
                        off += 32;
                        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                        station_names.push(String::from_utf8_lossy(&raw[..end]).trim().to_string());
                    }
                }
                RECV_SIMOBJECT_DATA if rd32(buf, 12) == Some(REQ_STRINGS) => {
                    // fixed-size, NUL-terminated strings one after another
                    let mut off = 40;
                    for (_, _, len, key) in STRINGS {
                        let Some(raw) = buf.get(off..off + len) else { break };
                        off += len;
                        let end = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                        texts.insert((*key).into(), json!(String::from_utf8_lossy(&raw[..end]).trim().to_string()));
                    }
                }
                RECV_SIMOBJECT_DATA => {
                    let count = rd32(buf, 36).unwrap_or(0) as usize;
                    let mut m = Map::new();
                    let mut off = 40;
                    for _ in 0..count.min(DATUMS.len()) {
                        let (Some(id), Some(v)) = (rd32(buf, off), rdf64(buf, off + 4)) else { break };
                        off += 12;
                        if let Some((_, _, key)) = DATUMS.get(id as usize) {
                            if v.is_finite() {
                                let v = if *key == "xpdr" { squawk(v) } else { v };
                                let k = if FINE.contains(key) { 1e6 } else { 1e3 };
                                m.insert((*key).into(), json!((v * k).round() / k));
                            }
                        }
                    }
                    // the EX1 brakes, where the sim has them, are the ones to report
                    for (ex, k) in [("brake_l_ex1", "brake_l"), ("brake_r_ex1", "brake_r")] {
                        if let Some(v) = m.remove(ex) {
                            m.insert(k.into(), v);
                        }
                    }
                    // total fuel flow over the engines
                    let lbgal = m.get("fuel_lbgal").and_then(|v| v.as_f64()).filter(|w| *w > 1.0).unwrap_or(6.0);
                    let per: Vec<f64> = (1..=4).map(|i| m.remove(&format!("ff{i}")).and_then(|v| v.as_f64()).unwrap_or(0.0) / lbgal).collect();
                    let ff: f64 = per.iter().sum();
                    // per engine: [{"rpm","n1","thr","ff","oil_t","oil_p"}] for the engines the aircraft has
                    let n = m.get("n_eng").and_then(|v| v.as_f64()).unwrap_or(1.0).clamp(1.0, 4.0) as usize;
                    let mut engines = Vec::new();
                    for i in 1..=4usize {
                        let mut take = |k: &str| m.remove(&format!("e{i}_{k}")).unwrap_or(Value::Null);
                        let e = json!({
                            "rpm": take("rpm"), "n1": take("n1"), "thr": take("thr"),
                            "oil_t": take("oilt"), "oil_p": take("oilp"),
                            "ff": (per[i - 1] * 100.0).round() / 100.0,
                        });
                        if i <= n { engines.push(e); }
                    }
                    if !m.is_empty() { m.insert("eng".into(), Value::Array(engines)); }
                    if !m.is_empty() {
                        m.insert("ff".into(), json!((ff * 100.0).round() / 100.0));
                        last_data = Instant::now();
                        pending = Some(m);
                    }
                }
                _ => {}
            }
        }
        // the Mac's button presses (autopilot panel, gear, lights...)
        let events: Vec<(usize, u32)> = std::mem::take(&mut *QUEUE.lock().unwrap_or_else(|e| e.into_inner()));
        for (i, v) in events {
            // levers stream up to 25 a second: log those once every 2 s at most
            let lever = EVENTS[i].contains("THROTTLE") || EVENTS[i].contains("MIXTURE_SET");
            if !lever || last_lever_log.elapsed() > Duration::from_secs(2) {
                if lever {
                    last_lever_log = Instant::now();
                }
                log(&format!("sim: event {} {}", EVENTS[i], v as i32));
            }
            // SIMCONNECT_GROUP_PRIORITY_HIGHEST with SIMCONNECT_EVENT_FLAG_GROUPID_IS_PRIORITY
            if unsafe { (a.transmit)(h, OBJECT_USER, EVENT_BASE + i as u32, v, 1, 0x10) } < 0 {
                log(&format!("sim: {} not sent", EVENTS[i]));
            }
        }
        // the EFB's fuel and payload changes
        let sets: Vec<(usize, f64)> = std::mem::take(&mut *SETS.lock().unwrap_or_else(|e| e.into_inner()));
        for (j, v) in sets {
            let hr = unsafe { (a.set_data)(h, DEF_SET_BASE + j as u32, OBJECT_USER, 0, 0, 8, &v as *const f64 as *const c_void) };
            log(&format!("sim: set {} = {v}{}", EFB[j].2, if hr < 0 { format!(" refused (0x{hr:08x})") } else { String::new() }));
        }
        // airport records the Mac (or the plan) asked for
        if let (Some(fac_data), true) = (a.fac_data, a.fac_def.is_some()) {
            let asks: Vec<String> = std::mem::take(&mut *APT_REQUESTS.lock().unwrap_or_else(|e| e.into_inner()));
            for icao in asks {
                let req = fac_next;
                fac_next = if fac_next > FAC_REQ_BASE + 100_000 { FAC_REQ_BASE } else { fac_next + 1 };
                let c = CString::new(icao.clone()).unwrap();
                let region = CString::new("").unwrap();
                let hr = unsafe { fac_data(h, DEF_FAC, req, c.as_ptr(), region.as_ptr()) };
                if hr < 0 {
                    log(&format!("sim: airport {icao} not requested (0x{hr:08x})"));
                } else {
                    fac_open.insert(req, (icao, Map::new(), Vec::new(), Vec::new()));
                }
            }
        }
        // at most 60 a second, the newest
        if pending.is_some() && last_sent.elapsed() >= Duration::from_micros(16_000) {
            last_sent = Instant::now();
            *seq += 1;
            let mut m = pending.take().unwrap();
            // MSFS 2024's menus (career map, mission screens) and its pause report "in flight" too, with every body
            // acceleration at exactly 0, G near 0, the position at 0°/0° and made-up speeds: call that not flying
            let num = |k: &str| m.get(k).and_then(|v| v.as_f64());
            let still = ["ax", "ay", "az"].iter().all(|k| num(k) == Some(0.0)) && num("g").map_or(false, |g| g.abs() < 0.3);
            let nowhere = num("lat").map_or(false, |v| v.abs() < 0.5) && num("lon").map_or(false, |v| v.abs() < 0.5);
            if still || nowhere {
                still_since.get_or_insert_with(Instant::now);
            } else {
                still_since = None;
            }
            let guess = nowhere || still_since.map_or(false, |t| t.elapsed() > Duration::from_millis(500));
            // IS AIRCRAFT: logged and sent as "is_ac", but not trusted for "state" until it has been seen reading 1
            // in a real flight (a wrong menu would cut the force mid-flight)
            let is_ac = num("is_ac").map(|v| v > 0.5);
            if is_ac != last_is_ac {
                log(&format!("sim: IS AIRCRAFT {}", is_ac.map_or("(not sent)", |b| if b { "1" } else { "0" })));
                last_is_ac = is_ac;
            }
            // what the sim says (once it has said whether a flight is running): see trim-proto's SimState. Sent
            // alongside, not folded into "menu"/"flying": those stay the stillness guess SimLink.swift has always
            // read, and the Mac's trim-link holds a menu/paused state off for 1 s while the aircraft is clearly flying
            let state = sim_running.map(|f| {
                if crashed {
                    "crashed"
                } else if !f {
                    "menu"
                } else if pause_flags != 0 {
                    "paused"
                } else if num("rtc").map_or(false, |v| v > 0.5) {
                    "cinematic"
                } else {
                    "flying"
                }
            });
            if let Some(st) = state {
                if st != last_state {
                    log(&format!("sim: state {st}"));
                    last_state = st;
                }
                m.insert("state".into(), json!(st));
                m.insert("pause".into(), json!(pause_flags));
            }
            let was_menu = in_menu;
            in_menu = guess;
            if in_menu != was_menu {
                log(if in_menu { "sim: menus or paused (no motion)" } else { "sim: flying again" });
            }
            if let Some(f) = flying {
                m.insert("flying".into(), json!(f && !in_menu));
            }
            m.insert("menu".into(), json!(in_menu));
            // the panel's switches: log each change, so a click on the Mac can be checked in agent.log
            for k in ["bat", "alt_sw", "avionics", "fuel_pump", "fuel_pump_on", "fs_pump1", "fs_pump2", "mag_l", "mag_r", "starter", "pitot", "running"] {
                let v = m.get(k).and_then(|v| v.as_f64());
                if v.is_some() && v != switches.get(k).copied().flatten() {
                    if switches.contains_key(k) {
                        log(&format!("sim: {k} {} -> {}", switches[k].map_or("?".into(), |x| x.to_string()), v.unwrap()));
                    }
                    switches.insert(k, v);
                }
            }
            let mix = m.get("mixture").and_then(|v| v.as_f64()).map(|x| (x * 10.0).round() / 10.0);
            if mix != last_mix { if last_mix.is_some() { log(&format!("sim: mixture -> {}", mix.unwrap_or(-1.0))); } last_mix = mix; }
            let thr = m.get("thr").and_then(|v| v.as_f64()).map(|x| (x * 10.0).round() / 10.0);
            if thr != last_thr { if last_thr.is_some() { log(&format!("sim: throttle -> {}", thr.unwrap_or(-1.0))); } last_thr = thr; }
            m.insert("joy".into(), json!(joy_kind()));
            for (k, v) in &texts {
                m.insert(k.clone(), v.clone());
            }
            let addon = crate::addon_ap::fold(&mut m);
            if addon != last_addon_ap {
                match addon {
                    Some((name, on)) => log(&format!("sim: add-on autopilot {name}: {}", if on { "engaged" } else { "off" })),
                    None if last_addon_ap.is_some() => log("sim: no add-on autopilot (default AUTOPILOT MASTER only)"),
                    None => {}
                }
                last_addon_ap = addon;
            }
            // the whole route: its version in every packet, the waypoints every 2 s (the Mac keeps the last list)
            m.insert("route_v".into(), json!(route_v));
            if last_route.elapsed() > Duration::from_secs(2) {
                last_route = Instant::now();
                m.insert("route".into(), route.clone().map(Value::Array).unwrap_or(Value::Array(vec![])));
                m.insert("plan".into(), plan_meta.clone().unwrap_or(Value::Null));
            }
            if !in_menu {
                if let (Some(la), Some(lo)) = (m.get("lat").and_then(|v| v.as_f64()), m.get("lon").and_then(|v| v.as_f64())) {
                    last_pos = Some((la, lo));
                }
            }
            let mut out = json!({"sim": m, "n": *seq, "s": session});
            if let Some(e) = efb_pending.take() {
                out["efb"] = Value::Object(e);
            }
            if let Some(n) = near_pending.take() {
                out["near"] = n;
            }
            if !apt_out.is_empty() {
                out["apt"] = apt_out.remove(0);
            }
            broadcast(&out.to_string());
        }
        if last_data.elapsed() > Duration::from_secs(2) && last_status.elapsed() > Duration::from_secs(2) {
            last_status = Instant::now();
            status(if flying == Some(true) { "MSFS is paused" } else { "MSFS is running, no flight loaded" });
        }
        // every 3 s: the sim's state (in flight or in the menus); a refused send means the pipe is gone
        if last_check.elapsed() > Duration::from_secs(3) {
            last_check = Instant::now();
            if unsafe { (a.state)(h, REQ_STATE, state_name.as_ptr()) } < 0 {
                return;
            }
            unsafe { (a.state)(h, REQ_PLAN, plan_name.as_ptr()) };
            // nearest airports every 30 s while really flying (in the menus the position is made up)
            if let (Some(list), false, Some(_)) = (a.fac_list, in_menu, last_pos) {
                if last_near.elapsed() > Duration::from_secs(30) {
                    last_near = Instant::now();
                    unsafe { list(h, 0, REQ_APT_LIST) };
                }
            }
            // the plan's departure and destination, once each time they change
            let dd = plan_meta.as_ref().map(|p| format!("{} {}", p["dep"].as_str().unwrap_or(""), p["dest"].as_str().unwrap_or(""))).unwrap_or_default();
            if dd != plan_airports {
                plan_airports = dd.clone();
                let mut q = APT_REQUESTS.lock().unwrap_or_else(|e| e.into_inner());
                for icao in dd.split_whitespace() {
                    if !q.iter().any(|x| x == icao) { q.push(icao.to_string()); }
                }
            }
            // no route from a plan file: in flight, save the flight once (again only when the GPS's next waypoint
            // isn't on the route we have, at most once a minute, and never again after a save that gave nothing)
            let next = texts.get("wp_next").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let on = |n: &str| !n.is_empty() && (n.eq_ignore_ascii_case(&next) || n.starts_with(next.as_str()));
            let off_route = !next.is_empty()
                && !route_names.iter().any(|n| on(n))
                && route.as_ref().map_or(true, |r| !r.iter().any(|w| w["id"].as_str().map_or(false, on)));
            // a named file that gave a route: no saving needed
            let named = plan_path.len() > 4 && std::path::Path::new(&plan_path).exists() && route.is_some();
            // really flying (not the menus) for 10 s: the route is worth reading once, and again only when the
            // GPS's next waypoint is off the route we have (at most 3 saves a session; none after one gave nothing)
            if flying == Some(true) && !in_menu { flying_since.get_or_insert_with(Instant::now); } else { flying_since = None; }
            let settled = flying_since.map_or(false, |t| t.elapsed() > Duration::from_secs(10));
            let auto = settled && !named && off_route && next != save_route_for && save_tries < 3
                && (save_tries == 0 || route.is_some());
            let asked = ROUTE_REQUEST.swap(false, Ordering::SeqCst);
            let menu_due = in_menu && !named && last_menu_save.elapsed() > Duration::from_secs(15);
            if let (Some(save), true, true) = (a.save, asked || auto || menu_due, save_sent.is_none()) {
                menu_save = menu_due && !asked && !auto;
                if menu_due {
                    last_menu_save = Instant::now();
                }
                if !save_base.is_empty() {
                    let base = CString::new(save_base.clone()).unwrap();
                    let title = CString::new("Trim route").unwrap();
                    let empty = CString::new("").unwrap();
                    for ext in ["PLN", "pln", "FLT", "flt"] {
                        let _ = std::fs::remove_file(format!("{save_base}.{ext}"));
                    }
                    let t = Instant::now();
                    let hr = unsafe { save(h, base.as_ptr(), title.as_ptr(), empty.as_ptr(), 0) };
                    if !menu_save {
                        log(&format!("sim: saving the flight for its route (0x{hr:08x}, {} ms)", t.elapsed().as_millis()));
                        save_tries += 1;
                        save_route_for = next.clone();
                    }
                    save_sent = Some(Instant::now());
                }
            }
        }
        // a save under way: read the .PLN it writes (up to 6 s)
        if let Some(t) = save_sent {
            let found = ["PLN", "pln"].iter().map(|e| format!("{save_base}.{e}")).find(|p| std::path::Path::new(p).exists());
            let flt = ["FLT", "flt"].iter().map(|e| format!("{save_base}.{e}")).find(|p| std::path::Path::new(p).exists());
            if let Some(p) = found.as_ref().filter(|_| t.elapsed() > Duration::from_millis(500)) {
                save_sent = None;
                route = read_plan(p);
                route_names.clear();
                route_v += 1;
                last_route = Instant::now() - Duration::from_secs(60);
                log(&format!("sim: saved flight's route: {}",
                    route.as_ref().map(|r| format!("{} waypoints", r.len())).unwrap_or_else(|| "no route read".into())));
            } else if let Some(p) = flt.as_ref().filter(|_| t.elapsed() > Duration::from_millis(1500)) {
                // MSFS 2024: no .PLN, but the .FLT carries the route
                save_sent = None;
                let got = read_flt(p);
                let new_route = got.as_ref().map(|(r, _, _)| r.clone());
                if new_route != route || got.is_none() && !menu_save {
                    route_names = got.as_ref().map(|(_, n, _)| n.clone()).unwrap_or_default();
                    plan_meta = got.as_ref().map(|(_, _, m)| m.clone());
                    route = new_route;
                    route_v += 1;
                    last_route = Instant::now() - Duration::from_secs(60);
                    log(&format!("sim: saved flight's route (.FLT{}): {}", if menu_save { ", menus" } else { "" },
                        route.as_ref().map(|r| format!("{} waypoints", r.len())).unwrap_or_else(|| "no route read".into())));
                }
                if route.is_none() && !menu_save {
                    save_tries = save_tries.max(3);
                }
            } else if t.elapsed() > Duration::from_secs(6) {
                save_sent = None;
                let flt = ["FLT", "flt"].iter().any(|e| std::path::Path::new(&format!("{save_base}.{e}")).exists());
                if !menu_save {
                    log(&format!("sim: the save wrote {}", if flt { "a .FLT but no .PLN" } else { "nothing" }));
                    save_tries = save_tries.max(3); // nothing to gain from trying again this session
                }
            }
        }
        if !anyone_listening() {
            return;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}
