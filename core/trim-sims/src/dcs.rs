//! DCS World: the one Export.lua remote-desk installs sends `{"src":"dcs","sim":{…}}` lines with MSFS's keys,
//! units and signs to 127.0.0.1:47618 (the agent) and 127.0.0.1:47619 (Trim for Windows), 30–60 times a second in
//! a cockpit, and `{"src":"dcs","sim":{"flying":false}}` once a second when paused or without an aircraft.

use std::net::UdpSocket;
use trim_proto::Message;

/// Listens for Export.lua's packets on one UDP port.
pub struct Dcs {
    sock: UdpSocket,
}

impl Dcs {
    /// Binds 127.0.0.1:`port` ([`trim_proto::PORT_DCS_TRIM`] for Trim for Windows, [`trim_proto::PORT_DCS_AGENT`]
    /// for the remote-desk agent; tests pass 0 for an ephemeral port).
    pub fn bind(_port: u16) -> std::io::Result<Dcs> {
        todo!()
    }

    pub fn local_port(&self) -> u16 {
        self.sock.local_addr().map(|a| a.port()).unwrap_or(0)
    }
}

impl crate::Sim for Dcs {
    fn poll(&mut self) -> Vec<Message> {
        todo!()
    }
}

/// One Export.lua datagram → its messages. The source is always DCS, even if the line lacks `"src"`.
pub fn parse(_bytes: &[u8]) -> Vec<Message> {
    todo!()
}
