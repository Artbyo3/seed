//! `Fixed`: signed 32.32 fixed-point scalar (the `I32F32` layout) with saturating ops.
//!
//! Every multiply and divide widens to `i128` and saturates back to `i64`, so attacker-crafted
//! extreme values clamp instead of panicking or wrapping. Plain integer arithmetic means the same
//! inputs give the same bits on every CPU.

use core::fmt;
use core::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};
use fixed::types::I32F32;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const FRAC_BITS: u32 = 32;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Fixed(i64);

const fn clamp_i128(v: i128) -> i64 {
    if v > i64::MAX as i128 {
        i64::MAX
    } else if v < i64::MIN as i128 {
        i64::MIN
    } else {
        v as i64
    }
}

impl Fixed {
    pub const ZERO: Fixed = Fixed(0);
    pub const ONE: Fixed = Fixed(1 << FRAC_BITS);
    pub const HALF: Fixed = Fixed(1 << (FRAC_BITS - 1));
    pub const MAX: Fixed = Fixed(i64::MAX);
    pub const MIN: Fixed = Fixed(i64::MIN);
    pub const PI: Fixed = Fixed(13_493_037_705);
    pub const HALF_PI: Fixed = Fixed(6_746_518_852);
    pub const TWO_PI: Fixed = Fixed(26_986_075_409);

    pub const fn from_bits(bits: i64) -> Self {
        Fixed(bits)
    }

    pub const fn to_bits(self) -> i64 {
        self.0
    }

    pub const fn from_int(i: i32) -> Self {
        Fixed((i as i64) << FRAC_BITS)
    }

    /// `num / den`, truncated toward zero. A zero denominator saturates by the sign of `num`.
    pub const fn from_ratio(num: i64, den: i64) -> Self {
        if den == 0 {
            return if num > 0 {
                Fixed::MAX
            } else if num < 0 {
                Fixed::MIN
            } else {
                Fixed::ZERO
            };
        }
        Fixed(clamp_i128(((num as i128) << FRAC_BITS) / den as i128))
    }

    /// Integer milli-units (mm, g, milli-N·s) to a fixed value.
    pub const fn from_milli(milli: i64) -> Self {
        Self::from_ratio(milli, 1000)
    }

    /// Floor to integer milli-units.
    pub const fn to_milli(self) -> i64 {
        clamp_i128((self.0 as i128 * 1000) >> FRAC_BITS)
    }

    /// Parse an exact decimal string such as `"9.81"` (deterministic rounding).
    pub fn parse_decimal(s: &str) -> Option<Fixed> {
        s.parse::<I32F32>().ok().map(|v| Fixed(v.to_bits()))
    }

    pub const fn abs(self) -> Self {
        Fixed(self.0.saturating_abs())
    }

    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }

    pub const fn is_positive(self) -> bool {
        self.0 > 0
    }

    pub fn min(self, o: Self) -> Self {
        Ord::min(self, o)
    }

    pub fn max(self, o: Self) -> Self {
        Ord::max(self, o)
    }

    pub fn clamp(self, lo: Self, hi: Self) -> Self {
        Ord::clamp(self, lo, hi)
    }

    /// Integer square root. Negative inputs return zero.
    pub fn sqrt(self) -> Self {
        if self.0 <= 0 {
            return Fixed::ZERO;
        }
        // sqrt(v / 2^32) * 2^32 == isqrt(v * 2^32)
        Fixed(isqrt_u128((self.0 as u128) << FRAC_BITS) as i64)
    }

    /// Polynomial sine (Taylor to x^9 after reducing to [-pi/2, pi/2]). No libm.
    pub fn sin(self) -> Self {
        let mut r = self.0 % Self::TWO_PI.0;
        if r > Self::PI.0 {
            r -= Self::TWO_PI.0;
        } else if r < -Self::PI.0 {
            r += Self::TWO_PI.0;
        }
        if r > Self::HALF_PI.0 {
            r = Self::PI.0 - r;
        } else if r < -Self::HALF_PI.0 {
            r = -Self::PI.0 - r;
        }
        let x = Fixed(r);
        let x2 = x * x;
        // Horner: x(1 - x²/6(1 - x²/20(1 - x²/42(1 - x²/72))))
        let mut acc = Fixed::ONE - x2 / Fixed::from_int(72);
        acc = Fixed::ONE - x2 * acc / Fixed::from_int(42);
        acc = Fixed::ONE - x2 * acc / Fixed::from_int(20);
        acc = Fixed::ONE - x2 * acc / Fixed::from_int(6);
        x * acc
    }

    pub fn cos(self) -> Self {
        (self + Self::HALF_PI).sin()
    }
}

/// Floor integer square root of a u128 (Newton iteration, deterministic).
pub fn isqrt_u128(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    let bits = 128 - n.leading_zeros();
    let mut x = 1u128 << bits.div_ceil(2);
    loop {
        let y = (x + n / x) >> 1;
        if y >= x {
            return x;
        }
        x = y;
    }
}

impl Add for Fixed {
    type Output = Fixed;
    fn add(self, o: Fixed) -> Fixed {
        Fixed(self.0.saturating_add(o.0))
    }
}

impl Sub for Fixed {
    type Output = Fixed;
    fn sub(self, o: Fixed) -> Fixed {
        Fixed(self.0.saturating_sub(o.0))
    }
}

impl Mul for Fixed {
    type Output = Fixed;
    fn mul(self, o: Fixed) -> Fixed {
        Fixed(clamp_i128((self.0 as i128 * o.0 as i128) >> FRAC_BITS))
    }
}

impl Div for Fixed {
    type Output = Fixed;
    fn div(self, o: Fixed) -> Fixed {
        if o.0 == 0 {
            return Fixed::from_ratio(self.0, 0);
        }
        Fixed(clamp_i128(((self.0 as i128) << FRAC_BITS) / o.0 as i128))
    }
}

impl Neg for Fixed {
    type Output = Fixed;
    fn neg(self) -> Fixed {
        Fixed(self.0.saturating_neg())
    }
}

impl AddAssign for Fixed {
    fn add_assign(&mut self, o: Fixed) {
        *self = *self + o;
    }
}

impl SubAssign for Fixed {
    fn sub_assign(&mut self, o: Fixed) {
        *self = *self - o;
    }
}

impl fmt::Display for Fixed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&I32F32::from_bits(self.0), f)
    }
}

impl fmt::Debug for Fixed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl Serialize for Fixed {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_i64(self.0)
    }
}

impl<'de> Deserialize<'de> for Fixed {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        i64::deserialize(d).map(Fixed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_saturates_instead_of_panicking() {
        assert_eq!(Fixed::MAX + Fixed::ONE, Fixed::MAX);
        assert_eq!(Fixed::MIN - Fixed::ONE, Fixed::MIN);
        assert_eq!(Fixed::MAX * Fixed::from_int(2), Fixed::MAX);
        assert_eq!(Fixed::ONE / Fixed::ZERO, Fixed::MAX);
        assert_eq!(-Fixed::MIN, Fixed::MAX);
    }

    #[test]
    fn exact_rational_values() {
        assert_eq!(Fixed::from_int(3) * Fixed::from_int(4), Fixed::from_int(12));
        assert_eq!(
            Fixed::from_int(1) / Fixed::from_int(4),
            Fixed::from_milli(250)
        );
        assert_eq!(Fixed::from_milli(1500).to_milli(), 1500);
        assert_eq!(Fixed::parse_decimal("2.5"), Some(Fixed::from_milli(2500)));
    }

    #[test]
    fn sqrt_and_trig_are_accurate() {
        assert_eq!(Fixed::from_int(9).sqrt(), Fixed::from_int(3));
        assert!((Fixed::from_int(2).sqrt() - Fixed::from_milli(1414)).abs() < Fixed::from_milli(1));
        assert!((Fixed::HALF_PI.sin() - Fixed::ONE).abs() < Fixed::from_ratio(1, 10_000));
        assert!(Fixed::PI.sin().abs() < Fixed::from_ratio(1, 10_000));
        assert!((Fixed::ZERO.cos() - Fixed::ONE).abs() < Fixed::from_ratio(1, 10_000));
        assert!((Fixed::from_int(-7).sin() - Fixed::from_milli(-657)).abs() < Fixed::from_milli(1));
    }
}
