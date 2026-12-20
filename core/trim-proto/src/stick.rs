//! Trim → PC (port 47616): the stick as a joystick on the PC, and sim events (Sources/Fly/StickLink.swift; read by
//! remote-desk host/src/joy_win.rs and sim_win.rs `event()`).

/// `{"t":"j","a":[8 × 0–65535],"b":[4 × u32, buttons 1–32 first],"h":-1|0–7}`. Fixed-shape and `Copy`, so the one
/// message without an [`Extra`](crate::Extra): only Trim sends it, and it carries nothing else today.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StickFrame {
    /// `a`: eight axes, 0–65535, 32768 centred.
    pub axes: [u32; 8],
    /// `b`: 128 buttons as four 32-bit words, buttons 1–32 in the first.
    pub buttons: [u32; 4],
    /// `h`: hat 0–7, −1 = released.
    pub hat: i32,
}

impl StickFrame {
    /// A centred stick with nothing pressed (what StickLink.release sends).
    pub const RELEASED: StickFrame = StickFrame {
        axes: [32768, 32768, 32768, 32768, 32768, 32768, 0, 0],
        buttons: [0; 4],
        hat: -1,
    };
}

impl Default for StickFrame {
    fn default() -> Self {
        StickFrame::RELEASED
    }
}

/// `{"t":"se","e":name,"v":value}`: a sim event. The PC accepts only its own list (autopilot, gear, flaps, brakes,
/// lights, pause, …) plus `LAUNCH:<game>`, `AIRPORT:<icao>`, `SET:<efb key>` (value in hundredths),
/// `TRIM_READ_ROUTE` and `BAROMETRIC`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SimEvent {
    pub name: String,
    pub value: i64,
    /// The line as received (unknown keys).
    pub extra: crate::Extra,
}

impl SimEvent {
    pub fn new(name: impl Into<String>, value: i64) -> SimEvent {
        SimEvent { name: name.into(), value, extra: crate::Extra::default() }
    }
}
