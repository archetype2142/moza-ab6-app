//! Trim for Windows: the MOZA AB6 + MHG plugged into the PC, its force driven straight from Microsoft Flight
//! Simulator. MSFS reads the stick itself as an ordinary joystick (bind it in MSFS's Controls); Trim reads the
//! same stick and the sim (SimConnect), and pushes the base's motors through its USB force reports.
//!
//! Threads: hid (the base, ~1000 reports a second), simconnect (MSFS), force (100 Hz: the model and the
//! stream), hotkey (Ctrl+. stops all force anywhere), http (the window: a page on 127.0.0.1, opened as an
//! Edge app window).

#![windows_subsystem = "windows"]

mod dcs;
mod feel;
mod ffb;
mod force;
mod hid;
mod sim;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const PORT: u16 = 47620;

// ---- log ----------------------------------------------------------------------------------------------------

fn data_dir(env: &str) -> std::path::PathBuf {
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

// ---- settings -----------------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
struct Settings {
    /// Trim's effects strength, 0…1 (the Mac's FeelSettings.strength)
    strength: f64,
    feel_sim: bool,
    ap_moves_stick: bool,
    aircraft: String,
    tuned: HashMap<String, feel::SimFeel>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { strength: 0.35, feel_sim: true, ap_moves_stick: true, aircraft: "other".into(), tuned: HashMap::new() }
    }
}

fn settings_path() -> std::path::PathBuf {
    data_dir("APPDATA").join("settings.json")
}

fn load_settings() -> Settings {
    std::fs::read(settings_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_settings(s: &Settings) {
    if let Ok(b) = serde_json::to_vec_pretty(s) {
        let _ = std::fs::write(settings_path(), b);
    }
}

// ---- the app ------------------------------------------------------------------------------------------------

#[derive(Default)]
struct SimState {
    latest: Option<force::SimData>,
    latest_at: Option<Instant>,
    status: String,
    efb: Option<Value>,
    packets: u64,
}

struct App {
    started: Instant,
    stick: Arc<hid::Stick>,
    ffb: Arc<ffb::Ffb>,
    dcs: Arc<dcs::Dcs>,
    sim: Mutex<SimState>,
    settings: Mutex<Settings>,
    /// Ctrl+. or Stop: no force until Resume.
    stopped: AtomicBool,
    picked_by_hand: AtomicBool,
    readout: Mutex<force::ForceReadout>,
    reports_per_s: Mutex<f64>,
}

static APP: OnceLock<Arc<App>> = OnceLock::new();

impl App {
    fn stop(&self, why: &str) {
        self.stopped.store(true, Ordering::SeqCst);
        self.ffb.stop_all();
        log(&format!("force: stopped ({why})"));
    }

    fn resume(&self) {
        self.stopped.store(false, Ordering::SeqCst);
        log("force: resumed (it ramps back in)");
    }

    fn feel(&self) -> feel::SimFeel {
        let s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        s.tuned.get(&s.aircraft).copied().unwrap_or(feel::find(&s.aircraft).feel)
    }

    fn pick(&self, id: &str, by_hand: bool) {
        let p = feel::find(id);
        let mut s = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        self.picked_by_hand.store(by_hand, Ordering::SeqCst);
        if s.aircraft != p.id {
            s.aircraft = p.id.to_string();
            save_settings(&s);
            log(&format!("profile: {} ({})", p.name, if by_hand { "picked" } else { "from the aircraft" }));
        }
    }
}

/// The 100 Hz force loop.
fn force_loop(app: Arc<App>) {
    let mut model = force::Model::new();
    let mut last = Instant::now();
    let mut last_title = String::new();
    let mut dump_at = Instant::now();
    let mut streaming = false;
    let mut count_at = Instant::now();
    let mut last_reports = 0u64;
    loop {
        std::thread::sleep(Duration::from_millis(10));
        let now_i = Instant::now();
        let dt = now_i.duration_since(last).as_secs_f64();
        last = now_i;
        let now = now_i.duration_since(app.started).as_secs_f64();

        let (data, fresh) = {
            let s = app.sim.lock().unwrap_or_else(|e| e.into_inner());
            (s.latest.clone(), s.latest_at.map(|t| t.elapsed() < Duration::from_millis(600)).unwrap_or(false))
        };
        // a new aircraft picks its profile (a hand-picked one stays until the aircraft changes)
        if let Some(d) = &data {
            if !d.title.is_empty() && d.title != last_title {
                last_title = d.title.clone();
                app.pick(feel::matching(&d.title, d.engine_type).id, false);
            }
        }
        let feel = app.feel();
        let (feel_sim, ap_moves, strength) = {
            let s = app.settings.lock().unwrap_or_else(|e| e.into_inner());
            (s.feel_sim, s.ap_moves_stick, s.strength)
        };
        let connected = app.stick.connected.load(Ordering::SeqCst);
        let stopped = app.stopped.load(Ordering::SeqCst);
        // DCS drives the base itself (DirectInput): hand it over while DCS runs, take it back when DCS exits
        let dcs = app.dcs.running();
        if dcs && !app.ffb.handed_over() {
            app.ffb.hand_over();
            streaming = false;
            log("force: handed to DCS");
        } else if !dcs && app.ffb.handed_over() {
            app.ffb.take_back();
            log("force: DCS closed; Trim drives force again (it ramps back in)");
        }
        let force_ok = connected && !stopped && !dcs;
        let st = app.stick.state();
        let stick = [st.normalized(0), st.normalized(1)];

        let out = model.tick(now, dt, stick, data.as_ref().map(|d| (d, fresh)), &feel, feel_sim, ap_moves, force_ok);
        if out.wants_force && force_ok && !app.ffb.enabled() {
            app.ffb.enable(strength);
            log("force: on (live MSFS)");
        }
        app.ffb.set_strength(strength);
        match out.push {
            Some(p) if force_ok => {
                app.ffb.stream(p[0], p[1]);
                streaming = true;
            }
            _ => {
                if streaming {
                    app.ffb.end_stream();
                    streaming = false;
                }
            }
        }
        *app.readout.lock().unwrap_or_else(|e| e.into_inner()) = model.readout.clone();

        if count_at.elapsed() >= Duration::from_secs(1) {
            let r = app.stick.reports.load(Ordering::Relaxed);
            *app.reports_per_s.lock().unwrap_or_else(|e| e.into_inner()) = (r - last_reports) as f64 / count_at.elapsed().as_secs_f64();
            last_reports = r;
            count_at = Instant::now();
        }
        // once a second while live: the numbers behind the force, for checking a flight afterwards
        if model.live_now && dump_at.elapsed() >= Duration::from_secs(1) {
            dump_at = Instant::now();
            let r = &model.readout;
            let mut lines = vec![clock()];
            if let Some(d) = &data {
                lines.push(format!("{} | ias {:.0} g {:.2} aoa {:.1}/{:.1} stall {} gnd {} ap {} elev {:.3} ail {:.3} rpm {:.0} n1 {:.1} thr {:.2}",
                    d.title, d.ias, d.g, d.aoa, d.stall_aoa, d.stall_warning, d.on_ground, d.autopilot, d.elevator, d.aileron, d.rpm, d.n1, d.throttle));
            }
            lines.push(format!("stick {:+.3},{:+.3} envelope {:.2} ap flying {} buffet {:.2} turb {:.2}", stick[0], stick[1], r.envelope, r.ap_flying, r.buffet, r.turbulence));
            for (k, v) in &r.parts {
                lines.push(format!("{k}: x {:+.3} y {:+.3}", v[0], v[1]));
            }
            let f = app.ffb.status();
            lines.push(format!("ffb: on {} streaming {} blocks {:?} sent {:?} sends {} failures {} error {}", f.enabled, f.streaming, f.blocks, f.sent, f.sends, f.failures, f.error.unwrap_or_else(|| "none".into())));
            let _ = std::fs::write(data_dir("LOCALAPPDATA").join("msfs-force.txt"), lines.join("\n") + "\n");
        }
    }
}

// ---- Ctrl+. ---------------------------------------------------------------------------------------------------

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

// ---- the window ---------------------------------------------------------------------------------------------

fn open_window() {
    use std::os::windows::process::CommandExt;
    let url = format!("http://127.0.0.1:{PORT}/");
    // an Edge app window: no tabs or address bar; falls back to the default browser
    let ok = std::process::Command::new("cmd")
        .args(["/c", "start", "", "msedge", &format!("--app={url}"), "--window-size=560,820"])
        .creation_flags(0x0800_0000)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        let _ = std::process::Command::new("cmd").args(["/c", "start", "", &url]).creation_flags(0x0800_0000).status();
    }
}

fn state_json(app: &App) -> Value {
    let s = app.settings.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let p = feel::find(&s.aircraft);
    let feel = s.tuned.get(&s.aircraft).copied().unwrap_or(p.feel);
    let sim = app.sim.lock().unwrap_or_else(|e| e.into_inner());
    let age = sim.latest_at.map(|t| t.elapsed().as_secs_f64());
    let r = app.readout.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let st = app.stick.state();
    json!({
        "base": {
            "connected": app.stick.connected.load(Ordering::SeqCst),
            "name": app.stick.name.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            "reports_per_s": *app.reports_per_s.lock().unwrap_or_else(|e| e.into_inner()),
            "axes": st.axes.iter().enumerate().map(|(i, _)| st.normalized(i)).collect::<Vec<_>>(),
            "buttons": (0..128).filter(|n| st.buttons & (1u128 << n) != 0).map(|n| n + 1).collect::<Vec<_>>(),
            "hat": st.hat,
        },
        "sim": {
            "status": sim.status,
            "age": age,
            "packets": sim.packets,
            "title": sim.latest.as_ref().map(|d| d.title.clone()),
            "ias": sim.latest.as_ref().map(|d| d.ias),
            "g": sim.latest.as_ref().map(|d| d.g),
            "ap": sim.latest.as_ref().map(|d| d.autopilot),
            "on_ground": sim.latest.as_ref().map(|d| d.on_ground),
            "efb": sim.efb,
        },
        "dcs": app.dcs.status(),
        "force": {
            "dcs": app.ffb.handed_over(),
            "stopped": app.stopped.load(Ordering::SeqCst),
            "strength": s.strength,
            "feel_sim": s.feel_sim,
            "ap_moves_stick": s.ap_moves_stick,
            "readout": r,
            "ffb": app.ffb.status(),
        },
        "profile": {
            "id": p.id, "name": p.name, "detail": p.detail,
            "picked": app.picked_by_hand.load(Ordering::SeqCst),
            "tuned": s.tuned.get(p.id).map(|t| *t != p.feel).unwrap_or(false),
            "feel": feel,
            "list": feel::PROFILES.iter().map(|p| json!({"id": p.id, "name": p.name})).collect::<Vec<_>>(),
        },
    })
}

fn command(app: &App, c: &Value) -> Result<(), String> {
    let cmd = c.get("cmd").and_then(|v| v.as_str()).unwrap_or("");
    let num = || c.get("v").and_then(|v| v.as_f64()).ok_or("missing v".to_string());
    match cmd {
        "stop" => app.stop("Stop button"),
        "resume" => app.resume(),
        "strength" => {
            let mut s = app.settings.lock().unwrap_or_else(|e| e.into_inner());
            s.strength = num()?.clamp(0.0, 1.0);
            save_settings(&s);
        }
        "toggle" => {
            let key = c.get("key").and_then(|v| v.as_str()).unwrap_or("");
            let mut s = app.settings.lock().unwrap_or_else(|e| e.into_inner());
            match key {
                "feel_sim" => s.feel_sim = !s.feel_sim,
                "ap_moves_stick" => s.ap_moves_stick = !s.ap_moves_stick,
                _ => return Err(format!("unknown toggle {key}")),
            }
            save_settings(&s);
        }
        "profile" => app.pick(c.get("id").and_then(|v| v.as_str()).unwrap_or("other"), true),
        "feel" => {
            let key = c.get("key").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let v = num()?.clamp(0.0, 1.0);
            let mut s = app.settings.lock().unwrap_or_else(|e| e.into_inner());
            let id = s.aircraft.clone();
            let mut f = s.tuned.get(&id).copied().unwrap_or(feel::find(&id).feel);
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
            s.tuned.insert(id, f);
            save_settings(&s);
        }
        "reset_feel" => {
            let mut s = app.settings.lock().unwrap_or_else(|e| e.into_inner());
            let id = s.aircraft.clone();
            s.tuned.remove(&id);
            save_settings(&s);
        }
        "quit" => {
            app.ffb.stop_all();
            log("trim: quit");
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                std::process::exit(0);
            });
        }
        _ => return Err(format!("unknown command {cmd}")),
    }
    Ok(())
}

fn serve(app: Arc<App>, server: tiny_http::Server) {
    let html = include_str!("ui.html");
    for mut req in server.incoming_requests() {
        let url = req.url().to_string();
        let json_header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
        let resp = match (req.method(), url.as_str()) {
            (tiny_http::Method::Get, "/") => tiny_http::Response::from_string(html)
                .with_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap()),
            (tiny_http::Method::Get, "/state") => tiny_http::Response::from_string(state_json(&app).to_string()).with_header(json_header),
            (tiny_http::Method::Post, "/cmd") => {
                let mut body = String::new();
                let _ = std::io::Read::read_to_string(req.as_reader(), &mut body);
                let r = serde_json::from_str::<Value>(&body).map_err(|e| e.to_string()).and_then(|c| command(&app, &c));
                match r {
                    Ok(()) => tiny_http::Response::from_string("{\"ok\":true}").with_header(json_header),
                    Err(e) => tiny_http::Response::from_string(json!({"ok": false, "error": e}).to_string()).with_header(json_header).with_status_code(400),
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

    let stick = hid::Stick::new();
    let ffb = ffb::Ffb::new(stick.clone());
    let app = Arc::new(App {
        started: Instant::now(),
        stick: stick.clone(),
        ffb: ffb.clone(),
        dcs: dcs::Dcs::start(),
        sim: Mutex::new(SimState { status: "starting".into(), ..Default::default() }),
        settings: Mutex::new(load_settings()),
        stopped: AtomicBool::new(false),
        picked_by_hand: AtomicBool::new(false),
        readout: Mutex::new(force::ForceReadout::default()),
        reports_per_s: Mutex::new(0.0),
    });
    let _ = APP.set(app.clone());

    // a crash never leaves force on
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(a) = APP.get() {
            a.ffb.stop_all();
        }
        log(&format!("trim: panic: {info}"));
        prev(info);
    }));

    {
        let ffb = ffb.clone();
        stick.start(move |up| {
            if !up {
                ffb.forget();
            }
        });
    }
    {
        let app = app.clone();
        sim::listen(Box::new(move |s: &str| {
            let Ok(v) = serde_json::from_str::<Value>(s) else { return };
            let mut st = app.sim.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(simv) = v.get("sim") {
                if let Some(d) = force::SimData::from(simv) {
                    st.latest = Some(d);
                    st.latest_at = Some(Instant::now());
                    st.packets += 1;
                    st.status = "connected".into();
                } else if let Some(s) = simv.get("st").and_then(|x| x.as_str()) {
                    st.status = s.to_string();
                }
            }
            if let Some(e) = v.get("efb") {
                st.efb = Some(e.clone());
            }
        }));
    }
    hotkey_thread(app.clone());
    {
        let app = app.clone();
        std::thread::Builder::new().name("force".into()).spawn(move || force_loop(app)).ok();
    }
    if !std::env::args().any(|a| a == "--no-window") {
        open_window();
    }
    serve(app, server);
}
