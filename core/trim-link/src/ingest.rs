//! What SimLink.swift's `ingest` does to telemetry before anyone sees it, for every transport:
//! - several PC Viewer windows each pass the same packets on: a packet from the same session whose sequence
//!   number isn't newer is dropped, while the last one accepted is under 2 s old;
//! - the route comes every few seconds: it is kept between those packets until the route version changes, and
//!   the plan summary with it.

use trim_proto::{SimPlan, SimRoutePoint, Telemetry};

#[derive(Default)]
pub struct Ingest {
    session: Option<i64>,
    seq: i64,
    latest_at: Option<f64>,
    kept_route: Option<Vec<SimRoutePoint>>,
    kept_route_version: Option<i64>,
    kept_plan: Option<SimPlan>,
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
        self.latest_at = Some(now);
        Some(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trim_proto::SimData;

    fn t(session: Option<i64>, seq: i64) -> Telemetry {
        Telemetry { session, seq, sim: SimData::default() }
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
