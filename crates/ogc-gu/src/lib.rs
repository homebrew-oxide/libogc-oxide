// SPDX-License-Identifier: Zlib
//! Matrix, vector and quaternion math in the layout that the graphics processor reads.
//!
//! Matrices are row major. Points are column vectors on the right, so `a * b` applies `b` first.
//! Angles are in radians unless the function name says otherwise.

#![no_std]
#![forbid(unsafe_code)]

mod fixed;
mod mtx;
mod mtx44;
mod quat;
mod vec;

pub use fixed::{f32_to_fix32, f32_to_frac8, fix32_to_f32};
pub use mtx::{Axis, Mtx, Mtx33, RoMtx};
pub use mtx44::Mtx44;
pub use quat::Quat;
pub use vec::Vec3;
