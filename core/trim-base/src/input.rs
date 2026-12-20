//! HID input report 0x01 (34 bytes, ~900–960/s) and the twist shaping. From Sources/Device/HIDStick.swift,
//! windows/src/hid.rs and Sources/Model+Twist.swift.

/// Axis indices in [`StickState::axes`].
pub mod axis {
    pub const X: usize = 0;
    pub const Y: usize = 1;
    pub const Z: usize = 2;
    pub const RX: usize = 3;
    pub const RY: usize = 4;
    /// The MHG's twist arrives as Rz (r ≈ 0.97 with grip sensor 2, measured 2026-12-19).
    pub const RZ: usize = 5;
    pub const SLIDER: usize = 6;
    pub const DIAL: usize = 7;
    pub const NAMES: [&str; 8] = ["X", "Y", "Z", "Rx", "Ry", "Rz", "Slider", "Dial"];
}

/// The HID axis that carries the twist.
pub const TWIST_AXIS: usize = axis::RZ;
/// The grip's own sensor for the twist (StickGet_AxisRawData [5, 2]).
pub const GRIP_TWIST_SENSOR: u8 = 2;
/// Input report id and minimum length.
pub const INPUT_REPORT_ID: u8 = 0x01;
pub const INPUT_REPORT_LEN: usize = 34;

/// One reading of the stick, as the base reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StickState {
    /// X roll, Y pitch, Z, Rx, Ry, Rz twist, Slider, Dial: 0…65535, 32767.5 is the middle.
    pub axes: [u16; 8],
    /// 0…7 clockwise from up; None when centred.
    pub hat: Option<u8>,
    /// 128 buttons: bit n of `buttons[n / 64]` (bit n % 64) is button n+1.
    pub buttons: [u64; 2],
}

impl Default for StickState {
    /// Centred: what an unplugged or not-yet-read stick counts as.
    fn default() -> Self {
        StickState { axes: [32768; 8], hat: None, buttons: [0, 0] }
    }
}

impl StickState {
    /// -1…1 around the middle. Pitch (axis 1): + is back, towards the pilot.
    pub fn normalized(&self, axis: usize) -> f64 {
        (self.axes[axis] as f64 - 32767.5) / 32767.5
    }

    /// Button n, 0-based (button n+1).
    pub fn is_pressed(&self, n: usize) -> bool {
        n < 128 && self.buttons[n / 64] & (1 << (n % 64)) != 0
    }

    /// Every pressed button, 0-based.
    pub fn pressed(&self) -> Vec<usize> {
        (0..128).filter(|n| self.is_pressed(*n)).collect()
    }

    /// The same reading with the twist deadzone applied.
    pub fn with_twist_deadzone(mut self, deadzone: f64) -> Self {
        self.axes[TWIST_AXIS] = shape_twist(self.axes[TWIST_AXIS], deadzone);
        self
    }
}

/// Report 0x01: `[id] [8 × u16 LE axes] [hat:4 | buttons…]`. The hat sits in the low nibble of byte 17 (8 =
/// centred) and the 128 button bits follow, starting at bit 4 of that byte.
pub fn parse_report(r: &[u8]) -> Option<StickState> {
    if r.len() < INPUT_REPORT_LEN || r[0] != INPUT_REPORT_ID {
        return None;
    }
    let mut s = StickState::default();
    for i in 0..8 {
        s.axes[i] = u16::from_le_bytes([r[1 + i * 2], r[2 + i * 2]]);
    }
    let hat = r[17] & 0x0F;
    s.hat = (hat < 8).then_some(hat);
    let mut b = [0u64; 2];
    for n in 0..128usize {
        let bit = 4 + n;
        let byte = 17 + bit / 8;
        if byte < r.len() && r[byte] & (1 << (bit % 8)) != 0 {
            b[n / 64] |= 1 << (n % 64);
        }
    }
    s.buttons = b;
    Some(s)
}

/// Twist with the deadzone taken out, rescaled so a full twist still reaches the ends. `deadzone` is a fraction of
/// half travel; 0 (or anything outside 0…1) leaves the value alone.
pub fn shape_twist(v: u16, deadzone: f64) -> u16 {
    if !(deadzone > 0.0 && deadzone < 1.0) {
        return v;
    }
    let x = (v as f64 - 32767.5) / 32767.5;
    let m = x.abs().min(1.0);
    let y = if m <= deadzone { 0.0 } else { (m - deadzone) / (1.0 - deadzone) * x.signum() };
    (y * 32767.5 + 32767.5).round().clamp(0.0, 65535.0) as u16
}

/// How steady twist (HID Rz) is with nobody touching the grip, from a few seconds of samples.
#[derive(Clone, Debug, PartialEq)]
pub struct TwistRest {
    /// HID counts; 32767.5 is the middle.
    pub mean: f64,
    /// Standard deviation, HID counts.
    pub sd: f64,
    /// Sample-to-sample changes over 300 counts.
    pub jumps: usize,
    pub seconds: f64,
    /// Median of grip sensor 2 at rest; -1 if the grip never answered.
    pub raw_mid: i32,
    /// Its max - min at rest.
    pub raw_spread: i32,
    /// Furthest it strayed from the middle, as a fraction of half travel.
    pub max_dev: f64,
}

impl TwistRest {
    /// `rz`: HID Rz samples; `raws`: grip sensor 2 readings taken alongside.
    pub fn measure(rz: &[f64], raws: &[i32], seconds: f64) -> Option<TwistRest> {
        if rz.is_empty() {
            return None;
        }
        let n = rz.len() as f64;
        let mean = rz.iter().sum::<f64>() / n;
        let sd = (rz.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n).sqrt();
        let jumps = rz.windows(2).filter(|w| (w[0] - w[1]).abs() > 300.0).count();
        let mut sorted = raws.to_vec();
        sorted.sort_unstable();
        let max_dev = rz.iter().map(|v| (v - 32767.5).abs() / 32767.5).fold(0.0, f64::max);
        Some(TwistRest {
            mean,
            sd,
            jumps,
            seconds,
            raw_mid: sorted.get(sorted.len() / 2).copied().unwrap_or(-1),
            raw_spread: match (sorted.first(), sorted.last()) {
                (Some(a), Some(b)) => b - a,
                _ => 0,
            },
            max_dev,
        })
    }

    /// The deadzone that hides this much wobble at rest: 10% over the furthest stray, in 0.5% steps, 1–10%.
    pub fn deadzone(&self) -> f64 {
        ((self.max_dev * 1.1 * 200.0).ceil() / 200.0).clamp(0.01, 0.10)
    }

    pub fn text(&self) -> String {
        format!("reads {:+.1}%, sd {:.0}, {} jumps", (self.mean - 32767.5) / 327.675, self.sd, self.jumps)
    }
}

/// Twist calibration constants measured on this MHG (Model+Twist.swift).
pub mod twist_cal {
    /// Sensor 2 must sweep at least this far (≈ half its ~120-count travel) before Done is offered.
    pub const MIN_SWEEP: i32 = 60;
    /// Done only with the grip back within this many counts of rest.
    pub const CENTRE_TOLERANCE: i32 = 12;
    /// At rest sensor 2 wanders ±7; more than this means a hand is on the grip.
    pub const REST_MAX_SPREAD: i32 = 25;
    pub const REST_SECONDS: f64 = 5.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(axes: [u16; 8], hat: u8, buttons: u128) -> Vec<u8> {
        let mut r = vec![0u8; 34];
        r[0] = 1;
        for (i, a) in axes.iter().enumerate() {
            r[1 + i * 2..3 + i * 2].copy_from_slice(&a.to_le_bytes());
        }
        r[17] = hat & 0x0F;
        for n in 0..128usize {
            if buttons & (1 << n) != 0 {
                let bit = 4 + n;
                if 17 + bit / 8 < r.len() {
                    r[17 + bit / 8] |= 1 << (bit % 8);
                }
            }
        }
        r
    }

    #[test]
    fn parses_axes_hat_buttons() {
        let axes = [0, 65535, 32767, 1, 2, 3, 4, 5];
        let s = parse_report(&report(axes, 8, (1 << 0) | (1 << 5) | (1 << 100))).unwrap();
        assert_eq!(s.axes, axes);
        assert_eq!(s.hat, None);
        assert!(s.is_pressed(0) && s.is_pressed(5) && !s.is_pressed(1));
        // a 34-byte report carries buttons up to bit 4 + 8*16 = 132 → button index 123
        assert!(s.is_pressed(100));
        assert_eq!(s.pressed(), vec![0, 5, 100]);
        let s = parse_report(&report(axes, 3, 0)).unwrap();
        assert_eq!(s.hat, Some(3));
        assert!((s.normalized(1) - 1.0).abs() < 1e-4);
        assert!(parse_report(&report(axes, 0, 0)[..33]).is_none());
        let mut wrong = report(axes, 0, 0);
        wrong[0] = 2;
        assert!(parse_report(&wrong).is_none());
    }

    #[test]
    fn twist_deadzone_shapes_and_rescales() {
        assert_eq!(shape_twist(40000, 0.0), 40000);
        // inside the deadzone: the middle
        assert_eq!(shape_twist(32767 + 1000, 0.05), 32768);
        assert_eq!(shape_twist(32767 - 1000, 0.05), 32768);
        // the ends stay the ends
        assert_eq!(shape_twist(65535, 0.05), 65535);
        assert_eq!(shape_twist(0, 0.05), 0);
        // halfway out of a 10% deadzone
        let v = shape_twist((32767.5 + 0.55 * 32767.5) as u16, 0.10);
        assert!(((v as f64 - 32767.5) / 32767.5 - 0.5).abs() < 1e-3);
        let s = StickState { axes: [32768, 32768, 32768, 32768, 32768, 33000, 0, 0], ..Default::default() };
        assert_eq!(s.with_twist_deadzone(0.02).axes[TWIST_AXIS], 32768);
    }

    #[test]
    fn rest_measure_and_deadzone() {
        let rz: Vec<f64> = (0..100).map(|i| 32767.5 + if i % 2 == 0 { 300.0 } else { -300.0 }).collect();
        let r = TwistRest::measure(&rz, &[2220, 2225, 2230], 5.0).unwrap();
        assert!((r.mean - 32767.5).abs() < 1e-9);
        assert!((r.sd - 300.0).abs() < 1e-9);
        assert_eq!(r.jumps, 99);
        assert_eq!(r.raw_mid, 2225);
        assert_eq!(r.raw_spread, 10);
        // max_dev 300/32767.5 ≈ 0.92% → ×1.1 → 1.01% → rounded up to 1.5%
        assert!((r.deadzone() - 0.015).abs() < 1e-9);
        assert_eq!(TwistRest::measure(&[], &[], 1.0), None);
        let wild = TwistRest::measure(&[0.0, 65535.0], &[], 1.0).unwrap();
        assert_eq!(wild.deadzone(), 0.10);
        assert_eq!(wild.raw_mid, -1);
    }
}
