use std::net::{SocketAddr, UdpSocket};
use trim_proto::Message;

/// Which ports [`Remote`] uses. [`RemotePorts::LIVE`] are today's; tests use ephemeral ones and never the live ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemotePorts {
    /// Bound: telemetry, host status, games, EFB.
    pub telemetry: u16,
    /// Bound: DCS force-feedback lines.
    pub ffb: u16,
    /// Sent to: stick frames and sim events.
    pub stick: u16,
}

impl RemotePorts {
    pub const LIVE: RemotePorts =
        RemotePorts { telemetry: trim_proto::PORT_TELEMETRY, ffb: trim_proto::PORT_FFB, stick: trim_proto::PORT_STICK };
}

pub struct Remote {
    telemetry: UdpSocket,
    ffb: UdpSocket,
    out: UdpSocket,
    stick_to: SocketAddr,
}

impl Remote {
    /// Binds today's ports on 127.0.0.1.
    pub fn bind() -> std::io::Result<Remote> {
        Remote::bind_ports(RemotePorts::LIVE)
    }

    /// Binds the given ports on 127.0.0.1 (0 = ephemeral, for tests).
    pub fn bind_ports(_p: RemotePorts) -> std::io::Result<Remote> {
        todo!()
    }

    /// The ports actually bound (telemetry, ffb).
    pub fn local_ports(&self) -> (u16, u16) {
        let p = |s: &UdpSocket| s.local_addr().map(|a| a.port()).unwrap_or(0);
        (p(&self.telemetry), p(&self.ffb))
    }

    pub fn stick_to(&self) -> SocketAddr {
        let _ = &self.out;
        self.stick_to
    }
}

impl crate::Link for Remote {
    fn poll(&mut self) -> Vec<Message> {
        todo!()
    }

    fn send(&mut self, _m: Message) {
        todo!()
    }
}
