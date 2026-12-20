//! The JSON wire format. Decoding mirrors the Swift readers key for key (SimLink.swift `SimData.init` and
//! `ingest`, `PCGame.init`, EFBState.swift `receive`/`ingest*`, DCSForce.swift `apply`), including how they read
//! JSON: a number or a bool counts as a number (`true` = 1), a flag is "number > 0.5", anything else is missing.
//! Encoding writes the same keys and leaves out values that decode the same when missing.

use crate::*;
use serde_json::{Map, Value};

// ---------------------------------------------------------------------------------------------------------------
// reading helpers, Swift's `(d[k] as? NSNumber)` and friends

/// `(v as? NSNumber)?.doubleValue`.
fn as_num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// `(v as? NSNumber)?.intValue` (truncates toward zero).
fn as_int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::Bool(b) => Some(*b as i64),
        _ => None,
    }
}

/// `v as? Bool`: a JSON bool, or the numbers 0 and 1.
fn as_strict_bool(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => match n.as_f64() {
            Some(x) if x == 0.0 => Some(false),
            Some(x) if x == 1.0 => Some(true),
            _ => None,
        },
        _ => None,
    }
}

/// `v as? [[String: Any]]`: an array whose every element is an object.
fn as_objects(v: &Value) -> Option<Vec<&Map<String, Value>>> {
    v.as_array()?.iter().map(Value::as_object).collect()
}

struct R<'a>(&'a Map<String, Value>);

impl<'a> R<'a> {
    fn o(&self, k: &str) -> Option<f64> {
        self.0.get(k).and_then(as_num)
    }
    fn n(&self, k: &str) -> f64 {
        self.o(k).unwrap_or(0.0)
    }
    fn b(&self, k: &str) -> bool {
        self.n(k) > 0.5
    }
    fn ob(&self, k: &str) -> Option<bool> {
        self.o(k).map(|x| x > 0.5)
    }
    fn oi(&self, k: &str) -> Option<i64> {
        self.0.get(k).and_then(as_int)
    }
    fn s(&self, k: &str) -> Option<&'a str> {
        self.0.get(k).and_then(Value::as_str)
    }
    /// `(d[k] as? String)?.trimmingCharacters(in: .whitespaces) ?? ""`.
    fn trimmed(&self, k: &str) -> String {
        self.s(k).map(|s| s.trim_matches(|c: char| c == ' ' || c == '\t').to_string()).unwrap_or_default()
    }
    fn string(&self, k: &str) -> String {
        self.s(k).unwrap_or("").to_string()
    }
    fn has(&self, k: &str) -> bool {
        self.0.contains_key(k)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// writing helpers

/// FFB numbers: a whole number goes out as an integer (`-4200`, not `-4200.0`), as the agent's ffb_win.rs writes
/// them (they are integers there).
fn num(x: f64) -> Value {
    if x.is_finite() && x.fract() == 0.0 && x.abs() < 9.0e15 {
        Value::from(x as i64)
    } else {
        Value::from(x)
    }
}

struct W(Map<String, Value>);

impl W {
    fn new() -> W {
        W(Map::new())
    }
    fn put(&mut self, k: &str, v: Value) {
        self.0.insert(k.to_string(), v);
    }
    /// A plain number: left out when it reads back the same missing (`dflt`), or isn't finite.
    fn n(&mut self, k: &str, x: f64, dflt: f64) {
        if x.is_finite() && x != dflt {
            self.put(k, Value::from(x));
        }
    }
    fn i(&mut self, k: &str, x: i64) {
        if x != 0 {
            self.put(k, Value::from(x));
        }
    }
    fn b(&mut self, k: &str, x: bool) {
        if x {
            self.put(k, Value::Bool(true));
        }
    }
    fn o(&mut self, k: &str, x: Option<f64>) {
        if let Some(x) = x.filter(|x| x.is_finite()) {
            self.put(k, Value::from(x));
        }
    }
    fn oi(&mut self, k: &str, x: Option<i64>) {
        if let Some(x) = x {
            self.put(k, Value::from(x));
        }
    }
    fn ob(&mut self, k: &str, x: Option<bool>) {
        if let Some(x) = x {
            self.put(k, Value::Bool(x));
        }
    }
    fn s(&mut self, k: &str, x: &str) {
        if !x.is_empty() {
            self.put(k, Value::from(x));
        }
    }
}

/// The object to write for a message decoded from (or carrying) `extra`:
/// - `extra` itself while it still decodes to the message (`same`): decode → encode gives back the same bytes;
/// - otherwise the typed encoding, plus `extra`'s keys the message doesn't model (`owned` false), plus, key by key,
///   `extra`'s received form of a modelled key wherever putting it back still decodes the same.
fn merge(extra: &Map<String, Value>, typed: Map<String, Value>, owned: &dyn Fn(&str) -> bool,
         same: &dyn Fn(&Map<String, Value>) -> bool) -> Map<String, Value> {
    if extra.is_empty() {
        return typed;
    }
    if same(extra) {
        return extra.clone();
    }
    let mut out = typed;
    for (k, v) in extra {
        if !owned(k) && !out.contains_key(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    for (k, v) in extra {
        if owned(k) && out.get(k) != Some(v) {
            let mut t = out.clone();
            t.insert(k.clone(), v.clone());
            if same(&t) {
                out = t;
            }
        }
    }
    out
}

fn src_name(s: Source) -> &'static str {
    match s {
        Source::Msfs => "msfs",
        Source::Dcs => "dcs",
    }
}

/// Every key `sim_from_json` reads.
const SIM_KEYS: &[&str] = &[
    "ias", "g", "aoa", "stall_aoa", "stall", "over", "pitch", "bank", "hdg", "vs", "ax", "ay", "az", "gnd", "gear",
    "gear_pct", "flaps", "rpm", "n1", "thr", "ap", "trim_e", "trim_a", "yoke_x", "yoke_y", "vs0", "vs1", "vc", "vne",
    "alt", "agl", "gs", "tas", "elev", "ail", "ap_hdg", "ap_alt", "ap_vs", "ap_nav", "ap_apr", "ap_flc", "ap_yd",
    "ap_hdg_v", "ap_alt_v", "ap_vs_v", "ap_spd_v", "pbrake", "l_nav", "l_bcn", "l_strb", "l_land", "l_taxi",
    "flap_idx", "flap_n", "fuel", "wind", "wind_dir", "lat", "lon", "hdg_t", "trk", "magvar", "gps_fp", "wp_next",
    "wp_prev", "wp_next_lat", "wp_next_lon", "wp_prev_lat", "wp_prev_lon", "wp_dist", "wp_brg", "wp_ete",
    "dest_ete", "xtk", "com1", "com1_sb", "nav1", "nav1_sb", "xpdr", "ff", "oil_t", "oil_p", "fuel_cap", "title",
    "atc_id", "eng", "n_eng", "route", "route_v", "plan", "fs_pump1", "bat", "alt_sw", "avionics", "fuel_pump",
    "mag_l", "mag_r", "starter", "mixture", "pitot", "running", "gear_retract", "eng_type", "volts", "menu", "joy",
    "flying", "src", "brake_l", "brake_r", "rot_x", "rot_y", "rot_z", "nose_gnd",
    "q", "rho", "mach", "mmo", "rw_x", "rw_y", "rw_z", "elev_deg", "ail_l_deg", "ail_r_deg", "spoil_h", "spoil_l", "spoil_r", "prop_thr", "prop_rpm", "comp0", "comp1", "comp2",
    "state", "beta", "spdbrk", "canopy", "gun_rounds", "stores", "chaff", "flares",
    "rotor_rpm", "ap_moves_stick",
];

/// The keys each FFB op reads besides `t` and `op` (and `id` on per-effect ops).
fn ffb_keys(op: &str) -> &'static [&'static str] {
    match op {
        "new" => &["type"],
        "effect" => &["dur", "gain", "dir", "axes", "delay"],
        "constant" => &["mag"],
        "ramp" => &["start", "end"],
        "periodic" => &["mag", "offset", "phase", "period"],
        "condition" => &["axis", "cp", "pos", "neg", "psat", "nsat", "dead"],
        "envelope" => &["attack", "attack_ms", "fade", "fade_ms"],
        "start" | "solo" => &["loops"],
        "device" => &["cmd"],
        "gain" => &["gain"],
        _ => &[],
    }
}

fn one(obj: &Map<String, Value>) -> Vec<Message> {
    let mut out = Vec::new();
    decode_object(obj, &mut out);
    out
}

// ---------------------------------------------------------------------------------------------------------------
// packets

pub(crate) fn decode_packet(bytes: &[u8]) -> Vec<Message> {
    let mut out = Vec::new();
    for line in bytes.split(|&b| b == b'\n') {
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        if let Ok(Value::Object(obj)) = serde_json::from_slice::<Value>(line) {
            decode_object(&obj, &mut out);
        }
    }
    out
}

fn decode_object(obj: &Map<String, Value>, out: &mut Vec<Message>) {
    let r = R(obj);
    let extra = || Extra(obj.clone());
    match r.s("t") {
        Some("j") => {
            out.push(Message::Stick(stick_from(&r)));
            return;
        }
        Some("se") => {
            out.push(Message::Event(SimEvent { name: r.string("e"), value: r.oi("v").unwrap_or(0), extra: extra() }));
            return;
        }
        Some("ffb") => {
            if let Some(op) = ffb_from(&r) {
                out.push(Message::Ffb(FfbLine { op, extra: extra() }));
            }
            return;
        }
        _ => {}
    }
    // EFBState.receive runs first on every packet
    if let Some(e) = obj.get("efb").and_then(Value::as_object) {
        out.push(Message::Efb(efb_from(e)));
    }
    if let Some(list) = obj.get("near").and_then(as_objects) {
        out.push(Message::Nearby(list.into_iter().filter_map(nearby_from).collect()));
    }
    if let Some(a) = obj.get("apt").and_then(Value::as_object).and_then(airport_from) {
        out.push(Message::Airport(a));
    }
    // the rest of the object belongs to the telemetry / status (with "sim"), else to the games
    let mut top = obj.clone();
    for k in ["efb", "near", "apt"] {
        top.remove(k);
    }
    let sim = obj.get("sim").and_then(Value::as_object);
    // then SimLink.ingest
    if let Some(list) = obj.get("games").and_then(as_objects) {
        let gx = if sim.is_some() {
            let g = top.remove("games").unwrap_or(Value::Null);
            Map::from_iter([("games".to_string(), g)])
        } else {
            top.clone()
        };
        out.push(Message::Games(GameList {
            games: list.into_iter().filter_map(game_from).collect(),
            session: r.oi("s"),
            extra: Extra(gx),
        }));
    }
    let Some(sim) = sim else { return };
    let rs = R(sim);
    if let Some(st) = rs.s("st") {
        out.push(Message::HostStatus(HostStatus {
            text: st.to_string(),
            joy: rs.s("joy").map(str::to_string),
            extra: Extra(top),
        }));
        return;
    }
    out.push(Message::Telemetry(Telemetry {
        session: r.oi("s"),
        seq: r.oi("n").unwrap_or(0),
        sim: sim_from_json(sim, r.s("src")),
        extra: Extra(top),
    }));
}

/// The JSON object for one message.
fn object(m: &Message) -> Map<String, Value> {
    match m {
        Message::Telemetry(t) => {
            let mut w = W::new();
            w.put("sim", Value::Object(sim_to_json(&t.sim)));
            w.oi("s", t.session);
            w.put("n", Value::from(t.seq));
            if t.sim.source == Source::Dcs {
                w.put("src", Value::from("dcs"));
            }
            let me = Message::Telemetry(t.clone());
            merge(&t.extra, w.0, &|k| matches!(k, "sim" | "n" | "s" | "src"), &|o| one(o) == [me.clone()])
        }
        Message::HostStatus(h) => {
            let mut s = W::new();
            s.put("st", Value::from(h.text.as_str()));
            if let Some(j) = &h.joy {
                s.put("joy", Value::from(j.as_str()));
            }
            let empty = Map::new();
            let old = h.extra.get("sim").and_then(Value::as_object).unwrap_or(&empty);
            let st = merge(old, s.0, &|k| matches!(k, "st" | "joy"), &|o| {
                let r = R(o);
                r.s("st") == Some(h.text.as_str()) && r.s("joy") == h.joy.as_deref()
            });
            let mut w = W::new();
            w.put("sim", Value::Object(st));
            let me = Message::HostStatus(h.clone());
            merge(&h.extra, w.0, &|k| k == "sim", &|o| one(o) == [me.clone()])
        }
        Message::Games(g) => {
            let mut w = W::new();
            w.put("games", Value::Array(g.games.iter().map(game_to).collect()));
            w.oi("s", g.session);
            let me = Message::Games(g.clone());
            merge(&g.extra, w.0, &|k| matches!(k, "games" | "s"), &|o| one(o) == [me.clone()])
        }
        Message::Efb(e) => {
            let mut w = W::new();
            w.put("efb", Value::Object(efb_to(e)));
            w.0
        }
        Message::Nearby(list) => {
            let mut w = W::new();
            w.put("near", Value::Array(list.iter().map(nearby_to).collect()));
            w.0
        }
        Message::Airport(a) => {
            let mut w = W::new();
            w.put("apt", Value::Object(airport_to(a)));
            w.0
        }
        Message::Stick(f) => {
            let mut w = W::new();
            w.put("t", Value::from("j"));
            w.put("a", Value::Array(f.axes.iter().map(|&x| Value::from(x)).collect()));
            w.put("b", Value::Array(f.buttons.iter().map(|&x| Value::from(x)).collect()));
            w.put("h", Value::from(f.hat));
            w.0
        }
        Message::Event(e) => {
            let mut w = W::new();
            w.put("t", Value::from("se"));
            w.put("e", Value::from(e.name.as_str()));
            w.put("v", Value::from(e.value));
            let me = Message::Event(e.clone());
            merge(&e.extra, w.0, &|k| matches!(k, "t" | "e" | "v"), &|o| one(o) == [me.clone()])
        }
        Message::Ffb(l) => {
            let name = ffb_name(&l.op);
            let has_id = l.op.id().is_some();
            merge(
                &l.extra,
                ffb_to(&l.op),
                &|k| k == "t" || k == "op" || (k == "id" && has_id) || ffb_keys(name).contains(&k),
                &|o| R(o).s("t") == Some("ffb") && ffb_from(&R(o)).as_ref() == Some(&l.op),
            )
        }
    }
}

pub(crate) fn encode(m: &Message) -> Vec<u8> {
    serde_json::to_vec(&Value::Object(object(m))).unwrap_or_default()
}

/// Messages that travel as (part of) one 47615 object; the rest are one line each.
fn shares_object(m: &Message) -> bool {
    matches!(
        m,
        Message::Telemetry(_)
            | Message::HostStatus(_)
            | Message::Games(_)
            | Message::Efb(_)
            | Message::Nearby(_)
            | Message::Airport(_)
    )
}

pub(crate) fn encode_packet(msgs: &[Message]) -> Vec<u8> {
    let mut lines: Vec<Vec<u8>> = Vec::new();
    let mut cur: Option<Map<String, Value>> = None;
    let flush = |cur: &mut Option<Map<String, Value>>, lines: &mut Vec<Vec<u8>>| {
        if let Some(o) = cur.take() {
            lines.push(serde_json::to_vec(&Value::Object(o)).unwrap_or_default());
        }
    };
    for m in msgs {
        if !shares_object(m) {
            flush(&mut cur, &mut lines);
            lines.push(encode(m));
            continue;
        }
        let o = object(m);
        // a key both have (two telemetry packets, say) starts a new object
        if cur.as_ref().is_some_and(|c| o.keys().any(|k| c.contains_key(k))) {
            flush(&mut cur, &mut lines);
        }
        cur.get_or_insert_with(Map::new).extend(o);
    }
    flush(&mut cur, &mut lines);
    lines.join(&b'\n')
}

// ---------------------------------------------------------------------------------------------------------------
// SimData

/// SimLink.swift's menu rule: `menu` > 0.5, or `flying` false, or all three accelerations exactly 0 with |g| < 0.3.
pub(crate) fn menu_without_state(d: &Map<String, Value>) -> bool {
    let r = R(d);
    let g = if r.has("g") { r.n("g") } else { 1.0 };
    r.b("menu")
        || d.get("flying").and_then(as_strict_bool) == Some(false)
        || (r.n("ax") == 0.0 && r.n("ay") == 0.0 && r.n("az") == 0.0 && g.abs() < 0.3 && r.has("ax"))
}

pub(crate) fn sim_from_json(d: &Map<String, Value>, src: Option<&str>) -> SimData {
    let r = R(d);
    let mut s = SimData::default();
    s.ias = r.n("ias");
    s.g = if r.has("g") { r.n("g") } else { 1.0 };
    s.aoa = r.n("aoa");
    s.stall_aoa = r.n("stall_aoa");
    s.stall_warning = r.b("stall");
    s.overspeed = r.b("over");
    s.pitch = r.n("pitch");
    s.bank = r.n("bank");
    s.heading = r.n("hdg");
    s.vs = r.n("vs");
    s.ax = r.n("ax");
    s.ay = r.n("ay");
    s.az = r.n("az");
    s.on_ground = r.b("gnd");
    s.gear_down = r.b("gear");
    s.gear_pct = r.n("gear_pct");
    s.flaps = r.n("flaps");
    s.rpm = r.n("rpm");
    s.n1 = r.n("n1");
    s.throttle = r.n("thr");
    s.autopilot = r.b("ap");
    s.trim_elevator = r.n("trim_e");
    s.trim_aileron = r.n("trim_a");
    s.yoke_x = r.n("yoke_x");
    s.yoke_y = r.n("yoke_y");
    s.vs0 = r.n("vs0");
    s.vs1 = r.n("vs1");
    s.vc = r.n("vc");
    s.vne = r.n("vne");
    s.alt_ft = r.n("alt");
    s.agl_ft = r.n("agl");
    s.ground_kt = r.n("gs");
    s.tas = r.n("tas");
    s.elevator = r.n("elev");
    s.aileron = r.n("ail");
    s.ap_heading = r.b("ap_hdg");
    s.ap_altitude = r.b("ap_alt");
    s.ap_vs = r.b("ap_vs");
    s.ap_nav = r.b("ap_nav");
    s.ap_approach = r.b("ap_apr");
    s.ap_flc = r.b("ap_flc");
    s.ap_yaw_damper = r.b("ap_yd");
    s.ap_heading_bug = r.n("ap_hdg_v");
    s.ap_altitude_set = r.n("ap_alt_v");
    s.ap_vs_set = r.n("ap_vs_v");
    s.ap_speed_set = r.n("ap_spd_v");
    s.parking_brake = r.b("pbrake");
    s.light_nav = r.b("l_nav");
    s.light_beacon = r.b("l_bcn");
    s.light_strobe = r.b("l_strb");
    s.light_landing = r.b("l_land");
    s.light_taxi = r.b("l_taxi");
    s.flap_index = r.n("flap_idx") as i64;
    s.flap_positions = r.n("flap_n") as i64;
    s.fuel_gal = r.n("fuel");
    s.wind_kt = r.n("wind");
    s.wind_from = r.n("wind_dir");
    s.lat = r.o("lat");
    s.lon = r.o("lon");
    s.hdg_true = r.o("hdg_t");
    s.track = r.o("trk");
    s.magvar = r.o("magvar");
    s.gps_plan = r.b("gps_fp");
    s.wp_next = r.trimmed("wp_next");
    s.wp_prev = r.trimmed("wp_prev");
    s.wp_next_lat = r.o("wp_next_lat");
    s.wp_next_lon = r.o("wp_next_lon");
    s.wp_prev_lat = r.o("wp_prev_lat");
    s.wp_prev_lon = r.o("wp_prev_lon");
    s.wp_dist = r.o("wp_dist");
    s.wp_brg = r.o("wp_brg");
    s.wp_ete = r.o("wp_ete");
    s.dest_ete = r.o("dest_ete");
    s.xtk = r.o("xtk");
    s.com1 = r.o("com1");
    s.com1_stby = r.o("com1_sb");
    s.nav1 = r.o("nav1");
    s.nav1_stby = r.o("nav1_sb");
    s.xpdr = r.o("xpdr").map(|x| x as i64);
    s.fuel_flow = r.o("ff");
    s.oil_t = r.o("oil_t");
    s.oil_p = r.o("oil_p");
    s.fuel_cap = r.o("fuel_cap");
    s.title = r.trimmed("title");
    s.atc_id = r.trimmed("atc_id");
    if let Some(list) = d.get("eng").and_then(as_objects) {
        let n = r.oi("n_eng").unwrap_or(list.len() as i64).clamp(0, 4) as usize;
        s.engines = list
            .into_iter()
            .take(n)
            .map(|e| {
                let e = R(e);
                SimEngine {
                    rpm: e.o("rpm"),
                    n1: e.o("n1"),
                    throttle: e.o("thr"),
                    fuel_flow: e.o("ff"),
                    oil_t: e.o("oil_t"),
                    oil_p: e.o("oil_p"),
                }
            })
            .collect();
    }
    if let Some(list) = d.get("route").and_then(as_objects) {
        s.route = Some(
            list.into_iter()
                .filter_map(|w| {
                    let w = R(w);
                    Some(SimRoutePoint {
                        id: w.string("id"),
                        lat: w.o("lat")?,
                        lon: w.o("lon")?,
                        alt_ft: w.o("alt"),
                        kind: w.string("kind"),
                    })
                })
                .collect(),
        );
    }
    s.route_version = r.oi("route_v");
    if let Some(p) = d.get("plan").and_then(Value::as_object) {
        let p = R(p);
        s.plan = Some(SimPlan {
            title: p.string("title"),
            kind: p.string("type"),
            dep: p.string("dep"),
            dest: p.string("dest"),
            dep_name: p.string("dep_name"),
            dest_name: p.string("dest_name"),
            cruise_ft: p.o("cruise"),
        });
    }
    s.fs_pump1 = r.ob("fs_pump1");
    s.battery = r.ob("bat");
    s.alternator = r.ob("alt_sw");
    s.avionics = r.ob("avionics");
    s.fuel_pump = r.ob("fuel_pump");
    s.mag_left = r.ob("mag_l");
    s.mag_right = r.ob("mag_r");
    s.starter = r.ob("starter");
    s.mixture = r.o("mixture");
    s.pitot_heat = r.ob("pitot");
    s.running = r.ob("running");
    s.gear_retractable = r.ob("gear_retract");
    s.engine_type = r.o("eng_type").map(|x| x as i64);
    s.bus_volts = r.o("volts");
    s.menu = menu_without_state(d) || r.s("state").and_then(SimState::from_name).is_some_and(|st| st != SimState::Flying);
    s.joy = r.string("joy");
    s.flying = r.o("flying").map(|x| x != 0.0);
    s.brake_left = r.o("brake_l");
    s.brake_right = r.o("brake_r");
    s.rot_x = r.o("rot_x");
    s.rot_y = r.o("rot_y");
    s.rot_z = r.o("rot_z");
    s.nose_on_ground = r.ob("nose_gnd");
    s.dyn_pressure = r.o("q");
    s.density = r.o("rho");
    s.mach = r.o("mach");
    s.mmo = r.o("mmo");
    s.rel_wind_x = r.o("rw_x");
    s.rel_wind_y = r.o("rw_y");
    s.rel_wind_z = r.o("rw_z");
    s.elevator_deg = r.o("elev_deg");
    s.aileron_left_deg = r.o("ail_l_deg");
    s.aileron_right_deg = r.o("ail_r_deg");
    s.spoiler_handle = r.o("spoil_h");
    s.spoiler_left = r.o("spoil_l");
    s.spoiler_right = r.o("spoil_r");
    s.prop_thrust = r.o("prop_thr");
    s.prop_rpm = r.o("prop_rpm");
    s.contact_compress_0 = r.o("comp0");
    s.contact_compress_1 = r.o("comp1");
    s.contact_compress_2 = r.o("comp2");
    s.state = r.s("state").and_then(SimState::from_name);
    s.rotor_rpm = r.o("rotor_rpm");
    s.ap_moves_stick = r.ob("ap_moves_stick");
    s.beta = r.o("beta");
    s.speedbrake = r.o("spdbrk");
    s.canopy = r.o("canopy");
    s.gun_rounds = r.oi("gun_rounds");
    s.stores = r.oi("stores");
    s.chaff = r.oi("chaff");
    s.flares = r.oi("flares");
    s.source = match src.or_else(|| r.s("src")) {
        Some("dcs") => Source::Dcs,
        _ => Source::Msfs,
    };
    s.extra = Extra(d.clone());
    s
}

pub(crate) fn sim_to_json(s: &SimData) -> Map<String, Value> {
    let src = Some(src_name(s.source));
    merge(&s.extra, sim_typed(s), &|k| SIM_KEYS.contains(&k), &|o| sim_from_json(o, src) == *s)
}

fn sim_typed(s: &SimData) -> Map<String, Value> {
    let mut w = W::new();
    w.n("ias", s.ias, 0.0);
    w.n("g", s.g, 1.0);
    w.n("aoa", s.aoa, 0.0);
    w.n("stall_aoa", s.stall_aoa, 0.0);
    w.b("stall", s.stall_warning);
    w.b("over", s.overspeed);
    w.n("pitch", s.pitch, 0.0);
    w.n("bank", s.bank, 0.0);
    w.n("hdg", s.heading, 0.0);
    w.n("vs", s.vs, 0.0);
    w.n("ax", s.ax, 0.0);
    w.n("ay", s.ay, 0.0);
    w.n("az", s.az, 0.0);
    w.b("gnd", s.on_ground);
    w.b("gear", s.gear_down);
    w.n("gear_pct", s.gear_pct, 0.0);
    w.n("flaps", s.flaps, 0.0);
    w.n("rpm", s.rpm, 0.0);
    w.n("n1", s.n1, 0.0);
    w.n("thr", s.throttle, 0.0);
    w.b("ap", s.autopilot);
    w.n("trim_e", s.trim_elevator, 0.0);
    w.n("trim_a", s.trim_aileron, 0.0);
    w.n("yoke_x", s.yoke_x, 0.0);
    w.n("yoke_y", s.yoke_y, 0.0);
    w.n("vs0", s.vs0, 0.0);
    w.n("vs1", s.vs1, 0.0);
    w.n("vc", s.vc, 0.0);
    w.n("vne", s.vne, 0.0);
    w.n("alt", s.alt_ft, 0.0);
    w.n("agl", s.agl_ft, 0.0);
    w.n("gs", s.ground_kt, 0.0);
    w.n("tas", s.tas, 0.0);
    w.n("elev", s.elevator, 0.0);
    w.n("ail", s.aileron, 0.0);
    w.b("ap_hdg", s.ap_heading);
    w.b("ap_alt", s.ap_altitude);
    w.b("ap_vs", s.ap_vs);
    w.b("ap_nav", s.ap_nav);
    w.b("ap_apr", s.ap_approach);
    w.b("ap_flc", s.ap_flc);
    w.b("ap_yd", s.ap_yaw_damper);
    w.n("ap_hdg_v", s.ap_heading_bug, 0.0);
    w.n("ap_alt_v", s.ap_altitude_set, 0.0);
    w.n("ap_vs_v", s.ap_vs_set, 0.0);
    w.n("ap_spd_v", s.ap_speed_set, 0.0);
    w.b("pbrake", s.parking_brake);
    w.b("l_nav", s.light_nav);
    w.b("l_bcn", s.light_beacon);
    w.b("l_strb", s.light_strobe);
    w.b("l_land", s.light_landing);
    w.b("l_taxi", s.light_taxi);
    w.i("flap_idx", s.flap_index);
    w.i("flap_n", s.flap_positions);
    w.n("fuel", s.fuel_gal, 0.0);
    w.n("wind", s.wind_kt, 0.0);
    w.n("wind_dir", s.wind_from, 0.0);
    w.o("lat", s.lat);
    w.o("lon", s.lon);
    w.o("hdg_t", s.hdg_true);
    w.o("trk", s.track);
    w.o("magvar", s.magvar);
    w.b("gps_fp", s.gps_plan);
    w.s("wp_next", &s.wp_next);
    w.s("wp_prev", &s.wp_prev);
    w.o("wp_next_lat", s.wp_next_lat);
    w.o("wp_next_lon", s.wp_next_lon);
    w.o("wp_prev_lat", s.wp_prev_lat);
    w.o("wp_prev_lon", s.wp_prev_lon);
    w.o("wp_dist", s.wp_dist);
    w.o("wp_brg", s.wp_brg);
    w.o("wp_ete", s.wp_ete);
    w.o("dest_ete", s.dest_ete);
    w.o("xtk", s.xtk);
    w.o("com1", s.com1);
    w.o("com1_sb", s.com1_stby);
    w.o("nav1", s.nav1);
    w.o("nav1_sb", s.nav1_stby);
    w.oi("xpdr", s.xpdr);
    w.o("ff", s.fuel_flow);
    w.o("oil_t", s.oil_t);
    w.o("oil_p", s.oil_p);
    w.o("fuel_cap", s.fuel_cap);
    w.s("title", &s.title);
    w.s("atc_id", &s.atc_id);
    if !s.engines.is_empty() {
        let list = s
            .engines
            .iter()
            .map(|e| {
                let mut x = W::new();
                x.o("rpm", e.rpm);
                x.o("n1", e.n1);
                x.o("thr", e.throttle);
                x.o("ff", e.fuel_flow);
                x.o("oil_t", e.oil_t);
                x.o("oil_p", e.oil_p);
                Value::Object(x.0)
            })
            .collect();
        w.put("eng", Value::Array(list));
        w.put("n_eng", Value::from(s.engines.len()));
    }
    if let Some(route) = &s.route {
        let list = route
            .iter()
            .map(|p| {
                let mut x = W::new();
                x.put("id", Value::from(p.id.as_str()));
                x.put("lat", Value::from(p.lat));
                x.put("lon", Value::from(p.lon));
                x.o("alt", p.alt_ft);
                x.s("kind", &p.kind);
                Value::Object(x.0)
            })
            .collect();
        w.put("route", Value::Array(list));
    }
    w.oi("route_v", s.route_version);
    if let Some(p) = &s.plan {
        let mut x = W::new();
        x.s("title", &p.title);
        x.s("type", &p.kind);
        x.s("dep", &p.dep);
        x.s("dest", &p.dest);
        x.s("dep_name", &p.dep_name);
        x.s("dest_name", &p.dest_name);
        x.o("cruise", p.cruise_ft);
        w.put("plan", Value::Object(x.0));
    }
    w.ob("fs_pump1", s.fs_pump1);
    w.ob("bat", s.battery);
    w.ob("alt_sw", s.alternator);
    w.ob("avionics", s.avionics);
    w.ob("fuel_pump", s.fuel_pump);
    w.ob("mag_l", s.mag_left);
    w.ob("mag_r", s.mag_right);
    w.ob("starter", s.starter);
    w.o("mixture", s.mixture);
    w.ob("pitot", s.pitot_heat);
    w.ob("running", s.running);
    w.ob("gear_retract", s.gear_retractable);
    w.oi("eng_type", s.engine_type);
    w.o("volts", s.bus_volts);
    w.b("menu", s.menu);
    w.s("joy", &s.joy);
    w.ob("flying", s.flying);
    w.o("brake_l", s.brake_left);
    w.o("brake_r", s.brake_right);
    w.o("rot_x", s.rot_x);
    w.o("rot_y", s.rot_y);
    w.o("rot_z", s.rot_z);
    w.ob("nose_gnd", s.nose_on_ground);
    w.o("q", s.dyn_pressure);
    w.o("rho", s.density);
    w.o("mach", s.mach);
    w.o("mmo", s.mmo);
    w.o("rw_x", s.rel_wind_x);
    w.o("rw_y", s.rel_wind_y);
    w.o("rw_z", s.rel_wind_z);
    w.o("elev_deg", s.elevator_deg);
    w.o("ail_l_deg", s.aileron_left_deg);
    w.o("ail_r_deg", s.aileron_right_deg);
    w.o("spoil_h", s.spoiler_handle);
    w.o("spoil_l", s.spoiler_left);
    w.o("spoil_r", s.spoiler_right);
    w.o("prop_thr", s.prop_thrust);
    w.o("prop_rpm", s.prop_rpm);
    w.o("comp0", s.contact_compress_0);
    w.o("comp1", s.contact_compress_1);
    w.o("comp2", s.contact_compress_2);
    w.o("beta", s.beta);
    w.o("spdbrk", s.speedbrake);
    w.o("canopy", s.canopy);
    w.oi("gun_rounds", s.gun_rounds);
    w.oi("stores", s.stores);
    w.oi("chaff", s.chaff);
    w.oi("flares", s.flares);
    w.o("rotor_rpm", s.rotor_rpm);
    w.ob("ap_moves_stick", s.ap_moves_stick);
    if let Some(st) = s.state {
        w.put("state", Value::from(st.name()));
    }
    w.0
}

// ---------------------------------------------------------------------------------------------------------------
// games, EFB

fn game_from(d: &Map<String, Value>) -> Option<PcGame> {
    let r = R(d);
    let id = r.s("id")?.to_string();
    let flag = |k: &str| d.get(k).and_then(as_num).map(|x| x != 0.0).unwrap_or(false);
    Some(PcGame {
        name: r.s("name").map(str::to_string).unwrap_or_else(|| id.clone()),
        installed: flag("installed"),
        running: flag("running"),
        starting: flag("starting"),
        via: r.string("via"),
        id,
    })
}

fn game_to(g: &PcGame) -> Value {
    serde_json::json!({
        "id": g.id, "name": g.name, "installed": g.installed, "running": g.running,
        "starting": g.starting, "via": g.via,
    })
}

fn efb_from(e: &Map<String, Value>) -> EfbData {
    let mut d = EfbData::default();
    for (k, v) in e {
        if k == "pl_names" {
            continue;
        }
        if let Some(x) = as_num(v) {
            d.values.insert(k.clone(), x);
        }
    }
    if let Some(names) = e.get("pl_names").and_then(Value::as_array) {
        // `as? [String]`: all strings or nothing
        if let Some(v) = names.iter().map(|n| n.as_str().map(str::to_string)).collect::<Option<Vec<_>>>() {
            d.station_names = v;
        }
    }
    d.extra = Extra(e.clone());
    d
}

fn efb_to(d: &EfbData) -> Map<String, Value> {
    let mut m: Map<String, Value> = d.values.iter().map(|(k, &v)| (k.clone(), Value::from(v))).collect();
    if !d.station_names.is_empty() {
        m.insert("pl_names".into(), Value::from(d.station_names.clone()));
    }
    // keys whose value reads as a number are modelled (in `values`); anything else is kept as received
    let owned = |k: &str| k == "pl_names" || d.values.contains_key(k) || d.extra.get(k).and_then(as_num).is_some();
    merge(&d.extra, m, &owned, &|o| efb_from(o) == *d)
}

fn nearby_from(o: &Map<String, Value>) -> Option<EfbNearby> {
    let r = R(o);
    let id = r.s("id").filter(|s| !s.is_empty())?.to_string();
    Some(EfbNearby {
        id,
        lat: r.n("lat"),
        lon: r.n("lon"),
        elev_ft: r.n("elev"),
        dist_nm: r.n("dist"),
        bearing: r.n("brg"),
        extra: Extra(o.clone()),
    })
}

fn nearby_to(n: &EfbNearby) -> Value {
    let typed = serde_json::json!({
        "id": n.id, "lat": n.lat, "lon": n.lon, "elev": n.elev_ft, "dist": n.dist_nm, "brg": n.bearing,
    });
    let Value::Object(typed) = typed else { unreachable!() };
    let owned = |k: &str| matches!(k, "id" | "lat" | "lon" | "elev" | "dist" | "brg");
    Value::Object(merge(&n.extra, typed, &owned, &|o| nearby_from(o).as_ref() == Some(n)))
}

fn airport_from(o: &Map<String, Value>) -> Option<EfbAirport> {
    let r = R(o);
    let icao = r.s("icao")?.to_string();
    let runways = o
        .get("runways")
        .and_then(as_objects)
        .unwrap_or_default()
        .into_iter()
        .map(|x| {
            let x = R(x);
            EfbRunway {
                lat: x.o("lat"),
                lon: x.o("lon"),
                elev_ft: x.o("elev"),
                heading: x.n("hdg"),
                len_ft: x.n("len_ft"),
                width_ft: x.n("wid_ft"),
                p_num: x.oi("p_num").unwrap_or(0),
                p_des: x.oi("p_des").unwrap_or(0),
                s_num: x.oi("s_num").unwrap_or(0),
                s_des: x.oi("s_des").unwrap_or(0),
                surface: x.oi("surface").unwrap_or(0),
            }
        })
        .collect();
    let frequencies = o
        .get("freqs")
        .and_then(as_objects)
        .unwrap_or_default()
        .into_iter()
        .map(|x| {
            let x = R(x);
            EfbFrequency { kind: x.oi("type").unwrap_or(0), hz: x.oi("hz").unwrap_or(0), name: x.string("name") }
        })
        .collect();
    Some(EfbAirport {
        icao,
        name: r.s("name").map(str::to_string),
        lat: r.n("lat"),
        lon: r.n("lon"),
        elev_ft: r.n("elev"),
        runways,
        frequencies,
        extra: Extra(o.clone()),
    })
}

fn airport_to(a: &EfbAirport) -> Map<String, Value> {
    let owned = |k: &str| matches!(k, "icao" | "name" | "lat" | "lon" | "elev" | "runways" | "freqs");
    merge(&a.extra, airport_typed(a), &owned, &|o| airport_from(o).as_ref() == Some(a))
}

fn airport_typed(a: &EfbAirport) -> Map<String, Value> {
    let mut w = W::new();
    w.put("icao", Value::from(a.icao.as_str()));
    if let Some(n) = &a.name {
        w.put("name", Value::from(n.as_str()));
    }
    w.put("lat", Value::from(a.lat));
    w.put("lon", Value::from(a.lon));
    w.put("elev", Value::from(a.elev_ft));
    let rw = a
        .runways
        .iter()
        .map(|r| {
            let mut x = W::new();
            x.o("lat", r.lat);
            x.o("lon", r.lon);
            x.o("elev", r.elev_ft);
            x.put("hdg", Value::from(r.heading));
            x.put("len_ft", Value::from(r.len_ft));
            x.put("wid_ft", Value::from(r.width_ft));
            x.put("p_num", Value::from(r.p_num));
            x.put("p_des", Value::from(r.p_des));
            x.put("s_num", Value::from(r.s_num));
            x.put("s_des", Value::from(r.s_des));
            x.put("surface", Value::from(r.surface));
            Value::Object(x.0)
        })
        .collect();
    w.put("runways", Value::Array(rw));
    let fr = a
        .frequencies
        .iter()
        .map(|f| serde_json::json!({"type": f.kind, "hz": f.hz, "name": f.name}))
        .collect();
    w.put("freqs", Value::Array(fr));
    w.0
}

// ---------------------------------------------------------------------------------------------------------------
// stick, FFB

/// joy_win.rs reads missing or bad axes as 32768 and buttons as 0; a short array is padded the same way.
fn stick_from(r: &R) -> StickFrame {
    let mut f = StickFrame { axes: [32768; 8], buttons: [0; 4], hat: -1 };
    if let Some(a) = r.0.get("a").and_then(Value::as_array) {
        for (i, x) in a.iter().take(8).enumerate() {
            f.axes[i] = x.as_i64().unwrap_or(32768).clamp(0, u32::MAX as i64) as u32;
        }
    }
    if let Some(b) = r.0.get("b").and_then(Value::as_array) {
        for (i, x) in b.iter().take(4).enumerate() {
            f.buttons[i] = x.as_u64().unwrap_or(0) as u32;
        }
    }
    f.hat = r.0.get("h").and_then(Value::as_i64).unwrap_or(-1) as i32;
    f
}

fn ffb_from(r: &R) -> Option<FfbOp> {
    let op = r.s("op")?;
    let id = r.oi("id").unwrap_or(-1);
    // present → its number (0 if not a number), missing → None: DCSForce's `o[k] == nil ? 1 : …`
    let present = |k: &str| if r.has(k) { Some(r.n(k)) } else { None };
    Some(match op {
        "new" => FfbOp::New { id, kind: r.s("type").and_then(EffectKind::from_name) },
        "effect" => FfbOp::Effect {
            id,
            dur: r.n("dur"),
            gain: present("gain"),
            dir: r.n("dir"),
            axes: r.oi("axes").unwrap_or(3),
            delay: r.n("delay"),
        },
        "constant" => FfbOp::Constant { id, mag: r.n("mag") },
        "ramp" => FfbOp::Ramp { id, start: r.n("start"), end: r.n("end") },
        "periodic" => FfbOp::Periodic {
            id,
            mag: r.n("mag"),
            offset: r.n("offset"),
            phase: r.n("phase"),
            period: r.n("period"),
        },
        "condition" => FfbOp::Condition {
            id,
            axis: r.oi("axis").unwrap_or(0),
            cp: r.n("cp"),
            pos: r.n("pos"),
            neg: r.n("neg"),
            psat: present("psat"),
            nsat: present("nsat"),
            dead: r.n("dead"),
        },
        "envelope" => FfbOp::Envelope {
            id,
            attack: r.n("attack"),
            attack_ms: r.n("attack_ms"),
            fade: r.n("fade"),
            fade_ms: r.n("fade_ms"),
        },
        "start" | "solo" => FfbOp::Start { id, loops: r.oi("loops"), solo: op == "solo" },
        "stop" => FfbOp::Stop { id },
        "free" => FfbOp::Free { id },
        "device" => FfbOp::Device(DeviceCmd::from_name(r.s("cmd").unwrap_or(""))),
        "gain" => FfbOp::Gain(r.n("gain")),
        "hb" => FfbOp::Heartbeat,
        other => FfbOp::Unknown(other.to_string()),
    })
}

fn ffb_name(op: &FfbOp) -> &str {
    match op {
        FfbOp::New { .. } => "new",
        FfbOp::Effect { .. } => "effect",
        FfbOp::Constant { .. } => "constant",
        FfbOp::Ramp { .. } => "ramp",
        FfbOp::Periodic { .. } => "periodic",
        FfbOp::Condition { .. } => "condition",
        FfbOp::Envelope { .. } => "envelope",
        FfbOp::Start { solo: true, .. } => "solo",
        FfbOp::Start { .. } => "start",
        FfbOp::Stop { .. } => "stop",
        FfbOp::Free { .. } => "free",
        FfbOp::Device(_) => "device",
        FfbOp::Gain(_) => "gain",
        FfbOp::Heartbeat => "hb",
        FfbOp::Unknown(s) => s.as_str(),
    }
}

fn ffb_to(op: &FfbOp) -> Map<String, Value> {
    let mut w = W::new();
    w.put("t", Value::from("ffb"));
    let name = ffb_name(op);
    w.put("op", Value::from(name));
    if let Some(id) = op.id() {
        w.put("id", Value::from(id));
    }
    match op {
        FfbOp::New { kind, .. } => {
            if let Some(k) = kind {
                w.put("type", Value::from(k.name()));
            }
        }
        FfbOp::Effect { dur, gain, dir, axes, delay, .. } => {
            w.put("dur", num(*dur));
            if let Some(g) = gain {
                w.put("gain", num(*g));
            }
            w.put("dir", num(*dir));
            w.put("axes", Value::from(*axes));
            w.put("delay", num(*delay));
        }
        FfbOp::Constant { mag, .. } => w.put("mag", num(*mag)),
        FfbOp::Ramp { start, end, .. } => {
            w.put("start", num(*start));
            w.put("end", num(*end));
        }
        FfbOp::Periodic { mag, offset, phase, period, .. } => {
            w.put("mag", num(*mag));
            w.put("offset", num(*offset));
            w.put("phase", num(*phase));
            w.put("period", num(*period));
        }
        FfbOp::Condition { axis, cp, pos, neg, psat, nsat, dead, .. } => {
            w.put("axis", Value::from(*axis));
            w.put("cp", num(*cp));
            w.put("pos", num(*pos));
            w.put("neg", num(*neg));
            if let Some(x) = psat {
                w.put("psat", num(*x));
            }
            if let Some(x) = nsat {
                w.put("nsat", num(*x));
            }
            w.put("dead", num(*dead));
        }
        FfbOp::Envelope { attack, attack_ms, fade, fade_ms, .. } => {
            w.put("attack", num(*attack));
            w.put("attack_ms", num(*attack_ms));
            w.put("fade", num(*fade));
            w.put("fade_ms", num(*fade_ms));
        }
        FfbOp::Start { loops, .. } => {
            if let Some(l) = loops {
                w.put("loops", Value::from(*l));
            }
        }
        FfbOp::Device(cmd) => {
            if !cmd.name().is_empty() {
                w.put("cmd", Value::from(cmd.name()));
            }
        }
        FfbOp::Gain(g) => w.put("gain", num(*g)),
        FfbOp::Stop { .. } | FfbOp::Free { .. } | FfbOp::Heartbeat | FfbOp::Unknown(_) => {}
    }
    w.0
}
