//! The feel knobs (`SimFeel`, Sources/Fly/FlightSim.swift), the base's own feel settings (`FeelSettings`,
//! Sources/Device/ForceFeedback.swift) and the per-aircraft profiles (Sources/Fly/AircraftFeel.swift).
//! Serialized with the Swift's own JSON keys (camelCase), so a profile or setting saved by the Mac app reads here.

use serde::{Deserialize, Serialize};

/// How flight turns into force. A key missing from saved JSON takes its default (the Swift `init(from:)`).
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SimFeel {
    pub g_weight: f64,     // pitch gets heavier as G builds
    pub speed_weight: f64, // both axes stiffen with airspeed
    pub roll_share: f64,   // how much of that weight roll gets (pitch always gets all of it)
    pub turbulence: f64,
    pub buffet: f64, // stall buffet and overspeed flutter
    pub guns: f64,
    // live MSFS only
    pub ground: f64,   // runway rumble and the touchdown thump
    pub engine: f64,   // the engine's beat through the airframe
    pub systems: f64,  // gear and flaps moving, gear locking, gear down in the wind
    pub centring: f64, // a spring to centre at any speed, so the stick never hangs limp (live MSFS)
    // the aircraft's nature (set by its profile, no knob)
    pub g_range: f64, // G above 1 that loads the stick fully (a fighter's 7.5 G, a light single's 3.8)
    /// true: the stick only goes light when the sim calls a stall (fighters fly past the wing's book angle);
    /// false: it softens past the stall angle (light aircraft)
    pub stall_on_warning: bool,
    // Trim's own MSFS effects, beyond the Swift (2026-12-20, after comparing MOZA Cockpit's MSFS feel). Each is 0
    // (off) when a saved profile lacks it, so a profile saved before them feels as it did; the built-in profiles set
    // them. Live MSFS only: DCS packets never get them.
    /// Trim follow: the share of the 1:1 trim-to-centre relation this aircraft gets (1 = the stick rests where the
    /// trim puts it, 0 = it doesn't follow, as a fly-by-wire stick). Needs `FeelInput::trim_follow`; scaled by its ratio.
    pub trim_pitch: f64,
    /// The same for aileron trim (an aircraft without one simply reports 0 trim).
    pub trim_roll: f64,
    /// Elevator droop: the stick's weight aft with no airflow over the tail, lifting as airspeed and prop wash build
    /// (0…1, props only).
    pub droop: f64,
    /// Stick shaker: a crisp ~26 Hz rattle while the sim's stall warning is on, for aircraft that have one (0…1).
    pub shaker: f64,
    /// Brake shudder: rises with brake pressure × groundspeed (0…1).
    pub brakes: f64,
    /// Nosewheel shimmy: a light 12–15 Hz roll wobble at moderate taxi speed (0…1).
    pub shimmy: f64,
    /// Rate damping: the stick resists the aircraft's own pitch and roll rate (0…1).
    pub rate_damping: f64,
    /// The shaker also runs from this AoA (degrees) up, as well as on the sim's stall warning (0 = the warning only).
    pub shaker_aoa: f64,
    /// The shaker's rate, Hz (5…30; 0 = 26).
    pub shaker_hz: f64,
    /// When the sim gives no stall AoA (DCS): the buffet's onset and the stall, degrees (0 = Trim's 12°/16°).
    /// Starting points from MOZA's presets: default 12/18, F-16 18/24, UH-1H 10/15, P-51 14/20.
    pub onset_aoa: f64,
    pub stall_aoa: f64,
    /// Helicopters: the rotor's effects (0…1): translational-lift shudder, vortex ring state, blade slap.
    pub rotor: f64,
    /// The propeller's diameter, metres, for its wash over the tail from PROP THRUST (0 = from the throttle).
    pub prop_diameter: f64,
    /// Transonic buffet (0…1) and the Mach it starts at (0 = MACH MAX OPERATE − 0.05, else 0.8).
    pub transonic: f64,
    pub transonic_mach: f64,
    /// Weapons (DCS): a kick on each store released and each flare or chaff dropped, and the gun's rattle when
    /// DCS's own force feedback doesn't carry it (0…1).
    pub weapons: f64,
}

impl Default for SimFeel {
    fn default() -> SimFeel {
        SimFeel {
            g_weight: 0.6,
            speed_weight: 0.4,
            roll_share: 0.45,
            turbulence: 0.7,
            buffet: 0.7,
            guns: 0.5,
            ground: 0.6,
            engine: 0.4,
            systems: 0.6,
            centring: 0.5,
            g_range: 6.5,
            stall_on_warning: true,
            trim_pitch: 0.0,
            trim_roll: 0.0,
            droop: 0.0,
            shaker: 0.0,
            brakes: 0.0,
            shimmy: 0.0,
            rate_damping: 0.0,
            shaker_aoa: 0.0,
            shaker_hz: 0.0,
            onset_aoa: 0.0,
            stall_aoa: 0.0,
            rotor: 0.0,
            prop_diameter: 0.0,
            transonic: 0.0,
            transonic_mach: 0.0,
            weapons: 0.0,
        }
    }
}

/// Settings that shape the stick's feel with no game running, 0…1 each (ForceFeedback.swift `FeelSettings`).
/// Only `strength` (the stream's scale) and the centre (the trim point) enter the force engine; the rest are the
/// base's own condition effects, which trim-base sends.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FeelSettings {
    pub strength: f64, // device gain, the master
    pub spring: f64,   // pull to centre
    pub damper: f64,   // resists speed
    pub friction: f64, // resists any movement
    pub inertia: f64,  // resists acceleration
    pub center_x: f64, // -1…1, where the spring pulls to (trim)
    pub center_y: f64,
}

impl Default for FeelSettings {
    fn default() -> FeelSettings {
        FeelSettings { strength: 0.35, spring: 0.5, damper: 0.15, friction: 0.05, inertia: 0.0, center_x: 0.0, center_y: 0.0 }
    }
}

pub struct AircraftProfile {
    pub id: &'static str,
    pub name: &'static str,
    pub detail: &'static str,
    /// Lowercase bits of the sim's aircraft title.
    pub matches: &'static [&'static str],
    pub feel: SimFeel,
}

#[allow(clippy::too_many_arguments)]
const fn make(centring: f64, g_weight: f64, g_range: f64, speed_weight: f64, roll_share: f64, turbulence: f64,
              buffet: f64, ground: f64, engine: f64, systems: f64, stall_on_warning: bool) -> SimFeel {
    // guns keeps SimFeel's default: no profile sets it
    SimFeel { g_weight, speed_weight, roll_share, turbulence, buffet, guns: 0.5, ground, engine, systems, centring,
              g_range, stall_on_warning, trim_pitch: 0.0, trim_roll: 0.0, droop: 0.0, shaker: 0.0, brakes: 0.0, shimmy: 0.0,
              rate_damping: 0.0, shaker_aoa: 0.0, shaker_hz: 0.0,
              onset_aoa: 0.0, stall_aoa: 0.0, rotor: 0.0, prop_diameter: 0.0,
              transonic: 0.0, transonic_mach: 0.0, weapons: 0.0 }
}

impl SimFeel {
    /// The MSFS effects beyond the Swift: trim follow (pitch, roll), droop, shaker, brakes, shimmy, rate damping.
    #[allow(clippy::too_many_arguments)]
    pub const fn msfs(self, trim_pitch: f64, trim_roll: f64, droop: f64, shaker: f64, brakes: f64, shimmy: f64,
                      rate_damping: f64) -> SimFeel {
        SimFeel { trim_pitch, trim_roll, droop, shaker, brakes, shimmy, rate_damping, ..self }
    }

    /// The shaker's own AoA (degrees, 0 = the sim's stall warning only) and rate (Hz, 0 = 26).
    pub const fn shaker_at(self, shaker_aoa: f64, shaker_hz: f64) -> SimFeel {
        SimFeel { shaker_aoa, shaker_hz, ..self }
    }

    /// The buffet's onset and the stall AoA (degrees) for sims that don't give one (DCS).
    pub const fn aoa(self, onset_aoa: f64, stall_aoa: f64) -> SimFeel {
        SimFeel { onset_aoa, stall_aoa, ..self }
    }

    /// Helicopters: the rotor effects' size (0…1).
    pub const fn rotor(self, rotor: f64) -> SimFeel {
        SimFeel { rotor, ..self }
    }

    /// The propeller's diameter, metres (its wash over the tail).
    pub const fn prop(self, prop_diameter: f64) -> SimFeel {
        SimFeel { prop_diameter, ..self }
    }

    /// Transonic buffet's size and starting Mach (0 = from MACH MAX OPERATE).
    pub const fn transonic(self, transonic: f64, transonic_mach: f64) -> SimFeel {
        SimFeel { transonic, transonic_mach, ..self }
    }

    /// Weapon and countermeasure kicks (DCS).
    pub const fn weapons(self, weapons: f64) -> SimFeel {
        SimFeel { weapons, ..self }
    }
}

/// `AircraftProfile.all`, in the Swift's order (the first match wins).
pub static PROFILES: &[AircraftProfile] = &[
    AircraftProfile { id: "fa18", name: "F/A-18 Super Hornet",
        detail: "Fly-by-wire fighter: firm centre, about 1/7 of the force per G up to 7.5 G, light on speed, only goes light when the sim calls a stall.",
        matches: &["f/a-18", "fa-18", "fa18", "f-18", "hornet"],
        feel: make(0.6, 0.8, 6.5, 0.25, 0.5, 0.6, 0.7, 0.7, 0.5, 0.7, true).msfs(0.0, 0.0, 0.0, 0.0, 0.5, 0.3, 0.2).transonic(0.5, 0.85).weapons(0.7) },
    // DCS World modules (matched on DCS's unit type, e.g. "F-16C_50", "A-10C_2"). When DCS's own force feedback is
    // relayed these only shape Trim's extra effects; without it they're the whole feel.
    AircraftProfile { id: "f16", name: "F-16C Viper",
        detail: "Fly-by-wire side stick: very firm centre that barely gives, heavy per G up to 9 G, light with speed.",
        matches: &["f-16", "f16"],
        feel: make(0.75, 0.9, 8.0, 0.2, 0.6, 0.5, 0.6, 0.6, 0.45, 0.6, true).msfs(0.0, 0.0, 0.0, 0.0, 0.5, 0.3, 0.15).aoa(18.0, 24.0).transonic(0.5, 0.85).weapons(0.7) },
    AircraftProfile { id: "a10", name: "A-10C Warthog",
        detail: "Hydraulic, conventional stick: solid centre, stiffens with speed, a big buffet before the stall, two fans humming behind you.",
        matches: &["a-10", "a10"],
        feel: make(0.5, 0.7, 5.0, 0.6, 0.5, 0.7, 0.85, 0.8, 0.45, 0.7, false).msfs(1.0, 1.0, 0.0, 0.0, 0.6, 0.4, 0.5).transonic(0.6, 0.65).weapons(0.8) },
    AircraftProfile { id: "f14", name: "F-14 Tomcat",
        detail: "Heavy mechanical stick: firm, loads up with G and speed, wing rock and buffet at high AoA.",
        matches: &["f-14", "f14"],
        feel: make(0.55, 0.85, 6.5, 0.65, 0.5, 0.6, 0.9, 0.75, 0.5, 0.7, false).msfs(1.0, 1.0, 0.0, 0.0, 0.6, 0.4, 0.5).transonic(0.5, 0.85).weapons(0.7) },
    // The user's main DCS aircraft. No MOZA preset exists for it: MOZA's default AoA numbers (12/18).
    AircraftProfile { id: "su25", name: "Su-25T Frogfoot",
        detail: "Armoured attack jet: a heavy mechanical elevator, boosted ailerons, firm with speed and G up to 6.5 G, a deep buffet before the stall.",
        matches: &["su-25", "su25"],
        feel: make(0.5, 0.75, 5.5, 0.65, 0.5, 0.7, 0.85, 0.8, 0.45, 0.7, false).msfs(1.0, 1.0, 0.0, 0.0, 0.6, 0.4, 0.5).aoa(12.0, 18.0).transonic(0.6, 0.7).weapons(0.8) },
    AircraftProfile { id: "warbird", name: "Warbird (P-51, Spitfire, Bf 109, Fw 190…)",
        detail: "Cable-driven fighter: light centre, very heavy at speed, a strong stall buffet, the big piston engine pounding through the stick.",
        matches: &["p-51", "tf-51", "spitfire", "bf-109", "fw-190", "p-47", "mosquito", "i-16"],
        feel: make(0.3, 0.7, 5.0, 0.9, 0.5, 0.8, 0.9, 0.9, 0.8, 0.5, false).msfs(1.0, 1.0, 0.8, 0.0, 0.6, 0.2, 0.6).aoa(14.0, 20.0).prop(3.4).transonic(0.6, 0.7).weapons(0.6) },
    AircraftProfile { id: "helo", name: "Helicopter (UH-1H, Mi-8, Ka-50, AH-64…)",
        detail: "Cyclic on a light force-trim spring: almost no centring, little change with speed, the rotor's beat through everything.",
        matches: &["uh-1", "mi-8", "mi-24", "ka-50", "ah-64", "sa342", "oh-58", "ch-47"],
        feel: make(0.15, 0.2, 3.0, 0.15, 0.9, 0.9, 0.6, 0.6, 0.8, 0.6, false).msfs(1.0, 1.0, 0.0, 0.0, 0.2, 0.0, 0.3).aoa(10.0, 15.0).rotor(0.8).weapons(0.5) },
    AircraftProfile { id: "c172", name: "Cessna 172 Skyhawk",
        detail: "Light and cable-driven: soft centre, stiffens a lot with airspeed, a clear stall buffet, the engine's beat and a bumpy fixed-gear roll.",
        matches: &["172", "skyhawk"],
        feel: make(0.35, 0.6, 2.8, 0.7, 0.4, 0.8, 0.8, 0.8, 0.6, 0.4, false).msfs(1.0, 1.0, 0.6, 0.0, 0.6, 0.6, 0.5).aoa(12.0, 17.0).prop(1.905) },
    AircraftProfile { id: "sf50", name: "Cirrus Vision Jet G2",
        detail: "Personal jet: medium weight, firm at speed, smooth turbine, gear that rumbles and clunks.",
        matches: &["vision", "sf50"],
        feel: make(0.45, 0.6, 2.5, 0.55, 0.45, 0.6, 0.6, 0.6, 0.15, 0.6, false).msfs(1.0, 1.0, 0.0, 0.8, 0.5, 0.5, 0.4).shaker_at(0.0, 26.0).transonic(0.4, 0.0) },
    AircraftProfile { id: "c408", name: "Cessna 408 SkyCourier",
        detail: "Big twin turboprop: heavy yoke, heavy ailerons, loads up quickly with G and speed.",
        matches: &["408", "skycourier", "sky courier"],
        feel: make(0.6, 0.7, 2.0, 0.8, 0.6, 0.6, 0.7, 0.7, 0.35, 0.5, false).msfs(1.0, 1.0, 0.6, 0.0, 0.6, 0.5, 0.6).prop(2.79) },
    AircraftProfile { id: "pc12", name: "Pilatus PC-12",
        detail: "Big single turboprop: solid yoke that firms up with speed and G, a strong shudder at the stall warning (its stick shaker), the turbine's hum, gear that rumbles and clunks.",
        matches: &["pc-12", "pc12", "pc 12", "pilatus"],
        feel: make(0.5, 0.7, 2.4, 0.7, 0.55, 0.65, 0.85, 0.6, 0.3, 0.6, false).msfs(1.0, 1.0, 0.5, 0.8, 0.6, 0.5, 0.6).shaker_at(0.0, 24.0).prop(2.67) },
    AircraftProfile { id: "da40", name: "Diamond DA40",
        detail: "Stick-flown and crisp: light centre, light roll, a clear stall buffet, the engine's beat.",
        matches: &["da40", "da 40", "da-40"],
        feel: make(0.3, 0.5, 2.8, 0.6, 0.35, 0.75, 0.7, 0.7, 0.5, 0.4, false).msfs(1.0, 1.0, 0.5, 0.0, 0.6, 0.6, 0.45).prop(1.88) },
];

/// Profiles picked by engine class when no title matches (trim-core's table: 0 piston, 5 turboprop, 1 jet). Not in
/// the Swift's list, so `choices()` and `matching()` leave them out; `find` knows them.
pub static CLASSES: &[AircraftProfile] = &[
    AircraftProfile { id: "piston", name: "Light piston (any)",
        detail: "Any piston aircraft without its own profile: light centre that firms with speed, the engine's beat, a clear stall buffet.",
        matches: &[],
        feel: make(0.35, 0.55, 3.0, 0.65, 0.4, 0.75, 0.75, 0.7, 0.5, 0.5, false).msfs(1.0, 1.0, 0.5, 0.0, 0.6, 0.6, 0.5).prop(1.9) },
    AircraftProfile { id: "turboprop", name: "Turboprop (any)",
        detail: "Any turboprop without its own profile: a solid yoke, the turbine's hum, gear that rumbles and clunks.",
        matches: &[],
        feel: make(0.5, 0.65, 2.4, 0.7, 0.5, 0.65, 0.8, 0.6, 0.3, 0.6, false).msfs(1.0, 1.0, 0.5, 0.0, 0.6, 0.5, 0.55).prop(2.5) },
    AircraftProfile { id: "jet", name: "Jet (any)",
        detail: "Any jet without its own profile: a firm, airliner-like gradient, little G range, smooth engines, a stick shaker at the stall warning.",
        matches: &[],
        feel: make(0.55, 0.7, 1.8, 0.6, 0.5, 0.6, 0.7, 0.6, 0.15, 0.6, false).msfs(1.0, 1.0, 0.0, 0.8, 0.5, 0.4, 0.4).shaker_at(17.0, 28.0).transonic(0.5, 0.0) },
];

/// `AircraftProfile.other`: the user's own settings for anything without a profile (SimFeel's defaults).
pub static OTHER: AircraftProfile = AircraftProfile {
    id: "other", name: "Other aircraft", detail: "Your own settings for anything without a profile.", matches: &[],
    feel: make(0.5, 0.6, 6.5, 0.4, 0.45, 0.7, 0.7, 0.6, 0.4, 0.6, true),
};

/// `AircraftProfile.choices`: every profile, then Other.
pub fn choices() -> impl Iterator<Item = &'static AircraftProfile> {
    PROFILES.iter().chain(std::iter::once(&OTHER))
}

/// `AircraftProfile.find(id)`: Other when the id is unknown.
pub fn find(id: &str) -> &'static AircraftProfile {
    choices().chain(CLASSES).find(|p| p.id == id).unwrap_or(&OTHER)
}

/// `AircraftProfile.matching(title)`: the profile for a sim's aircraft title, if one matches.
pub fn matching(title: &str) -> Option<&'static AircraftProfile> {
    let t = title.to_lowercase();
    if t.is_empty() {
        return None;
    }
    PROFILES.iter().find(|p| p.matches.iter().any(|m| t.contains(m)))
}

/// `aircraftTitleChanged`: the profile id a new title switches to (Other when none matches); None for an empty
/// title (nothing changes).
pub fn profile_for_title(title: &str) -> Option<&'static str> {
    if title.is_empty() {
        return None;
    }
    Some(matching(title).unwrap_or(&OTHER).id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_is_simfeel_default() {
        assert_eq!(OTHER.feel, SimFeel::default());
    }

    #[test]
    fn titles_match_like_swift() {
        assert_eq!(matching("FA-18E Super Hornet").unwrap().id, "fa18");
        assert_eq!(matching("FA-18C_hornet").unwrap().id, "fa18");
        assert_eq!(matching("F-16C_50").unwrap().id, "f16");
        assert_eq!(matching("A-10C_2").unwrap().id, "a10");
        assert_eq!(matching("Cessna Skyhawk 172 G1000").unwrap().id, "c172");
        assert_eq!(matching("Ka-50").unwrap().id, "helo");
        assert_eq!(matching("TF-51D").unwrap().id, "warbird");
        assert_eq!(matching("Pilatus PC-12 NGX").unwrap().id, "pc12");
        assert!(matching("Airbus A320neo").is_none());
        assert!(matching("").is_none());
        assert_eq!(profile_for_title("Airbus A320neo"), Some("other"));
        assert_eq!(profile_for_title(""), None);
        assert_eq!(find("nope").id, "other");
        assert_eq!(find("c172").feel.g_range, 2.8);
    }

    #[test]
    fn fa18_values() {
        let f = find("fa18").feel;
        assert_eq!((f.centring, f.g_weight, f.g_range, f.speed_weight, f.roll_share), (0.6, 0.8, 6.5, 0.25, 0.5));
        assert_eq!((f.turbulence, f.buffet, f.ground, f.engine, f.systems), (0.6, 0.7, 0.7, 0.5, 0.7));
        assert!(f.stall_on_warning);
        assert_eq!(f.guns, 0.5);
    }

    #[test]
    fn swift_json_keys_and_missing_defaults() {
        // a setting saved before `centring` and `gRange` existed
        let f: SimFeel = serde_json::from_str(r#"{"gWeight":0.9,"speedWeight":0.1,"stallOnWarning":false}"#).unwrap();
        assert_eq!(f.g_weight, 0.9);
        assert_eq!(f.speed_weight, 0.1);
        assert!(!f.stall_on_warning);
        assert_eq!(f.centring, 0.5);
        assert_eq!(f.g_range, 6.5);
        let s: FeelSettings = serde_json::from_str(r#"{"strength":0.5,"centerX":0.2}"#).unwrap();
        assert_eq!((s.strength, s.center_x, s.center_y, s.spring), (0.5, 0.2, 0.0, 0.5));
    }
}
