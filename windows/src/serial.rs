//! MOZA's own settings protocol over the base's USB serial port (a CDC COM port on Windows), ported from the
//! Mac's MozaSerial.swift.
//!
//! Frame: 7E N group device cmd… value… checksum, N = len(cmd + value), checksum = (0x0D + sum of every byte
//! before it, 7E included) & 0xFF, values big-endian, a 0x7E inside a frame is sent twice. The flight base is
//! device 0x12: GET is group 0x1E, SET is 0x1F; replies come back with group | 0x80.
//!
//! Only documented commands go out (docs/moza-protocol.md), and `allowed` refuses everything else at the last
//! step before the wire: never group 0x20 subcommand 15, never a write to 0x82 or 0xC1, nothing guessed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::log;

pub const BASE: u8 = 0x12;
pub const GRIP: u8 = 0x13;

/// Settings the base keeps in its own memory and applies with or without any app running.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Param {
    Overall,
    MaxTorque,
    Spring,
    Damper,
    Inertia,
    Friction,
    GameGain,
    StrengthRoll,
    StrengthPitch,
    RestRoll,
    RestPitch,
    AdaptiveCentering,
    ForceGate,
    WorkMode,
}

impl Param {
    pub const ALL: [Param; 14] = [
        Param::Overall, Param::MaxTorque, Param::Spring, Param::Damper, Param::Inertia, Param::Friction,
        Param::GameGain, Param::StrengthRoll, Param::StrengthPitch, Param::RestRoll, Param::RestPitch,
        Param::AdaptiveCentering, Param::ForceGate, Param::WorkMode,
    ];

    pub fn cmd(self) -> &'static [u8] {
        match self {
            Param::Overall => &[0xAE],
            Param::MaxTorque => &[0xA9],
            Param::Spring => &[0xAF],
            Param::Damper => &[0xB0],
            Param::Inertia => &[0xB1],
            Param::Friction => &[0xB2],
            Param::GameGain => &[0x99],
            Param::StrengthRoll => &[0xCD, 0x00],
            Param::StrengthPitch => &[0xCD, 0x02],
            Param::RestRoll => &[0xAD, 0x00],
            Param::RestPitch => &[0xAD, 0x01],
            Param::AdaptiveCentering => &[0xD0],
            Param::ForceGate => &[0xDE],
            Param::WorkMode => &[0x5D],
        }
    }

    /// Value bytes after the command.
    pub fn width(self) -> usize {
        match self {
            Param::StrengthRoll | Param::StrengthPitch | Param::RestRoll | Param::RestPitch | Param::WorkMode => 1,
            _ => 2,
        }
    }

    pub fn range(self) -> (i64, i64) {
        match self {
            Param::RestRoll | Param::RestPitch => (25, 175),
            Param::AdaptiveCentering | Param::ForceGate | Param::WorkMode => (0, 1),
            _ => (0, 100),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Param::Overall => "overall",
            Param::MaxTorque => "max_torque",
            Param::Spring => "spring",
            Param::Damper => "damper",
            Param::Inertia => "inertia",
            Param::Friction => "friction",
            Param::GameGain => "game_gain",
            Param::StrengthRoll => "strength_roll",
            Param::StrengthPitch => "strength_pitch",
            Param::RestRoll => "rest_roll",
            Param::RestPitch => "rest_pitch",
            Param::AdaptiveCentering => "adaptive_centering",
            Param::ForceGate => "force_gate",
            Param::WorkMode => "work_mode",
        }
    }

    pub fn from_key(k: &str) -> Option<Param> {
        Param::ALL.iter().copied().find(|p| p.key() == k)
    }

    /// Settings that change how hard the motors push: written with the gate closed (see Serial::set_safely).
    pub fn shapes_force(self) -> bool {
        matches!(
            self,
            Param::Overall | Param::MaxTorque | Param::Spring | Param::Damper | Param::Inertia | Param::Friction
                | Param::GameGain | Param::StrengthRoll | Param::StrengthPitch
        )
    }
}

#[derive(Clone, Default, serde::Serialize)]
pub struct Info {
    pub firmware: String,
    pub mcu_temp: Option<f64>,
    /// 0 never, 1 running, 2 done, 3 failed (read only, GET 0x82)
    pub calibration: Option<u8>,
}

/// The last gate before the wire. Reads (GET groups) pass; writes only for the documented commands.
fn allowed(group: u8, device: u8, payload: &[u8]) -> bool {
    let first = payload.first().copied();
    if group == 0x20 && first == Some(15) {
        return false; // never, under any circumstances
    }
    match (device, group) {
        // reads: firmware, MCU temperature, base GETs, grip GETs
        (BASE, 0x04) => payload.is_empty(),
        (BASE, 0x2B) => payload == [0x04],
        (BASE, 0x1E) => true,
        (GRIP, 50) => true,
        // base SETs: the settings above, the motor calibration start, the button lights
        (BASE, 0x1F) => {
            let Some(c) = first else { return false };
            if c == 0x82 || c == 0xC1 {
                return false;
            }
            let param = Param::ALL.iter().any(|p| payload.starts_with(p.cmd()) && payload.len() == p.cmd().len() + p.width());
            let calib = payload == [0xC2, 0x00, 0x00];
            let led = c == 102 && payload.len() == 6 && (1..=2).contains(&payload[1]) && payload[2] <= 8;
            let row = (103..=105).contains(&c) && payload.len() == 3 && payload[1] <= 2;
            param || calib || led || row
        }
        // grip light SETs: brightness, colour, effect, source of the status light (0) and TGL (1)
        (GRIP, 51) => {
            payload.len() >= 3 && (98..=101).contains(&payload[0]) && payload[1] <= 1
                && payload.len() == if payload[0] == 99 { 5 } else { 3 }
        }
        _ => false,
    }
}

pub fn frame(group: u8, device: u8, payload: &[u8]) -> Vec<u8> {
    let mut body = vec![payload.len() as u8, group, device];
    body.extend_from_slice(payload);
    let mut wire = vec![0x7E];
    for b in body {
        wire.push(b);
        if b == 0x7E {
            wire.push(0x7E);
        }
    }
    // over the bytes as they go on the wire, a doubled 0x7E counted twice (as the Mac's MozaSerial does, and as
    // FrameParser checks)
    let sum: u32 = wire.iter().map(|b| *b as u32).sum();
    let chk = ((0x0D + sum) & 0xFF) as u8;
    wire.push(chk);
    if chk == 0x7E {
        wire.push(0x7E);
    }
    wire
}

/// Splits the serial byte stream into frames, undoing 0x7E doubling and checking the checksum.
/// Emits [group, device, payload…].
#[derive(Default)]
pub struct FrameParser {
    in_frame: bool,
    pending_7e: bool,
    body: Vec<u8>,
    need: i32,
    sum: u32,
}

impl FrameParser {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for &b in bytes {
            if self.pending_7e {
                self.pending_7e = false;
                if b == 0x7E {
                    if self.need < 0 || (self.body.len() as i32) < self.need {
                        self.sum += 0x7E;
                    }
                    self.data(0x7E, &mut out);
                } else {
                    self.start();
                    self.data(b, &mut out);
                }
                continue;
            }
            if b == 0x7E {
                if self.in_frame {
                    self.pending_7e = true;
                } else {
                    self.start();
                }
                continue;
            }
            self.data(b, &mut out);
        }
        out
    }

    fn start(&mut self) {
        self.in_frame = true;
        self.body.clear();
        self.need = -1;
        self.sum = 0x7E;
    }

    fn data(&mut self, b: u8, out: &mut Vec<Vec<u8>>) {
        if !self.in_frame {
            return;
        }
        if self.need >= 0 && self.body.len() as i32 == self.need {
            if ((0x0D + self.sum) & 0xFF) as u8 == b {
                out.push(self.body[1..].to_vec());
            }
            self.in_frame = false;
            return;
        }
        self.body.push(b);
        self.sum += b as u32;
        if self.body.len() == 1 {
            self.need = b as i32 + 3;
        }
        if self.body.len() > 300 {
            self.in_frame = false;
        }
    }
}

struct Waiter {
    group: u8,
    cmd: Vec<u8>,
    tx: mpsc::Sender<Vec<u8>>,
}

/// The open port: one thread owns the handle, reads with a short timeout and writes what's queued between reads.
struct Port {
    writes: mpsc::Sender<Vec<u8>>,
    alive: Arc<AtomicBool>,
    name: String,
}

pub struct Serial {
    port: Mutex<Option<Port>>,
    waiters: Arc<Mutex<Vec<Waiter>>>,
    /// One request at a time, like the Mac's serial queue.
    turn: Mutex<()>,
}

impl Serial {
    pub fn new() -> Arc<Serial> {
        Arc::new(Serial { port: Mutex::new(None), waiters: Arc::new(Mutex::new(Vec::new())), turn: Mutex::new(()) })
    }

    pub fn is_open(&self) -> bool {
        self.port.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| p.alive.load(Ordering::SeqCst)).unwrap_or(false)
    }

    pub fn port_name(&self) -> Option<String> {
        self.port.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| p.name.clone())
    }

    /// Opens the first MOZA COM port that answers like a base (its firmware version).
    pub fn open(&self) -> bool {
        if self.is_open() {
            return true;
        }
        for name in moza_ports() {
            let Some(port) = open_port(&name, self.waiters.clone()) else { continue };
            *self.port.lock().unwrap_or_else(|e| e.into_inner()) = Some(port);
            if self.request(0x04, BASE, &[], &[], 400).is_some() {
                log(&format!("serial: the base answers on {name}"));
                return true;
            }
            self.close();
        }
        false
    }

    pub fn close(&self) {
        if let Some(p) = self.port.lock().unwrap_or_else(|e| e.into_inner()).take() {
            p.alive.store(false, Ordering::SeqCst);
        }
        self.waiters.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn send(&self, group: u8, device: u8, payload: &[u8]) -> bool {
        if !allowed(group, device, payload) {
            log(&format!("serial: refused group 0x{group:02X} dev 0x{device:02X} {payload:02X?}"));
            return false;
        }
        let g = self.port.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_ref() {
            Some(p) if p.alive.load(Ordering::SeqCst) => p.writes.send(frame(group, device, payload)).is_ok(),
            _ => false,
        }
    }

    /// Sends a request and waits for the reply whose group and command match. Returns the reply's payload with
    /// its command bytes (the frame after group and device).
    pub fn request(&self, group: u8, device: u8, cmd: &[u8], extra: &[u8], timeout_ms: u64) -> Option<Vec<u8>> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let (tx, rx) = mpsc::channel();
        self.waiters.lock().unwrap_or_else(|e| e.into_inner()).push(Waiter { group: group | 0x80, cmd: cmd.to_vec(), tx });
        let mut payload = cmd.to_vec();
        payload.extend_from_slice(extra);
        if !self.send(group, device, &payload) {
            self.waiters.lock().unwrap_or_else(|e| e.into_inner()).pop();
            return None;
        }
        match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
            Ok(f) => Some(f),
            Err(_) => {
                let mut w = self.waiters.lock().unwrap_or_else(|e| e.into_inner());
                w.retain(|x| !(x.group == group | 0x80 && x.cmd == cmd));
                None
            }
        }
    }

    pub fn get(&self, p: Param) -> Option<i64> {
        let r = self.request(0x1E, BASE, p.cmd(), &[], 300)?;
        let v = r.get(p.cmd().len()..)?;
        if v.len() < p.width() {
            return None;
        }
        Some(v[..p.width()].iter().fold(0i64, |a, b| a << 8 | *b as i64))
    }

    /// Writes and reads back. True when the base now holds `value`.
    pub fn set(&self, p: Param, value: i64) -> bool {
        let (lo, hi) = p.range();
        let v = value.clamp(lo, hi);
        let mut payload = p.cmd().to_vec();
        if p.width() == 1 {
            payload.push(v as u8);
        } else {
            payload.extend_from_slice(&[(v >> 8) as u8, (v & 0xFF) as u8]);
        }
        {
            let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
            if !self.send(0x1F, BASE, &payload) {
                return false;
            }
        }
        // the SET ack carries no value and is sometimes lost: the read-back is the confirmation
        std::thread::sleep(Duration::from_millis(15));
        self.get(p) == Some(v)
    }

    /// A setting that shapes the force goes in with the base's output gate closed, then the gate goes back to
    /// how it was: the motors never act on a half-written value.
    pub fn set_safely(&self, p: Param, value: i64, reopen: impl Fn() -> bool) -> bool {
        if !p.shapes_force() {
            return self.set(p, value);
        }
        let was_open = self.get(Param::ForceGate) == Some(0);
        if was_open && !self.set(Param::ForceGate, 1) {
            return false;
        }
        let ok = self.set(p, value);
        // reopen only if it was open and nobody pressed Stop meanwhile
        if was_open && reopen() {
            self.set(Param::ForceGate, 0);
        }
        ok
    }

    pub fn info(&self) -> Info {
        let mut i = Info::default();
        if let Some(fw) = self.request(0x04, BASE, &[], &[], 300) {
            if fw.len() >= 4 {
                i.firmware = fw[..4].iter().map(|b| b.to_string()).collect::<Vec<_>>().join(".");
            }
        }
        if let Some(t) = self.request(0x2B, BASE, &[0x04], &[], 300) {
            if t.len() >= 3 {
                i.mcu_temp = Some(((t[1] as u32) << 8 | t[2] as u32) as f64 / 100.0);
            }
        }
        if let Some(c) = self.request(0x1E, BASE, &[0x82], &[], 300) {
            if c.len() >= 3 {
                i.calibration = Some(c[2]);
            }
        }
        i
    }

    /// Motor (cogging torque) calibration: SET 0xC2 = 0x0000, then GET 0xC2 climbs 0 → 100 over ~53 s while the
    /// motors sweep the stick. Only on the user's request, with the stick free.
    pub fn start_motor_calibration(&self) -> bool {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        self.send(0x1F, BASE, &[0xC2, 0x00, 0x00])
    }

    pub fn motor_calibration_progress(&self) -> Option<i64> {
        let r = self.request(0x1E, BASE, &[0xC2], &[], 300)?;
        (r.len() >= 3).then(|| (r[1] as i64) << 8 | r[2] as i64)
    }

    // ---- lights (MOZA SDK command table) ----

    /// AB6 button lights: GET [102, strip, led] → [.., r, g, b]. led 0 = the whole strip.
    pub fn base_led(&self, strip: u8, led: u8) -> Option<[u8; 3]> {
        let r = self.request(0x1E, BASE, &[102, strip, led], &[], 300)?;
        (r.len() >= 6).then(|| [r[3], r[4], r[5]])
    }

    /// Fire-and-forget colour, for press lights.
    pub fn send_base_led(&self, strip: u8, led: u8, rgb: [u8; 3]) {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        self.send(0x1F, BASE, &[102, strip, led, rgb[0], rgb[1], rgb[2]]);
    }

    pub fn set_base_led(&self, strip: u8, led: u8, rgb: [u8; 3]) -> bool {
        self.send_base_led(strip, led, rgb);
        led == 0 || self.base_led(strip, led) == Some(rgb)
    }

    /// A row of buttons (strip 1 = buttons 1–4, 2 = 5–8): 103 brightness 0–15, 104 effect style, 105 effect.
    pub fn base_row(&self, cmd: u8, strip: u8) -> Option<u8> {
        let r = self.request(0x1E, BASE, &[cmd, strip], &[], 300)?;
        (r.len() >= 3).then(|| r[2])
    }

    pub fn set_base_row(&self, cmd: u8, strip: u8, v: u8) -> bool {
        {
            let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
            if !self.send(0x1F, BASE, &[cmd, strip, v]) {
                return false;
            }
        }
        if strip == 0 {
            self.base_row(cmd, 1) == Some(v) && self.base_row(cmd, 2) == Some(v)
        } else {
            self.base_row(cmd, strip) == Some(v)
        }
    }

    /// MHG grip lights (device 0x13): GET group 50 / SET 51 [cmd, part]; part 0 the status light, 1 TGL.
    /// 98 brightness 0–15, 99 colour, 100 effect (0 off, 1 steady, 2 breathing, 3 strobe), 101 source.
    pub fn grip_light(&self, cmd: u8, part: u8) -> Option<Vec<u8>> {
        let extra: &[u8] = if cmd == 99 && part == 0 { &[0] } else { &[] };
        let r = self.request(50, GRIP, &[cmd, part], extra, 300)?;
        (r.len() > 2).then(|| r[2..].to_vec())
    }

    pub fn set_grip_light(&self, cmd: u8, part: u8, value: &[u8]) -> bool {
        let mut p = vec![cmd, part];
        p.extend_from_slice(value);
        {
            let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
            if !self.send(51, GRIP, &p) {
                return false;
            }
        }
        self.grip_light(cmd, part).as_deref() == Some(value)
    }
}

/// Two LEDs per base button: strip 1 runs from button 4 to button 1, strip 2 from button 8 to button 5.
pub fn key_leds(button: u8) -> (u8, [u8; 2]) {
    let strip = if button <= 4 { 1 } else { 2 };
    let pair = if button <= 4 { 4 - button } else { 8 - button };
    (strip, [pair * 2 + 1, pair * 2 + 2])
}

// ---- Windows: finding and opening the port --------------------------------------------------------------------

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// COM ports of MOZA devices (USB VID 346E), from the device registry. Ports that aren't plugged in fail to open.
fn moza_ports() -> Vec<String> {
    use windows_sys::Win32::System::Registry::*;
    let mut out = Vec::new();
    unsafe {
        let mut usb: HKEY = std::ptr::null_mut();
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide("SYSTEM\\CurrentControlSet\\Enum\\USB").as_ptr(), 0, KEY_READ, &mut usb) != 0 {
            return out;
        }
        for dev in subkeys(usb) {
            if !dev.to_ascii_uppercase().starts_with("VID_346E") {
                continue;
            }
            let mut dk: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(usb, wide(&dev).as_ptr(), 0, KEY_READ, &mut dk) != 0 {
                continue;
            }
            for inst in subkeys(dk) {
                let mut pk: HKEY = std::ptr::null_mut();
                let path = format!("{inst}\\Device Parameters");
                if RegOpenKeyExW(dk, wide(&path).as_ptr(), 0, KEY_READ, &mut pk) != 0 {
                    continue;
                }
                let mut buf = [0u16; 64];
                let mut len = (buf.len() * 2) as u32;
                let mut kind = 0u32;
                if RegQueryValueExW(pk, wide("PortName").as_ptr(), std::ptr::null(), &mut kind, buf.as_mut_ptr() as *mut u8, &mut len) == 0 {
                    let n = (len as usize / 2).min(buf.len());
                    let s = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string();
                    if s.to_ascii_uppercase().starts_with("COM") && !out.contains(&s) {
                        out.push(s);
                    }
                }
                RegCloseKey(pk);
            }
            RegCloseKey(dk);
        }
        RegCloseKey(usb);
    }
    out
}

unsafe fn subkeys(k: windows_sys::Win32::System::Registry::HKEY) -> Vec<String> {
    use windows_sys::Win32::System::Registry::*;
    let mut out = Vec::new();
    for i in 0.. {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let r = RegEnumKeyExW(k, i, buf.as_mut_ptr(), &mut len, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
        if r != 0 {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    out
}

fn open_port(name: &str, waiters: Arc<Mutex<Vec<Waiter>>>) -> Option<Port> {
    use windows_sys::Win32::Devices::Communication::*;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::Storage::FileSystem::*;
    let path = wide(&format!("\\\\.\\{name}"));
    let h = unsafe { CreateFileW(path.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
    if h == INVALID_HANDLE_VALUE {
        return None;
    }
    unsafe {
        let mut dcb: DCB = std::mem::zeroed();
        dcb.DCBlength = std::mem::size_of::<DCB>() as u32;
        GetCommState(h, &mut dcb);
        dcb.BaudRate = 115_200;
        dcb.ByteSize = 8;
        dcb.Parity = 0;
        dcb.StopBits = 0;
        // fBinary (bit 0), DTR on (bits 4–5 = 1), RTS on (bits 12–13 = 1); no flow control
        dcb._bitfield = 1 | (1 << 4) | (1 << 12);
        if SetCommState(h, &dcb) == 0 {
            CloseHandle(h);
            return None;
        }
        // return what's there at once, or wait up to 10 ms for the first byte
        let t = COMMTIMEOUTS {
            ReadIntervalTimeout: u32::MAX,
            ReadTotalTimeoutMultiplier: u32::MAX,
            ReadTotalTimeoutConstant: 10,
            WriteTotalTimeoutMultiplier: 0,
            WriteTotalTimeoutConstant: 200,
        };
        SetCommTimeouts(h, &t);
        PurgeComm(h, PURGE_RXCLEAR | PURGE_TXCLEAR);
    }
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    let alive = Arc::new(AtomicBool::new(true));
    let a = alive.clone();
    let hv = h as usize;
    let pname = name.to_string();
    std::thread::Builder::new()
        .name("serial".into())
        .spawn(move || {
            let h = hv as HANDLE;
            let mut parser = FrameParser::default();
            let mut buf = [0u8; 1024];
            while a.load(Ordering::SeqCst) {
                while let Ok(w) = rx.try_recv() {
                    let mut n = 0u32;
                    if unsafe { WriteFile(h, w.as_ptr(), w.len() as u32, &mut n, std::ptr::null_mut()) } == 0 {
                        log(&format!("serial: write to {pname} failed; closing"));
                        a.store(false, Ordering::SeqCst);
                    }
                }
                let mut n = 0u32;
                if unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, std::ptr::null_mut()) } == 0 {
                    log(&format!("serial: {pname} went away"));
                    a.store(false, Ordering::SeqCst);
                    break;
                }
                if n == 0 {
                    continue;
                }
                for f in parser.feed(&buf[..n as usize]) {
                    if f.len() < 2 {
                        continue;
                    }
                    let mut w = waiters.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(i) = w.iter().position(|x| x.group == f[0] && f.len() >= 2 + x.cmd.len() && f[2..2 + x.cmd.len()] == x.cmd[..]) {
                        let x = w.remove(i);
                        let _ = x.tx.send(f[2..].to_vec());
                    }
                }
            }
            unsafe { CloseHandle(h) };
        })
        .ok()?;
    Some(Port { writes: tx, alive, name: name.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        // the firmware request, as the Mac sends it
        let f = frame(0x04, BASE, &[]);
        assert_eq!(f, vec![0x7E, 0x00, 0x04, 0x12, ((0x0D + 0x7E + 0x04 + 0x12) & 0xFF) as u8]);
        let mut p = FrameParser::default();
        // a reply with a 0x7E value inside, doubled on the wire
        let reply = frame(0x9E, 0x21, &[0xAE, 0x00, 0x7E]);
        assert!(reply.windows(2).any(|w| w == [0x7E, 0x7E]));
        let got = p.feed(&reply);
        assert_eq!(got, vec![vec![0x9E, 0x21, 0xAE, 0x00, 0x7E]]);
    }

    #[test]
    fn refuses_what_is_not_documented() {
        assert!(!allowed(0x20, BASE, &[15]));
        assert!(!allowed(0x1F, BASE, &[0x82, 0, 0]));
        assert!(!allowed(0x1F, BASE, &[0xC1, 0, 0]));
        assert!(!allowed(0x1F, BASE, &[0xAA, 0, 0]));
        assert!(allowed(0x1F, BASE, &[0xDE, 0, 1]));
        assert!(allowed(0x1F, BASE, &[0xCD, 0x00, 50]));
        assert!(!allowed(0x1F, BASE, &[0xCD, 0x00, 0, 50]));
        assert!(allowed(0x1F, BASE, &[102, 1, 3, 255, 0, 0]));
        assert!(allowed(51, GRIP, &[99, 0, 1, 2, 3]));
        assert!(!allowed(52, GRIP, &[4, 1]));
    }

    #[test]
    fn key_led_map() {
        assert_eq!(key_leds(4), (1, [1, 2]));
        assert_eq!(key_leds(1), (1, [7, 8]));
        assert_eq!(key_leds(8), (2, [1, 2]));
        assert_eq!(key_leds(5), (2, [7, 8]));
    }
}
