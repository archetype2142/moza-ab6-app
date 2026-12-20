//! The sims on the PC → trim-proto messages (docs/core-plan.md §2 trim-sims).
//! - [`dcs`]: the Export.lua UDP packet (docs/dcs-contract.md §1), on any platform.
//! - [`msfs`] (Windows only): SimConnect, ported from remote-desk host/src/sim_win.rs.
//!
//! Both produce exactly the messages the Mac gets through PC Viewer today, so trim-link's `Local` (sims on this
//! machine) and `Remote` (sims on the PC) hand trim-core the same thing.

pub mod addon_ap;
pub mod dcs;
#[cfg(windows)]
pub mod msfs;

use std::sync::Mutex;
use trim_proto::{Message, SimEvent};

/// A sim source on this machine.
pub trait Sim: Send {
    /// Every message that arrived since the last poll (never blocks).
    fn poll(&mut self) -> Vec<Message>;
    /// A sim event from Trim (autopilot, gear, …). Sims without events ignore it.
    fn event(&mut self, _e: &SimEvent) {}
}

/// All the sims this platform has: DCS (listening on [`trim_proto::PORT_DCS_TRIM`]) everywhere, MSFS on Windows.
/// A sim whose port is taken is left out (and logged).
pub fn all() -> Vec<Box<dyn Sim>> {
    let mut v: Vec<Box<dyn Sim>> = Vec::new();
    match dcs::Dcs::bind(trim_proto::PORT_DCS_TRIM) {
        Ok(d) => v.push(Box::new(d)),
        Err(e) => log(&format!("dcs: can't listen on 127.0.0.1:{} for DCS's export: {e}", trim_proto::PORT_DCS_TRIM)),
    }
    #[cfg(windows)]
    v.push(Box::new(msfs::Msfs::start()));
    v
}

type Logger = Box<dyn Fn(&str) + Send>;
static LOGGER: Mutex<Option<Logger>> = Mutex::new(None);

/// Where the sims' and links' log lines go (the app's log file). Until set they go to stderr.
pub fn set_logger(f: impl Fn(&str) + Send + 'static) {
    *LOGGER.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
}

/// A line to the same log (trim-link uses it too).
pub fn log(s: &str) {
    match LOGGER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some(f) => f(s),
        None => eprintln!("{s}"),
    }
}

static JOY: Mutex<String> = Mutex::new(String::new());

/// What the stick is on this PC ("vjoy 1", "xbox", "none", "moza", …), sent in every sim packet's `joy` as the
/// agent does today. Empty until set.
pub fn set_joy(kind: &str) {
    *JOY.lock().unwrap_or_else(|e| e.into_inner()) = kind.to_string();
}

pub(crate) fn joy() -> String {
    JOY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
