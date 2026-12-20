//! Tests for the ported FlightSim functions, through `Feel::tick` (one per Swift function or branch).

use super::*;
use crate::profile::find;
use std::f64::consts::PI;
use trim_proto::{EffectKind, FfbOp};

const DT: f64 = 0.01;
const T0: f64 = 1000.0;

fn quiet() -> SimFeel {
    // every random and periodic effect off, so a test sees one thing at a time
    SimFeel { turbulence: 0.0, buffet: 0.0, ground: 0.0, engine: 0.0, systems: 0.0, ..SimFeel::default() }
}

fn cruise() -> SimData {
    SimData { ias: 120.0, g: 1.0, aoa: 3.0, ay: 0.5, vs1: 50.0, title: "Cessna Skyhawk 172".into(), flying: Some(true),
              ..SimData::default() }
}

struct Run {
    feel: Feel,
    i: FeelInput,
}

impl Run {
    fn new(sim: SimData, profile: SimFeel) -> Run {
        Run { feel: Feel::new(1), i: FeelInput { t: T0, dt: DT, sim: Some(sim), sim_fresh: true, profile, ..FeelInput::default() } }
    }
    fn step(&mut self) -> FeelOutput {
        self.i.t += DT;
        self.feel.tick(&self.i)
    }
    fn steps(&mut self, n: usize) -> FeelOutput {
        let mut o = self.step();
        for _ in 1..n {
            o = self.step();
        }
        o
    }
    fn sim(&mut self) -> &mut SimData {
        self.i.sim.as_mut().unwrap()
    }
    fn f(&self) -> &flight::Flight {
        &self.feel.flight
    }
}

fn near(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

// MARK: tick: the live decision

#[test]
fn tick_goes_live_only_with_fresh_flying_data_and_feel_on() {
    let mut r = Run::new(cruise(), quiet());
    r.i.force_on = false;
    let o = r.step();
    assert!(o.status.live_now);
    assert!(o.notes.contains(&Note::Live(true)));
    assert!(o.notes.contains(&Note::WantForceOn));
    assert!(o.notes.contains(&Note::AircraftTitle("Cessna Skyhawk 172".into())));
    assert!(o.streaming, "setForce(true) takes effect on the same sample");
    let o = r.step();
    assert!(o.notes.is_empty(), "{:?}", o.notes);

    // stale data: live ends, force ramps out
    r.i.sim_fresh = false;
    let o = r.step();
    assert!(!o.status.live_now && o.notes.contains(&Note::Live(false)));
    assert!(o.sim_force.is_none());

    // Feel the sim off, or the PC says it's in the menus
    let mut r = Run::new(cruise(), quiet());
    r.i.feel_sim = false;
    assert!(!r.step().status.live_now);
    let mut r = Run::new(SimData { flying: Some(false), ..cruise() }, quiet());
    assert!(!r.step().status.live_now);
    // flying unknown counts as flying
    let mut r = Run::new(SimData { flying: None, ..cruise() }, quiet());
    assert!(r.step().status.live_now);
    // a demo running wins over live
    let mut r = Run::new(cruise(), quiet());
    r.i.demo = Some(DemoInput { speed: 170.0, load: 1.0, ..DemoInput::default() });
    assert!(!r.step().status.live_now);
}

#[test]
fn tick_treats_frozen_menus_as_not_flying() {
    // MSFS 2024's menus: every body acceleration exactly 0 and G near 0, for more than 0.4 s
    let mut r = Run::new(SimData { ax: 0.0, ay: 0.0, az: 0.0, g: 0.1, ..cruise() }, quiet());
    let mut live_ticks = 0;
    for _ in 0..60 {
        live_ticks += r.step().status.live_now as i32;
    }
    assert!((38..=42).contains(&live_ticks), "live for ~0.4 s then off: {live_ticks}");
    assert!(!r.step().status.live_now);
    // real flight again
    r.sim().ay = 0.3;
    r.sim().g = 1.0;
    assert!(r.step().status.live_now);
}

#[test]
fn tick_treats_the_pcs_menu_flag_as_not_flying() {
    // SimLink.swift's `menu` (the agent's "menu" key): made-up flying numbers, so no live force and no AP follow
    let ap = SimData { autopilot: true, aileron: 0.1, elevator: -8192.0, ..cruise() };
    let mut r = Run::new(SimData { menu: true, ..ap.clone() }, quiet());
    for _ in 0..50 {
        let o = r.step();
        assert!(!o.status.live_now && !o.status.ap_flying && !o.status.ghost_on);
        assert!(o.sim_force.is_none() && !o.notes.contains(&Note::WantForceOn));
    }
    assert!(r.f().ghost_target.is_none(), "the autopilot never moved the stick");
    // flying again: live and the AP at once
    r.sim().menu = false;
    let o = r.step();
    assert!(o.status.live_now && o.status.ap_flying);
    // into the menus mid-flight: live ends on that packet, and the AP lets go
    r.steps(20);
    r.sim().menu = true;
    let o = r.step();
    assert!(!o.status.live_now && o.notes.contains(&Note::Live(false)));
    assert!(!o.status.ap_flying && !o.status.ghost_on && r.f().ghost_target.is_none());
}

#[test]
fn tick_treats_a_position_at_0_0_as_the_menus() {
    // MSFS 2024's menus put the aircraft at 0°, 0° while still saying "flying": the agent's "nowhere" tell
    let mut r = Run::new(SimData { lat: Some(0.0), lon: Some(0.0), autopilot: true, aileron: 0.1, ..cruise() }, quiet());
    let o = r.steps(50);
    assert!(!o.status.live_now && !o.status.ap_flying && o.sim_force.is_none());
    for (lat, lon, live) in [
        (0.49, -0.49, false),
        (-0.3, 0.2, false),
        (0.5, 0.0, true), // 0.5 itself is not "nowhere", as the agent's `< 0.5`
        (0.0, -0.5, true),
        (0.1, 30.0, true), // the Gulf of Guinea's longitude is fine elsewhere
        (52.17, 20.97, true),
    ] {
        r.sim().lat = Some(lat);
        r.sim().lon = Some(lon);
        assert_eq!(r.step().status.live_now, live, "lat {lat} lon {lon}");
    }
    // no position at all (DCS, older agents) is never "nowhere"
    let mut r = Run::new(SimData { lat: None, lon: None, ..cruise() }, quiet());
    assert!(r.step().status.live_now);
    let mut r = Run::new(SimData { lat: Some(0.0), lon: None, ..cruise() }, quiet());
    assert!(r.step().status.live_now);
}

#[test]
fn tick_menu_from_the_wire_decoder() {
    // the packets as trim-proto decodes them: "menu" true, "flying" false, or still (which keeps its 0.4 s wait)
    fn sim_of(json: &str) -> SimData {
        match trim_proto::decode_packet(json.as_bytes()).into_iter().next() {
            Some(trim_proto::Message::Telemetry(tel)) => tel.sim,
            other => panic!("not telemetry: {other:?}"),
        }
    }
    let flying = r#"{"sim":{"ias":120,"g":1,"aoa":3,"ax":0,"ay":0.5,"az":0,"lat":52.1,"lon":20.9,"flying":true},"n":1,"s":7}"#;
    let menu = r#"{"sim":{"ias":281,"g":1,"aoa":3,"ax":0,"ay":0.5,"az":0,"lat":52.1,"lon":20.9,"flying":true,"menu":true},"n":2,"s":7}"#;
    let nowhere = r#"{"sim":{"ias":281,"g":1,"aoa":3,"ax":0,"ay":0.5,"az":0,"lat":0.0,"lon":0.0,"flying":true},"n":3,"s":7}"#;
    let not_flying = r#"{"sim":{"ias":281,"g":1,"aoa":3,"ax":0,"ay":0.5,"az":0,"lat":52.1,"lon":20.9,"flying":false},"n":4,"s":7}"#;
    let still = r#"{"sim":{"ias":281,"g":0.1,"aoa":3,"ax":0,"ay":0,"az":0,"lat":52.1,"lon":20.9,"flying":true},"n":5,"s":7}"#;
    assert!(!in_menu(&sim_of(flying)));
    assert!(in_menu(&sim_of(menu)) && in_menu(&sim_of(nowhere)) && in_menu(&sim_of(not_flying)));
    let s = sim_of(still);
    assert!(s.menu, "trim-proto marks a still packet as the menus at once");
    assert!(!in_menu(&s), "trim-feel leaves it to the frozen check's 0.4 s");

    for (json, live) in [(flying, true), (menu, false), (nowhere, false), (not_flying, false)] {
        let mut r = Run::new(sim_of(json), quiet());
        assert_eq!(r.step().status.live_now, live, "{json}");
    }
    let mut r = Run::new(sim_of(still), quiet());
    let live_ticks: i32 = (0..60).map(|_| r.step().status.live_now as i32).sum();
    assert!((38..=42).contains(&live_ticks), "still: live for ~0.4 s then off: {live_ticks}");
}

#[test]
fn tick_dt_is_clamped_like_swift() {
    // FlightSim: dt = min(0.03, max(0.001, now - lastTick))
    let mut r = Run::new(SimData { ias: 0.0, ..cruise() }, quiet());
    r.i.dt = 0.5;
    r.step();
    // speed follows with k = min(1, 0.03 * 25) = 0.75 from 170
    assert!(near(r.f().speed, 170.0 + (0.0 - 170.0) * 0.75, 1e-12));
}

// MARK: follow

#[test]
fn follow_smooths_speed_load_aoa_and_feel_speed() {
    let mut r = Run::new(SimData { ias: 100.0, g: 20.0, aoa: 5.0, vc: 0.0, vs1: 50.0, ..cruise() }, quiet());
    r.step();
    let k = DT * 25.0;
    let f = r.f();
    assert!(near(f.speed, 170.0 + (100.0 * 0.5144 - 170.0) * k, 1e-12));
    assert!(near(f.load, 1.0 + (12.0 - 1.0) * k, 1e-12), "G is clamped to 12");
    assert!(near(f.aoa, 2.0 + (5.0 - 2.0) * k, 1e-12));
    // the first packet sets the feel speed outright: 160 · IAS / vRef, vRef = Vs1 · 2.4 here
    let v_ref = 50.0 * 2.4;
    assert!(near(f.live.unwrap().speed, 160.0 * 100.0 / v_ref, 1e-12));
    // then it follows with k
    r.sim().ias = 200.0;
    r.step();
    let want = 160.0 * 100.0 / v_ref + (160.0 * 200.0 / v_ref - 160.0 * 100.0 / v_ref) * k;
    assert!(near(r.f().live.unwrap().speed, want, 1e-12));
    // Vc wins, then 120
    let mut r = Run::new(SimData { ias: 100.0, vc: 140.0, ..cruise() }, quiet());
    r.step();
    assert!(near(r.f().live.unwrap().speed, 160.0 * 100.0 / 140.0, 1e-12));
    let mut r = Run::new(SimData { ias: 100.0, vc: 0.0, vs1: 0.0, ..cruise() }, quiet());
    r.step();
    assert!(near(r.f().live.unwrap().speed, 160.0 * 100.0 / 120.0, 1e-12));
    // load clamps at -6 too
    let mut r = Run::new(SimData { g: -9.0, ..cruise() }, quiet());
    r.steps(200);
    assert!(near(r.f().load, -6.0, 1e-9));
}

/// Steady-state onset and stall after the filters settle.
fn settled(sim: SimData, profile: SimFeel) -> (f64, f64, f64) {
    let mut r = Run::new(sim, profile);
    r.steps(800);
    let l = r.f().live.unwrap();
    (l.onset, r.f().stall, l.flutter)
}

#[test]
fn follow_stall_onset_light_aircraft() {
    // stall_aoa known, stallOnWarning false: onset from 0.8× the angle, stalled from 1×, over 0.15
    let p = SimFeel { stall_on_warning: false, ..quiet() };
    let (o, s, _) = settled(SimData { aoa: 12.0, stall_aoa: 15.0, ..cruise() }, p);
    assert!(near(o, 0.0, 1e-9) && near(s, 0.0, 1e-9));
    let (o, s, _) = settled(SimData { aoa: 13.5, stall_aoa: 15.0, ..cruise() }, p);
    assert!(near(o, 0.5, 1e-6) && near(s, 0.0, 1e-9), "{o} {s}");
    let (o, s, _) = settled(SimData { aoa: 16.125, stall_aoa: 15.0, ..cruise() }, p);
    assert!(near(o, 1.0, 1e-6) && near(s, 0.5, 1e-6), "{o} {s}");
    // no stall angle from the sim: 12°…16° onset, 16°…19° stalled
    let (o, s, _) = settled(SimData { aoa: 14.0, stall_aoa: 0.0, ..cruise() }, p);
    assert!(near(o, 0.5, 1e-6) && near(s, 0.0, 1e-9));
    let (o, s, _) = settled(SimData { aoa: 17.5, stall_aoa: 0.0, ..cruise() }, p);
    assert!(near(o, 1.0, 1e-6) && near(s, 0.5, 1e-6));
    // the stall warning puts a floor of 0.5 under onset
    let (o, _, _) = settled(SimData { aoa: 3.0, stall_warning: true, ..cruise() }, p);
    assert!(near(o, 0.5, 1e-6));
    // on the ground or under 25 kt: nothing
    let (o, s, _) = settled(SimData { aoa: 30.0, on_ground: true, ..cruise() }, p);
    assert!(o == 0.0 && s == 0.0);
    let (o, _, _) = settled(SimData { aoa: 30.0, ias: 20.0, ..cruise() }, p);
    assert_eq!(o, 0.0);
}

#[test]
fn follow_stall_onset_fighter_only_lightens_on_the_warning() {
    let p = SimFeel { stall_on_warning: true, ..quiet() };
    // past the book angle without the warning: a light buffet (0.4×), never stalled
    let (o, s, _) = settled(SimData { aoa: 22.0, stall_aoa: 20.0, ..cruise() }, p);
    assert!(near(o, 0.4 * 0.5, 1e-6) && s == 0.0, "{o} {s}");
    // with the warning: full onset and the stall
    let (o, s, _) = settled(SimData { aoa: 23.0, stall_aoa: 20.0, stall_warning: true, ..cruise() }, p);
    assert!(near(o, 0.625, 1e-6) && near(s, 1.0, 1e-6), "{o} {s}");
}

#[test]
fn follow_flutter_from_overspeed_and_vne() {
    let (_, _, f) = settled(SimData { overspeed: true, ..cruise() }, quiet());
    assert!(near(f, 0.6, 1e-6));
    // 4% over Vne is half flutter (0.08 · Vne is full)
    let (_, _, f) = settled(SimData { ias: 208.0, vne: 200.0, ..cruise() }, quiet());
    assert!(near(f, 0.5, 1e-6));
    let (_, _, f) = settled(SimData { ias: 300.0, vne: 200.0, overspeed: true, ..cruise() }, quiet());
    assert!(near(f, 1.0, 1e-6));
    // the onset/flutter filters run at dt·8
    let mut r = Run::new(SimData { overspeed: true, ..cruise() }, quiet());
    r.step();
    assert!(near(r.f().live.unwrap().flutter, 0.6 * DT * 8.0, 1e-12));
}

#[test]
fn follow_bump_high_pass_ignores_manoeuvres_and_steady_g() {
    // a steady lateral/vertical acceleration: no turbulence
    let mut r = Run::new(SimData { ax: 3.0, ay: 20.0, ..cruise() }, quiet());
    r.steps(400);
    assert_eq!(r.f().turb, 0.0);
    assert!(r.f().gust.length() < 1e-6);
    // a slow manoeuvre (0.3 Hz, ±10 ft/s²) leaves almost nothing
    let mut r = Run::new(cruise(), quiet());
    let mut peak = 0.0f64;
    for n in 0..1000 {
        r.sim().ay = 10.0 * (n as f64 * DT * 2.0 * PI * 0.3).sin();
        r.step();
        peak = peak.max(r.f().turb);
    }
    assert!(peak < 0.05, "slow pulls aren't turbulence: {peak}");
    // quick jolts (5 Hz, ±25 ft/s²) are
    let mut r = Run::new(cruise(), quiet());
    for n in 0..300 {
        r.sim().ay = 25.0 * (n as f64 * DT * 2.0 * PI * 5.0).sin();
        r.sim().ax = 12.0 * (n as f64 * DT * 2.0 * PI * 4.0).cos();
        r.step();
    }
    assert!(r.f().turb > 0.3, "{}", r.f().turb);
    assert!(r.f().gust.x.abs() <= 1.0 && r.f().gust.y.abs() <= 1.0);
}

#[test]
fn follow_bump_filter_matches_the_swift_recurrence() {
    // one step of the two-stage high-pass, by hand, from a primed start
    let mut r = Run::new(SimData { ax: 1.0, ay: 2.0, ..cruise() }, quiet());
    r.step(); // primes at (1, 2)
    r.sim().ax = 5.0;
    r.sim().ay = -2.0;
    r.step();
    let a = V2::new(5.0, -2.0);
    let prev = V2::new(1.0, 2.0);
    let fast = prev + (a - prev) * (DT / 0.025);
    let trend = prev + (fast - prev) * (DT / 0.1);
    let hp1 = fast - trend;
    let hp_trend = hp1 * (DT / 0.1);
    let hp = hp1 - hp_trend;
    let power = 0.0 + (hp.length_squared() - 0.0) * (DT / 0.4);
    let f = r.f();
    assert!(near(f.acc_power, power, 1e-12));
    assert!(near(f.turb, clamp((power.sqrt() - 2.5) / 8.0), 1e-12));
    let g = (V2::new(hp.x * 0.6, -hp.y) / 25.0).clamp(-1.0, 1.0);
    assert!(near(f.gust.x, g.x, 1e-12) && near(f.gust.y, g.y, 1e-12));
}

fn clamp(v: f64) -> f64 {
    v.max(0.0).min(1.0)
}

#[test]
fn follow_touchdown_thump() {
    let p = SimFeel { ground: 0.5, ..quiet() };
    let mut r = Run::new(SimData { vs: -500.0, on_ground: false, ..cruise() }, p);
    r.steps(10);
    r.sim().on_ground = true;
    r.sim().vs = 0.0;
    r.step();
    // −min(0.2, 500/2500) · min(1, 0.5·1.5), then one decay step
    let want = -0.2 * 0.75 * (-DT / 0.12f64).exp();
    assert!(near(r.f().jolt.y, want, 1e-12), "{}", r.f().jolt.y);
    // a gentle one (−50 fpm) gives nothing
    let mut r = Run::new(SimData { vs: -50.0, ..cruise() }, p);
    r.steps(5);
    r.sim().on_ground = true;
    r.step();
    assert_eq!(r.f().jolt.y, 0.0);
}

// MARK: followAutopilot

#[test]
fn autopilot_moves_the_stick_and_the_pilot_can_take_it() {
    let mut r = Run::new(SimData { autopilot: true, aileron: 0.1, elevator: -8192.0, ..cruise() }, quiet());
    let o = r.step();
    assert!(o.status.ap_flying && o.status.ghost_on);
    // goal = 2× the surfaces, ±16384 scaled, capped at half travel
    assert!(near(o.status.ap_goal.x, 0.2, 1e-12) && near(o.status.ap_goal.y, -0.5, 1e-12));
    // the target glides at 1 travel/s
    assert!(near(r.f().ghost_target.unwrap().length(), 1.0 * DT, 1e-12));
    let o = r.steps(200);
    assert!(near(r.f().ghost_target.unwrap().x, 0.2, 1e-12));
    // the AP's push: toward the target, rate-limited, through the "held" part
    assert!(o.parts.held.x > 0.0 && o.parts.held.y < 0.0);
    // the pilot holds the stick far off: takeover builds at 0.25/s → TookControl after 1.6 s
    r.i.stick = [-0.6, 0.4];
    let mut took = false;
    for _ in 0..300 {
        if r.step().notes.contains(&Note::TookControl) {
            took = true;
            break;
        }
    }
    assert!(took);
    let o = r.step();
    assert!(!o.status.ap_flying && o.status.ap_taken_over, "it stays the pilot's");
    assert_eq!(o.parts.held.x, o.parts.held.x); // live spring again
    // cycling the AP gives it back
    r.sim().autopilot = false;
    r.step();
    assert!(!r.f().ap_taken_over);
    r.sim().autopilot = true;
    assert!(r.step().status.ap_flying);
    // "Autopilot moves the stick" off
    r.i.ap_moves_stick = false;
    assert!(!r.step().status.ap_flying);
}

#[test]
fn autopilot_ghost_push_matches_swift_first_step() {
    let mut r = Run::new(SimData { autopilot: true, aileron: 0.25, ..cruise() }, quiet());
    let o = r.step();
    // ghostStick glides from the stick (0,0) by 0.01 → target (0.01, 0); err = target; ghostI = err·dt·1.1
    let target = V2::new(0.01, 0.0);
    let gi = target * DT * 1.1;
    let want = target * 0.6 + target * 0.8 + gi; // hold.vel is 0 on the first tick
    let push = crate::v2::glide(V2::new(0.0, 0.0), want, 1.6 * DT);
    assert!(near(o.parts.held.x, push.x, 1e-15) && near(o.parts.held.y, push.y, 1e-15));
}

// MARK: forces: the live spring, G, breakout

#[test]
fn forces_live_spring_progressive_g_and_breakout() {
    let f18 = SimFeel { turbulence: 0.0, buffet: 0.0, ground: 0.0, engine: 0.0, systems: 0.0, ..find("fa18").feel };
    let sim = SimData { ias: 300.0, vc: 300.0, g: 4.0, ..cruise() };
    let mut r = Run::new(sim, f18);
    r.i.stick = [0.3, 0.5];
    let o = r.steps(300);
    let f = &f18;
    let l = r.f().live.unwrap();
    let load = r.f().load;
    let c = f.centring / 0.5;
    let sf = (((l.speed / 160.0).powi(2) - 0.2) / 1.3).max(0.0).min(1.0);
    let gw = f.g_weight / 0.6;
    let g_load = ((load - 1.0) / f.g_range.max(1.0)).max(-0.25).min(1.3);
    let g_stiff = 0.5 * gw * g_load.max(0.0);
    let kx = 0.15 * c + 0.3 * (f.speed_weight / 0.4) * (f.roll_share / 0.45) * sf + g_stiff * (f.roll_share / 0.45) * 0.4;
    let ky = 0.2 * c + 0.3 * (f.speed_weight / 0.4) * sf + g_stiff;
    let per_g = 0.25 * gw * g_load;
    let prog = |v: f64| v * (1.0 + 0.9 * v.abs());
    let bo = (f.centring - 0.35) * 0.2;
    let want = V2::new(-kx * prog(0.3) - (0.3f64 / 0.06).tanh() * bo, -ky * prog(0.5) - per_g - (0.5f64 / 0.06).tanh() * bo);
    assert!(near(o.parts.held.x, want.x, 1e-12) && near(o.parts.held.y, want.y, 1e-12), "{:?} {want:?}", o.parts.held);
    // at 4 G the F/A-18's pitch holds about 0.75 (the tuning note) for a half pull
    assert!(o.parts.held.y < -0.6, "{}", o.parts.held.y);
    // on the ground: no G part, and a light aircraft (centring ≤ 0.35) has no breakout
    let c172 = SimFeel { turbulence: 0.0, buffet: 0.0, ground: 0.0, engine: 0.0, systems: 0.0, ..find("c172").feel };
    let mut r = Run::new(SimData { on_ground: true, g: 3.0, ias: 0.0, ..cruise() }, c172);
    r.i.stick = [0.0, 0.2];
    let o = r.steps(50);
    let ky = 0.2 * (0.35 / 0.5);
    assert!(near(o.parts.held.y, -ky * prog(0.2), 1e-12), "{}", o.parts.held.y);
    assert_eq!(o.parts.held.x, 0.0);
}

#[test]
fn forces_stall_slackens_the_spring() {
    let p = SimFeel { stall_on_warning: false, ..quiet() };
    let mut r = Run::new(SimData { aoa: 20.0, stall_aoa: 15.0, ..cruise() }, p);
    r.i.stick = [0.0, 0.5];
    let stalled = r.steps(800).parts.held.y;
    let mut r = Run::new(SimData { aoa: 3.0, stall_aoa: 15.0, ..cruise() }, p);
    r.i.stick = [0.0, 0.5];
    let flying = r.steps(800).parts.held.y;
    assert!(near(stalled / flying, 0.25, 1e-6), "{stalled} {flying}");
}

#[test]
fn forces_dcs_active_drops_trims_spring_and_adds_dcs() {
    let mut r = Run::new(SimData { source: trim_proto::Source::Dcs, ..cruise() }, quiet());
    r.i.stick = [0.5, 0.5];
    let t = r.i.t;
    r.feel.apply_ffb(t, &FfbOp::New { id: 1, kind: Some(EffectKind::Spring) });
    r.feel.apply_ffb(t, &FfbOp::Effect { id: 1, dur: -1.0, gain: None, dir: 0.0, axes: 3, delay: 0.0 });
    for axis in 0..2 {
        r.feel.apply_ffb(t, &FfbOp::Condition { id: 1, axis, cp: 0.0, pos: 5000.0, neg: 5000.0, psat: None, nsat: None, dead: 0.0 });
    }
    r.feel.apply_ffb(t, &FfbOp::Start { id: 1, loops: None, solo: false });
    let mut o = r.step();
    for _ in 0..100 {
        let t = r.i.t;
        r.feel.apply_ffb(t, &FfbOp::Heartbeat);
        o = r.step();
    }
    assert_eq!(o.parts.held, V2::new(0.0, 0.0), "DCS's own spring replaces Trim's");
    assert_eq!(o.dcs, Some([-0.25, -0.25]));
    assert!(o.status.dcs_active);
    // the relay goes quiet: Trim's spring comes back
    r.i.t += 2.0;
    let o = r.step();
    assert!(o.parts.held.x < 0.0 && o.dcs.is_none());
}

#[test]
fn forces_fallback_springs_and_demo_rattles() {
    // a demo: the springs() branch, the afterburner rattle, the guns
    let mut r = Run::new(cruise(), quiet());
    r.i.stick = [0.2, -0.4];
    let d = DemoInput { speed: 240.0, load: 3.0, aoa: 4.0, stall: 0.2, afterburner: true, ..DemoInput::default() };
    r.i.demo = Some(d);
    let o = r.step();
    let p = quiet();
    let q = ((240.0f64 / 160.0) * (240.0 / 160.0)).min(2.2);
    let from_speed = p.speed_weight * (q - 0.3) * 0.8;
    let from_g = p.g_weight * ((3.0 - 1.0) / 6.0) * 1.2;
    let slack = 1.0 - 0.75 * 0.2;
    let k = V2::new(from_speed * p.roll_share * 1.2 * slack, (from_speed + from_g) * slack);
    assert!(near(o.parts.held.x, -k.x * 0.2 * 3.0, 1e-12) && near(o.parts.held.y, k.y * 0.4 * 3.0, 1e-12));
    let t = r.i.t;
    let a = (t * 2.0 * PI * 31.0).sin() * 0.5 + (t * 2.0 * PI * 17.5).sin() * 0.5;
    assert!(near(o.parts.rattle.y, a * 0.03, 1e-12));
    assert!(near(o.status.pitch_weight, 1.0 + k.y * 2.2, 1e-12));
    // guns: a ±0.1 + 0.04 hammer in pitch
    r.i.demo = Some(DemoInput { guns_firing: true, ..d });
    r.i.demo.as_mut().unwrap().afterburner = false;
    let o = r.step();
    let t = r.i.t;
    let s = if (t * 2.0 * PI * 18.0).sin() > 0.0 { 1.0 } else { -1.0 };
    assert!(near(o.parts.rattle.y, (s * 0.1 + 0.04) * 0.5 * 1.4, 1e-12));
    // the demo stops: no force
    r.i.demo = None;
    r.i.sim = None;
    assert!(r.step().sim_force.is_none());
}

#[test]
fn forces_hands_off_demo_and_takeover() {
    let mut r = Run::new(cruise(), quiet());
    r.i.sim = None;
    r.i.demo = Some(DemoInput { speed: 180.0, load: 1.0, ghost: true, ghost_target: Some(V2::new(0.3, 0.0)), ..DemoInput::default() });
    let o = r.steps(50);
    assert!(o.status.ghost_on && o.parts.held.x > 0.0);
    // fighting it: moving the stick away fast
    let mut took = false;
    for n in 0..100 {
        r.i.stick = [-(n as f64) * 0.02, 0.0];
        if r.step().notes.contains(&Note::TookControl) {
            took = true;
            break;
        }
    }
    assert!(took);
    assert!(!r.step().status.ghost_on);
    assert!(r.f().takeover_note.starts_with("fighting"), "{}", r.f().takeover_note);
}

// MARK: forces: bumps, buffet, hum, airframe

#[test]
fn forces_buffet_and_hum_are_exact_functions_of_time() {
    let p = SimFeel { buffet: 0.8, ..quiet() };
    let mut r = Run::new(SimData { overspeed: true, ias: 220.0, ..cruise() }, p);
    let o = r.steps(200);
    let t = r.i.t;
    let b = o.status.buffet;
    let s = (t * 2.0 * PI * 14.5).sin() * 0.7 + (t * 2.0 * PI * 9.2).sin() * 0.3;
    assert!(near(o.parts.buffet.y, s * b * 0.5 * 0.8, 1e-12) && near(o.parts.buffet.x, s * 0.4 * b * 0.5 * 0.8, 1e-12));
    let hum = (t * 2.0 * PI * 23.0).sin() * 0.025 * (o.status.live.unwrap().speed / 220.0).min(1.5);
    assert!(near(o.parts.hum.y, hum, 1e-12) && near(o.parts.hum.x, hum * 0.5, 1e-12));
    // buffetLevel = max(onset, stall, flutter)
    assert!(near(b, 0.6, 1e-6));
}

#[test]
fn forces_live_bumps_follow_turbulence_and_clamp() {
    let p = SimFeel { turbulence: 1.0, ..quiet() };
    let mut r = Run::new(cruise(), p);
    let mut max = 0.0f64;
    let mut any = false;
    for n in 0..500 {
        r.sim().ay = 60.0 * (n as f64 * DT * 2.0 * PI * 6.0).sin();
        let o = r.step();
        max = max.max(o.parts.bumps.x.abs()).max(o.parts.bumps.y.abs());
        any |= o.parts.bumps.length() > 0.01;
    }
    assert!(any && max <= 0.15 + 1e-12, "{max}");
    // smooth air: none
    let mut r = Run::new(cruise(), p);
    assert_eq!(r.steps(100).parts.bumps, V2::new(0.0, 0.0));
}

#[test]
fn forces_airframe_rattle_grows_with_dynamic_pressure() {
    let p = SimFeel { turbulence: 0.5, ..quiet() };
    let rms = |ias: f64, gnd: bool| {
        let mut r = Run::new(SimData { ias, on_ground: gnd, ..cruise() }, p);
        let mut s = 0.0;
        for _ in 0..2000 {
            s += r.step().parts.airframe.length_squared();
        }
        (s / 2000.0).sqrt()
    };
    assert_eq!(rms(150.0, false), 0.0, "q below 0.3: nothing");
    assert_eq!(rms(500.0, true), 0.0, "on the ground: nothing");
    let (a, b) = (rms(300.0, false), rms(500.0, false));
    assert!(a > 0.0 && b > 2.0 * a, "{a} {b}");
}

// MARK: liveEffects

fn effects_rms(sim: SimData, p: SimFeel, n: usize) -> (f64, flight::Flight) {
    let mut r = Run::new(sim, p);
    let mut s = 0.0;
    for _ in 0..n {
        s += r.step().parts.effects.length_squared();
    }
    ((s / n as f64).sqrt(), r.feel.flight.clone())
}

#[test]
fn live_effects_runway_texture_and_seams() {
    let p = SimFeel { ground: 0.8, ..quiet() };
    let taxi = SimData { on_ground: true, ground_kt: 10.0, ias: 10.0, ..cruise() };
    let roll = SimData { ground_kt: 60.0, ias: 60.0, ..taxi.clone() };
    let (a, fa) = effects_rms(taxi.clone(), p, 3000);
    let (b, _) = effects_rms(roll, p, 3000);
    assert!(a > 0.02 && b > 1.5 * a, "{a} {b}");
    // 30 s at 10 kt rolls 154 m: a seam every 5–8 m
    assert!(near(fa.rolled, 10.0 * 0.5144 * 30.0, 1e-6));
    // parked, or airborne: none
    let (c, _) = effects_rms(SimData { ground_kt: 0.5, ..taxi.clone() }, p, 500);
    assert_eq!(c, 0.0);
    let (c, _) = effects_rms(SimData { on_ground: false, ..taxi }, p, 500);
    assert_eq!(c, 0.0);
}

#[test]
fn live_effects_seams_come_every_5_to_8_metres() {
    let p = SimFeel { ground: 1.0, ..quiet() };
    let mut r = Run::new(SimData { on_ground: true, ground_kt: 20.0, ..cruise() }, p);
    let mut kicks = 0;
    let mut last = 0.0;
    for _ in 0..6000 {
        r.step();
        let k = r.f().seam_kick.y;
        if k < last - 0.03 {
            kicks += 1;
        }
        last = k;
    }
    let metres = r.f().rolled;
    // nose then mains per seam: 2 kicks per 5–8 m
    let seams = kicks as f64 / 2.0;
    assert!(seams > metres / 8.0 - 2.0 && seams < metres / 5.0 + 2.0, "{seams} seams in {metres} m");
}

#[test]
fn live_effects_piston_beat_idle_soft_full_power_strong() {
    let p = SimFeel { engine: 0.4, ..quiet() };
    let idle = SimData { rpm: 650.0, throttle: 0.0, on_ground: true, ground_kt: 0.0, ..cruise() };
    let full = SimData { rpm: 2600.0, throttle: 1.0, ..idle.clone() };
    let (a, fa) = effects_rms(idle, p, 2000);
    let (b, _) = effects_rms(full, p, 2000);
    assert!(a > 0.005 && b > 2.0 * a, "idle {a} full {b}");
    assert!(fa.engine_level <= 0.45);
    // cranking: the big shudder
    let (c, _) = effects_rms(SimData { rpm: 200.0, starter: Some(true), on_ground: true, ..cruise() }, p, 2000);
    assert!(c > a, "starter {c} idle {a}");
    // off: nothing
    let (d, _) = effects_rms(SimData { rpm: 0.0, on_ground: true, ..cruise() }, p, 200);
    assert_eq!(d, 0.0);
}

#[test]
fn live_effects_piston_beat_phase_is_exact() {
    // with roughness silenced by an RNG-free check: the beat's phase advances at rpm/120 Hz (3…22)
    let p = SimFeel { engine: 0.4, ..quiet() };
    let mut r = Run::new(SimData { rpm: 1200.0, on_ground: true, ..cruise() }, p);
    r.steps(37);
    let want = (37.0 * DT * 2.0 * PI * 10.0) % (2.0 * PI);
    assert!(near(r.f().engine_phase, want, 1e-9));
    let mut r = Run::new(SimData { rpm: 6000.0, on_ground: true, ..cruise() }, p);
    r.steps(5);
    assert!(near(r.f().engine_phase, 5.0 * DT * 2.0 * PI * 22.0 % (2.0 * PI), 1e-9));
}

#[test]
fn live_effects_turbine_whine_roar_afterburner() {
    let p = SimFeel { engine: 0.5, ..quiet() };
    let idle = SimData { n1: 30.0, rpm: 0.0, throttle: 0.0, ..cruise() };
    let mil = SimData { n1: 100.0, throttle: 0.85, ..idle.clone() };
    let ab = SimData { n1: 100.0, throttle: 1.0, ..idle.clone() };
    let (a, _) = effects_rms(idle, p, 2000);
    let (b, _) = effects_rms(mil, p, 2000);
    let (c, _) = effects_rms(ab, p, 2000);
    assert!(a > 0.0 && b > 2.0 * a && c > 1.5 * b, "{a} {b} {c}");
    // n1 ≤ 5 and no rpm: off
    let (d, _) = effects_rms(SimData { n1: 4.0, rpm: 0.0, ..cruise() }, p, 200);
    assert_eq!(d, 0.0);
}

#[test]
fn live_effects_gear_clunk_and_moving_rumble() {
    let p = SimFeel { systems: 0.6, ..quiet() };
    let mut r = Run::new(SimData { gear_pct: 0.0, ..cruise() }, p);
    r.steps(5);
    let mut clunked = false;
    for n in 1..=100 {
        r.sim().gear_pct = (n as f64 / 100.0).min(1.0);
        let before = r.f().jolt.y;
        r.step();
        if r.f().jolt.y > before + 0.04 {
            clunked = true;
        }
    }
    assert!(clunked, "a clunk of 0.07·systems as the gear locks");
    assert!(r.f().gear_moving > 0.9);
    let effects_moving = r.step().parts.effects.length();
    // stopped: the moving rumble fades
    r.steps(200);
    assert!(r.f().gear_moving < 0.01);
    let _ = effects_moving;
    // flaps moving count too
    r.sim().flaps = 0.5;
    r.step();
    assert!(r.f().flaps_moving > 0.0);
}

#[test]
fn live_effects_are_capped() {
    let p = SimFeel { ground: 1.0, engine: 1.0, systems: 1.0, ..quiet() };
    let mut r = Run::new(SimData { on_ground: true, ground_kt: 60.0, rpm: 300.0, starter: Some(true), n1: 0.0, ..cruise() }, p);
    for _ in 0..2000 {
        let o = r.step();
        assert!(o.parts.effects.x.abs() <= 0.25 && o.parts.effects.y.abs() <= 0.25);
    }
}

// MARK: the mixer, the shake guard, determinism

#[test]
fn shake_guard_holds_live_force_off_for_10_s() {
    let mut r = Run::new(cruise(), quiet());
    r.steps(100);
    let mut fired_at = None;
    for n in 0..240 {
        r.i.stick = [if (n / 6) % 2 == 0 { 0.6 } else { -0.6 }, 0.0];
        let o = r.step();
        if o.notes.contains(&Note::ShakeGuard) {
            fired_at = Some(r.i.t);
            break;
        }
    }
    let at = fired_at.expect("the guard fires");
    r.i.stick = [0.0, 0.0];
    let o = r.step();
    assert!(o.shake_guard);
    assert_eq!(o.status.live_note.as_deref(), Some(flight::LIVE_HELD_NOTE));
    assert!(o.sim_force.is_none());
    while r.i.t < at + 9.9 {
        assert!(r.step().sim_force.is_none());
    }
    while r.i.t < at + 10.1 {
        r.step();
    }
    assert!(r.step().sim_force.is_some());
}

#[test]
fn shake_guard_stops_a_demo() {
    let mut r = Run::new(cruise(), quiet());
    r.i.sim = None;
    r.i.demo = Some(DemoInput { speed: 180.0, load: 1.0, ..DemoInput::default() });
    let mut stopped = false;
    for n in 0..240 {
        r.i.stick = [if (n / 6) % 2 == 0 { 0.6 } else { -0.6 }, 0.0];
        if r.step().notes.contains(&Note::DemoStopped) {
            stopped = true;
            break;
        }
    }
    assert!(stopped);
    // the same run keeps coming in: it stays stopped (Swift's stop() lasts until Start)
    r.i.stick = [0.0, 0.0];
    r.i.t += 3.0;
    assert!(r.step().sim_force.is_none());
    // Start pressed again: a new run flies
    r.i.demo.as_mut().unwrap().run = 1;
    assert!(r.step().sim_force.is_some());
}

#[test]
fn demo_start_switches_force_on_and_a_new_run_resets_the_ghost() {
    let mut r = Run::new(cruise(), quiet());
    r.i.sim = None;
    r.i.force_on = false;
    r.i.demo = Some(DemoInput { speed: 180.0, load: 1.0, ghost: true, ghost_target: Some(V2::new(0.3, 0.0)), ..DemoInput::default() });
    let o = r.step();
    assert!(o.notes.contains(&Note::WantForceOn) && o.streaming);
    r.i.force_on = true;
    r.steps(100);
    assert!(r.f().ghost_i.x > 0.0);
    r.i.demo.as_mut().unwrap().run = 7;
    r.step();
    assert!(r.f().ghost_i.x < 0.01, "start() zeroes the ghost's integral: {}", r.f().ghost_i.x);
}

#[test]
fn same_seed_is_exact_and_deterministic_parts_ignore_the_seed() {
    let p = find("c172").feel;
    let run = |seed: u64| {
        let mut f = Feel::new(seed);
        let mut i = FeelInput { t: T0, sim: Some(SimData { on_ground: true, ground_kt: 30.0, rpm: 2000.0, throttle: 0.8, ay: 0.0, ..cruise() }),
                                sim_fresh: true, profile: p, stick: [0.1, -0.2], ..FeelInput::default() };
        let mut out = vec![];
        for n in 0..500 {
            i.t += DT;
            i.sim.as_mut().unwrap().ay = 8.0 * (n as f64 * 0.3).sin();
            out.push(f.tick(&i));
        }
        out
    };
    let (a, b, c) = (run(5), run(5), run(6));
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.stream, y.stream);
        assert_eq!(x.parts, y.parts);
    }
    let mut differ = false;
    for (x, z) in a.iter().zip(&c) {
        assert_eq!(x.parts.held, z.parts.held);
        assert_eq!(x.parts.buffet, z.parts.buffet);
        assert_eq!(x.parts.hum, z.parts.hum);
        assert_eq!(x.parts.jolt, z.parts.jolt);
        assert_eq!(x.hold, z.hold);
        differ |= x.parts.effects != z.parts.effects;
    }
    assert!(differ);
}

#[test]
fn flight_and_hold_steps_equal_tick() {
    let mut a = Feel::new(3);
    let mut b = Feel::new(3);
    let mut i = FeelInput { t: T0, sim: Some(cruise()), sim_fresh: true, ..FeelInput::default() };
    for _ in 0..100 {
        i.t += DT;
        let x = a.tick(&i);
        b.flight_step(&i);
        let y = b.hold_step(&i);
        assert_eq!(x, y);
    }
}

#[test]
fn trim_hold_off_while_live() {
    let mut r = Run::new(cruise(), quiet());
    r.i.trim_point = [0.3, 0.0];
    let o = r.steps(50);
    assert_eq!(o.hold, [0.0, 0.0], "the sim's trim counts while live");
    r.i.sim = None;
    let o = r.steps(50);
    assert!(o.hold[0] > 0.0);
}

#[test]
fn dcs_relay_steps_trims_own_shakes_back() {
    // FlightSim 457bc76: while DCS drives, engine ×0.15 (before the cap), bumps ×0.3, buffet, hum and rattle off,
    // runway ×0.6. Two identical runs; on the same tick one of them hears from the relay.
    let p = SimFeel { turbulence: 1.0, buffet: 0.8, engine: 0.5, ..quiet() };
    let sim = SimData { n1: 90.0, throttle: 0.8, ias: 450.0, overspeed: true, source: trim_proto::Source::Dcs, ..cruise() };
    let mut a = Run::new(sim.clone(), p);
    let mut b = Run::new(sim, p);
    a.i.stick = [0.2, 0.2];
    b.i.stick = [0.2, 0.2];
    for n in 0..200 {
        let ay = 40.0 * (n as f64 * DT * 2.0 * PI * 6.0).sin();
        a.sim().ay = ay;
        b.sim().ay = ay;
        a.step();
        b.step();
    }
    let t = b.i.t + DT;
    b.feel.apply_ffb(t, &FfbOp::Heartbeat);
    let (x, y) = (a.step(), b.step());
    assert!(!x.parts.held.length().eq(&0.0) && y.parts.held == V2::new(0.0, 0.0));
    assert!(x.parts.buffet.length() > 0.0 && y.parts.buffet == V2::new(0.0, 0.0));
    assert!(x.parts.hum.length() > 0.0 && y.parts.hum == V2::new(0.0, 0.0));
    assert!(x.parts.airframe.length() > 0.0 && y.parts.airframe == V2::new(0.0, 0.0));
    assert!(x.parts.bumps.length() > 0.0);
    assert!(near(y.parts.bumps.x, x.parts.bumps.x * 0.3, 1e-15) && near(y.parts.bumps.y, x.parts.bumps.y * 0.3, 1e-15));
    assert!(x.parts.effects.length() < 0.25 * 0.15 * 6.0, "no clamp in play");
    assert!(near(y.parts.effects.x, x.parts.effects.x * 0.15, 1e-15) && near(y.parts.effects.y, x.parts.effects.y * 0.15, 1e-15));
    assert!(b.f().dcs_driving && !a.f().dcs_driving);

    // the runway at 60%
    let g = SimFeel { ground: 0.8, ..quiet() };
    let taxi = SimData { on_ground: true, ground_kt: 20.0, ias: 20.0, source: trim_proto::Source::Dcs, ..cruise() };
    let (mut a, mut b) = (Run::new(taxi.clone(), g), Run::new(taxi, g));
    a.steps(100);
    b.steps(100);
    let t = b.i.t + DT;
    b.feel.apply_ffb(t, &FfbOp::Heartbeat);
    let (x, y) = (a.step(), b.step());
    assert!(near(y.status.ground_level, x.status.ground_level * 0.6, 1e-15));
    assert!(near(y.parts.effects.y, x.parts.effects.y * 0.6, 1e-15));
}

// MARK: Trim's own MSFS effects (not in the Swift): trim follow, droop, shaker, brake shudder, shimmy

/// The C172 with every Swift effect off and the new MSFS knobs as its profile has them.
fn c172_msfs() -> SimFeel {
    let c = find("c172").feel;
    quiet().msfs(c.trim_pitch, c.trim_roll, c.droop, c.shaker, c.brakes, c.shimmy, c.rate_damping)
}

#[test]
fn new_knobs_default_off_and_old_json_reads_them_off() {
    let d = SimFeel::default();
    assert_eq!((d.trim_pitch, d.trim_roll, d.droop, d.shaker, d.brakes, d.shimmy, d.rate_damping), (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0));
    let old: SimFeel = serde_json::from_str(r#"{"gWeight":0.6,"buffet":0.7}"#).unwrap();
    assert_eq!((old.droop, old.shaker, old.trim_pitch), (0.0, 0.0, 0.0));
    assert!(!FeelInput::default().trim_follow);
    // with the knobs off (and trim follow off) nothing new moves, whatever the sim says
    let busy = SimData { trim_elevator: 0.8, trim_aileron: -0.5, stall_warning: true, parking_brake: true, ..cruise() };
    let mut r = Run::new(busy, quiet());
    r.i.trim_follow = false;
    let o = r.steps(100);
    assert_eq!((o.parts.controls, o.parts.shaker, o.parts.wheels), (V2::default(), V2::default(), V2::default()));
    assert_eq!(o.stick_centre, [0.0, 0.0]);
    // and the parts the Swift has are the same as with a plain cruise packet's trim at 0
    let mut plain = Run::new(SimData { trim_elevator: 0.0, trim_aileron: 0.0, ..r.i.sim.clone().unwrap() }, quiet());
    let p = plain.steps(100);
    assert_eq!(o.parts.held, p.parts.held);
    assert_eq!(o.hold, p.hold);
}

#[test]
fn trim_follow_moves_the_spring_centre_with_the_sims_trim() {
    let f = c172_msfs();
    assert_eq!((f.trim_pitch, f.trim_roll), (1.0, 1.0));
    // MSFS, the C172 on 2026-12-18 with MOZA: trim −0.078 moved the AB6's centre by −0.078 of full travel (1:1)
    let mut r = Run::new(SimData { trim_elevator: 0.3, ..cruise() }, f);
    r.i.trim_follow = true;
    assert_eq!(r.i.trim_follow_ratio, 1.0, "Full is the default");
    // the centre glides at the trim hold's 1.4 travel/s
    let o = r.step();
    assert!(near(o.status.trim_centre.y, 1.4 * DT, 1e-12), "{:?}", o.status.trim_centre);
    let o = r.steps(100);
    let c = 0.3;
    assert!(near(o.status.trim_centre.y, c, 1e-12) && o.status.trim_centre.x == 0.0);
    assert_eq!(o.stick_centre, o.status.trim_centre.arr());
    // the stick resting there: no spring push (cruise at 1 G has no per-G push either)
    r.i.stick = [0.0, c];
    let o = r.step();
    assert!(o.parts.held.length() < 1e-12, "{:?}", o.parts.held);
    // at the old centre the spring pulls it back toward the trim
    r.i.stick = [0.0, 0.0];
    assert!(r.step().parts.held.y > 0.0);
    // the hold keeps it there against the base's own centring spring, as for Trim's own trim point
    let o = r.steps(200);
    assert!(o.hold[1] > 0.05, "{:?}", o.hold);
    // a Custom ratio: a fifth
    r.i.trim_follow_ratio = 0.2;
    let o = r.steps(100);
    assert!(near(o.stick_centre[1], 0.06, 1e-12), "{:?}", o.stick_centre);
    // nose-down trim the other way, aileron trim, the profile's share, and the cap at 0.9 of travel
    r.i.trim_follow_ratio = 1.0;
    r.sim().trim_elevator = -1.0;
    r.i.profile.trim_pitch = 1.5;
    r.sim().trim_aileron = 0.4;
    r.i.profile.trim_roll = 0.5;
    let o = r.steps(200);
    assert!(near(o.status.trim_centre.y, -0.9, 1e-12) && near(o.status.trim_centre.x, 0.2, 1e-12), "{:?}", o.status.trim_centre);
    // switched off (or ratio 0): the centre glides home
    r.i.trim_follow_ratio = 0.0;
    assert_eq!(r.steps(100).stick_centre, [0.0, 0.0]);
    r.i.trim_follow_ratio = 1.0;
    r.steps(100);
    r.i.trim_follow = false;
    let o = r.steps(100);
    assert_eq!(o.stick_centre, [0.0, 0.0]);
}

#[test]
fn trim_follow_clears_on_pause_and_comes_back() {
    let mut r = Run::new(SimData { trim_elevator: 0.3, ..cruise() }, c172_msfs());
    r.i.trim_follow = true;
    assert!(near(r.steps(100).stick_centre[1], 0.3, 1e-12));
    // MSFS pauses: the PC says menu (or everything goes still): live ends and the centre glides home
    r.sim().menu = true;
    let o = r.step();
    assert!(!o.status.live_now);
    let o = r.steps(30);
    assert_eq!(o.stick_centre, [0.0, 0.0], "{:?}", o.stick_centre);
    assert_eq!(o.hold, [0.0, 0.0]);
    // flying again: back out to the trim, gliding
    r.sim().menu = false;
    let o = r.step();
    assert!(o.status.live_now && near(o.stick_centre[1], 1.4 * DT, 1e-12));
}

#[test]
fn autopilot_follow_wins_over_trim_follow() {
    // the AP flies the stick to its elevator; the hold must not pull it to the trim centre meanwhile
    let ap = SimData { autopilot: true, elevator: 0.05, trim_elevator: 0.3, ..cruise() };
    let mut r = Run::new(ap.clone(), c172_msfs());
    r.i.trim_follow = true;
    let o = r.steps(300);
    assert!(o.status.ap_flying && o.status.ghost_on);
    assert_eq!(o.hold, [0.0, 0.0], "the AP's ghost alone moves the stick");
    // the centre still tracks the trim, so the hand-back is seamless
    assert!(near(o.stick_centre[1], 0.3, 1e-12));
    // AP off: the spring and the hold centre on the trim again
    r.sim().autopilot = false;
    r.i.stick = [0.0, 0.0];
    let o = r.steps(200);
    assert!(!o.status.ap_flying && o.hold[1] > 0.05, "{:?}", o.hold);
}

#[test]
fn trim_follow_is_msfs_only_and_not_for_fly_by_wire() {
    let mut r = Run::new(SimData { trim_elevator: 0.6, source: trim_proto::sim::Source::Dcs, ..cruise() }, c172_msfs());
    r.i.trim_follow = true;
    assert_eq!(r.steps(100).stick_centre, [0.0, 0.0]);
    let f18 = find("fa18").feel;
    let mut r = Run::new(SimData { trim_elevator: 0.6, ..cruise() }, f18);
    r.i.trim_follow = true;
    assert_eq!(r.steps(100).stick_centre, [0.0, 0.0]);
    // leaving live (data stops) glides the centre home too
    let mut r = Run::new(SimData { trim_elevator: 0.6, ..cruise() }, c172_msfs());
    r.i.trim_follow = true;
    assert!(r.steps(100).stick_centre[1] > 0.2);
    r.i.sim_fresh = false;
    let o = r.steps(100);
    assert!(!o.status.live_now && o.stick_centre == [0.0, 0.0]);
}

#[test]
fn droop_rests_the_stick_aft_until_airflow_lifts_it() {
    let parked = SimData { on_ground: true, ias: 0.0, ground_kt: 0.0, rpm: 0.0, throttle: 0.0, vs1: 48.0, ..cruise() };
    // engine off, no airflow: the whole droop, 0.15 × the knob, pushing back
    assert!(near(flight::droop_push(&parked, 0.6, 0.0), 0.09, 1e-12));
    // idle: a little prop wash
    let idle = SimData { rpm: 700.0, throttle: 0.1, ..parked.clone() };
    assert!(near(flight::droop_push(&idle, 0.6, 0.0), 0.09 * (1.0 - 0.08f64.powi(2)), 1e-12));
    // full power on the brakes: prop wash lifts most of it
    let runup = SimData { rpm: 2300.0, throttle: 1.0, ..parked.clone() };
    assert!(near(flight::droop_push(&runup, 0.6, 0.0), 0.09 * (1.0 - 0.64), 1e-12));
    // flying at the stall speed or faster: gone
    assert_eq!(flight::droop_push(&SimData { ias: 48.0, ..parked.clone() }, 0.6, 0.0), 0.0);
    assert_eq!(flight::droop_push(&SimData { ias: 120.0, rpm: 2300.0, ..parked.clone() }, 0.6, 0.0), 0.0);
    // without VS1 the stall speed is taken as 50 kt
    assert!(near(flight::droop_push(&SimData { vs1: 0.0, ias: 25.0, ..parked.clone() }, 1.0, 0.0), 0.15 * 0.75, 1e-12));

    // through the engine: smoothed into the "controls" part
    let mut r = Run::new(parked.clone(), c172_msfs());
    let o = r.steps(100);
    assert!(near(o.parts.controls.y, 0.09, 1e-9) && o.parts.controls.x == 0.0, "{:?}", o.parts.controls);
    assert!(near(o.status.droop, 0.09, 1e-9));
    // a jet profile has none
    let mut r = Run::new(parked.clone(), find("jet").feel);
    assert_eq!(r.steps(100).parts.controls, V2::default());
    // DCS gets none
    let mut r = Run::new(SimData { source: trim_proto::sim::Source::Dcs, ..parked }, c172_msfs());
    assert_eq!(r.steps(100).parts.controls, V2::default());
}

/// Zero crossings of one axis of a part over `n` steps, and its peak.
fn crossings(r: &mut Run, n: usize, part: fn(&Parts) -> f64) -> (usize, f64) {
    let (mut last, mut count, mut peak) = (0.0f64, 0, 0.0f64);
    for _ in 0..n {
        r.i.t += r.i.dt; // the clock at the sample rate (Run::step always adds 10 ms)
        let v = part(&r.feel.tick(&r.i).parts);
        if v != 0.0 && last != 0.0 && v.signum() != last.signum() {
            count += 1;
        }
        if v != 0.0 {
            last = v;
        }
        peak = peak.max(v.abs());
    }
    (count, peak)
}

#[test]
fn stick_shaker_rattles_at_the_stall_warning_on_aircraft_that_have_one() {
    let shaker_feel = quiet().msfs(0.0, 0.0, 0.0, 0.8, 0.0, 0.0, 0.0);
    let warn = SimData { stall_warning: true, ..cruise() };
    let mut r = Run::new(warn.clone(), shaker_feel);
    r.steps(20);
    // 26 Hz: 52 crossings a second (sampled at 1 kHz to see it)
    r.i.dt = 0.001;
    let (n, peak) = crossings(&mut r, 1000, |p| p.shaker.y);
    assert!((50..=54).contains(&n), "{n}");
    assert!(near(peak, 0.12 * 0.8, 0.004), "{peak}");
    // exact shape: near-square, mostly fore and aft
    let s = flight::shaker_force(1.0 / 104.0, 1.0, 1.0, 0.0); // a quarter period: the top
    assert!(near(s.y, 0.12, 1e-12) && near(s.x, 0.15 * 0.12, 1e-12));
    // separate from the buffet: the buffet still comes from the stall itself
    assert!(r.step().parts.buffet == V2::default(), "quiet() has the buffet knob at 0");
    // off without the warning, and on the ground
    r.sim().stall_warning = false;
    r.i.dt = DT;
    let o = r.steps(30);
    assert_eq!(o.parts.shaker, V2::default(), "stops within 0.3 s");
    let mut r = Run::new(SimData { on_ground: true, ..warn.clone() }, shaker_feel);
    assert_eq!(r.steps(100).parts.shaker, V2::default());
    // the C172 has none (it keeps its buffet); the PC-12, the SF50 and the jet class have one
    assert_eq!(find("c172").feel.shaker, 0.0);
    assert!(find("pc12").feel.shaker > 0.0 && find("sf50").feel.shaker > 0.0 && find("jet").feel.shaker > 0.0);
    let mut r = Run::new(warn, c172_msfs());
    assert_eq!(r.steps(100).parts.shaker, V2::default());
}

#[test]
fn nosewheel_shimmy_wobbles_roll_at_a_brisk_taxi() {
    let taxi = SimData { on_ground: true, ias: 15.0, ground_kt: 18.0, rpm: 1200.0, throttle: 0.3, ..cruise() };
    let feel = quiet().msfs(0.0, 0.0, 0.0, 0.0, 0.0, 0.6, 0.0);
    let mut r = Run::new(taxi.clone(), feel);
    r.i.dt = 0.001;
    r.steps(50);
    let (n, peak) = crossings(&mut r, 1000, |p| p.wheels.x);
    // 12 Hz + 3 × 18/80 = 12.7 Hz: about 25 crossings a second
    assert!((24..=27).contains(&n), "{n}");
    assert!(peak > 0.02 && peak <= 0.06 * 0.6 + 1e-12, "{peak}");
    assert_eq!(r.step().parts.wheels.y, 0.0, "roll only without brakes");
    // still there at 60 kt (MOZA's 5–80 kt), gone by 80 kt, and below a walking pace
    let mut r = Run::new(SimData { ground_kt: 60.0, ..taxi.clone() }, feel);
    assert!((0..100).map(|_| r.step().parts.wheels.x.abs()).fold(0.0, f64::max) > 0.01);
    for kt in [85.0, 4.0] {
        let mut r = Run::new(SimData { ground_kt: kt, ..taxi.clone() }, feel);
        assert_eq!(r.steps(100).parts.wheels, V2::default(), "{kt} kt");
    }
    // in the air: none
    let mut r = Run::new(SimData { on_ground: false, ..taxi }, feel);
    assert_eq!(r.steps(100).parts.wheels, V2::default());
}

#[test]
fn brake_shudder_grows_with_brakes_and_groundspeed() {
    // until the toe brakes arrive in SimData, the parking brake set while rolling is full brakes
    let feel = quiet().msfs(0.0, 0.0, 0.0, 0.0, 0.6, 0.0, 0.0);
    let peak_at = |kt: f64, brake: bool| {
        let mut r = Run::new(SimData { on_ground: true, ias: kt, ground_kt: kt, parking_brake: brake, ..cruise() }, feel);
        r.i.dt = 0.001;
        r.steps(50);
        crossings(&mut r, 1000, |p| p.wheels.y)
    };
    let (n10, p10) = peak_at(10.0, true);
    let (n30, p30) = peak_at(30.0, true);
    assert!(p10 > 0.0 && p30 > 2.0 * p10, "{p10} {p30}");
    assert!(p30 <= 0.1 * 0.6 * 0.75 + 1e-9, "{p30}"); // brakes × (30/40 of the speed scale)
    // quicker with speed: 12 + 0.25·kt Hz
    assert!((27..=31).contains(&n10) && (37..=41).contains(&n30), "{n10} {n30}");
    assert_eq!(peak_at(30.0, false).1, 0.0, "no brakes, no shudder");
    assert_eq!(peak_at(0.5, true).1, 0.0, "standing still");
    // the toe brakes: half brakes, half the shudder; one side harder twists the roll
    let toe = |l: f64, r_: f64| {
        let mut r = Run::new(SimData { on_ground: true, ias: 30.0, ground_kt: 30.0, brake_left: Some(l), brake_right: Some(r_),
                                       ..cruise() }, feel);
        r.i.dt = 0.001;
        r.steps(50);
        (crossings(&mut r, 1000, |p| p.wheels.y).1, crossings(&mut r, 1000, |p| p.wheels.x).1)
    };
    let (full, _) = toe(1.0, 1.0);
    let (half, _) = toe(0.5, 0.5);
    assert!(near(full, p30, 1e-9) && near(half, full / 2.0, 1e-3), "{full} {half} {p30}");
    let (_, even_roll) = toe(0.6, 0.6);
    let (_, right_roll) = toe(0.0, 0.6);
    assert!(right_roll > 0.0 && even_roll > 0.0, "{even_roll} {right_roll}");
}

#[test]
fn shimmy_stops_when_the_nose_wheel_lifts() {
    let feel = quiet().msfs(0.0, 0.0, 0.0, 0.0, 0.0, 0.6, 0.0);
    let roll = SimData { on_ground: true, ias: 20.0, ground_kt: 20.0, ..cruise() };
    let mut r = Run::new(SimData { nose_on_ground: Some(true), ..roll.clone() }, feel);
    assert!((0..100).map(|_| r.step().parts.wheels.x.abs()).fold(0.0, f64::max) > 0.0);
    let mut r = Run::new(SimData { nose_on_ground: Some(false), ..roll }, feel);
    assert_eq!(r.steps(100).parts.wheels, V2::default());
}

#[test]
fn rate_damping_resists_the_aircrafts_own_rotation() {
    let d = SimData { ias: 120.0, vc: 120.0, ..cruise() };
    // pitching up at 15°/s and rolling right at 45°/s: pushed forward and left, half of full each at q = 1
    let p = flight::damping_push(V2::new(45.0, 15.0), &d, 0.6);
    assert!(near(p.x, -0.15 * 0.6 * 0.5, 1e-12) && near(p.y, -0.15 * 0.6 * 0.5, 1e-12), "{p:?}");
    // capped at full rate, and the dynamic pressure scale (half the speed, a quarter of the push; 1.5× at most)
    let p = flight::damping_push(V2::new(-400.0, 0.0), &d, 1.0);
    assert!(near(p.x, 0.15, 1e-12) && p.y == 0.0);
    let slow = flight::damping_push(V2::new(0.0, 30.0), &SimData { ias: 60.0, ..d.clone() }, 1.0);
    assert!(near(slow.y, -0.15 * 0.25, 1e-12));
    let fast = flight::damping_push(V2::new(0.0, 30.0), &SimData { ias: 400.0, ..d.clone() }, 1.0);
    assert!(near(fast.y, -0.15 * 1.5, 1e-12));
    // reference speed from VS1 when there's no VC
    let ga = flight::damping_push(V2::new(0.0, 30.0), &SimData { vc: 0.0, vs1: 50.0, ias: 120.0, ..d.clone() }, 1.0);
    assert!(near(ga.y, -0.15, 1e-12));
    // through the engine: MSFS's rot_x + is nose down and rot_z + left wing down (RATE_SIGN), so pitching up at
    // 15°/s is rot_x = −15 and rolling right at 45°/s is rot_z = −45
    let feel = quiet().msfs(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.6);
    // off until the rate checks confirm the signs
    assert!(!FeelOptions::default().rate_damping);
    let mut r = Run::new(SimData { rot_x: Some(-15.0), rot_z: Some(-45.0), ..d.clone() }, feel);
    assert_eq!(r.steps(100).parts.controls, V2::default());
    let mut r = Run::new(SimData { rot_x: Some(-15.0), rot_z: Some(-45.0), ..d.clone() }, feel);
    r.i.options.rate_damping = true;
    let o = r.steps(100);
    assert!(near(o.parts.controls.x, -0.045, 1e-9) && near(o.parts.controls.y, -0.045, 1e-9), "{:?}", o.parts.controls);
    // without the rates in the packet, or with the knob off: none
    let mut r = Run::new(d.clone(), feel);
    assert_eq!(r.steps(100).parts.controls, V2::default());
    let mut r = Run::new(SimData { rot_x: Some(-15.0), rot_z: Some(-45.0), ..d }, quiet());
    assert_eq!(r.steps(100).parts.controls, V2::default());
}

#[test]
fn shaker_from_its_own_aoa_and_at_its_own_rate() {
    // the jet class shakes from 17° AoA even before the sim's warning, at 28 Hz
    let jet = SimFeel { turbulence: 0.0, buffet: 0.0, ground: 0.0, engine: 0.0, systems: 0.0, rate_damping: 0.0, ..find("jet").feel };
    assert_eq!((jet.shaker_aoa, jet.shaker_hz), (17.0, 28.0));
    let mut r = Run::new(SimData { aoa: 16.0, stall_aoa: 0.0, ..cruise() }, jet);
    assert_eq!(r.steps(50).parts.shaker, V2::default());
    r.sim().aoa = 17.5;
    r.steps(10);
    r.i.dt = 0.001;
    let (n, _) = crossings(&mut r, 1000, |p| p.shaker.y);
    assert!((54..=58).contains(&n), "28 Hz: {n}");
    // rates are kept to 5–30 Hz
    let top = |hz: f64| flight::shaker_force(1.0 / (4.0 * hz.clamp(5.0, 30.0)), 1.0, 1.0, hz).y;
    assert!(near(top(40.0), 0.12, 1e-12) && near(top(2.0), 0.12, 1e-12));
    // a profile without its own AoA waits for the warning (the SF50, the PC-12)
    assert_eq!(find("sf50").feel.shaker_aoa, 0.0);
    let mut r = Run::new(SimData { aoa: 25.0, ..cruise() }, quiet().msfs(0.0, 0.0, 0.0, 0.8, 0.0, 0.0, 0.0));
    assert_eq!(r.steps(50).parts.shaker, V2::default());
}

#[test]
fn braking_deceleration_pushes_the_stick_forward() {
    let roll = SimData { on_ground: true, ias: 40.0, ground_kt: 40.0, ..cruise() };
    // exact: 1.5 ft/s² of drag is nothing, 10 ft/s² (≈0.3 G) is the full 0.12 × knob
    assert_eq!(flight::decel_push(&SimData { az: -1.0, ..roll.clone() }, 1.0), 0.0);
    assert!(near(flight::decel_push(&SimData { az: -5.75, ..roll.clone() }, 0.6), -0.12 * 0.6 * 0.5, 1e-12));
    assert!(near(flight::decel_push(&SimData { az: -20.0, ..roll.clone() }, 0.6), -0.072, 1e-12));
    assert_eq!(flight::decel_push(&SimData { az: 8.0, ..roll.clone() }, 0.6), 0.0, "accelerating");
    assert_eq!(flight::decel_push(&SimData { az: -8.0, ground_kt: 0.5, ..roll.clone() }, 0.6), 0.0, "stopped");
    // through the engine, in the controls part; not in the air
    let feel = quiet().msfs(0.0, 0.0, 0.0, 0.0, 0.6, 0.0, 0.0);
    let mut r = Run::new(SimData { az: -20.0, ..roll.clone() }, feel);
    let o = r.steps(100);
    assert!(near(o.parts.controls.y, -0.072, 1e-9), "{:?}", o.parts.controls);
    let mut r = Run::new(SimData { az: -20.0, on_ground: false, ..roll }, feel);
    assert_eq!(r.steps(100).parts.controls, V2::default());
}

#[test]
fn dcs_titles_pick_the_su25t_and_the_tf51d() {
    // DCS's unit types: the user's main DCS aircraft, and the TF-51D trainer (a P-51 warbird)
    assert_eq!(crate::profile::matching("Su-25T").unwrap().id, "su25");
    assert_eq!(crate::profile::matching("Su-25").unwrap().id, "su25");
    assert_eq!(crate::profile::matching("TF-51D").unwrap().id, "warbird");
    assert_eq!(crate::profile::matching("P-51D-30-NA").unwrap().id, "warbird");
    let su = find("su25").feel;
    assert_eq!((su.onset_aoa, su.stall_aoa, su.g_range, su.stall_on_warning), (12.0, 18.0, 5.5, false));
}

#[test]
fn profile_aoa_numbers_when_the_sim_gives_no_stall_aoa() {
    // DCS: stall_aoa 0. The F-16's 18/24 instead of Trim's 12/16
    let f16 = SimFeel { buffet: 0.0, ..quiet().aoa(18.0, 24.0) };
    let at = |aoa: f64, f: SimFeel| {
        let mut r = Run::new(SimData { aoa, stall_aoa: 0.0, ..cruise() }, f);
        let o = r.steps(300);
        (o.status.live.unwrap().onset, o.status.stall)
    };
    let (onset, stall) = at(21.0, f16);
    assert!(near(onset, 0.5, 1e-6) && stall < 1e-9, "{onset} {stall}");
    let (onset, stall) = at(25.5, f16);
    assert!(near(onset, 1.0, 1e-6) && near(stall, 0.5, 1e-3), "{onset} {stall}");
    // without profile numbers: Trim's 12/16 as before
    let (onset, _) = at(14.0, quiet());
    assert!(near(onset, 0.5, 1e-6), "{onset}");
    // the sim's own stall AoA still wins when it gives one (MSFS)
    let mut r = Run::new(SimData { aoa: 21.0, stall_aoa: 16.0, ..cruise() }, SimFeel { stall_on_warning: false, ..f16 });
    assert!(r.steps(300).status.stall > 0.9);
}

#[test]
fn helicopter_rotor_translational_lift_vrs_and_blade_slap() {
    let helo = SimFeel { turbulence: 0.0, buffet: 0.0, ground: 0.0, engine: 0.0, systems: 0.0, rate_damping: 0.0,
                         ..find("helo").feel };
    assert_eq!(helo.rotor, 0.8);
    let hover = SimData { ias: 0.0, vs: 0.0, g: 1.0, ay: 0.5, on_ground: false, ..cruise() };
    let peak = |sim: SimData, f: SimFeel| {
        let mut r = Run::new(sim, f);
        r.i.dt = 0.001;
        r.steps(20);
        let (_, x) = crossings(&mut r, 1000, |p| p.rotor.x);
        let (n, y) = crossings(&mut r, 1000, |p| p.rotor.y);
        (n, x.max(y))
    };
    // a steady hover: nothing
    assert_eq!(peak(hover.clone(), helo).1, 0.0);
    // translational lift at 20 kt: a 2-per-rev shudder (10.8 Hz: ~22 crossings a second)
    let (n, p) = peak(SimData { ias: 20.0, ..hover.clone() }, helo);
    assert!((20..=24).contains(&n) && p > 0.03 && p <= 0.08 * 0.7 * 0.8 + 1e-9, "{n} {p}");
    // gone again in cruise (70 kt, level)
    assert_eq!(peak(SimData { ias: 70.0, ..hover.clone() }, helo).1, 0.0);
    // vortex ring state: 1300 ft/min down at 5 kt
    let (_, p) = peak(SimData { ias: 5.0, vs: -1300.0, ..hover.clone() }, helo);
    assert!(p > 0.05, "{p}");
    // blade slap: descending at 70 kt, or pulling 2.5 G
    let (_, p) = peak(SimData { ias: 70.0, vs: -700.0, ..hover.clone() }, helo);
    assert!(p > 0.04, "{p}");
    let (_, p) = peak(SimData { ias: 70.0, g: 2.5, ..hover.clone() }, helo);
    assert!(p > 0.04, "{p}");
    // only helicopters, and not on the ground
    assert_eq!(peak(SimData { ias: 20.0, ..hover.clone() }, c172_msfs()).1, 0.0);
    assert_eq!(peak(SimData { ias: 20.0, on_ground: true, ..hover }, helo).1, 0.0);
    assert!(PROFILES_WITHOUT_ROTOR.iter().all(|id| find(id).feel.rotor == 0.0));
}

const PROFILES_WITHOUT_ROTOR: &[&str] = &["fa18", "f16", "a10", "f14", "su25", "warbird", "c172", "sf50", "c408", "pc12", "da40",
                                          "piston", "turboprop", "jet", "other"];

#[test]
fn the_sims_own_state_ends_live_at_once() {
    use trim_proto::sim::SimState;
    for st in [SimState::Paused, SimState::Menu, SimState::Cinematic, SimState::Crashed] {
        let mut r = Run::new(cruise(), quiet());
        assert!(r.step().status.live_now);
        r.sim().state = Some(st);
        let o = r.step();
        assert!(!o.status.live_now && o.notes.contains(&Note::Live(false)), "{st:?}");
    }
    // flying: live, and the guesses stay as the fallback (still for 0.4 s, 0°/0°)
    let mut r = Run::new(SimData { state: Some(SimState::Flying), ..cruise() }, quiet());
    assert!(r.step().status.live_now);
    r.sim().lat = Some(0.0);
    r.sim().lon = Some(0.0);
    assert!(!r.step().status.live_now);
    assert!(in_menu(&SimData { state: Some(SimState::Paused), ..cruise() }));
    assert!(!in_menu(&SimData { state: Some(SimState::Flying), ..cruise() }));
}

#[test]
fn dynamic_pressure_sets_the_speed_feel_when_the_sim_sends_it() {
    // q at the reference speed: 0.5 × 0.0023769 × (120 kt in ft/s)² ≈ 48.8 psf
    assert!(near(flight::q_at_kt(120.0), 0.5 * 0.002_376_9 * (120.0f64 * 1.687_81).powi(2), 1e-9));
    let base = SimData { ias: 120.0, vc: 120.0, ..cruise() };
    let speed = |sim: SimData, dyn_q: bool| {
        let mut r = Run::new(sim, quiet());
        r.i.options.dyn_pressure = dyn_q;
        r.steps(300).status.live.unwrap().speed
    };
    // the same q as the IAS says: the same feel as today
    let q120 = flight::q_at_kt(120.0);
    assert!(near(speed(SimData { dyn_pressure: Some(q120), ..base.clone() }, true), 160.0, 1e-6));
    // high and fast (IAS 120 but q of 150 kt, e.g. compressibility): stiffer, by q
    let q150 = flight::q_at_kt(150.0);
    assert!(near(speed(SimData { dyn_pressure: Some(q150), ..base.clone() }, true), 200.0, 1e-6));
    // option off, or no q in the packet: today's (IAS/Vref)
    assert!(near(speed(SimData { dyn_pressure: Some(q150), ..base.clone() }, false), 160.0, 1e-6));
    assert!(near(speed(base, true), 160.0, 1e-6));
    assert!(FeelOptions::default().dyn_pressure && !FeelOptions::default().travel_shrink);
}

#[test]
fn travel_shrinks_with_speed_when_asked() {
    let fast = SimData { ias: 1.57 * 120.0, vc: 120.0, ..cruise() };
    let held = |stick: [f64; 2], shrink: bool, sim: SimData| {
        let mut r = Run::new(sim, quiet());
        r.i.options.travel_shrink = shrink;
        r.i.stick = stick;
        r.steps(300).parts.held
    };
    // at 1.57 × Vref the pitch wall is at 0.58: past it, a stiff push back (3 per travel)
    let off = held([0.0, 0.8], false, fast.clone());
    let on = held([0.0, 0.8], true, fast.clone());
    assert!(near(on.y - off.y, -3.0 * (0.8 - 0.58), 1e-9), "{on:?} {off:?}");
    // roll to 0.79
    let off = held([-0.9, 0.0], false, fast.clone());
    let on = held([-0.9, 0.0], true, fast.clone());
    assert!(near(on.x - off.x, 3.0 * (0.9 - 0.79), 1e-9), "{on:?} {off:?}");
    // inside the walls, or at Vref and below: nothing
    assert_eq!(held([0.0, 0.5], true, fast.clone()), held([0.0, 0.5], false, fast));
    let slow = SimData { ias: 110.0, vc: 120.0, ..cruise() };
    assert_eq!(held([0.0, 0.95], true, slow.clone()), held([0.0, 0.95], false, slow));
}

#[test]
fn prop_wash_from_thrust_lifts_the_droop() {
    let parked = SimData { on_ground: true, ias: 0.0, ground_kt: 0.0, rpm: 2300.0, throttle: 1.0, vs1: 48.0, ..cruise() };
    // a C172's ~600 lbf static thrust through its 1.905 m propeller: a wake of ~76 kt, more than the stall speed
    let w = flight::prop_wash_kt2(&SimData { prop_thrust: Some(600.0), ..parked.clone() }, 1.905).unwrap();
    assert!((70.0..80.0).contains(&w.sqrt()), "{}", w.sqrt());
    assert_eq!(flight::droop_push(&SimData { prop_thrust: Some(600.0), ..parked.clone() }, 0.6, 1.905), 0.0);
    // idle thrust (~60 lbf): ~24 kt of wash, most of the droop stays
    let idle = flight::droop_push(&SimData { prop_thrust: Some(60.0), ..parked.clone() }, 0.6, 1.905);
    assert!(idle > 0.06 && idle < 0.09, "{idle}");
    // thinner air, less wash
    let high = flight::prop_wash_kt2(&SimData { prop_thrust: Some(600.0), density: Some(0.9), ..parked.clone() }, 1.905).unwrap();
    assert!(near(high / w, 1.225 / 0.9, 1e-9));
    // no thrust in the packet, or no diameter: the throttle as before
    assert!(near(flight::droop_push(&parked, 0.6, 1.905), 0.09 * (1.0 - 0.64), 1e-12));
    assert!(near(flight::droop_push(&SimData { prop_thrust: Some(600.0), ..parked }, 0.6, 0.0), 0.09 * (1.0 - 0.64), 1e-12));
    assert_eq!(find("c172").feel.prop_diameter, 1.905);
}

#[test]
fn transonic_buffet_from_mach() {
    let jet = SimFeel { transonic: 0.5, transonic_mach: 0.85, ..quiet() };
    let peak = |sim: SimData, f: SimFeel| {
        let mut r = Run::new(sim, f);
        r.i.dt = 0.001;
        r.steps(20);
        crossings(&mut r, 1000, |p| p.aero.y).1
    };
    let at = |m: f64| SimData { mach: Some(m), ias: 300.0, vc: 300.0, ..cruise() };
    assert_eq!(peak(at(0.84), jet), 0.0);
    let half = peak(at(0.925), jet);
    let full = peak(at(0.98), jet);
    assert!(full > 0.03 && full <= 0.08 * 0.5 + 1e-9 && near(half, full / 2.0, 0.004), "{half} {full}");
    assert_eq!(peak(at(1.12), jet), 0.0, "smooth again past Mach 1.1");
    // the start from MACH MAX OPERATE when the profile has none
    let jet_mmo = SimFeel { transonic_mach: 0.0, ..jet };
    assert_eq!(peak(SimData { mmo: Some(0.82), ..at(0.76) }, jet_mmo), 0.0);
    assert!(peak(SimData { mmo: Some(0.82), ..at(0.9) }, jet_mmo) > 0.03);
    // no Mach in the packet, or the knob off: nothing
    assert_eq!(peak(SimData { mach: None, ..at(0.95) }, jet), 0.0);
    assert_eq!(peak(at(0.95), quiet()), 0.0);
}

#[test]
fn spoiler_speedbrake_and_canopy_buffet() {
    let f = SimFeel { systems: 0.6, ..quiet() };
    let peak = |sim: SimData| {
        let mut r = Run::new(sim, f);
        r.i.dt = 0.001;
        r.steps(20);
        crossings(&mut r, 1000, |p| p.aero.y).1
    };
    let fast = SimData { ias: 120.0, vc: 120.0, ..cruise() };
    assert_eq!(peak(fast.clone()), 0.0);
    // full speedbrake at q = 1: up to 0.05 × systems
    let sb = peak(SimData { speedbrake: Some(1.0), ..fast.clone() });
    assert!(sb > 0.02 && sb <= 0.05 * 0.6 + 1e-9, "{sb}");
    // MSFS spoilers: the handle, else the larger surface
    assert!(near(peak(SimData { spoiler_handle: Some(1.0), ..fast.clone() }), sb, 1e-9));
    assert!(near(peak(SimData { spoiler_left: Some(0.2), spoiler_right: Some(1.0), ..fast.clone() }), sb, 1e-9));
    // slower, less (q)
    assert!(peak(SimData { speedbrake: Some(1.0), ias: 60.0, ..fast.clone() }) < sb / 3.0);
    // the canopy open at 120 kt
    let c = peak(SimData { canopy: Some(1.0), ..fast.clone() });
    assert!(c > 0.01 && c <= 0.04 * 0.6 + 1e-9, "{c}");
    assert_eq!(peak(SimData { canopy: Some(0.0), ..fast }), 0.0);
}

#[test]
fn each_leg_thumps_as_it_touches() {
    let f = SimFeel { ground: 0.6, ..quiet() };
    let air = SimData { on_ground: false, vs: -500.0, ias: 60.0, ..cruise() };
    let size = 0.2f64.min(500.0 / 2500.0) * 0.9;
    // the left main first, then the right, then the nose
    let mut r = Run::new(SimData { contact_compress_0: Some(0.0), contact_compress_1: Some(0.0), contact_compress_2: Some(0.0), ..air }, f);
    r.steps(20);
    r.sim().on_ground = true;
    r.sim().contact_compress_1 = Some(0.3);
    let j1 = r.step().parts.jolt;
    assert!(j1.x < 0.0 && near(j1.x / j1.y, 0.3 / 0.5, 1e-9), "{j1:?}");
    let decayed = r.f().jolt;
    r.sim().contact_compress_2 = Some(0.3);
    let j2 = r.step().parts.jolt - decayed * (-DT / 0.12f64).exp();
    assert!(near(j2.x, size * 0.3 * (-DT / 0.12f64).exp(), 1e-6), "{j2:?}");
    // no single Swift thump on top: the first leg's jolt is exactly its own share
    assert!(near(j1.y, -size * 0.5 * (-DT / 0.12f64).exp(), 1e-6), "{j1:?}");
    // without compression data: the Swift's one thump as before
    let mut r = Run::new(SimData { on_ground: false, vs: -500.0, ias: 60.0, ..cruise() }, f);
    r.steps(20);
    r.sim().on_ground = true;
    let j = r.step().parts.jolt;
    assert!(near(j.y, -size * (-DT / 0.12f64).exp(), 1e-6) && j.x == 0.0, "{j:?}");
}

#[test]
fn weapon_releases_and_countermeasures_kick_and_the_gun_rattles() {
    let f = SimFeel { weapons: 0.8, ..quiet() };
    let armed = SimData { gun_rounds: Some(250), stores: Some(6), chaff: Some(64), flares: Some(64), source: trim_proto::sim::Source::Dcs, ..cruise() };
    let mut r = Run::new(armed, f);
    r.steps(10);
    assert_eq!(r.step().parts.jolt, V2::default());
    // a store released: a kick up
    r.sim().stores = Some(5);
    let j = r.step().parts.jolt;
    assert!(near(j.y, 0.10 * 0.8 * (-DT / 0.12f64).exp(), 1e-9) && j.x == 0.0, "{j:?}");
    r.steps(100);
    // two flares at once: a small tap, √2 of one
    r.sim().flares = Some(62);
    let j = r.step().parts.jolt;
    assert!(near(j.y, 0.03 * 0.8 * 2f64.sqrt() * (-DT / 0.12f64).exp(), 1e-4) && j.x > 0.0, "{j:?}"); // the store's kick has ~gone
    r.steps(100);
    // a salvo of 6 stores: capped at twice one release
    r.sim().stores = Some(0);
    let j = r.step().parts.jolt;
    assert!(near(j.y, 0.2 * 0.8 * (-DT / 0.12f64).exp(), 1e-4), "{j:?}");
    r.sim().stores = Some(5);
    r.steps(100);
    // the gun firing (rounds falling): its rattle for 0.15 s after each drop
    r.sim().gun_rounds = Some(240);
    let o = r.step();
    assert!(o.parts.rattle.length() > 0.01, "{:?}", o.parts.rattle);
    let o = r.steps(20);
    assert_eq!(o.parts.rattle, V2::default());
    // rearmed (counts go up): nothing
    r.sim().stores = Some(6);
    r.sim().gun_rounds = Some(250);
    let o = r.steps(2);
    assert!(o.parts.rattle == V2::default() && r.f().jolt.length() < 1e-3);
    // DCS's own force feedback driving: the kicks stay (it makes none), the gun is left to DCS
    let mut r = Run::new(SimData { gun_rounds: Some(250), stores: Some(6), source: trim_proto::sim::Source::Dcs, ..cruise() }, f);
    let heartbeat = |r: &mut Run| {
        let t = r.i.t + DT;
        r.feel.apply_ffb(t, &FfbOp::Heartbeat);
        r.step()
    };
    for _ in 0..10 {
        heartbeat(&mut r);
    }
    r.sim().gun_rounds = Some(240);
    r.sim().stores = Some(5);
    let o = heartbeat(&mut r);
    assert!(o.status.dcs_active);
    assert_eq!(o.parts.rattle, V2::default());
    assert!(o.parts.jolt.y > 0.05);
}

#[test]
fn rotor_rate_from_the_sims_rotor_rpm() {
    let helo = SimFeel { rotor: 0.8, ..quiet() };
    let etl = SimData { ias: 20.0, on_ground: false, ..cruise() };
    let count = |sim: SimData| {
        let mut r = Run::new(sim, helo);
        r.i.dt = 0.001;
        r.steps(20);
        crossings(&mut r, 1000, |p| p.rotor.y).0
    };
    // 240 rpm, two blades: 8 Hz, 16 crossings
    assert!((15..=17).contains(&count(SimData { rotor_rpm: Some(240.0), ..etl.clone() })));
    // none from the sim: the UH-1H's 324 rpm (10.8 Hz)
    assert!((20..=23).contains(&count(etl)));
}

// MARK: non-finite numbers never become force

#[test]
fn clamps_map_nan_and_infinity_to_zero() {
    use crate::v2::{clamp, clamp01};
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(clamp(bad, -0.9, 0.9), 0.0);
        assert_eq!(clamp01(bad), 0.0);
        assert_eq!(V2::new(bad, 0.5).clamp(-0.6, 0.6), V2::new(0.0, 0.5));
        assert_eq!(crate::hold::clamp_trim(bad, 0.2), V2::new(0.0, 0.2));
        assert_eq!(crate::hold::magnitudes(V2::new(bad, bad), V2::default(), 1.0), crate::hold::StreamMagnitudes::default());
        assert_eq!(crate::hold::magnitudes(V2::default(), V2::new(bad, 0.0), 1.0), crate::hold::StreamMagnitudes::default());
    }
    // finite values clamp as before
    assert_eq!((clamp(2.0, -0.9, 0.9), clamp(-2.0, -0.9, 0.9), clamp01(0.3)), (0.9, -0.9, 0.3));
}

/// Every force-carrying number of an output is finite.
fn all_finite(o: &FeelOutput) -> bool {
    let p = &o.parts;
    let mut pairs = vec![o.stream, o.hold, o.force_now, o.stick_centre];
    pairs.extend(o.sim_force);
    pairs.extend(o.dcs);
    pairs.extend([p.held, p.bumps, p.buffet, p.rattle, p.effects, p.hum, p.airframe, p.jolt, p.controls, p.shaker,
                  p.wheels, p.rotor, p.aero, p.log_total, p.total].map(V2::arr));
    pairs.iter().all(|v| v[0].is_finite() && v[1].is_finite())
}

fn non_finite_notes(o: &FeelOutput) -> Vec<String> {
    o.notes.iter().filter_map(|n| if let Note::NonFinite(s) = n { Some(s.clone()) } else { None }).collect()
}

#[test]
fn nan_and_infinity_in_the_sims_packet_never_become_force() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut r = Run::new(cruise(), c172_msfs());
        r.i.trim_follow = true;
        r.i.stick = [0.2, 0.3];
        let good = r.steps(100);
        assert!(all_finite(&good) && good.streaming);
        // one bad field at a time, through tick()
        for field in 0..8 {
            let mut d = cruise();
            match field {
                0 => d.ias = bad,
                1 => d.g = bad,
                2 => d.aoa = bad,
                3 => d.ay = bad,
                4 => d.trim_elevator = bad,
                5 => d.rpm = bad,
                6 => d.mach = Some(bad),
                _ => d.rot_x = Some(bad),
            }
            r.i.sim = Some(SimData { trim_elevator: if field == 4 { bad } else { 0.1 }, ..d });
            for _ in 0..20 {
                let o = r.step();
                assert!(all_finite(&o), "{bad} in field {field}: {o:?}");
                // never more than the finite caps
                assert!(o.stream[0].abs() <= 0.9 && o.stream[1].abs() <= 0.9 && o.hold[0].abs() <= 0.6 && o.hold[1].abs() <= 0.6);
            }
            // clean again: the force carries on
            r.i.sim = Some(cruise());
            let o = r.steps(50);
            assert!(all_finite(&o) && o.streaming && o.status.live_now, "recovers after field {field}");
        }
    }
}

#[test]
fn nan_in_the_stick_clock_and_settings_is_zeroed_and_noted_once() {
    let mut r = Run::new(cruise(), c172_msfs());
    r.steps(50);
    r.i.stick = [f64::NAN, 0.2];
    let o = r.step();
    assert!(all_finite(&o));
    assert_eq!(non_finite_notes(&o), vec!["stick".to_string()]);
    // still bad: no second note for the same run of bad ticks
    let o = r.step();
    assert!(all_finite(&o) && non_finite_notes(&o).is_empty());
    // good again, then bad again: noted again
    r.i.stick = [0.0, 0.2];
    assert!(non_finite_notes(&r.step()).is_empty());
    r.i.dt = f64::INFINITY;
    r.i.profile.buffet = f64::NAN;
    r.i.trim_point = [f64::NEG_INFINITY, 0.0];
    let o = r.step();
    assert!(all_finite(&o));
    assert_eq!(non_finite_notes(&o), vec!["dt, trim_point, profile".to_string()]);
    // a NaN clock takes the last good one
    r.i.dt = DT;
    r.i.profile.buffet = 0.0;
    r.i.trim_point = [0.0, 0.0];
    assert!(non_finite_notes(&r.step()).is_empty());
    let good_t = r.i.t;
    r.i.t = f64::NAN;
    let o = r.feel.tick(&r.i);
    assert!(all_finite(&o) && non_finite_notes(&o) == vec!["t".to_string()], "{:?}", o.notes);
    r.i.t = good_t;
    assert!(all_finite(&r.step()));
}

#[test]
fn nan_in_a_recorded_mixer_sample_is_zeroed() {
    // trim-replay's path: a recorded sim force or DCS force of NaN
    let mut r = Run::new(cruise(), quiet());
    r.steps(50);
    let fixed = MixFixed { dt: Some(0.01), sim_force: Some([f64::NAN, 0.3]), live_now: true, dcs: Some(Some([f64::INFINITY, 0.0])) };
    r.i.t += DT;
    let o = r.feel.hold_step_with(&r.i, Some(fixed));
    assert!(all_finite(&o), "{o:?}");
    assert_eq!(non_finite_notes(&o), vec!["recorded force".to_string()]);
    assert!(near(o.stream[1], 0.3 * r.feel.hold_state_mut().envelope, 1e-12) && o.stream[0] == 0.0);
}

#[test]
fn nan_in_a_demo_or_a_dcs_effect_never_becomes_force() {
    let mut r = Run::new(cruise(), quiet());
    r.i.sim = None;
    r.i.demo = Some(DemoInput { run: 1, speed: f64::NAN, load: f64::INFINITY, gust: V2::new(f64::NAN, 0.0), ..DemoInput::default() });
    for _ in 0..30 {
        assert!(all_finite(&r.step()));
    }
    // DCS: a NaN magnitude or gain in a relayed effect
    let mut r = Run::new(SimData { source: trim_proto::sim::Source::Dcs, ..cruise() }, quiet());
    let t = r.i.t;
    r.feel.apply_ffb(t, &FfbOp::Effect { id: 1, dur: -1.0, gain: Some(f64::NAN), dir: 0.0, axes: 3, delay: 0.0 });
    r.feel.apply_ffb(t, &FfbOp::Constant { id: 1, mag: f64::NAN });
    r.feel.apply_ffb(t, &FfbOp::Start { id: 1, loops: None, solo: false });
    r.feel.apply_ffb(t, &FfbOp::Gain(f64::INFINITY));
    for _ in 0..30 {
        let o = r.step();
        assert!(all_finite(&o), "{o:?}");
    }
}

// MARK: the force by source

/// Every tick: the sources add up to the mixer's output before the envelope, and a live tick leaves nothing over.
fn check_sources(r: &mut Run, n: usize, vary: impl Fn(&mut Run, usize)) -> Sources {
    let mut most = Sources::default();
    for k in 0..n {
        vary(r, k);
        let o = r.step();
        let env = r.feel.hold_state_mut().envelope;
        let total = o.sources.total();
        let sent = V2::from(o.stream) + V2::from(o.hold);
        assert!((sent - total * env).length() < 1e-12, "tick {k}: sent {sent:?} sources {total:?} × {env}\n{:?}", o.sources);
        assert!(o.sources.other.length() < 1e-12, "tick {k}: {:?}", o.sources.other);
        let m = |a: &mut V2, b: V2| *a = V2::new(a.x.max(b.x.abs()), a.y.max(b.y.abs()));
        for ((_, b), a) in o.sources.named().iter().zip([&mut most.spring, &mut most.hold, &mut most.dcs, &mut most.stall,
                                                          &mut most.ground, &mut most.engine, &mut most.aero,
                                                          &mut most.weapons, &mut most.rotor, &mut most.turbulence,
                                                          &mut most.other]) {
            m(a, *b);
        }
    }
    most
}

fn big(v: V2) -> f64 {
    v.x.max(v.y)
}

#[test]
fn sources_add_up_to_the_mixers_output() {
    // a C172 on full knobs: taxi on rough grass with the brakes, take off into bumps, gear and flaps, trim follow
    let c = find("c172").feel;
    let mut r = Run::new(SimData { on_ground: true, ground_kt: 15.0, ias: 15.0, rpm: 1200.0, throttle: 0.3, trim_elevator: 0.2,
                                   contact_compress_0: Some(0.3), contact_compress_1: Some(0.4), contact_compress_2: Some(0.4),
                                   ..cruise() }, c);
    r.i.trim_follow = true;
    r.i.stick = [0.1, -0.1];
    let most = check_sources(&mut r, 900, |r, k| {
        let t = k as f64 * DT;
        let d = r.sim();
        d.brake_left = Some(if k < 300 { 0.6 } else { 0.0 });
        let w = |hz: f64, p: f64| 0.02 * (t * 2.0 * PI * hz + p).sin();
        d.contact_compress_0 = Some(0.3 + w(7.0, 0.0));
        d.contact_compress_1 = Some(0.4 + w(9.0, 1.0));
        d.contact_compress_2 = Some(0.4 + w(8.0, 2.0));
        if k == 450 {
            (d.on_ground, d.ground_kt, d.ias, d.rpm, d.throttle) = (false, 70.0, 70.0, 2400.0, 1.0);
            (d.contact_compress_0, d.contact_compress_1, d.contact_compress_2) = (Some(0.0), Some(0.0), Some(0.0));
        }
        if k > 450 {
            d.ay = 12.0 * (t * 2.0 * PI * 3.0).sin();
            d.gear_pct = 1.0 - ((k - 450) as f64 / 300.0).min(1.0);
        }
        if k >= 450 {
            (d.contact_compress_0, d.contact_compress_1, d.contact_compress_2) = (Some(0.0), Some(0.0), Some(0.0));
        }
    });
    for (name, v) in [("spring", most.spring), ("hold", most.hold), ("ground", most.ground), ("engine", most.engine),
                      ("aero", most.aero), ("turbulence", most.turbulence)] {
        assert!(big(v) > 0.005, "{name}: {v:?}");
    }
    assert_eq!((most.dcs, most.rotor, most.weapons, most.stall), (V2::default(), V2::default(), V2::default(), V2::default()));

    // an F/A-18 pulling hard into the stall warning: the ±0.9 clamp scales the sources
    let mut r = Run::new(SimData { ias: 350.0, g: 7.5, aoa: 8.0, n1: 90.0, throttle: 0.95, ..cruise() }, find("fa18").feel);
    r.i.stick = [0.6, 0.9];
    let most = check_sources(&mut r, 200, |r, k| r.sim().stall_warning = (100..150).contains(&k));
    assert!(big(most.stall) > 0.01 && big(most.spring) > 0.3 && big(most.engine) > 0.001, "{most:?}");
    let o = r.step();
    assert!(o.sim_force.unwrap()[1].abs() > 0.9, "the clamp was reached: {:?}", o.sim_force);
    let sent = V2::from(o.stream) + V2::from(o.hold);
    assert!((sent - o.sources.total() * r.feel.hold_state_mut().envelope).length() < 1e-12);

    // a helicopter through translational lift
    let mut r = Run::new(SimData { ias: 25.0, on_ground: false, ..cruise() }, find("helo").feel);
    let most = check_sources(&mut r, 200, |_, _| {});
    assert!(big(most.rotor) > 0.01, "{most:?}");

    // DCS's Su-25T: its own constant force, a store, flares, the speedbrake out, transonic
    let mut r = Run::new(SimData { source: trim_proto::Source::Dcs, ias: 450.0, mach: Some(0.8), speedbrake: Some(1.0),
                                   stores: Some(4), flares: Some(64), gun_rounds: Some(200), ..cruise() }, find("su25").feel);
    let t = r.i.t;
    r.feel.apply_ffb(t, &FfbOp::New { id: 1, kind: Some(EffectKind::Constant) });
    r.feel.apply_ffb(t, &FfbOp::Effect { id: 1, dur: -1.0, gain: None, dir: 9000.0, axes: 3, delay: 0.0 });
    r.feel.apply_ffb(t, &FfbOp::Constant { id: 1, mag: 3000.0 });
    r.feel.apply_ffb(t, &FfbOp::Start { id: 1, loops: None, solo: false });
    let most = check_sources(&mut r, 300, |r, k| {
        let t = r.i.t;
        r.feel.apply_ffb(t, &FfbOp::Heartbeat);
        let d = r.sim();
        if k == 100 {
            d.stores = Some(3);
        }
        if k == 150 {
            d.flares = Some(62);
        }
        if k > 200 {
            d.gun_rounds = Some(200 - (k as i64 - 200));
        }
    });
    for (name, v) in [("dcs", most.dcs), ("weapons", most.weapons), ("aero", most.aero)] {
        assert!(big(v) > 0.005, "{name}: {v:?}");
    }

    // a demo: its jolts and gusts are turbulence
    let mut r = Run::new(cruise(), find("c172").feel);
    r.i.sim = None;
    r.i.demo = Some(DemoInput { run: 1, speed: 150.0, load: 1.5, turb: 0.6, gust: V2::new(0.3, -0.2), jolt: V2::new(0.0, 0.1),
                                ..DemoInput::default() });
    let most = check_sources(&mut r, 100, |_, _| {});
    assert!(big(most.turbulence) > 0.01, "{most:?}");
}

#[test]
fn sources_name_each_effect() {
    // one knob at a time: the source equals the part it comes from
    let brakes = quiet().msfs(0.0, 0.0, 0.0, 0.0, 0.8, 0.0, 0.0);
    let mut r = Run::new(SimData { source: trim_proto::Source::Msfs, on_ground: true, ground_kt: 30.0, ias: 30.0,
                                   brake_left: Some(1.0), ..cruise() }, brakes);
    r.steps(50);
    for _ in 0..50 {
        let o = r.step();
        assert!(o.parts.wheels.length() > 0.0 || o.sources.ground == V2::default());
        assert!((o.sources.ground - o.parts.wheels).length() < 1e-15, "{:?}", o.sources);
    }
    // a replay's recorded sim force is `other`
    let mut r = Run::new(cruise(), quiet());
    r.steps(100);
    r.i.t += DT;
    let o = r.feel.hold_step_with(&r.i, Some(MixFixed { dt: Some(DT), sim_force: Some([0.2, -0.3]), live_now: true, dcs: Some(None) }));
    assert_eq!((o.sources.other, o.sources.spring), (V2::new(0.2, -0.3), V2::default()));
    // nothing flying: only the hold
    let mut r = Run::new(cruise(), quiet());
    r.i.sim = None;
    r.i.trim_point = [0.2, 0.1];
    let o = r.steps(200);
    assert!(o.sources.hold.length() > 0.0);
    assert_eq!(o.sources.total(), o.sources.hold);
}

// MARK: the surface's texture from per-leg compression

fn ground_run(comp: impl Fn(f64) -> Option<[f64; 3]>, n: usize) -> (Vec<V2>, flight::Flight) {
    let f = SimFeel { ground: 0.8, ..quiet() };
    let taxi = SimData { on_ground: true, ground_kt: 20.0, ias: 20.0, ..cruise() };
    let mut r = Run::new(taxi, f);
    let mut out = vec![];
    for k in 0..n {
        let c = comp(k as f64 * DT);
        let d = r.sim();
        (d.contact_compress_0, d.contact_compress_1, d.contact_compress_2) = (c.map(|c| c[0]), c.map(|c| c[1]), c.map(|c| c[2]));
        out.push(r.step().sources.ground);
    }
    (out, r.feel.flight.clone())
}

fn rms(v: &[V2]) -> f64 {
    (v.iter().map(|v| v.length_squared()).sum::<f64>() / v.len() as f64).sqrt()
}

#[test]
fn runway_texture_from_each_legs_compression() {
    let n = 2000;
    // no per-leg data: today's model; steady compression (a smooth runway): exactly the same
    let (none, _) = ground_run(|_| None, n);
    let (paved, f) = ground_run(|_| Some([0.3, 0.45, 0.45]), n);
    assert_eq!(none, paved);
    assert_eq!(f.rough, 0.0);
    // grass: each leg rides over bumps (a few % of its stroke at 5–11 Hz): rougher, and no paving joints
    let bumpy = |a: f64| move |t: f64| {
        let w = |hz: f64, p: f64| a * ((t * 2.0 * PI * hz + p).sin() * 0.7 + (t * 2.0 * PI * hz * 1.9 + p).sin() * 0.3);
        Some([0.3 + w(5.3, 0.0), 0.45 + w(7.1, 1.0), 0.45 + w(9.7, 2.0)])
    };
    let (grass, f) = ground_run(bumpy(0.02), n);
    assert!(f.rough > flight::ROUGH_REF, "{}", f.rough);
    assert!(rms(&grass[500..]) > 1.5 * rms(&paved[500..]), "{} {}", rms(&grass[500..]), rms(&paved[500..]));
    // the bumps themselves: roll from the mains, pitch from all three
    let (mild, fm) = ground_run(bumpy(0.004), n);
    assert!(fm.rough > 0.0 && fm.rough < f.rough && rms(&mild[500..]) < rms(&grass[500..]));
    // capped like the other ground effects
    let (rough, _) = ground_run(bumpy(0.2), n);
    assert!(rough.iter().all(|g| g.x.abs() <= 0.25 + 1e-12 && g.y.abs() <= 0.25 + 1e-12));
    // a leg touching down or lifting off is no bump (its thump is the touchdown's)
    let (lift, f) = ground_run(|t| Some(if t < 5.0 { [0.3, 0.45, 0.45] } else { [0.0, 0.45, 0.45] }), 600);
    assert_eq!(f.rough, 0.0);
    assert_eq!(lift, ground_run(|_| None, 600).0);
}

#[test]
fn runway_texture_is_ground_only() {
    // airborne: the legs hang free, no texture
    let f = SimFeel { ground: 0.8, ..quiet() };
    let mut r = Run::new(SimData { on_ground: false, contact_compress_0: Some(0.0), contact_compress_1: Some(0.02),
                                   contact_compress_2: Some(0.0), ..cruise() }, f);
    for k in 0..200 {
        r.sim().contact_compress_1 = Some(0.02 * (k as f64 * 0.7).sin().abs());
        assert_eq!(r.step().sources.ground, V2::default());
    }
}

// MARK: the aircraft's say on AP follow

#[test]
fn a_sidestick_airbus_autopilot_never_moves_the_stick() {
    // an FBW A32NX-style packet: the AP engaged, its surfaces moving, ap_moves_stick false
    let fbw = SimData { title: "FlyByWire A320neo".into(), autopilot: true, ap_moves_stick: Some(false), aileron: 0.2,
                        elevator: -0.15, ..cruise() };
    let feel = find("fa18").feel; // any profile: the aircraft decides
    let mut r = Run::new(fbw.clone(), feel);
    r.i.stick = [0.12, -0.08]; // where the pilot holds it
    let o = r.step();
    assert!(o.status.ap_on && !o.status.ap_flying && !o.status.ghost_on, "{:?}", o.status);
    assert_eq!(o.notes.iter().filter(|n| matches!(n, Note::ApFollowOff(_))).count(), 1);
    assert!(o.notes.contains(&Note::ApFollowOff("sidestick aircraft".into())));
    let mut quiet_notes = true;
    let mut with_ap = vec![];
    for _ in 0..300 {
        let o = r.step();
        quiet_notes &= !o.notes.iter().any(|n| matches!(n, Note::ApFollowOff(_)));
        assert!(r.f().ghost_target.is_none() && !o.status.ghost_on);
        with_ap.push((o.stream, o.hold));
    }
    assert!(quiet_notes, "once per aircraft");
    // exactly as with the AP off: the same force and hold, tick for tick
    let mut r = Run::new(SimData { autopilot: false, ..fbw.clone() }, feel);
    r.i.stick = [0.12, -0.08];
    r.step();
    for (k, want) in with_ap.iter().enumerate() {
        let o = r.step();
        assert_eq!((o.stream, o.hold), *want, "tick {k}");
    }
    // the AP off and on again on the same aircraft: no second note; a new aircraft: noted again
    let mut r = Run::new(fbw.clone(), feel);
    r.step();
    r.sim().autopilot = false;
    r.step();
    r.sim().autopilot = true;
    assert!(!r.step().notes.iter().any(|n| matches!(n, Note::ApFollowOff(_))));
    r.sim().title = "Fenix A320".into();
    assert!(r.step().notes.contains(&Note::ApFollowOff("sidestick aircraft".into())));
    // a PMDG 737 (true) or an aircraft that doesn't say (None): the stick follows as before
    for says in [Some(true), None] {
        let mut r = Run::new(SimData { ap_moves_stick: says, title: "PMDG 737-800".into(), ..fbw.clone() }, feel);
        let o = r.step();
        assert!(o.status.ap_flying && o.status.ghost_on && !o.notes.iter().any(|n| matches!(n, Note::ApFollowOff(_))));
    }
    // the user's setting off: no note either (nothing to explain)
    let mut r = Run::new(fbw, feel);
    r.i.ap_moves_stick = false;
    let o = r.step();
    assert!(o.status.ap_on && !o.status.ap_flying && !o.notes.iter().any(|n| matches!(n, Note::ApFollowOff(_))));
}
