//! `SimData`: one packet of live flight data, field for field what Sources/Fly/SimLink.swift reads.
//!
//! Values are the sim's own, in MSFS's conventions (DCS is converted to them on the PC, docs/dcs-contract.md §1):
//! pitch degrees **negative nose up**, bank degrees **positive left wing down**, speeds knots, vertical speed
//! ft/min, altitudes feet, body accelerations ft/s² (x lateral, y vertical, z along the nose).
//!
//! Field names are the Swift property names in snake_case; the wire key is noted where it differs. Types and
//! defaults are Swift's: a plain number is 0 when the packet lacks it (except `g`, 1), a flag is false, and the
//! fields Swift keeps optional (the flight deck, the cockpit switches) are `Option` here too.
//!
//! Serde (de)serializes `SimData` as the wire's `"sim"` object, so recordings and the wire agree.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Which sim sent the packet: the top-level (or sim-level) `"src"`; MSFS when absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Msfs,
    Dcs,
}

/// `state` on the wire. Precedence when several hold: crashed, menu, paused, cinematic, flying. trim-link's Ingest
/// holds menu/paused off (as flying) for 1 s while the aircraft is clearly flying.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SimState {
    /// In a flight, running.
    Flying,
    /// Pause_EX1 reports any pause (full, active or sim pause).
    Paused,
    /// No flight running: the Sim system event / state says stopped (SimStop). (IS AIRCRAFT is sent as `is_ac` but
    /// not used until it has been seen reading 1 in a real flight.) MSFS 2024's career and mission screens can still
    /// report a running sim, so the agent keeps its stillness check in `menu`.
    Menu,
    /// IS IN RTC: one of the sim's real-time cinematics (intro or outro camera); the aircraft isn't flown.
    Cinematic,
    /// The Crashed system event, until the next SimStart or FlightLoaded.
    Crashed,
}

impl SimState {
    pub fn name(self) -> &'static str {
        match self {
            SimState::Flying => "flying",
            SimState::Paused => "paused",
            SimState::Menu => "menu",
            SimState::Cinematic => "cinematic",
            SimState::Crashed => "crashed",
        }
    }
    pub fn from_name(s: &str) -> Option<SimState> {
        Some(match s {
            "flying" => SimState::Flying,
            "paused" => SimState::Paused,
            "menu" => SimState::Menu,
            "cinematic" => SimState::Cinematic,
            "crashed" => SimState::Crashed,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SimData {
    pub ias: f64,
    /// Normal load factor, G. 1 when the packet lacks it.
    pub g: f64,
    /// Degrees.
    pub aoa: f64,
    /// `stall_aoa`: the type's stall AoA, degrees; 0 = unknown.
    pub stall_aoa: f64,
    /// `stall`
    pub stall_warning: bool,
    /// `over`
    pub overspeed: bool,
    /// Degrees, negative nose up.
    pub pitch: f64,
    /// Degrees, positive left wing down.
    pub bank: f64,
    /// `hdg`: magnetic, degrees.
    pub heading: f64,
    /// ft/min.
    pub vs: f64,
    /// Body accelerations, ft/s²: x lateral, y vertical, z along the nose.
    pub ax: f64,
    pub ay: f64,
    pub az: f64,
    /// `gnd`
    pub on_ground: bool,
    /// `gear` (> 0.5)
    pub gear_down: bool,
    pub gear_pct: f64,
    pub flaps: f64,
    pub rpm: f64,
    pub n1: f64,
    /// `thr`: 0–1.
    pub throttle: f64,
    /// `ap`
    pub autopilot: bool,
    /// `trim_e`
    pub trim_elevator: f64,
    /// `trim_a`
    pub trim_aileron: f64,
    /// Where the sim thinks the pilot's stick is (−1…1): it moves only if MSFS sees a stick.
    pub yoke_x: f64,
    pub yoke_y: f64,
    /// Design speeds, knots (0 when the aircraft doesn't say).
    pub vs0: f64,
    pub vs1: f64,
    pub vc: f64,
    pub vne: f64,
    /// `alt`
    pub alt_ft: f64,
    /// `agl`
    pub agl_ft: f64,
    /// `gs`
    pub ground_kt: f64,
    pub tas: f64,
    /// `elev`: control surface, −1…1 (+ = trailing edge up).
    pub elevator: f64,
    /// `ail`
    pub aileron: f64,
    // autopilot panel
    /// `ap_hdg`
    pub ap_heading: bool,
    /// `ap_alt`
    pub ap_altitude: bool,
    /// `ap_vs`
    pub ap_vs: bool,
    /// `ap_nav`
    pub ap_nav: bool,
    /// `ap_apr`
    pub ap_approach: bool,
    /// `ap_flc`
    pub ap_flc: bool,
    /// `ap_yd`
    pub ap_yaw_damper: bool,
    /// `ap_hdg_v`
    pub ap_heading_bug: f64,
    /// `ap_alt_v`
    pub ap_altitude_set: f64,
    /// `ap_vs_v`
    pub ap_vs_set: f64,
    /// `ap_spd_v`
    pub ap_speed_set: f64,
    /// `pbrake`
    pub parking_brake: bool,
    /// `l_nav`, `l_bcn`, `l_strb`, `l_land`, `l_taxi`
    pub light_nav: bool,
    pub light_beacon: bool,
    pub light_strobe: bool,
    pub light_landing: bool,
    pub light_taxi: bool,
    /// `flap_idx`
    pub flap_index: i64,
    /// `flap_n`
    pub flap_positions: i64,
    /// `fuel`
    pub fuel_gal: f64,
    /// `wind`
    pub wind_kt: f64,
    /// `wind_dir`
    pub wind_from: f64,
    // flight deck: position, route, radios, engine (None until the PC's agent sends them)
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// `hdg_t`
    pub hdg_true: Option<f64>,
    /// `trk`
    pub track: Option<f64>,
    pub magvar: Option<f64>,
    /// `gps_fp`
    pub gps_plan: bool,
    pub wp_next: String,
    pub wp_prev: String,
    pub wp_next_lat: Option<f64>,
    pub wp_next_lon: Option<f64>,
    pub wp_prev_lat: Option<f64>,
    pub wp_prev_lon: Option<f64>,
    pub wp_dist: Option<f64>,
    pub wp_brg: Option<f64>,
    /// `wp_ete`
    pub wp_ete: Option<f64>,
    /// `dest_ete`
    pub dest_ete: Option<f64>,
    pub xtk: Option<f64>,
    pub com1: Option<f64>,
    /// `com1_sb`
    pub com1_stby: Option<f64>,
    pub nav1: Option<f64>,
    /// `nav1_sb`
    pub nav1_stby: Option<f64>,
    pub xpdr: Option<i64>,
    /// `ff`
    pub fuel_flow: Option<f64>,
    pub oil_t: Option<f64>,
    pub oil_p: Option<f64>,
    pub fuel_cap: Option<f64>,
    pub title: String,
    pub atc_id: String,
    /// Which sim sent it (`"src"`, top level or inside `"sim"`).
    pub source: Source,
    /// `eng` (at most `n_eng`, at most 4): one entry per engine when the aircraft has more than one.
    pub engines: Vec<SimEngine>,
    /// The loaded flight plan, departure to arrival (sent every few seconds; keeping it between packets is the
    /// receiver's job, see trim-link).
    pub route: Option<Vec<SimRoutePoint>>,
    /// `route_v`
    pub route_version: Option<i64>,
    pub plan: Option<SimPlan>,
    /// The electric fuel pump as the 2024 C172 reports it.
    pub fs_pump1: Option<bool>,
    /// MSFS's menus, or paused: `menu` > 0.5, or `flying` false, or all three accelerations exactly 0 with |g| < 0.3,
    /// or (Trim-core only) a `state` other than flying.
    pub menu: bool,
    // the cockpit's switches (None until the PC sends them)
    /// `bat`
    pub battery: Option<bool>,
    /// `alt_sw`
    pub alternator: Option<bool>,
    pub avionics: Option<bool>,
    pub fuel_pump: Option<bool>,
    /// `mag_l`, `mag_r`
    pub mag_left: Option<bool>,
    pub mag_right: Option<bool>,
    pub starter: Option<bool>,
    pub mixture: Option<f64>,
    /// `pitot`
    pub pitot_heat: Option<bool>,
    pub running: Option<bool>,
    /// `gear_retract`
    pub gear_retractable: Option<bool>,
    /// `eng_type`: 0 piston, 1 jet, 2 none, 3 helo turbine, 4 rocket, 5 turboprop.
    pub engine_type: Option<i64>,
    /// `volts`
    pub bus_volts: Option<f64>,
    /// What the stick is on the PC: "vjoy 1", "xbox", "none", or "" (nothing sent yet).
    pub joy: String,
    /// In flight (true) or in the menus (false); None until the PC has said.
    pub flying: Option<bool>,
    // Trim-core additions for trim-feel (SimLink.swift doesn't read these). Raw MSFS values and signs, None when
    // the PC doesn't send them.
    /// `brake_l`: BRAKE LEFT POSITION, 0–1 (percent over 100).
    pub brake_left: Option<f64>,
    /// `brake_r`: BRAKE RIGHT POSITION, 0–1 (percent over 100).
    pub brake_right: Option<f64>,
    /// `rot_x`: pitch rate, degrees per second, signed like the wire's `pitch`: + = nose going down.
    /// Body-axis rates in both sims: MSFS ROTATION VELOCITY BODY X, DCS LoGetAngularVelocity (each agent maps
    /// axes and flips signs to this contract; both mappings still await their live "rate check").
    pub rot_x: Option<f64>,
    /// `rot_y`: yaw rate, degrees per second, signed like `hdg`: + = yawing right.
    /// MSFS: ROTATION VELOCITY BODY Y.
    pub rot_y: Option<f64>,
    /// `rot_z`: roll rate, degrees per second, signed like `bank`: + = rolling left wing down.
    /// MSFS: ROTATION VELOCITY BODY Z.
    pub rot_z: Option<f64>,
    /// `nose_gnd`: GEAR IS ON GROUND:0, the centre gear. On a tricycle that's the nosewheel; on a taildragger
    /// it should be the tailwheel (not yet checked live).
    pub nose_on_ground: Option<bool>,
    // Added for the MOZA comparison (2026-12-20), same rules: raw MSFS values, None when not sent.
    /// `q`: DYNAMIC PRESSURE, pounds per square foot.
    pub dyn_pressure: Option<f64>,
    /// `rho`: AMBIENT DENSITY, kilograms per cubic metre.
    pub density: Option<f64>,
    /// `mach`: AIRSPEED MACH.
    pub mach: Option<f64>,
    /// `mmo`: MACH MAX OPERATE, Mach.
    pub mmo: Option<f64>,
    /// `rw_x`: RELATIVE WIND VELOCITY BODY X, feet per second.
    pub rel_wind_x: Option<f64>,
    /// `rw_y`: RELATIVE WIND VELOCITY BODY Y, feet per second.
    pub rel_wind_y: Option<f64>,
    /// `rw_z`: RELATIVE WIND VELOCITY BODY Z, feet per second.
    pub rel_wind_z: Option<f64>,
    /// `elev_deg`: ELEVATOR DEFLECTION, degrees.
    pub elevator_deg: Option<f64>,
    /// `ail_l_deg`: AILERON LEFT DEFLECTION, degrees.
    pub aileron_left_deg: Option<f64>,
    /// `ail_r_deg`: AILERON RIGHT DEFLECTION, degrees.
    pub aileron_right_deg: Option<f64>,
    /// `spoil_h`: SPOILERS HANDLE POSITION, 0–1.
    pub spoiler_handle: Option<f64>,
    /// `spoil_l`: SPOILERS LEFT POSITION, 0–1.
    pub spoiler_left: Option<f64>,
    /// `spoil_r`: SPOILERS RIGHT POSITION, 0–1.
    pub spoiler_right: Option<f64>,
    /// `prop_thr`: PROP THRUST:1, pounds.
    pub prop_thrust: Option<f64>,
    /// `prop_rpm`: PROP RPM:1, rpm.
    pub prop_rpm: Option<f64>,
    /// `comp0`: CONTACT POINT COMPRESSION:0, 0–1 (the aircraft's contact point 0, usually the nose or tail wheel).
    pub contact_compress_0: Option<f64>,
    /// `comp1`: CONTACT POINT COMPRESSION:1, 0–1.
    pub contact_compress_1: Option<f64>,
    /// `comp2`: CONTACT POINT COMPRESSION:2, 0–1.
    pub contact_compress_2: Option<f64>,
    /// `state`: what the sim itself says it's doing (its system events, IS IN RTC, IS AIRCRAFT), as opposed to
    /// the stillness guess behind `menu`. None from a PC that doesn't send it (DCS, older agents).
    pub state: Option<SimState>,
    // Added for DCS (remote-desk 71cc741), same rules; `mach`, `rot_*` and `eng` are shared with MSFS above.
    /// `beta`: sideslip, degrees (DCS LoGetAngleOfSideSlip; sign not yet checked live).
    pub beta: Option<f64>,
    /// `spdbrk`: speedbrake, 0–1 (DCS LoGetMechInfo).
    pub speedbrake: Option<f64>,
    /// `canopy`: canopy, 0–1, 0 = closed (DCS LoGetMechInfo; MSFS CANOPY OPEN).
    pub canopy: Option<f64>,
    /// `gun_rounds`: cannon rounds left (DCS LoGetPayloadInfo); a drop is a shot.
    pub gun_rounds: Option<i64>,
    /// `stores`: stores left on all stations (DCS LoGetPayloadInfo); a drop is a release.
    pub stores: Option<i64>,
    /// `chaff`: chaff left (DCS LoGetSnares).
    pub chaff: Option<i64>,
    /// `flares`: flares left (DCS LoGetSnares).
    pub flares: Option<i64>,
    /// `ap_moves_stick`: whether the autopilot moves the stick/yoke. False for the fly-by-wire Airbus add-ons (FBW
    /// A32NX, Fenix), whose sidesticks stay put with the AP on: skip AP follow there, keep takeover detection. None =
    /// not known, i.e. as before (follow). (`autopilot`, `ap`, includes the add-on's own AP-engaged L:vars, and the
    /// agent names the add-on in `ap_src`, not modelled.)
    pub ap_moves_stick: Option<bool>,
    /// `rotor_rpm`: main rotor rpm (MSFS ROTOR RPM:1; DCS has no generic source).
    pub rotor_rpm: Option<f64>,
    /// The `"sim"` object as received: keys not modelled here (`category`, `fs_pump2`, …) and the received form
    /// of those that are. Ignored by `==`.
    pub extra: crate::Extra,
}

impl Default for SimData {
    fn default() -> Self {
        SimData {
            ias: 0.0,
            g: 1.0,
            aoa: 0.0,
            stall_aoa: 0.0,
            stall_warning: false,
            overspeed: false,
            pitch: 0.0,
            bank: 0.0,
            heading: 0.0,
            vs: 0.0,
            ax: 0.0,
            ay: 0.0,
            az: 0.0,
            on_ground: false,
            gear_down: false,
            gear_pct: 0.0,
            flaps: 0.0,
            rpm: 0.0,
            n1: 0.0,
            throttle: 0.0,
            autopilot: false,
            trim_elevator: 0.0,
            trim_aileron: 0.0,
            yoke_x: 0.0,
            yoke_y: 0.0,
            vs0: 0.0,
            vs1: 0.0,
            vc: 0.0,
            vne: 0.0,
            alt_ft: 0.0,
            agl_ft: 0.0,
            ground_kt: 0.0,
            tas: 0.0,
            elevator: 0.0,
            aileron: 0.0,
            ap_heading: false,
            ap_altitude: false,
            ap_vs: false,
            ap_nav: false,
            ap_approach: false,
            ap_flc: false,
            ap_yaw_damper: false,
            ap_heading_bug: 0.0,
            ap_altitude_set: 0.0,
            ap_vs_set: 0.0,
            ap_speed_set: 0.0,
            parking_brake: false,
            light_nav: false,
            light_beacon: false,
            light_strobe: false,
            light_landing: false,
            light_taxi: false,
            flap_index: 0,
            flap_positions: 0,
            fuel_gal: 0.0,
            wind_kt: 0.0,
            wind_from: 0.0,
            lat: None,
            lon: None,
            hdg_true: None,
            track: None,
            magvar: None,
            gps_plan: false,
            wp_next: String::new(),
            wp_prev: String::new(),
            wp_next_lat: None,
            wp_next_lon: None,
            wp_prev_lat: None,
            wp_prev_lon: None,
            wp_dist: None,
            wp_brg: None,
            wp_ete: None,
            dest_ete: None,
            xtk: None,
            com1: None,
            com1_stby: None,
            nav1: None,
            nav1_stby: None,
            xpdr: None,
            fuel_flow: None,
            oil_t: None,
            oil_p: None,
            fuel_cap: None,
            title: String::new(),
            atc_id: String::new(),
            source: Source::Msfs,
            engines: Vec::new(),
            route: None,
            route_version: None,
            plan: None,
            fs_pump1: None,
            menu: false,
            battery: None,
            alternator: None,
            avionics: None,
            fuel_pump: None,
            mag_left: None,
            mag_right: None,
            starter: None,
            mixture: None,
            pitot_heat: None,
            running: None,
            gear_retractable: None,
            engine_type: None,
            bus_volts: None,
            joy: String::new(),
            flying: None,
            brake_left: None,
            brake_right: None,
            rot_x: None,
            rot_y: None,
            rot_z: None,
            nose_on_ground: None,
            dyn_pressure: None,
            density: None,
            mach: None,
            mmo: None,
            rel_wind_x: None,
            rel_wind_y: None,
            rel_wind_z: None,
            elevator_deg: None,
            aileron_left_deg: None,
            aileron_right_deg: None,
            spoiler_handle: None,
            spoiler_left: None,
            spoiler_right: None,
            prop_thrust: None,
            prop_rpm: None,
            contact_compress_0: None,
            contact_compress_1: None,
            contact_compress_2: None,
            state: None,
            beta: None,
            speedbrake: None,
            canopy: None,
            gun_rounds: None,
            stores: None,
            chaff: None,
            flares: None,
            rotor_rpm: None,
            ap_moves_stick: None,
            extra: crate::Extra::default(),
        }
    }
}

impl SimData {
    pub fn is_dcs(&self) -> bool {
        self.source == Source::Dcs
    }

    /// `menu` as it would read without the `state` term: the received object's own `menu` and `flying` keys and
    /// the stillness rule. For trim-link's guard, which holds a menu/paused `state` off while the aircraft is
    /// clearly flying. False for a SimData built in code (nothing was received).
    pub fn menu_without_state(&self) -> bool {
        crate::wire::menu_without_state(&self.extra)
    }

    /// Reads the wire's `"sim"` object exactly as SimLink.swift's `SimData.init` does. `src` is the packet's
    /// top-level `"src"`, which wins over one inside `"sim"`.
    pub fn from_json(sim: &serde_json::Map<String, serde_json::Value>, src: Option<&str>) -> SimData {
        crate::wire::sim_from_json(sim, src)
    }

    /// The wire's `"sim"` object: `extra` as received while it still decodes to these values; otherwise the typed
    /// fields (values that read the same when missing are left out) plus `extra`'s other keys. `source` is not in
    /// it (it goes at the packet's top level).
    pub fn to_json(&self) -> serde_json::Map<String, serde_json::Value> {
        crate::wire::sim_to_json(self)
    }
}

impl Serialize for SimData {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = self.to_json();
        if self.source == Source::Dcs && !m.contains_key("src") {
            m.insert("src".into(), "dcs".into());
        }
        m.serialize(s)
    }
}

impl<'de> Deserialize<'de> for SimData {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let m = serde_json::Map::<String, serde_json::Value>::deserialize(d)?;
        Ok(SimData::from_json(&m, None))
    }
}

/// One engine's numbers (`eng[i]`): `rpm`, `n1`, `thr`, `ff`, `oil_t`, `oil_p`.
#[derive(Clone, Debug, PartialEq, Default, Serialize, Deserialize)]
pub struct SimEngine {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rpm: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n1: Option<f64>,
    #[serde(rename = "thr", default, skip_serializing_if = "Option::is_none")]
    pub throttle: Option<f64>,
    #[serde(rename = "ff", default, skip_serializing_if = "Option::is_none")]
    pub fuel_flow: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oil_t: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oil_p: Option<f64>,
}

/// One point of the loaded flight plan (`route[i]`: `id`, `lat`, `lon`, `alt`, `kind`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SimRoutePoint {
    pub id: String,
    pub lat: f64,
    pub lon: f64,
    /// `alt`
    pub alt_ft: Option<f64>,
    /// A airport, I/V/N a fix, M a user point, P a traffic-pattern point (TAKEOFF, DOWNWIND…).
    pub kind: String,
}

impl SimRoutePoint {
    pub fn is_airport(&self) -> bool {
        self.kind == "A"
    }
    pub fn is_pattern(&self) -> bool {
        self.kind == "P"
    }
}

/// The loaded flight plan's summary (`plan`: `title`, `type`, `dep`, `dest`, `dep_name`, `dest_name`, `cruise`).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct SimPlan {
    pub title: String,
    /// `type`
    pub kind: String,
    pub dep: String,
    pub dest: String,
    pub dep_name: String,
    pub dest_name: String,
    /// `cruise`
    pub cruise_ft: Option<f64>,
}
