//! A two-axis vector with the semantics of Swift's `SIMD2<Double>`, so the port reads like the original.
//! x is roll (+ right), y is pitch (+ back).

use serde::{Deserialize, Serialize};
use std::ops::{Add, AddAssign, Div, Mul, MulAssign, Neg, Sub, SubAssign};

#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(from = "[f64; 2]", into = "[f64; 2]")]
pub struct V2 {
    pub x: f64,
    pub y: f64,
}

pub const ZERO: V2 = V2 { x: 0.0, y: 0.0 };

impl V2 {
    pub const fn new(x: f64, y: f64) -> V2 {
        V2 { x, y }
    }
    pub const fn splat(v: f64) -> V2 {
        V2 { x: v, y: v }
    }
    /// `simd_length`
    pub fn length(self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
    /// `simd_length_squared`
    pub fn length_squared(self) -> f64 {
        self.x * self.x + self.y * self.y
    }
    /// `simd_dot`
    pub fn dot(self, o: V2) -> f64 {
        self.x * o.x + self.y * o.y
    }
    /// `simd_clamp(v, SIMD2(repeating: lo), SIMD2(repeating: hi))`, element by element like Swift's
    /// `min(max(v, lo), hi)`, except that a non-finite element becomes 0 (Swift's and Rust's max/min would turn NaN
    /// into a limit: full force).
    pub fn clamp(self, lo: f64, hi: f64) -> V2 {
        V2::new(clamp(self.x, lo, hi), clamp(self.y, lo, hi))
    }
    /// Both elements finite.
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
    /// Non-finite elements as 0.
    pub fn finite(self) -> V2 {
        V2::new(finite(self.x), finite(self.y))
    }
    /// `simd_max(a, b)`
    pub fn max(self, o: V2) -> V2 {
        V2::new(self.x.max(o.x), self.y.max(o.y))
    }
    pub fn get(self, axis: usize) -> f64 {
        if axis == 0 { self.x } else { self.y }
    }
    pub fn set(&mut self, axis: usize, v: f64) {
        if axis == 0 { self.x = v } else { self.y = v }
    }
    pub fn arr(self) -> [f64; 2] {
        [self.x, self.y]
    }
}

impl From<[f64; 2]> for V2 {
    fn from(a: [f64; 2]) -> V2 {
        V2::new(a[0], a[1])
    }
}
impl From<V2> for [f64; 2] {
    fn from(v: V2) -> [f64; 2] {
        [v.x, v.y]
    }
}

impl std::ops::Index<usize> for V2 {
    type Output = f64;
    fn index(&self, axis: usize) -> &f64 {
        if axis == 0 { &self.x } else { &self.y }
    }
}

impl Add for V2 {
    type Output = V2;
    fn add(self, o: V2) -> V2 {
        V2::new(self.x + o.x, self.y + o.y)
    }
}
impl Sub for V2 {
    type Output = V2;
    fn sub(self, o: V2) -> V2 {
        V2::new(self.x - o.x, self.y - o.y)
    }
}
impl Neg for V2 {
    type Output = V2;
    fn neg(self) -> V2 {
        V2::new(-self.x, -self.y)
    }
}
impl Mul<f64> for V2 {
    type Output = V2;
    fn mul(self, k: f64) -> V2 {
        V2::new(self.x * k, self.y * k)
    }
}
impl Mul<V2> for V2 {
    type Output = V2;
    fn mul(self, o: V2) -> V2 {
        V2::new(self.x * o.x, self.y * o.y)
    }
}
impl Div<f64> for V2 {
    type Output = V2;
    fn div(self, k: f64) -> V2 {
        V2::new(self.x / k, self.y / k)
    }
}
impl AddAssign for V2 {
    fn add_assign(&mut self, o: V2) {
        *self = *self + o;
    }
}
impl SubAssign for V2 {
    fn sub_assign(&mut self, o: V2) {
        *self = *self - o;
    }
}
impl MulAssign<f64> for V2 {
    fn mul_assign(&mut self, k: f64) {
        *self = *self * k;
    }
}

/// Swift's `max(lo, min(hi, v))` for finite values; NaN or ±∞ give 0, never a limit (a limit is full force).
pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    if v.is_finite() { lo.max(hi.min(v)) } else { 0.0 }
}

/// `v`, or 0 when it is NaN or ±∞.
pub fn finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

pub fn clamp01(v: f64) -> f64 {
    clamp(v, 0.0, 1.0)
}

/// Moves `from` toward `goal` by at most `step` (the glide used by the trim point, the AP stick and the ghost push).
pub fn glide(from: V2, goal: V2, step: f64) -> V2 {
    let d = goal - from;
    if d.length() <= step { goal } else { from + d / d.length() * step }
}
