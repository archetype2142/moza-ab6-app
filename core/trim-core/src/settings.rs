//! Everything Trim remembers between launches, in one JSON file in the platform's app-support folder
//! (`settings.json`), and the one-time import of the Mac app's UserDefaults keys.

use crate::types::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    /// Set once the Mac app's UserDefaults were imported (or there were none to import).
    pub imported_mac: bool,
    pub button_names: HashMap<u32, String>,
    pub axis_names: HashMap<u32, String>,
    /// Buttons pressed at least once or named before, in id order.
    pub known_buttons: Vec<u32>,
    /// Which HID button each physical input is ("data.up" → 12), learned by the teach pass.
    pub input_map: HashMap<String, u32>,
    /// The first is "Everywhere"; app profiles inherit its bindings and override the ones they set.
    pub profiles: Vec<Profile>,
    pub bindings_on: bool,
    /// Trim's effects channel and the trim point (the trim point is for one session: it starts centred).
    pub feel: FeelSettings,
    /// The aircraft whose feel is in use, and each aircraft's feel as the user last tuned it.
    pub aircraft: String,
    pub tuned: HashMap<String, SimFeel>,
    pub feel_sim: bool,
    pub send_stick: bool,
    pub ap_moves_stick: bool,
    pub levers_to_sim: bool,
    pub reverse_slider: bool,
    pub reverse_dial: bool,
    /// The base button (1–8) that shows the sim's autopilot (green while engaged).
    pub sim_ap_button: Option<u8>,
    /// Trim's own twist deadzone (a fraction of half travel), sized by each twist calibration.
    pub twist_deadzone: f64,
    pub travel: TravelLimits,
    /// The base's values the first time Trim read it; "Restore" goes back to these.
    pub base_original: HashMap<String, i32>,
    pub key_press_lights: HashMap<u8, KeyPressLight>,
    pub rows_linked: bool,
    /// The Practice demo's sound (the demo itself stays in the Mac app).
    pub fly_sound: bool,
    /// "Mini stick acts as a hat" (thumbhat.rs), `trim.thumbAsHat` on the Mac.
    pub thumb_as_hat: bool,
    /// "Stick follows sim trim" (trimfollow.rs), `trim.followSimTrim` on the Mac.
    pub follow_sim_trim: bool,
    /// How much of the sim's trim the stick follows, 0…1: 1 "Full" (1:1, as MOZA's), 0.2 MOZA's suggested "Custom".
    /// `trim.followSimTrimRatio` on the Mac.
    pub follow_sim_trim_ratio: f64,
    /// Speed feel from the sim's dynamic pressure (trim-feel `FeelOptions::dyn_pressure`), `trim.dynPressure`.
    pub dyn_pressure: bool,
    /// The stick's travel shrinks with speed (`FeelOptions::travel_shrink`), `trim.travelShrink`. Off by default.
    pub travel_shrink: bool,
    /// Motor temperature protection (thermal.rs).
    pub thermal: crate::types::ThermalLimits,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: 1,
            imported_mac: false,
            button_names: HashMap::new(),
            axis_names: HashMap::new(),
            known_buttons: vec![],
            input_map: HashMap::new(),
            profiles: vec![Profile::everywhere()],
            bindings_on: true,
            feel: FeelSettings::default(),
            aircraft: "other".into(),
            tuned: HashMap::new(),
            feel_sim: true,
            send_stick: true,
            ap_moves_stick: true,
            levers_to_sim: true,
            reverse_slider: false,
            reverse_dial: true,
            sim_ap_button: None,
            twist_deadzone: 0.0,
            travel: TravelLimits::default(),
            base_original: HashMap::new(),
            key_press_lights: HashMap::new(),
            rows_linked: true,
            fly_sound: true,
            thumb_as_hat: true,
            follow_sim_trim: true,
            follow_sim_trim_ratio: 1.0,
            dyn_pressure: true,
            travel_shrink: false,
            thermal: Default::default(),
        }
    }
}

impl Settings {
    /// After loading: the rules the Mac app applied on load.
    pub fn normalize(&mut self, valid_inputs: &[String]) {
        if self.profiles.is_empty() {
            self.profiles.push(Profile::everywhere());
        }
        // the trim point is for this session: a launch starts centred (a saved one far forward pinned the stick)
        self.feel.center_x = 0.0;
        self.feel.center_y = 0.0;
        // drop inputs the drawing no longer has
        self.input_map.retain(|k, _| valid_inputs.iter().any(|v| v == k));
        let mut known: Vec<u32> = self.known_buttons.clone();
        known.extend(self.button_names.keys().copied());
        known.extend(self.profiles.iter().flat_map(|p| p.bindings.keys().copied()));
        known.sort_unstable();
        known.dedup();
        self.known_buttons = known;
        self.sim_ap_button = self.sim_ap_button.filter(|n| (1..=8).contains(n));
    }
}

/// Reads and writes `settings.json`. Writes go to a temporary file first, so a crash never leaves half a file.
pub struct Store {
    pub path: PathBuf,
}

impl Store {
    pub fn new(dir: &Path) -> Store {
        let _ = std::fs::create_dir_all(dir);
        Store { path: dir.join("settings.json") }
    }

    pub fn exists(&self) -> bool {
        self.path.exists()
    }

    pub fn load(&self) -> Option<Settings> {
        let b = std::fs::read(&self.path).ok()?;
        serde_json::from_slice(&b).ok()
    }

    pub fn save(&self, s: &Settings) -> std::io::Result<()> {
        let b = serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, b)?;
        std::fs::rename(&tmp, &self.path)
    }
}

// ---- the Mac app's UserDefaults --------------------------------------------------------------------------------

/// The UserDefaults keys the Swift-only Mac app used, which `import_mac` reads. The Mac app hands them over as one
/// JSON object, key → value, with the Data values (JSON written by Swift's JSONEncoder) given as their JSON text.
pub const MAC_KEYS: &[&str] = &[
    "trim.v1",
    "trim.aircraftFeel",
    "trim.aircraft",
    "trim.feelSim",
    "trim.sendStick",
    "trim.apMovesStick",
    "trim.leversToSim",
    "trim.reverseSlider",
    "trim.reverseDial",
    "trim.simAPButton",
    "trim.travel",
    "trim.baseOriginal",
    "trim.flySound",
    "trim.thumbAsHat",
    "trim.followSimTrim",
    "trim.followSimTrimRatio",
    "trim.dynPressure",
    "trim.travelShrink",
    "trim.thermalFullBelow",
    "trim.thermalHalfAt",
    "trim.thermalStopAt",
    "twistDeadzone",
];

/// Swift's synthesized Codable for an enum with associated values: `{"key":{"_0":{…}}}`, `{"joystick":{}}`.
fn mac_action(v: &Value) -> Option<Action> {
    let o = v.as_object()?;
    let (case, body) = o.iter().next()?;
    let inner = body.get("_0");
    Some(match case.as_str() {
        "joystick" => Action::Joystick,
        "key" => Action::Key { combo: mac_combo(inner?)? },
        "mouse" => Action::Mouse {
            action: match inner?.as_str()? {
                "left" => MouseAction::Left,
                "right" => MouseAction::Right,
                "middle" => MouseAction::Middle,
                "scrollUp" => MouseAction::ScrollUp,
                "scrollDown" => MouseAction::ScrollDown,
                _ => return None,
            },
        },
        "macro" => Action::Macro {
            steps: inner?
                .as_array()?
                .iter()
                .filter_map(|s| {
                    Some(MacroStep {
                        id: s.get("id").and_then(|x| x.as_str()).map(String::from).unwrap_or_else(new_id),
                        key: mac_combo(s.get("key")?)?,
                        hold_ms: s.get("holdMS").and_then(|x| x.as_u64()).unwrap_or(40) as u32,
                        gap_ms: s.get("gapMS").and_then(|x| x.as_u64()).unwrap_or(80) as u32,
                    })
                })
                .collect(),
        },
        _ => return None,
    })
}

/// CGEventFlags bits → Trim's modifier bits.
pub fn mods_from_cg(flags: u64) -> u8 {
    let mut m = 0;
    if flags & 0x40000 != 0 { m |= MOD_CTRL; }
    if flags & 0x80000 != 0 { m |= MOD_ALT; }
    if flags & 0x20000 != 0 { m |= MOD_SHIFT; }
    if flags & 0x100000 != 0 { m |= MOD_CMD; }
    m
}

fn mac_combo(v: &Value) -> Option<KeyCombo> {
    Some(KeyCombo {
        code: v.get("keyCode")?.as_u64()? as u16,
        mods: mods_from_cg(v.get("modifiers").and_then(|m| m.as_u64()).unwrap_or(0)),
        label: v.get("label").and_then(|l| l.as_str()).unwrap_or("?").to_string(),
    })
}

fn int_keys<T>(v: Option<&Value>, f: impl Fn(&Value) -> Option<T>) -> HashMap<u32, T> {
    v.and_then(|v| v.as_object())
        .map(|o| o.iter().filter_map(|(k, x)| Some((k.parse().ok()?, f(x)?))).collect())
        .unwrap_or_default()
}

/// Data values arrive as JSON text (or already parsed).
fn data(v: Option<&Value>) -> Option<Value> {
    match v? {
        Value::String(s) => serde_json::from_str(s).ok(),
        other => Some(other.clone()),
    }
}

fn boolean(v: Option<&Value>) -> Option<bool> {
    match v? {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_f64().map(|x| x != 0.0),
        Value::String(s) => Some(s == "1" || s == "true" || s == "YES"),
        _ => None,
    }
}

fn number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// Builds settings from the Mac app's UserDefaults (see `MAC_KEYS`). Anything missing keeps its default.
pub fn import_mac(defaults: &Value) -> Settings {
    let mut s = Settings::default();
    let get = |k: &str| defaults.get(k);
    if let Some(v1) = data(get("trim.v1")) {
        s.button_names = int_keys(v1.get("buttonNames"), |x| x.as_str().map(String::from));
        s.axis_names = int_keys(v1.get("axisNames"), |x| x.as_str().map(String::from));
        if let Some(f) = v1.get("feel").and_then(|f| serde_json::from_value(f.clone()).ok()) {
            s.feel = f;
        }
        if let Some(ps) = v1.get("profiles").and_then(|p| p.as_array()) {
            let profiles: Vec<Profile> = ps
                .iter()
                .map(|p| Profile {
                    id: p.get("id").and_then(|x| x.as_str()).map(String::from).unwrap_or_else(new_id),
                    name: p.get("name").and_then(|x| x.as_str()).unwrap_or("Profile").to_string(),
                    apps: p.get("apps").and_then(|x| serde_json::from_value(x.clone()).ok()).unwrap_or_default(),
                    app_names: p.get("appNames").and_then(|x| serde_json::from_value(x.clone()).ok()).unwrap_or_default(),
                    bindings: int_keys(p.get("bindings"), mac_action),
                })
                .collect();
            if !profiles.is_empty() {
                s.profiles = profiles;
            }
        }
        s.known_buttons = v1.get("knownButtons").and_then(|x| serde_json::from_value(x.clone()).ok()).unwrap_or_default();
        s.input_map = v1.get("inputMap").and_then(|x| serde_json::from_value(x.clone()).ok()).unwrap_or_default();
        s.key_press_lights = int_keys(v1.get("keyPressLights"), |x| serde_json::from_value(x.clone()).ok())
            .into_iter()
            .filter_map(|(k, v)| Some((u8::try_from(k).ok()?, v)))
            .collect();
        s.rows_linked = v1.get("rowsLinked").and_then(|x| x.as_bool()).unwrap_or(true);
        // the single feel saved before aircraft profiles became "Other aircraft"
        if let Some(f) = v1.get("simFeel").and_then(|f| serde_json::from_value::<SimFeel>(f.clone()).ok()) {
            s.tuned.insert("other".into(), f);
        }
    }
    if let Some(t) = data(get("trim.aircraftFeel")).and_then(|v| serde_json::from_value::<HashMap<String, SimFeel>>(v).ok()) {
        s.tuned.extend(t);
    }
    if let Some(a) = get("trim.aircraft").and_then(|v| v.as_str()) {
        s.aircraft = a.to_string();
    }
    for (key, field) in [
        ("trim.feelSim", &mut s.feel_sim),
        ("trim.sendStick", &mut s.send_stick),
        ("trim.apMovesStick", &mut s.ap_moves_stick),
        ("trim.leversToSim", &mut s.levers_to_sim),
        ("trim.reverseSlider", &mut s.reverse_slider),
        ("trim.reverseDial", &mut s.reverse_dial),
        ("trim.flySound", &mut s.fly_sound),
        ("trim.thumbAsHat", &mut s.thumb_as_hat),
        ("trim.followSimTrim", &mut s.follow_sim_trim),
        ("trim.dynPressure", &mut s.dyn_pressure),
        ("trim.travelShrink", &mut s.travel_shrink),
    ] {
        if let Some(b) = boolean(get(key)) {
            *field = b;
        }
    }
    s.sim_ap_button = number(get("trim.simAPButton")).map(|n| n as i64).filter(|n| (1..=8).contains(n)).map(|n| n as u8);
    s.twist_deadzone = number(get("twistDeadzone")).unwrap_or(0.0).clamp(0.0, 0.5);
    s.follow_sim_trim_ratio = number(get("trim.followSimTrimRatio")).unwrap_or(1.0).clamp(0.0, 1.0);
    let d = crate::types::ThermalLimits::default();
    s.thermal = crate::types::ThermalLimits {
        full_below: number(get("trim.thermalFullBelow")).unwrap_or(d.full_below),
        half_at: number(get("trim.thermalHalfAt")).unwrap_or(d.half_at),
        stop_at: number(get("trim.thermalStopAt")).unwrap_or(d.stop_at),
    }
    .checked();
    if let Some(t) = data(get("trim.travel")).and_then(|v| serde_json::from_value(v).ok()) {
        s.travel = t;
    }
    if let Some(o) = get("trim.baseOriginal").and_then(|v| v.as_object()) {
        s.base_original = o.iter().filter_map(|(k, v)| Some((k.clone(), number(Some(v))? as i32))).collect();
    }
    s.imported_mac = true;
    s
}

/// The Windows app's settings.json from before trim-core (%APPDATA%\Trim\settings.json): one flat set of bindings
/// (they become the Everywhere profile's), base buttons as HID id → 1–8 (they become "base1"…"base8"), press
/// lights, the autopilot light, names, the teach map, the aircraft and its tuned feels.
pub fn import_windows(w: &Value) -> Settings {
    let mut s = Settings::default();
    let b = |k: &str| w.get(k).and_then(|v| v.as_bool());
    if let Some(v) = w.get("strength").and_then(|v| v.as_f64()) {
        s.feel.strength = v.clamp(0.0, 1.0);
    }
    if let Some(v) = b("feel_sim") {
        s.feel_sim = v;
    }
    if let Some(v) = b("ap_moves_stick") {
        s.ap_moves_stick = v;
    }
    if let Some(v) = b("bindings_on") {
        s.bindings_on = v;
    }
    if let Some(a) = w.get("aircraft").and_then(|v| v.as_str()) {
        s.aircraft = crate::aircraft::find(a).id.to_string();
    }
    if let Some(t) = w.get("tuned").and_then(|v| v.as_object()) {
        for (id, f) in t {
            let mut feel = crate::aircraft::find(id).feel.clone();
            let n = |k: &str| f.get(k).and_then(|v| v.as_f64());
            macro_rules! set {
                ($($k:ident),*) => { $( if let Some(v) = n(stringify!($k)) { feel.$k = v; } )* };
            }
            set!(g_weight, speed_weight, roll_share, turbulence, buffet, ground, engine, systems, centring, g_range);
            if let Some(v) = f.get("stall_on_warning").and_then(|v| v.as_bool()) {
                feel.stall_on_warning = v;
            }
            s.tuned.insert(crate::aircraft::find(id).id.to_string(), feel);
        }
    }
    s.button_names = int_keys(w.get("button_names"), |x| x.as_str().map(String::from));
    if let Some(m) = w.get("input_map").and_then(|v| v.as_object()) {
        s.input_map = m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64()? as u32))).collect();
    }
    for (id, n) in int_keys(w.get("base_keys"), |x| x.as_u64()) {
        if (1..=8).contains(&n) {
            s.input_map.retain(|_, v| *v != id);
            s.input_map.insert(format!("base{n}"), id);
        }
    }
    let lights: HashMap<u32, (String, [u8; 3])> = int_keys(w.get("press_lights"), |x| {
        let mode = x.get("mode")?.as_str()?.to_string();
        let c = x.get("color")?.as_array()?;
        let c: Vec<u8> = c.iter().filter_map(|v| v.as_u64().map(|v| v.min(255) as u8)).collect();
        Some((mode, [*c.first()?, *c.get(1)?, *c.get(2)?]))
    });
    for (n, (mode, c)) in lights {
        if (1..=8).contains(&n) {
            let mode = if mode == "toggle" { PressMode::Toggle } else { PressMode::Held };
            s.key_press_lights.insert(n as u8, KeyPressLight { mode, color: Rgb { r: c[0], g: c[1], b: c[2] } });
        }
    }
    s.sim_ap_button = w.get("ap_light").and_then(|v| v.as_u64()).filter(|n| (1..=8).contains(n)).map(|n| n as u8);
    let mut every = Profile::everywhere();
    every.bindings = int_keys(w.get("bindings"), windows_action);
    s.profiles = vec![every];
    s
}

/// One of the Windows app's actions ({"kind":"key","vk":…,"mods":…,"label":…} and so on) as trim-core's.
pub fn windows_action(a: &Value) -> Option<Action> {
    Some(match a.get("kind")?.as_str()? {
        "key" => Action::Key {
            combo: KeyCombo {
                code: a.get("vk")?.as_u64()? as u16,
                mods: a.get("mods").and_then(|m| m.as_u64()).unwrap_or(0) as u8 & 15,
                label: a.get("label").and_then(|l| l.as_str()).unwrap_or("").to_string(),
            },
        },
        "mouse" => Action::Mouse {
            action: match a.get("which")?.as_str()? {
                "left" => MouseAction::Left,
                "right" => MouseAction::Right,
                "middle" => MouseAction::Middle,
                "scroll_up" => MouseAction::ScrollUp,
                "scroll_down" => MouseAction::ScrollDown,
                _ => return None,
            },
        },
        "sim" => Action::Sim {
            event: a.get("event")?.as_str()?.to_string(),
            value: a.get("value").and_then(|v| v.as_i64()).unwrap_or(0),
        },
        _ => return None,
    })
}

// ---- back to the Mac app's UserDefaults ---------------------------------------------------------------------

/// Trim's modifier bits → CGEventFlags bits.
pub fn mods_to_cg(m: u8) -> u64 {
    let mut f = 0;
    if m & MOD_CTRL != 0 { f |= 0x40000; }
    if m & MOD_ALT != 0 { f |= 0x80000; }
    if m & MOD_SHIFT != 0 { f |= 0x20000; }
    if m & MOD_CMD != 0 { f |= 0x100000; }
    f
}

/// Swift decodes `UUID` fields strictly: an id that isn't one gets a fresh one (decoding would fail otherwise, and
/// with it every setting in trim.v1).
fn uuid_or_new(id: &str) -> String {
    let parts: Vec<&str> = id.split('-').collect();
    let ok = parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_hexdigit()));
    if ok { id.to_uppercase() } else { new_id().to_uppercase() }
}

fn mac_combo_json(k: &KeyCombo) -> Value {
    serde_json::json!({"keyCode": k.code, "modifiers": mods_to_cg(k.mods), "label": k.label})
}

/// Swift's synthesized Codable for `ButtonAction`. The Swift-only app has no sim-event case: those are left out
/// (it shows the button as a plain joystick button, which is what it would do anyway).
fn mac_action_json(a: &Action) -> Option<Value> {
    use serde_json::json;
    Some(match a {
        Action::Joystick => json!({"joystick": {}}),
        Action::Key { combo } => json!({"key": {"_0": mac_combo_json(combo)}}),
        Action::Mouse { action } => {
            let m = match action {
                MouseAction::Left => "left",
                MouseAction::Right => "right",
                MouseAction::Middle => "middle",
                MouseAction::ScrollUp => "scrollUp",
                MouseAction::ScrollDown => "scrollDown",
            };
            json!({"mouse": {"_0": m}})
        }
        Action::Macro { steps } => json!({"macro": {"_0": steps.iter().map(|s| json!({
            "id": uuid_or_new(&s.id), "key": mac_combo_json(&s.key), "holdMS": s.hold_ms, "gapMS": s.gap_ms,
        })).collect::<Vec<_>>()}}),
        Action::Sim { .. } => return None,
    })
}

fn string_keys<T: serde::Serialize>(m: &HashMap<u32, T>) -> Value {
    Value::Object(m.iter().map(|(k, v)| (k.to_string(), serde_json::to_value(v).unwrap_or(Value::Null))).collect())
}

/// The settings as the Swift-only Mac app's UserDefaults keys (`MAC_KEYS`), in the shape `import_mac` reads (Data
/// values as their JSON text). The Mac app writes them back after each change, so a `TRIM_CORE=0` build (or a
/// rollback to it) starts from today's settings.
impl Settings {
    /// trim-feel's options from the settings. Rate damping stays off (trim-feel's default) until the body-rate signs
    /// are checked live.
    pub fn feel_options(&self) -> trim_feel::FeelOptions {
        trim_feel::FeelOptions { dyn_pressure: self.dyn_pressure, travel_shrink: self.travel_shrink, ..Default::default() }
    }
}

pub fn export_mac(s: &Settings) -> Value {
    use serde_json::json;
    let lights: HashMap<u32, &KeyPressLight> = s.key_press_lights.iter().map(|(k, v)| (*k as u32, v)).collect();
    let v1 = json!({
        "buttonNames": string_keys(&s.button_names),
        "axisNames": string_keys(&s.axis_names),
        "feel": s.feel,
        "profiles": s.profiles.iter().map(|p| json!({
            "id": uuid_or_new(&p.id),
            "name": p.name,
            "apps": p.apps,
            "appNames": p.app_names,
            "bindings": Value::Object(p.bindings.iter().filter_map(|(k, a)| Some((k.to_string(), mac_action_json(a)?))).collect()),
        })).collect::<Vec<_>>(),
        "knownButtons": s.known_buttons,
        "inputMap": s.input_map,
        "keyPressLights": string_keys(&lights),
        "rowsLinked": s.rows_linked,
    });
    json!({
        "trim.v1": v1.to_string(),
        "trim.aircraftFeel": serde_json::to_string(&s.tuned).unwrap_or_else(|_| "{}".into()),
        "trim.aircraft": s.aircraft,
        "trim.feelSim": s.feel_sim,
        "trim.sendStick": s.send_stick,
        "trim.apMovesStick": s.ap_moves_stick,
        "trim.leversToSim": s.levers_to_sim,
        "trim.reverseSlider": s.reverse_slider,
        "trim.reverseDial": s.reverse_dial,
        "trim.flySound": s.fly_sound,
        "trim.thumbAsHat": s.thumb_as_hat,
        "trim.followSimTrim": s.follow_sim_trim,
        "trim.followSimTrimRatio": s.follow_sim_trim_ratio,
        "trim.dynPressure": s.dyn_pressure,
        "trim.travelShrink": s.travel_shrink,
        "trim.thermalFullBelow": s.thermal.full_below,
        "trim.thermalHalfAt": s.thermal.half_at,
        "trim.thermalStopAt": s.thermal.stop_at,
        "trim.simAPButton": s.sim_ap_button.unwrap_or(0),
        "twistDeadzone": s.twist_deadzone,
        "trim.travel": serde_json::to_string(&s.travel).unwrap_or_else(|_| "{}".into()),
        "trim.baseOriginal": s.base_original,
    })
}
