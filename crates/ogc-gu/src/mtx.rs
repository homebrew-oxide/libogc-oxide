// SPDX-License-Identifier: Zlib

use core::ops::Mul;

use crate::{Quat, Vec3};

/// A coordinate axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

/// A 3x4 matrix: a 3x3 linear part with a translation in the last column.
#[doc(alias = "MtxP")]
#[doc(alias = "c_guMtxConcat", alias = "ps_guMtxConcat")]
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(transparent)]
pub struct Mtx(pub [[f32; 4]; 3]);

/// A 3x3 matrix, for example for normals.
#[doc(alias = "Mtx33P")]
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(transparent)]
pub struct Mtx33(pub [[f32; 3]; 3]);

/// A 3x4 matrix stored column by column.
#[doc(alias = "ROMtx", alias = "ROMtxP")]
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(transparent)]
pub struct RoMtx(pub [[f32; 3]; 4]);

impl Mtx {
    #[doc(alias = "c_guMtxIdentity", alias = "ps_guMtxIdentity")]
    pub const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);

    #[doc(alias = "c_guMtxScale", alias = "ps_guMtxScale")]
    pub const fn scale(x: f32, y: f32, z: f32) -> Self {
        Self([[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, z, 0.0]])
    }

    #[doc(alias = "c_guMtxTrans", alias = "ps_guMtxTrans")]
    pub const fn translation(x: f32, y: f32, z: f32) -> Self {
        Self([[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]])
    }

    /// Returns `Mtx::scale(x, y, z) * self`, which scales after `self`.
    #[doc(alias = "c_guMtxScaleApply", alias = "ps_guMtxScaleApply")]
    #[must_use]
    pub fn then_scale(&self, x: f32, y: f32, z: f32) -> Self {
        let [a, b, c] = self.0;
        Self([a.map(|v| v * x), b.map(|v| v * y), c.map(|v| v * z)])
    }

    /// Returns `self * Mtx::scale(x, y, z)`, which scales before `self`.
    #[doc(alias = "c_guMtxApplyScale", alias = "ps_guMtxApplyScale")]
    #[must_use]
    pub fn scale_first(&self, x: f32, y: f32, z: f32) -> Self {
        Self(self.0.map(|r| [r[0] * x, r[1] * y, r[2] * z, r[3]]))
    }

    /// Returns `Mtx::translation(x, y, z) * self`, which translates after `self`.
    #[doc(alias = "c_guMtxTransApply", alias = "ps_guMtxTransApply")]
    #[must_use]
    pub fn then_translate(&self, x: f32, y: f32, z: f32) -> Self {
        let mut m = *self;
        m.0[0][3] += x;
        m.0[1][3] += y;
        m.0[2][3] += z;
        m
    }

    /// Returns `self * Mtx::translation(x, y, z)`, which translates before `self`.
    #[doc(alias = "c_guMtxApplyTrans", alias = "ps_guMtxApplyTrans")]
    #[must_use]
    pub fn translate_first(&self, x: f32, y: f32, z: f32) -> Self {
        Self(
            self.0
                .map(|r| [r[0], r[1], r[2], r[0] * x + r[1] * y + r[2] * z + r[3]]),
        )
    }

    #[doc(alias = "c_guMtxRotRad", alias = "ps_guMtxRotRad")]
    pub fn rotation(axis: Axis, radians: f32) -> Self {
        Self::rotation_trig(axis, libm::sinf(radians), libm::cosf(radians))
    }

    #[doc(alias = "guMtxRotDeg")]
    pub fn rotation_deg(axis: Axis, degrees: f32) -> Self {
        Self::rotation(axis, degrees.to_radians())
    }

    /// Builds a rotation from the sine and cosine of the angle.
    #[doc(alias = "c_guMtxRotTrig", alias = "ps_guMtxRotTrig")]
    pub fn rotation_trig(axis: Axis, sin: f32, cos: f32) -> Self {
        Self(match axis {
            Axis::X => [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, cos, -sin, 0.0],
                [0.0, sin, cos, 0.0],
            ],
            Axis::Y => [
                [cos, 0.0, sin, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [-sin, 0.0, cos, 0.0],
            ],
            Axis::Z => [
                [cos, -sin, 0.0, 0.0],
                [sin, cos, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
        })
    }

    /// Builds a rotation around `axis`, which does not need to be a unit vector.
    #[doc(alias = "c_guMtxRotAxisRad", alias = "ps_guMtxRotAxisRad")]
    pub fn rotation_axis(axis: Vec3, radians: f32) -> Self {
        let (s, c) = (libm::sinf(radians), libm::cosf(radians));
        let t = 1.0 - c;
        let Vec3 { x, y, z } = axis.normalize();
        Self([
            [t * (x * x) + c, t * x * y - s * z, t * x * z + s * y, 0.0],
            [t * x * y + s * z, t * (y * y) + c, t * y * z - s * x, 0.0],
            [t * x * z - s * y, t * y * z + s * x, t * (z * z) + c, 0.0],
        ])
    }

    #[doc(alias = "guMtxRotAxisDeg")]
    pub fn rotation_axis_deg(axis: Vec3, degrees: f32) -> Self {
        Self::rotation_axis(axis, degrees.to_radians())
    }

    /// Builds a reflection about the plane through `point` with the unit normal `normal`.
    #[doc(alias = "c_guMtxReflect", alias = "ps_guMtxReflect")]
    pub fn reflection(point: Vec3, normal: Vec3) -> Self {
        let Vec3 { x, y, z } = normal;
        let (xy, xz, yz) = (-2.0 * x * y, -2.0 * x * z, -2.0 * y * z);
        let d = 2.0 * point.dot(normal);
        Self([
            [1.0 - 2.0 * x * x, xy, xz, d * x],
            [xy, 1.0 - 2.0 * y * y, yz, d * y],
            [xz, yz, 1.0 - 2.0 * z * z, d * z],
        ])
    }

    /// Builds the rotation matrix of a unit quaternion.
    ///
    /// As upstream, this is the transpose of the matrix that [`Quat::from_mtx`] expects. A round
    /// trip through both gives the inverse rotation.
    #[doc(alias = "c_guMtxQuat")]
    pub fn from_quat(q: Quat) -> Self {
        let Quat { x, y, z, w } = q;
        Self([
            [
                1.0 - 2.0 * y * y - 2.0 * z * z,
                2.0 * x * y + 2.0 * z * w,
                2.0 * x * z - 2.0 * y * w,
                0.0,
            ],
            [
                2.0 * x * y - 2.0 * z * w,
                1.0 - 2.0 * x * x - 2.0 * z * z,
                2.0 * z * y + 2.0 * x * w,
                0.0,
            ],
            [
                2.0 * x * z + 2.0 * y * w,
                2.0 * z * y - 2.0 * x * w,
                1.0 - 2.0 * x * x - 2.0 * y * y,
                0.0,
            ],
        ])
    }

    /// Builds the view matrix of a camera at `camera` that looks at `target`.
    #[doc(alias = "guLookAt")]
    pub fn look_at(camera: Vec3, up: Vec3, target: Vec3) -> Self {
        let look = (camera - target).normalize();
        let right = up.cross(look).normalize();
        let up = look.cross(right);
        Self([right, up, look].map(|v| [v.x, v.y, v.z, -camera.dot(v)]))
    }

    /// Builds a perspective projection for texture coordinates. `fov_y` is in degrees.
    #[doc(alias = "guLightPerspective")]
    pub fn light_perspective(
        fov_y: f32,
        aspect: f32,
        scale_s: f32,
        scale_t: f32,
        trans_s: f32,
        trans_t: f32,
    ) -> Self {
        let cot = 1.0 / libm::tanf((fov_y * 0.5).to_radians());
        Self([
            [cot / aspect * scale_s, 0.0, -trans_s, 0.0],
            [0.0, cot * scale_t, -trans_t, 0.0],
            [0.0, 0.0, -1.0, 0.0],
        ])
    }

    /// Builds an orthographic projection for texture coordinates.
    #[doc(alias = "guLightOrtho")]
    #[allow(clippy::too_many_arguments)]
    pub fn light_ortho(
        top: f32,
        bottom: f32,
        left: f32,
        right: f32,
        scale_s: f32,
        scale_t: f32,
        trans_s: f32,
        trans_t: f32,
    ) -> Self {
        let w = 1.0 / (right - left);
        let h = 1.0 / (top - bottom);
        Self([
            [
                2.0 * w * scale_s,
                0.0,
                0.0,
                -(right + left) * w * scale_s + trans_s,
            ],
            [
                0.0,
                2.0 * h * scale_t,
                0.0,
                -(top + bottom) * h * scale_t + trans_t,
            ],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    /// Builds a perspective projection for texture coordinates from the near plane.
    #[doc(alias = "guLightFrustum")]
    #[allow(clippy::too_many_arguments)]
    pub fn light_frustum(
        top: f32,
        bottom: f32,
        left: f32,
        right: f32,
        near: f32,
        scale_s: f32,
        scale_t: f32,
        trans_s: f32,
        trans_t: f32,
    ) -> Self {
        let w = 1.0 / (right - left);
        let h = 1.0 / (top - bottom);
        Self([
            [
                2.0 * near * w * scale_s,
                0.0,
                (right + left) * w * scale_s - trans_s,
                0.0,
            ],
            [
                0.0,
                2.0 * near * h * scale_t,
                (top + bottom) * h * scale_t - trans_t,
                0.0,
            ],
            [0.0, 0.0, -1.0, 0.0],
        ])
    }

    /// Returns the inverse, or `None` if the matrix is singular.
    #[doc(alias = "c_guMtxInverse", alias = "ps_guMtxInverse")]
    pub fn inverse(&self) -> Option<Self> {
        let mut inv = self.inverse_transpose()?.transpose();
        let m = &self.0;
        for r in &mut inv.0 {
            r[3] = -r[0] * m[0][3] - r[1] * m[1][3] - r[2] * m[2][3];
        }
        Some(inv)
    }

    /// Returns the transposed inverse of the 3x3 part, or `None` if it is singular.
    ///
    /// This is the matrix for normals. The translation is zero.
    #[doc(alias = "c_guMtxInvXpose", alias = "ps_guMtxInvXpose")]
    pub fn inverse_transpose(&self) -> Option<Self> {
        let m = &self.0;
        let cofactor = |r: usize, c: usize| {
            let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let det =
            m[0][0] * m[1][1] * m[2][2] + m[0][1] * m[1][2] * m[2][0] + m[0][2] * m[1][0] * m[2][1]
                - m[2][0] * m[1][1] * m[0][2]
                - m[1][0] * m[0][1] * m[2][2]
                - m[0][0] * m[2][1] * m[1][2];
        if det == 0.0 {
            return None;
        }
        let det = 1.0 / det;
        Some(Self([0, 1, 2].map(|r| {
            [
                cofactor(r, 0) * det,
                cofactor(r, 1) * det,
                cofactor(r, 2) * det,
                0.0,
            ]
        })))
    }

    /// Returns the transposed 3x3 part. The translation becomes zero.
    #[doc(alias = "c_guMtxTranspose", alias = "ps_guMtxTranspose")]
    #[must_use]
    pub fn transpose(&self) -> Self {
        let m = &self.0;
        Self([0, 1, 2].map(|i| [m[0][i], m[1][i], m[2][i], 0.0]))
    }

    /// Transforms a point, including the translation.
    #[doc(alias = "c_guVecMultiply", alias = "ps_guVecMultiply")]
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        let m = &self.0;
        self.transform_vector(p) + Vec3::new(m[0][3], m[1][3], m[2][3])
    }

    /// Transforms a direction. This ignores the translation.
    #[doc(alias = "c_guVecMultiplySR", alias = "ps_guVecMultiplySR")]
    pub fn transform_vector(&self, v: Vec3) -> Vec3 {
        let [x, y, z] = self.0.map(|r| r[0] * v.x + r[1] * v.y + r[2] * v.z);
        Vec3 { x, y, z }
    }
}

impl Default for Mtx {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mul for Mtx {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        let b = &rhs.0;
        Self(self.0.map(|a| {
            let col = |c: usize| a[0] * b[0][c] + a[1] * b[1][c] + a[2] * b[2][c];
            [col(0), col(1), col(2), col(3) + a[3]]
        }))
    }
}

impl From<Mtx> for Mtx33 {
    fn from(m: Mtx) -> Self {
        Self(m.0.map(|[a, b, c, _]| [a, b, c]))
    }
}

impl From<Mtx> for RoMtx {
    fn from(m: Mtx) -> Self {
        let m = m.0;
        Self([0, 1, 2, 3].map(|c| [m[0][c], m[1][c], m[2][c]]))
    }
}

impl From<RoMtx> for Mtx {
    fn from(m: RoMtx) -> Self {
        let m = m.0;
        Self([0, 1, 2].map(|r| [m[0][r], m[1][r], m[2][r], m[3][r]]))
    }
}
