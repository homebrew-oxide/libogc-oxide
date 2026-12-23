// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use core::fmt;

use crate::bits::{get, set};
use crate::context::{State, dirty};
use crate::enums::*;
use crate::{Color, FifoSink, Gx, PhysAddr};

/// Tells how a vertex refers to one of its attributes.
#[doc(alias = "GXVtxDesc")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VtxDesc {
    /// Index of the position and normal matrix.
    #[doc(alias = "GX_VA_PTNMTXIDX")]
    PosMtxIdx(bool),
    /// Index of the matrix for a texture coordinate.
    #[doc(
        alias = "GX_VA_TEX0MTXIDX",
        alias = "GX_VA_TEX1MTXIDX",
        alias = "GX_VA_TEX2MTXIDX",
        alias = "GX_VA_TEX3MTXIDX",
        alias = "GX_VA_TEX4MTXIDX",
        alias = "GX_VA_TEX5MTXIDX",
        alias = "GX_VA_TEX6MTXIDX",
        alias = "GX_VA_TEX7MTXIDX"
    )]
    TexMtxIdx(TexCoordId, bool),
    Position(AttrInput),
    Normal(AttrInput),
    /// Normal, binormal and tangent.
    #[doc(alias = "GX_VA_NBT")]
    Nbt(AttrInput),
    Color0(AttrInput),
    Color1(AttrInput),
    TexCoord(TexCoordId, AttrInput),
}

/// Number format of a vertex attribute.
///
/// `frac` is the number of fractional bits, from 0 to 31. It applies to integer types only.
#[doc(alias = "GXVtxAttrFmt")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VtxAttrFmt {
    Position {
        count: PosCount,
        ty: CompType,
        frac: u8,
    },
    Normal {
        count: NrmCount,
        ty: NrmType,
    },
    Color0 {
        count: ClrCount,
        format: ColorFmt,
    },
    Color1 {
        count: ClrCount,
        format: ColorFmt,
    },
    TexCoord {
        coord: TexCoordId,
        count: TexCount,
        ty: CompType,
        frac: u8,
    },
}

/// A vertex with position, texture coordinate and color.
#[doc(alias = "_vtx")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Vtx {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub s: u16,
    pub t: u16,
    pub rgba: u32,
}

mod sealed {
    use crate::FifoSink;

    pub trait Put: Copy {
        fn put(self, fifo: &mut impl FifoSink);
    }
}
use sealed::Put;

/// A number that positions and texture coordinates can consist of.
pub trait Component: Put {
    const TYPE: CompType;
}

/// A number that normals can consist of.
pub trait NormalComponent: Component {}

/// An index into a vertex array.
pub trait VertexIndex: Put {
    const TYPE: AttrInput;
}

macro_rules! components {
    ($($ty:ident $write:ident $as:ident $variant:ident;)*) => {$(
        impl Put for $ty {
            #[inline]
            fn put(self, fifo: &mut impl FifoSink) {
                fifo.$write(self as $as);
            }
        }

        impl Component for $ty {
            const TYPE: CompType = CompType::$variant;
        }
    )*};
}

components! {
    u8 u8 u8 U8;
    i8 u8 u8 S8;
    u16 u16 u16 U16;
    i16 u16 u16 S16;
    f32 f32 f32 F32;
}

impl NormalComponent for i8 {}
impl NormalComponent for i16 {}
impl NormalComponent for f32 {}

impl VertexIndex for u8 {
    const TYPE: AttrInput = AttrInput::Index8;
}

impl VertexIndex for u16 {
    const TYPE: AttrInput = AttrInput::Index16;
}

#[derive(Clone, Copy, Debug)]
enum Attr {
    MatrixIndex,
    Position,
    Normal,
    Color,
    TexCoord,
}

const COLOR_KIND: u16 = 16;

/// One piece of a vertex: attribute, encoding and size in bytes, packed for a fast comparison.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Slot(u16);

impl Slot {
    const NONE: Self = Self(0);
    const MATRIX_INDEX: Self = Self::new(Attr::MatrixIndex, 0, 1);

    const fn new(attr: Attr, kind: u16, size: u16) -> Self {
        Self((attr as u16) << 13 | kind << 8 | size)
    }

    const fn index(attr: Attr, input: AttrInput) -> Self {
        let size = input.bits() as u16 - 1;
        Self::new(attr, size - 1, size)
    }

    const fn direct(attr: Attr, ty: CompType, count: u16) -> Self {
        let size = match ty {
            CompType::U8 | CompType::S8 => 1,
            CompType::U16 | CompType::S16 => 2,
            CompType::F32 => 4,
        };
        Self::new(attr, 2 + ty.bits() as u16, size * count)
    }

    const fn color(size: u16) -> Self {
        Self::new(Attr::Color, COLOR_KIND, size)
    }

    const fn size(self) -> u32 {
        self.0 as u32 & 0xff
    }
}

impl fmt::Debug for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const ATTRS: [Attr; 5] = [
            Attr::MatrixIndex,
            Attr::Position,
            Attr::Normal,
            Attr::Color,
            Attr::TexCoord,
        ];
        const KINDS: [&str; 7] = ["u8 index", "u16 index", "u8", "i8", "u16", "i16", "f32"];
        let kind = KINDS
            .get(usize::from(self.0 >> 8 & 0x1f))
            .unwrap_or(&"direct");
        let attr = ATTRS[usize::from(self.0 >> 13)];
        write!(f, "{attr:?} as {kind} ({} bytes)", self.size())
    }
}

/// Order and size of the pieces of a vertex, as the command processor reads them.
#[derive(Clone, Copy)]
pub(crate) struct Layout {
    slots: [Slot; 23],
    len: u8,
    size: u8,
}

impl Layout {
    pub const EMPTY: Self = Self {
        slots: [Slot::NONE; 23],
        len: 0,
        size: 0,
    };

    fn push(&mut self, slot: Slot) {
        self.slots[usize::from(self.len)] = slot;
        self.len += 1;
        self.size += slot.size() as u8;
    }

    fn push_input(&mut self, attr: Attr, input: u32, direct: Slot) {
        match input {
            0 => {}
            1 => self.push(direct),
            2 => self.push(Slot::index(attr, AttrInput::Index8)),
            _ => self.push(Slot::index(attr, AttrInput::Index16)),
        }
    }

    fn new(st: &State, format: usize) -> Self {
        let vat = &st.vat[format];
        let mut layout = Self::EMPTY;
        for _ in 0..get(st.vcd_lo, 0, 9).count_ones() {
            layout.push(Slot::MATRIX_INDEX);
        }

        let count = 2 + get(vat[0], 0, 1) as u16;
        let position = Slot::direct(Attr::Position, comp_type(get(vat[0], 1, 3)), count);
        layout.push_input(Attr::Position, get(st.vcd_lo, 9, 2), position);

        let input = get(st.vcd_lo, 11, 2);
        let nbt = get(vat[0], 9, 1) != 0;
        let separate_indices = get(vat[0], 31, 1) != 0;
        let vectors = if nbt && (input == 1 || separate_indices) {
            3
        } else {
            1
        };
        for _ in 0..vectors {
            let normal = Slot::direct(Attr::Normal, comp_type(get(vat[0], 10, 3)), 3);
            layout.push_input(Attr::Normal, input, normal);
        }

        for i in 0..2 {
            let size = match get(vat[0], 14 + i * 4, 3) {
                0 | 3 => 2,
                1 | 4 => 3,
                _ => 4,
            };
            layout.push_input(
                Attr::Color,
                get(st.vcd_lo, 13 + i * 2, 2),
                Slot::color(size),
            );
        }

        for (i, &(reg, shift)) in TEX_FIELDS.iter().enumerate() {
            let format = get(vat[reg], shift, 4);
            let count = 1 + (format & 1) as u16;
            let coord = Slot::direct(Attr::TexCoord, comp_type(format >> 1), count);
            layout.push_input(Attr::TexCoord, get(st.vcd_hi, i as u32 * 2, 2), coord);
        }
        layout
    }
}

const fn comp_type(bits: u32) -> CompType {
    match bits {
        0 => CompType::U8,
        1 => CompType::S8,
        2 => CompType::U16,
        3 => CompType::S16,
        _ => CompType::F32,
    }
}

/// Register and shift of the format of each texture coordinate.
const TEX_FIELDS: [(usize, u32); 8] = [
    (0, 21),
    (1, 0),
    (1, 9),
    (1, 18),
    (1, 27),
    (2, 5),
    (2, 14),
    (2, 23),
];

/// Progress of the primitive that is being sent.
///
/// It lives in the context and not in [`Vertices`], so that a leaked guard can't leave the
/// command stream out of step.
#[derive(Default)]
pub(crate) struct OpenPrimitive {
    format: u8,
    slot: u8,
    left: u16,
}

/// The primitive ended before all announced vertices were sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IncompletePrimitive {
    /// How many vertices are missing, with the unfinished one.
    pub missing: u16,
}

impl fmt::Display for IncompletePrimitive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} vertices are missing", self.missing)
    }
}

impl core::error::Error for IncompletePrimitive {}

/// Receives the vertices of a primitive, see [`Gx::begin`].
///
/// Attributes have to arrive in the order matrix indices, position, normal, colors, texture
/// coordinates, and in the format that the descriptors and formats say. The methods panic on
/// anything else and on surplus vertices, because the graphics processor would take the data for
/// commands. Missing vertices are filled with zeros when the value goes away.
#[must_use = "a primitive needs vertices"]
pub struct Vertices<'a, F: FifoSink> {
    gx: &'a mut Gx<F>,
}

#[cold]
#[track_caller]
fn wrong_attribute(expected: Slot, given: Slot) -> ! {
    panic!("the vertex format expects {expected:?} next, not {given:?}");
}

impl<F: FifoSink> Vertices<'_, F> {
    #[inline]
    #[track_caller]
    fn send(&mut self, slot: Slot, values: &[impl Put]) {
        let prim = &mut self.gx.prim;
        assert!(prim.left != 0, "all announced vertices are sent already");
        let layout = &self.gx.st.layouts[usize::from(prim.format)];
        let expected = layout.slots[usize::from(prim.slot)];
        if slot != expected {
            wrong_attribute(expected, slot);
        }
        prim.slot += 1;
        if prim.slot == layout.len {
            prim.slot = 0;
            prim.left -= 1;
        }
        for value in values {
            value.put(&mut self.gx.fifo);
        }
    }

    /// Sends the index of a position matrix or of a texture matrix.
    #[doc(alias = "GX_MatrixIndex1x8")]
    #[inline]
    #[track_caller]
    pub fn matrix_index(&mut self, matrix: impl Into<crate::TexGenMtx>) {
        self.send(Slot::MATRIX_INDEX, &[matrix.into().bits() as u8]);
    }

    /// Sends a position with two or three components.
    #[doc(
        alias = "GX_Position3f32",
        alias = "GX_Position3u16",
        alias = "GX_Position3s16",
        alias = "GX_Position3u8",
        alias = "GX_Position3s8",
        alias = "GX_Position2f32",
        alias = "GX_Position2u16",
        alias = "GX_Position2s16",
        alias = "GX_Position2u8",
        alias = "GX_Position2s8"
    )]
    #[inline]
    #[track_caller]
    pub fn position<C: Component, const N: usize>(&mut self, position: [C; N]) {
        const { assert!(N == 2 || N == 3) }
        self.send(Slot::direct(Attr::Position, C::TYPE, N as u16), &position);
    }

    #[doc(alias = "GX_Position1x8", alias = "GX_Position1x16")]
    #[inline]
    #[track_caller]
    pub fn position_index<I: VertexIndex>(&mut self, index: I) {
        self.send(const { Slot::index(Attr::Position, I::TYPE) }, &[index]);
    }

    /// Sends a normal. The NBT formats take the normal, the binormal and the tangent in turn.
    #[doc(
        alias = "GX_Normal3f32",
        alias = "GX_Normal3s16",
        alias = "GX_Normal3s8"
    )]
    #[inline]
    #[track_caller]
    pub fn normal<C: NormalComponent>(&mut self, normal: [C; 3]) {
        self.send(const { Slot::direct(Attr::Normal, C::TYPE, 3) }, &normal);
    }

    #[doc(alias = "GX_Normal1x8", alias = "GX_Normal1x16")]
    #[inline]
    #[track_caller]
    pub fn normal_index<I: VertexIndex>(&mut self, index: I) {
        self.send(const { Slot::index(Attr::Normal, I::TYPE) }, &[index]);
    }

    /// Sends a color for [`ColorFmt::Rgba8`] or [`ColorFmt::Rgbx8`].
    #[doc(alias = "GX_Color4u8")]
    #[inline]
    #[track_caller]
    pub fn color(&mut self, color: Color) {
        self.color_u32(color.to_rgba());
    }

    /// Sends a color for [`ColorFmt::Rgb8`], or three bytes for [`ColorFmt::Rgba6`].
    #[doc(alias = "GX_Color3u8")]
    #[inline]
    #[track_caller]
    pub fn color_rgb(&mut self, rgb: [u8; 3]) {
        self.send(const { Slot::color(3) }, &rgb);
    }

    /// Sends a color for [`ColorFmt::Rgb8`] with channels from 0 to 1.
    #[doc(alias = "GX_Color3f32")]
    #[inline]
    #[track_caller]
    pub fn color_rgb_f32(&mut self, rgb: [f32; 3]) {
        self.color_rgb(rgb.map(|v| (v * 255.0) as u8));
    }

    /// Sends a packed 32 bit color, `0xRRGGBBAA`.
    #[doc(alias = "GX_Color1u32")]
    #[inline]
    #[track_caller]
    pub fn color_u32(&mut self, rgba: u32) {
        self.send(const { Slot::color(4) }, &rgba.to_be_bytes());
    }

    /// Sends a packed 16 bit color for [`ColorFmt::Rgb565`] or [`ColorFmt::Rgba4`].
    #[doc(alias = "GX_Color1u16")]
    #[inline]
    #[track_caller]
    pub fn color_u16(&mut self, color: u16) {
        self.send(const { Slot::color(2) }, &[color]);
    }

    #[doc(alias = "GX_Color1x8", alias = "GX_Color1x16")]
    #[inline]
    #[track_caller]
    pub fn color_index<I: VertexIndex>(&mut self, index: I) {
        self.send(const { Slot::index(Attr::Color, I::TYPE) }, &[index]);
    }

    /// Sends a texture coordinate with one or two components.
    #[doc(
        alias = "GX_TexCoord2f32",
        alias = "GX_TexCoord2u16",
        alias = "GX_TexCoord2s16",
        alias = "GX_TexCoord2u8",
        alias = "GX_TexCoord2s8",
        alias = "GX_TexCoord1f32",
        alias = "GX_TexCoord1u16",
        alias = "GX_TexCoord1s16",
        alias = "GX_TexCoord1u8",
        alias = "GX_TexCoord1s8"
    )]
    #[inline]
    #[track_caller]
    pub fn tex_coord<C: Component, const N: usize>(&mut self, coord: [C; N]) {
        const { assert!(N == 1 || N == 2) }
        self.send(Slot::direct(Attr::TexCoord, C::TYPE, N as u16), &coord);
    }

    #[doc(alias = "GX_TexCoord1x8", alias = "GX_TexCoord1x16")]
    #[inline]
    #[track_caller]
    pub fn tex_coord_index<I: VertexIndex>(&mut self, index: I) {
        self.send(const { Slot::index(Attr::TexCoord, I::TYPE) }, &[index]);
    }

    /// Returns how many vertices are still to be sent, with the unfinished one.
    pub fn remaining(&self) -> u16 {
        self.gx.prim.left
    }

    /// Ends the primitive and reports missing vertices.
    #[doc(alias = "GX_End")]
    pub fn end(self) -> Result<(), IncompletePrimitive> {
        match self.remaining() {
            0 => Ok(()),
            missing => Err(IncompletePrimitive { missing }),
        }
    }
}

impl<F: FifoSink> Drop for Vertices<'_, F> {
    fn drop(&mut self) {
        self.gx.finish_primitive();
    }
}

impl State {
    fn describe(&mut self, desc: VtxDesc) {
        let lo = &mut self.vcd_lo;
        match desc {
            VtxDesc::PosMtxIdx(on) => set(lo, on.into(), 0, 1),
            VtxDesc::TexMtxIdx(coord, on) => set(lo, on.into(), 1 + coord.bits(), 1),
            VtxDesc::Position(input) => set(lo, input.bits(), 9, 2),
            VtxDesc::Normal(input) => {
                set(lo, input.bits(), 11, 2);
                self.vcd_nrms = 1;
            }
            VtxDesc::Nbt(input) => {
                set(lo, input.bits(), 11, 2);
                self.vcd_nrms = 2;
            }
            VtxDesc::Color0(input) => set(lo, input.bits(), 13, 2),
            VtxDesc::Color1(input) => set(lo, input.bits(), 15, 2),
            VtxDesc::TexCoord(coord, input) => {
                set(&mut self.vcd_hi, input.bits(), coord.bits() * 2, 2);
            }
        }
    }

    fn set_format(&mut self, format: usize, attr: VtxAttrFmt) {
        let vat = &mut self.vat[format];
        let frac = match attr {
            VtxAttrFmt::Position { count, ty, frac } => {
                set(&mut vat[0], ty.bits() << 1 | count.bits(), 0, 4);
                set(&mut vat[0], frac.into(), 4, 5);
                frac
            }
            VtxAttrFmt::Normal { count, ty } => {
                set(&mut vat[0], (count != NrmCount::Xyz).into(), 9, 1);
                set(&mut vat[0], ty.bits(), 10, 3);
                set(&mut vat[0], (count == NrmCount::Nbt3).into(), 31, 1);
                0
            }
            VtxAttrFmt::Color0 { count, format } => {
                set(&mut vat[0], format.bits() << 1 | count.bits(), 13, 4);
                0
            }
            VtxAttrFmt::Color1 { count, format } => {
                set(&mut vat[0], format.bits() << 1 | count.bits(), 17, 4);
                0
            }
            VtxAttrFmt::TexCoord {
                coord,
                count,
                ty,
                frac,
            } => {
                let (reg, shift) = TEX_FIELDS[coord as usize];
                set(&mut vat[reg], ty.bits() << 1 | count.bits(), shift, 4);
                // The format of the fifth coordinate is split across two registers.
                let (reg, shift) = if shift == 27 {
                    (2, 0)
                } else {
                    (reg, shift + 4)
                };
                set(&mut vat[reg], frac.into(), shift, 5);
                frac
            }
        };
        if frac != 0 {
            vat[0] |= 0x4000_0000;
        }
    }
}

impl<F: FifoSink> Gx<F> {
    /// Starts a primitive with `count` vertices.
    #[doc(alias = "GX_Begin")]
    pub fn begin(&mut self, primitive: Primitive, format: VtxFmt, count: u16) -> Vertices<'_, F> {
        self.finish_primitive();
        self.send_dirty();
        let i = format as usize;
        if self.st.layouts_valid & 1 << i == 0 {
            self.st.layouts[i] = Layout::new(&self.st, i);
            self.st.layouts_valid |= 1 << i;
        }
        self.fifo.u8((primitive.bits() | format.bits()) as u8);
        self.fifo.u16(count);
        let left = if self.st.layouts[i].len == 0 {
            0
        } else {
            count
        };
        self.prim = OpenPrimitive {
            format: i as u8,
            slot: 0,
            left,
        };
        Vertices { gx: self }
    }

    /// Fills up a primitive that got fewer vertices than announced.
    pub(crate) fn finish_primitive(&mut self) {
        let prim = core::mem::take(&mut self.prim);
        if prim.left == 0 {
            return;
        }
        let layout = &self.st.layouts[usize::from(prim.format)];
        let sent: u32 = layout.slots[..usize::from(prim.slot)]
            .iter()
            .map(|s| s.size())
            .sum();
        for _ in sent..u32::from(prim.left) * u32::from(layout.size) {
            self.fifo.u8(0);
        }
    }

    /// Sets how vertices refer to one attribute.
    #[doc(alias = "GX_SetVtxDesc")]
    pub fn set_vtx_desc(&mut self, desc: VtxDesc) {
        self.set_vtx_descs([desc]);
    }

    /// Sets how vertices refer to several attributes. The others stay as they are.
    #[doc(alias = "GX_SetVtxDescv")]
    pub fn set_vtx_descs(&mut self, descs: impl IntoIterator<Item = VtxDesc>) {
        for desc in descs {
            self.st.describe(desc);
        }
        self.st.layouts_valid = 0;
        self.st.dirty |= dirty::VCD;
    }

    /// Returns the attributes that vertices have at the moment.
    #[doc(alias = "GX_GetVtxDescv")]
    pub fn vtx_descs(&self) -> impl Iterator<Item = VtxDesc> {
        let (lo, hi, nrms) = (self.st.vcd_lo, self.st.vcd_hi, self.st.vcd_nrms);
        let input = |reg, shift| match get(reg, shift, 2) {
            0 => None,
            1 => Some(AttrInput::Direct),
            2 => Some(AttrInput::Index8),
            _ => Some(AttrInput::Index16),
        };
        let coords = TexCoordId::ALL.iter().copied();
        let matrices = coords
            .clone()
            .filter(move |c| get(lo, 1 + c.bits(), 1) != 0)
            .map(|c| VtxDesc::TexMtxIdx(c, true));
        (get(lo, 0, 1) != 0)
            .then_some(VtxDesc::PosMtxIdx(true))
            .into_iter()
            .chain(matrices)
            .chain(input(lo, 9).map(VtxDesc::Position))
            .chain(input(lo, 11).map(if nrms == 2 {
                VtxDesc::Nbt
            } else {
                VtxDesc::Normal
            }))
            .chain(input(lo, 13).map(VtxDesc::Color0))
            .chain(input(lo, 15).map(VtxDesc::Color1))
            .chain(coords.filter_map(move |c| Some(VtxDesc::TexCoord(c, input(hi, c.bits() * 2)?))))
    }

    /// Removes all attributes from the vertices.
    #[doc(alias = "GX_ClearVtxDesc")]
    pub fn clear_vtx_desc(&mut self) {
        self.st.vcd_nrms = 0;
        self.st.vcd_lo = 0;
        self.st.vcd_hi = 0;
        self.st.layouts_valid = 0;
        self.st.dirty |= dirty::VCD;
    }

    /// Sets the number format of one attribute.
    #[doc(alias = "GX_SetVtxAttrFmt")]
    pub fn set_vtx_attr_fmt(&mut self, format: VtxFmt, attr: VtxAttrFmt) {
        self.set_vtx_attr_fmts(format, [attr]);
    }

    /// Sets the number format of several attributes. The others stay as they are.
    #[doc(alias = "GX_SetVtxAttrFmtv")]
    pub fn set_vtx_attr_fmts(
        &mut self,
        format: VtxFmt,
        attrs: impl IntoIterator<Item = VtxAttrFmt>,
    ) {
        for attr in attrs {
            self.st.set_format(format as usize, attr);
        }
        self.st.vat_dirty |= 1 << format as u8;
        self.st.layouts_valid &= !(1 << format as u8);
        self.st.dirty |= dirty::VAT;
    }

    pub(crate) fn send_vcd(&mut self) {
        let (lo, hi) = (self.st.vcd_lo, self.st.vcd_hi);
        self.cp(0x50, lo);
        self.cp(0x60, hi);
        let present = |reg, shifts: core::ops::Range<u32>| {
            shifts
                .step_by(2)
                .filter(|&shift| get(reg, shift, 2) != 0)
                .count() as u32
        };
        let colors = present(lo, 13..17);
        let coords = present(hi, 0..16);
        self.xf(0x1008, coords << 4 | self.st.vcd_nrms << 2 | colors);
    }

    pub(crate) fn send_vat(&mut self) {
        let dirty = core::mem::take(&mut self.st.vat_dirty);
        for i in (0..8u8).filter(|i| dirty & 1 << i != 0) {
            let [a, b, c] = self.st.vat[usize::from(i)];
            self.cp(0x70 | i, a);
            self.cp(0x80 | i, b);
            self.cp(0x90 | i, c);
        }
    }

    /// Sets where indexed attributes come from. `stride` is the distance of the elements in bytes.
    ///
    /// The data has to be written back from the data cache before the graphics processor reads it.
    #[doc(alias = "GX_SetArray")]
    pub fn set_array(&mut self, array: VtxArray, data: PhysAddr, stride: u8) {
        let i = (array.bits() - VtxArray::Position.bits()) as u8;
        self.cp(0xa0 + i, data.get());
        self.cp(0xb0 + i, stride.into());
    }

    /// Drops cached vertex data. Needed after an array changed.
    #[doc(alias = "GX_InvVtxCache")]
    pub fn inv_vtx_cache(&mut self) {
        self.command(0x48);
    }
}
