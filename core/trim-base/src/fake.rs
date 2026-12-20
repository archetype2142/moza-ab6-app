//! An in-memory AB6 + MHG for tests: a HID side that hands out effect blocks and records every report, and a
//! serial side that keeps a register table, answers GETs, takes SETs and acks them, with the values this base held
//! on 2026-12-19 (docs/moza-protocol.md). Tests never open the real base.
//!
//! The fake also runs every report and frame it receives through [`crate::safety::check`] and panics on anything
//! the gate should have stopped, so a bypass of the gate fails loudly.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use crate::device::{HidDevice, SerialLink};
use crate::frame::{frame, Frame, FrameParser};
use crate::safety::{self, group, pid, Outgoing, BASE, GRIP};
use crate::Base;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A report the fake HID side received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    Output(Vec<u8>),
    Feature(Vec<u8>),
}

#[derive(Default)]
struct HidState {
    sent: Vec<Sent>,
    allocated: Vec<u8>,
    /// Refuse this many Create New Effect requests (pool full), then accept.
    refuse_creates: usize,
    last_create_ok: Option<bool>,
    inputs: VecDeque<Vec<u8>>,
}

#[derive(Default)]
pub struct FakeHid {
    st: Mutex<HidState>,
}

impl FakeHid {
    pub fn new() -> Arc<FakeHid> {
        Arc::new(FakeHid::default())
    }

    pub fn sent(&self) -> Vec<Sent> {
        lock(&self.st).sent.clone()
    }

    /// Output reports only.
    pub fn outputs(&self) -> Vec<Vec<u8>> {
        self.sent().into_iter().filter_map(|s| if let Sent::Output(r) = s { Some(r) } else { None }).collect()
    }

    pub fn clear(&self) {
        lock(&self.st).sent.clear();
    }

    pub fn refuse_creates(&self, n: usize) {
        lock(&self.st).refuse_creates = n;
    }

    /// Fills the base's effect pool until only `free` blocks are left.
    pub fn fill_pool(&self, free: usize) {
        let mut s = lock(&self.st);
        for b in 1..=pid::MAX_BLOCK {
            if (pid::MAX_BLOCK as usize) - s.allocated.len() <= free {
                break;
            }
            if !s.allocated.contains(&b) {
                s.allocated.push(b);
            }
        }
    }

    pub fn allocated(&self) -> Vec<u8> {
        lock(&self.st).allocated.clone()
    }

    pub fn push_input(&self, report: Vec<u8>) {
        lock(&self.st).inputs.push_back(report);
    }
}

impl HidDevice for FakeHid {
    fn read_input(&self, buf: &mut [u8], _timeout_ms: i32) -> io::Result<usize> {
        let Some(r) = lock(&self.st).inputs.pop_front() else { return Ok(0) };
        let n = r.len().min(buf.len());
        buf[..n].copy_from_slice(&r[..n]);
        Ok(n)
    }

    fn write_output(&self, report: &[u8]) -> io::Result<()> {
        if let Err(e) = safety::check(&Outgoing::PidOutput(report)) {
            panic!("the gate let through a refused PID report {report:02X?}: {e}");
        }
        let mut s = lock(&self.st);
        s.sent.push(Sent::Output(report.to_vec()));
        match report {
            [pid::DEVICE_CONTROL, pid::DC_RESET] => s.allocated.clear(),
            [pid::BLOCK_FREE, b] => s.allocated.retain(|x| x != b),
            _ => {}
        }
        Ok(())
    }

    fn send_feature(&self, report: &[u8]) -> io::Result<()> {
        if let Err(e) = safety::check(&Outgoing::PidFeature(report)) {
            panic!("the gate let through a refused PID feature {report:02X?}: {e}");
        }
        let mut s = lock(&self.st);
        s.sent.push(Sent::Feature(report.to_vec()));
        if s.refuse_creates > 0 {
            s.refuse_creates -= 1;
            s.last_create_ok = Some(false);
        } else {
            let b = (1..=pid::MAX_BLOCK).find(|b| !s.allocated.contains(b));
            match b {
                Some(b) => {
                    s.allocated.push(b);
                    s.last_create_ok = Some(true);
                }
                None => s.last_create_ok = Some(false),
            }
        }
        Ok(())
    }

    fn get_feature(&self, buf: &mut [u8]) -> io::Result<usize> {
        let s = lock(&self.st);
        if buf[0] != pid::BLOCK_LOAD || buf.len() < 5 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "fake: only Block Load"));
        }
        match s.last_create_ok {
            Some(true) => {
                buf[1] = *s.allocated.last().unwrap();
                buf[2] = 1; // success
            }
            _ => {
                buf[1] = 0;
                buf[2] = 2; // full
            }
        }
        buf[3] = 0;
        buf[4] = 0;
        Ok(5)
    }
}

/// A test's look at each frame as the fake receives it.
pub type FrameHook = Box<dyn FnMut(&Frame) + Send>;

/// The fake serial side's state, shared between the link the Base owns and the test.
pub struct SerialState {
    /// (device, address bytes) → value bytes.
    pub regs: BTreeMap<(u8, Vec<u8>), Vec<u8>>,
    /// Every frame received, in order.
    pub frames: Vec<Frame>,
    /// Addresses whose writes are acked but not taken (to test read-back).
    pub ignore: HashSet<Vec<u8>>,
    /// Answer nothing at all.
    pub silent: bool,
    pub motor_calibration: Option<i32>,
    pub grip_calibrating: bool,
    /// Called with every frame as it arrives (after it is recorded): lets a test see what else had happened by then.
    pub on_frame: Option<FrameHook>,
    outbox: VecDeque<u8>,
    parser: FrameParser,
}

impl SerialState {
    /// The SETs (and other writes) received, as (group, device, payload).
    pub fn writes(&self) -> Vec<&Frame> {
        self.frames.iter().filter(|f| safety::is_write_group(f.group)).collect()
    }

    pub fn reg(&self, device: u8, addr: &[u8]) -> Option<&Vec<u8>> {
        self.regs.get(&(device, addr.to_vec()))
    }

    fn reply(&mut self, group: u8, device: u8, payload: &[u8]) {
        self.outbox.extend(frame(group, device, payload));
    }

    fn handle(&mut self, f: Frame) {
        if let Err(e) = safety::check(&Outgoing::Serial { group: f.group, device: f.device, payload: &f.payload }) {
            panic!("the gate let through a refused frame {f:02X?}: {e}");
        }
        self.frames.push(f.clone());
        if let Some(mut hook) = self.on_frame.take() {
            hook(&f);
            self.on_frame = Some(hook);
        }
        if self.silent {
            return;
        }
        let p = f.payload.as_slice();
        match (f.device, f.group) {
            (BASE, group::FIRMWARE) => self.reply(0x84, 0x21, &[1, 1, 10, 2]),
            (BASE, group::STATUS) => self.reply(0xAB, 0x21, &[0x04, 0x10, 0x1B]), // 41.23 °C
            (BASE, group::GET) => {
                if p == [0xC2] {
                    if let Some(c) = self.motor_calibration.as_mut() {
                        *c = (*c + 25).min(100);
                    }
                    let v = self.motor_calibration.unwrap_or(0) as u16;
                    let mut r = vec![0xC2];
                    r.extend(v.to_be_bytes());
                    return self.reply(0x9E, 0x21, &r);
                }
                if let Some(v) = self.regs.get(&(BASE, p.to_vec())).cloned() {
                    let mut r = p.to_vec();
                    r.extend(v);
                    self.reply(0x9E, 0x21, &r);
                }
            }
            (BASE, group::SET) => {
                if p == [0xC2, 0, 0] {
                    self.motor_calibration = Some(0);
                } else if let [102, strip, 0, rgb @ ..] = p {
                    for led in 1..=8 {
                        self.take(BASE, vec![102, *strip, led], rgb.to_vec());
                    }
                } else if let [c @ 103..=105, 0, v] = p {
                    self.take(BASE, vec![*c, 1], vec![*v]);
                    self.take(BASE, vec![*c, 2], vec![*v]);
                } else if let Some(addr) = self.longest(BASE, p) {
                    let v = p[addr.len()..].to_vec();
                    self.take(BASE, addr, v);
                }
                self.reply(0x9F, 0x21, &[]);
            }
            (GRIP, group::GRIP_GET) => {
                let addr = p[..2].to_vec();
                if let Some(v) = self.regs.get(&(GRIP, addr.clone())).cloned() {
                    let mut r = addr;
                    r.extend(v);
                    self.reply(0xB2, 0x21, &r);
                }
            }
            (GRIP, group::GRIP_SET) => {
                self.take(GRIP, p[..2].to_vec(), p[2..].to_vec());
                self.reply(0xB3, 0x31, &[]);
            }
            (GRIP, group::GRIP_CTRL) => self.grip_calibrating = p == [6, 1],
            _ => {}
        }
    }

    fn longest(&self, device: u8, p: &[u8]) -> Option<Vec<u8>> {
        self.regs
            .keys()
            .filter(|(d, a)| *d == device && p.len() > a.len() && p.starts_with(a))
            .map(|(_, a)| a.clone())
            .max_by_key(|a| a.len())
    }

    fn take(&mut self, device: u8, addr: Vec<u8>, v: Vec<u8>) {
        if !self.ignore.contains(&addr) {
            self.regs.insert((device, addr), v);
        }
    }
}

impl Default for SerialState {
    /// This AB6 as read on 2026-12-19 (firmware 1.1.10.2).
    fn default() -> Self {
        let mut regs = BTreeMap::new();
        let mut b = |a: &[u8], v: &[u8]| {
            regs.insert((BASE, a.to_vec()), v.to_vec());
        };
        b(&[0xAE], &[0, 70]);
        b(&[0xA9], &[0, 100]);
        b(&[0xAF], &[0, 50]);
        b(&[0xB0], &[0, 30]);
        b(&[0xB1], &[0, 10]);
        b(&[0xB2], &[0, 10]);
        b(&[0x99], &[0, 100]);
        b(&[0xCD, 0x00], &[100]);
        b(&[0xCD, 0x02], &[100]);
        b(&[0xAD, 0x00], &[100]);
        b(&[0xAD, 0x01], &[100]);
        b(&[0xD0], &[0, 1]);
        b(&[0xDE], &[0, 0]);
        b(&[0x5D], &[0]);
        b(&[0xD3], &[0, 0]);
        b(&[0xD6], &[0, 100]);
        b(&[0x82], &[0, 2]);
        for strip in 1..=2u8 {
            for led in 1..=8u8 {
                b(&[102, strip, led], &[255, 255, 255]);
            }
            b(&[103, strip], &[15]);
            b(&[104, strip], &[1]);
            b(&[105, strip], &[4]);
        }
        for axis in [0u8, 1, 16, 17] {
            b(&[225, 16, axis, 0], &[0, 0]);
            b(&[225, 16, axis, 1], &[0, 100]);
            b(&[225, 16, axis, 2], &[0, 100]);
        }
        for c in [151u8, 152] {
            b(&[c, 1], &[0]);
            b(&[c, 2], &[100]);
        }
        for axis in [0u8, 1] {
            b(&[15, axis, 33], &[0, 100]);
            b(&[15, axis, 34], &[0, 100]);
        }
        b(&[225, 19], &[0, 0]);
        for part in 0..=1u8 {
            regs.insert((GRIP, vec![98, part]), vec![15]);
            regs.insert((GRIP, vec![99, part]), vec![255, 255, 255]);
            regs.insert((GRIP, vec![100, part]), vec![1]);
            regs.insert((GRIP, vec![101, part]), vec![0]);
        }
        regs.insert((GRIP, vec![5, 0]), 2048u16.to_be_bytes().to_vec());
        regs.insert((GRIP, vec![5, 1]), 2048u16.to_be_bytes().to_vec());
        regs.insert((GRIP, vec![5, 2]), 2225u16.to_be_bytes().to_vec());
        SerialState {
            regs,
            frames: Vec::new(),
            ignore: HashSet::new(),
            silent: false,
            motor_calibration: None,
            grip_calibrating: false,
            on_frame: None,
            outbox: VecDeque::new(),
            parser: FrameParser::default(),
        }
    }
}

/// The link handed to the Base; the test keeps a clone of `state`.
pub struct FakeSerial {
    pub state: Arc<Mutex<SerialState>>,
}

impl SerialLink for FakeSerial {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut s = lock(&self.state);
        let frames = s.parser.feed(bytes);
        for f in frames {
            s.handle(f);
        }
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let mut s = lock(&self.state);
        if s.outbox.is_empty() {
            drop(s);
            // nothing will come: behave like a port that times out, but don't make tests wait the whole timeout
            std::thread::sleep(timeout.min(Duration::from_millis(2)));
            return Ok(0);
        }
        let n = buf.len().min(s.outbox.len());
        for b in buf.iter_mut().take(n) {
            *b = s.outbox.pop_front().unwrap();
        }
        Ok(n)
    }
}

/// A fake AB6 + MHG and a Base over it.
pub struct FakeBase {
    pub base: Base,
    pub hid: Arc<FakeHid>,
    pub serial: Arc<Mutex<SerialState>>,
}

impl FakeBase {
    pub fn new() -> FakeBase {
        let hid = FakeHid::new();
        let serial = Arc::new(Mutex::new(SerialState::default()));
        let link = FakeSerial { state: serial.clone() };
        let base = Base::from_devices(Some(hid.clone()), Some(Box::new(link)), false).with_fast_reset();
        FakeBase { base, hid, serial }
    }

    /// Settings port only, read-only (what the probe opens).
    pub fn read_only() -> FakeBase {
        let hid = FakeHid::new();
        let serial = Arc::new(Mutex::new(SerialState::default()));
        let link = FakeSerial { state: serial.clone() };
        let base = Base::from_devices(None, Some(Box::new(link)), true);
        FakeBase { base, hid, serial }
    }

    pub fn serial(&self) -> MutexGuard<'_, SerialState> {
        lock(&self.serial)
    }
}

impl Default for FakeBase {
    fn default() -> Self {
        FakeBase::new()
    }
}
