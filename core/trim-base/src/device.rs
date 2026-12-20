//! What trim-base needs from the hardware, as two small traits: the real devices (hidapi, serialport) in
//! [`crate::hw`] and the fake base in [`crate::fake`] implement them. Nothing outside [`crate::gate`] writes to
//! either.

use std::io;
use std::time::Duration;

/// The base's HID joystick collection: input report 0x01 in, PID output and feature reports out.
pub trait HidDevice: Send + Sync {
    /// Reads one input report (report id first) into `buf`, waiting up to `timeout_ms`; Ok(0) on timeout.
    fn read_input(&self, buf: &mut [u8], timeout_ms: i32) -> io::Result<usize>;
    /// Sends an output report, report id first.
    fn write_output(&self, report: &[u8]) -> io::Result<()>;
    /// Sets a feature report, report id first.
    fn send_feature(&self, report: &[u8]) -> io::Result<()>;
    /// Gets a feature report: `buf[0]` holds the report id on entry; returns the length read, id included.
    fn get_feature(&self, buf: &mut [u8]) -> io::Result<usize>;
}

/// The base's CDC serial port.
pub trait SerialLink: Send {
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Reads what's there, waiting up to `timeout` for the first byte; Ok(0) on timeout.
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> io::Result<usize>;
}
