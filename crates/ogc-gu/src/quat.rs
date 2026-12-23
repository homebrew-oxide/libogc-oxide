// SPDX-License-Identifier: Zlib

use core::ops::{Add, Mul, Sub};

use crate::Mtx;

/// A quaternion with the scalar part in `w`.
#[doc(alias = "guQuaternion", alias = "_qrtn")]
#[doc(
    alias = "c_guQuatAdd",
    alias = "ps_guQuatAdd",
    alias = "c_guQuatSub",
    alias = "ps_guQuatSub",
    alias = "c_guQuatMultiply",
    alias = "ps_guQuatMultiply"
)]
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Quat {
    pub const IDENTITY: Self = Self::new(0.0, 0.0, 0.0, 1.0);

    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    fn norm_squared(self) -> f32 {
        self.x * self.x + self.y * self.y + self.z * self.z + self.w * self.w
    }

    /// Returns the quaternion scaled to length 1. The zero quaternion stays zero.
    #[doc(alias = "c_guQuatNormalize", alias = "ps_guQuatNormalize")]
    #[must_use]
    pub fn normalize(self) -> Self {
        let norm = self.norm_squared();
        if norm == 0.0 {
            return Self::new(0.0, 0.0, 0.0, 0.0);
        }
        let s = 1.0 / libm::sqrtf(norm);
        Self::new(self.x * s, self.y * s, self.z * s, self.w * s)
    }

    /// Returns the multiplicative inverse. The zero quaternion stays zero.
    #[doc(alias = "c_guQuatInverse", alias = "ps_guQuatInverse")]
    #[must_use]
    pub fn inverse(self) -> Self {
        let norm = self.norm_squared();
        let s = if norm == 0.0 { 1.0 } else { 1.0 / norm };
        Self::new(-self.x * s, -self.y * s, -self.z * s, self.w * s)
    }

    /// Extracts the rotation of a matrix as a unit quaternion.
    ///
    /// See [`Mtx::from_quat`] for how the two conventions relate.
    #[doc(alias = "c_guQuatMtx")]
    pub fn from_mtx(m: &Mtx) -> Self {
        let m = &m.0;
        let diag = m[0][0] + m[1][1] + m[2][2] + 1.0;
        let root = |d: f32| libm::sqrtf(d) * 2.0;
        if diag > 0.0 {
            let s = root(diag);
            Self::new(
                (m[2][1] - m[1][2]) / s,
                (m[0][2] - m[2][0]) / s,
                (m[1][0] - m[0][1]) / s,
                0.25 * s,
            )
        } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
            let s = root(1.0 + m[0][0] - m[1][1] - m[2][2]);
            Self::new(
                0.25 * s,
                (m[0][1] + m[1][0]) / s,
                (m[2][0] + m[0][2]) / s,
                (m[2][1] - m[1][2]) / s,
            )
        } else if m[1][1] > m[2][2] {
            let s = root(1.0 + m[1][1] - m[0][0] - m[2][2]);
            Self::new(
                (m[0][1] + m[1][0]) / s,
                0.25 * s,
                (m[1][2] + m[2][1]) / s,
                (m[0][2] - m[2][0]) / s,
            )
        } else {
            let s = root(1.0 + m[2][2] - m[0][0] - m[1][1]);
            Self::new(
                (m[0][2] + m[2][0]) / s,
                (m[1][2] + m[2][1]) / s,
                0.25 * s,
                (m[1][0] - m[0][1]) / s,
            )
        }
        .normalize()
    }
}

impl Default for Quat {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Add for Quat {
    type Output = Self;

    fn add(self, b: Self) -> Self {
        Self::new(self.x + b.x, self.y + b.y, self.z + b.z, self.w + b.w)
    }
}

impl Sub for Quat {
    type Output = Self;

    fn sub(self, b: Self) -> Self {
        Self::new(self.x - b.x, self.y - b.y, self.z - b.z, self.w - b.w)
    }
}

impl Mul for Quat {
    type Output = Self;

    fn mul(self, b: Self) -> Self {
        let a = self;
        Self::new(
            a.w * b.x + a.x * b.w + a.y * b.z - a.z * b.y,
            a.w * b.y + a.y * b.w + a.z * b.x - a.x * b.z,
            a.w * b.z + a.z * b.w + a.x * b.y - a.y * b.x,
            a.w * b.w - a.x * b.x - a.y * b.y - a.z * b.z,
        )
    }
}
