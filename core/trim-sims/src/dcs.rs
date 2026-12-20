//! DCS World. The one Export.lua remote-desk installs (host/dcs/TrimExport.lua) sends `{"src":"dcs","sim":{…}}`
//! lines with MSFS's keys, units and signs (docs/dcs-contract.md §1) to 127.0.0.1:47618 (the agent) and
//! 127.0.0.1:47619 (Trim for Windows), at most 60 a second in a mission, and `{"src":"dcs","sim":{"flying":false}}`
//! once a second when paused or without an aircraft.
//!
//! Ported from remote-desk host/src/dcs_win.rs: this adds what the agent adds before the packet reaches Trim —
//! its own session id and a sequence number, `src` = dcs and the PC's stick kind in `joy` — so a packet read here
//! decodes exactly as the one Trim on the Mac gets. It also keeps the agent's sign check (logged once a minute).

use crate::log;
use serde_json::{Map, Value};
use std::net::UdpSocket;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use trim_proto::{Message, SimData, Telemetry};

/// When the last packet came, in ms since the first use (0: never).
static LAST_MS: AtomicU64 = AtomicU64::new(0);
static EPOCH: OnceLock<Instant> = OnceLock::new();

fn now_ms() -> u64 {
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// DCS is sending right now (a packet in the last 2.5 s: paused, it sends one a second). MSFS's "isn't running"
/// status packets are held back meanwhile.
pub fn live() -> bool {
    let last = LAST_MS.load(Ordering::Relaxed);
    last != 0 && now_ms().saturating_sub(last) < 2500
}

/// Listens for Export.lua's packets on one UDP port. Non-blocking: `poll` drains whatever has arrived.
pub struct Dcs {
    sock: UdpSocket,
    session: i64,
    seq: i64,
    buf: Vec<u8>,
    title: String,
    flowing: bool,
    count: u32,
    bad: u32,
    minute: Instant,
    check: SignCheck,
}

impl Dcs {
    /// Binds 127.0.0.1:`port` ([`trim_proto::PORT_DCS_TRIM`] for Trim for Windows, [`trim_proto::PORT_DCS_AGENT`]
    /// for the remote-desk agent; tests pass 0 for an ephemeral port).
    pub fn bind(port: u16) -> std::io::Result<Dcs> {
        let sock = UdpSocket::bind(("127.0.0.1", port))?;
        sock.set_nonblocking(true)?;
        // its own session id, so Trim never mistakes these for MSFS's packets (as dcs_win.rs: + 7)
        let session = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
            % 1_000_000_000) as i64
            + 7;
        Ok(Dcs {
            sock,
            session,
            seq: 0,
            buf: vec![0; 16384],
            title: String::new(),
            flowing: false,
            count: 0,
            bad: 0,
            minute: Instant::now(),
            check: SignCheck::default(),
        })
    }

    pub fn local_port(&self) -> u16 {
        self.sock.local_addr().map(|a| a.port()).unwrap_or(0)
    }

    /// One Export.lua datagram → its telemetry message, numbered as the agent numbers them. None for junk.
    fn take(&mut self, bytes: &[u8]) -> Option<Message> {
        let Some(m) = sim_object(bytes) else {
            self.bad += 1;
            return None;
        };
        LAST_MS.store(now_ms(), Ordering::Relaxed);
        if !self.flowing {
            self.flowing = true;
            log("dcs: the export is sending (a mission is running)");
        }
        self.count += 1;
        let t = m.get("title").and_then(Value::as_str).unwrap_or("");
        if !t.is_empty() && t != self.title {
            log(&format!("dcs: aircraft {t:?}"));
            self.title = t.to_string();
        }
        self.check.feed(&m);
        let mut m = m;
        m.insert("joy".into(), Value::from(crate::joy()));
        self.seq += 1;
        Some(Message::Telemetry(Telemetry {
            session: Some(self.session),
            seq: self.seq,
            sim: SimData::from_json(&m, Some("dcs")),
            extra: Default::default(),
        }))
    }

    fn housekeeping(&mut self) {
        if self.flowing && !live() {
            self.flowing = false;
            self.title.clear();
            log("dcs: the export stopped (mission over, DCS paused in a menu, or closed)");
        }
        if self.minute.elapsed() >= Duration::from_secs(60) {
            if self.count > 0 || self.bad > 0 {
                log(&format!("dcs: {} packets in the last minute, {} unreadable", self.count, self.bad));
            }
            self.check.report();
            self.count = 0;
            self.bad = 0;
            self.minute = Instant::now();
        }
    }
}

impl crate::Sim for Dcs {
    fn poll(&mut self) -> Vec<Message> {
        let mut out = Vec::new();
        let mut buf = std::mem::take(&mut self.buf);
        loop {
            match self.sock.recv_from(&mut buf) {
                Ok((n, from)) => {
                    if from.ip().is_loopback() {
                        out.extend(self.take(&buf[..n]));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                // WouldBlock: drained. Windows' 10054 (an earlier send's ICMP) and anything else: next poll.
                Err(_) => break,
            }
        }
        self.buf = buf;
        self.housekeeping();
        out
    }
}

/// `{"src":"dcs","sim":{…}}` → the sim object (an older TrimExport.lua sent the bare sim object). None for junk.
pub fn sim_object(bytes: &[u8]) -> Option<Map<String, Value>> {
    let Ok(Value::Object(mut top)) = serde_json::from_slice::<Value>(bytes.trim_ascii()) else { return None };
    match top.remove("sim") {
        Some(Value::Object(m)) => Some(m),
        Some(_) => None,
        None => Some(top),
    }
}

/// Checks the export's sign conventions against the aircraft's own motion (a right bank turns right; a steep
/// nose-up climbs), since DCS documents neither. As dcs_win.rs.
#[derive(Default)]
struct SignCheck {
    prev: Option<(Instant, f64)>,
    bank_agree: u32,
    bank_disagree: u32,
    pitch_agree: u32,
    pitch_disagree: u32,
}

impl SignCheck {
    /// MSFS's conventions on the wire: bank + left wing down (so a right turn has bank < 0), pitch + nose down.
    fn feed(&mut self, m: &Map<String, Value>) {
        let f = |k: &str| m.get(k).and_then(Value::as_f64);
        let gnd = m.get("gnd").and_then(Value::as_bool).unwrap_or(false);
        let flying = m.get("flying").and_then(Value::as_bool).unwrap_or(true);
        let now = Instant::now();
        let hdg = f("hdg_t").or_else(|| f("hdg"));
        if gnd || !flying {
            self.prev = hdg.map(|h| (now, h));
            return;
        }
        if let (Some(h), Some(bank), Some((t0, h0))) = (hdg, f("bank"), self.prev) {
            let dt = now.duration_since(t0).as_secs_f64();
            if dt > 0.005 && dt < 0.5 {
                let rate = ((h - h0 + 540.0) % 360.0 - 180.0) / dt; // deg/s, + = turning right
                if bank.abs() > 20.0 && bank.abs() < 70.0 && rate.abs() > 2.0 {
                    if (rate > 0.0) == (bank < 0.0) {
                        self.bank_agree += 1
                    } else {
                        self.bank_disagree += 1
                    }
                }
            }
        }
        self.prev = hdg.map(|h| (now, h));
        if let (Some(pitch), Some(vs)) = (f("pitch"), f("vs")) {
            if pitch.abs() > 15.0 && vs.abs() > 3000.0 {
                if (vs > 0.0) == (pitch < 0.0) {
                    self.pitch_agree += 1
                } else {
                    self.pitch_disagree += 1
                }
            }
        }
    }

    fn report(&mut self) {
        if self.bank_agree + self.bank_disagree + self.pitch_agree + self.pitch_disagree == 0 {
            return;
        }
        log(&format!(
            "dcs: sign check: bank (+ = left wing down) agrees with the turn {} times, disagrees {}; pitch (+ = nose down) agrees with the climb {} times, disagrees {}",
            self.bank_agree, self.bank_disagree, self.pitch_agree, self.pitch_disagree
        ));
        *self = SignCheck { prev: self.prev, ..Default::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sim;
    use std::net::Ipv4Addr;
    use trim_proto::Source;

    #[test]
    fn export_lua_packets_become_numbered_dcs_telemetry() {
        let mut d = Dcs::bind(0).unwrap();
        let port = d.local_port();
        assert!(port != trim_proto::PORT_DCS_TRIM && port != trim_proto::PORT_DCS_AGENT);
        let lua = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        // shaped from TrimExport.lua, not a capture
        lua.send_to(br#"{"src":"dcs","sim":{"ias":322.4,"aoa":5.1,"title":"Su-25T","flying":true}}"#, ("127.0.0.1", port))
            .unwrap();
        lua.send_to(br#"{"src":"dcs","sim":{"flying":false}}"#, ("127.0.0.1", port)).unwrap();
        lua.send_to(br#"{"ias":100}"#, ("127.0.0.1", port)).unwrap(); // an older export: the bare object
        lua.send_to(b"junk", ("127.0.0.1", port)).unwrap();
        let start = Instant::now();
        let mut got = Vec::new();
        while got.len() < 3 && start.elapsed() < Duration::from_secs(2) {
            got.extend(d.poll());
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(got.len(), 3, "{got:?}");
        let tel: Vec<&Telemetry> = got
            .iter()
            .map(|m| match m {
                Message::Telemetry(t) => t,
                other => panic!("{other:?}"),
            })
            .collect();
        assert!(tel.iter().all(|t| t.sim.source == Source::Dcs && t.session == tel[0].session));
        assert_eq!(tel.iter().map(|t| t.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(tel[0].sim.title, "Su-25T");
        assert_eq!(tel[0].sim.aoa, 5.1);
        assert!(tel[1].sim.menu);
        assert_eq!(tel[2].sim.ias, 100.0);
        assert!(live());
    }
}
