// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

use core::ops::{Add, AddAssign, Mul, Neg, Sub};

/// Fixed-point number with 28 bits after the point, from -8 to almost 8.
///
/// Samples are in this format, and full scale is from -1 to 1. Sums and products
/// wrap around when they do not fit. Products round down.
#[doc(alias = "mad_fixed_t")]
#[doc(alias = "mad_sample_t")]
#[doc(alias = "MAD_F")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct Fixed(pub i32);

impl Fixed {
    /// Number of bits after the point.
    #[doc(alias = "MAD_F_FRACBITS")]
    pub const FRACTION_BITS: u32 = 28;
    #[doc(alias = "MAD_F_MIN")]
    pub const MIN: Fixed = Fixed(i32::MIN);
    #[doc(alias = "MAD_F_MAX")]
    pub const MAX: Fixed = Fixed(i32::MAX);
    pub const ZERO: Fixed = Fixed(0);
    #[doc(alias = "MAD_F_ONE")]
    pub const ONE: Fixed = Fixed(1 << Fixed::FRACTION_BITS);

    /// Converts an integer from -8 to 7.
    #[doc(alias = "mad_f_fromint")]
    pub const fn from_int(value: i32) -> Fixed {
        Fixed(value << Fixed::FRACTION_BITS)
    }

    #[doc(alias = "mad_f_tofixed")]
    pub const fn from_f64(value: f64) -> Fixed {
        let half = if value < 0.0 { -0.5 } else { 0.5 };
        Fixed((value * Fixed::ONE.0 as f64 + half) as i32)
    }

    #[doc(alias = "mad_f_todouble")]
    pub const fn to_f64(self) -> f64 {
        self.0 as f64 / Fixed::ONE.0 as f64
    }

    /// Largest integer that is not above the number.
    #[doc(alias = "mad_f_intpart")]
    pub const fn floor(self) -> i32 {
        self.0 >> Fixed::FRACTION_BITS
    }

    /// Distance to [`floor`](Self::floor).
    #[doc(alias = "mad_f_fracpart")]
    pub const fn fraction(self) -> Fixed {
        Fixed(self.0 & (Fixed::ONE.0 - 1))
    }

    #[doc(alias = "mad_f_abs")]
    pub const fn abs(self) -> Fixed {
        Fixed(self.0.wrapping_abs())
    }

    /// Divides and rounds to the nearest number. Returns `None` when the result
    /// does not fit.
    #[doc(alias = "mad_f_div")]
    pub const fn checked_div(self, divisor: Fixed) -> Option<Fixed> {
        if divisor.0 == 0 {
            return None;
        }
        let dividend = (self.0.unsigned_abs() as i64) << Fixed::FRACTION_BITS;
        let size = divisor.0.unsigned_abs() as i64;
        let mut quotient = (dividend + size / 2) / size;
        if (self.0 < 0) != (divisor.0 < 0) {
            quotient = -quotient;
        }
        if quotient == quotient as i32 as i64 {
            Some(Fixed(quotient as i32))
        } else {
            None
        }
    }

    /// Converts a sample to 16 bits. Values beyond full scale are clipped.
    pub const fn to_i16(self) -> i16 {
        if self.0 >= Fixed::ONE.0 {
            i16::MAX
        } else if self.0 <= -Fixed::ONE.0 {
            -i16::MAX
        } else {
            (self.0 >> (Fixed::FRACTION_BITS - 15)) as i16
        }
    }
}

impl Add for Fixed {
    type Output = Fixed;

    #[doc(alias = "mad_f_add")]
    #[inline]
    fn add(self, other: Fixed) -> Fixed {
        Fixed(self.0.wrapping_add(other.0))
    }
}

impl AddAssign for Fixed {
    #[inline]
    fn add_assign(&mut self, other: Fixed) {
        *self = *self + other;
    }
}

impl Sub for Fixed {
    type Output = Fixed;

    #[doc(alias = "mad_f_sub")]
    #[inline]
    fn sub(self, other: Fixed) -> Fixed {
        Fixed(self.0.wrapping_sub(other.0))
    }
}

impl Neg for Fixed {
    type Output = Fixed;

    #[inline]
    fn neg(self) -> Fixed {
        Fixed(self.0.wrapping_neg())
    }
}

impl Mul for Fixed {
    type Output = Fixed;

    #[doc(alias = "mad_f_mul")]
    #[inline]
    fn mul(self, other: Fixed) -> Fixed {
        Fixed(((i64::from(self.0) * i64::from(other.0)) >> Fixed::FRACTION_BITS) as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts() {
        assert_eq!(Fixed::from_f64(-1.5), Fixed(-0x1800_0000));
        assert_eq!(Fixed::from_f64(-1.5).to_f64(), -1.5);
        assert_eq!(Fixed::from_f64(-1.5).floor(), -2);
        assert_eq!(Fixed::from_f64(-1.5).fraction().to_f64(), 0.5);
        assert_eq!(Fixed::from_int(-8), Fixed::MIN);
        assert_eq!(Fixed::from_f64(0.5).to_i16(), 0x4000);
        assert_eq!(Fixed::from_f64(-0.5).to_i16(), -0x4000);
        assert_eq!(Fixed::from_int(1).to_i16(), 0x7fff);
        assert_eq!(Fixed::from_int(-1).to_i16(), -0x7fff);
    }

    #[test]
    fn calculates() {
        let (three, half) = (Fixed::from_int(3), Fixed::from_f64(0.5));
        assert_eq!((three * half).to_f64(), 1.5);
        assert_eq!(Fixed(-1) * half, Fixed(-1));
        assert_eq!(three.checked_div(-half), Some(Fixed::from_int(-6)));
        assert_eq!(Fixed(1).checked_div(three), Some(Fixed(0)));
        assert_eq!(Fixed(2).checked_div(three), Some(Fixed(1)));
        assert_eq!(Fixed::MIN.checked_div(Fixed::ONE), Some(Fixed::MIN));
        assert_eq!(Fixed::MIN.checked_div(-Fixed::ONE), None);
        assert_eq!(three.checked_div(Fixed::ZERO), None);
        assert_eq!(three.checked_div(Fixed(1)), None);
        assert_eq!(Fixed::MIN.abs(), Fixed::MIN);
    }
}
