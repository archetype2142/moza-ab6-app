use crate::Ingest;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Instant;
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

/// PC Viewer's UDP ports on this Mac. Non-blocking: `poll` drains whatever has arrived.
pub struct Remote {
    telemetry: UdpSocket,
    ffb: UdpSocket,
    out: UdpSocket,
    stick_to: SocketAddr,
    ingest: Ingest,
    clock: Instant,
    buf: Vec<u8>,
}

impl Remote {
    /// Binds today's ports on 127.0.0.1. Fails if another copy of Trim has them.
    pub fn bind() -> std::io::Result<Remote> {
        Remote::bind_ports(RemotePorts::LIVE)
    }

    /// Binds the given ports on 127.0.0.1 (0 = ephemeral, for tests).
    pub fn bind_ports(p: RemotePorts) -> std::io::Result<Remote> {
        let open = |port: u16| -> std::io::Result<UdpSocket> {
            let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, port))?;
            s.set_nonblocking(true)?;
            Ok(s)
        };
        Ok(Remote {
            telemetry: open(p.telemetry)?,
            ffb: open(p.ffb)?,
            out: open(0)?,
            stick_to: SocketAddr::from((Ipv4Addr::LOCALHOST, p.stick)),
            ingest: Ingest::new(),
            clock: Instant::now(),
            buf: vec![0; 65536],
        })
    }

    /// The ports actually bound (telemetry, ffb).
    pub fn local_ports(&self) -> (u16, u16) {
        let p = |s: &UdpSocket| s.local_addr().map(|a| a.port()).unwrap_or(0);
        (p(&self.telemetry), p(&self.ffb))
    }

    pub fn stick_to(&self) -> SocketAddr {
        self.stick_to
    }
}

/// Every datagram waiting on `s`, decoded.
fn drain(s: &UdpSocket, buf: &mut [u8], out: &mut Vec<Message>) {
    loop {
        match s.recv(buf) {
            Ok(n) => out.extend(trim_proto::decode_packet(&buf[..n])),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            // WouldBlock: drained. Anything else (e.g. Windows' ConnectionReset for an earlier send): try next poll.
            Err(_) => break,
        }
    }
}

impl crate::Link for Remote {
    fn poll(&mut self) -> Vec<Message> {
        let mut out = Vec::new();
        drain(&self.telemetry, &mut self.buf, &mut out);
        drain(&self.ffb, &mut self.buf, &mut out);
        let now = self.clock.elapsed().as_secs_f64();
        crate::filter(&mut self.ingest, now, out)
    }

    fn send(&mut self, m: Message) {
        if matches!(m, Message::Stick(_) | Message::Event(_)) {
            // PC Viewer may not be running: a lost datagram is fine (StickLink resends every 100 ms)
            let _ = self.out.send_to(&trim_proto::encode(&m), self.stick_to);
        }
    }
}
