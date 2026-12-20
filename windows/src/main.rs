//! Trim for Windows: the MOZA AB6 + MHG plugged into the PC, its force driven straight from Microsoft Flight
//! Simulator. MSFS reads the stick itself as an ordinary joystick (bind it in MSFS's Controls).
//!
//! Everything that drives the base lives in trim-core (core/, shared with the Mac app): the base, the force, the
//! sims (SimConnect and DCS's export, through trim-link's Local), buttons, lights and settings. This app is the
//! window (a page on 127.0.0.1, opened as an Edge app window), the key presses for bindings (host.rs), Ctrl+.
//! and noticing DCS.exe.
//!
//! TRIM_FAKE_BASE=1 runs on a fake base with no sim link and its own settings, for trying the window.

#![windows_subsystem = "windows"]

mod host;

use serde_json::{json, Map, Value};
use std::io::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use trim_core::*;

pub const PORT: u16 = 47620;

// ---- log ----------------------------------------------------------------------------------------------------

pub fn data_dir(env: &str) -> std::path::PathBuf {
    let base = std::env::var(env).unwrap_or_else(|_| ".".into());
    let d = std::path::Path::new(&base).join("Trim");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn clock() -> String {
    unsafe {
        let mut t = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
    }
}

static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);

pub fn log(s: &str) {
    let mut g = LOG.lock().unwrap_or_else(|e| e.into_inner());
    if g.is_none() {
        let p = data_dir("LOCALAPPDATA").join("trim.log");
        // keep the log small: start over past 4 MB
        if std::fs::metadata(&p).map(|m| m.len() > 4 << 20).unwrap_or(false) {
            let _ = std::fs::rename(&p, p.with_extension("old.log"));
        }
        *g = std::fs::OpenOptions::new().create(true).append(true).open(p).ok();
    }
    if let Some(f) = g.as_mut() {
        let _ = writeln!(f, "{} {s}", clock());
    }
}

// ---- the app ------------------------------------------------------------------------------------------------

/// Where "Record this flight" writes (`<log dir>/recordings`), for "Show recordings in Explorer".
static RECORDINGS: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

struct App {
    core: Arc<Core>,
    /// DCS.exe is running (host::dcs_running, checked once a second).
    dcs: std::sync::atomic::AtomicBool,
}

impl App {
    fn send(&self, c: Command) {
        self.core.command(c);
    }

    fn stop(&self, why: &str) {
        self.send(Command::HaltForce);
        log(&format!("force: stopped ({why})"));
    }

    /// The Everywhere profile: Windows has one flat set of bindings.
    fn everywhere(&self) -> String {
        self.core.config().profiles.first().map(|p| p.id.clone()).unwrap_or_default()
    }
}

// ---- Ctrl+. and DCS -------------------------------------------------------------------------------------------

fn hotkey_thread(app: Arc<App>) {
    std::thread::Builder::new()
        .name("hotkey".into())
        .spawn(move || unsafe {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            if RegisterHotKey(std::ptr::null_mut(), 1, MOD_CONTROL | MOD_NOREPEAT, VK_OEM_PERIOD as u32) == 0 {
                log("hotkey: Ctrl+. is taken by another program; use the Stop button");
                return;
            }
            log("hotkey: Ctrl+. stops all force");
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                if msg.message == WM_HOTKEY {
                    app.stop("Ctrl+.");
                }
            }
        })
        .ok();
}

/// DCS drives the base itself (DirectInput): hand it over while DCS.exe runs, take it back when DCS exits.
fn dcs_thread(app: Arc<App>) {
    std::thread::Builder::new()
        .name("dcs-watch".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let now = host::dcs_running();
            if now != app.dcs.swap(now, std::sync::atomic::Ordering::SeqCst) {
                log(if now { "dcs: running (DCS drives the base's force)" } else { "dcs: closed" });
                app.send(Command::HandOver { to_game: now });
            }
        })
        .ok();
}

// ---- the window ---------------------------------------------------------------------------------------------

fn open_window() {
    open_page("", "1280,820");
}

/// An Edge app window (no tabs or address bar) on one of Trim's pages; falls back to the default browser.
fn open_page(path: &str, size: &str) {
    use std::os::windows::process::CommandExt;
    let url = format!("http://127.0.0.1:{PORT}/{path}");
    let ok = std::process::Command::new("cmd")
        .args(["/c", "start", "", "msedge", &format!("--app={url}"), &format!("--window-size={size}")])
        .creation_flags(0x0800_0000)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        let _ = std::process::Command::new("cmd").args(["/c", "start", "", &url]).creation_flags(0x0800_0000).status();
    }
}

// ---- the page's JSON (the shapes ui.html and deck.html read) ---------------------------------------------------

/// The page's names for the base's settings.
const BASE_KEYS: &[(BaseParam, &str)] = &[
    (BaseParam::Overall, "overall"),
    (BaseParam::MaxTorque, "max_torque"),
    (BaseParam::Spring, "spring"),
    (BaseParam::Damper, "damper"),
    (BaseParam::Inertia, "inertia"),
    (BaseParam::Friction, "friction"),
    (BaseParam::GameGain, "game_gain"),
    (BaseParam::StrengthRoll, "strength_roll"),
    (BaseParam::StrengthPitch, "strength_pitch"),
    (BaseParam::RestRoll, "rest_roll"),
    (BaseParam::RestPitch, "rest_pitch"),
    (BaseParam::AdaptiveCentering, "adaptive_centering"),
    (BaseParam::ForceGate, "force_gate"),
    (BaseParam::WorkMode, "work_mode"),
];

fn base_key(p: BaseParam) -> Option<&'static str> {
    BASE_KEYS.iter().find(|(q, _)| *q == p).map(|(_, k)| *k)
}

fn base_param(k: &str) -> Option<BaseParam> {
    BASE_KEYS.iter().find(|(_, q)| *q == k).map(|(p, _)| *p)
}

fn rgb_json(c: &Rgb) -> Value {
    json!([c.r, c.g, c.b])
}

fn parse<T>(j: &Option<String>) -> Option<T>
where
    T: serde::de::DeserializeOwned,
{
    j.as_deref().and_then(|s| serde_json::from_str(s).ok())
}

/// A binding in the page's form ({"kind":"key","vk":…}), and its summary.
fn action_json(a: &Action) -> Option<(Value, String)> {
    Some(match a {
        Action::Key { combo } => {
            let mut s = String::new();
            for (b, n) in [(1u8, "Ctrl+"), (2, "Alt+"), (4, "Shift+"), (8, "Win+")] {
                if combo.mods & b != 0 {
                    s += n;
                }
            }
            (json!({"kind": "key", "vk": combo.code, "mods": combo.mods, "label": combo.label}), s + &combo.label)
        }
        Action::Mouse { action } => {
            let which = match action {
                MouseAction::Left => "left",
                MouseAction::Right => "right",
                MouseAction::Middle => "middle",
                MouseAction::ScrollUp => "scroll_up",
                MouseAction::ScrollDown => "scroll_down",
            };
            (json!({"kind": "mouse", "which": which}), a.summary())
        }
        Action::Sim { event, value } => (json!({"kind": "sim", "event": event, "value": value}), event.clone()),
        // the Mac's macros show as their keys; the page can't edit them
        Action::Macro { .. } => (json!({"kind": "macro"}), a.summary()),
        Action::Joystick => return None,
    })
}

fn sim_feel_json(f: &SimFeel) -> Value {
    json!({
        "g_weight": f.g_weight, "speed_weight": f.speed_weight, "roll_share": f.roll_share,
        "turbulence": f.turbulence, "buffet": f.buffet, "ground": f.ground, "engine": f.engine,
        "systems": f.systems, "centring": f.centring, "g_range": f.g_range, "stall_on_warning": f.stall_on_warning,
    })
}

fn why_not(s: &Snapshot, c: &Config, sim: Option<&Value>) -> &'static str {
    let fresh = s.sim.age.is_some_and(|a| a < 0.6);
    let flying = sim.and_then(|v| v.get("flying")).and_then(|v| v.as_bool()) != Some(false);
    if s.live_now {
        ""
    } else if !c.feel_sim {
        "Feel the sim is off"
    } else if sim.is_none() {
        "No data from MSFS yet"
    } else if !fresh {
        "MSFS data stopped (paused, loading or closed)"
    } else if !flying {
        "MSFS is in its menus or paused"
    } else {
        ""
    }
}

fn state_json(app: &App) -> Value {
    let s = app.core.snapshot();
    let c = app.core.config();
    let sim: Option<Value> = parse(&s.sim.json);
    let num = |k: &str| sim.as_ref().and_then(|v| v.get(k)).and_then(|v| v.as_f64());
    let boolean = |k: &str| sim.as_ref().and_then(|v| v.get(k)).and_then(|v| v.as_bool());
    let axes: Vec<f64> = s.stick.axes.iter().map(|a| (*a as f64 - 32767.5) / 32767.5).collect();
    let buttons: Vec<u32> =
        (0..128u32).filter(|n| if *n < 64 { s.stick.buttons_lo & (1 << n) != 0 } else { s.stick.buttons_hi & (1 << (n - 64)) != 0 }).collect();

    let values: Map<String, Value> = s.base.iter().filter_map(|v| Some((base_key(v.param)?.to_string(), json!(v.value)))).collect();
    let original: Map<String, Value> =
        s.base_original.iter().filter_map(|v| Some((base_key(v.param)?.to_string(), json!(v.value)))).collect();
    let rest_moved = ["rest_roll", "rest_pitch"].iter().any(|k| values.get(*k).and_then(|v| v.as_i64()).is_some_and(|v| v != 100));
    let changed = original.iter().any(|(k, v)| k != "force_gate" && k != "work_mode" && values.get(k).is_some_and(|x| x != v));

    let dcs_source = s.sim.source == "dcs";
    let base_keys: Map<String, Value> = c
        .input_map
        .iter()
        .filter_map(|(k, id)| Some((id.to_string(), json!(k.strip_prefix("base")?.parse::<u8>().ok()?))))
        .collect();
    let bindings: Map<String, Value> = c
        .profiles
        .first()
        .map(|p| {
            p.bindings
                .iter()
                .filter_map(|(id, a)| {
                    let (j, summary) = action_json(a)?;
                    Some((id.to_string(), json!({"action": j, "summary": summary})))
                })
                .collect()
        })
        .unwrap_or_default();
    let p = c.aircraft_choices.iter().find(|p| p.id == c.aircraft);
    json!({
        "base": {
            "connected": s.connected,
            "name": s.product,
            "reports_per_s": s.reports_per_sec,
            "axes": axes,
            "buttons": buttons,
            "hat": s.stick.hat,
            "serial": {
                "ready": s.serial_ready,
                "opening": s.connected && !s.serial_ready,
                "port": "",
                "values": values,
                "original": original,
                "changed": changed,
                "rest_moved": rest_moved,
                "info": {"firmware": s.base_info.firmware, "mcu_temp": s.base_info.mcu_temp, "calibration": s.base_info.calibration},
                "thermal": {"temp": s.thermal.temp, "factor": s.thermal.factor, "stale": s.thermal.stale, "note": s.thermal.note},
                "error": s.base_error,
                "lights": {
                    "ready": s.lights_ready,
                    "keys": s.key_colors.iter().map(|k| k.as_ref().map(rgb_json)).collect::<Vec<_>>(),
                    "row_effect": s.row_effects.iter().map(|e| e.map(|e| e.raw())).collect::<Vec<_>>(),
                    "row_brightness": s.row_brightness,
                    "grip": s.grip_lights.iter().map(|g| g.as_ref().map(|g| json!({
                        "color": rgb_json(&g.color), "brightness": g.brightness, "effect": g.effect, "source": g.source,
                    }))).collect::<Vec<_>>(),
                    "note": s.light_note,
                },
                "calibration": s.calibration_progress,
                "calibration_note": s.calibration_note,
                "toggled": s.key_toggled,
            },
        },
        "sim": {
            "status": s.sim.status,
            "age": s.sim.age,
            "packets": s.sim.packets,
            "title": s.sim.title,
            "ias": num("ias"),
            "g": num("g"),
            "ap": boolean("ap"),
            "on_ground": boolean("gnd"),
            "menu": boolean("menu"),
            "efb": parse::<Value>(&s.sim.efb_json),
        },
        // the Play page: the agent's games list and how old it is (it repeats every few seconds)
        "play": {
            "games": parse::<Value>(&s.sim.games_json).and_then(|g| g.get("games").cloned()),
            "age": s.sim.games_age,
        },
        "settings": {
            "send_stick": c.send_stick,
            "thumb_as_hat": c.thumb_as_hat,
            "follow_sim_trim": c.follow_sim_trim,
            "follow_sim_trim_ratio": c.follow_sim_trim_ratio,
            "dyn_pressure": c.dyn_pressure,
            "travel_shrink": c.travel_shrink,
            "thermal": {"full_below": c.thermal.full_below, "half_at": c.thermal.half_at, "stop_at": c.thermal.stop_at},
            "recording": s.recording,
        },
        "dcs": {
            "running": app.dcs.load(std::sync::atomic::Ordering::SeqCst),
            "age": if dcs_source { s.sim.age } else { None },
            "packets": if dcs_source { s.sim.packets } else { 0 },
            "flying": if dcs_source { boolean("flying") } else { None },
            "title": dcs_source.then(|| s.sim.title.clone()),
            "ias": if dcs_source { num("ias") } else { None },
            "g": if dcs_source { num("g") } else { None },
            // MOZA Cockpit took Trim's line out of Export.lua (the agent puts it back when DCS closes)
            "export_missing": s.sim.dcs_export_missing,
        },
        "force": {
            "dcs": s.handed_over,
            "stopped": s.force_halted,
            "gate_closed": s.force_halted,
            "strength": c.feel.strength,
            "feel_sim": c.feel_sim,
            "ap_moves_stick": c.ap_moves_stick,
            "follow_sim_trim": c.follow_sim_trim,
            "follow_sim_trim_ratio": c.follow_sim_trim_ratio,
            "travel_shrink": c.travel_shrink,
            "readout": {
                "live": s.live_now,
                "why_not": why_not(&s, &c, sim.as_ref()),
                "envelope": s.feel.envelope,
                "force": [s.force_x, s.force_y],
                "stick": [axes.first().copied().unwrap_or(0.0), axes.get(1).copied().unwrap_or(0.0)],
                "ap_flying": s.ap_flying,
                "buffet": s.feel.buffet,
                "turbulence": s.feel.turb,
                "note": s.feel.live_note,
                "parts": s.parts.iter().map(|p| json!([p.name, [p.x, p.y]])).collect::<Vec<_>>(),
            },
            "ffb": {
                "enabled": s.ffb.enabled, "streaming": s.ffb.streaming, "blocks": s.ffb.blocks, "sent": s.ffb.last_sent,
                "sends": s.ffb.sends, "failures": s.ffb.failures, "error": s.ffb.error.clone().or(s.force_error.clone()),
            },
        },
        "profile": {
            "id": c.aircraft,
            "name": p.map(|p| p.name.clone()),
            "detail": p.map(|p| p.detail.clone()),
            "picked": c.aircraft_picked,
            "tuned": c.aircraft_tuned,
            "feel": sim_feel_json(&c.sim_feel),
            "list": c.aircraft_choices.iter().map(|p| json!({"id": p.id, "name": p.name})).collect::<Vec<_>>(),
        },
        "buttons": {
            "on": c.bindings_on,
            "bindings": bindings,
            "base_keys": base_keys,
            "press_lights": c.key_press_lights.iter().map(|(n, l)| (n.to_string(), json!({
                "mode": if l.mode == PressMode::Toggle { "toggle" } else { "held" }, "color": rgb_json(&l.color),
            }))).collect::<Map<_, _>>(),
            "ap_light": c.sim_ap_button,
            "input_map": c.input_map,
            "names": c.button_names.iter().map(|(id, n)| (id.to_string(), json!(n))).collect::<Map<_, _>>(),
        },
    })
}

/// The flight deck's view of the sim: everything the sim sends, plus the EFB, nearby airports and airport records.
/// The route and plan come apart from the per-packet object, as before.
fn deck(app: &App) -> (Value, Value) {
    let s = app.core.snapshot();
    let c = app.core.config();
    let mut sim: Option<Value> = parse(&s.sim.json);
    let mut route = Value::Array(vec![]);
    let mut plan = Value::Null;
    let mut route_v = 0;
    if let Some(o) = sim.as_mut().and_then(|v| v.as_object_mut()) {
        route = o.remove("route").unwrap_or(route);
        plan = o.remove("plan").unwrap_or(plan);
        route_v = o.get("route_v").and_then(|x| x.as_i64()).unwrap_or(0);
    }
    let live = s.sim.age.is_some_and(|a| a < 2.0) && sim.as_ref().is_some_and(|r| r.get("menu").and_then(|m| m.as_bool()) != Some(true));
    let state = json!({
        "live": live,
        "age": s.sim.age,
        "status": s.sim.status,
        "per_s": s.sim.per_sec,
        "sim": sim,
        "route_v": route_v,
        "plan": plan,
        "efb": parse::<Value>(&s.sim.efb_json),
        "near": parse::<Value>(&s.sim.near_json),
        "airports": parse::<Value>(&s.sim.airports_json).unwrap_or(json!({})),
        "aircraft": c.aircraft,
        "stick": s.connected,
        "force": {"on": s.force_on && !s.force_halted, "stopped": s.force_halted},
    });
    (state, route)
}

fn rgb(v: Option<&Value>) -> Result<Rgb, String> {
    let a = v.and_then(|v| v.as_array()).ok_or("missing colour")?;
    if a.len() != 3 {
        return Err("a colour is [r, g, b]".into());
    }
    let c: Vec<u8> = a.iter().map(|x| x.as_u64().map(|x| x.min(255) as u8)).collect::<Option<_>>().ok_or("bad colour")?;
    Ok(Rgb { r: c[0], g: c[1], b: c[2] })
}

fn press_light(v: Option<&Value>) -> Result<Option<KeyPressLight>, String> {
    let Some(v) = v.filter(|v| !v.is_null()) else { return Ok(None) };
    let mode = match v.get("mode").and_then(|m| m.as_str()) {
        Some("toggle") => PressMode::Toggle,
        Some("held") => PressMode::Held,
        _ => return Err("a press light's mode is held or toggle".into()),
    };
    Ok(Some(KeyPressLight { mode, color: rgb(v.get("color"))? }))
}

fn command(app: &App, c: &Value) -> Result<(), String> {
    let cmd = c.get("cmd").and_then(|v| v.as_str()).unwrap_or("");
    let num = || c.get("v").and_then(|v| v.as_f64()).ok_or("missing v".to_string());
    let int = |k: &str| c.get(k).and_then(|v| v.as_i64());
    let text = |k: &str| c.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    // the page's "both rows" is null; the core links the rows itself when they're linked
    let rows = |r: Option<i64>| -> Vec<u8> { r.map_or(vec![0, 1], |r| vec![r.clamp(0, 1) as u8]) };
    match cmd {
        "stop" => app.stop("Stop button"),
        "resume" => {
            app.send(Command::ResumeForce);
            log("force: resumed (it ramps back in)");
        }
        "follow_ratio" => app.send(Command::SetFollowSimTrimRatio { ratio: num()?.clamp(0.0, 1.0) }),
        // motor temperature limits, °C (the core falls back to 45/55/60 if they're out of order)
        "thermal" => {
            let n = |k: &str| c.get(k).and_then(|v| v.as_f64()).ok_or(format!("missing {k}"));
            let limits = ThermalLimits { full_below: n("full_below")?, half_at: n("half_at")?, stop_at: n("stop_at")? };
            app.send(Command::SetThermal { limits });
        }
        "record" => app.send(Command::SetRecording { on: c.get("on").and_then(|v| v.as_bool()).unwrap_or(false) }),
        "show_recordings" => {
            use std::os::windows::process::CommandExt;
            if let Some(dir) = RECORDINGS.get() {
                let _ = std::fs::create_dir_all(dir);
                let _ = std::process::Command::new("explorer.exe").arg(dir).creation_flags(0x0800_0000).spawn();
            }
        }
        "strength" => {
            let mut f = app.core.config().feel;
            f.strength = num()?.clamp(0.0, 1.0);
            app.send(Command::SetFeel { feel: f });
        }
        "toggle" => {
            let key = text("key");
            let c = app.core.config();
            let (flag, on) = match key.as_str() {
                "feel_sim" => (Flag::FeelSim, !c.feel_sim),
                "ap_moves_stick" => (Flag::ApMovesStick, !c.ap_moves_stick),
                "follow_sim_trim" => (Flag::FollowSimTrim, !c.follow_sim_trim),
                "travel_shrink" => (Flag::TravelShrink, !c.travel_shrink),
                "send_stick" => (Flag::SendStick, !c.send_stick),
                "thumb_as_hat" => (Flag::ThumbAsHat, !c.thumb_as_hat),
                "dyn_pressure" => (Flag::DynPressure, !c.dyn_pressure),
                "bindings_on" => (Flag::BindingsOn, !c.bindings_on),
                _ => return Err(format!("unknown toggle {key}")),
            };
            app.send(Command::SetFlag { flag, on });
        }
        "profile" => app.send(Command::PickAircraft { id: c.get("id").and_then(|v| v.as_str()).unwrap_or("other").into() }),
        "feel" => {
            let key = text("key");
            let v = num()?.clamp(0.0, 1.0);
            let mut f = app.core.config().sim_feel;
            match key.as_str() {
                "centring" => f.centring = v,
                "speed_weight" => f.speed_weight = v,
                "g_weight" => f.g_weight = v,
                "roll_share" => f.roll_share = v,
                "turbulence" => f.turbulence = v,
                "buffet" => f.buffet = v,
                "ground" => f.ground = v,
                "engine" => f.engine = v,
                "systems" => f.systems = v,
                _ => return Err(format!("unknown feel {key}")),
            }
            app.send(Command::SetSimFeel { feel: f });
        }
        "reset_feel" => app.send(Command::ResetAircraftFeel),

        // ---- the base's own settings (serial) ----
        "base_set" => {
            let p = base_param(&text("key")).ok_or("unknown setting")?;
            // the gate has its own buttons (Stop and Resume), so Resume can't be skipped past by a slider
            if p == BaseParam::ForceGate {
                return Err("use Stop and Resume for the gate".into());
            }
            app.send(Command::SetBase { param: p, value: num()?.round() as i32 });
        }
        "base_restore" => app.send(Command::RestoreBase),
        "base_rest_reset" => {
            app.send(Command::SetBase { param: BaseParam::RestRoll, value: 100 });
            app.send(Command::SetBase { param: BaseParam::RestPitch, value: 100 });
        }
        "calibrate" => {
            if c.get("sure").and_then(|v| v.as_bool()) != Some(true) {
                return Err("calibration needs sure: true".into());
            }
            app.send(Command::CalibrateMotor);
        }
        "read_lights" => app.send(Command::ReadLights),
        "key_color" => {
            let n = int("n").ok_or("missing n")? as u8;
            app.send(Command::SetKeyColor { button: n, color: rgb(c.get("rgb"))? });
        }
        "all_keys" => app.send(Command::SetAllKeys { color: rgb(c.get("rgb"))? }),
        "row_effect" => {
            let e = RowEffect::from_raw(num()? as i32).ok_or("unknown effect")?;
            for row in rows(int("row")) {
                app.send(Command::SetRowEffect { row, effect: e });
            }
        }
        "row_brightness" => {
            let v = num()? as i32;
            for row in rows(int("row")) {
                app.send(Command::SetRowBrightness { row, value: v });
            }
        }
        "grip" => {
            let part = int("part").ok_or("missing part")? as u8;
            let l = c.get("light").ok_or("missing light")?;
            let n = |k: &str| l.get(k).and_then(|v| v.as_u64()).unwrap_or(0).min(255) as u8;
            let light = GripLight { color: rgb(l.get("color"))?, brightness: n("brightness"), effect: n("effect"), source: n("source") };
            app.send(Command::SetGrip { part, light });
        }
        "press_light" => {
            let n = int("n").ok_or("missing n")? as u8;
            app.send(Command::SetPressLight { button: n, light: press_light(c.get("light"))? });
        }
        "ap_light" => {
            let n = int("n").map(|n| n as u8).filter(|n| (1..=8).contains(n));
            app.send(Command::SetSimApButton { button: n });
        }

        // ---- buttons ----
        "map_base" => {
            let n = int("n").ok_or("missing n")?;
            app.send(Command::SetInput { key: format!("base{n}"), id: int("id").map(|i| i as u32) });
        }
        // the teach pass: a physical control is this button (or forget it); base buttons also drive their lights
        "input_map" => {
            let key = text("key");
            if key.is_empty() || key.len() > 24 {
                return Err("bad control".into());
            }
            app.send(Command::SetInput { key, id: int("id").map(|i| i as u32) });
        }
        "name" => {
            let id = int("id").ok_or("missing id")? as u32;
            let n: String = text("name").trim().chars().take(40).collect();
            app.send(Command::SetButtonName { id, name: n });
        }
        "bind" => {
            let id = int("id").ok_or("missing id")? as u32;
            let a = match c.get("action").filter(|a| !a.is_null()) {
                None => Action::Joystick,
                Some(a) => settings::windows_action(a).ok_or("unknown action")?,
            };
            if let Action::Sim { event, .. } = &a {
                if !trim_sims::EVENTS.contains(&event.as_str()) {
                    return Err(format!("{event} isn't a sim event Trim sends"));
                }
            }
            app.send(Command::SetAction { profile: app.everywhere(), id, action: a });
        }

        // ---- the flight deck ----
        "sim" => app.send(Command::SimEvent { name: text("e"), value: int("v").unwrap_or(0) }),
        "deck" => open_page("deck", "1400,880"),
        "quit" => {
            log("trim: quit");
            app.core.shutdown();
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                std::process::exit(0);
            });
        }
        _ => return Err(format!("unknown command {cmd}")),
    }
    Ok(())
}

/// The window's type (Inter and JetBrains Mono, the nearest open faces to the Mac's SF Pro and SF Mono), built in.
fn font(bytes: &'static [u8]) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    tiny_http::Response::from_data(bytes.to_vec())
        .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"font/woff2"[..]).unwrap())
        .with_header(tiny_http::Header::from_bytes(&b"Cache-Control"[..], &b"max-age=31536000"[..]).unwrap())
}

fn serve(app: Arc<App>, server: tiny_http::Server) {
    let html = include_str!("ui.html");
    let deck_html = include_str!("deck.html");
    for mut req in server.incoming_requests() {
        let url = req.url().to_string();
        let json_header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
        let html_header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
        let resp = match (req.method(), url.as_str()) {
            (tiny_http::Method::Get, "/") => tiny_http::Response::from_string(html).with_header(html_header),
            (tiny_http::Method::Get, "/deck") => tiny_http::Response::from_string(deck_html).with_header(html_header),
            (tiny_http::Method::Get, "/state") => tiny_http::Response::from_string(state_json(&app).to_string()).with_header(json_header),
            // the Force page's live graph, polled at 30 Hz while the page is open
            (tiny_http::Method::Get, "/trace") => {
                let t = app.core.force_trace();
                let sources: Vec<Value> = t.sources.iter().map(|s| json!({"name": s.name, "x": s.x, "y": s.y})).collect();
                tiny_http::Response::from_string(json!({"period": t.period, "roll": t.roll, "pitch": t.pitch, "sources": sources}).to_string())
                    .with_header(json_header)
            }
            (tiny_http::Method::Get, "/deck/state") => tiny_http::Response::from_string(deck(&app).0.to_string()).with_header(json_header),
            (tiny_http::Method::Get, "/deck/route") => tiny_http::Response::from_string(deck(&app).1.to_string()).with_header(json_header),
            (tiny_http::Method::Get, "/fonts/inter.woff2") => font(include_bytes!("../assets/fonts/inter-latin.woff2")),
            (tiny_http::Method::Get, "/fonts/mono.woff2") => font(include_bytes!("../assets/fonts/jetbrains-mono-latin.woff2")),
            (tiny_http::Method::Get, "/meta") => tiny_http::Response::from_string(
                json!({"events": trim_sims::EVENTS, "version": env!("CARGO_PKG_VERSION")}).to_string(),
            )
            .with_header(json_header),
            (tiny_http::Method::Post, "/cmd") => {
                let mut body = String::new();
                let _ = std::io::Read::read_to_string(req.as_reader(), &mut body);
                let r = serde_json::from_str::<Value>(&body).map_err(|e| e.to_string()).and_then(|c| command(&app, &c));
                match r {
                    Ok(()) => tiny_http::Response::from_string("{\"ok\":true}").with_header(json_header),
                    Err(e) => tiny_http::Response::from_string(json!({"ok": false, "error": e}).to_string())
                        .with_header(json_header)
                        .with_status_code(400),
                }
            }
            _ => tiny_http::Response::from_string("not found").with_status_code(404),
        };
        let _ = req.respond(resp);
    }
}

fn main() {
    // one Trim at a time: if the port is taken, Trim is already running, so just show its window
    let server = match tiny_http::Server::http(("127.0.0.1", PORT)) {
        Ok(s) => s,
        Err(_) => {
            open_window();
            return;
        }
    };
    log(&format!("trim: started (version {})", env!("CARGO_PKG_VERSION")));

    let fake = std::env::var("TRIM_FAKE_BASE").as_deref() == Ok("1");
    let local = data_dir("LOCALAPPDATA");
    let roaming = data_dir("APPDATA");
    let (data, logs) = if fake { (roaming.join("fake-base"), local.join("fake-base")) } else { (roaming.join("core"), local.clone()) };
    // checked before the core starts, so Trim never resets the base under a DCS that was already running
    let dcs = !fake && host::dcs_running();
    if dcs {
        log("dcs: running at start (DCS drives the base's force)");
    }
    let _ = RECORDINGS.set(logs.join("recordings"));
    let config = CoreConfig {
        data_dir: data.display().to_string(),
        log_dir: logs.display().to_string(),
        fake_base: fake,
        link: if fake { LinkKind::Off } else { LinkKind::Local },
        mac_defaults_json: None,
        // the settings this app kept before trim-core, imported the first time
        windows_settings_json: if fake { None } else { std::fs::read_to_string(roaming.join("settings.json")).ok() },
        handed_over: dcs,
    };
    let core = Core::new(config, Arc::new(host::WinHost));
    let app = Arc::new(App { core, dcs: std::sync::atomic::AtomicBool::new(dcs) });

    // a crash never leaves force on
    {
        let core = app.core.clone();
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            core.command(Command::StopForce);
            log(&format!("trim: panic: {info}"));
            prev(info);
        }));
    }
    hotkey_thread(app.clone());
    if !fake {
        dcs_thread(app.clone());
    }
    if !std::env::args().any(|a| a == "--no-window") {
        open_window();
    }
    serve(app, server);
}
