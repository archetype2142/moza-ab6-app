//! Feeds a recording through `trim_feel::Feel`, line by line.

use crate::format::{Kind, Line, Out, Recording};
use trim_feel::{Feel, FeelInput, FeelOutput, Parts};
use trim_proto::Message;

/// What the engine produced for one line.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Index into `Recording::lines`.
    pub index: usize,
    pub k: Kind,
    pub t: f64,
    pub out: Out,
    /// The whole output, for tick and hold lines.
    pub feel: Option<FeelOutput>,
}

/// The parts under their recording names.
pub fn parts_map(p: &Parts) -> std::collections::BTreeMap<String, [f64; 2]> {
    [
        ("held", p.held), ("bumps", p.bumps), ("buffet", p.buffet), ("rattle", p.rattle), ("effects", p.effects),
        ("hum", p.hum), ("airframe", p.airframe), ("jolt", p.jolt), ("controls", p.controls), ("shaker", p.shaker), ("wheels", p.wheels), ("rotor", p.rotor), ("aero", p.aero),
        ("log_total", p.log_total), ("total", p.total),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.arr()))
    .collect()
}

/// Applies a line's sticky inputs to the running input.
pub fn apply_inputs(i: &mut FeelInput, l: &Line) {
    if let Some(v) = l.stick {
        i.stick = v;
    }
    if let Some(v) = l.stick_raw {
        i.stick_raw = v;
    }
    if let Some(v) = &l.sim {
        i.sim = v.clone();
    }
    if let Some(v) = l.fresh {
        i.sim_fresh = v;
    }
    if let Some(v) = l.settings {
        i.settings = v;
    }
    if let Some(v) = l.profile {
        i.profile = v;
    }
    if let Some(v) = l.trim {
        i.trim_point = v;
    }
    if let Some(v) = l.force_on {
        i.force_on = v;
    }
    if let Some(v) = l.halted {
        i.halted = v;
    }
    if let Some(v) = l.connected {
        i.connected = v;
    }
    if let Some(v) = l.feel_sim {
        i.feel_sim = v;
    }
    if let Some(v) = l.ap_moves_stick {
        i.ap_moves_stick = v;
    }
    if let Some(v) = &l.demo {
        i.demo = *v;
    }
}

/// The starting input: everything off until the recording says otherwise, except a connected base with force on
/// (what every recording starts from in practice; a recording that differs says so on its first line).
pub fn initial_input() -> FeelInput {
    FeelInput { feel_sim: true, ap_moves_stick: true, connected: true, force_on: true, ..FeelInput::default() }
}

/// Runs the whole recording through a fresh `Feel::new(seed)`.
pub fn replay(rec: &Recording, seed: u64) -> Vec<Step> {
    let mut feel = Feel::new(seed);
    let mut i = initial_input();
    let mut last_t: Option<f64> = None;
    let mut last_flight_t: Option<f64> = None;
    let mut steps = Vec::with_capacity(rec.lines.len());
    for (index, l) in rec.lines.iter().enumerate() {
        apply_inputs(&mut i, l);
        i.t = l.t;
        match l.k {
            Kind::Ffb => {
                if let Some(v) = &l.line {
                    let bytes = serde_json::to_vec(v).unwrap_or_default();
                    for m in trim_proto::decode_packet(&bytes) {
                        if let Message::Ffb(op) = m {
                            feel.apply_ffb(l.t, &op);
                        }
                    }
                }
                steps.push(Step { index, k: l.k, t: l.t, out: Out::default(), feel: None });
            }
            Kind::Tick => {
                i.dt = l.dt.unwrap_or_else(|| last_t.map(|p| l.t - p).unwrap_or(0.01));
                last_t = Some(l.t);
                let o = feel.tick(&i);
                steps.push(Step { index, k: l.k, t: l.t, out: out_of(&o), feel: Some(o) });
            }
            Kind::Flight => {
                i.dt = l.dt.unwrap_or_else(|| last_flight_t.map(|p| l.t - p).unwrap_or(0.01));
                last_flight_t = Some(l.t);
                feel.flight_step(&i);
                let (sim_force, parts) = feel.last_flight();
                let out = Out { sim_force: Some(sim_force), parts: parts_map(&parts), ..Out::default() };
                steps.push(Step { index, k: l.k, t: l.t, out, feel: None });
            }
            Kind::Hold => {
                let o = feel.hold_step(&i);
                let out = Out { stream: Some(o.stream), hold: Some(o.hold), dcs: Some(o.dcs), ..Out::default() };
                steps.push(Step { index, k: l.k, t: l.t, out, feel: Some(o) });
            }
        }
    }
    steps
}

/// A tick's recordable output.
pub fn out_of(o: &FeelOutput) -> Out {
    Out {
        stream: Some(o.stream),
        hold: Some(o.hold),
        sim_force: Some(o.sim_force),
        dcs: Some(o.dcs),
        parts: parts_map(&o.parts),
    }
}

/// Fills every line's `out` with what `Feel::new(seed)` produces (to make a golden from trim-feel itself).
pub fn record_outputs(rec: &mut Recording, seed: u64) {
    let steps = replay(rec, seed);
    for s in steps {
        if s.k != Kind::Ffb {
            rec.lines[s.index].out = Some(s.out);
        }
    }
    rec.header.seed = Some(seed);
}
