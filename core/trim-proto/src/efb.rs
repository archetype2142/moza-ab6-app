//! The EFB's packets from the PC (remote-desk host/src/sim_win.rs; read by Sources/Fly/EFBState.swift):
//! - `"efb"`: fuel tanks, payload stations, weights, weather and aircraft facts, once a second, as flat
//!   `key: number` pairs (two decimals) plus `pl_names`
//! - `"near"`: the 15 nearest airports
//! - `"apt"`: one airport's runways and frequencies, answering an `AIRPORT:<icao>` event

use std::collections::BTreeMap;

/// The `"efb"` object. Kept as the PC's flat key → number map (the PC's EFB table decides the keys), with readers
/// for the keys EFBState.swift uses.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct EfbData {
    /// Every numeric key, as sent.
    pub values: BTreeMap<String, f64>,
    /// `pl_names`: the payload stations' names, station 1 first.
    pub station_names: Vec<String>,
    /// The `"efb"` object as received.
    pub extra: crate::Extra,
}

impl EfbData {
    /// The fuel tanks EFBState knows, in its order: (short key, name). Tank `k` is `tank_<k>` gallons with
    /// capacity `tankcap_<k>`.
    pub const TANKS: [(&'static str, &'static str); 11] = [
        ("c", "Center"),
        ("c2", "Center 2"),
        ("c3", "Center 3"),
        ("lm", "Left main"),
        ("la", "Left aux"),
        ("lt", "Left tip"),
        ("rm", "Right main"),
        ("ra", "Right aux"),
        ("rt", "Right tip"),
        ("x1", "External 1"),
        ("x2", "External 2"),
    ];

    pub fn get(&self, key: &str) -> Option<f64> {
        self.values.get(key).copied()
    }

    /// The tanks the aircraft has (capacity > 0.05 gal): (`tank_<k>` key, name, gallons, capacity).
    pub fn tanks(&self) -> Vec<(String, &'static str, f64, f64)> {
        let mut out = Vec::new();
        for (k, name) in Self::TANKS {
            let Some(cap) = self.get(&format!("tankcap_{k}")) else { continue };
            if cap <= 0.05 {
                continue;
            }
            let key = format!("tank_{k}");
            let gal = self.get(&key).unwrap_or(0.0);
            out.push((key, name, gal, cap));
        }
        out
    }

    /// The payload stations (`pl_n`, at most 12): (index from 1, name, pounds `pl_w<i>`).
    pub fn stations(&self) -> Vec<(usize, String, f64)> {
        let n = self.get("pl_n").unwrap_or(0.0).min(12.0) as i64;
        (1..=n.max(0) as usize)
            .map(|i| {
                let name = self
                    .station_names
                    .get(i - 1)
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .unwrap_or_else(|| format!("Station {i}"));
                (i, name, self.get(&format!("pl_w{i}")).unwrap_or(0.0))
            })
            .collect()
    }
}

/// One of the nearest airports (`near[i]`: `id`, `lat`, `lon`, `elev` ft, `dist` nm, `brg` true).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct EfbNearby {
    pub id: String,
    pub lat: f64,
    pub lon: f64,
    /// `elev`
    pub elev_ft: f64,
    /// `dist`
    pub dist_nm: f64,
    /// `brg`: true bearing, degrees.
    pub bearing: f64,
    /// The entry as received.
    pub extra: crate::Extra,
}

/// `apt`: `icao`, `name`, `lat`, `lon`, `elev` ft, `runways`, `freqs`.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct EfbAirport {
    pub icao: String,
    /// `name`; EFBState shows the ICAO when it is missing.
    pub name: Option<String>,
    pub lat: f64,
    pub lon: f64,
    /// `elev`
    pub elev_ft: f64,
    pub runways: Vec<EfbRunway>,
    pub frequencies: Vec<EfbFrequency>,
    /// The `"apt"` object as received (its runways' and frequencies' own keys too).
    pub extra: crate::Extra,
}

/// One runway as MSFS's facility data gives it (`runways[i]`). Number 1–36 is a heading, 37–44 a compass point
/// (N, NE, …); designator 0 none, 1 L, 2 R, 3 C, 4 W, 5 A, 6 B; `s_num` 0 = one-ended.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct EfbRunway {
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// `elev`, ft.
    pub elev_ft: Option<f64>,
    /// `hdg`: the primary end's true heading.
    pub heading: f64,
    pub len_ft: f64,
    /// `wid_ft`
    pub width_ft: f64,
    pub p_num: i64,
    pub p_des: i64,
    pub s_num: i64,
    pub s_des: i64,
    /// MSFS's surface code (0 concrete, 1 grass, 4 asphalt, …).
    pub surface: i64,
}

/// One frequency (`freqs[i]`: `type` (MSFS's code: 1 ATIS … 6 Tower …), `hz`, `name`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct EfbFrequency {
    /// `type`
    pub kind: i64,
    pub hz: i64,
    pub name: String,
}
