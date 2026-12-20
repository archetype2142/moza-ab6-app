//! SYNTHETIC recordings for unit tests: made-up flights, never flown, never sent to Trim's live ports. Each is a
//! smooth, deterministic script (no randomness in the inputs) at 100 ticks a second with sim packets at 60 Hz,
//! the way the Mac app sees them. Their outputs come from trim-feel itself (`runner::record_outputs`), so they
//! hold trim-feel steady; they say nothing about Swift until real recordings arrive.

use crate::format::{Header, Kind, Line, Recording, VERSION};
use serde_json::json;
use std::f64::consts::PI;
use trim_feel::profile::find;
use trim_feel::{FeelSettings, SimData};
use trim_proto::Source;

const RATE: f64 = 100.0;
const PACKET: f64 = 1.0 / 60.0;
/// The Mac app's clock is `Date.timeIntervalSinceReferenceDate`: start near a real one so the sines see the
/// same magnitude of t.
pub const T0: f64 = 788_000_000.0;

fn ramp(t: f64, a: f64, b: f64) -> f64 {
    ((t - a) / (b - a)).clamp(0.0, 1.0)
}

fn smooth(t: f64, a: f64, b: f64) -> f64 {
    let x = ramp(t, a, b);
    x * x * (3.0 - 2.0 * x)
}

/// Writes ticks for `secs` seconds; `at(t)` gives the sim packet and the line's other inputs at time t (seconds
/// from the start). Packets are written at 60 Hz only, as SimLink.latest changes.
struct Script {
    rec: Recording,
    next_packet: f64,
}

impl Script {
    fn new(name: &str, note: &str) -> Script {
        Script {
            rec: Recording {
                header: Header { trim_replay: VERSION, name: name.into(), source: "synthetic".into(), synthetic: true, seed: None,
                                 note: format!("SYNTHETIC, not a real flight. {note}") },
                lines: vec![],
            },
            next_packet: 0.0,
        }
    }

    fn tick(&mut self, t: f64, mut l: Line, sim: Option<SimData>) {
        if t + 1e-9 >= self.next_packet {
            l.sim = Some(sim);
            self.next_packet += PACKET;
        }
        l.t = T0 + t;
        self.rec.lines.push(l);
    }

    fn ffb(&mut self, t: f64, line: serde_json::Value) {
        let mut l = Line::new(Kind::Ffb, T0 + t);
        l.line = Some(line);
        self.rec.lines.push(l);
    }
}

fn first_line(profile: &str) -> Line {
    let mut l = Line::new(Kind::Tick, T0);
    l.settings = Some(FeelSettings::default());
    l.profile = Some(find(profile).feel);
    l.force_on = Some(true);
    l.halted = Some(false);
    l.connected = Some(true);
    l.feel_sim = Some(true);
    l.ap_moves_stick = Some(true);
    l.fresh = Some(true);
    l.trim = Some([0.0, 0.0]);
    l
}

fn n_ticks(secs: f64) -> usize {
    (secs * RATE).round() as usize
}

/// C172: a trimmed stick before MSFS comes in, the starter, idle, a taxi, the takeoff roll, rotation and the climb
/// with the flaps coming up.
pub fn c172_idle_taxi_takeoff() -> Recording {
    let mut s = Script::new("c172-idle-taxi-takeoff", "C172: trim hold, start, idle, taxi, takeoff roll, rotate, climb.");
    let base = SimData { title: "Cessna Skyhawk G1000 172".into(), vs1: 48.0, vc: 124.0, vne: 163.0, flying: Some(true),
                         on_ground: true, gear_pct: 1.0, gear_down: true, flaps: 0.1, ..SimData::default() };
    for n in 0..n_ticks(45.0) {
        let t = n as f64 / RATE;
        let mut l = if n == 0 { first_line("c172") } else { Line::new(Kind::Tick, 0.0) };
        let mut d = base.clone();
        // before 2 s: no fresh sim yet, Trim's own trim hold at (0, 0.15)
        if n == 0 {
            l.fresh = Some(false);
            l.trim = Some([0.0, 0.15]);
        }
        if (t - 2.0).abs() < 0.5 / RATE {
            l.fresh = Some(true);
        }
        // the engine: starter 2–4 s spinning up, idle, taxi power, full power from 25 s
        d.starter = Some((2.0..4.0).contains(&t));
        d.rpm = if t < 2.0 { 0.0 } else if t < 4.0 { 150.0 + 450.0 * ramp(t, 2.0, 4.0) } else if t < 12.0 { 650.0 }
                else if t < 25.0 { 1000.0 } else { 650.0 + 1750.0 * smooth(t, 25.0, 27.0) };
        d.throttle = if t < 12.0 { 0.0 } else if t < 25.0 { 0.25 } else { smooth(t, 25.0, 27.0) };
        // the ground: taxi 12–22 s at ~10 kt, stop, takeoff roll from 25 s, lift-off at 38 s
        d.ground_kt = if t < 12.0 { 0.0 } else if t < 22.0 { 10.0 * smooth(t, 12.0, 14.0) } else if t < 25.0 { 10.0 * (1.0 - smooth(t, 22.0, 23.5)) }
                      else { 62.0 * smooth(t, 25.0, 38.0) + 8.0 * ramp(t, 38.0, 45.0) };
        d.ias = d.ground_kt;
        d.on_ground = t < 38.0;
        d.vs = if t < 38.0 { 0.0 } else { 600.0 * smooth(t, 38.0, 40.0) };
        d.aoa = if t < 36.0 { 1.0 } else { 1.0 + 6.0 * smooth(t, 36.0, 39.0) };
        d.g = 1.0 + 0.15 * smooth(t, 37.0, 38.5) - 0.15 * smooth(t, 39.0, 41.0);
        d.agl_ft = if t < 38.0 { 0.0 } else { 600.0 / 60.0 * (t - 38.0) * 0.8 };
        d.flaps = if t < 42.0 { 0.1 } else { 0.1 * (1.0 - ramp(t, 42.0, 44.0)) };
        // the body: a little vibration and, airborne, a few quick bumps
        d.ay = 0.3 * (t * 2.0 * PI * 7.0).sin() + if t > 40.0 { 9.0 * (t * 2.0 * PI * 4.5).sin() * (t * 2.0 * PI * 0.7).sin() } else { 0.0 };
        d.ax = 0.2 * (t * 2.0 * PI * 5.0).cos();
        d.az = 0.5;
        // the pilot: a little taxi steering, back stick from 35 s
        l.stick = Some([0.08 * (t * 0.9).sin() * ramp(t, 12.0, 13.0), -0.05 + 0.3 * smooth(t, 35.0, 38.5) - 0.15 * smooth(t, 40.0, 43.0)]);
        if n % 25 == 0 {
            l.stick_raw = l.stick;
        }
        s.tick(t, l, Some(d));
    }
    s.rec
}

/// C172 in cruise: the autopilot rolls into a turn and the stick follows the ailerons; at 14 s the pilot grabs it
/// and the autopilot lets go; at 17 s the autopilot is switched off.
pub fn ap_turn() -> Recording {
    let mut s = Script::new("c172-ap-turn", "C172 at 110 kt: AP turn moves the stick; the pilot takes over at 14 s.");
    let base = SimData { title: "Cessna Skyhawk G1000 172".into(), vs1: 48.0, vc: 124.0, vne: 163.0, flying: Some(true),
                         ias: 110.0, aoa: 3.0, g: 1.0, az: 0.2, gear_pct: 1.0, alt_ft: 4500.0, agl_ft: 3800.0, rpm: 2300.0,
                         throttle: 0.7, ..SimData::default() };
    let mut stick = [0.0f64, 0.0];
    for n in 0..n_ticks(20.0) {
        let t = n as f64 / RATE;
        let mut l = if n == 0 { first_line("c172") } else { Line::new(Kind::Tick, 0.0) };
        let mut d = base.clone();
        d.autopilot = (2.0..17.0).contains(&t);
        d.aileron = 0.08 * smooth(t, 3.0, 5.0) - 0.06 * smooth(t, 8.0, 9.0) + 0.01 * (t * 1.3).sin();
        d.elevator = 0.02 + 0.03 * smooth(t, 4.0, 6.0);
        d.bank = -25.0 * smooth(t, 3.0, 7.0);
        d.g = 1.0 + 0.1 * smooth(t, 3.0, 7.0);
        d.ay = 0.4 * (t * 2.0 * PI * 3.0).sin();
        d.ax = 0.3 * (t * 2.0 * PI * 2.0).sin();
        // the stick: hands off, it follows the AP's pull (a crude spring model of the base); then the pilot's hand
        if t < 14.0 {
            // the base follows ~40% of the way to where the AP drives it
            let goal = [(d.aileron * 2.0).clamp(-0.5, 0.5) * 0.4, (d.elevator * 2.0).clamp(-0.5, 0.5) * 0.4];
            stick[0] += (goal[0] - stick[0]) * 0.05;
            stick[1] += (goal[1] - stick[1]) * 0.05;
        } else {
            let k = smooth(t, 14.0, 14.8);
            stick = [stick[0] * (1.0 - k) - 0.8 * k, stick[1] * (1.0 - k) + 0.4 * k];
        }
        l.stick = Some(stick);
        s.tick(t, l, Some(d));
    }
    s.rec
}

/// F/A-18 at 420 kt: a pull to 7.5 G with the AoA building, the stall warning at the top, then afterburner.
pub fn fa18_high_g_pull() -> Recording {
    let mut s = Script::new("fa18-high-g-pull", "F/A-18 at 420 kt: pull to 7.5 G, stall warning at the top, afterburner.");
    let base = SimData { title: "FA-18E Super Hornet".into(), flying: Some(true), ias: 420.0, stall_aoa: 25.0, vne: 700.0,
                         n1: 92.0, throttle: 0.85, alt_ft: 12000.0, agl_ft: 11000.0, az: 1.0, ..SimData::default() };
    for n in 0..n_ticks(15.0) {
        let t = n as f64 / RATE;
        let mut l = if n == 0 { first_line("fa18") } else { Line::new(Kind::Tick, 0.0) };
        let mut d = base.clone();
        let pull = smooth(t, 2.0, 7.0) * (1.0 - smooth(t, 10.0, 11.5));
        d.g = 1.0 + 6.5 * pull;
        d.aoa = 4.0 + 22.0 * smooth(t, 2.0, 8.5) * (1.0 - smooth(t, 9.5, 11.0));
        d.stall_warning = d.aoa > 24.0;
        d.ias = 420.0 - 60.0 * smooth(t, 3.0, 10.0) + 80.0 * smooth(t, 11.0, 15.0);
        d.throttle = if t > 11.0 { 1.0 } else { 0.85 };
        d.n1 = if t > 11.0 { 100.0 } else { 92.0 };
        d.ay = 32.174 * (d.g - 1.0) + 6.0 * (t * 2.0 * PI * 6.0).sin() * smooth(t, 7.0, 8.0) * (1.0 - smooth(t, 9.5, 10.0));
        d.ax = 1.5 * (t * 2.0 * PI * 3.3).sin();
        l.stick = Some([0.05 * (t * 2.0).sin(), 0.8 * pull]);
        s.tick(t, l, Some(d));
    }
    s.rec
}

/// DCS (F-16C): DCS's own centring spring and, 3–6 s, a constant force pushing forward, relayed as FFB lines with
/// heartbeats; the relay goes quiet at 8 s and Trim's own spring comes back 1.5 s later.
pub fn dcs_spring_constant() -> Recording {
    let mut s = Script::new("dcs-f16-spring-constant", "DCS F-16C: relayed spring + constant force; the relay goes quiet at 8 s.");
    let base = SimData { title: "F-16C_50".into(), source: Source::Dcs, flying: Some(true), ias: 350.0, aoa: 4.0, g: 1.0,
                         ay: 0.5, ax: 0.1, n1: 85.0, throttle: 0.75, alt_ft: 8000.0, agl_ft: 7500.0, ..SimData::default() };
    let ffb = |op: serde_json::Value| op;
    for n in 0..n_ticks(12.0) {
        let t = n as f64 / RATE;
        // the relay's lines, before the tick at the same time
        if n == 10 {
            s.ffb(t, ffb(json!({"t":"ffb","op":"device","cmd":"reset"})));
            s.ffb(t, ffb(json!({"t":"ffb","op":"gain","gain":255})));
            s.ffb(t, ffb(json!({"t":"ffb","op":"new","id":1,"type":"spring"})));
            s.ffb(t, ffb(json!({"t":"ffb","op":"effect","id":1,"type":"spring","dur":-1,"gain":255,"dir":0,"axes":3,"delay":0})));
            s.ffb(t, ffb(json!({"t":"ffb","op":"condition","id":1,"type":"spring","axis":0,"cp":0,"pos":6000,"neg":6000,"psat":10000,"nsat":10000,"dead":0})));
            s.ffb(t, ffb(json!({"t":"ffb","op":"condition","id":1,"type":"spring","axis":1,"cp":-2500,"pos":8000,"neg":8000,"psat":10000,"nsat":10000,"dead":200})));
            s.ffb(t, ffb(json!({"t":"ffb","op":"start","id":1,"type":"spring","loops":1})));
        }
        if n == 300 {
            s.ffb(t, ffb(json!({"t":"ffb","op":"new","id":2,"type":"constant"})));
            s.ffb(t, ffb(json!({"t":"ffb","op":"effect","id":2,"type":"constant","dur":-1,"gain":200,"dir":18000,"axes":3,"delay":0})));
            s.ffb(t, ffb(json!({"t":"ffb","op":"envelope","id":2,"type":"constant","attack":0,"attack_ms":300,"fade":0,"fade_ms":0})));
            s.ffb(t, ffb(json!({"t":"ffb","op":"constant","id":2,"type":"constant","mag":3000})));
            s.ffb(t, ffb(json!({"t":"ffb","op":"start","id":2,"type":"constant","loops":1})));
        }
        if n == 600 {
            s.ffb(t, ffb(json!({"t":"ffb","op":"stop","id":2,"type":"constant"})));
        }
        if n > 10 && n <= 800 && n % 50 == 0 {
            s.ffb(t, ffb(json!({"t":"ffb","op":"hb"})));
        }
        let mut l = if n == 0 { first_line("f16") } else { Line::new(Kind::Tick, 0.0) };
        let d = base.clone();
        l.stick = Some([0.3 * (t * 2.0 * PI * 0.4).sin(), 0.25 * (t * 2.0 * PI * 0.25).cos()]);
        s.tick(t, l, Some(d));
    }
    s.rec
}

// MARK: one recording per Trim's own effect (not in the Swift), so a later change can't quietly alter one

/// Runs `secs` seconds of `profile` from `base`, `vary(t, &mut packet, &mut line)` each tick; the stick rests at
/// a light hand-hold.
fn effect(name: &str, note: &str, profile: &str, secs: f64, base: SimData, vary: impl Fn(f64, &mut SimData, &mut Line)) -> Recording {
    let mut s = Script::new(name, note);
    for n in 0..n_ticks(secs) {
        let t = n as f64 / RATE;
        let mut l = if n == 0 { first_line(profile) } else { Line::new(Kind::Tick, 0.0) };
        let mut d = base.clone();
        l.stick = Some([0.03 * (t * 1.1).sin(), 0.05 + 0.04 * (t * 0.7).sin()]);
        vary(t, &mut d, &mut l);
        s.tick(t, l, Some(d));
    }
    s.rec
}

fn sf50() -> SimData {
    SimData { title: "Cirrus SF50 Vision Jet".into(), flying: Some(true), vs1: 70.0, vc: 250.0, vne: 300.0, n1: 70.0,
              throttle: 0.6, alt_ft: 9000.0, agl_ft: 8000.0, ias: 200.0, aoa: 3.0, g: 1.0, ay: 0.4, ..SimData::default() }
}

fn c172_ground() -> SimData {
    SimData { title: "Cessna Skyhawk G1000 172".into(), flying: Some(true), vs1: 48.0, vc: 124.0, vne: 163.0, on_ground: true,
              gear_pct: 1.0, gear_down: true, rpm: 1000.0, throttle: 0.2, az: 0.3, ..SimData::default() }
}

/// SF50: slowing into the stall warning: the stick shaker at its own 26 Hz from 2 to 4 s.
pub fn shaker() -> Recording {
    effect("effect-shaker", "SF50 slowing: the stick shaker from 2 to 4 s.", "sf50", 5.0, sf50(), |t, d, _| {
        d.ias = 200.0 - 110.0 * smooth(t, 0.0, 3.0);
        d.aoa = 3.0 + 12.0 * smooth(t, 0.0, 3.0);
        d.stall_warning = (2.0..4.0).contains(&t);
    })
}

/// C172 rollout from 55 kt: the brakes from 1 s (the left harder), the shudder and the decel push.
pub fn brakes() -> Recording {
    effect("effect-brakes", "C172 rollout from 55 kt: braking from 1 s, the left pedal harder.", "c172", 6.0, c172_ground(), |t, d, _| {
        d.ground_kt = 55.0 - 50.0 * smooth(t, 1.0, 6.0);
        d.ias = d.ground_kt;
        let b = smooth(t, 1.0, 1.5);
        (d.brake_left, d.brake_right) = (Some(0.9 * b), Some(0.6 * b));
        d.az = -4.0 * b * (1.0 - smooth(t, 5.0, 6.0));
    })
}

/// C172 taxiing up to 85 kt: the nosewheel shimmy's bell from 5 kt, full 12–50, gone by 80.
pub fn shimmy() -> Recording {
    effect("effect-shimmy", "C172 accelerating 0 to 85 kt on the ground: nosewheel shimmy.", "c172", 8.0, c172_ground(), |t, d, _| {
        d.ground_kt = 85.0 * smooth(t, 0.0, 8.0);
        d.ias = d.ground_kt;
        d.rpm = 2300.0;
        d.throttle = 1.0;
    })
}

/// C172 run-up, parked: the prop's thrust (PROP THRUST) washes the tail and lifts the elevator's droop.
pub fn prop_wash() -> Recording {
    let base = SimData { ground_kt: 0.0, ias: 0.0, ..c172_ground() };
    effect("effect-prop-wash", "C172 parked run-up: prop thrust 60 to 600 lbf and back lifts the droop.", "c172", 6.0, base, |t, d, _| {
        let p = smooth(t, 1.0, 2.5) * (1.0 - smooth(t, 4.0, 5.0));
        d.rpm = 800.0 + 1600.0 * p;
        d.throttle = 0.1 + 0.9 * p;
        d.prop_thrust = Some(60.0 + 540.0 * p);
        d.density = Some(1.2);
    })
}

/// F-16 accelerating through Mach 0.75–1.15: the transonic buffet from Mach 0.85, gone by 1.1.
pub fn transonic() -> Recording {
    let base = SimData { title: "F-16C Viper".into(), flying: Some(true), ias: 450.0, aoa: 2.0, g: 1.0, n1: 100.0, throttle: 1.0,
                         alt_ft: 20000.0, agl_ft: 19000.0, ay: 0.4, ..SimData::default() };
    effect("effect-transonic", "F-16 in MSFS from Mach 0.75 to 1.15: transonic buffet.", "f16", 8.0, base, |t, d, _| {
        d.mach = Some(0.75 + 0.4 * smooth(t, 0.0, 8.0));
    })
}

/// A jet at 250 kt: the spoilers out 1–3 s, the speedbrake 3.5–5 s, then slowing to 60 kt with the canopy cracked.
pub fn spoilers() -> Recording {
    let base = SimData { title: "Generic jet".into(), flying: Some(true), vs1: 110.0, vc: 290.0, ias: 250.0, aoa: 3.0, g: 1.0,
                         n1: 70.0, throttle: 0.5, alt_ft: 8000.0, agl_ft: 7000.0, ay: 0.3, ..SimData::default() };
    effect("effect-spoilers", "Jet at 250 kt: spoilers, speedbrake, then the canopy open slow.", "jet", 8.0, base, |t, d, _| {
        d.spoiler_handle = Some(smooth(t, 1.0, 1.5) * (1.0 - smooth(t, 2.5, 3.0)));
        d.speedbrake = Some(smooth(t, 3.5, 4.0) * (1.0 - smooth(t, 4.5, 5.0)));
        d.ias = 250.0 - 190.0 * smooth(t, 5.0, 6.5);
        d.canopy = Some(smooth(t, 6.5, 7.0));
    })
}

/// C172 landing on grass: each leg's compression (left main, right main, nose) as it touches, then the surface's
/// texture from their bumps on the rollout.
pub fn touchdown_grass() -> Recording {
    let base = SimData { on_ground: false, ias: 55.0, ground_kt: 55.0, vs: -350.0, rpm: 900.0, throttle: 0.0, ..c172_ground() };
    effect("effect-touchdown-grass", "C172 lands on grass: left main, right main, nose; then the bumpy rollout.", "c172", 7.0, base, |t, d, _| {
        let touch = [2.6, 2.0, 2.15]; // nose, left main, right main
        let bump = |hz: f64, p: f64| 0.015 * ((t * 2.0 * PI * hz + p).sin() * 0.7 + (t * 2.0 * PI * hz * 1.9 + p).sin() * 0.3);
        let leg = |i: usize, rest: f64, hz: f64, p: f64| Some(if t < touch[i] { 0.0 } else { rest * smooth(t, touch[i], touch[i] + 0.15) + bump(hz, p) });
        d.contact_compress_0 = leg(0, 0.3, 5.3, 0.0);
        d.contact_compress_1 = leg(1, 0.45, 7.1, 1.0);
        d.contact_compress_2 = leg(2, 0.45, 9.7, 2.0);
        d.on_ground = t >= 2.0;
        if t >= 2.0 {
            d.vs = 0.0;
            d.ground_kt = 55.0 - 35.0 * smooth(t, 2.0, 7.0);
            d.ias = d.ground_kt;
        }
    })
}

/// A helicopter: away from the hover through translational lift, a fast descent (blade slap), then slowing into a
/// steep descent (vortex ring), the rotor at 324 rpm.
pub fn rotor() -> Recording {
    let base = SimData { title: "Bell 407".into(), flying: Some(true), ias: 0.0, g: 1.0, alt_ft: 1500.0, agl_ft: 1400.0, ay: 0.3,
                         rotor_rpm: Some(324.0), ..SimData::default() };
    effect("effect-rotor", "Helicopter: translational lift, blade slap, vortex ring state.", "helo", 12.0, base, |t, d, _| {
        d.ias = if t < 6.0 { 70.0 * smooth(t, 0.0, 5.0) } else { 70.0 * (1.0 - smooth(t, 7.5, 9.5)) };
        d.vs = if t < 5.0 { 0.0 } else if t < 7.5 { -800.0 * smooth(t, 5.0, 5.5) } else { -1300.0 * smooth(t, 9.0, 10.0) };
    })
}

/// DCS Su-25T with no FFB relayed: a store released, a salvo of four, chaff, flares and a gun burst.
pub fn weapons() -> Recording {
    let base = SimData { title: "Su-25T".into(), source: Source::Dcs, flying: Some(true), ias: 350.0, aoa: 4.0, g: 1.0, ay: 0.4,
                         n1: 85.0, throttle: 0.8, alt_ft: 3000.0, agl_ft: 2500.0, gun_rounds: Some(200), stores: Some(8),
                         chaff: Some(64), flares: Some(64), ..SimData::default() };
    effect("effect-weapons", "DCS Su-25T: a store, a salvo of four, chaff, flares, a 1 s gun burst.", "su25", 6.0, base, |t, d, _| {
        d.stores = Some(if t < 1.0 { 8 } else if t < 2.0 { 7 } else { 3 });
        d.chaff = Some(if t < 3.0 { 64 } else { 63 });
        d.flares = Some(if t < 3.5 { 64 } else { 62 });
        d.gun_rounds = Some(200 - (((t - 4.0).clamp(0.0, 1.0)) * 60.0) as i64);
    })
}

/// Every synthetic recording, by file name.
pub fn all() -> Vec<(&'static str, Recording)> {
    vec![
        ("c172-idle-taxi-takeoff.jsonl", c172_idle_taxi_takeoff()),
        ("c172-ap-turn.jsonl", ap_turn()),
        ("fa18-high-g-pull.jsonl", fa18_high_g_pull()),
        ("dcs-f16-spring-constant.jsonl", dcs_spring_constant()),
        ("effect-shaker.jsonl", shaker()),
        ("effect-brakes.jsonl", brakes()),
        ("effect-shimmy.jsonl", shimmy()),
        ("effect-prop-wash.jsonl", prop_wash()),
        ("effect-transonic.jsonl", transonic()),
        ("effect-spoilers.jsonl", spoilers()),
        ("effect-touchdown-grass.jsonl", touchdown_grass()),
        ("effect-rotor.jsonl", rotor()),
        ("effect-weapons.jsonl", weapons()),
    ]
}

/// The seed the committed synthetic goldens were made with.
pub const SEED: u64 = 20261220;
