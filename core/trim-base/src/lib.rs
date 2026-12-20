//! The MOZA AB6 + MHG (docs/core-plan.md §2 trim-base): HID input, PID force output, serial settings, lights, and
//! the safety gate every outgoing serial frame and PID report passes through ([`safety::check`]).
//!
//! Layout:
//! - [`safety`]: the gate's rules, one function, and a unit test per rule.
//! - [`device`]: the two traits the hardware (or the fake) implements. Only `gate` writes to them.
//! - [`input`]: report 0x01 and the twist shaping. [`ffb`]: the PID force stream. [`serial`] + [`frame`]: MOZA's
//!   settings protocol. [`param`]: the base's settings. [`lights`]: LEDs and grip lights.
//! - [`Base`]: all of it together; the only thing trim-core needs.
//! - `fake` (feature "fake", and in tests): an in-memory base. Tests never open the real one.

pub mod base;
pub mod device;
pub mod ffb;
pub mod frame;
mod gate;
pub mod hw;
pub mod input;
pub mod lights;
pub mod param;
pub mod safety;
pub mod serial;

#[cfg(any(test, feature = "fake"))]
pub mod fake;

#[cfg(test)]
mod tests;

pub use base::{Base, BaseInfo, TravelSettings};
pub use ffb::FfbStatus;
pub use input::{StickState, TwistRest};
pub use lights::{GripLight, GripPart, GripSetting, Rgb, RowEffect, RowSetting};
pub use param::BaseParam;
pub use safety::Refusal;

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The safety gate refused: nothing was sent.
    Refused(Refusal),
    /// No MOZA base on HID.
    NoBase,
    /// The settings (serial) port isn't open, or no port answered like a MOZA base.
    NoSettingsPort,
    /// The base didn't answer in time.
    NoReply,
    /// A write the read-back didn't confirm: the base holds `got` (None: it didn't answer the read-back).
    NotConfirmed { wanted: i32, got: Option<i32> },
    /// The operating system's error.
    Io(String),
}

impl Error {
    pub(crate) fn io(e: impl fmt::Display) -> Error {
        Error::Io(e.to_string())
    }
}

impl From<Refusal> for Error {
    fn from(r: Refusal) -> Self {
        Error::Refused(r)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Refused(r) => write!(f, "refused: {r}"),
            Error::NoBase => write!(f, "no MOZA base found"),
            Error::NoSettingsPort => write!(f, "the base's settings port isn't open"),
            Error::NoReply => write!(f, "the base didn't answer"),
            Error::NotConfirmed { wanted, got: Some(g) } => write!(f, "the base holds {g}, not {wanted}"),
            Error::NotConfirmed { wanted, got: None } => write!(f, "the base didn't confirm {wanted}"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// What the input loop reads.
pub trait StickInput {
    /// The latest reading, twist deadzone applied.
    fn state(&self) -> StickState;
    /// Input reports in the last full second.
    fn reports_per_sec(&self) -> u32;
}
