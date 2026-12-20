//! Read-only: watches the base's HID input (opened shared, next to Trim) and prints every report id it sees and
//! each change of axes, hat and buttons, for a few seconds. Never sends anything to the base.
//!
//! `cargo run -p trim-base --example hidwatch -- 20` (seconds)

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(15);
    let dev = match trim_base::hw::open_hid() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("no base: {e:?}");
            return;
        }
    };
    let start = Instant::now();
    let mut ids: BTreeMap<u8, u64> = BTreeMap::new();
    let mut last: Option<Vec<u8>> = None;
    let mut buf = [0u8; 128];
    while start.elapsed() < Duration::from_secs(secs) {
        let n = match dev.read_input(&mut buf, 100) {
            Ok(n) => n,
            Err(e) => {
                eprintln!("read: {e}");
                break;
            }
        };
        if n == 0 {
            continue;
        }
        let r = &buf[..n];
        *ids.entry(r[0]).or_default() += 1;
        if r[0] != 1 {
            println!("{:6.2}s report {:#04x} len {n}: {:02x?}", start.elapsed().as_secs_f64(), r[0], r);
            continue;
        }
        // print when anything beyond sensor noise changed
        let changed = match &last {
            None => true,
            Some(p) => {
                let axes_moved = (0..8).any(|i| {
                    let a = u16::from_le_bytes([r[1 + i * 2], r[2 + i * 2]]) as i32;
                    let b = u16::from_le_bytes([p[1 + i * 2], p[2 + i * 2]]) as i32;
                    (a - b).abs() > 1500
                });
                axes_moved || r[17..] != p[17..]
            }
        };
        if changed {
            let axes: Vec<i32> = (0..8).map(|i| u16::from_le_bytes([r[1 + i * 2], r[2 + i * 2]]) as i32 - 32768).collect();
            let st = trim_base::input::parse_report(r);
            let pressed: Vec<u32> = st.map(|s| (0..128).filter(|b| s.buttons[(*b / 64) as usize] & (1 << (b % 64)) != 0).collect()).unwrap_or_default();
            println!("{:6.2}s axes {axes:?} hat {:?} buttons {pressed:?}", start.elapsed().as_secs_f64(), st.and_then(|s| s.hat));
            last = Some(r.to_vec());
        }
    }
    println!("report ids seen: {ids:?}");
}
