//! The running app minus screens (docs/core-plan.md §2 trim-core): the input loop, state, settings store, button
//! engine, commands. The only crate the UIs talk to.
//!
//! SKELETON from core-proto-link: `snapshot()` and `command()` with `todo!()` bodies. core-app owns this crate;
//! Snapshot and Command are placeholders for them to define (and to export with UniFFI).

pub use trim_base as base;
pub use trim_feel as feel;
pub use trim_link as link;
pub use trim_proto as proto;

/// Everything a screen draws, cheap to copy, polled at 30–60 Hz. Placeholder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {}

/// Every command a screen can give. Placeholder.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {}

pub struct Core {}

impl Core {
    pub fn start() -> Core {
        todo!()
    }

    pub fn snapshot(&self) -> Snapshot {
        todo!()
    }

    pub fn command(&self, _c: Command) {
        todo!()
    }
}
