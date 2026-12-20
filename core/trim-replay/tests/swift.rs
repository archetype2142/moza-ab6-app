//! The Mac app's recording format (Sources/Model+Record.swift), on SYNTHETIC recordings written in that format by
//! `swift::emit_synthetic` (as if Swift had computed exactly what trim-feel does). Real recordings land in
//! ~/Library/Logs/Trim/recordings once the user records a flight: `cargo run -p trim-replay -- check <file>`.

use trim_replay::format::{Kind, Line, Recording};
use trim_replay::swift::{check_swift, emit_synthetic, read_swift, SwiftLine, SwiftTolerance};
use trim_replay::synth;

fn swift(rec: &Recording, seed: u64, from: f64) -> trim_replay::SwiftRecording {
    read_swift(&emit_synthetic(rec, seed, from)).unwrap()
}

#[test]
fn same_engine_same_seed_passes_everything() {
    for (name, rec) in synth::all() {
        let s = swift(&rec, 5, 0.0);
        let rep = check_swift(&s, 5, SwiftTolerance::default());
        assert!(rep.passed(), "{name}\n{}", rep.summary());
        let ticks = rec.lines.iter().filter(|l| l.k == Kind::Tick).count();
        assert!(rep.compared * 10 >= ticks * 9, "{name}: {} of {ticks}", rep.compared);
        assert_eq!(rep.presence_mismatch, 0, "{name}");
        assert!(rep.mixer_max.values().all(|e| *e < 1e-12), "{name}\n{}", rep.summary());
        assert!(rep.slow_worst < 0.05, "{name}\n{}", rep.summary()); // only the first tick's dt differs
    }
}

#[test]
fn another_seed_keeps_the_mixer_exact_and_the_flight_within_its_statistics() {
    for (name, rec) in synth::all() {
        let s = swift(&rec, 5, 0.0);
        for seed in [6, 7] {
            let rep = check_swift(&s, seed, SwiftTolerance::default());
            assert!(rep.mixer_passed() && rep.dcs_passed(), "{name} seed {seed}\n{}", rep.summary());
            assert!(rep.flight_passed(), "{name} seed {seed}\n{}", rep.summary());
        }
    }
}

#[test]
fn the_dcs_synthesis_is_checked_against_the_recorded_force() {
    let s = swift(&synth::dcs_spring_constant(), 5, 0.0);
    let rep = check_swift(&s, 5, SwiftTolerance::default());
    assert!(rep.dcs_from_reset && rep.dcs_compared > 800, "{}", rep.summary());
    // break one recorded DCS force: the synthesis check fails, the mixer still matches (it mixes the recorded one)
    let mut s2 = s.clone();
    for l in &mut s2.lines {
        if let SwiftLine::Tick(k) = l {
            if k.t > synth::T0 + 5.0 && k.dcs.is_some() {
                k.dcs = Some([k.dcs.unwrap()[0] + 0.01, k.dcs.unwrap()[1]]);
                k.out[0] += 0.01 * k.env;
                break;
            }
        }
    }
    let rep = check_swift(&s2, 5, SwiftTolerance::default());
    assert_eq!(rep.dcs_failed, 1, "{}", rep.summary());
    assert!(rep.mixer_passed(), "{}", rep.summary());
}

#[test]
fn a_recording_started_mid_flight_still_replays_the_mixer_exactly() {
    // switched on during the C172's takeoff roll
    let s = swift(&synth::c172_idle_taxi_takeoff(), 5, 30.0);
    let rep = check_swift(&s, 9, SwiftTolerance::default());
    assert!(rep.mixer_passed(), "{}", rep.summary());
    assert!(rep.flight_passed(), "{}", rep.summary());

    // a trimmed stick with no sim: the hold's integral has built up before the recording starts
    let mut rec = Recording::default();
    for n in 0..1000 {
        let t = synth::T0 + n as f64 * 0.01;
        let mut l = Line::new(Kind::Tick, t);
        if n == 0 {
            l.trim = Some([0.3, -0.2]);
            l.force_on = Some(true);
            l.connected = Some(true);
        }
        if n == 400 {
            l.trim = Some([-0.1, 0.25]); // the trim point moves during the recording
        }
        let lag = (n as f64 * 0.01 * 1.7).sin() * 0.05;
        l.stick = Some([0.2 * (1.0 - (-(n as f64) * 0.004).exp()) + lag, -0.1 + lag * 0.5]);
        rec.lines.push(l);
    }
    let s = swift(&rec, 5, 3.0);
    let ticks: Vec<_> = s.ticks().collect();
    assert!(ticks[0].hold[0].abs() > 0.01, "the hold is working when the recording starts");
    let rep = check_swift(&s, 1, SwiftTolerance::default());
    assert!(rep.mixer_passed(), "{}", rep.summary());
    assert!(rep.compared > 600);
}

#[test]
fn the_comparison_catches_a_different_mixer_or_flight_force() {
    let base = swift(&synth::fa18_high_g_pull(), 5, 0.0);
    // the hold one step off
    let mut s = base.clone();
    for l in &mut s.lines {
        if let SwiftLine::Tick(k) = l {
            if k.t > synth::T0 + 6.0 {
                k.env -= 1e-4;
                break;
            }
        }
    }
    assert_eq!(check_swift(&s, 5, SwiftTolerance::default()).mixer_failed, 1);
    // FlightSim pulling 20% harder than trim-feel: the slow check fails (the mixer mixes the recorded force)
    let mut s = base.clone();
    for l in &mut s.lines {
        if let SwiftLine::Tick(k) = l {
            if let Some(v) = k.sim.as_mut() {
                v[1] *= 1.2;
            }
            k.out = [0.0, 0.0]; // not checked here
        }
    }
    let rep = check_swift(&s, 5, SwiftTolerance::default());
    assert!(!rep.slow_failures.is_empty(), "{}", rep.summary());
}
