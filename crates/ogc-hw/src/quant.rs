// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Quantized conversions between integers and floats.
//!
//! The processor converts while it loads and stores. One quantization register
//! holds the integer type and scale for each direction.

use crate::spr::{self, num};

/// Integer format in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum QuantType {
    #[doc(alias = "GQR_TYPE_F32")]
    F32 = 0,
    #[doc(alias = "GQR_TYPE_U8")]
    U8 = 4,
    #[doc(alias = "GQR_TYPE_U16")]
    U16 = 5,
    #[doc(alias = "GQR_TYPE_S8")]
    S8 = 6,
    #[doc(alias = "GQR_TYPE_S16")]
    S16 = 7,
}

/// Quantization registers that programs may change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gqr {
    /// Used for `u8` after [`init`].
    Gqr2,
    /// Used for `u16` after [`init`].
    Gqr3,
    /// Used for `i8` after [`init`].
    Gqr4,
    /// Used for `i16` after [`init`].
    Gqr5,
    Gqr6,
    Gqr7,
}

/// Value for loads and stores with the same format. Integers are divided by
/// `2^scale` on load and multiplied on store.
const fn register(ty: QuantType, scale: i32) -> u32 {
    let half = (scale as u32) << 8 & 0x3f00 | ty as u32;
    half << 16 | half
}

/// Sets the format of a quantization register for the current thread. New threads
/// inherit it.
#[doc(alias = "CAST_SetGQR2")]
#[doc(alias = "CAST_SetGQR3")]
#[doc(alias = "CAST_SetGQR4")]
#[doc(alias = "CAST_SetGQR5")]
#[doc(alias = "CAST_SetGQR6")]
#[doc(alias = "CAST_SetGQR7")]
pub fn set(gqr: Gqr, ty: QuantType, scale: i32) {
    let value = register(ty, scale);
    // SAFETY: compiled code never uses quantized loads or stores, so only the
    // conversions in this module see the change.
    unsafe {
        match gqr {
            Gqr::Gqr2 => spr::write::<{ num::GQR2 }>(value),
            Gqr::Gqr3 => spr::write::<{ num::GQR3 }>(value),
            Gqr::Gqr4 => spr::write::<{ num::GQR4 }>(value),
            Gqr::Gqr5 => spr::write::<{ num::GQR5 }>(value),
            Gqr::Gqr6 => spr::write::<{ num::GQR6 }>(value),
            Gqr::Gqr7 => spr::write::<{ num::GQR7 }>(value),
        }
    }
}

/// Assigns registers 2 to 5 to the integer types, without scaling.
#[doc(alias = "CAST_Init")]
pub fn init() {
    set(Gqr::Gqr2, QuantType::U8, 0);
    set(Gqr::Gqr3, QuantType::U16, 0);
    set(Gqr::Gqr4, QuantType::S8, 0);
    set(Gqr::Gqr5, QuantType::S16, 0);
}

macro_rules! casts {
    ($($int:ty, $gqr:literal, $num:ident, $load:ident, $store:ident, $la:literal, $lb:literal, $sa:literal, $sb:literal;)*) => {$(
        #[doc = concat!("Converts with the format in quantization register ", $gqr, ".")]
        #[doc(alias = $la)]
        #[doc(alias = $lb)]
        #[inline]
        pub fn $load(value: $int) -> f32 {
            #[cfg(target_arch = "powerpc")]
            {
                let mut data = [0u32; 2];
                let out: f32;
                // SAFETY: `psq_l f1, 0(r3), 1, gqr` reads at most four bytes, which
                // depends on the format in the register.
                unsafe {
                    (&raw mut data).cast::<$int>().write(value);
                    core::arch::asm!(
                        ".long (56<<26)|(1<<21)|(3<<16)|(1<<15)|({gqr}<<12)",
                        gqr = const $gqr, in("r3") &raw const data, out("f1") out,
                        options(nostack, readonly, preserves_flags),
                    );
                }
                out
            }
            #[cfg(not(target_arch = "powerpc"))]
            model::load(f64::from(value), spr::read::<{ num::$num }>())
        }

        #[doc = concat!("Converts with the format in quantization register ", $gqr, ", rounding toward zero and clamping.")]
        #[doc(alias = $sa)]
        #[doc(alias = $sb)]
        #[inline]
        pub fn $store(value: f32) -> $int {
            #[cfg(target_arch = "powerpc")]
            {
                let mut out = [0u32; 2];
                // SAFETY: `psq_st f1, 0(r3), 1, gqr` writes at most four bytes.
                unsafe {
                    core::arch::asm!(
                        ".long (60<<26)|(1<<21)|(3<<16)|(1<<15)|({gqr}<<12)",
                        gqr = const $gqr, in("r3") &raw mut out, in("f1") value,
                        options(nostack, preserves_flags),
                    );
                    (&raw const out).cast::<$int>().read()
                }
            }
            #[cfg(not(target_arch = "powerpc"))]
            {
                model::store(value, spr::read::<{ num::$num }>())
                    .clamp(f64::from(<$int>::MIN), f64::from(<$int>::MAX)) as $int
            }
        }
    )*};
}

casts! {
    u8, 2, GQR2, u8_to_f32, f32_to_u8, "castu8f32", "__castu8f32", "castf32u8", "__castf32u8";
    u16, 3, GQR3, u16_to_f32, f32_to_u16, "castu16f32", "__castu16f32", "castf32u16", "__castf32u16";
    i8, 4, GQR4, i8_to_f32, f32_to_i8, "casts8f32", "__casts8f32", "castf32s8", "__castf32s8";
    i16, 5, GQR5, i16_to_f32, f32_to_i16, "casts16f32", "__casts16f32", "castf32s16", "__castf32s16";
}

/// What the processor does, for the host.
#[cfg(not(target_arch = "powerpc"))]
mod model {
    /// Scale factor from a signed 6-bit exponent.
    fn factor(bits: u32) -> f64 {
        let exponent = ((bits & 0x3f) as i32) << 26 >> 26;
        if exponent >= 0 {
            (1u64 << exponent) as f64
        } else {
            1.0 / (1u64 << -exponent) as f64
        }
    }

    pub fn load(value: f64, gqr: u32) -> f32 {
        (value / factor(gqr >> 24)) as f32
    }

    pub fn store(value: f32, gqr: u32) -> f64 {
        f64::from(value) * factor(gqr >> 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casts_scale_and_clamp() {
        init();
        assert_eq!(spr::read::<{ num::GQR5 }>(), 0x0007_0007);
        assert_eq!(u8_to_f32(200), 200.0);
        assert_eq!(f32_to_u8(300.0), 255);
        assert_eq!(f32_to_i8(-1.9), -1);
        assert_eq!(f32_to_u16(-5.0), 0);

        set(Gqr::Gqr5, QuantType::S16, 8);
        assert_eq!(spr::read::<{ num::GQR5 }>(), 0x0807_0807);
        assert_eq!(i16_to_f32(-384), -1.5);
        assert_eq!(f32_to_i16(1.25), 320);
        assert_eq!(register(QuantType::U8, -1), 0x3f04_3f04);
    }
}
