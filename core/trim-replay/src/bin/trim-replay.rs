//! `trim-replay check <recording.jsonl> [--seed N]`: replay a recording through trim-feel and compare.
//! `trim-replay synth <dir>`: (re)write the SYNTHETIC recordings and their trim-feel goldens.

use std::process::ExitCode;
use trim_replay::{check, read_recording, record_outputs, synth, write_recording, Tolerance};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("check") if args.len() >= 2 => {
            let text = match std::fs::read_to_string(&args[1]) {
                Ok(t) => t,
                Err(e) => { eprintln!("{}: {e}", args[1]); return ExitCode::FAILURE; }
            };
            if trim_replay::is_swift_recording(&text) {
                let rec = match trim_replay::read_swift(&text) {
                    Ok(r) => r,
                    Err(e) => { eprintln!("{}: {e}", args[1]); return ExitCode::FAILURE; }
                };
                let seed = args.iter().position(|a| a == "--seed").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(1);
                let report = trim_replay::check_swift(&rec, seed, trim_replay::SwiftTolerance::default());
                print!("{} (Mac app recording)\n{}", args[1], report.summary());
                return if report.passed() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
            }
            let rec = match read_recording(&text) {
                Ok(r) => r,
                Err(e) => { eprintln!("{}: {e}", args[1]); return ExitCode::FAILURE; }
            };
            let seed = args.iter().position(|a| a == "--seed").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok())
                .or(rec.header.seed).unwrap_or(1);
            let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<f64>().ok());
            // the plan's 1 s / 5% only holds for the same RNG; Swift's noise against ours needs the cross-RNG tolerance
            let mut tol = if rec.header.seed == Some(seed) { Tolerance::default() } else { Tolerance::independent_noise() };
            if let Some(w) = opt("--window") { tol.window = w; }
            if let Some(r) = opt("--rms") { tol.rms = r; }
            let report = check(&rec, seed, tol);
            print!("{} ({}{}), seed {seed}\n{}", rec.header.name, rec.header.source,
                   if rec.header.synthetic { ", SYNTHETIC" } else { "" }, report.summary());
            if report.passed() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
        }
        Some("synth") if args.len() >= 2 => {
            let dir = std::path::Path::new(&args[1]);
            for (name, mut rec) in synth::all() {
                record_outputs(&mut rec, synth::SEED);
                let path = dir.join(name);
                if let Err(e) = std::fs::write(&path, write_recording(&rec)) {
                    eprintln!("{}: {e}", path.display());
                    return ExitCode::FAILURE;
                }
                println!("wrote {} ({} lines)", path.display(), rec.lines.len());
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: trim-replay check <recording.jsonl> [--seed N] [--window S] [--rms FRACTION]\n       trim-replay synth <dir>");
            ExitCode::FAILURE
        }
    }
}
