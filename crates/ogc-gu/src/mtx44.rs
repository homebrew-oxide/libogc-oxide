// SPDX-License-Identifier: Zlib

use core::ops::Mul;

/// A 4x4 matrix, for projections.
#[doc(alias = "Mtx44P")]
#[doc(alias = "c_guMtx44Concat", alias = "ps_guMtx44Concat")]
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(transparent)]
pub struct Mtx44(pub [[f32; 4]; 4]);

impl Mtx44 {
    #[doc(alias = "guMtx44Identity")]
    pub const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);

    /// Builds a perspective projection from the edges of the near plane.
    #[doc(alias = "guFrustum")]
    pub fn frustum(top: f32, bottom: f32, left: f32, right: f32, near: f32, far: f32) -> Self {
        let w = 1.0 / (right - left);
        let h = 1.0 / (top - bottom);
        let d = 1.0 / (far - near);
        Self([
            [2.0 * near * w, 0.0, (right + left) * w, 0.0],
            [0.0, 2.0 * near * h, (top + bottom) * h, 0.0],
            [0.0, 0.0, -near * d, -(far * near) * d],
            [0.0, 0.0, -1.0, 0.0],
        ])
    }

    /// Builds a perspective projection. `fov_y` is the vertical field of view in degrees.
    #[doc(alias = "guPerspective")]
    pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Self {
        let cot = 1.0 / libm::tanf((fov_y * 0.5).to_radians());
        let d = 1.0 / (far - near);
        Self([
            [cot / aspect, 0.0, 0.0, 0.0],
            [0.0, cot, 0.0, 0.0],
            [0.0, 0.0, -near * d, -(far * near) * d],
            [0.0, 0.0, -1.0, 0.0],
        ])
    }

    /// Builds an orthographic projection.
    #[doc(alias = "guOrtho")]
    pub fn ortho(top: f32, bottom: f32, left: f32, right: f32, near: f32, far: f32) -> Self {
        let w = 1.0 / (right - left);
        let h = 1.0 / (top - bottom);
        let d = 1.0 / (far - near);
        Self([
            [2.0 * w, 0.0, 0.0, -(right + left) * w],
            [0.0, 2.0 * h, 0.0, -(top + bottom) * h],
            [0.0, 0.0, -d, -far * d],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    /// Returns the inverse, or `None` if the matrix is singular.
    #[doc(alias = "guMtx44Inverse")]
    pub fn inverse(&self) -> Option<Self> {
        let m = &self.0;
        let minor = |row: usize, col: usize| {
            let r = [0, 1, 2, 3].map(|i| (row + i) % 4);
            let c = [0, 1, 2, 3].map(|i| (col + i) % 4);
            let e = |i: usize, j: usize| m[r[i]][c[j]];
            let det = e(1, 1) * (e(2, 2) * e(3, 3) - e(2, 3) * e(3, 2))
                - e(1, 2) * (e(2, 1) * e(3, 3) - e(2, 3) * e(3, 1))
                + e(1, 3) * (e(2, 1) * e(3, 2) - e(2, 2) * e(3, 1));
            if (row + col) % 2 == 0 { det } else { -det }
        };
        let mut inv = [0, 1, 2, 3].map(|r| [0, 1, 2, 3].map(|c| minor(c, r)));
        let det = (0..4).map(|i| m[0][i] * inv[i][0]).sum::<f32>();
        if det == 0.0 {
            return None;
        }
        let det = 1.0 / det;
        inv.iter_mut().flatten().for_each(|v| *v *= det);
        Some(Self(inv))
    }
}

impl Default for Mtx44 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mul for Mtx44 {
    type Output = Self;

    fn mul(self, rhs: Self) -> Self {
        let b = &rhs.0;
        Self(self.0.map(|a| {
            [0, 1, 2, 3].map(|c| a[0] * b[0][c] + a[1] * b[1][c] + a[2] * b[2][c] + a[3] * b[3][c])
        }))
    }
}
