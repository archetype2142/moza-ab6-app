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
    let mut l = vec![
        stamp.to_string(),
        format!(
            "ias {:.0} g {:.2} aoa {:.1}/{:.1} stall {} gnd {} ap {} elev {:.3} ail {:.3} yoke {:.3},{:.3}",
            d.ias, d.g, d.aoa, d.stall_aoa, yn(d.stall_warning), yn(d.on_ground), yn(d.autopilot), d.elevator, d.aileron, d.yoke_x, d.yoke_y
        ),
        format!("accel x {:.2} y {:.2} z {:.2}  stick {}  apFlying {}", d.ax, d.ay, d.az, v(stick[0], stick[1]), yn(s.ap_flying)),
        format!("ap: wants stick {} bank {:.1}", yn(s.settings.ap_moves_stick), d.bank),
        format!("G load {:.2}", d.g),
        format!(
            "source {} title {}  DCS force relay: {} lines {}",
            if d.source == Source::Dcs { "dcs" } else { "msfs" },
            d.title,
            if s.dcs_active { "on" } else { "off" },
            dcs_lines
        ),
        format!("ground gs {:.1} kt", d.ground_kt),
        format!("engine rpm {:.0} n1 {:.1} thr {:.2} starter {}", d.rpm, d.n1, d.throttle, yn(d.starter == Some(true))),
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
