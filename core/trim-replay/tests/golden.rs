//! Golden tests over the committed SYNTHETIC recordings (core/trim-replay/recordings/synthetic). Regenerate them
//! after an intended change to the feel with `cargo run -p trim-replay -- synth recordings/synthetic`.

use std::path::PathBuf;
use trim_replay::golden::{check, compare, Tolerance};
use trim_replay::runner::{record_outputs, replay};
use trim_replay::{read_recording, synth, Kind, Line, Recording};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("recordings/synthetic")
}

fn load(name: &str) -> Recording {
    let text = std::fs::read_to_string(dir().join(name)).expect("committed synthetic recording");
    read_recording(&text).unwrap()
}

#[test]
fn committed_synthetic_recordings_are_labelled_and_complete() {
    for (name, _) in synth::all() {
        let r = load(name);
        assert!(r.header.synthetic, "{name}");
        assert_eq!(r.header.source, "synthetic");
        assert!(r.header.note.starts_with("SYNTHETIC"));
        assert_eq!(r.header.seed, Some(synth::SEED));
        assert!(r.lines.iter().filter(|l| l.k != Kind::Ffb).all(|l| l.out.is_some()), "{name}");
    }
}

#[test]
fn same_seed_replays_exactly() {
    for (name, _) in synth::all() {
        let r = load(name);
        let report = check(&r, synth::SEED, Tolerance::exact());
        assert!(report.passed(), "{name}\n{}", report.summary());
        // and within the plan's tolerances
        assert!(check(&r, synth::SEED, Tolerance::default()).passed());
    }
}

#[test]
fn committed_inputs_match_the_generators() {
    // the scripts still write what was committed (else regenerate on purpose)
    for (name, gen) in synth::all() {
        let r = load(name);
        assert_eq!(r.lines.len(), gen.lines.len(), "{name}");
        for (a, b) in r.lines.iter().zip(&gen.lines) {
            assert_eq!(a.k, b.k);
            assert!((a.t - b.t).abs() < 1e-6);
            assert_eq!(a.stick.is_some(), b.stick.is_some());
            if let (Some(x), Some(y)) = (a.stick, b.stick) {
                assert!((x[0] - y[0]).abs() < 1e-12 && (x[1] - y[1]).abs() < 1e-12, "{name} t {}", a.t);
            }
            assert_eq!(a.sim.is_some(), b.sim.is_some(), "{name} t {}", a.t);
        }
    }
}

#[test]
fn other_seeds_keep_the_deterministic_parts_exact_and_the_noise_statistically_equal() {
    for (name, _) in synth::all() {
        let r = load(name);
        for seed in [1, 2, 3] {
            let rep = check(&r, seed, Tolerance::default());
            assert!(rep.det_failures.is_empty(), "{name} seed {seed}\n{}", rep.summary());
            let rep = check(&r, seed, Tolerance::independent_noise());
            assert!(rep.passed(), "{name} seed {seed}\n{}", rep.summary());
        }
    }
}

#[test]
fn the_comparison_catches_a_wrong_deterministic_value_and_a_wrong_noise_gain() {
    let mut r = load("c172-idle-taxi-takeoff.jsonl");
    // nudge one held value by 1e-5
    let l = r.lines.iter_mut().find(|l| l.t > synth::T0 + 30.0).unwrap();
    l.out.as_mut().unwrap().parts.get_mut("held").unwrap()[1] += 1e-5;
    let rep = check(&r, synth::SEED, Tolerance::default());
    assert_eq!(rep.det_failures.len(), 1);
    assert_eq!(rep.det_failures[0].key, "parts.held");
    // 1.5× the runway and engine noise: the windows fail even with the loose cross-RNG tolerance
    let mut r = load("c172-idle-taxi-takeoff.jsonl");
    for l in &mut r.lines {
        if let Some(o) = l.out.as_mut() {
            if let Some(e) = o.parts.get_mut("effects") {
                e[0] *= 1.5;
                e[1] *= 1.5;
            }
        }
    }
    let rep = check(&r, 2, Tolerance::independent_noise());
    let bad: Vec<_> = rep.failed_windows().filter(|w| w.key == "parts.effects").collect();
    let all = rep.windows.iter().filter(|w| w.key == "parts.effects" && w.recorded > 1e-3).count();
    assert!(!bad.is_empty() && bad.len() * 10 >= all * 8, "{} of {all}", bad.len());
    // a null where a force was is a deterministic failure
    let mut r = load("dcs-f16-spring-constant.jsonl");
    let l = r.lines.iter_mut().find(|l| l.k == Kind::Tick && l.t > synth::T0 + 5.0).unwrap();
    l.out.as_mut().unwrap().dcs = Some(None);
    assert!(!check(&r, synth::SEED, Tolerance::default()).det_failures.is_empty());
}

#[test]
fn split_flight_and_hold_lines_replay_like_the_mac_apps_two_loops() {
    // FlightSim at 100 Hz and the input loop at 120 Hz, interleaved by time, as the Swift recorder writes them
    let src = synth::fa18_high_g_pull();
    let mut rec = Recording { header: src.header.clone(), lines: vec![] };
    rec.header.name = "fa18-split".into();
    let (mut tf, mut th) = (0usize, 0usize);
    let t0 = src.lines[0].t;
    let mut first = true;
    while tf < src.lines.len() {
        let flight_t = t0 + tf as f64 / 100.0;
        let hold_t = t0 + th as f64 / 120.0;
        if flight_t <= hold_t {
            let mut l: Line = src.lines[tf].clone();
            l.k = Kind::Flight;
            l.dt = Some(0.01);
            if !first {
                l.stick = None; // the stick comes with the hold lines
            }
            first = false;
            rec.lines.push(l);
            tf += 1;
        } else {
            let mut l = Line::new(Kind::Hold, hold_t);
            let i = ((hold_t - t0) * 100.0).floor() as usize;
            l.stick = src.lines[i.min(src.lines.len() - 1)].stick;
            rec.lines.push(l);
            th += 1;
        }
    }
    record_outputs(&mut rec, 9);
    let steps = replay(&rec, 9);
    assert!(compare(&rec, &steps, Tolerance::exact()).passed());
    // the flight lines produced the force, the hold lines streamed it
    let streamed = steps.iter().filter(|s| s.k == Kind::Hold && s.out.stream.map(|v| v[1] != 0.0).unwrap_or(false)).count();
    assert!(streamed > 1000, "{streamed}");
    let flights = steps.iter().filter(|s| s.k == Kind::Flight && matches!(s.out.sim_force, Some(Some(_)))).count();
    assert!(flights > 1400);
}

#[test]
fn the_scenarios_do_what_they_say() {
    // C172: the trim hold before MSFS comes in, then live; runway and engine through the taxi
    let r = load("c172-idle-taxi-takeoff.jsonl");
    let steps = replay(&r, synth::SEED);
    let at = |t: f64| steps.iter().find(|s| s.t >= synth::T0 + t).unwrap();
    let f = |t: f64| at(t).feel.clone().unwrap();
    assert!(f(1.5).hold[1] > 0.0, "trim hold pushes toward (0, 0.15)");
    assert!(!f(1.5).status.live_now && f(3.0).status.live_now);
    assert_eq!(f(3.0).hold, [0.0, 0.0], "the trim hold is off while live");
    let fx: f64 = steps.iter().filter(|s| s.t > synth::T0 + 13.0 && s.t < synth::T0 + 21.0)
        .map(|s| s.feel.as_ref().unwrap().parts.effects[1].abs()).sum();
    assert!(fx > 10.0, "{fx}");
    assert!(f(44.0).status.rolled > 200.0, "{}", f(44.0).status.rolled);

    // AP turn: the stick is flown, then the pilot takes it
    let r = load("c172-ap-turn.jsonl");
    let steps = replay(&r, synth::SEED);
    let f = |t: f64| steps.iter().find(|s| s.t >= synth::T0 + t).unwrap().feel.clone().unwrap();
    assert!(f(8.0).status.ap_flying && f(8.0).parts.held[0] > 0.0);
    let took = steps.iter().find(|s| s.feel.as_ref().unwrap().notes.contains(&trim_feel::Note::TookControl)).unwrap();
    assert!(took.t > synth::T0 + 14.0 && took.t < synth::T0 + 17.0, "{}", took.t - synth::T0);
    assert!(f(16.0).status.ap_taken_over && !f(16.0).status.ap_flying);

    // F/A-18: 7.5 G loads the stick, the stall warning buffets, the afterburner roars
    let r = load("fa18-high-g-pull.jsonl");
    let steps = replay(&r, synth::SEED);
    let f = |t: f64| steps.iter().find(|s| s.t >= synth::T0 + t).unwrap().feel.clone().unwrap();
    assert!(f(1.0).parts.held[1] > -0.3 && f(8.0).parts.held[1] < -0.9, "{} {}", f(1.0).parts.held[1], f(8.0).parts.held[1]);
    assert!(f(9.0).status.buffet > 0.45, "{}", f(9.0).status.buffet);
    assert!(f(9.0).status.stall > 0.2, "the sim's stall warning lightens a fighter");

    // DCS: the relayed spring replaces Trim's, the constant pushes forward 3–6 s, quiet after 9.5 s
    let r = load("dcs-f16-spring-constant.jsonl");
    let steps: Vec<_> = replay(&r, synth::SEED).into_iter().filter(|s| s.k == Kind::Tick).collect();
    let f = |t: f64| steps.iter().find(|s| s.t >= synth::T0 + t).unwrap().feel.clone().unwrap();
    assert!(f(0.05).dcs.is_none() && f(2.0).dcs.is_some());
    assert_eq!(f(2.0).parts.held.arr(), [0.0, 0.0]);
    assert_eq!((f(2.0).status.dcs_running, f(5.0).status.dcs_running, f(7.0).status.dcs_running), (1, 2, 1));
    assert!(f(9.4).dcs.is_some() && f(9.6).dcs.is_none());
    assert!(f(9.7).parts.held[0] != 0.0, "Trim's own spring is back");
}

#[test]
fn each_effect_recording_carries_its_effect() {
    // the effect each recording pins (a deterministic part, compared exactly), and how big it gets
    for (name, part, least) in [("effect-shaker.jsonl", "shaker", 0.05), ("effect-brakes.jsonl", "wheels", 0.03),
                                ("effect-shimmy.jsonl", "wheels", 0.02), ("effect-prop-wash.jsonl", "controls", 0.03),
                                ("effect-transonic.jsonl", "aero", 0.02), ("effect-spoilers.jsonl", "aero", 0.01),
                                ("effect-touchdown-grass.jsonl", "jolt", 0.03), ("effect-rotor.jsonl", "rotor", 0.05),
                                ("effect-weapons.jsonl", "jolt", 0.08)] {
        let r = load(name);
        let peak = r.lines.iter().filter_map(|l| l.out.as_ref()?.parts.get(part)).map(|v| v[0].abs().max(v[1].abs())).fold(0.0, f64::max);
        assert!(peak >= least, "{name}: {part} peaks at {peak}");
        // a change to it is caught
        let mut r = load(name);
        let l = r.lines.iter_mut().filter(|l| l.out.as_ref().and_then(|o| o.parts.get(part)).is_some_and(|v| v[0] != 0.0 || v[1] != 0.0)).nth(5).unwrap();
        l.out.as_mut().unwrap().parts.get_mut(part).unwrap()[1] += 1e-5;
        let rep = check(&r, synth::SEED, Tolerance::default());
        assert_eq!(rep.det_failures.len(), 1, "{name}");
    }
}
