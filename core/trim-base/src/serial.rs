//! MOZA's settings protocol over the base's serial port: request/reply matching, one request at a time.
//! Ported from Sources/Device/MozaSerial.swift and windows/src/serial.rs. Every frame goes out through
//! [`crate::gate::serial`].

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::device::SerialLink;
use crate::frame::FrameParser;
use crate::param::BaseParam;
use crate::safety::{group, BASE, GRIP};
use crate::{gate, Error};

/// How long a GET waits for its reply (as on the Mac and Windows).
pub const REPLY_TIMEOUT: Duration = Duration::from_millis(300);
/// The firmware request that tells a MOZA base's port from any other.
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(400);
/// Between a SET and its read-back (Windows: the base needs a moment).
pub const READ_BACK_DELAY: Duration = Duration::from_millis(15);

struct Conn {
    link: Box<dyn SerialLink>,
    parser: FrameParser,
}

/// The settings port. The mutex is the "turn": one request (send + wait for its reply) at a time.
pub struct Serial {
    conn: Mutex<Option<Conn>>,
    read_only: bool,
}

impl Serial {
    pub fn new(link: Box<dyn SerialLink>, read_only: bool) -> Serial {
        Serial { conn: Mutex::new(Some(Conn { link, parser: FrameParser::default() })), read_only }
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn is_open(&self) -> bool {
        self.lock().is_some()
    }

    pub fn close(&self) {
        *self.lock() = None;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Conn>> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Fire and forget (a SET whose ack carries nothing; the caller reads back).
    pub fn send(&self, group: u8, device: u8, payload: &[u8]) -> Result<(), Error> {
        let mut g = self.lock();
        let c = g.as_mut().ok_or(Error::NoSettingsPort)?;
        let r = gate::serial(c.link.as_mut(), group, device, payload, self.read_only);
        if let Err(Error::Io(_)) = &r {
            *g = None;
        }
        r
    }

    /// Sends `cmd + extra` and waits for the reply whose group is `group | 0x80` and whose payload starts with
    /// `cmd`. Returns that payload (command bytes then value bytes). Other frames that arrive meanwhile (acks,
    /// the base's own chatter) are dropped.
    pub fn request(&self, group: u8, device: u8, cmd: &[u8], extra: &[u8], timeout: Duration) -> Result<Vec<u8>, Error> {
        let mut g = self.lock();
        let c = g.as_mut().ok_or(Error::NoSettingsPort)?;
        let mut payload = cmd.to_vec();
        payload.extend_from_slice(extra);
        if let Err(e) = gate::serial(c.link.as_mut(), group, device, &payload, self.read_only) {
            if matches!(e, Error::Io(_)) {
                *g = None;
            }
            return Err(e);
        }
        let want = group | 0x80;
        let deadline = Instant::now() + timeout;
        let mut buf = [0u8; 512];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::NoReply);
            }
            let n = match c.link.read(&mut buf, left) {
                Ok(n) => n,
                Err(e) => {
                    *g = None;
                    return Err(Error::io(e));
                }
            };
            for f in c.parser.feed(&buf[..n]) {
                if f.group == want && f.payload.starts_with(cmd) {
                    return Ok(f.payload);
                }
            }
        }
    }

    // ---- the base ----

    /// The base's firmware version, "1.1.10.2".
    pub fn firmware(&self, timeout: Duration) -> Result<String, Error> {
        let fw = self.request(group::FIRMWARE, BASE, &[], &[], timeout)?;
        if fw.len() < 4 {
            return Err(Error::NoReply);
        }
        Ok(fw[..4].iter().map(|b| b.to_string()).collect::<Vec<_>>().join("."))
    }

    /// A GET from the base's table (group 0x1E): the reply's value bytes, after the command.
    pub fn read(&self, cmd: &[u8]) -> Result<Vec<u8>, Error> {
        let r = self.request(group::GET, BASE, cmd, &[], REPLY_TIMEOUT)?;
        Ok(r[cmd.len()..].to_vec())
    }

    pub fn get(&self, p: BaseParam) -> Result<i32, Error> {
        let r = self.request(group::GET, BASE, p.cmd(), &[], REPLY_TIMEOUT)?;
        p.parse_reply(&r).ok_or(Error::NoReply)
    }

    /// Writes and reads back. `Ok` only when the base now holds `v`.
    pub fn set(&self, p: BaseParam, v: i32) -> Result<(), Error> {
        self.send(group::SET, BASE, &p.set_payload(v))?;
        // the SET ack carries no value and is sometimes lost: the read-back is the confirmation
        std::thread::sleep(READ_BACK_DELAY);
        match self.get(p) {
            Ok(got) if got == v => Ok(()),
            Ok(got) => Err(Error::NotConfirmed { wanted: v, got: Some(got) }),
            Err(Error::NoReply) => Err(Error::NotConfirmed { wanted: v, got: None }),
            Err(e) => Err(e),
        }
    }

    // ---- the grip ----

    /// A GET from the grip (device 0x13, group 50): the reply's value bytes after `[cmd, arg]`.
    pub fn grip_read(&self, cmd: u8, arg: u8, extra: &[u8], timeout: Duration) -> Result<Vec<u8>, Error> {
        let r = self.request(group::GRIP_GET, GRIP, &[cmd, arg], extra, timeout)?;
        if r.len() <= 2 {
            return Err(Error::NoReply);
        }
        Ok(r[2..].to_vec())
    }
}
