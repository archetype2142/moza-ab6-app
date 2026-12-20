//! The real devices: hidapi for the joystick collection, serialport for the CDC settings port. Only [`crate::Base`]
//! opens these, and nothing in this crate's tests does.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::device::{HidDevice, SerialLink};
use crate::Error;

pub const VENDOR: u16 = 0x346E;
/// AB6, AB9.
pub const PRODUCTS: [u16; 2] = [0x1002, 0x1000];
const USAGE_PAGE_GENERIC_DESKTOP: u16 = 1;
const USAGE_JOYSTICK: u16 = 4;

/// Two handles on the joystick collection: the reader's blocking read never holds up a force report (Trim for
/// Windows learned this: synchronous I/O on one handle is serialised).
struct RealHid {
    reader: Mutex<hidapi::HidDevice>,
    writer: Option<Mutex<hidapi::HidDevice>>,
}

impl RealHid {
    fn out(&self) -> std::sync::MutexGuard<'_, hidapi::HidDevice> {
        self.writer.as_ref().unwrap_or(&self.reader).lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn hid_err(e: hidapi::HidError) -> io::Error {
    io::Error::other(e.to_string())
}

impl HidDevice for RealHid {
    fn read_input(&self, buf: &mut [u8], timeout_ms: i32) -> io::Result<usize> {
        self.reader.lock().unwrap_or_else(|e| e.into_inner()).read_timeout(buf, timeout_ms).map_err(hid_err)
    }

    fn write_output(&self, report: &[u8]) -> io::Result<()> {
        // hidapi pads to the collection's output report length on Windows
        self.out().write(report).map(|_| ()).map_err(hid_err)
    }

    fn send_feature(&self, report: &[u8]) -> io::Result<()> {
        self.out().send_feature_report(report).map_err(hid_err)
    }

    fn get_feature(&self, buf: &mut [u8]) -> io::Result<usize> {
        self.out().get_feature_report(buf).map_err(hid_err)
    }
}

/// Finds the MOZA base's joystick collection (VID 346E, AB6 or AB9, usage page 1 usage 4) and opens it shared: on
/// macOS non-exclusive, so other apps can still read the stick; on Windows shared read/write, so a sim keeps
/// reading it as a joystick.
pub fn open_hid() -> Result<Arc<dyn HidDevice>, Error> {
    let api = hidapi::HidApi::new().map_err(Error::io)?;
    #[cfg(target_os = "macos")]
    api.set_open_exclusive(false);
    let info = api
        .device_list()
        .find(|d| {
            d.vendor_id() == VENDOR
                && PRODUCTS.contains(&d.product_id())
                && d.usage_page() == USAGE_PAGE_GENERIC_DESKTOP
                && d.usage() == USAGE_JOYSTICK
        })
        .ok_or(Error::NoBase)?;
    let reader = info.open_device(&api).map_err(Error::io)?;
    let writer = info.open_device(&api).ok();
    Ok(Arc::new(RealHid { reader: Mutex::new(reader), writer: writer.map(Mutex::new) }))
}

/// MOZA serial ports (USB VID 346E). On macOS only the /dev/cu.* callout devices.
pub fn serial_candidates() -> Vec<String> {
    let Ok(ports) = serialport::available_ports() else { return Vec::new() };
    let mut out = Vec::new();
    for p in ports {
        let serialport::SerialPortType::UsbPort(u) = &p.port_type else { continue };
        if u.vid != VENDOR {
            continue;
        }
        let name = if cfg!(target_os = "macos") { p.port_name.replacen("/dev/tty.", "/dev/cu.", 1) } else { p.port_name.clone() };
        if cfg!(target_os = "macos") && !name.starts_with("/dev/cu.") {
            continue;
        }
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out.sort();
    out
}

struct RealSerial {
    port: Box<dyn serialport::SerialPort>,
    timeout: Duration,
}

impl SerialLink for RealSerial {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        io::Write::write_all(&mut self.port, bytes)?;
        io::Write::flush(&mut self.port)
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let timeout = timeout.max(Duration::from_millis(1));
        if timeout != self.timeout {
            self.port.set_timeout(timeout).map_err(|e| io::Error::other(e.to_string()))?;
            self.timeout = timeout;
        }
        match io::Read::read(&mut self.port, buf) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == io::ErrorKind::TimedOut || e.kind() == io::ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(e),
        }
    }
}

/// Opens one port at 115200 8N1, no flow control. On Windows DTR and RTS on, as Trim for Windows does.
pub fn open_serial(name: &str) -> Result<Box<dyn SerialLink>, Error> {
    let timeout = Duration::from_millis(10);
    let mut port = serialport::new(name, 115_200)
        .data_bits(serialport::DataBits::Eight)
        .parity(serialport::Parity::None)
        .stop_bits(serialport::StopBits::One)
        .flow_control(serialport::FlowControl::None)
        .timeout(timeout)
        .open()
        .map_err(Error::io)?;
    if cfg!(windows) {
        let _ = port.write_data_terminal_ready(true);
        let _ = port.write_request_to_send(true);
    }
    let _ = port.clear(serialport::ClearBuffer::All);
    Ok(Box::new(RealSerial { port, timeout }))
}
