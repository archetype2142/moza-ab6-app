//! The AB6's button lights and the MHG's grip lights (MOZA SDK command table, verified on this base 2026-12-19;
//! docs/moza-protocol.md). From Sources/Model+Lights.swift and windows/src/base.rs.

/// A colour as the hardware takes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }
    pub fn bytes(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }
    pub fn from_slice(b: &[u8]) -> Option<Rgb> {
        (b.len() >= 3).then(|| Rgb::new(b[0], b[1], b[2]))
    }
    /// The sim's autopilot on a base button.
    pub const AUTOPILOT: Rgb = Rgb::new(40, 255, 70);
}

/// Where base button `n` (1–8) has its two LEDs. Mapped on the user's AB6 (2026-12-19): strip 1 runs from button 4
/// to button 1, strip 2 from button 8 to button 5, two LEDs per button.
pub fn key_leds(button: u8) -> Option<(u8, [u8; 2])> {
    if !(1..=8).contains(&button) {
        return None;
    }
    let strip = if button <= 4 { 1 } else { 2 };
    let pair = if button <= 4 { 4 - button } else { 8 - button };
    Some((strip, [pair * 2 + 1, pair * 2 + 2]))
}

/// A row of base buttons' shared settings: `[cmd, strip, value]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowSetting {
    /// 103: 0–15.
    Brightness,
    /// 104: 0 flowing, 1 brightness.
    EffectStyle,
    /// 105: see [`RowEffect`].
    Effect,
}

impl RowSetting {
    pub fn cmd(self) -> u8 {
        match self {
            RowSetting::Brightness => 103,
            RowSetting::EffectStyle => 104,
            RowSetting::Effect => 105,
        }
    }
    pub fn max(self) -> u8 {
        match self {
            RowSetting::Brightness => 15,
            RowSetting::EffectStyle => 1,
            RowSetting::Effect => 5,
        }
    }
}

/// The AB6's own row effects, as MOZA's table lists them for the BA2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RowEffect {
    Blinking = 0,
    Breathing = 1,
    DynamicBreathing = 2,
    Flowing = 3,
    Steady = 4,
    Off = 5,
}

impl RowEffect {
    pub fn from_u8(v: u8) -> Option<RowEffect> {
        Some(match v {
            0 => RowEffect::Blinking,
            1 => RowEffect::Breathing,
            2 => RowEffect::DynamicBreathing,
            3 => RowEffect::Flowing,
            4 => RowEffect::Steady,
            5 => RowEffect::Off,
            _ => return None,
        })
    }
    /// Flowing needs the flowing style (0); everything else the brightness style (1).
    pub fn style(self) -> u8 {
        if self == RowEffect::Flowing { 0 } else { 1 }
    }
}

/// One of the grip's two lights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GripPart {
    /// 0: the status light on top.
    Status = 0,
    /// 1: the lit TGL button.
    Toggle = 1,
}

/// The grip light commands, device 0x13: GET group 50 / SET 51 `[cmd, part, value…]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GripSetting {
    /// 98: 0–15.
    Brightness,
    /// 99: r g b.
    Color,
    /// 100: 0 off, 1 steady, 2 breathing, 3 strobe.
    Effect,
    /// 101: 0 manual (Trim), 1 telemetry (games), 2 device.
    Source,
}

impl GripSetting {
    pub fn cmd(self) -> u8 {
        match self {
            GripSetting::Brightness => 98,
            GripSetting::Color => 99,
            GripSetting::Effect => 100,
            GripSetting::Source => 101,
        }
    }
}

/// One grip light, all four settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GripLight {
    pub color: Rgb,
    pub brightness: u8,
    pub effect: u8,
    pub source: u8,
}

impl Default for GripLight {
    fn default() -> Self {
        GripLight { color: Rgb::new(255, 255, 255), brightness: 15, effect: 1, source: 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_led_map() {
        assert_eq!(key_leds(4), Some((1, [1, 2])));
        assert_eq!(key_leds(1), Some((1, [7, 8])));
        assert_eq!(key_leds(8), Some((2, [1, 2])));
        assert_eq!(key_leds(5), Some((2, [7, 8])));
        assert_eq!(key_leds(0), None);
        assert_eq!(key_leds(9), None);
    }
}
