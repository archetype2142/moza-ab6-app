//! The running app minus screens (docs/core-plan.md §2 trim-core): the input loop, state, settings store, the
//! button, light and aircraft engines, the force log, and every command a screen can give. The only crate the UIs
//! talk to: `Core::new`, `snapshot()` (polled at display rate), `config()` (when `config_rev` changes) and
//! `command()`. UniFFI exports all of it for Swift (`--features ffi`); Windows uses it as plain Rust.

pub use trim_base as base;
pub use trim_feel as feel;
pub use trim_link as link;
pub use trim_proto as proto;

pub mod aircraft;
pub mod api;
mod base_adapter;
pub mod bindings;
pub mod device;
pub mod forcelog;
mod inner;
mod runloop;
pub mod recorder;
pub mod settings;
pub mod shifter;
mod state;
pub mod teach;
pub mod thumbhat;
pub mod trimfollow;
pub mod travel;
pub mod twist;
pub mod types;
mod writer;

pub use api::*;
pub use types::*;

use device::{Device, FakeDevice};
use inner::Inner;
use settings::{Settings, Store};
use state::State;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(feature = "ffi")]
uniffi::setup_scaffolding!("trim_core");

// ---- log ------------------------------------------------------------------------------------------------------

static LOG_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

/// One line in trim-core.log (in the log folder), kept under 4 MB.
pub fn log(s: &str) {
    let Some(p) = LOG_PATH.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
    if std::fs::metadata(&p).map(|m| m.len() > 4 << 20).unwrap_or(false) {
        let _ = std::fs::rename(&p, p.with_extension("old.log"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
        use std::io::Write;
        let _ = writeln!(f, "{} {s}", clock());
    }
}

/// "2026-12-20 17:04:05 +0000", as Swift's Date().description writes it.
pub fn clock() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} +0000", rem / 3600, rem % 3600 / 60, rem % 60)
}

// ---- the core -------------------------------------------------------------------------------------------------

#[cfg_attr(feature = "ffi", derive(uniffi::Object))]
pub struct Core {
    inner: Arc<Inner>,
    link_kind: LinkKind,
}

impl Core {
    /// Starts the core on a device of the caller's choosing (tests, and the adapter to trim-base).
    pub fn with_device(config: CoreConfig, host: Arc<dyn Host>, device: Arc<dyn Device>) -> Arc<Core> {
        Self::start(config, host, device, None)
    }

    /// Starts the core on a device and a link of the caller's choosing (tests: a sim that's scripted, a PC that
    /// records what it's sent). `config.link` is ignored.
    pub fn with_link(config: CoreConfig, host: Arc<dyn Host>, device: Arc<dyn Device>,
                     link: Box<dyn trim_link::Link + Send>) -> Arc<Core> {
        Self::start(config, host, device, Some(link))
    }

    fn start(config: CoreConfig, host: Arc<dyn Host>, device: Arc<dyn Device>,
             given: Option<Box<dyn trim_link::Link + Send>>) -> Arc<Core> {
        let data_dir = PathBuf::from(&config.data_dir);
        let log_dir = PathBuf::from(&config.log_dir);
        let _ = std::fs::create_dir_all(&log_dir);
        *LOG_PATH.lock().unwrap_or_else(|e| e.into_inner()) = Some(log_dir.join("trim-core.log"));
        let store = Store::new(&data_dir);
        let valid = teach::teach_order();
        let mut settings = match store.load() {
            Some(s) => s,
            None => {
                let mut s = Settings::default();
                if let Some(j) = config.mac_defaults_json.as_deref().and_then(|j| serde_json::from_str(j).ok()) {
                    s = settings::import_mac(&j);
                    log("settings: imported the Mac app's UserDefaults");
                } else if let Some(j) = config.windows_settings_json.as_deref().and_then(|j| serde_json::from_str(j).ok()) {
                    s = settings::import_windows(&j);
                    log("settings: imported the Windows app's settings");
                }
                s.imported_mac = true;
                s
            }
        };
        settings.normalize(&valid);
        let fresh = !store.exists();
        let inner = Arc::new(Inner {
            state: Mutex::new({
                let mut st = State::new(settings);
                st.handed_over = config.handed_over;
                st
            }),
            device,
            host,
            writer: writer::Writer::start("trim writer"),
            store,
            log_dir,
            started: Instant::now(),
            stop: AtomicBool::new(false),
            outbox: Mutex::new(vec![]),
            macros: Mutex::new(None),
            twist_before: Mutex::new(None),
        });
        if fresh {
            inner.lock().dirty = true;
            inner.save_now();
        }
        log(&format!("trim-core: started (link {:?}, fake base {})", config.link, config.fake_base));
        // macros play on their own thread, so a long one never holds up the stick
        let (tx, rx) = std::sync::mpsc::channel::<Vec<MacroStep>>();
        *inner.macros.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        let host = inner.host.clone();
        let _ = std::thread::Builder::new().name("trim macros".into()).spawn(move || {
            for steps in rx {
                for st in steps {
                    host.key(st.key.code, st.key.mods, true);
                    std::thread::sleep(Duration::from_millis(st.hold_ms.max(10) as u64));
                    host.key(st.key.code, st.key.mods, false);
                    std::thread::sleep(Duration::from_millis(st.gap_ms as u64));
                }
            }
        });
        let kind = config.link;
        let me = inner.clone();
        let _ = std::thread::Builder::new().name("trim loop".into()).spawn(move || {
            let link = match given {
                Some(l) => Some(l as Box<dyn trim_link::Link>),
                None => open_link(kind),
            };
            runloop::run(me, link)
        });
        Arc::new(Core { inner, link_kind: kind })
    }

}

fn open_link(kind: LinkKind) -> Option<Box<dyn trim_link::Link>> {
    trim_sims::set_logger(log);
    let r = std::panic::catch_unwind(|| -> Result<Box<dyn trim_link::Link>, String> {
        match kind {
            LinkKind::Off => Err("no link".into()),
            LinkKind::Remote => trim_link::Remote::bind().map(|r| Box::new(r) as Box<dyn trim_link::Link>).map_err(|e| e.to_string()),
            LinkKind::Local => Ok(Box::new(trim_link::Local::new())),
        }
    });
    match r {
        Ok(Ok(l)) => Some(l),
        Ok(Err(e)) => {
            log(&format!("link: none ({e})"));
            None
        }
        Err(_) => {
            log("link: not built yet (trim-link panicked)");
            None
        }
    }
}

/// The real base (trim-base); `fake_base` (TRIM_FAKE_BASE=1, tests) never touches hardware.
fn open_device(fake: bool) -> Arc<dyn Device> {
    if fake {
        Arc::new(FakeDevice::new())
    } else {
        base_adapter::BaseDevice::start()
    }
}

#[cfg_attr(feature = "ffi", uniffi::export)]
impl Core {
    #[cfg_attr(feature = "ffi", uniffi::constructor)]
    pub fn new(config: CoreConfig, host: Arc<dyn Host>) -> Arc<Core> {
        let device = open_device(config.fake_base);
        Core::with_device(config, host, device)
    }

    pub fn command(&self, c: Command) {
        self.inner.command(c);
    }

    /// The settings as the Swift-only Mac app's UserDefaults keys (one JSON object; Data values as JSON text), for the
    /// Mac app to write back, so a Swift-only build started later sees today's settings.
    pub fn mac_defaults(&self) -> String {
        settings::export_mac(&self.inner.lock().settings).to_string()
    }

    /// Stops the loop and all force, and saves.
    pub fn shutdown(&self) {
        self.inner.stop_effects();
        self.inner.stop.store(true, Ordering::SeqCst);
        self.inner.writer.stop();
        self.inner.save_now();
        log("trim-core: stopped");
    }

    pub fn config(&self) -> Config {
        let s = self.inner.lock();
        let st = &s.settings;
        Config {
            rev: s.config_rev,
            button_names: st.button_names.clone(),
            axis_names: st.axis_names.clone(),
            input_map: st.input_map.clone(),
            profiles: st.profiles.clone(),
            bindings_on: st.bindings_on,
            feel: st.feel.clone(),
            sim_feel: aircraft::feel_for(st, &st.aircraft),
            aircraft: st.aircraft.clone(),
            aircraft_picked: s.aircraft.picked,
            aircraft_tuned: aircraft::is_tuned(st),
            aircraft_choices: aircraft::choices(),
            feel_sim: st.feel_sim,
            send_stick: st.send_stick,
            ap_moves_stick: st.ap_moves_stick,
            levers_to_sim: st.levers_to_sim,
            reverse_slider: st.reverse_slider,
            reverse_dial: st.reverse_dial,
            sim_ap_button: st.sim_ap_button,
            twist_deadzone: st.twist_deadzone,
            travel: st.travel.clone(),
            key_press_lights: st.key_press_lights.clone(),
            rows_linked: st.rows_linked,
            fly_sound: st.fly_sound,
            thumb_as_hat: st.thumb_as_hat,
            follow_sim_trim: st.follow_sim_trim,
            follow_sim_trim_ratio: st.follow_sim_trim_ratio,
            dyn_pressure: st.dyn_pressure,
            travel_shrink: st.travel_shrink,
            teach_order: teach::teach_order(),
            sim_events: trim_sims::EVENTS.iter().map(|e| e.to_string()).collect(),
            settings_path: self.inner.store.path.display().to_string(),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let now = self.inner.now();
        let s = self.inner.lock();
        let base = |m: &std::collections::HashMap<BaseParam, i32>| {
            let mut v: Vec<BaseValue> = m.iter().map(|(p, v)| BaseValue { param: *p, value: *v }).collect();
            v.sort_by_key(|b| b.param);
            v
        };
        let original: std::collections::HashMap<BaseParam, i32> =
            s.settings.base_original.iter().filter_map(|(k, v)| Some((BaseParam::from_key(k)?, *v))).collect();
        let fresh = s.sim.fresh(now);
        let sim = &s.sim;
        let status = if fresh {
            if sim.latest.as_ref().is_some_and(trim_feel::in_menu) { "MSFS is in the menus." } else { "Live from MSFS." }.to_string()
        } else if let Some((h, at)) = sim.host_status.as_ref().filter(|(_, at)| now - at < 6.0) {
            let _ = at;
            format!("The PC says: {h}.")
        } else if sim.ever {
            format!("No flight data for {} s. Paused, or PC Viewer closed?", (now - sim.latest_at) as i64)
        } else if self.link_kind == LinkKind::Off {
            "No sim link in this build.".into()
        } else {
            "No flight data yet. It comes from the PC through PC Viewer: open the PC's screen there with MSFS running.".into()
        };
        Snapshot {
            now,
            config_rev: s.config_rev,
            connected: s.connected,
            product: s.product.clone(),
            reports_per_sec: s.reports_per_sec,
            stick: (&s.stick).into(),
            raw_x: s.raw_xy[0],
            raw_y: s.raw_xy[1],
            axis_range: s.axis_range.iter().map(|r| r.map(|(lo, hi)| AxisRange { lo, hi })).collect(),
            last_press: s.last_press.clone(),
            known_buttons: s.settings.known_buttons.clone(),
            teach_index: s.teach.index.map(|i| i as u32),
            teach_only: s.teach.only.clone(),
            teach_note: s.teach.note.clone(),
            active_profile: s.active_profile.clone(),
            last_app_id: s.last_app.as_ref().map(|a| a.0.clone()),
            last_app_name: s.last_app.as_ref().map(|a| a.1.clone()),
            force_on: s.force_on,
            force_halted: s.halted(),
            handed_over: s.handed_over,
            ffb: s.ffb.clone(),
            recording: s.recorder.as_ref().map(|r| r.file.display().to_string()),
            force_error: s.force_error.clone(),
            force_x: s.force_now[0],
            force_y: s.force_now[1],
            shake_guard: s.shake_guard,
            live_now: s.live_now,
            ap_flying: s.ap_flying,
            dcs_active: s.dcs_active,
            parts: s.parts.clone(),
            feel: s.feel.clone(),
            serial_ready: s.serial_ready,
            base: base(&s.base),
            base_original: base(&original),
            base_info: s.base_info.clone(),
            base_error: s.base_error.clone(),
            calibration_progress: s.calibration_progress,
            calibration_note: s.calibration_note.clone(),
            twist_cal: s.twist.clone(),
            lights_ready: s.lights.ready,
            key_colors: s.lights.key_colors.to_vec(),
            grip_lights: s.lights.grip.to_vec(),
            row_effects: s.lights.row_effects.to_vec(),
            row_brightness: s.lights.row_brightness.to_vec(),
            key_toggled: s.lights.toggled.iter().copied().collect(),
            light_note: s.lights.note.clone(),
            travel_progress: travel::progress(&s),
            can_find_travel: travel::can_find(&s),
            shifter: s.shifter_layout().map(|layout| shifter_view(&s, layout)),
            virtual_gate: s.shifter_layout().is_none().then(|| virtual_gate_view(&s)),
            drive: s.drive_status.as_ref().map(|d| DriveView {
                rpm: d.rpm,
                idle_rpm: d.idle_rpm,
                redline_rpm: d.redline_rpm,
                max_rpm: d.max_rpm,
                speed_kmh: d.speed_kmh,
                gear: d.gear as i32,
                lever: d.lever as i32,
                gears: d.gears as i32,
                engine_on: d.engine_on,
                cranking: d.cranking,
                limiter: d.limiter,
                grinding: d.grinding,
                clutch: d.clutch,
                throttle: d.throttle,
                shift_light: d.shift_light,
                distance_m: d.distance_m,
                run_time: d.run_time,
                last_0_100: d.last_0_100,
                best_0_100: s.settings.drive_best_0_100,
                last_quarter: d.last_quarter,
                best_quarter: s.settings.drive_best_quarter,
                shift_quality: d.shift_quality,
                shift_note: d.shift_note.clone(),
                shift_seq: d.shift_seq,
                event: d.event.clone(),
                event_seq: d.event_seq,
                shake: d.shake,
            }),
            sim: SimView {
                json: sim.latest_json.clone(),
                age: sim.latest.as_ref().map(|_| now - sim.latest_at),
                status,
                packets: sim.packets,
                per_sec: sim.per_sec,
                title: sim.latest.as_ref().map(|d| d.title.clone()).unwrap_or_default(),
                source: match sim.latest.as_ref().map(|d| d.source) {
                    Some(trim_proto::Source::Dcs) => "dcs".into(),
                    Some(_) => "msfs".into(),
                    None => String::new(),
                },
                games_json: sim.games.as_ref().map(wire::games),
                efb_json: sim.efb.as_ref().map(wire::efb),
                near_json: sim.near.as_ref().map(|n| wire::near(n)),
                airports_json: (!sim.airports.is_empty()).then(|| wire::airports(&sim.airports)),
            },
        }
    }
}

/// The PC's packets back in their wire shapes, for screens that read them as JSON (GameShelf, EFBState).
mod wire {
    use serde_json::{json, Value};
    use trim_proto::{EfbAirport, EfbData, EfbNearby, GameList};

    pub fn games(g: &GameList) -> String {
        json!({"games": g.games.iter().map(|g| json!({
            "id": g.id, "name": g.name, "installed": g.installed, "running": g.running, "starting": g.starting, "via": g.via,
        })).collect::<Vec<_>>()})
        .to_string()
    }

    pub fn efb(e: &EfbData) -> String {
        let mut o: serde_json::Map<String, Value> = e.values.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        o.insert("pl_names".into(), json!(e.station_names));
        Value::Object(o).to_string()
    }

    pub fn near(n: &[EfbNearby]) -> String {
        Value::Array(
            n.iter().map(|a| json!({"id": a.id, "lat": a.lat, "lon": a.lon, "elev": a.elev_ft, "dist": a.dist_nm, "brg": a.bearing})).collect(),
        )
        .to_string()
    }

    fn airport(a: &EfbAirport) -> Value {
        json!({
            "icao": a.icao, "name": a.name, "lat": a.lat, "lon": a.lon, "elev": a.elev_ft,
            "runways": a.runways.iter().map(|r| json!({
                "lat": r.lat, "lon": r.lon, "elev": r.elev_ft, "hdg": r.heading, "len_ft": r.len_ft, "wid_ft": r.width_ft,
                "p_num": r.p_num, "p_des": r.p_des, "s_num": r.s_num, "s_des": r.s_des, "surface": r.surface,
            })).collect::<Vec<_>>(),
            "freqs": a.frequencies.iter().map(|f| json!({"type": f.kind, "hz": f.hz, "name": f.name})).collect::<Vec<_>>(),
        })
    }

    pub fn airports(m: &std::collections::HashMap<String, EfbAirport>) -> String {
        Value::Object(m.iter().map(|(k, a)| (k.clone(), airport(a))).collect()).to_string()
    }
}

/// Trim's own gate, drawn where its walls are (stick units), with the gear Drive has in.
fn virtual_gate_view(s: &state::State) -> ShifterView {
    let layout = s.settings.drive_gate_layout.clamp(0, 8);
    let g = shifter::virtual_gate(layout, &s.base_info.firmware);
    let mut slots = vec![];
    for c in 0..g.n as usize {
        for (end, y) in [(0, -trim_feel::gate::THROW), (1, trim_feel::gate::THROW)] {
            let gear = g.cols[c][end];
            if gear != trim_feel::gate::NONE {
                slots.push(GateSlot { gear: gear as i32, x: g.col_x(c), y, learned: true });
            }
        }
    }
    ShifterView {
        layout,
        layout_name: shifter::LAYOUT_NAMES[layout as usize].to_string(),
        sequential: false,
        gear: s.drive_status.as_ref().map(|d| d.lever as i32).unwrap_or(0),
        gears: shifter::gears(layout) as i32,
        slots,
        pattern_vouched: true,
        trim_gate: true,
        lever_x: s.stick.normalized(0),
        lever_y: s.stick.normalized(1),
    }
}

/// The gate for the Force page and Drive: learned slots where the driver's shifting found them, the layout's usual
/// pattern for the rest.
fn shifter_view(s: &state::State, layout: i32) -> ShifterView {
    let (nominal, vouched) = shifter::nominal(layout, &s.base_info.firmware);
    let name = shifter::LAYOUT_NAMES.get(layout.clamp(0, 9) as usize).copied().unwrap_or("?");
    let learned = s.settings.shifter_gates.get(name);
    let slots = nominal
        .iter()
        // a slot "learned" at the centre came from a base that reports no lever position: not a slot
        .map(|n| match learned.and_then(|m| m.get(&n.gear.to_string())).filter(|p| (p[0] * p[0] + p[1] * p[1]).sqrt() > 0.25) {
            Some(p) => GateSlot { gear: n.gear as i32, x: p[0], y: p[1], learned: true },
            None => GateSlot { gear: n.gear as i32, x: n.x, y: n.y, learned: false },
        })
        .collect();
    ShifterView {
        layout,
        layout_name: name.to_string(),
        sequential: layout == shifter::SEQUENTIAL,
        gear: s.shifter.gear as i32,
        gears: shifter::gears(layout) as i32,
        slots,
        pattern_vouched: vouched,
        trim_gate: false,
        lever_x: 0.0,
        lever_y: 0.0,
    }
}
