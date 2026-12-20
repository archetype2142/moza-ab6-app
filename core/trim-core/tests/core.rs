//! The whole core on a fake base, with no link (never Trim's live ports) and settings in a temporary folder.

use std::sync::{Arc, Mutex};
use std::time::Duration;
use trim_core::device::FakeDevice;
use trim_core::*;

#[derive(Default)]
struct Rec(Mutex<Vec<String>>);

impl Host for Rec {
    fn key(&self, code: u16, mods: u8, down: bool) {
        self.0.lock().unwrap().push(format!("key {code} {mods} {down}"));
    }
    fn mouse(&self, action: MouseAction, down: bool) {
        self.0.lock().unwrap().push(format!("mouse {action:?} {down}"));
    }
}

fn temp(name: &str) -> String {
    let d = std::env::temp_dir().join(format!("trim-core-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.display().to_string()
}

fn config(dir: &str, mac: Option<&str>) -> CoreConfig {
    CoreConfig { data_dir: dir.into(), log_dir: format!("{dir}/logs"), fake_base: true, link: LinkKind::Off, mac_defaults_json: mac.map(String::from), windows_settings_json: None, handed_over: false }
}

fn wait() {
    std::thread::sleep(Duration::from_millis(200));
}

/// Shaped like the user's real UserDefaults (made-up values).
const MAC: &str = r#"{
  "trim.v1": "{\"feel\":{\"damper\":0,\"spring\":0,\"centerY\":-0.9,\"centerX\":0,\"friction\":0,\"strength\":0.79,\"inertia\":0},\"axisNames\":{\"5\":\"Twist\"},\"keyPressLights\":{\"3\":{\"mode\":\"toggle\",\"color\":{\"r\":1,\"g\":2,\"b\":3}}},\"profiles\":[{\"bindings\":{\"4\":{\"key\":{\"_0\":{\"keyCode\":5,\"modifiers\":1179648,\"label\":\"G\"}}},\"200\":{\"mouse\":{\"_0\":\"scrollUp\"}},\"7\":{\"macro\":{\"_0\":[{\"id\":\"A\",\"key\":{\"keyCode\":1,\"modifiers\":0,\"label\":\"S\"},\"holdMS\":40,\"gapMS\":80}]}}},\"id\":\"E-1\",\"name\":\"Everywhere\",\"apps\":[]},{\"bindings\":{},\"id\":\"P-2\",\"name\":\"MSFS\",\"apps\":[\"com.pcviewer\"],\"appNames\":[\"PC Viewer\"]}],\"knownButtons\":[1,2,3],\"inputMap\":{\"base3\":50,\"data.up\":11,\"gone.away\":9},\"rowsLinked\":false,\"simFeel\":{\"gWeight\":0.1},\"buttonNames\":{\"4\":\"REV button\"}}",
  "trim.aircraftFeel": "{\"c172\":{\"centring\":0.2}}",
  "trim.aircraft": "c172",
  "trim.feelSim": 1,
  "trim.reverseDial": 0,
  "trim.thumbAsHat": false,
  "trim.followSimTrim": false,
  "trim.followSimTrimRatio": 0.2,
  "trim.travelShrink": true,
  "trim.simAPButton": 3,
  "trim.travel": "{\"left\":0.8,\"right\":0.9,\"forward\":0.73,\"back\":1}",
  "trim.baseOriginal": {"overall": 70, "spring": 50},
  "twistDeadzone": "0.075"
}"#;

#[test]
fn imports_the_mac_settings_once() {
    let dir = temp("import");
    let core = Core::with_device(config(&dir, Some(MAC)), Arc::new(NoHost), Arc::new(FakeDevice::new()));
    let c = core.config();
    assert_eq!(c.profiles.len(), 2);
    let every = &c.profiles[0];
    assert_eq!(every.id, "E-1");
    // ⇧⌘ (CGEventFlags 0x120000) → Shift + Cmd
    assert_eq!(every.bindings[&4], Action::Key { combo: KeyCombo { code: 5, mods: 4 | 8, label: "G".into() } });
    assert_eq!(every.bindings[&200], Action::Mouse { action: MouseAction::ScrollUp });
    assert!(matches!(&every.bindings[&7], Action::Macro { steps } if steps.len() == 1 && steps[0].gap_ms == 80));
    assert_eq!(c.profiles[1].apps, vec!["com.pcviewer".to_string()]);
    assert_eq!(c.button_names[&4], "REV button");
    assert_eq!(c.axis_names[&5], "Twist");
    // the trim point is for one session
    assert_eq!(c.feel.center_y, 0.0);
    assert!((c.feel.strength - 0.79).abs() < 1e-9);
    // a key no longer on the drawing is dropped
    assert!(c.input_map.contains_key("base3") && !c.input_map.contains_key("gone.away"));
    assert_eq!(c.key_press_lights[&3].mode, PressMode::Toggle);
    assert!(!c.rows_linked);
    assert_eq!(c.aircraft, "c172");
    assert_eq!(c.sim_feel.centring, 0.2);
    assert!(c.aircraft_tuned);
    assert!(!c.reverse_dial);
    assert_eq!(c.sim_ap_button, Some(3));
    assert_eq!(c.travel.forward, 0.73);
    assert_eq!(c.twist_deadzone, 0.075);
    core.shutdown();

    // a second start reads settings.json, not the Mac's keys
    let core = Core::with_device(config(&dir, Some("{\"trim.aircraft\":\"fa18\"}")), Arc::new(NoHost), Arc::new(FakeDevice::new()));
    assert_eq!(core.config().aircraft, "c172");
    core.shutdown();
}

#[test]
fn buttons_fire_keys_and_mice_through_the_host() {
    let dir = temp("buttons");
    let host = Arc::new(Rec::default());
    let dev = Arc::new(FakeDevice::new());
    dev.set_state(StickState::default());
    let core = Core::with_device(config(&dir, Some(MAC)), host.clone(), dev.clone());
    wait();
    let mut s = StickState::default();
    s.buttons = 1 << 4;
    dev.set_state(s);
    wait();
    s.buttons = 0;
    s.hat = Some(0);
    dev.set_state(s);
    wait();
    let got = host.0.lock().unwrap().clone();
    assert_eq!(got, vec!["key 5 12 true", "key 5 12 false", "mouse ScrollUp true"]);
    let snap = core.snapshot();
    assert!(snap.last_press.contains_key(&4) && snap.last_press.contains_key(&200));
    assert!(snap.known_buttons.contains(&4));

    // bindings off: nothing
    core.command(Command::SetFlag { flag: Flag::BindingsOn, on: false });
    s.hat = None;
    s.buttons = 1 << 4;
    dev.set_state(s);
    wait();
    assert_eq!(host.0.lock().unwrap().len(), 3);
    core.shutdown();
}

#[test]
fn lights_and_the_gate_go_to_the_base() {
    let dir = temp("lights");
    let dev = Arc::new(FakeDevice::new());
    dev.set_state(StickState::default());
    let core = Core::with_device(config(&dir, Some(MAC)), Arc::new(NoHost), dev.clone());
    wait();
    assert!(core.snapshot().serial_ready);
    assert!(core.snapshot().lights_ready);
    // a colour-wheel drag: one write per LED for the last colour
    for r in 0..20u8 {
        core.command(Command::SetKeyColor { button: 1, color: Rgb { r, g: 0, b: 0 } });
    }
    wait();
    let w = dev.writes();
    let led: Vec<_> = w.iter().filter(|x| x.starts_with("led 1/")).collect();
    assert_eq!(led, vec!["led 1/7 19,0,0", "led 1/8 19,0,0"]);

    // base button 3 (HID 50) has a toggle press light: a press switches its colour
    let mut s = StickState::default();
    s.buttons = 1u128 << 50;
    dev.set_state(s);
    wait();
    assert_eq!(core.snapshot().key_toggled, vec![3]);
    assert!(dev.writes().iter().any(|x| x == "led 1/3 1,2,3"));

    core.command(Command::HaltForce);
    assert!(dev.writes().iter().any(|x| x == "set forceGate 1"));
    assert!(core.snapshot().force_halted);
    core.command(Command::ResumeForce);
    wait();
    assert!(!core.snapshot().force_halted);
    core.shutdown();
}

#[test]
fn aircraft_pick_tune_and_reset() {
    let dir = temp("aircraft");
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), Arc::new(FakeDevice::new()));
    core.command(Command::PickAircraft { id: "fa18".into() });
    let c = core.config();
    assert_eq!(c.aircraft, "fa18");
    assert!(c.aircraft_picked && !c.aircraft_tuned);
    let mut f = c.sim_feel.clone();
    f.centring = 0.1;
    core.command(Command::SetSimFeel { feel: f });
    assert!(core.config().aircraft_tuned);
    core.command(Command::ResetAircraftFeel);
    assert_eq!(core.config().sim_feel.centring, 0.6);
    assert_eq!(aircraft::matching("Cessna Skyhawk G1000", None).id, "c172");
    assert_eq!(aircraft::matching("Some Turboprop", Some(5)).id, "turboprop");
    assert_eq!(aircraft::matching("F-16C_50", None).id, "f16");
    core.shutdown();
}

#[test]
fn teach_and_profiles_follow_commands() {
    let dir = temp("teach");
    let dev = Arc::new(FakeDevice::new());
    dev.set_state(StickState::default());
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    wait();
    core.command(Command::StartTeaching);
    let mut s = StickState::default();
    s.buttons = 1 << 9;
    dev.set_state(s);
    wait();
    assert_eq!(core.config().input_map.get("trigger.1"), Some(&9));
    assert_eq!(core.snapshot().teach_index, Some(1));
    core.command(Command::StopTeaching);

    core.command(Command::FrontmostApp { id: "com.x".into(), name: "X".into() });
    core.command(Command::AddProfile { app_id: "com.x".into(), name: "X".into() });
    let c = core.config();
    assert_eq!(c.profiles.len(), 2);
    assert_eq!(core.snapshot().active_profile, c.profiles[1].id);
    core.command(Command::DeleteProfile { id: c.profiles[1].id.clone() });
    assert_eq!(core.snapshot().active_profile, c.profiles[0].id);
    core.shutdown();
}

#[test]
fn a_demo_drives_force_through_trim_feel() {
    let dir = temp("demo");
    let dev = Arc::new(FakeDevice::new());
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    wait();
    // as in the Swift app: Trim's effects start off; live sim data, DCS's relay, the travel finder or the pilot
    // switch them on
    assert!(!core.snapshot().force_on);
    core.command(Command::SetForce { on: true });
    // the Hands-off demo: Trim flies the stick toward a target well off centre
    let demo = DemoState {
        speed: 170.0, load: 3.0, aoa: 6.0, stall: 0.0, turb: 0.0, gust_x: 0.0, gust_y: 0.0, jolt_x: 0.0, jolt_y: 0.0,
        afterburner: false, guns_firing: false, ghost: true, ghost_target: Some(GhostTarget { x: 0.6, y: 0.0 }),
    };
    for _ in 0..40 {
        core.command(Command::DemoForce { demo: Some(demo.clone()) });
        std::thread::sleep(Duration::from_millis(10));
    }
    let s = core.snapshot();
    assert!(s.feel.ghost_on, "trim-feel took the demo's ghost pilot");
    let (push, _) = dev.last_stream();
    assert!(push[0] > 0.05, "the stick is pushed toward the target: {push:?}");
    // Stop force: nothing more goes out, whatever the demo asks
    core.command(Command::HaltForce);
    wait();
    assert!(core.snapshot().force_halted);
    core.command(Command::DemoForce { demo: None });
    core.shutdown();
}

/// Shaped like the Windows app's settings.json (made-up values).
const WIN: &str = r#"{"strength":0.5,"feel_sim":false,"ap_moves_stick":true,"aircraft":"jet",
  "tuned":{"jet":{"centring":0.3,"g_weight":0.9}},"bindings_on":true,
  "bindings":{"4":{"kind":"key","vk":71,"mods":5,"label":"G"},"200":{"kind":"mouse","which":"scroll_up"},
              "9":{"kind":"sim","event":"GEAR_TOGGLE","value":0}},
  "base_keys":{"40":3},"press_lights":{"3":{"mode":"toggle","color":[1,2,3]}},"ap_light":2,
  "input_map":{"data.up":11},"button_names":{"4":"REV"}}"#;

#[test]
fn imports_the_windows_settings_and_hands_the_base_to_dcs() {
    let dir = temp("win");
    let mut cfg = config(&dir, None);
    cfg.windows_settings_json = Some(WIN.into());
    let dev = Arc::new(FakeDevice::new());
    let core = Core::with_device(cfg, Arc::new(NoHost), dev.clone());
    let c = core.config();
    assert!(!c.feel_sim);
    assert_eq!(c.feel.strength, 0.5);
    assert_eq!(c.aircraft, "jet");
    assert_eq!(c.sim_feel.centring, 0.3);
    assert_eq!(c.input_map["base3"], 40);
    assert_eq!(c.input_map["data.up"], 11);
    assert_eq!(c.sim_ap_button, Some(2));
    assert_eq!(c.key_press_lights[&3].mode, PressMode::Toggle);
    let b = &c.profiles[0].bindings;
    assert_eq!(b[&4], Action::Key { combo: KeyCombo { code: 71, mods: 5, label: "G".into() } });
    assert_eq!(b[&200], Action::Mouse { action: MouseAction::ScrollUp });
    assert_eq!(b[&9], Action::Sim { event: "GEAR_TOGGLE".into(), value: 0 });

    core.command(Command::SetInput { key: "base4".into(), id: Some(41) });
    assert_eq!(core.config().input_map["base4"], 41);

    // DCS takes the base: no force can be switched on until it's handed back
    wait();
    core.command(Command::HandOver { to_game: true });
    core.command(Command::SetForce { on: true });
    assert!(core.snapshot().handed_over);
    assert!(!core.snapshot().force_on);
    // under DCS: never a Stop All (it would cut DCS's own force), except Stop force itself
    let stops = || dev.writes().iter().filter(|w| *w == "stop all").count();
    let before = stops();
    core.command(Command::StopForce);
    core.command(Command::SetForce { on: false });
    assert_eq!(stops(), before);
    core.command(Command::HaltForce);
    assert!(stops() > before);
    core.command(Command::ResumeForce);
    core.command(Command::HandOver { to_game: false });
    core.command(Command::SetForce { on: true });
    assert!(core.snapshot().force_on);
    core.shutdown();
}

#[test]
fn records_a_flight_that_trim_replay_reads_and_replays() {
    let dir = temp("record");
    let dev = Arc::new(FakeDevice::new());
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    wait();
    core.command(Command::SetForce { on: true });
    core.command(Command::SetRecording { on: true });
    let file = core.snapshot().recording.expect("recording");
    assert!(file.contains("/logs/recordings/") && file.ends_with("-no-sim.jsonl"), "{file}");
    let demo = DemoState {
        speed: 170.0, load: 4.0, aoa: 8.0, stall: 0.0, turb: 0.5, gust_x: 0.1, gust_y: -0.2, jolt_x: 0.0, jolt_y: 0.0,
        afterburner: false, guns_firing: false, ghost: false, ghost_target: None,
    };
    for _ in 0..120 {
        core.command(Command::DemoForce { demo: Some(demo.clone()) });
        std::thread::sleep(Duration::from_millis(10));
    }
    core.command(Command::SetRecording { on: false });
    assert!(core.snapshot().recording.is_none());
    core.shutdown();

    let text = std::fs::read_to_string(&file).unwrap();
    assert!(trim_replay::is_swift_recording(&text));
    let rec = trim_replay::read_swift(&text).unwrap();
    assert_eq!(rec.unknown, 0);
    let ticks: Vec<_> = rec.ticks().collect();
    assert!(ticks.len() > 100, "{} ticks", ticks.len());
    assert!(ticks.iter().any(|t| t.sim.is_some()), "the demo's flight force is recorded");
    // the mixer replays exactly from what was recorded (trim-feel on both sides)
    let report = trim_replay::check_swift(&rec, 1, trim_replay::SwiftTolerance::default());
    assert!(report.compared > 50, "{report:?}");
    assert_eq!(report.mixer_failed, 0, "{:?}", report.mixer_failures.first());
}

#[test]
fn settings_go_back_to_the_mac_keys_and_read_the_same() {
    let a = settings::import_mac(&serde_json::from_str(MAC).unwrap());
    assert!(!a.thumb_as_hat, "trim.thumbAsHat imported");
    assert!(!a.follow_sim_trim, "trim.followSimTrim imported");
    assert!(settings::import_mac(&serde_json::json!({})).follow_sim_trim, "on by default");
    assert_eq!(settings::export_mac(&a)["trim.followSimTrim"], serde_json::json!(false));
    assert_eq!(a.follow_sim_trim_ratio, 0.2, "trim.followSimTrimRatio imported");
    assert_eq!(settings::import_mac(&serde_json::json!({})).follow_sim_trim_ratio, 1.0, "Full by default");
    assert_eq!(settings::export_mac(&a)["trim.followSimTrimRatio"], serde_json::json!(0.2));
    // trim-feel's options: dynamic pressure on, travel shrink off unless the user turned it on; rate damping off
    let d = settings::import_mac(&serde_json::json!({}));
    assert!(d.dyn_pressure && !d.travel_shrink);
    assert!(a.dyn_pressure && a.travel_shrink, "trim.travelShrink imported");
    let o = a.feel_options();
    assert!(o.dyn_pressure && o.travel_shrink && !o.rate_damping);
    assert_eq!(settings::export_mac(&a)["trim.travelShrink"], serde_json::json!(true));
    assert!(settings::import_mac(&serde_json::json!({})).thumb_as_hat, "on by default, as the Swift app");
    assert_eq!(settings::export_mac(&a)["trim.thumbAsHat"], serde_json::json!(false));
    // motor temperature limits: 45/55/60 by default, kept as set, nonsense falls back
    assert_eq!(d.thermal, trim_core::types::ThermalLimits { full_below: 45.0, half_at: 55.0, stop_at: 60.0 });
    let mut t = d.clone();
    t.thermal = trim_core::types::ThermalLimits { full_below: 40.0, half_at: 50.0, stop_at: 58.0 };
    assert_eq!(settings::import_mac(&settings::export_mac(&t)).thermal, t.thermal);
    let bad = serde_json::json!({"trim.thermalFullBelow": 70.0, "trim.thermalHalfAt": 50.0});
    assert_eq!(settings::import_mac(&bad).thermal, d.thermal);
    let out = settings::export_mac(&a);
    if let Ok(p) = std::env::var("TRIM_EXPORT_TO") {
        std::fs::write(p, out.to_string()).unwrap();
    }
    let b = settings::import_mac(&out);
    // ids that aren't UUIDs get new ones (Swift decodes UUIDs strictly); everything else reads back the same
    let strip = |s: &settings::Settings| {
        let mut s = s.clone();
        for p in &mut s.profiles {
            p.id.clear();
            for a in p.bindings.values_mut() {
                if let Action::Macro { steps } = a {
                    steps.iter_mut().for_each(|st| st.id.clear());
                }
            }
        }
        s
    };
    assert_eq!(serde_json::to_value(strip(&a)).unwrap(), serde_json::to_value(strip(&b)).unwrap());
    // a sim-event binding has no place in the Swift-only app's settings: it's left out, nothing else is lost
    let mut c = a.clone();
    c.profiles[0].bindings.insert(30, Action::Sim { event: "GEAR_TOGGLE".into(), value: 0 });
    let v1: serde_json::Value = serde_json::from_str(settings::export_mac(&c)["trim.v1"].as_str().unwrap()).unwrap();
    assert!(v1["profiles"][0]["bindings"].get("30").is_none());
    assert_eq!(v1["profiles"][0]["bindings"].as_object().unwrap().len(), a.profiles[0].bindings.len());
}

/// A scripted MSFS on the other end of the link: sends `sim` as live telemetry every 20 ms, keeps every stick
/// frame Trim sends to the PC.
struct ScriptedMsfs {
    sim: Arc<Mutex<trim_proto::sim::SimData>>,
    sent: Arc<Mutex<Vec<trim_proto::StickFrame>>>,
    seq: i64,
    last: std::time::Instant,
}

impl trim_link::Link for ScriptedMsfs {
    fn poll(&mut self) -> Vec<trim_proto::Message> {
        if self.last.elapsed() < Duration::from_millis(20) {
            return vec![];
        }
        self.last = std::time::Instant::now();
        self.seq += 1;
        let sim = self.sim.lock().unwrap().clone();
        vec![trim_proto::Message::Telemetry(trim_proto::Telemetry { session: Some(1), seq: self.seq, sim, extra: Default::default() })]
    }
    fn send(&mut self, m: trim_proto::Message) {
        if let trim_proto::Message::Stick(f) = m {
            self.sent.lock().unwrap().push(f);
        }
    }
}

#[test]
fn trim_follow_sends_a_stick_resting_at_the_trimmed_centre_as_neutral() {
    let dir = temp("trimfollow");
    let dev = Arc::new(FakeDevice::new());
    let at = |v: f64| StickState { axes: [32768, (32767.5 + v * 32767.5).round() as u16, 32768, 32768, 32768, 32768, 0, 0], hat: None, buttons: 0 };
    dev.set_state(at(0.0));
    // a Cessna 172 in cruise, trimmed nose up: ELEVATOR TRIM PCT +0.3
    let sim = Arc::new(Mutex::new(trim_proto::sim::SimData {
        ias: 120.0, g: 1.0, aoa: 3.0, ay: 0.5, vs1: 50.0, title: "Cessna Skyhawk 172".into(), flying: Some(true),
        trim_elevator: 0.3, ..Default::default()
    }));
    let sent = Arc::new(Mutex::new(Vec::new()));
    let link = ScriptedMsfs { sim: sim.clone(), sent: sent.clone(), seq: 0, last: std::time::Instant::now() };
    let core = Core::with_link(config(&dir, None), Arc::new(NoHost), dev.clone(), Box::new(link));
    let cfg = core.config();
    assert!(cfg.follow_sim_trim && cfg.follow_sim_trim_ratio == 1.0, "on and Full by default");
    core.command(Command::SetRecording { on: true });
    // the profile settles after 1 s; the centre then glides in at 1.4 travel/s
    std::thread::sleep(Duration::from_millis(1800));
    assert_eq!(core.config().aircraft, "c172");
    let want = 0.3 * trim_feel::profile::find("c172").feel.trim_pitch;
    assert!(want > 0.05, "the C172 follows its elevator trim");
    let c = core.snapshot().feel.trim_centre_y;
    assert!((c - want).abs() < 0.01, "the spring's centre moved aft with the trim: {c} (want {want})");
    let last_pitch = || sent.lock().unwrap().last().map(|f| f.axes[1]).unwrap();

    // the stick resting at that centre goes to the sim as neutral elevator (MSFS adds the trim itself)
    dev.set_state(at(c));
    std::thread::sleep(Duration::from_millis(300));
    let p = last_pitch();
    assert!((p as i64 - 32768).abs() <= 1, "sent pitch {p}, want centred");
    // full aft still reaches full aft
    dev.set_state(at(1.0));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(last_pitch(), 65535);

    // MOZA's 20%: the centre comes forward, the same resting stick now reads a little aft
    dev.set_state(at(c));
    core.command(Command::SetFollowSimTrimRatio { ratio: 0.2 });
    std::thread::sleep(Duration::from_millis(800));
    let c2 = core.snapshot().feel.trim_centre_y;
    assert!((c2 - want * 0.2).abs() < 0.01, "centre at 20%: {c2}");
    let p = last_pitch() as f64;
    let expect = 32767.5 + (c - c2) / (1.0 - c2) * 32767.5;
    assert!((p - expect).abs() <= 2.0, "sent pitch {p}, want {expect}");

    // off: the centre glides home and the stick goes out exactly as it is
    core.command(Command::SetFlag { flag: Flag::FollowSimTrim, on: false });
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(core.snapshot().feel.trim_centre_y, 0.0);
    assert_eq!(last_pitch(), at(c).axes[1] as u32);

    // the recording's settings lines carry the setting, as trim-replay reads it
    core.command(Command::SetRecording { on: false });
    wait();
    core.shutdown();
    let rec = std::fs::read_dir(format!("{dir}/logs/recordings")).unwrap().next().unwrap().unwrap().path();
    let cfgs: Vec<serde_json::Value> = std::fs::read_to_string(rec).unwrap().lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["k"] == "cfg")
        .collect();
    assert!(cfgs.iter().any(|c| c["trimFollow"] == true && c["trimFollowRatio"] == 1.0), "{cfgs:?}");
    assert!(cfgs.iter().any(|c| c["trimFollowRatio"] == 0.2));
    assert!(cfgs.iter().any(|c| c["trimFollow"] == false));
}

// ---- the live force path's safety (review of main 2129e94) -------------------------------------------------------

/// The Hands-off demo pushing toward a target: something for the force channel to stream.
fn demo_push(core: &Core) {
    let demo = DemoState {
        speed: 170.0, load: 3.0, aoa: 6.0, stall: 0.0, turb: 0.0, gust_x: 0.0, gust_y: 0.0, jolt_x: 0.0, jolt_y: 0.0,
        afterburner: false, guns_firing: false, ghost: true, ghost_target: Some(GhostTarget { x: 0.6, y: 0.0 }),
    };
    core.command(Command::DemoForce { demo: Some(demo) });
}

fn for_ms(ms: u64, core: &Core, demo: bool) {
    for _ in 0..ms / 10 {
        if demo {
            demo_push(core);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn frozen_input_ramps_force_out_then_counts_as_no_base() {
    let dir = temp("frozen");
    let dev = Arc::new(FakeDevice::new());
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    wait();
    core.command(Command::SetForce { on: true });
    for_ms(400, &core, true);
    assert!(dev.streaming(), "the demo streams force");
    // the HID read stalls with the base still there: no stream after the ramp-out (0.25 s past the 150 ms)
    dev.set_input_frozen(true);
    for_ms(600, &core, true);
    assert!(!dev.streaming(), "force ended against a frozen stick");
    assert!(core.snapshot().connected, "not gone yet");
    // past 1 s: the base counts as gone, force off
    for_ms(700, &core, true);
    let s = core.snapshot();
    assert!(!s.connected && !s.force_on);
    // reports resume: the base is back, force stays off until asked
    dev.set_input_frozen(false);
    for_ms(300, &core, true);
    let s = core.snapshot();
    assert!(s.connected && !s.force_on);
    core.command(Command::DemoForce { demo: None });
    core.shutdown();
}

#[test]
fn taking_the_base_back_from_dcs_with_force_on_brings_force_back() {
    let dir = temp("takeback");
    let dev = Arc::new(FakeDevice::new());
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    wait();
    core.command(Command::SetForce { on: true });
    for_ms(300, &core, true);
    assert!(dev.streaming());
    core.command(Command::HandOver { to_game: true });
    for_ms(300, &core, true);
    assert!(!dev.force_enabled() && !dev.streaming(), "DCS has the base");
    let enables = || dev.writes().iter().filter(|w| *w == "force on").count();
    let before = enables();
    core.command(Command::HandOver { to_game: false });
    for_ms(1200, &core, true);
    assert_eq!(enables(), before + 1, "enabled again, as on a fresh start (Device Reset re-armed by take_back)");
    assert!(core.snapshot().force_on && dev.force_enabled());
    assert!(dev.streaming(), "and the force ramps back in");
    core.command(Command::DemoForce { demo: None });
    core.shutdown();
}

#[test]
fn stop_force_survives_the_settings_port_reopening() {
    use trim_core::device::Device;
    let dir = temp("halt");
    let dev = Arc::new(FakeDevice::new());
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    wait();
    core.command(Command::SetForce { on: true });
    wait();
    core.command(Command::HaltForce);
    wait();
    assert!(core.snapshot().force_halted);
    // the base power-cycles: it comes back with its gate open, and the settings port opens again
    dev.set_connected(false);
    wait();
    dev.set(BaseParam::ForceGate, 0);
    dev.set_connected(true);
    std::thread::sleep(Duration::from_millis(600));
    let s = core.snapshot();
    assert!(s.connected && s.serial_ready && s.force_halted, "still stopped");
    assert_eq!(dev.get(BaseParam::ForceGate), Some(1), "the gate closed again");
    // nothing switches force on: not the toggle, not the travel finder
    core.command(Command::SetForce { on: true });
    core.command(Command::FindTravel);
    wait();
    assert!(!core.snapshot().force_on);
    // only the pilot's Resume clears it
    core.command(Command::ResumeForce);
    wait();
    core.command(Command::SetForce { on: true });
    wait();
    let s = core.snapshot();
    assert!(!s.force_halted && s.force_on);
    core.shutdown();
}

#[test]
fn stop_force_wins_over_a_concurrent_switch_on() {
    let dir = temp("halt-race");
    let dev = Arc::new(FakeDevice::new());
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    wait();
    // a slow enable: Stop force lands while a switch-on (the DCS relay, live MSFS) is still enabling the base
    dev.set_enable_delay(Duration::from_millis(30));
    for _ in 0..5 {
        let c = core.clone();
        let t = std::thread::spawn(move || c.command(Command::SetForce { on: true }));
        std::thread::sleep(Duration::from_millis(10));
        core.command(Command::HaltForce);
        t.join().unwrap();
        let s = core.snapshot();
        assert!(s.force_halted && !s.force_on, "a switch-on racing Stop force never leaves force on");
        core.command(Command::ResumeForce);
    }
    core.shutdown();
}

#[test]
fn no_force_while_the_motors_calibrate() {
    let dir = temp("calibrate");
    let dev = Arc::new(FakeDevice::new());
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    std::thread::sleep(Duration::from_millis(400));
    assert!(core.snapshot().serial_ready);
    core.command(Command::CalibrateMotor);
    wait();
    assert!(core.snapshot().calibration_progress.is_some());
    core.command(Command::SetForce { on: true });
    core.command(Command::FindTravel);
    for_ms(300, &core, true);
    let s = core.snapshot();
    assert!(!s.force_on && !dev.streaming(), "the toggle, the travel finder and the demo all wait");
    // the fake calibrates in 3 s
    std::thread::sleep(Duration::from_millis(3500));
    assert!(core.snapshot().calibration_progress.is_none());
    core.command(Command::SetForce { on: true });
    wait();
    assert!(core.snapshot().force_on, "force works again afterwards");
    core.command(Command::DemoForce { demo: None });
    core.shutdown();
}

#[test]
fn a_calibration_under_dcs_sends_no_stop_all() {
    let dir = temp("calibrate-dcs");
    let dev = Arc::new(FakeDevice::new());
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    std::thread::sleep(Duration::from_millis(400));
    core.command(Command::HandOver { to_game: true });
    let stops = || dev.writes().iter().filter(|w| *w == "stop all").count();
    let before = stops();
    core.command(Command::CalibrateMotor);
    wait();
    assert_eq!(stops(), before, "DCS's force isn't cut");
    core.shutdown();
}

// ---- motor temperature protection ---------------------------------------------------------------------------------

#[test]
fn a_warm_base_gets_less_of_trims_force_and_a_hot_one_none() {
    let dir = temp("thermal");
    let dev = Arc::new(FakeDevice::new());
    dev.set_state(StickState { axes: [32768; 8], hat: None, buttons: 0 });
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    // the page's status is refreshed once a second
    std::thread::sleep(Duration::from_millis(1200));
    let s = core.snapshot();
    assert_eq!(s.thermal.temp, Some(31.5));
    assert_eq!((s.thermal.factor, s.thermal.note.clone()), (1.0, None), "idle: full force, nothing to say");
    core.command(Command::SetForce { on: true });
    for_ms(1500, &core, true);
    let full = dev.last_stream().0;
    assert!(full[0].abs() > 0.05, "the demo pushes: {full:?}");
    // 52 °C: 65%, said on the page and in the log
    dev.set_mcu_temp(Some(52.0));
    for_ms(1500, &core, true);
    let s = core.snapshot();
    assert!((s.thermal.factor - 0.65).abs() < 1e-9, "{:?}", s.thermal);
    assert_eq!(s.thermal.note.as_deref(), Some("Base warm (52 °C): Trim's force at 65%."));
    let warm = dev.last_stream().0;
    assert!((warm[0] / full[0] - 0.65).abs() < 0.05, "scaled: {warm:?} vs {full:?}");
    // 61 °C: Trim's force stops (the base itself is never written for it)
    let writes = dev.writes().len();
    dev.set_mcu_temp(Some(61.0));
    for_ms(1500, &core, true);
    let s = core.snapshot();
    assert_eq!(s.thermal.factor, 0.0);
    assert!(s.thermal.note.as_deref().unwrap().starts_with("Base hot (61 °C): Trim's force stopped"));
    assert!(!dev.streaming(), "no stream while hot");
    assert!(dev.writes()[writes..].iter().all(|w| !w.starts_with("set ")), "no base setting written");
    // (the log lines for each band change: thermal.rs's tests; the log file is one per process)
    // cools to 40 °C: force comes back (gliding up)
    dev.set_mcu_temp(Some(40.0));
    for_ms(1500, &core, true);
    assert!(dev.streaming(), "back on once cool");
    core.command(Command::DemoForce { demo: None });
    core.shutdown();
}

#[test]
fn under_dcs_a_warm_base_is_only_a_warning() {
    let dir = temp("thermal-dcs");
    let dev = Arc::new(FakeDevice::new());
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    std::thread::sleep(Duration::from_millis(400));
    core.command(Command::HandOver { to_game: true });
    dev.set_mcu_temp(Some(56.0));
    std::thread::sleep(Duration::from_millis(1500));
    let s = core.snapshot();
    assert!(s.thermal.note.as_deref().unwrap().contains("DCS drives the force now; Trim can't ease it."), "{:?}", s.thermal);
    core.shutdown();
}

#[test]
fn the_force_graph_keeps_what_went_out() {
    let dir = temp("trace");
    let dev = Arc::new(FakeDevice::new());
    dev.set_state(StickState { axes: [32768; 8], hat: None, buttons: 0 });
    let core = Core::with_device(config(&dir, None), Arc::new(NoHost), dev.clone());
    wait();
    core.command(Command::SetForce { on: true });
    for_ms(1500, &core, true);
    let t = core.force_trace();
    assert!((t.period - 1.0 / 30.0).abs() < 1e-12);
    // sampled from the core's start: ~1.7 s here at 30 a second
    assert!((45..=65).contains(&t.roll.len()), "about 30 a second: {}", t.roll.len());
    assert_eq!(t.roll.len(), t.pitch.len());
    let last = *t.roll.last().unwrap() as f64;
    assert!(last > 0.02, "the demo's push shows: {last}");
    assert!((last - core.snapshot().force_x).abs() < 0.1);
    let names: Vec<&str> = t.sources.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names[0], "Spring & trim hold");
    assert!(names.contains(&"DCS"));
    // the rows add up to the force shown (trim-feel's sources sum to it)
    let sum: f64 = t.sources.iter().map(|s| s.x).sum();
    assert!((sum - last).abs() < 1e-3, "sources {sum} vs force {last}");
    assert!(t.sources.iter().any(|s| s.x.abs() > 0.01), "something makes the force: {:?}", t.sources);
    core.command(Command::DemoForce { demo: None });
    core.shutdown();
}

/// The agent's packets as they come off the wire, one every 100 ms; `now` swaps what it sends.
struct Packets {
    now: Arc<Mutex<Vec<u8>>>,
    last: std::time::Instant,
}

impl trim_link::Link for Packets {
    fn poll(&mut self) -> Vec<trim_proto::Message> {
        if self.last.elapsed() < Duration::from_millis(100) {
            return vec![];
        }
        self.last = std::time::Instant::now();
        trim_proto::decode_packet(&self.now.lock().unwrap())
    }
    fn send(&mut self, _: trim_proto::Message) {}
}

#[test]
fn moza_cockpit_removing_trims_dcs_line_shows_until_the_agent_stops_saying_so() {
    let dir = temp("dcs-export");
    let dev = Arc::new(FakeDevice::new());
    let now = Arc::new(Mutex::new(br#"{"sim":{"st":"DCS is running","joy":"vjoy 1","dcs_export_missing":true}}"#.to_vec()));
    let link = Packets { now: now.clone(), last: std::time::Instant::now() };
    let core = Core::with_link(config(&dir, None), Arc::new(NoHost), dev, Box::new(link));
    std::thread::sleep(Duration::from_millis(500));
    assert!(core.snapshot().sim.dcs_export_missing, "{:?}", core.snapshot().sim.status);
    // the games list: its age, for the Play page (it repeats unchanged, so the screens can't tell by its text)
    assert_eq!(core.snapshot().sim.games_age, None);
    *now.lock().unwrap() = br#"{"games":[{"id":"dcs","name":"DCS World","installed":true,"running":true,"starting":false,"via":"steam"}]}"#.to_vec();
    std::thread::sleep(Duration::from_millis(300));
    let s = core.snapshot().sim;
    assert!(s.games_age.is_some_and(|a| a < 0.3), "{:?}", s.games_age);
    assert!(s.games_json.unwrap().contains("DCS World"));
    *now.lock().unwrap() = br#"{"sim":{"st":"DCS is running","joy":"vjoy 1","dcs_export_missing":true}}"#.to_vec();
    std::thread::sleep(Duration::from_millis(300));
    *now.lock().unwrap() = br#"{"sim":{"st":"DCS is running","joy":"vjoy 1"}}"#.to_vec();
    std::thread::sleep(Duration::from_millis(400));
    assert!(!core.snapshot().sim.dcs_export_missing, "the key is gone: so is the notice");
    core.shutdown();
}
