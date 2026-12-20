//! Add-on airliners' own autopilot state (their AP-engaged L:vars, read by msfs.rs) folded into the packet's `ap`.
//! Platform-free so it's tested on any host; msfs.rs (Windows) calls [`fold`] on each packet.

use serde_json::{json, Map, Value};

/// Add-on airliners whose autopilot the default AUTOPILOT MASTER doesn't show: (name sent as "ap_src", title words
/// that pick it (all must appear, case ignored), its AP-engaged L:var keys in DATUMS, whether the AP moves the stick).
/// Fly-by-wire Airbus sidesticks don't move with the AP.
pub const ADDON_AP: &[(&str, &[&str], &[&str], bool)] = &[
    ("fbw", &["a32nx"], &["lv_fbw_ap1", "lv_fbw_ap2", "lv_fbw_ap"], false),
    ("fbw", &["flybywire"], &["lv_fbw_ap1", "lv_fbw_ap2", "lv_fbw_ap"], false),
    ("fenix", &["fenix"], &["lv_fenix_ap1", "lv_fenix_ap2"], false),
    ("pmdg737", &["pmdg", "737"], &["lv_pmdg_cmda", "lv_pmdg_cmdb"], true),
];

/// Folds an add-on's AP L:vars into "ap" (engaged if the default master OR the add-on says so), adds "ap_src" and
/// "ap_moves_stick" for a matched add-on, and drops the raw L:var keys. Returns the add-on's AP reading for the log.
pub fn fold(m: &mut Map<String, Value>) -> Option<(&'static str, bool)> {
    let title = m.get("title").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
    let lvars: Vec<(String, f64)> = m
        .keys()
        .filter(|k| k.starts_with("lv_"))
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .filter_map(|k| m.remove(&k).and_then(|v| v.as_f64()).map(|v| (k, v)))
        .collect();
    let (name, _, keys, moves) = ADDON_AP.iter().find(|(_, words, _, _)| words.iter().all(|w| title.contains(w)))?;
    let on = lvars.iter().any(|(k, v)| keys.contains(&k.as_str()) && *v > 0.5);
    if on {
        m.insert("ap".into(), json!(1.0));
    }
    m.insert("ap_src".into(), json!(name));
    m.insert("ap_moves_stick".into(), json!(moves));
    Some((name, on))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkt(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn folds_the_matching_addon_and_drops_the_lvars() {
        let mut m = pkt(json!({"ap": 0.0, "title": "FlyByWire A320neo (LEAP)", "lv_fbw_ap1": 0.0, "lv_fbw_ap2": 1.0,
            "lv_fenix_ap1": 1.0, "lv_pmdg_cmda": 1.0}));
        assert_eq!(fold(&mut m), Some(("fbw", true)));
        assert_eq!(m["ap"], json!(1.0));
        assert_eq!((m["ap_src"].clone(), m["ap_moves_stick"].clone()), (json!("fbw"), json!(false)));
        assert!(!m.keys().any(|k| k.starts_with("lv_")));

        let mut f = pkt(json!({"ap": 0.0, "title": "Fenix A320 CFM", "lv_fenix_ap1": 0.0, "lv_fenix_ap2": 0.0, "lv_fbw_ap": 1.0}));
        assert_eq!(fold(&mut f), Some(("fenix", false)));
        assert_eq!(f["ap"], json!(0.0));

        let mut p = pkt(json!({"ap": 0.0, "title": "PMDG 737-800 BW", "lv_pmdg_cmdb": 1.0}));
        assert_eq!(fold(&mut p), Some(("pmdg737", true)));
        assert_eq!((p["ap"].clone(), p["ap_moves_stick"].clone()), (json!(1.0), json!(true)));
    }

    #[test]
    fn default_aircraft_are_untouched_but_for_the_dropped_lvars() {
        // another aircraft's leftover L:var (or a light test) doesn't count without the title
        let mut m = pkt(json!({"ap": 1.0, "title": "Cessna Skyhawk G1000", "lv_fenix_ap1": 1.0, "lv_pmdg_cmda": 0.0}));
        assert_eq!(fold(&mut m), None);
        assert_eq!(m, pkt(json!({"ap": 1.0, "title": "Cessna Skyhawk G1000"})));
        // the default master still counts on an add-on with its own AP off
        let mut d = pkt(json!({"ap": 1.0, "title": "PMDG 737-700", "lv_pmdg_cmda": 0.0}));
        assert_eq!(fold(&mut d), Some(("pmdg737", false)));
        assert_eq!(d["ap"], json!(1.0));
        // a 777 isn't the 737's L:vars
        assert_eq!(fold(&mut pkt(json!({"title": "PMDG 777-300ER", "lv_pmdg_cmda": 1.0}))), None);
    }
}
