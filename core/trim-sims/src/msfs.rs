//! Microsoft Flight Simulator through SimConnect (Windows only).

use trim_proto::{Message, SimEvent};

pub struct Msfs {}

impl Msfs {
    /// Starts the SimConnect thread (it connects whenever MSFS runs, and keeps trying).
    pub fn start() -> Msfs {
        todo!()
    }
}

impl crate::Sim for Msfs {
    fn poll(&mut self) -> Vec<Message> {
        todo!()
    }

    fn event(&mut self, _e: &SimEvent) {
        todo!()
    }
}
