//! msfs-force.txt: once a second while live sim data drives the stick, the sim's numbers and each part of the force,
//! for checking a flight afterwards (FlightSim.dumpLive in Swift, force_loop's dump on Windows). Same lines as
//! today; the lines whose numbers live inside the feel engine come from its parts.

use crate::device::FfbStatus;
use crate::state::State;
use trim_proto::{SimData, Source};

fn yn(b: bool) -> &'static str {
    if b { "Y" } else { "n" }
}

pub fn lines(s: &State, d: &SimData, ffb: &FfbStatus, dcs_lines: u64, stamp: &str) -> Vec<String> {
    let v = |x: f64, y: f64| format!("x {x:+.3} y {y:+.3}");
    let stick = [s.stick.normalized(0), s.stick.normalized(1)];
    let f = &s.feel_raw;
    let live = f.live.as_ref();
    let mut l = vec![
        stamp.to_string(),
        format!(
            "ias {:.0} g {:.2} aoa {:.1}/{:.1} stall {} gnd {} ap {} elev {:.3} ail {:.3} yoke {:.3},{:.3}",
            d.ias, d.g, d.aoa, d.stall_aoa, yn(d.stall_warning), yn(d.on_ground), yn(d.autopilot), d.elevator, d.aileron, d.yoke_x, d.yoke_y
        ),
        format!(
            "accel x {:.2} y {:.2} z {:.2}  turb {:.2}  stick {}  apFlying {} ghost {}",
            d.ax, d.ay, d.az, f.turb, v(stick[0], stick[1]), yn(f.ap_flying), yn(f.ghost_on)
        ),
        format!(
            "feel speed {:.0} onset {:.2} flutter {:.2} stall {:.2}",
            live.map_or(0.0, |l| l.speed),
            live.map_or(0.0, |l| l.onset),
            live.map_or(0.0, |l| l.flutter),
            f.stall
        ),
        format!(
            "ap: wants stick {} taken over {} takeover {:.2} bank {:.1} goal x {:+.3} y {:+.3} last let-go: {}",
            yn(s.settings.ap_moves_stick), yn(f.ap_taken_over), f.takeover, d.bank, f.ap_goal.x, f.ap_goal.y, f.takeover_note
        ),
        format!("G load {:.2}", f.load),
        format!(
            "source {} title {}  DCS force relay: {} lines {} running {}{}",
            if d.source == Source::Dcs { "dcs" } else { "msfs" },
            d.title,
            if f.dcs_active { "on" } else { "off" },
            dcs_lines,
            f.dcs_running,
            if f.dcs_active && f.live_now { "  Trim shakes stepped back" } else { "" }
        ),
        format!("ground gs {:.1} kt rolled {:.0} m rumble {:.3}", d.ground_kt, f.rolled, f.ground_level),
        format!(
            "engine rpm {:.0} n1 {:.1} thr {:.2} starter {} shake {:.3}",
            d.rpm, d.n1, d.throttle, yn(d.starter == Some(true)), f.engine_level
        ),
    ];
    l.extend(s.parts.iter().map(|p| format!("{}: {}", p.name, v(p.x, p.y))));
    l.push(format!("sent: {}", v(s.force_now[0], s.force_now[1])));
    l.push(format!(
        "ffb: on {} halted {} blocks {} magnitudes {} sends {} failures {} error {}",
        s.force_on,
        s.halted(),
        ffb.blocks,
        ffb.last_sent,
        ffb.sends,
        ffb.failures,
        ffb.error.clone().unwrap_or_else(|| "none".into())
    ));
    let mut base: Vec<_> = s.base.iter().map(|(k, v)| format!("{}={v}", k.key())).collect();
    base.sort();
    l.push(format!("base: {}", base.join(" ")));
    l
}
