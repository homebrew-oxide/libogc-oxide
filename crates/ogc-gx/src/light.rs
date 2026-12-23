// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use core::ops::{BitOr, BitOrAssign};

use crate::bits::{field, set};
use crate::context::dirty;
use crate::enums::*;
use crate::{Color, Console, FifoSink, Gx};

/// A set of lights.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LightMask(u8);

impl LightMask {
    #[doc(alias = "GX_LIGHTNULL")]
    pub const NONE: Self = Self(0);
    pub const ALL: Self = Self(0xff);

    pub const fn bits(self) -> u8 {
        self.0
    }
}

impl From<Light> for LightMask {
    fn from(light: Light) -> Self {
        Self(light as u8)
    }
}

impl<T: Into<Self>> BitOr<T> for LightMask {
    type Output = Self;

    fn bitor(self, rhs: T) -> Self {
        Self(self.0 | rhs.into().0)
    }
}

impl<T: Into<Self>> BitOrAssign<T> for LightMask {
    fn bitor_assign(&mut self, rhs: T) {
        self.0 |= rhs.into().0;
    }
}

impl BitOr for Light {
    type Output = LightMask;

    fn bitor(self, rhs: Self) -> LightMask {
        LightMask::from(self) | rhs
    }
}

/// A light in the layout that the graphics processor loads from [`VtxArray::Light`].
#[doc(alias = "GXLightObj", alias = "_gx_litobj")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct LightObj {
    reserved: [u32; 3],
    color: u32,
    /// Angle attenuation.
    a: [f32; 3],
    /// Distance attenuation.
    k: [f32; 3],
    pos: [f32; 3],
    dir: [f32; 3],
}

const _: () = {
    assert!(size_of::<LightObj>() == 64);
    assert!(core::mem::offset_of!(LightObj, color) == 12);
    assert!(core::mem::offset_of!(LightObj, k) == 28);
    assert!(core::mem::offset_of!(LightObj, dir) == 52);
};

/// Distance that stands in for infinity in specular lights.
const fn far_away(console: Console) -> f32 {
    match console {
        Console::GameCube => -1_048_576.0,
        Console::Wii => -1.0e18,
    }
}

impl LightObj {
    /// Sets the position in view space.
    #[doc(alias = "GX_InitLightPos", alias = "GX_InitLightPosv")]
    pub fn set_pos(&mut self, pos: [f32; 3]) {
        self.pos = pos;
    }

    /// Sets the direction of a spotlight in view space.
    #[doc(alias = "GX_InitLightDir", alias = "GX_InitLightDirv")]
    pub fn set_dir(&mut self, dir: [f32; 3]) {
        self.dir = dir.map(|v| -v);
    }

    #[doc(alias = "GX_InitLightColor")]
    pub fn set_color(&mut self, color: Color) {
        self.color = color.to_rgba();
    }

    /// Sets the coefficients of the angle attenuation `a` and the distance attenuation `k`.
    #[doc(alias = "GX_InitLightAttn")]
    pub fn set_attn(&mut self, a: [f32; 3], k: [f32; 3]) {
        self.a = a;
        self.k = k;
    }

    #[doc(alias = "GX_InitLightAttnA")]
    pub fn set_attn_a(&mut self, a: [f32; 3]) {
        self.a = a;
    }

    #[doc(alias = "GX_InitLightAttnK")]
    pub fn set_attn_k(&mut self, k: [f32; 3]) {
        self.k = k;
    }

    /// Sets the attenuation for a specular light.
    #[doc(alias = "GX_InitLightShininess")]
    pub fn set_shininess(&mut self, shininess: f32) {
        let half = shininess / 2.0;
        self.set_attn([0.0, 0.0, 1.0], [half, 0.0, 1.0 - half]);
    }

    /// Sets the distance attenuation from the brightness `ref_brightness` at `ref_dist`.
    ///
    /// Turns the attenuation off if the distance is negative or the brightness is outside of
    /// `0.0..1.0`.
    #[doc(alias = "GX_InitLightDistAttn")]
    pub fn set_dist_attn(&mut self, ref_dist: f32, ref_brightness: f32, curve: DistAttnFn) {
        let valid = ref_dist >= 0.0 && (0.0..1.0).contains(&ref_brightness);
        let (d, b) = (ref_dist, ref_brightness);
        self.k = match curve {
            DistAttnFn::Gentle if valid => [1.0, (1.0 - b) / (b * d), 0.0],
            DistAttnFn::Medium if valid => [
                1.0,
                0.5 * (1.0 - b) / (b * d),
                0.5 * (1.0 - b) / (b * d * d),
            ],
            DistAttnFn::Steep if valid => [1.0, 0.0, (1.0 - b) / (b * d * d)],
            _ => [1.0, 0.0, 0.0],
        };
    }

    /// Sets the angle attenuation of a spotlight. `cutoff` is in degrees, up to 90.
    ///
    /// Larger or negative angles turn the attenuation off.
    #[doc(alias = "GX_InitLightSpot")]
    pub fn set_spot(&mut self, cutoff: f32, curve: SpotFn) {
        let curve = if (0.0..=90.0).contains(&cutoff) {
            curve
        } else {
            SpotFn::Off
        };
        let radians = (f64::from(cutoff) * core::f64::consts::PI / 180.0) as f32;
        let cr = libm::cosf(radians);
        let d = (1.0 - cr) * (1.0 - cr);
        self.a = match curve {
            SpotFn::Off => [1.0, 0.0, 0.0],
            SpotFn::Flat => [-1000.0 * cr, 1000.0, 0.0],
            SpotFn::Cos => [-cr / (1.0 - cr), 1.0 / (1.0 - cr), 0.0],
            SpotFn::Cos2 => [0.0, -cr / (1.0 - cr), 1.0 / (1.0 - cr)],
            SpotFn::Sharp => [cr * (cr - 2.0), 2.0 / d, -1.0 / d],
            SpotFn::Ring1 => [-4.0 * cr / d, 4.0 * (1.0 + cr) / d, -4.0 / d],
            SpotFn::Ring2 => [1.0 - 2.0 * cr * cr / d, 4.0 * cr / d, -2.0 / d],
        };
    }

    /// Makes this a parallel specular light with the direction `n` and the half angle `half`.
    #[doc(alias = "GX_InitSpecularDirHA", alias = "GX_InitSpecularDirHAv")]
    pub fn set_specular_dir_ha(&mut self, console: Console, n: [f32; 3], half: [f32; 3]) {
        self.pos = n.map(|v| v * far_away(console));
        self.dir = half;
    }

    /// Makes this a parallel specular light with the direction `n`, for a viewer that looks along
    /// the negative Z axis.
    #[doc(alias = "GX_InitSpecularDir", alias = "GX_InitSpecularDirv")]
    pub fn set_specular_dir(&mut self, console: Console, n: [f32; 3]) {
        let [x, y, z] = [-n[0], -n[1], -n[2] + 1.0];
        let mut scale = x * x + y * y + z * z;
        if scale != 0.0 {
            scale = 1.0 / libm::sqrtf(scale);
        }
        self.set_specular_dir_ha(console, n, [x * scale, y * scale, z * scale]);
    }

    /// Returns the coefficients of the angle and distance attenuation.
    pub fn attn(&self) -> ([f32; 3], [f32; 3]) {
        (self.a, self.k)
    }
}

impl<F: FifoSink> Gx<F> {
    /// Sets how many color channels are output, from 0 to 2.
    #[doc(alias = "GX_SetNumChans")]
    pub fn set_num_chans(&mut self, count: u8) {
        debug_assert!(count <= 2);
        set(&mut self.st.gen_mode, count.into(), 4, 3);
        self.st.dirty |= dirty::NUM_CHANS | dirty::GEN_MODE;
    }

    /// Configures the lighting of a channel.
    ///
    /// As upstream, every channel except [`ColorChannel::Color0A0`] also sets the alpha of the
    /// second channel. Set [`ColorChannel::Alpha1`] last when you configure channels one by one.
    #[doc(alias = "GX_SetChanCtrl")]
    #[allow(clippy::too_many_arguments)]
    pub fn set_chan_ctrl(
        &mut self,
        channel: ColorChannel,
        enable: bool,
        ambient: ColorSrc,
        material: ColorSrc,
        lights: LightMask,
        diffuse: DiffuseFn,
        attn: AttnFn,
    ) {
        let diffuse = if attn == AttnFn::Specular {
            DiffuseFn::None
        } else {
            diffuse
        };
        let lights = u32::from(lights.bits());
        let value = material.bits()
            | field(enable.into(), 1, 1)
            | field(lights, 2, 4)
            | field(ambient.bits(), 6, 1)
            | field(diffuse.bits(), 7, 2)
            | field((attn != AttnFn::None).into(), 9, 1)
            | field((attn != AttnFn::Specular).into(), 10, 1)
            | field(lights >> 4, 11, 4);
        let first = channel as usize & 3;
        let (alpha, pair) = if channel == ColorChannel::Color0A0 {
            (2, 0b0101)
        } else {
            (3, 0b1010)
        };
        self.st.chan_ctrl[first] = value;
        self.st.chan_ctrl[alpha] = value;
        self.st.dirty |= dirty::CHAN_CTRL0 * (1 << first | pair);
    }

    #[doc(alias = "GX_SetChanAmbColor")]
    pub fn set_chan_amb_color(&mut self, channel: ColorChannel, color: Color) {
        let i = replace_color(&mut self.st.amb_color, channel, color);
        self.st.dirty |= dirty::AMB_COLOR0 << i;
    }

    #[doc(alias = "GX_SetChanMatColor")]
    pub fn set_chan_mat_color(&mut self, channel: ColorChannel, color: Color) {
        let i = replace_color(&mut self.st.mat_color, channel, color);
        self.st.dirty |= dirty::MAT_COLOR0 << i;
    }

    #[doc(alias = "GX_LoadLightObj")]
    pub fn load_light_obj(&mut self, obj: &LightObj, light: Light) {
        self.xf_block(light_addr(light), 16);
        for _ in 0..3 {
            self.fifo.u32(0);
        }
        self.fifo.u32(obj.color);
        for v in [obj.a, obj.k, obj.pos, obj.dir].as_flattened() {
            self.fifo.f32(*v);
        }
    }

    /// Loads a light from the array [`VtxArray::Light`].
    #[doc(alias = "GX_LoadLightObjIdx")]
    pub fn load_light_obj_idx(&mut self, index: u16, light: Light) {
        self.load_indexed(0x38, index, 16, light_addr(light));
    }
}

const fn light_addr(light: Light) -> u16 {
    0x600 | (light.bits().trailing_zeros() << 4) as u16
}

fn replace_color(regs: &mut [u32; 2], channel: ColorChannel, color: Color) -> usize {
    use ColorChannel::*;
    let (i, mask) = match channel {
        Color0 => (0, 0xffff_ff00),
        Color1 => (1, 0xffff_ff00),
        Alpha0 => (0, 0xff),
        Alpha1 => (1, 0xff),
        Color0A0 => (0, u32::MAX),
        Color1A1 => (1, u32::MAX),
    };
    regs[i] = regs[i] & !mask | color.to_rgba() & mask;
    i
}
