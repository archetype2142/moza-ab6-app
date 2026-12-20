//! Transports (docs/core-plan.md §2 trim-link). Both implement [`Link`]:
//! - [`Remote`]: the base on the Mac, the sims on the PC. Binds 127.0.0.1:47615 (telemetry, games, EFB) and
//!   127.0.0.1:47617 (DCS force feedback) and sends stick frames and sim events to 127.0.0.1:47616 (PC Viewer).
//! - [`Local`]: the base and the sims on the same PC, through trim-sims.

mod local;
mod remote;

pub use local::Local;
pub use remote::{Remote, RemotePorts};

use trim_proto::Message;

pub trait Link {
    /// Every message that arrived since the last poll (never blocks).
    fn poll(&mut self) -> Vec<Message>;
    /// Sends a stick frame or sim event toward the sim.
    fn send(&mut self, m: Message);
}
