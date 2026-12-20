//! The AB6 + MHG (docs/core-plan.md §2 trim-base): HID input, PID force output, serial settings, lights, and the
//! safety blocklist every serial write passes through.
//!
//! SKELETON from core-proto-link: the public API of §2 with `todo!()` bodies. core-base owns this crate; the
//! placeholder types (StickState, BaseParam, TravelSettings, Error, the LED arguments) are theirs to define.

/// One HID input sample. Placeholder shaped like Sources/Device/HIDStick.swift's StickState.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StickState {
    /// X, Y, Z, Rx, Ry, Rz, Slider, Dial: 0…65535.
    pub axes: [u16; 8],
    /// 0…7 clockwise from up; None when centred.
    pub hat: Option<u8>,
    /// 128 buttons, bit n = button n+1.
    pub buttons: [u64; 2],
}

/// A base setting (Sources/Device/MozaSerial.swift BaseParam). Placeholder: core-base defines the cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BaseParam {}

/// The base's travel settings. Placeholder.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TravelSettings {}

#[derive(Debug)]
pub enum Error {
    /// Placeholder: core-base defines the errors.
    NotImplemented,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub trait StickInput {
    fn state(&self) -> StickState;
    fn reports_per_sec(&self) -> u32;
}

/// Opens HID (hidapi) + serial (serialport).
pub struct Base {}

impl Base {
    pub fn open() -> Result<Base> {
        todo!()
    }

    pub fn stream(&self, _roll_pitch: [f64; 2], _hold: [f64; 2], _strength: f64) {
        todo!()
    }

    pub fn stop_all(&self) {
        todo!()
    }

    pub fn get(&self, _p: BaseParam) -> Option<i32> {
        todo!()
    }

    pub fn set(&self, _p: BaseParam, _v: i32) -> Result<()> {
        todo!()
    }

    /// Placeholder arguments: core-base defines them.
    pub fn led(&self) {
        todo!()
    }

    /// Placeholder arguments: core-base defines them.
    pub fn grip_light(&self) {
        todo!()
    }

    pub fn read_travel_settings(&self) -> TravelSettings {
        todo!()
    }
}
