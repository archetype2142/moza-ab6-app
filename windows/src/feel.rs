//! Force profiles per aircraft, ported from the Mac app's Sources/Fly/AircraftFeel.swift and SimFeel
//! (FlightSim.swift). Trim picks one from MSFS's aircraft title; an aircraft with no profile of its own gets a
//! class profile from the sim's facts (engine type, engines), so a DA62 feels like a light piston and an
//! unknown airliner like a jet. A profile picked by hand stays until MSFS loads a different aircraft.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct SimFeel {
    pub g_weight: f64,     // pitch gets heavier as G builds
    pub speed_weight: f64, // both axes stiffen with airspeed
    pub roll_share: f64,   // how much of that weight roll gets (pitch always gets all of it)
    pub turbulence: f64,
    pub buffet: f64, // stall buffet and overspeed flutter
    pub ground: f64, // runway rumble and the touchdown thump
    pub engine: f64, // the engine's beat through the airframe
    pub systems: f64, // gear and flaps moving, gear locking, gear down in the wind
    pub centring: f64, // a spring to centre at any speed, so the stick never hangs limp
    pub g_range: f64, // G above 1 that loads the stick fully
    /// true: the stick only goes light when the sim calls a stall (fighters); false: it softens past the
    /// stall angle (light aircraft)
    pub stall_on_warning: bool,
}

impl Default for SimFeel {
    fn default() -> Self {
        SimFeel {
            g_weight: 0.6,
            speed_weight: 0.4,
            roll_share: 0.45,
            turbulence: 0.7,
            buffet: 0.7,
            ground: 0.6,
            engine: 0.4,
            systems: 0.6,
            centring: 0.5,
            g_range: 6.5,
            stall_on_warning: true,
        }
    }
}

pub struct Profile {
    pub id: &'static str,
    pub name: &'static str,
    pub detail: &'static str,
    pub matches: &'static [&'static str],
    pub feel: SimFeel,
}

#[allow(clippy::too_many_arguments)]
const fn f(centring: f64, g_weight: f64, g_range: f64, speed_weight: f64, roll_share: f64, turbulence: f64, buffet: f64,
           ground: f64, engine: f64, systems: f64, stall_on_warning: bool) -> SimFeel {
    SimFeel { g_weight, speed_weight, roll_share, turbulence, buffet, ground, engine, systems, centring, g_range, stall_on_warning }
}

pub static PROFILES: &[Profile] = &[
    Profile { id: "fa18", name: "F/A-18 Super Hornet",
        detail: "Fly-by-wire fighter: firm centre, about 1/7 of the force per G up to 7.5 G, light on speed, only goes light when the sim calls a stall.",
        matches: &["f/a-18", "fa-18", "fa18", "f-18", "hornet"],
        feel: f(0.6, 0.8, 6.5, 0.25, 0.5, 0.6, 0.7, 0.7, 0.5, 0.7, true) },
    Profile { id: "c172", name: "Cessna 172 Skyhawk",
        detail: "Light and cable-driven: soft centre, stiffens a lot with airspeed, a clear stall buffet, the engine's beat and a bumpy fixed-gear roll.",
        matches: &["172", "skyhawk"],
        feel: f(0.35, 0.6, 2.8, 0.7, 0.4, 0.8, 0.8, 0.8, 0.6, 0.4, false) },
    Profile { id: "sf50", name: "Cirrus Vision Jet G2",
        detail: "Personal jet: medium weight, firm at speed, smooth turbine, gear that rumbles and clunks.",
        matches: &["vision", "sf50"],
        feel: f(0.45, 0.6, 2.5, 0.55, 0.45, 0.6, 0.6, 0.6, 0.15, 0.6, false) },
    Profile { id: "c408", name: "Cessna 408 SkyCourier",
        detail: "Big twin turboprop: heavy yoke, heavy ailerons, loads up quickly with G and speed.",
        matches: &["408", "skycourier", "sky courier"],
        feel: f(0.6, 0.7, 2.0, 0.8, 0.6, 0.6, 0.7, 0.7, 0.35, 0.5, false) },
    Profile { id: "pc12", name: "Pilatus PC-12",
        detail: "Big single turboprop: solid yoke that firms up with speed and G, a strong shudder at the stall warning, the turbine's hum, gear that rumbles and clunks.",
        matches: &["pc-12", "pc12", "pc 12", "pilatus"],
        feel: f(0.5, 0.7, 2.4, 0.7, 0.55, 0.65, 0.85, 0.6, 0.3, 0.6, false) },
    Profile { id: "da40", name: "Diamond DA40",
        detail: "Stick-flown and crisp: light centre, light roll, a clear stall buffet, the engine's beat.",
        matches: &["da40", "da 40", "da-40"],
        feel: f(0.3, 0.5, 2.8, 0.6, 0.35, 0.75, 0.7, 0.7, 0.5, 0.4, false) },
    // class profiles: picked from the sim's facts when no title matches (Windows only, so far)
    Profile { id: "piston", name: "Light piston (any)",
        detail: "Any piston aircraft without its own profile: light centre that firms with speed, the engine's beat, a clear stall buffet.",
        matches: &[],
        feel: f(0.35, 0.55, 3.0, 0.65, 0.4, 0.75, 0.75, 0.7, 0.5, 0.5, false) },
    Profile { id: "turboprop", name: "Turboprop (any)",
        detail: "Any turboprop without its own profile: a solid yoke, the turbine's hum, gear that rumbles and clunks.",
        matches: &[],
        feel: f(0.5, 0.65, 2.4, 0.7, 0.5, 0.65, 0.8, 0.6, 0.3, 0.6, false) },
    Profile { id: "jet", name: "Jet (any)",
        detail: "Any jet without its own profile: a firm, airliner-like gradient, little G range, smooth engines.",
        matches: &[],
        feel: f(0.55, 0.7, 1.8, 0.6, 0.5, 0.6, 0.7, 0.6, 0.15, 0.6, false) },
    Profile { id: "other", name: "Other aircraft",
        detail: "Your own settings for anything without a profile.",
        matches: &[],
        feel: f(0.5, 0.6, 6.5, 0.4, 0.45, 0.7, 0.7, 0.6, 0.4, 0.6, true) },
];

pub fn find(id: &str) -> &'static Profile {
    PROFILES.iter().find(|p| p.id == id).unwrap_or(&PROFILES[PROFILES.len() - 1])
}

/// The profile for an aircraft: its title first, then its class from the sim's facts
/// (ENGINE TYPE: 0 piston, 1 jet, 5 turboprop).
pub fn matching(title: &str, engine_type: Option<i64>) -> &'static Profile {
    let t = title.to_lowercase();
    if !t.is_empty() {
        if let Some(p) = PROFILES.iter().find(|p| p.matches.iter().any(|m| t.contains(m))) {
            return p;
        }
    }
    match engine_type {
        Some(0) => find("piston"),
        Some(1) => find("jet"),
        Some(5) => find("turboprop"),
        _ => find("other"),
    }
}
