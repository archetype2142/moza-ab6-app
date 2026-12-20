//! The only code that writes to the devices. Each function runs [`safety::check`] on exactly the bytes it is about
//! to send and sends nothing if it refuses.

use crate::device::{HidDevice, SerialLink};
use crate::frame::frame;
use crate::safety::{self, Outgoing};
use crate::Error;

pub(crate) fn pid_output(hid: &dyn HidDevice, report: &[u8]) -> Result<(), Error> {
    safety::check(&Outgoing::PidOutput(report))?;
    hid.write_output(report).map_err(Error::io)
}

pub(crate) fn pid_feature(hid: &dyn HidDevice, report: &[u8]) -> Result<(), Error> {
    safety::check(&Outgoing::PidFeature(report))?;
    hid.send_feature(report).map_err(Error::io)
}

/// `read_only` refuses every write group before the rules are even consulted (the probe).
pub(crate) fn serial(link: &mut dyn SerialLink, group: u8, device: u8, payload: &[u8], read_only: bool) -> Result<(), Error> {
    if read_only && safety::is_write_group(group) {
        return Err(safety::Refusal::ReadOnly.into());
    }
    safety::check(&Outgoing::Serial { group, device, payload })?;
    link.write_all(&frame(group, device, payload)).map_err(Error::io)
}
