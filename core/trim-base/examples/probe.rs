//! Reads the base and writes nothing: firmware, temperature, travel calibration status, every documented setting,
//! and the travel-shaping settings.
//!
//!     cargo run -p trim-base --example probe -- --probe
//!
//! It opens only the settings (serial) port, read-only: every write is refused before it reaches the gate's rules,
//! and HID isn't opened, so no force can go out. Quit Trim (and MOZA Cockpit) first: two programs on one serial
//! port take each other's replies. On macOS the probe checks that and stops if another process holds the port.

use trim_base::{hw, Base, BaseParam};

fn main() {
    if !std::env::args().any(|a| a == "--probe") {
        eprintln!("Reads the MOZA base's firmware, settings and travel settings over its serial port. Writes nothing.");
        eprintln!("Quit Trim and MOZA Cockpit first, then run with --probe.");
        std::process::exit(2);
    }
    let ports = hw::serial_candidates();
    if ports.is_empty() {
        eprintln!("No MOZA serial port (USB VID 346E) found.");
        std::process::exit(1);
    }
    for p in &ports {
        if let Some(holders) = held_by_others(p) {
            eprintln!("{p} is open in another program (pid {holders}). Quit it first; nothing was sent.");
            std::process::exit(1);
        }
    }
    let base = match Base::open_read_only() {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Couldn't open the base's settings port: {e}");
            std::process::exit(1);
        }
    };
    let info = base.info();
    println!("firmware {}", info.firmware);
    println!("MCU temperature {}", info.mcu_temp.map_or("no reply".into(), |t| format!("{t:.2} °C")));
    println!(
        "travel calibration {}",
        match info.calibration {
            Some(0) => "never run".to_string(),
            Some(1) => "running".into(),
            Some(2) => "done".into(),
            Some(3) => "failed".into(),
            Some(v) => format!("status {v}"),
            None => "no reply".into(),
        }
    );
    println!();
    for p in BaseParam::documented_all() {
        let v = base.get(p).map_or("no reply".into(), |v| v.to_string());
        println!("{:<20} {v}", p.key());
    }
    println!();
    println!("{}", base.read_travel_settings().text());
}

/// Other processes with `path` open (macOS: lsof). None if nobody else has it, or we can't tell.
#[cfg(target_os = "macos")]
fn held_by_others(path: &str) -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/lsof").arg("-t").arg(path).output().ok()?;
    let me = std::process::id().to_string();
    let pids: Vec<String> = String::from_utf8_lossy(&out.stdout).split_whitespace().filter(|p| *p != me).map(String::from).collect();
    (!pids.is_empty()).then(|| pids.join(", "))
}

#[cfg(not(target_os = "macos"))]
fn held_by_others(_path: &str) -> Option<String> {
    // Windows opens COM ports exclusively: if Trim or Cockpit holds it, the open fails instead.
    None
}
