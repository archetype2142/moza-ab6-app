//! "Mini stick acts as a hat" (the Swift app's StickLink.thumbHat, swift-only 4234f30). The MHG's POV mini stick
//! is an analog thumbstick (axes 3 and 4, Rx/Ry), not a hat, so DCS's and MSFS's hat bindings (trim, view) never fire
//! from it. With the setting on, it also drives the hat the PC sees: 8 directions, "h" 0 = up then clockwise
//! (joy_win.rs: vJoy's POV = h × 45°). It engages past 60% of its travel and lets go under 40%; a held direction
//! stays until the stick is 30° from its centre (not 22.5°), so the edge between two directions doesn't flicker.
//!
//! Signs: up = HIGH Ry, from the PC's labelled pass (only winmm's 6th axis moved: 65535 on up, 2 on down); right =
//! high Rx is NOT measured yet. Flip a constant here if the PC's vJoy doesn't read 0/9000/18000/27000 for
//! up/right/down/left.

pub const UP_IS_LOW_Y: bool = false;
pub const RIGHT_IS_HIGH_X: bool = true;

/// Past this much of its travel the mini stick engages a direction.
pub const ENGAGE: f64 = 0.6;
/// Under this it lets go.
pub const RELEASE: f64 = 0.4;
/// A held direction stays while the stick is within this many degrees of its centre.
pub const HOLD_DEG: f64 = 30.0;

#[derive(Debug, Default)]
pub struct ThumbHat {
    /// The direction while it's acting as a hat (None: centred), kept between samples for the hysteresis.
    pub dir: Option<u8>,
}

impl ThumbHat {
    /// The hat direction (0 up, clockwise to 7) from the mini stick's raw axes 3 and 4, or None while centred.
    pub fn hat(&mut self, rx: u16, ry: u16) -> Option<u8> {
        let mut x = (rx as f64 - 32768.0) / 32768.0;
        let mut y = (ry as f64 - 32768.0) / 32768.0;
        if !RIGHT_IS_HIGH_X {
            x = -x;
        }
        if UP_IS_LOW_Y {
            y = -y; // y: + up from here on
        }
        let r = (x * x + y * y).sqrt();
        if r < RELEASE {
            self.dir = None;
            return None;
        }
        if r < ENGAGE && self.dir.is_none() {
            return None;
        }
        let deg = (x.atan2(y).to_degrees() + 360.0) % 360.0; // 0 = up, clockwise
        if let Some(d) = self.dir {
            let off = ((deg - d as f64 * 45.0 + 540.0) % 360.0 - 180.0).abs();
            if off <= HOLD_DEG {
                return Some(d);
            }
        }
        let dir = ((deg + 22.5) / 45.0) as u8 % 8;
        self.dir = Some(dir);
        Some(dir)
    }

    /// The hat the PC gets: the base's own hat when it's pressed, else (with the setting on) the mini stick's.
    /// -1 is centred. As the Swift's `send`: the mini stick's held direction is forgotten while the real hat is in
    /// use or the setting is off.
    pub fn frame_hat(&mut self, hat: Option<u8>, rx: u16, ry: u16, on: bool) -> i32 {
        let h = hat.map_or(-1, |h| h as i32);
        if on && h < 0 {
            if let Some(t) = self.hat(rx, ry) {
                return t as i32;
            }
        } else {
            self.dir = None;
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A point at `r` of the travel, `deg` clockwise from up, as raw axes (up = high Ry, right = high Rx).
    fn at(r: f64, deg: f64) -> (u16, u16) {
        let a = deg.to_radians();
        let x = 32768.0 + r * a.sin() * 32767.0;
        let y = 32768.0 + r * a.cos() * 32767.0;
        (x.round() as u16, y.round() as u16)
    }

    #[test]
    fn eight_sectors_up_then_clockwise() {
        for (i, deg) in [0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0].iter().enumerate() {
            let mut t = ThumbHat::default();
            let (x, y) = at(0.9, *deg);
            assert_eq!(t.hat(x, y), Some(i as u8), "{deg}°");
            // each sector reaches ±22.5° from its centre (fresh, nothing held)
            let mut t = ThumbHat::default();
            let (x, y) = at(0.9, deg + 20.0);
            assert_eq!(t.hat(x, y), Some(i as u8), "{deg}° + 20°");
            let mut t = ThumbHat::default();
            let (x, y) = at(0.9, deg - 20.0 + 360.0);
            assert_eq!(t.hat(x, y), Some(i as u8), "{deg}° - 20°");
        }
        // the raw extremes: up is high Ry, right is high Rx
        let mut t = ThumbHat::default();
        assert_eq!(t.hat(32768, 65535), Some(0));
        assert_eq!(ThumbHat::default().hat(65535, 32768), Some(2));
        assert_eq!(ThumbHat::default().hat(32768, 0), Some(4));
        assert_eq!(ThumbHat::default().hat(0, 32768), Some(6));
    }

    #[test]
    fn engages_past_60_percent_and_lets_go_under_40() {
        let mut t = ThumbHat::default();
        let (x, y) = at(0.55, 0.0);
        assert_eq!(t.hat(x, y), None, "not yet engaged at 55%");
        let (x, y) = at(0.65, 0.0);
        assert_eq!(t.hat(x, y), Some(0), "engaged past 60%");
        let (x, y) = at(0.45, 0.0);
        assert_eq!(t.hat(x, y), Some(0), "held between 40% and 60%");
        let (x, y) = at(0.35, 0.0);
        assert_eq!(t.hat(x, y), None, "let go under 40%");
        let (x, y) = at(0.5, 0.0);
        assert_eq!(t.hat(x, y), None, "and not again until past 60%");
    }

    #[test]
    fn a_held_direction_stays_until_30_degrees_off() {
        let mut t = ThumbHat::default();
        let (x, y) = at(0.9, 0.0);
        assert_eq!(t.hat(x, y), Some(0));
        // 28° is past the 22.5° sector edge, but up is held until 30°
        let (x, y) = at(0.9, 28.0);
        assert_eq!(t.hat(x, y), Some(0));
        let (x, y) = at(0.9, 32.0);
        assert_eq!(t.hat(x, y), Some(1), "past 30°: up-right");
        // and back: up-right is held until 30° from 45°, i.e. below 15°
        let (x, y) = at(0.9, 17.0);
        assert_eq!(t.hat(x, y), Some(1));
        let (x, y) = at(0.9, 13.0);
        assert_eq!(t.hat(x, y), Some(0));
        // across north: up held from the left side too (-28° = 332°)
        let (x, y) = at(0.9, 332.0);
        assert_eq!(t.hat(x, y), Some(0));
    }

    #[test]
    fn the_real_hat_wins_and_off_sends_only_the_real_hat() {
        let mut t = ThumbHat::default();
        let (x, y) = at(0.9, 90.0);
        assert_eq!(t.frame_hat(None, x, y, true), 2);
        assert_eq!(t.frame_hat(Some(4), x, y, true), 4, "the base's own hat");
        assert_eq!(t.dir, None, "and the mini stick's direction is forgotten");
        assert_eq!(t.frame_hat(None, x, y, false), -1, "off: centred");
        assert_eq!(t.frame_hat(None, 32768, 32768, true), -1, "centred mini stick");
    }
}
