//! DCS World. With the base on this PC, DCS drives its force itself through DirectInput, so Trim hands the base
//! over while DCS.exe runs (ffb.rs `hand_over`: Trim frees only its own effects and sends nothing else) and takes
//! it back when DCS exits. Trim also reads DCS's telemetry for status (and later lights, buttons and the deck).
//!
//! Telemetry comes from the one Export.lua that remote-desk installs (see docs/dcs-contract.md). It sends each
//! line to 127.0.0.1:47618 (the remote-desk agent, for the base-on-Mac path) and to 127.0.0.1:47619 (here):
//!   {"src":"dcs","sim":{"ias":…,"g":…,"title":"FA-18C_hornet","flying":true,…}}
//! with MSFS's keys, units and signs, 30–60 times a second in a cockpit, and {"flying":false} once a second in
//! the menus.

use crate::log;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const TELEMETRY_PORT: u16 = 47619;

/// Process names that mean DCS owns the base. The dedicated server ("DCS_server.exe") has no cockpit and no
/// force feedback, so it isn't one.
const PROCESSES: &[&str] = &["dcs.exe"];

#[derive(Default)]
struct Telemetry {
    latest: Option<Value>,
    at: Option<Instant>,
    packets: u64,
}

pub struct Dcs {
    running: AtomicBool,
    telemetry: Mutex<Telemetry>,
}

#[derive(serde::Serialize)]
pub struct DcsStatus {
    pub running: bool,
    /// Seconds since the last telemetry line, if any came.
    pub age: Option<f64>,
    pub packets: u64,
    pub flying: Option<bool>,
    pub title: Option<String>,
    pub ias: Option<f64>,
    pub g: Option<f64>,
}

impl Dcs {
    pub fn start() -> Arc<Dcs> {
        // checked once before returning, so Trim never resets the base under a DCS that was already running
        let first = dcs_process_running();
        if first {
            log("dcs: running at start (DCS drives the base's force)");
        }
        let d = Arc::new(Dcs { running: AtomicBool::new(first), telemetry: Mutex::new(Telemetry::default()) });
        {
            let d = d.clone();
            std::thread::Builder::new()
                .name("dcs-watch".into())
                .spawn(move || loop {
                    let now = dcs_process_running();
                    if now != d.running.swap(now, Ordering::SeqCst) {
                        log(if now { "dcs: running (DCS drives the base's force)" } else { "dcs: closed" });
                    }
                    std::thread::sleep(Duration::from_secs(1));
                })
                .ok();
        }
        {
            let d = d.clone();
            std::thread::Builder::new().name("dcs-telemetry".into()).spawn(move || d.listen()).ok();
        }
        d
    }

    /// DCS.exe is running: Trim must not drive force.
    pub fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn status(&self) -> DcsStatus {
        let t = self.telemetry.lock().unwrap_or_else(|e| e.into_inner());
        let sim = t.latest.as_ref();
        let num = |k: &str| sim.and_then(|s| s.get(k)).and_then(|v| v.as_f64());
        DcsStatus {
            running: self.running(),
            age: t.at.map(|a| a.elapsed().as_secs_f64()),
            packets: t.packets,
            flying: sim.and_then(|s| s.get("flying")).and_then(|v| v.as_bool()),
            title: sim.and_then(|s| s.get("title")).and_then(|v| v.as_str()).map(String::from),
            ias: num("ias"),
            g: num("g"),
        }
    }

    fn listen(&self) {
        let sock = loop {
            match std::net::UdpSocket::bind(("127.0.0.1", TELEMETRY_PORT)) {
                Ok(s) => break s,
                Err(e) => {
                    log(&format!("dcs: can't listen on {TELEMETRY_PORT} ({e}); trying again in 10 s"));
                    std::thread::sleep(Duration::from_secs(10));
                }
            }
        };
        let mut buf = vec![0u8; 65536];
        let mut first = true;
        loop {
            let Ok(n) = sock.recv(&mut buf) else { continue };
            let Ok(v) = serde_json::from_slice::<Value>(&buf[..n]) else { continue };
            if v.get("src").and_then(|s| s.as_str()) != Some("dcs") {
                continue;
            }
            let Some(sim) = v.get("sim") else { continue };
            if first {
                first = false;
                log("dcs: telemetry arriving");
            }
            let mut t = self.telemetry.lock().unwrap_or_else(|e| e.into_inner());
            // a menu heartbeat ({"flying":false} only) keeps the last aircraft's numbers but marks them stale
            if sim.as_object().map_or(false, |o| o.len() > 1) || t.latest.is_none() {
                t.latest = Some(sim.clone());
            } else if let Some(o) = t.latest.as_mut().and_then(|l| l.as_object_mut()) {
                o.insert("flying".into(), Value::Bool(false));
            }
            t.at = Some(Instant::now());
            t.packets += 1;
        }
    }
}

fn dcs_process_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_ascii_lowercase();
            if PROCESSES.contains(&name.as_str()) {
                found = true;
                break;
            }
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
        found
    }
}
