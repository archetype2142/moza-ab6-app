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

fn ffb(op: FfbOp) -> Message {
    Message::Ffb(op.into())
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
            joy: Some("vjoy 1".into()),
            extra: Extra::default(),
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
            Message::Ffb(l) => l.op,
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
    assert_eq!(ops[0], ffb(FfbOp::Effect { id: 3, dur: -1.0, gain: None, dir: 9000.0, axes: 3, delay: 0.0 }));
    assert_eq!(
        ops[1],
        ffb(FfbOp::Condition {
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
    assert_eq!(ops[2], ffb(FfbOp::Start { id: 3, loops: None, solo: false }));
    assert_eq!(ops[3], ffb(FfbOp::Device(DeviceCmd::Disable)));
    assert_eq!(ops[4], ffb(FfbOp::New { id: 9, kind: None }), "an unknown type is still a sign of life");
    assert_eq!(ops[5], ffb(FfbOp::Unknown("later".into())));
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
    assert_eq!(msgs, vec![Message::Event(SimEvent::new("AP_MASTER", 0))]);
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
                Message::Ffb(l) => l.op,
                other => panic!("{other:?}"),
            }
        })
        .collect();
    assert_eq!(ops.len(), 16);
    round_trip(&ops.iter().cloned().map(ffb).collect::<Vec<_>>());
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
    // the relay's own keys survive: "type" on every line, "raw" on effect, "loops" on stop
    let lines = real_lines("real-dcs-ffb.txt");
    let Message::Ffb(l) = &decode_packet(lines[5].as_bytes())[0] else { panic!() };
    assert_eq!(l.effect_type(), Some(EffectKind::Spring));
    assert_eq!(l.extra["raw"]["d1"], 8191);
}

fn real_lines(file: &str) -> Vec<String> {
    samples(file)
        .iter()
        .flat_map(|d| String::from_utf8(d.clone()).unwrap().lines().map(str::to_string).collect::<Vec<_>>())
        .collect()
}

/// The 17 real agent lines (16 FFB lines, and the sim object in the agent's 47615 envelope) re-encode byte for byte,
/// one by one and as a whole datagram.
#[test]
fn real_agent_lines_are_byte_identical() {
    let mut lines = real_lines("real-dcs-ffb.txt");
    let text = std::fs::read_to_string(format!("{}/tests/samples/real-dcs-sim.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let obj = text.lines().find(|l| l.starts_with('{')).unwrap();
    // the agent's envelope: "joy" added to the sim object, then {"n","s","sim","src"}, keys sorted at every level
    let mut sim: serde_json::Map<String, serde_json::Value> = serde_json::from_str(obj).unwrap();
    sim.insert("joy".into(), "vjoy 1".into());
    let packet = serde_json::json!({"n": 1, "s": 1797730007i64, "sim": sim, "src": "dcs"}).to_string();
    lines.push(packet);
    assert_eq!(lines.len(), 17);
    for l in &lines {
        let msgs = decode_packet(l.as_bytes());
        assert_eq!(msgs.len(), 1, "{l}");
        assert_eq!(String::from_utf8(encode(&msgs[0])).unwrap(), *l);
        assert_eq!(String::from_utf8(encode_packet(&msgs)).unwrap(), *l);
    }
    let all = lines.join("\n");
    assert_eq!(String::from_utf8(encode_packet(&decode_packet(all.as_bytes()))).unwrap(), all);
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

/// A changed message: the change is written, keys trim-proto doesn't model and the received form of unchanged
/// values are kept.
#[test]
fn changes_keep_unknown_keys_and_received_forms() {
    let line = r#"{"n":5,"s":9,"sim":{"category":"Airplane","gnd":false,"ias":100.0,"vs":0},"src":"dcs","x":1}"#;
    let mut msgs = decode_packet(line.as_bytes());
    assert_eq!(String::from_utf8(encode(&msgs[0])).unwrap(), line);
    let Message::Telemetry(t) = &mut msgs[0] else { panic!() };
    t.sim.ias = 120.5;
    t.seq = 6;
    assert_eq!(
        String::from_utf8(encode(&msgs[0])).unwrap(),
        r#"{"n":6,"s":9,"sim":{"category":"Airplane","gnd":false,"ias":120.5,"vs":0},"src":"dcs","x":1}"#
    );

    let line = r#"{"id":3,"mag":2383,"offset":0,"op":"periodic","period":83,"phase":0,"t":"ffb","type":"square"}"#;
    let mut msgs = decode_packet(line.as_bytes());
    let Message::Ffb(l) = &mut msgs[0] else { panic!() };
    if let FfbOp::Periodic { mag, .. } = &mut l.op {
        *mag = 500.0;
    }
    assert_eq!(
        String::from_utf8(encode(&msgs[0])).unwrap(),
        r#"{"id":3,"mag":500,"offset":0,"op":"periodic","period":83,"phase":0,"t":"ffb","type":"square"}"#
    );

    // built from scratch: typed fields only, f64 as serde_json writes it (as the agent's sim_win.rs does)
    let t = Telemetry { session: Some(2), seq: 1, sim: SimData { ias: 90.0, ..Default::default() }, ..Default::default() };
    assert_eq!(String::from_utf8(encode(&Message::Telemetry(t))).unwrap(), r#"{"n":1,"s":2,"sim":{"ias":90.0}}"#);
}

/// One 47615 object carrying sim, efb, near and apt (sorted, as the agent sends it) comes back as the same bytes.
#[test]
fn combined_object_round_trips() {
    let line = r#"{"apt":{"elev":361.0,"freqs":[{"hz":118300000,"name":"TWR","type":6}],"icao":"EPWA","lat":52.1657,"lon":20.9671,"name":"Chopin","runways":[{"elev":361.0,"hdg":113.2,"lat":52.17,"len_ft":12106.0,"lon":20.95,"p_des":0,"p_num":11,"s_des":0,"s_num":29,"surface":0,"wid_ft":197.0}]},"efb":{"oat":8.5,"pl_names":["Pilot",""],"tank_lm":24.5,"tankcap_lm":26.0},"n":7,"near":[{"brg":12.0,"dist":3.4,"elev":341.0,"id":"EPMO","lat":52.45111,"lon":20.65167}],"s":1797720000,"sim":{"flying":1.0,"gnd":1.0,"ias":0.0}}"#;
    let msgs = decode_packet(line.as_bytes());
    assert_eq!(msgs.len(), 4);
    assert_eq!(String::from_utf8(encode_packet(&msgs)).unwrap(), line);
}

#[test]
fn feel_extras_brakes_rates_nose() {
    // shaped like trim-sims' msfs.rs output: bools as 0/1 numbers, values rounded to 1e-3
    let line = br#"{"n":7,"s":42,"sim":{"ax":0.1,"ay":-0.2,"az":3.5,"brake_l":0.75,"brake_r":0.0,"g":1.02,"ias":64.0,"nose_gnd":1.0,"rot_x":-2.5,"rot_y":0.125,"rot_z":10.0}}"#;
    let t = tel(line);
    assert_eq!(t.sim.brake_left, Some(0.75));
    assert_eq!(t.sim.brake_right, Some(0.0));
    assert_eq!(t.sim.rot_x, Some(-2.5));
    assert_eq!(t.sim.rot_y, Some(0.125));
    assert_eq!(t.sim.rot_z, Some(10.0));
    assert_eq!(t.sim.nose_on_ground, Some(true));
    let m = Message::Telemetry(t.clone());
    assert_eq!(encode(&m), line.to_vec());
    // nose lifted: 0 → Some(false), not None
    let up = tel(br#"{"n":8,"s":42,"sim":{"nose_gnd":0.0}}"#);
    assert_eq!(up.sim.nose_on_ground, Some(false));
    // absent → None (the PC agent doesn't send them yet)
    let none = tel(br#"{"n":9,"s":42,"sim":{"ias":64.0}}"#);
    assert_eq!((none.sim.brake_left, none.sim.rot_x, none.sim.nose_on_ground), (None, None, None));
    // built from scratch, they round-trip too
    let mut fresh = Telemetry { seq: 1, ..Default::default() };
    fresh.sim.brake_left = Some(0.5);
    fresh.sim.rot_z = Some(-3.25);
    fresh.sim.nose_on_ground = Some(false);
    round_trip(&[Message::Telemetry(fresh)]);
}

#[test]
fn moza_extras_and_state() {
    // shaped like trim-sims' msfs.rs output after the MOZA-comparison additions
    let line = br#"{"n":3,"s":42,"sim":{"ail_l_deg":-2.5,"ail_r_deg":2.25,"canopy":0.0,"comp0":0.31,"comp1":0.42,"comp2":0.4,"elev_deg":-4.0,"flying":true,"is_ac":1.0,"mach":0.182,"menu":false,"mmo":0.0,"pause":0,"prop_rpm":2350.0,"prop_thr":512.5,"q":44.1,"rho":1.225,"rotor_rpm":0.0,"rtc":0.0,"rw_x":-1.5,"rw_y":2.0,"rw_z":-201.3,"spoil_h":0.0,"spoil_l":0.0,"spoil_r":0.0,"state":"flying"}}"#;
    let t = tel(line);
    let s = &t.sim;
    assert_eq!((s.dyn_pressure, s.density, s.mach, s.mmo), (Some(44.1), Some(1.225), Some(0.182), Some(0.0)));
    assert_eq!((s.rel_wind_x, s.rel_wind_y, s.rel_wind_z), (Some(-1.5), Some(2.0), Some(-201.3)));
    assert_eq!((s.elevator_deg, s.aileron_left_deg, s.aileron_right_deg), (Some(-4.0), Some(-2.5), Some(2.25)));
    assert_eq!((s.spoiler_handle, s.spoiler_left, s.spoiler_right), (Some(0.0), Some(0.0), Some(0.0)));
    assert_eq!((s.prop_thrust, s.prop_rpm), (Some(512.5), Some(2350.0)));
    assert_eq!((s.contact_compress_0, s.contact_compress_1, s.contact_compress_2), (Some(0.31), Some(0.42), Some(0.4)));
    assert_eq!((s.canopy, s.rotor_rpm), (Some(0.0), Some(0.0)));
    assert_eq!(s.state, Some(SimState::Flying));
    assert!(!s.menu);
    // the raw helpers (rtc, is_ac, pause) aren't modelled but survive
    assert_eq!(encode(&Message::Telemetry(t.clone())), line.to_vec());

    // every state but flying means menu, even when the packet's own "menu" says false
    for st in ["paused", "menu", "cinematic", "crashed"] {
        let d = format!(r#"{{"n":4,"s":42,"sim":{{"ax":1.0,"g":1.0,"menu":false,"state":"{st}"}}}}"#);
        let t = tel(d.as_bytes());
        assert_eq!(t.sim.state.map(SimState::name), Some(st));
        assert!(t.sim.menu, "{st}");
        assert_eq!(encode(&Message::Telemetry(t)), d.into_bytes());
    }
    // unknown or absent: None, and menu as before (an unknown name is kept on the wire)
    let odd = tel(br#"{"n":5,"s":42,"sim":{"ax":1.0,"state":"warp"}}"#);
    assert_eq!((odd.sim.state, odd.sim.menu), (None, false));
    assert_eq!(encode(&Message::Telemetry(odd)), br#"{"n":5,"s":42,"sim":{"ax":1.0,"state":"warp"}}"#.to_vec());
    assert_eq!(tel(br#"{"n":6,"s":42,"sim":{"ax":1.0}}"#).sim.state, None);
    // built from scratch
    let mut fresh = Telemetry { seq: 1, ..Default::default() };
    fresh.sim.state = Some(SimState::Paused);
    fresh.sim.menu = true;
    fresh.sim.dyn_pressure = Some(12.5);
    fresh.sim.contact_compress_2 = Some(0.0);
    fresh.sim.rotor_rpm = Some(395.5);
    round_trip(&[Message::Telemetry(fresh)]);
}

#[test]
fn dcs_extras() {
    // shaped like remote-desk 71cc741's TrimExport.lua → agent output
    let line = br#"{"n":11,"s":7,"sim":{"bank":-3.0,"beta":0.42,"canopy":0.0,"chaff":60,"eng":[{"n1":71.5},{"n1":70.9}],"flares":30,"gun_rounds":250,"mach":0.61,"pitch":-2.0,"rot_x":-0.5,"rot_y":1.25,"rot_z":3.0,"spdbrk":0.25,"stores":6},"src":"dcs"}"#;
    let t = tel(line);
    let s = &t.sim;
    assert!(s.is_dcs());
    assert_eq!((s.beta, s.speedbrake, s.canopy, s.mach), (Some(0.42), Some(0.25), Some(0.0), Some(0.61)));
    assert_eq!((s.gun_rounds, s.stores, s.chaff, s.flares), (Some(250), Some(6), Some(60), Some(30)));
    assert_eq!((s.rot_x, s.rot_y, s.rot_z), (Some(-0.5), Some(1.25), Some(3.0)));
    assert_eq!(s.engines.iter().map(|e| e.n1).collect::<Vec<_>>(), vec![Some(71.5), Some(70.9)]);
    assert_eq!(encode(&Message::Telemetry(t.clone())), line.to_vec());
    // every key may be missing
    let bare = tel(br#"{"n":12,"s":7,"sim":{"ias":300.0},"src":"dcs"}"#);
    assert_eq!((bare.sim.beta, bare.sim.gun_rounds, bare.sim.flares), (None, None, None));
    // built from scratch: counts go out as integers
    let mut fresh = Telemetry { seq: 1, ..Default::default() };
    fresh.sim.source = Source::Dcs;
    fresh.sim.gun_rounds = Some(0);
    fresh.sim.beta = Some(-1.5);
    let bytes = encode(&Message::Telemetry(fresh.clone()));
    assert!(String::from_utf8_lossy(&bytes).contains(r#""gun_rounds":0"#), "{}", String::from_utf8_lossy(&bytes));
    round_trip(&[Message::Telemetry(fresh)]);
}

#[test]
fn addon_autopilot_hint() {
    let line = br#"{"n":1,"s":9,"sim":{"ap":1.0,"ap_moves_stick":false,"ap_src":"fbw","title":"FlyByWire A320neo (LEAP)"}}"#;
    let t = tel(line);
    assert!(t.sim.autopilot);
    assert_eq!(t.sim.ap_moves_stick, Some(false));
    assert_eq!(encode(&Message::Telemetry(t)), line.to_vec());
    assert_eq!(tel(br#"{"n":2,"s":9,"sim":{"ap":1.0}}"#).sim.ap_moves_stick, None);
    let mut fresh = Telemetry { seq: 1, ..Default::default() };
    fresh.sim.ap_moves_stick = Some(true);
    round_trip(&[Message::Telemetry(fresh)]);
}

#[test]
fn the_dcs_export_missing_flag_rides_along_as_an_extra() {
    let pkt = r#"{"sim":{"st":"DCS is running","joy":"vjoy 1","dcs_export_missing":true}}"#;
    let msgs = decode_packet(pkt.as_bytes());
    let [Message::HostStatus(h)] = &msgs[..] else { panic!("{msgs:?}") };
    assert_eq!(h.text, "DCS is running");
    assert_eq!(h.extra.0["sim"]["dcs_export_missing"], serde_json::Value::Bool(true));
    // and it goes back out as it came (key order aside)
    let v = |b: &[u8]| serde_json::from_slice::<serde_json::Value>(b).unwrap();
    assert_eq!(v(&encode_packet(&msgs)), v(pkt.as_bytes()));
    // absent otherwise
    let msgs = decode_packet(br#"{"sim":{"st":"DCS is running","joy":"vjoy 1"}}"#);
    let [Message::HostStatus(h)] = &msgs[..] else { panic!("{msgs:?}") };
    assert!(h.extra.0.get("sim").and_then(|s| s.get("dcs_export_missing")).is_none());
}
