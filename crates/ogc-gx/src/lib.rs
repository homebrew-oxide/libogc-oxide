// SPDX-License-Identifier: Zlib
//! GX, the graphics library of the GameCube and Wii.
//!
//! [`Gx`] holds a copy of the write-only registers of the graphics processor and encodes commands
//! into a [`FifoSink`]. On the console the sink is the write gather pipe. A `Vec<u8>` works too,
//! which makes the encoder testable anywhere.
//!
//! [`GpFifo`] manages the FIFO memory and the interrupts. It reaches the memory mapped registers
//! through [`GpRegs`].
//!
//! The crate is safe except where the graphics processor writes to main memory or runs commands
//! from it: [`CopyTarget::new`], [`Gx::call_display_list`], and the [`GpFifo`] methods that take
//! memory.

#![no_std]
#![deny(unsafe_code)]

extern crate alloc;

mod bits;
mod context;
mod copy;
mod enums;
mod fifo;
mod fog;
mod indirect;
mod light;
mod list;
mod mode;
mod perf;
mod pixel;
mod regs;
mod sink;
mod tev;
mod texture;
mod transform;
mod vertex;

pub use bits::PhysAddr;
pub use context::{Console, Gx, Misc};
pub use copy::{CopyError, CopyTarget};
pub use enums::*;
pub use fifo::{
    DrawDoneSignal, FIFO_HI_WATERMARK, FIFO_MIN_SIZE, FifoError, FifoObj, GpEvents, GpFifo,
    GpThread,
};
pub use fog::FogAdjTable;
pub use light::{LightMask, LightObj};
pub use list::{DisplayList, DisplayListOverflow, DisplayListSink};
pub use mode::{adjust_for_overscan, y_scale_factor};
pub use ogc_core::video::RenderMode;
pub use perf::{VCacheCounters, XfRasCounters};
pub use regs::{BoundingBox, CpReg, GpRegs, GpStatus, MiReg, PeReg, PiReg, PixelRegs};
pub use sink::FifoSink;
pub use tev::TevTexMap;
pub use texture::{
    TexError, TexInfo, TexObj, TexRegion, TexRegionFn, TlutObj, TlutRegion, TlutRegionFn,
};
pub use transform::{TexGenMtx, TexMtxSlot};
pub use vertex::{
    Component, IncompletePrimitive, NormalComponent, VertexIndex, Vertices, Vtx, VtxAttrFmt,
    VtxDesc,
};

/// Largest value of the 24 bit depth buffer.
#[doc(alias = "GX_MAX_Z24")]
pub const MAX_Z24: u32 = 0x00ff_ffff;

/// A color with 8 bits per channel.
#[doc(alias = "GXColor", alias = "_gx_color")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Self = Self::new(0, 0, 0, 0);
    pub const WHITE: Self = Self::new(255, 255, 255, 255);

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Packs the color as `0xRRGGBBAA`.
    pub const fn to_rgba(self) -> u32 {
        u32::from_be_bytes([self.r, self.g, self.b, self.a])
    }
}

/// A color with signed 11 bit channels, from -1024 to 1023, for the TEV registers.
#[doc(alias = "GXColorS10", alias = "_gx_colors10")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct ColorS10 {
    pub r: i16,
    pub g: i16,
    pub b: i16,
    pub a: i16,
}

impl From<Color> for ColorS10 {
    fn from(color: Color) -> Self {
        Self {
            r: color.r.into(),
            g: color.g.into(),
            b: color.b.into(),
            a: color.a.into(),
        }
    }
}
