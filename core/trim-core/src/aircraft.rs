//! Force profiles per aircraft and which one is in use (Fly/AircraftFeel.swift + Windows feel.rs, reconciled).
//! The sim's aircraft title picks a profile; a profile picked by hand stays until the sim loads another aircraft;
//! turning a knob tunes the current aircraft's profile and Trim remembers it.
//!
//! The table moves to trim-feel when core-feel defines its profiles; the choice logic stays here.

use crate::settings::Settings;
use crate::types::{AircraftChoice, SimFeel};

pub struct AircraftProfile {
    pub id: &'static str,
    pub name: &'static str,
    pub detail: &'static str,
    /// Lowercase bits of the sim's aircraft title (MSFS's title, DCS's unit type).
    pub matches: &'static [&'static str],
    pub feel: SimFeel,
}

#[allow(clippy::too_many_arguments)]
const fn f(centring: f64, g_weight: f64, g_range: f64, speed_weight: f64, roll_share: f64, turbulence: f64, buffet: f64,
           ground: f64, engine: f64, systems: f64, stall_on_warning: bool) -> SimFeel {
    SimFeel { g_weight, speed_weight, roll_share, turbulence, buffet, guns: 0.5, ground, engine, systems, centring, g_range, stall_on_warning }
}

/// Every profile with a title match, in match order, then the class profiles (picked from the engine type when no
/// title matches), then "Other aircraft".
pub static PROFILES: &[AircraftProfile] = &[
    AircraftProfile { id: "fa18", name: "F/A-18 Super Hornet",
        detail: "Fly-by-wire fighter: firm centre, about 1/7 of the force per G up to 7.5 G, light on speed, only goes light when the sim calls a stall.",
        matches: &["f/a-18", "fa-18", "fa18", "f-18", "hornet"],
        feel: f(0.6, 0.8, 6.5, 0.25, 0.5, 0.6, 0.7, 0.7, 0.5, 0.7, true) },
    AircraftProfile { id: "f16", name: "F-16C Viper",
        detail: "Fly-by-wire side stick: very firm centre that barely gives, heavy per G up to 9 G, light with speed.",
        matches: &["f-16", "f16"],
        feel: f(0.75, 0.9, 8.0, 0.2, 0.6, 0.5, 0.6, 0.6, 0.45, 0.6, true) },
    AircraftProfile { id: "a10", name: "A-10C Warthog",
        detail: "Hydraulic, conventional stick: solid centre, stiffens with speed, a big buffet before the stall, two fans humming behind you.",
        matches: &["a-10", "a10"],
        feel: f(0.5, 0.7, 5.0, 0.6, 0.5, 0.7, 0.85, 0.8, 0.45, 0.7, false) },
    AircraftProfile { id: "f14", name: "F-14 Tomcat",
        detail: "Heavy mechanical stick: firm, loads up with G and speed, wing rock and buffet at high AoA.",
        matches: &["f-14", "f14"],
        feel: f(0.55, 0.85, 6.5, 0.65, 0.5, 0.6, 0.9, 0.75, 0.5, 0.7, false) },
    AircraftProfile { id: "warbird", name: "Warbird (P-51, Spitfire, Bf 109, Fw 190…)",
        detail: "Cable-driven fighter: light centre, very heavy at speed, a strong stall buffet, the big piston engine pounding through the stick.",
        matches: &["p-51", "tf-51", "spitfire", "bf-109", "fw-190", "p-47", "mosquito", "i-16"],
        feel: f(0.3, 0.7, 5.0, 0.9, 0.5, 0.8, 0.9, 0.9, 0.8, 0.5, false) },
    AircraftProfile { id: "helo", name: "Helicopter (UH-1H, Mi-8, Ka-50, AH-64…)",
        detail: "Cyclic on a light force-trim spring: almost no centring, little change with speed, the rotor's beat through everything.",
        matches: &["uh-1", "mi-8", "mi-24", "ka-50", "ah-64", "sa342", "oh-58", "ch-47"],
        feel: f(0.15, 0.2, 3.0, 0.15, 0.9, 0.9, 0.6, 0.6, 0.8, 0.6, false) },
    AircraftProfile { id: "c172", name: "Cessna 172 Skyhawk",
        detail: "Light and cable-driven: soft centre, stiffens a lot with airspeed, a clear stall buffet, the engine's beat and a bumpy fixed-gear roll.",
        matches: &["172", "skyhawk"],
        feel: f(0.35, 0.6, 2.8, 0.7, 0.4, 0.8, 0.8, 0.8, 0.6, 0.4, false) },
    AircraftProfile { id: "sf50", name: "Cirrus Vision Jet G2",
        detail: "Personal jet: medium weight, firm at speed, smooth turbine, gear that rumbles and clunks.",
        matches: &["vision", "sf50"],
        feel: f(0.45, 0.6, 2.5, 0.55, 0.45, 0.6, 0.6, 0.6, 0.15, 0.6, false) },
    AircraftProfile { id: "c408", name: "Cessna 408 SkyCourier",
        detail: "Big twin turboprop: heavy yoke, heavy ailerons, loads up quickly with G and speed.",
        matches: &["408", "skycourier", "sky courier"],
        feel: f(0.6, 0.7, 2.0, 0.8, 0.6, 0.6, 0.7, 0.7, 0.35, 0.5, false) },
    AircraftProfile { id: "pc12", name: "Pilatus PC-12",
        detail: "Big single turboprop: solid yoke that firms up with speed and G, a strong shudder at the stall warning (its stick shaker), the turbine's hum, gear that rumbles and clunks.",
        matches: &["pc-12", "pc12", "pc 12", "pilatus"],
        feel: f(0.5, 0.7, 2.4, 0.7, 0.55, 0.65, 0.85, 0.6, 0.3, 0.6, false) },
    AircraftProfile { id: "da40", name: "Diamond DA40",
        detail: "Stick-flown and crisp: light centre, light roll, a clear stall buffet, the engine's beat.",
        matches: &["da40", "da 40", "da-40"],
        feel: f(0.3, 0.5, 2.8, 0.6, 0.35, 0.75, 0.7, 0.7, 0.5, 0.4, false) },
    AircraftProfile { id: "piston", name: "Light piston (any)",
        detail: "Any piston aircraft without its own profile: light centre that firms with speed, the engine's beat, a clear stall buffet.",
        matches: &[],
        feel: f(0.35, 0.55, 3.0, 0.65, 0.4, 0.75, 0.75, 0.7, 0.5, 0.5, false) },
    AircraftProfile { id: "turboprop", name: "Turboprop (any)",
        detail: "Any turboprop without its own profile: a solid yoke, the turbine's hum, gear that rumbles and clunks.",
        matches: &[],
        feel: f(0.5, 0.65, 2.4, 0.7, 0.5, 0.65, 0.8, 0.6, 0.3, 0.6, false) },
    AircraftProfile { id: "jet", name: "Jet (any)",
        detail: "Any jet without its own profile: a firm, airliner-like gradient, little G range, smooth engines.",
        matches: &[],
        feel: f(0.55, 0.7, 1.8, 0.6, 0.5, 0.6, 0.7, 0.6, 0.15, 0.6, false) },
    AircraftProfile { id: "other", name: "Other aircraft",
        detail: "Your own settings for anything without a profile.",
        matches: &[],
        feel: f(0.5, 0.6, 6.5, 0.4, 0.45, 0.7, 0.7, 0.6, 0.4, 0.6, true) },
];

pub fn find(id: &str) -> &'static AircraftProfile {
    PROFILES.iter().find(|p| p.id == id).unwrap_or_else(|| PROFILES.last().unwrap())
}

/// The profile for a sim's aircraft title; with no title match, the class from the engine type (0 piston, 1 jet,
/// 5 turboprop), else "other".
pub fn matching(title: &str, engine_type: Option<i64>) -> &'static AircraftProfile {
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

pub fn choices() -> Vec<AircraftChoice> {
    PROFILES.iter().map(|p| AircraftChoice { id: p.id.into(), name: p.name.into(), detail: p.detail.into() }).collect()
}

/// The feel in use for an aircraft: as tuned, else its profile's.
pub fn feel_for(s: &Settings, id: &str) -> SimFeel {
    s.tuned.get(id).cloned().unwrap_or_else(|| find(id).feel.clone())
}

/// How long an aircraft's title and engine type must hold before its profile is picked: during an aircraft switch
/// MSFS reports the old title with the new aircraft's facts for a moment (the DA62 read engine type 1, jet).
pub const SETTLE: f64 = 1.0;

/// Which aircraft is in use. The settings hold the id and the tuned feels; this holds the session's part.
#[derive(Default)]
pub struct AircraftState {
    /// Picked by hand: stays until the sim loads a different aircraft.
    pub picked: bool,
    last_title: String,
    /// The title and engine type seen lately, and since when (they must settle before a pick).
    seen: Option<(String, Option<i64>, f64)>,
}

impl AircraftState {
    /// The sim's title (and engine type) as each packet brings it, at `now` (seconds). Returns true when the
    /// aircraft changed. A new title picks its profile once title and engine type have held for [`SETTLE`].
    pub fn title(&mut self, s: &mut Settings, title: &str, engine_type: Option<i64>, now: f64) -> bool {
        if title.is_empty() {
            return false;
        }
        match &self.seen {
            Some((t, e, _)) if t == title && *e == engine_type => {}
            _ => self.seen = Some((title.to_string(), engine_type, now)),
        }
        let settled = self.seen.as_ref().is_some_and(|(_, _, since)| now - since >= SETTLE);
        if !settled || title == self.last_title {
            return false;
        }
        self.last_title = title.to_string();
        self.picked = false;
        let id = matching(title, engine_type).id;
        if s.aircraft != id {
            s.aircraft = id.to_string();
            return true;
        }
        false
    }

    pub fn pick(&mut self, s: &mut Settings, id: &str) {
        self.picked = true;
        s.aircraft = find(id).id.to_string();
    }
}

/// A knob turned by hand tunes the current aircraft's profile.
pub fn tune(s: &mut Settings, feel: SimFeel) {
    let id = s.aircraft.clone();
    s.tuned.insert(id, feel);
}

pub fn reset(s: &mut Settings) {
    let id = s.aircraft.clone();
    s.tuned.remove(&id);
}

pub fn is_tuned(s: &Settings) -> bool {
    s.tuned.get(&s.aircraft).is_some_and(|t| *t != find(&s.aircraft).feel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flickering_engine_type_waits_before_the_pick() {
        let mut s = Settings::default();
        let mut a = AircraftState::default();
        // the switch: the new title with a jet's engine type for a moment, then the real one (piston)
        assert!(!a.title(&mut s, "Some Twin", Some(1), 0.0));
        assert!(!a.title(&mut s, "Some Twin", Some(0), 0.3));
        assert!(!a.title(&mut s, "Some Twin", Some(0), 1.2));
        a.title(&mut s, "Some Twin", Some(0), 1.4);
        assert_eq!(s.aircraft, matching("Some Twin", Some(0)).id);
    }
}
