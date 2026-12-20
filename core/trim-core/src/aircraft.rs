//! Force profiles per aircraft and which one is in use (Fly/AircraftFeel.swift + Windows feel.rs, reconciled).
//! The sim's aircraft title picks a profile; a profile picked by hand stays until the sim loads another aircraft;
//! turning a knob tunes the current aircraft's profile and Trim remembers it.
//!
//! The table is trim-feel's (`trim_feel::profile`); the choice logic stays here.

use crate::settings::Settings;
use crate::types::{AircraftChoice, SimFeel};
use std::sync::LazyLock;

pub struct AircraftProfile {
    pub id: &'static str,
    pub name: &'static str,
    pub detail: &'static str,
    /// Lowercase bits of the sim's aircraft title (MSFS's title, DCS's unit type).
    pub matches: &'static [&'static str],
    pub feel: SimFeel,
}

/// Every profile with a title match, in match order, then the class profiles (picked from the engine type when no
/// title matches), then "Other aircraft". trim-feel's tables (`profile::PROFILES`, `CLASSES`, `OTHER`), with the
/// feel as trim-core's record.
pub static PROFILES: LazyLock<Vec<AircraftProfile>> = LazyLock::new(|| {
    use trim_feel::profile as p;
    p::PROFILES.iter().chain(p::CLASSES).chain(std::iter::once(&p::OTHER))
        .map(|a| AircraftProfile { id: a.id, name: a.name, detail: a.detail, matches: a.matches, feel: SimFeel::from(&a.feel) })
        .collect()
});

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
