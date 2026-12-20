//! What SimLink.swift's `ingest` does to telemetry before anyone sees it, for every transport:
//! - several PC Viewer windows each pass the same packets on: a packet from the same session whose sequence
//!   number isn't newer is dropped, while the last one accepted is under 2 s old;
//! - the route comes every few seconds: it is kept between those packets until the route version changes, and
//!   the plan summary with it.
//! - and one thing of its own, a guard: a `state` of menu or paused while the aircraft is clearly flying (over
//!   40 kt, off the ground, body accelerations not all zero) is held off, as flying, until it has lasted 1 s, so one
//!   wrong packet can't cut the force mid-flight. Each hold and its outcome is logged.

use trim_proto::{SimData, SimPlan, SimRoutePoint, SimState, Telemetry};

/// How long a menu/paused state has to last, against an aircraft that is clearly flying, before it's believed.
pub const STATE_GUARD_S: f64 = 1.0;

#[derive(Default)]
pub struct Ingest {
    session: Option<i64>,
    seq: i64,
    latest_at: Option<f64>,
    kept_route: Option<Vec<SimRoutePoint>>,
    kept_route_version: Option<i64>,
    kept_plan: Option<SimPlan>,
    /// When the current disagreement (menu/paused while clearly flying) began, and whether it's being held off.
    guard_since: Option<f64>,
    guard_holding: bool,
}

fn clearly_flying(d: &SimData) -> bool {
    d.ias > 40.0 && !d.on_ground && !(d.ax == 0.0 && d.ay == 0.0 && d.az == 0.0)
}

impl Ingest {
    pub fn new() -> Ingest {
        Ingest::default()
    }

    /// `now` in seconds on any steady clock. None = a duplicate, drop it.
    pub fn accept(&mut self, now: f64, mut t: Telemetry) -> Option<Telemetry> {
        if let Some(at) = self.latest_at {
            if t.session == self.session && t.seq <= self.seq && now - at < 2.0 {
                return None;
            }
        }
        self.session = t.session;
        self.seq = t.seq;
        let d = &mut t.sim;
        if let Some(r) = &d.route {
            self.kept_route = Some(r.clone());
            self.kept_route_version = d.route_version;
            self.kept_plan = d.plan.clone();
        } else if d.route_version.is_some() && d.route_version != self.kept_route_version {
            self.kept_route = None;
            self.kept_plan = None;
        }
        if let Some(p) = &d.plan {
            self.kept_plan = Some(p.clone());
        }
        d.plan = self.kept_plan.clone();
        d.route = self.kept_route.clone();
        self.guard(now, d);
        self.latest_at = Some(now);
        Some(t)
    }
}

impl Ingest {
    fn guard(&mut self, now: f64, d: &mut SimData) {
        let st = match d.state {
            Some(st @ (SimState::Menu | SimState::Paused)) if clearly_flying(d) => st,
            _ => {
                if self.guard_holding {
                    trim_sims::log(&format!("link: state guard released ({})", d.state.map_or("no state", |s| s.name())));
                }
                self.guard_since = None;
                self.guard_holding = false;
                return;
            }
        };
        let since = *self.guard_since.get_or_insert(now);
        if now - since < STATE_GUARD_S {
            if !self.guard_holding {
                trim_sims::log(&format!(
                    "link: state {} while flying (ias {:.0}, off the ground, moving): held off as flying for up to {STATE_GUARD_S} s",
                    st.name(),
                    d.ias
                ));
                self.guard_holding = true;
            }
            d.state = Some(SimState::Flying);
            d.menu = d.menu_without_state();
        } else if self.guard_holding {
            trim_sims::log(&format!("link: state {} lasted {STATE_GUARD_S} s while flying: accepted", st.name()));
            self.guard_holding = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(session: Option<i64>, seq: i64) -> Telemetry {
        Telemetry { session, seq, ..Default::default() }
    }

    #[test]
    fn drops_duplicates_from_several_viewers() {
        let mut i = Ingest::new();
        assert!(i.accept(0.0, t(Some(1), 10)).is_some());
        assert!(i.accept(0.01, t(Some(1), 10)).is_none());
        assert!(i.accept(0.02, t(Some(1), 9)).is_none());
        assert!(i.accept(0.03, t(Some(1), 11)).is_some());
        // a new session (the agent restarted) starts again from any number
        assert!(i.accept(0.04, t(Some(2), 1)).is_some());
        // after 2 s of silence an old number is taken (a restart within the same session id)
        assert!(i.accept(3.0, t(Some(2), 1)).is_some());
    }

    fn wire(seq: i64, sim: &str) -> Telemetry {
        let d = format!(r#"{{"n":{seq},"s":1,"sim":{sim}}}"#);
        match trim_proto::decode_packet(d.as_bytes()).remove(0) {
            trim_proto::Message::Telemetry(t) => t,
            m => panic!("{m:?}"),
        }
    }

    const FLYING: &str = r#""ax":0.3,"ay":-1.1,"az":2.0,"g":1.05,"gnd":0.0,"ias":110.0,"menu":false"#;

    #[test]
    fn a_menu_state_mid_flight_is_held_off_for_a_second() {
        let mut i = Ingest::new();
        let paused = |seq| wire(seq, &format!(r#"{{{FLYING},"state":"paused"}}"#));
        let a = i.accept(0.0, paused(1)).unwrap();
        assert_eq!((a.sim.state, a.sim.menu), (Some(SimState::Flying), false));
        let b = i.accept(0.9, paused(2)).unwrap();
        assert_eq!((b.sim.state, b.sim.menu), (Some(SimState::Flying), false));
        // a second of agreement: believed
        let c = i.accept(1.0, paused(3)).unwrap();
        assert_eq!((c.sim.state, c.sim.menu), (Some(SimState::Paused), true));
        // back to flying resets the clock
        let d = i.accept(1.1, wire(4, &format!(r#"{{{FLYING},"state":"flying"}}"#))).unwrap();
        assert_eq!((d.sim.state, d.sim.menu), (Some(SimState::Flying), false));
        let e = i.accept(1.2, wire(5, &format!(r#"{{{FLYING},"state":"menu"}}"#))).unwrap();
        assert_eq!((e.sim.state, e.sim.menu), (Some(SimState::Flying), false));
        // the packet's own menu/flying keys still count while holding
        let f = i.accept(1.3, wire(6, &format!(r#"{{{FLYING},"flying":false,"state":"menu"}}"#))).unwrap();
        assert_eq!((f.sim.state, f.sim.menu), (Some(SimState::Flying), true));
    }

    #[test]
    fn a_menu_state_on_the_ground_or_still_is_believed_at_once() {
        let mut i = Ingest::new();
        let ground = i.accept(0.0, wire(1, r#"{"ax":0.1,"az":0.2,"gnd":1.0,"ias":60.0,"state":"menu"}"#)).unwrap();
        assert_eq!((ground.sim.state, ground.sim.menu), (Some(SimState::Menu), true));
        let slow = i.accept(0.1, wire(2, r#"{"ax":0.1,"az":0.2,"ias":30.0,"state":"paused"}"#)).unwrap();
        assert_eq!((slow.sim.state, slow.sim.menu), (Some(SimState::Paused), true));
        let still = i.accept(0.2, wire(3, r#"{"ax":0.0,"ay":0.0,"az":0.0,"g":1.0,"ias":120.0,"state":"paused"}"#)).unwrap();
        assert_eq!((still.sim.state, still.sim.menu), (Some(SimState::Paused), true));
        // crashed and cinematic aren't held
        let crash = i.accept(0.3, wire(4, &format!(r#"{{{FLYING},"state":"crashed"}}"#))).unwrap();
        assert_eq!((crash.sim.state, crash.sim.menu), (Some(SimState::Crashed), true));
    }

    #[test]
    fn keeps_the_route_until_its_version_changes() {
        let mut i = Ingest::new();
        let mut a = t(Some(1), 1);
        a.sim.route = Some(vec![SimRoutePoint { id: "EPWA".into(), lat: 52.0, lon: 21.0, ..Default::default() }]);
        a.sim.route_version = Some(1);
        a.sim.plan = Some(SimPlan { dep: "EPMO".into(), ..Default::default() });
        i.accept(0.0, a);
        let mut b = t(Some(1), 2);
        b.sim.route_version = Some(1);
        let b = i.accept(0.1, b).unwrap();
        assert_eq!(b.sim.route.as_ref().unwrap()[0].id, "EPWA");
        assert_eq!(b.sim.plan.as_ref().unwrap().dep, "EPMO");
        let mut c = t(Some(1), 3);
        c.sim.route_version = Some(2);
        let c = i.accept(0.2, c).unwrap();
        assert!(c.sim.route.is_none() && c.sim.plan.is_none());
    }
}
