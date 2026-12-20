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
    ((t - a) / (b - a)).max(0.0).min(1.0)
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

/// Every synthetic recording, by file name.
pub fn all() -> Vec<(&'static str, Recording)> {
    vec![
        ("c172-idle-taxi-takeoff.jsonl", c172_idle_taxi_takeoff()),
        ("c172-ap-turn.jsonl", ap_turn()),
        ("fa18-high-g-pull.jsonl", fa18_high_g_pull()),
        ("dcs-f16-spring-constant.jsonl", dcs_spring_constant()),
    ]
}

/// The seed the committed synthetic goldens were made with.
pub const SEED: u64 = 20261220;
