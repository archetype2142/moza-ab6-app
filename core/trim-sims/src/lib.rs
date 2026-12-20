//! The sims on the PC → trim-proto messages (docs/core-plan.md §2 trim-sims).
//! - [`dcs`]: the Export.lua UDP packet (docs/dcs-contract.md §1), on any platform.
//! - [`msfs`] (Windows only): SimConnect.

pub mod dcs;
#[cfg(windows)]
pub mod msfs;

use trim_proto::{Message, SimEvent};

/// A sim source on this machine.
pub trait Sim: Send {
    /// Every message that arrived since the last poll (never blocks).
    fn poll(&mut self) -> Vec<Message>;
    /// A sim event from Trim (autopilot, gear, …). Sims without events ignore it.
    fn event(&mut self, _e: &SimEvent) {}
}

/// All the sims this platform has: DCS everywhere, MSFS on Windows.
pub fn all() -> Vec<Box<dyn Sim>> {
    todo!()
}
