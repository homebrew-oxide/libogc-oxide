// SPDX-License-Identifier: Zlib

use core::ops::{Add, Mul, Neg, Sub};

/// A vector with three components.
#[doc(alias = "guVector", alias = "_vecf")]
#[doc(
    alias = "c_guVecAdd",
    alias = "ps_guVecAdd",
    alias = "c_guVecSub",
    alias = "ps_guVecSub",
    alias = "c_guVecScale",
    alias = "ps_guVecScale"
)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[doc(alias = "c_guVecDotProduct", alias = "ps_guVecDotProduct")]
    pub fn dot(self, rhs: Self) -> f32 {
        self.x * rhs.x + self.y * rhs.y + self.z * rhs.z
    }

    #[doc(alias = "c_guVecCross", alias = "ps_guVecCross")]
    pub fn cross(self, rhs: Self) -> Self {
        Self::new(
            self.y * rhs.z - self.z * rhs.y,
            self.z * rhs.x - self.x * rhs.z,
            self.x * rhs.y - self.y * rhs.x,
        )
    }

    /// Returns the vector scaled to length 1. The zero vector gives NaN components.
    #[doc(alias = "c_guVecNormalize", alias = "ps_guVecNormalize")]
    #[must_use]
    pub fn normalize(self) -> Self {
        self * (1.0 / libm::sqrtf(self.dot(self)))
    }

    /// Returns the unit vector halfway between the reversed directions `-a` and `-b`.
    ///
    /// With `a` pointing from the light and `b` from the eye to the surface, this is the half
    /// angle that specular lighting needs. Opposite directions give the zero vector.
    #[doc(alias = "guVecHalfAngle")]
    pub fn half_angle(a: Self, b: Self) -> Self {
        let sum = (-a).normalize() + (-b).normalize();
        if sum.dot(sum) > 0.0 {
            sum.normalize()
        } else {
            sum
        }
    }
}

impl Add for Vec3 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl Sub for Vec3 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Self;

    fn mul(self, scale: f32) -> Self {
        Self::new(self.x * scale, self.y * scale, self.z * scale)
    }
}

impl Neg for Vec3 {
    type Output = Self;

    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}
