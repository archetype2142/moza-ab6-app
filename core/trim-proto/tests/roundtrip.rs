//! Decode → encode → decode round trips, and decoding checked value by value against what the Swift readers make
//! of the same packet.
//!
//! The packets in `samples/` are labelled at the top of each file: `real` = captured from the PC as sent,
//! `shaped` = written from the producers' code (remote-desk host/src/sim_win.rs, games_win.rs, ffb_win.rs,
//! host/dcs/TrimExport.lua, Trim's StickLink.swift) with only keys those producers send. Neither kind is ever sent
//! to Trim's live ports.

use trim_proto::*;

fn samples(name: &str) -> Vec<Vec<u8>> {
    let path = format!("{}/tests/samples/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    // one datagram per paragraph; lines starting with # are comments
    text.split("\n\n")
        .map(|p| p.lines().filter(|l| !l.starts_with('#')).collect::<Vec<_>>().join("\n"))
        .filter(|p| !p.trim().is_empty())
        .map(String::into_bytes)
        .collect()
}

/// Every message survives encode → decode unchanged, and encoding is stable.
fn round_trip(msgs: &[Message]) {
    for m in msgs {
        let bytes = encode(m);
        let back = decode_packet(&bytes);
        assert_eq!(back.len(), 1, "{} → {:?}", String::from_utf8_lossy(&bytes), back);
        assert_eq!(&back[0], m, "{}", String::from_utf8_lossy(&bytes));
        assert_eq!(encode(&back[0]), bytes);
    }
}

fn tel(d: &[u8]) -> Telemetry {
    telemetry(&decode_packet(d)[0]).clone()
}

fn telemetry(m: &Message) -> &Telemetry {
    match m {
        Message::Telemetry(t) => t,
        other => panic!("not telemetry: {other:?}"),
    }
}

#[test]
fn every_sample_round_trips() {
    for file in ["msfs.txt", "dcs.txt", "ffb.txt", "stick.txt"] {
        for d in samples(file) {
            let msgs = decode_packet(&d);
            assert!(!msgs.is_empty(), "{file}: nothing decoded from {}", String::from_utf8_lossy(&d));
            round_trip(&msgs);
        }
    }
}

#[test]
fn msfs_flight_packet() {
    let d = &samples("msfs.txt")[0];
    let msgs = decode_packet(d);
    assert_eq!(msgs.len(), 1);
    let t = telemetry(&msgs[0]);
    assert_eq!(t.session, Some(1797720000));
    assert_eq!(t.seq, 4123);
    let s = &t.sim;
    assert_eq!(s.source, Source::Msfs);
    assert_eq!(s.ias, 104.2);
    assert_eq!(s.g, 1.08);
    assert_eq!(s.pitch, -4.1, "MSFS: negative is nose up, kept as sent");
    assert_eq!(s.bank, -12.5, "MSFS: positive is left wing down, kept as sent");
    assert_eq!(s.heading, 271.0);
    assert_eq!(s.vs, 520.0);
    assert_eq!((s.ax, s.ay, s.az), (0.4, 1.9, 2.6));
    assert!(!s.on_ground && s.gear_down && !s.stall_warning && !s.overspeed);
    assert_eq!(s.gear_pct, 1.0);
    assert_eq!(s.stall_aoa, 15.2);
    assert_eq!(s.flap_index, 1);
    assert_eq!(s.flap_positions, 4);
    assert!(s.autopilot && s.ap_heading && !s.ap_altitude);
    assert_eq!(s.ap_heading_bug, 270.0);
    assert!(s.light_beacon && s.light_nav && !s.light_strobe);
    assert_eq!(s.lat, Some(52.16571));
    assert_eq!(s.xpdr, Some(7000));
    assert_eq!(s.com1, Some(118.5));
    assert_eq!(s.wp_next, "EPWA", "trimmed like Swift");
    assert_eq!(s.title, "Cessna Skyhawk G1000 Asobo");
    assert_eq!(s.battery, Some(true));
    assert_eq!(s.mag_left, Some(true));
    assert_eq!(s.starter, Some(false));
    assert_eq!(s.engine_type, Some(0));
    assert_eq!(s.joy, "vjoy 1");
    assert_eq!(s.flying, Some(true));
    assert!(!s.menu);
    assert_eq!(s.engines.len(), 1);
    assert_eq!(s.engines[0].rpm, Some(2310.0));
    assert_eq!(s.engines[0].throttle, Some(0.78));
    let route = s.route.as_ref().expect("route");
    assert_eq!(route.len(), 3);
    assert!(route[0].is_airport());
    assert!(route[1].is_pattern());
    assert_eq!(route[2].alt_ft, None);
    assert_eq!(s.route_version, Some(3));
    let plan = s.plan.as_ref().expect("plan");
    assert_eq!(plan.kind, "VFR");
    assert_eq!(plan.cruise_ft, Some(3500.0));
}

#[test]
fn menus_and_paused() {
    let all = samples("msfs.txt");
    let s = &tel(&all[1]).sim;
    assert!(s.menu, "flying false is the menus");
    assert_eq!(s.flying, Some(false));
    // all three accelerations exactly 0 with |g| < 0.3, and ax present: paused
    let s = &tel(&all[2]).sim;
    assert!(s.menu);
    assert_eq!(s.flying, None);
}

#[test]
fn status_games_and_efb() {
    let all = samples("msfs.txt");
    let msgs = decode_packet(&all[3]);
    assert_eq!(
        msgs,
        vec![Message::HostStatus(HostStatus {
            text: "MSFS isn't running".into(),
            joy: Some("vjoy 1".into())
        })]
    );

    let msgs = decode_packet(&all[4]);
    let Message::Games(g) = &msgs[0] else { panic!("{msgs:?}") };
    assert_eq!(g.session, Some(1797720000));
    assert_eq!(g.games.len(), 2);
    assert_eq!(g.games[0].id, "msfs2024");
    assert!(g.games[0].installed && g.games[0].running && !g.games[0].starting);
    assert_eq!(g.games[0].via, "Steam");
    assert_eq!(g.games[1].via, "", "a null via reads as empty, like PCGame");

    // efb + near + apt + sim in one object: EFBState's messages first, then the telemetry
    let msgs = decode_packet(&all[5]);
    assert_eq!(msgs.len(), 4, "{msgs:?}");
    let Message::Efb(e) = &msgs[0] else { panic!() };
    let tanks = e.tanks();
    assert_eq!(tanks.len(), 2);
    assert_eq!(tanks[0], ("tank_lm".to_string(), "Left main", 24.5, 26.0));
    let st = e.stations();
    assert_eq!(st.len(), 2);
    assert_eq!(st[0], (1, "Pilot".to_string(), 170.0));
    assert_eq!(st[1].1, "Station 2", "an empty name gets a number");
    assert_eq!(e.get("oat"), Some(8.5));
    let Message::Nearby(n) = &msgs[1] else { panic!() };
    assert_eq!(n.len(), 2, "the entry with an empty id is dropped");
    assert_eq!(n[0].dist_nm, 3.4);
    let Message::Airport(a) = &msgs[2] else { panic!() };
    assert_eq!(a.icao, "EPWA");
    assert_eq!(a.runways.len(), 1);
    assert_eq!((a.runways[0].p_num, a.runways[0].p_des, a.runways[0].s_num), (11, 0, 29));
    assert_eq!(a.frequencies[0].hz, 118300000);
    assert!(matches!(msgs[3], Message::Telemetry(_)));
}

#[test]
fn dcs_packets() {
    let all = samples("dcs.txt");
    // Export.lua → Trim for Windows / the agent: src at the top level
    let s = &tel(&all[0]).sim;
    assert_eq!(s.source, Source::Dcs);
    assert!(s.is_dcs());
    assert_eq!(s.title, "Su-25T");
    assert_eq!(s.aoa, 5.1);
    assert_eq!(s.rpm, 0.0, "DCS sends no rpm: 0, like Swift");
    assert_eq!(s.stall_aoa, 0.0);
    assert!(!s.autopilot);
    assert_eq!(s.flying, Some(true));
    // the agent's 47615 form: n, s and src (sorted keys)
    let t = tel(&all[1]);
    assert_eq!(t.sim.source, Source::Dcs);
    assert_eq!(t.seq, 88);
    // paused / no aircraft
    let s = &tel(&all[2]).sim;
    assert!(s.menu && s.is_dcs());
    assert_eq!(s.g, 1.0, "a missing g is 1");
}

#[test]
fn ffb_lines() {
    let all = samples("ffb.txt");
    // one datagram, several lines; the relay's extra "type" and "raw" keys are ignored, like DCSForce.swift
    let ops: Vec<FfbOp> = decode_packet(&all[0])
        .into_iter()
        .map(|m| match m {
            Message::Ffb(op) => op,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        ops,
        vec![
            FfbOp::Device(DeviceCmd::Reset),
            FfbOp::Device(DeviceCmd::StopAll),
            FfbOp::Gain(255.0),
            FfbOp::New { id: 1, kind: Some(EffectKind::Spring) },
            FfbOp::Effect { id: 1, dur: -1.0, gain: Some(255.0), dir: 8999.0, axes: 3, delay: 0.0 },
            FfbOp::Condition {
                id: 1,
                axis: 1,
                cp: -2500.0,
                pos: 6000.0,
                neg: 6000.0,
                psat: Some(10000.0),
                nsat: Some(10000.0),
                dead: 0.0
            },
            FfbOp::New { id: 3, kind: Some(EffectKind::Square) },
            FfbOp::Periodic { id: 3, mag: 2383.0, offset: 0.0, phase: 0.0, period: 83.0 },
            FfbOp::Envelope { id: 3, attack: 10000.0, attack_ms: 0.0, fade: 10000.0, fade_ms: 0.0 },
            FfbOp::Start { id: 3, loops: Some(1), solo: false },
            FfbOp::Start { id: 3, loops: Some(1), solo: true },
            FfbOp::Stop { id: 3 },
            FfbOp::Constant { id: 2, mag: 10000.0 },
            FfbOp::Ramp { id: 4, start: 0.0, end: 5000.0 },
            FfbOp::Free { id: 3 },
            FfbOp::Heartbeat,
        ]
    );
    // the contract's own examples (docs/dcs-contract.md §2), where defaults matter
    let ops = decode_packet(&all[1]);
    assert_eq!(ops[0], Message::Ffb(FfbOp::Effect { id: 3, dur: -1.0, gain: None, dir: 9000.0, axes: 3, delay: 0.0 }));
    assert_eq!(
        ops[1],
        Message::Ffb(FfbOp::Condition {
            id: 3,
            axis: 0,
            cp: 0.0,
            pos: 6000.0,
            neg: 6000.0,
            psat: None,
            nsat: None,
            dead: 0.0
        })
    );
    assert_eq!(ops[2], Message::Ffb(FfbOp::Start { id: 3, loops: None, solo: false }));
    assert_eq!(ops[3], Message::Ffb(FfbOp::Device(DeviceCmd::Disable)));
    assert_eq!(ops[4], Message::Ffb(FfbOp::New { id: 9, kind: None }), "an unknown type is still a sign of life");
    assert_eq!(ops[5], Message::Ffb(FfbOp::Unknown("later".into())));
    assert_eq!(ops.len(), 6, "a line without op is nothing, like DCSForce");
}

#[test]
fn stick_and_events_match_sticklink() {
    let all = samples("stick.txt");
    let msgs = decode_packet(&all[0]);
    assert_eq!(msgs, vec![Message::Stick(StickFrame::RELEASED)]);
    // keys sorted, as the remote-desk agent's serde_json writes them (StickLink.swift puts "t" first; every reader
    // parses JSON, so the order doesn't matter to them)
    assert_eq!(
        String::from_utf8(encode(&msgs[0])).unwrap(),
        r#"{"a":[32768,32768,32768,32768,32768,32768,0,0],"b":[0,0,0,0],"h":-1,"t":"j"}"#
    );
    let msgs = decode_packet(&all[1]);
    let Message::Stick(f) = msgs[0] else { panic!() };
    assert_eq!(f.axes[0], 40000);
    assert_eq!(f.buttons[0], 5);
    assert_eq!(f.hat, 2);
    let msgs = decode_packet(&all[2]);
    assert_eq!(msgs, vec![Message::Event(SimEvent { name: "AP_MASTER".into(), value: 0 })]);
    assert_eq!(String::from_utf8(encode(&msgs[0])).unwrap(), r#"{"e":"AP_MASTER","t":"se","v":0}"#);
}

#[test]
fn defaults_and_junk() {
    assert!(decode_packet(b"").is_empty());
    assert!(decode_packet(b"not json\n[1,2]\n\"x\"").is_empty());
    assert!(decode_packet(br#"{"t":"ffb"}"#).is_empty());
    let msgs = decode_packet(br#"{"sim":{}}"#);
    let t = telemetry(&msgs[0]);
    assert_eq!(t.sim, SimData::default());
    assert_eq!(t.sim.g, 1.0);
    assert_eq!((t.session, t.seq), (None, 0));
    // bools as numbers, numbers as bools, strings where numbers belong
    let msgs = decode_packet(br#"{"sim":{"gnd":1,"gear":0.4,"ap":true,"ias":"fast","flying":1,"xpdr":1200.7}}"#);
    let s = &telemetry(&msgs[0]).sim;
    assert!(s.on_ground && !s.gear_down && s.autopilot);
    assert_eq!(s.ias, 0.0);
    assert_eq!(s.flying, Some(true));
    assert_eq!(s.xpdr, Some(1200));
    // eng must be all objects, as Swift's `as? [[String: Any]]`
    let msgs = decode_packet(br#"{"sim":{"eng":[{"rpm":1},2]}}"#);
    assert!(telemetry(&msgs[0]).sim.engines.is_empty());
    // n_eng caps the list, at most 4
    let msgs = decode_packet(br#"{"sim":{"n_eng":1,"eng":[{"rpm":1},{"rpm":2}]}}"#);
    assert_eq!(telemetry(&msgs[0]).sim.engines.len(), 1);
}

#[test]
fn simdata_serde_is_the_wire_object() {
    let all = samples("msfs.txt");
    let s = tel(&all[0]).sim;
    let json = serde_json::to_string(&s).unwrap();
    let back: SimData = serde_json::from_str(&json).unwrap();
    assert_eq!(back, s);
    let mut d = s.clone();
    d.source = Source::Dcs;
    let back: SimData = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    assert_eq!(back, d);
}

/// Real lines from the PC's agent.log (DCS, Su-25T, 2026-12-20).
#[test]
fn real_dcs_ffb_lines() {
    let ops: Vec<FfbOp> = samples("real-dcs-ffb.txt")
        .iter()
        .flat_map(|d| d.split(|&b| b == b'\n').map(decode_packet).collect::<Vec<_>>())
        .map(|msgs| {
            assert_eq!(msgs.len(), 1, "each real line is one message");
            match msgs.into_iter().next().unwrap() {
                Message::Ffb(op) => op,
                other => panic!("{other:?}"),
            }
        })
        .collect();
    assert_eq!(ops.len(), 16);
    round_trip(&ops.iter().cloned().map(Message::Ffb).collect::<Vec<_>>());
    assert_eq!(ops[0], FfbOp::Device(DeviceCmd::Reset));
    assert_eq!(ops[3], FfbOp::New { id: 1, kind: Some(EffectKind::Spring) });
    assert_eq!(ops[5], FfbOp::Effect { id: 1, dur: -1.0, gain: Some(255.0), dir: 8999.0, axes: 3, delay: 0.0 });
    assert_eq!(
        ops[11],
        FfbOp::Condition {
            id: 1,
            axis: 1,
            cp: -2500.0,
            pos: 9900.0,
            neg: 9900.0,
            psat: Some(10000.0),
            nsat: Some(10000.0),
            dead: 0.0
        }
    );
    assert_eq!(ops[13], FfbOp::Periodic { id: 3, mag: 2383.0, offset: 0.0, phase: 0.0, period: 83.0 });
    assert_eq!(ops[14], FfbOp::Effect { id: 3, dur: -1.0, gain: Some(127.0), dir: 15820.0, axes: 3, delay: 0.0 });
    assert_eq!(ops[15], FfbOp::Stop { id: 3 });
    // lines with nothing trim-proto drops re-encode byte for byte (sorted keys, integers as integers); the
    // relay's "type" (every per-effect line), "raw" (effect) and "loops" on stop are not kept yet
    let lines: Vec<String> = samples("real-dcs-ffb.txt")
        .iter()
        .flat_map(|d| String::from_utf8(d.clone()).unwrap().lines().map(str::to_string).collect::<Vec<_>>())
        .collect();
    let same: Vec<&String> =
        lines.iter().filter(|l| encode(&decode_packet(l.as_bytes())[0]).as_slice() == l.as_bytes()).collect();
    assert_eq!(same.len(), 6, "{same:?}"); // reset, stopall, gain and the three "new" lines
}

/// The real sim object TrimExport.lua sent (agent.log), as the agent forwards it with "src":"dcs".
#[test]
fn real_dcs_sim_object() {
    let text = std::fs::read_to_string(format!("{}/tests/samples/real-dcs-sim.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let obj = text.lines().find(|l| l.starts_with('{')).unwrap();
    let packet = format!(r#"{{"n":1,"s":42,"sim":{obj},"src":"dcs"}}"#);
    let msgs = decode_packet(packet.as_bytes());
    round_trip(&msgs);
    let s = &telemetry(&msgs[0]).sim;
    assert!(s.is_dcs());
    assert_eq!(s.title, "Su-25T");
    assert_eq!(s.ias, 257.0165);
    assert_eq!(s.pitch, -6.6059);
    assert_eq!(s.g, 0.9932);
    assert_eq!((s.ax, s.ay, s.az), (0.0, -0.2197, 3.7538));
    assert_eq!(s.hdg_true, Some(336.9519));
    assert_eq!(s.lat, Some(42.115998));
    assert!(!s.on_ground && !s.gear_down && !s.menu);
    assert_eq!(s.flying, Some(true));
    assert_eq!(s.n1, 88.4683);
}
