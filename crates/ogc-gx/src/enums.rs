// SPDX-License-Identifier: Zlib
//! Values of the GX constants, one enum per group.

macro_rules! gx_enum {
    ($(#[$meta:meta])* $name:ident: $repr:ident {
        $($(#[$vmeta:meta])* $variant:ident = $value:literal,)+
    }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[repr($repr)]
        pub enum $name {
            $($(#[$vmeta])* $variant = $value,)+
        }

        impl $name {
            /// Every value, in ascending order of declaration.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub(crate) const fn bits(self) -> u32 {
                self as u32
            }
        }

        impl TryFrom<u32> for $name {
            type Error = u32;

            /// Looks up a GX constant and hands back unknown values.
            fn try_from(value: u32) -> Result<Self, u32> {
                Self::ALL.iter().copied().find(|v| v.bits() == value).ok_or(value)
            }
        }
    };
}

gx_enum! {
    /// Kind of projection matrix.
    Projection: u8 {
        #[doc(alias = "GX_PERSPECTIVE")]
        Perspective = 0,
        #[doc(alias = "GX_ORTHOGRAPHIC")]
        Orthographic = 1,
    }
}

gx_enum! {
    /// Whether primitives get clipped to the view volume.
    ClipMode: u8 {
        #[doc(alias = "GX_CLIP_ENABLE")]
        Enable = 0,
        #[doc(alias = "GX_CLIP_DISABLE")]
        Disable = 1,
    }
}

gx_enum! {
    /// A lighting channel, or a pair of them.
    ColorChannel: u8 {
        #[doc(alias = "GX_COLOR0")]
        Color0 = 0,
        #[doc(alias = "GX_COLOR1")]
        Color1 = 1,
        #[doc(alias = "GX_ALPHA0")]
        Alpha0 = 2,
        #[doc(alias = "GX_ALPHA1")]
        Alpha1 = 3,
        #[doc(alias = "GX_COLOR0A0")]
        Color0A0 = 4,
        #[doc(alias = "GX_COLOR1A1")]
        Color1A1 = 5,
    }
}

gx_enum! {
    /// Rasterized color that a TEV stage reads.
    RasColor: u8 {
        #[doc(alias = "GX_COLOR0")]
        Color0 = 0,
        #[doc(alias = "GX_COLOR1")]
        Color1 = 1,
        #[doc(alias = "GX_ALPHA0")]
        Alpha0 = 2,
        #[doc(alias = "GX_ALPHA1")]
        Alpha1 = 3,
        #[doc(alias = "GX_COLOR0A0")]
        Color0A0 = 4,
        #[doc(alias = "GX_COLOR1A1")]
        Color1A1 = 5,
        #[doc(alias = "GX_COLORZERO")]
        Zero = 6,
        #[doc(alias = "GX_ALPHA_BUMP")]
        AlphaBump = 7,
        #[doc(alias = "GX_ALPHA_BUMPN")]
        AlphaBumpN = 8,
        #[doc(alias = "GX_COLORNULL")]
        Null = 255,
    }
}

gx_enum! {
    /// Number of rows that a texture matrix uses.
    MtxType: u8 {
        #[doc(alias = "GX_MTX3x4")]
        Mtx3x4 = 0,
        #[doc(alias = "GX_MTX2x4")]
        Mtx2x4 = 1,
    }
}

gx_enum! {
    /// One of the eight vertex attribute tables.
    #[doc(alias = "GX_MAXVTXFMT")]
    VtxFmt: u8 {
        #[doc(alias = "GX_VTXFMT0")]
        Fmt0 = 0,
        #[doc(alias = "GX_VTXFMT1")]
        Fmt1 = 1,
        #[doc(alias = "GX_VTXFMT2")]
        Fmt2 = 2,
        #[doc(alias = "GX_VTXFMT3")]
        Fmt3 = 3,
        #[doc(alias = "GX_VTXFMT4")]
        Fmt4 = 4,
        #[doc(alias = "GX_VTXFMT5")]
        Fmt5 = 5,
        #[doc(alias = "GX_VTXFMT6")]
        Fmt6 = 6,
        #[doc(alias = "GX_VTXFMT7")]
        Fmt7 = 7,
    }
}

gx_enum! {
    /// How a vertex attribute arrives.
    AttrInput: u8 {
        #[doc(alias = "GX_NONE")]
        None = 0,
        #[doc(alias = "GX_DIRECT")]
        Direct = 1,
        #[doc(alias = "GX_INDEX8")]
        Index8 = 2,
        #[doc(alias = "GX_INDEX16")]
        Index16 = 3,
    }
}

gx_enum! {
    /// Number type of positions and texture coordinates.
    CompType: u8 {
        #[doc(alias = "GX_U8")]
        U8 = 0,
        #[doc(alias = "GX_S8")]
        S8 = 1,
        #[doc(alias = "GX_U16")]
        U16 = 2,
        #[doc(alias = "GX_S16")]
        S16 = 3,
        #[doc(alias = "GX_F32")]
        F32 = 4,
    }
}

gx_enum! {
    /// Number type of normals.
    NrmType: u8 {
        #[doc(alias = "GX_S8")]
        S8 = 1,
        #[doc(alias = "GX_S16")]
        S16 = 3,
        #[doc(alias = "GX_F32")]
        F32 = 4,
    }
}

gx_enum! {
    /// Format of vertex colors.
    ColorFmt: u8 {
        #[doc(alias = "GX_RGB565")]
        Rgb565 = 0,
        #[doc(alias = "GX_RGB8")]
        Rgb8 = 1,
        #[doc(alias = "GX_RGBX8")]
        Rgbx8 = 2,
        #[doc(alias = "GX_RGBA4")]
        Rgba4 = 3,
        #[doc(alias = "GX_RGBA6")]
        Rgba6 = 4,
        #[doc(alias = "GX_RGBA8")]
        Rgba8 = 5,
    }
}

gx_enum! {
    /// Components of a position.
    PosCount: u8 {
        #[doc(alias = "GX_POS_XY")]
        Xy = 0,
        #[doc(alias = "GX_POS_XYZ")]
        Xyz = 1,
    }
}

gx_enum! {
    /// Components of a normal.
    NrmCount: u8 {
        #[doc(alias = "GX_NRM_XYZ")]
        Xyz = 0,
        #[doc(alias = "GX_NRM_NBT")]
        Nbt = 1,
        #[doc(alias = "GX_NRM_NBT3")]
        Nbt3 = 2,
    }
}

gx_enum! {
    /// Components of a color.
    ClrCount: u8 {
        #[doc(alias = "GX_CLR_RGB")]
        Rgb = 0,
        #[doc(alias = "GX_CLR_RGBA")]
        Rgba = 1,
    }
}

gx_enum! {
    /// Components of a texture coordinate.
    TexCount: u8 {
        #[doc(alias = "GX_TEX_S")]
        S = 0,
        #[doc(alias = "GX_TEX_ST")]
        St = 1,
    }
}

gx_enum! {
    /// Data that vertices or matrix loads fetch by index.
    VtxArray: u8 {
        #[doc(alias = "GX_VA_POS")]
        Position = 9,
        #[doc(alias = "GX_VA_NRM")]
        Normal = 10,
        #[doc(alias = "GX_VA_CLR0")]
        Color0 = 11,
        #[doc(alias = "GX_VA_CLR1")]
        Color1 = 12,
        #[doc(alias = "GX_VA_TEX0")]
        Tex0 = 13,
        #[doc(alias = "GX_VA_TEX1")]
        Tex1 = 14,
        #[doc(alias = "GX_VA_TEX2")]
        Tex2 = 15,
        #[doc(alias = "GX_VA_TEX3")]
        Tex3 = 16,
        #[doc(alias = "GX_VA_TEX4")]
        Tex4 = 17,
        #[doc(alias = "GX_VA_TEX5")]
        Tex5 = 18,
        #[doc(alias = "GX_VA_TEX6")]
        Tex6 = 19,
        #[doc(alias = "GX_VA_TEX7")]
        Tex7 = 20,
        #[doc(alias = "GX_POSMTXARRAY")]
        PosMtx = 21,
        #[doc(alias = "GX_NRMMTXARRAY")]
        NrmMtx = 22,
        #[doc(alias = "GX_TEXMTXARRAY")]
        TexMtx = 23,
        #[doc(alias = "GX_LIGHTARRAY")]
        Light = 24,
    }
}

gx_enum! {
    /// Kind of primitive.
    Primitive: u8 {
        #[doc(alias = "GX_POINTS")]
        Points = 0xb8,
        #[doc(alias = "GX_LINES")]
        Lines = 0xa8,
        #[doc(alias = "GX_LINESTRIP")]
        LineStrip = 0xb0,
        #[doc(alias = "GX_TRIANGLES")]
        Triangles = 0x90,
        #[doc(alias = "GX_TRIANGLESTRIP")]
        TriangleStrip = 0x98,
        #[doc(alias = "GX_TRIANGLEFAN")]
        TriangleFan = 0xa0,
        #[doc(alias = "GX_QUADS")]
        Quads = 0x80,
    }
}

gx_enum! {
    /// Where a lighting channel takes a color from.
    ColorSrc: u8 {
        #[doc(alias = "GX_SRC_REG")]
        Register = 0,
        #[doc(alias = "GX_SRC_VTX")]
        Vertex = 1,
    }
}

gx_enum! {
    /// A light, as a bit in a [`LightMask`](crate::LightMask).
    #[doc(alias = "GX_MAXLIGHT")]
    Light: u8 {
        #[doc(alias = "GX_LIGHT0")]
        Light0 = 0x1,
        #[doc(alias = "GX_LIGHT1")]
        Light1 = 0x2,
        #[doc(alias = "GX_LIGHT2")]
        Light2 = 0x4,
        #[doc(alias = "GX_LIGHT3")]
        Light3 = 0x8,
        #[doc(alias = "GX_LIGHT4")]
        Light4 = 0x10,
        #[doc(alias = "GX_LIGHT5")]
        Light5 = 0x20,
        #[doc(alias = "GX_LIGHT6")]
        Light6 = 0x40,
        #[doc(alias = "GX_LIGHT7")]
        Light7 = 0x80,
    }
}

gx_enum! {
    /// Diffuse lighting function.
    DiffuseFn: u8 {
        #[doc(alias = "GX_DF_NONE")]
        None = 0,
        #[doc(alias = "GX_DF_SIGNED")]
        Signed = 1,
        #[doc(alias = "GX_DF_CLAMP")]
        Clamp = 2,
    }
}

gx_enum! {
    /// Attenuation function.
    AttnFn: u8 {
        #[doc(alias = "GX_AF_SPEC")]
        Specular = 0,
        #[doc(alias = "GX_AF_SPOT")]
        Spot = 1,
        #[doc(alias = "GX_AF_NONE")]
        None = 2,
    }
}

gx_enum! {
    /// A slot for a position matrix and its normal matrix.
    PosMtx: u8 {
        #[doc(alias = "GX_PNMTX0")]
        Mtx0 = 0,
        #[doc(alias = "GX_PNMTX1")]
        Mtx1 = 3,
        #[doc(alias = "GX_PNMTX2")]
        Mtx2 = 6,
        #[doc(alias = "GX_PNMTX3")]
        Mtx3 = 9,
        #[doc(alias = "GX_PNMTX4")]
        Mtx4 = 12,
        #[doc(alias = "GX_PNMTX5")]
        Mtx5 = 15,
        #[doc(alias = "GX_PNMTX6")]
        Mtx6 = 18,
        #[doc(alias = "GX_PNMTX7")]
        Mtx7 = 21,
        #[doc(alias = "GX_PNMTX8")]
        Mtx8 = 24,
        #[doc(alias = "GX_PNMTX9")]
        Mtx9 = 27,
    }
}

gx_enum! {
    /// A slot for a texture matrix.
    TexMtx: u8 {
        #[doc(alias = "GX_TEXMTX0")]
        Mtx0 = 30,
        #[doc(alias = "GX_TEXMTX1")]
        Mtx1 = 33,
        #[doc(alias = "GX_TEXMTX2")]
        Mtx2 = 36,
        #[doc(alias = "GX_TEXMTX3")]
        Mtx3 = 39,
        #[doc(alias = "GX_TEXMTX4")]
        Mtx4 = 42,
        #[doc(alias = "GX_TEXMTX5")]
        Mtx5 = 45,
        #[doc(alias = "GX_TEXMTX6")]
        Mtx6 = 48,
        #[doc(alias = "GX_TEXMTX7")]
        Mtx7 = 51,
        #[doc(alias = "GX_TEXMTX8")]
        Mtx8 = 54,
        #[doc(alias = "GX_TEXMTX9")]
        Mtx9 = 57,
        #[doc(alias = "GX_IDENTITY")]
        Identity = 60,
    }
}

gx_enum! {
    /// A slot for a post-transform texture matrix.
    PostMtx: u8 {
        #[doc(alias = "GX_DTTMTX0")]
        Mtx0 = 64,
        #[doc(alias = "GX_DTTMTX1")]
        Mtx1 = 67,
        #[doc(alias = "GX_DTTMTX2")]
        Mtx2 = 70,
        #[doc(alias = "GX_DTTMTX3")]
        Mtx3 = 73,
        #[doc(alias = "GX_DTTMTX4")]
        Mtx4 = 76,
        #[doc(alias = "GX_DTTMTX5")]
        Mtx5 = 79,
        #[doc(alias = "GX_DTTMTX6")]
        Mtx6 = 82,
        #[doc(alias = "GX_DTTMTX7")]
        Mtx7 = 85,
        #[doc(alias = "GX_DTTMTX8")]
        Mtx8 = 88,
        #[doc(alias = "GX_DTTMTX9")]
        Mtx9 = 91,
        #[doc(alias = "GX_DTTMTX10")]
        Mtx10 = 94,
        #[doc(alias = "GX_DTTMTX11")]
        Mtx11 = 97,
        #[doc(alias = "GX_DTTMTX12")]
        Mtx12 = 100,
        #[doc(alias = "GX_DTTMTX13")]
        Mtx13 = 103,
        #[doc(alias = "GX_DTTMTX14")]
        Mtx14 = 106,
        #[doc(alias = "GX_DTTMTX15")]
        Mtx15 = 109,
        #[doc(alias = "GX_DTTMTX16")]
        Mtx16 = 112,
        #[doc(alias = "GX_DTTMTX17")]
        Mtx17 = 115,
        #[doc(alias = "GX_DTTMTX18")]
        Mtx18 = 118,
        #[doc(alias = "GX_DTTMTX19")]
        Mtx19 = 121,
        #[doc(alias = "GX_DTTIDENTITY")]
        Identity = 125,
    }
}

gx_enum! {
    /// A generated texture coordinate.
    #[doc(alias = "GX_MAXCOORD")]
    TexCoordId: u8 {
        #[doc(alias = "GX_TEXCOORD0")]
        Coord0 = 0,
        #[doc(alias = "GX_TEXCOORD1")]
        Coord1 = 1,
        #[doc(alias = "GX_TEXCOORD2")]
        Coord2 = 2,
        #[doc(alias = "GX_TEXCOORD3")]
        Coord3 = 3,
        #[doc(alias = "GX_TEXCOORD4")]
        Coord4 = 4,
        #[doc(alias = "GX_TEXCOORD5")]
        Coord5 = 5,
        #[doc(alias = "GX_TEXCOORD6")]
        Coord6 = 6,
        #[doc(alias = "GX_TEXCOORD7")]
        Coord7 = 7,
    }
}

gx_enum! {
    /// Format of a texture.
    TexFormat: u8 {
        #[doc(alias = "GX_TF_I4")]
        I4 = 0x0,
        #[doc(alias = "GX_TF_I8")]
        I8 = 0x1,
        #[doc(alias = "GX_TF_IA4")]
        Ia4 = 0x2,
        #[doc(alias = "GX_TF_IA8")]
        Ia8 = 0x3,
        #[doc(alias = "GX_TF_RGB565")]
        Rgb565 = 0x4,
        #[doc(alias = "GX_TF_RGB5A3")]
        Rgb5a3 = 0x5,
        #[doc(alias = "GX_TF_RGBA8")]
        Rgba8 = 0x6,
        #[doc(alias = "GX_TF_CI4")]
        Ci4 = 0x8,
        #[doc(alias = "GX_TF_CI8")]
        Ci8 = 0x9,
        #[doc(alias = "GX_TF_CI14")]
        Ci14 = 0xa,
        #[doc(alias = "GX_TF_CMPR")]
        Cmpr = 0xe,
        #[doc(alias = "GX_TF_Z8")]
        Z8 = 0x11,
        #[doc(alias = "GX_TF_Z16")]
        Z16 = 0x13,
        #[doc(alias = "GX_TF_Z24X8")]
        Z24x8 = 0x16,
    }
}

gx_enum! {
    /// Format of a texture that a framebuffer copy writes.
    CopyFormat: u8 {
        #[doc(alias = "GX_TF_I4")]
        I4 = 0x0,
        #[doc(alias = "GX_TF_I8")]
        I8 = 0x1,
        #[doc(alias = "GX_TF_IA4")]
        Ia4 = 0x2,
        #[doc(alias = "GX_TF_IA8")]
        Ia8 = 0x3,
        #[doc(alias = "GX_TF_RGB565")]
        Rgb565 = 0x4,
        #[doc(alias = "GX_TF_RGB5A3")]
        Rgb5a3 = 0x5,
        #[doc(alias = "GX_TF_RGBA8")]
        Rgba8 = 0x6,
        #[doc(alias = "GX_TF_Z8")]
        Z8 = 0x11,
        #[doc(alias = "GX_TF_Z16")]
        Z16 = 0x13,
        #[doc(alias = "GX_TF_Z24X8")]
        Z24x8 = 0x16,
        #[doc(alias = "GX_CTF_R4")]
        R4 = 0x20,
        #[doc(alias = "GX_CTF_RA4")]
        Ra4 = 0x22,
        #[doc(alias = "GX_CTF_RA8")]
        Ra8 = 0x23,
        #[doc(alias = "GX_CTF_YUVA8")]
        Yuva8 = 0x26,
        #[doc(alias = "GX_CTF_A8", alias = "GX_TF_A8")]
        A8 = 0x27,
        #[doc(alias = "GX_CTF_R8")]
        R8 = 0x28,
        #[doc(alias = "GX_CTF_G8")]
        G8 = 0x29,
        #[doc(alias = "GX_CTF_B8")]
        B8 = 0x2a,
        #[doc(alias = "GX_CTF_RG8")]
        Rg8 = 0x2b,
        #[doc(alias = "GX_CTF_GB8")]
        Gb8 = 0x2c,
        #[doc(alias = "GX_CTF_Z4")]
        Z4 = 0x30,
        #[doc(alias = "GX_CTF_Z8M")]
        Z8m = 0x39,
        #[doc(alias = "GX_CTF_Z8L")]
        Z8l = 0x3a,
        #[doc(alias = "GX_CTF_Z16L")]
        Z16l = 0x3c,
    }
}

gx_enum! {
    /// Color format of a palette.
    TlutFormat: u8 {
        #[doc(alias = "GX_TL_IA8")]
        Ia8 = 0,
        #[doc(alias = "GX_TL_RGB565")]
        Rgb565 = 1,
        #[doc(alias = "GX_TL_RGB5A3")]
        Rgb5a3 = 2,
    }
}

gx_enum! {
    /// Size of a palette region, in entries.
    TlutSize: u16 {
        #[doc(alias = "GX_TLUT_16")]
        Entries16 = 1,
        #[doc(alias = "GX_TLUT_32")]
        Entries32 = 2,
        #[doc(alias = "GX_TLUT_64")]
        Entries64 = 4,
        #[doc(alias = "GX_TLUT_128")]
        Entries128 = 8,
        #[doc(alias = "GX_TLUT_256")]
        Entries256 = 16,
        #[doc(alias = "GX_TLUT_512")]
        Entries512 = 32,
        #[doc(alias = "GX_TLUT_1K")]
        Entries1K = 64,
        #[doc(alias = "GX_TLUT_2K")]
        Entries2K = 128,
        #[doc(alias = "GX_TLUT_4K")]
        Entries4K = 256,
        #[doc(alias = "GX_TLUT_8K")]
        Entries8K = 512,
        #[doc(alias = "GX_TLUT_16K")]
        Entries16K = 1024,
    }
}

gx_enum! {
    /// How a Z texture changes the depth.
    #[doc(alias = "GX_MAX_ZTEXOP")]
    ZTexOp: u8 {
        #[doc(alias = "GX_ZT_DISABLE")]
        Disable = 0,
        #[doc(alias = "GX_ZT_ADD")]
        Add = 1,
        #[doc(alias = "GX_ZT_REPLACE")]
        Replace = 2,
    }
}

gx_enum! {
    /// How a texture coordinate is generated.
    TexGenType: u8 {
        #[doc(alias = "GX_TG_MTX3x4")]
        Mtx3x4 = 0,
        #[doc(alias = "GX_TG_MTX2x4")]
        Mtx2x4 = 1,
        #[doc(alias = "GX_TG_BUMP0")]
        Bump0 = 2,
        #[doc(alias = "GX_TG_BUMP1")]
        Bump1 = 3,
        #[doc(alias = "GX_TG_BUMP2")]
        Bump2 = 4,
        #[doc(alias = "GX_TG_BUMP3")]
        Bump3 = 5,
        #[doc(alias = "GX_TG_BUMP4")]
        Bump4 = 6,
        #[doc(alias = "GX_TG_BUMP5")]
        Bump5 = 7,
        #[doc(alias = "GX_TG_BUMP6")]
        Bump6 = 8,
        #[doc(alias = "GX_TG_BUMP7")]
        Bump7 = 9,
        #[doc(alias = "GX_TG_SRTG")]
        Srtg = 10,
    }
}

gx_enum! {
    /// Input of texture coordinate generation.
    TexGenSrc: u8 {
        #[doc(alias = "GX_TG_POS")]
        Position = 0,
        #[doc(alias = "GX_TG_NRM")]
        Normal = 1,
        #[doc(alias = "GX_TG_BINRM")]
        Binormal = 2,
        #[doc(alias = "GX_TG_TANGENT")]
        Tangent = 3,
        #[doc(alias = "GX_TG_TEX0")]
        Tex0 = 4,
        #[doc(alias = "GX_TG_TEX1")]
        Tex1 = 5,
        #[doc(alias = "GX_TG_TEX2")]
        Tex2 = 6,
        #[doc(alias = "GX_TG_TEX3")]
        Tex3 = 7,
        #[doc(alias = "GX_TG_TEX4")]
        Tex4 = 8,
        #[doc(alias = "GX_TG_TEX5")]
        Tex5 = 9,
        #[doc(alias = "GX_TG_TEX6")]
        Tex6 = 10,
        #[doc(alias = "GX_TG_TEX7")]
        Tex7 = 11,
        #[doc(alias = "GX_TG_TEXCOORD0")]
        TexCoord0 = 12,
        #[doc(alias = "GX_TG_TEXCOORD1")]
        TexCoord1 = 13,
        #[doc(alias = "GX_TG_TEXCOORD2")]
        TexCoord2 = 14,
        #[doc(alias = "GX_TG_TEXCOORD3")]
        TexCoord3 = 15,
        #[doc(alias = "GX_TG_TEXCOORD4")]
        TexCoord4 = 16,
        #[doc(alias = "GX_TG_TEXCOORD5")]
        TexCoord5 = 17,
        #[doc(alias = "GX_TG_TEXCOORD6")]
        TexCoord6 = 18,
        #[doc(alias = "GX_TG_COLOR0")]
        Color0 = 19,
        #[doc(alias = "GX_TG_COLOR1")]
        Color1 = 20,
    }
}

gx_enum! {
    /// Comparison function.
    Compare: u8 {
        #[doc(alias = "GX_NEVER")]
        Never = 0,
        #[doc(alias = "GX_LESS")]
        Less = 1,
        #[doc(alias = "GX_EQUAL")]
        Equal = 2,
        #[doc(alias = "GX_LEQUAL")]
        LessEqual = 3,
        #[doc(alias = "GX_GREATER")]
        Greater = 4,
        #[doc(alias = "GX_NEQUAL")]
        NotEqual = 5,
        #[doc(alias = "GX_GEQUAL")]
        GreaterEqual = 6,
        #[doc(alias = "GX_ALWAYS")]
        Always = 7,
    }
}

gx_enum! {
    /// Texture wrap mode.
    #[doc(alias = "GX_MAXTEXWRAPMODE")]
    WrapMode: u8 {
        #[doc(alias = "GX_CLAMP")]
        Clamp = 0,
        #[doc(alias = "GX_REPEAT")]
        Repeat = 1,
        #[doc(alias = "GX_MIRROR")]
        Mirror = 2,
    }
}

gx_enum! {
    /// How a pixel combines with the framebuffer.
    #[doc(alias = "GX_MAX_BLENDMODE")]
    BlendMode: u8 {
        #[doc(alias = "GX_BM_NONE")]
        None = 0,
        #[doc(alias = "GX_BM_BLEND")]
        Blend = 1,
        #[doc(alias = "GX_BM_LOGIC")]
        Logic = 2,
        #[doc(alias = "GX_BM_SUBTRACT")]
        Subtract = 3,
    }
}

gx_enum! {
    /// Blend factor for the new pixel.
    SrcFactor: u8 {
        #[doc(alias = "GX_BL_ZERO")]
        Zero = 0,
        #[doc(alias = "GX_BL_ONE")]
        One = 1,
        #[doc(alias = "GX_BL_DSTCLR")]
        DstColor = 2,
        #[doc(alias = "GX_BL_INVDSTCLR")]
        InvDstColor = 3,
        #[doc(alias = "GX_BL_SRCALPHA")]
        SrcAlpha = 4,
        #[doc(alias = "GX_BL_INVSRCALPHA")]
        InvSrcAlpha = 5,
        #[doc(alias = "GX_BL_DSTALPHA")]
        DstAlpha = 6,
        #[doc(alias = "GX_BL_INVDSTALPHA")]
        InvDstAlpha = 7,
    }
}

gx_enum! {
    /// Blend factor for the pixel in the framebuffer.
    DstFactor: u8 {
        #[doc(alias = "GX_BL_ZERO")]
        Zero = 0,
        #[doc(alias = "GX_BL_ONE")]
        One = 1,
        #[doc(alias = "GX_BL_SRCCLR")]
        SrcColor = 2,
        #[doc(alias = "GX_BL_INVSRCCLR")]
        InvSrcColor = 3,
        #[doc(alias = "GX_BL_SRCALPHA")]
        SrcAlpha = 4,
        #[doc(alias = "GX_BL_INVSRCALPHA")]
        InvSrcAlpha = 5,
        #[doc(alias = "GX_BL_DSTALPHA")]
        DstAlpha = 6,
        #[doc(alias = "GX_BL_INVDSTALPHA")]
        InvDstAlpha = 7,
    }
}

gx_enum! {
    /// Logic operation between the new pixel and the framebuffer.
    LogicOp: u8 {
        #[doc(alias = "GX_LO_CLEAR")]
        Clear = 0,
        #[doc(alias = "GX_LO_AND")]
        And = 1,
        #[doc(alias = "GX_LO_REVAND")]
        RevAnd = 2,
        #[doc(alias = "GX_LO_COPY")]
        Copy = 3,
        #[doc(alias = "GX_LO_INVAND")]
        InvAnd = 4,
        #[doc(alias = "GX_LO_NOOP")]
        NoOp = 5,
        #[doc(alias = "GX_LO_XOR")]
        Xor = 6,
        #[doc(alias = "GX_LO_OR")]
        Or = 7,
        #[doc(alias = "GX_LO_NOR")]
        Nor = 8,
        #[doc(alias = "GX_LO_EQUIV")]
        Equiv = 9,
        #[doc(alias = "GX_LO_INV")]
        Inv = 10,
        #[doc(alias = "GX_LO_REVOR")]
        RevOr = 11,
        #[doc(alias = "GX_LO_INVCOPY")]
        InvCopy = 12,
        #[doc(alias = "GX_LO_INVOR")]
        InvOr = 13,
        #[doc(alias = "GX_LO_NAND")]
        Nand = 14,
        #[doc(alias = "GX_LO_SET")]
        Set = 15,
    }
}

gx_enum! {
    /// Texture coordinate offset for lines and points.
    #[doc(alias = "GX_MAX_TEXOFFSET")]
    TexOffset: u8 {
        #[doc(alias = "GX_TO_ZERO")]
        Zero = 0,
        #[doc(alias = "GX_TO_SIXTEENTH")]
        Sixteenth = 1,
        #[doc(alias = "GX_TO_EIGHTH")]
        Eighth = 2,
        #[doc(alias = "GX_TO_FOURTH")]
        Fourth = 3,
        #[doc(alias = "GX_TO_HALF")]
        Half = 4,
        #[doc(alias = "GX_TO_ONE")]
        One = 5,
    }
}

gx_enum! {
    /// Preset for a TEV stage.
    TevMode: u8 {
        #[doc(alias = "GX_MODULATE")]
        Modulate = 0,
        #[doc(alias = "GX_DECAL")]
        Decal = 1,
        #[doc(alias = "GX_BLEND")]
        Blend = 2,
        #[doc(alias = "GX_REPLACE")]
        Replace = 3,
        #[doc(alias = "GX_PASSCLR")]
        PassColor = 4,
    }
}

gx_enum! {
    /// Color input of a TEV stage.
    TevColorArg: u8 {
        #[doc(alias = "GX_CC_CPREV")]
        PrevColor = 0,
        #[doc(alias = "GX_CC_APREV")]
        PrevAlpha = 1,
        #[doc(alias = "GX_CC_C0")]
        Color0 = 2,
        #[doc(alias = "GX_CC_A0")]
        Alpha0 = 3,
        #[doc(alias = "GX_CC_C1")]
        Color1 = 4,
        #[doc(alias = "GX_CC_A1")]
        Alpha1 = 5,
        #[doc(alias = "GX_CC_C2")]
        Color2 = 6,
        #[doc(alias = "GX_CC_A2")]
        Alpha2 = 7,
        #[doc(alias = "GX_CC_TEXC")]
        TexColor = 8,
        #[doc(alias = "GX_CC_TEXA")]
        TexAlpha = 9,
        #[doc(alias = "GX_CC_RASC")]
        RasColor = 10,
        #[doc(alias = "GX_CC_RASA")]
        RasAlpha = 11,
        #[doc(alias = "GX_CC_ONE")]
        One = 12,
        #[doc(alias = "GX_CC_HALF")]
        Half = 13,
        #[doc(alias = "GX_CC_KONST")]
        Konst = 14,
        #[doc(alias = "GX_CC_ZERO")]
        Zero = 15,
    }
}

gx_enum! {
    /// Alpha input of a TEV stage.
    TevAlphaArg: u8 {
        #[doc(alias = "GX_CA_APREV")]
        PrevAlpha = 0,
        #[doc(alias = "GX_CA_A0")]
        Alpha0 = 1,
        #[doc(alias = "GX_CA_A1")]
        Alpha1 = 2,
        #[doc(alias = "GX_CA_A2")]
        Alpha2 = 3,
        #[doc(alias = "GX_CA_TEXA")]
        TexAlpha = 4,
        #[doc(alias = "GX_CA_RASA")]
        RasAlpha = 5,
        #[doc(alias = "GX_CA_KONST")]
        Konst = 6,
        #[doc(alias = "GX_CA_ZERO")]
        Zero = 7,
    }
}

gx_enum! {
    /// A texture environment stage.
    #[doc(alias = "GX_MAX_TEVSTAGE")]
    TevStage: u8 {
        #[doc(alias = "GX_TEVSTAGE0")]
        Stage0 = 0,
        #[doc(alias = "GX_TEVSTAGE1")]
        Stage1 = 1,
        #[doc(alias = "GX_TEVSTAGE2")]
        Stage2 = 2,
        #[doc(alias = "GX_TEVSTAGE3")]
        Stage3 = 3,
        #[doc(alias = "GX_TEVSTAGE4")]
        Stage4 = 4,
        #[doc(alias = "GX_TEVSTAGE5")]
        Stage5 = 5,
        #[doc(alias = "GX_TEVSTAGE6")]
        Stage6 = 6,
        #[doc(alias = "GX_TEVSTAGE7")]
        Stage7 = 7,
        #[doc(alias = "GX_TEVSTAGE8")]
        Stage8 = 8,
        #[doc(alias = "GX_TEVSTAGE9")]
        Stage9 = 9,
        #[doc(alias = "GX_TEVSTAGE10")]
        Stage10 = 10,
        #[doc(alias = "GX_TEVSTAGE11")]
        Stage11 = 11,
        #[doc(alias = "GX_TEVSTAGE12")]
        Stage12 = 12,
        #[doc(alias = "GX_TEVSTAGE13")]
        Stage13 = 13,
        #[doc(alias = "GX_TEVSTAGE14")]
        Stage14 = 14,
        #[doc(alias = "GX_TEVSTAGE15")]
        Stage15 = 15,
    }
}

gx_enum! {
    /// Operation of a TEV stage. The comparisons ignore bias and scale.
    TevOp: u8 {
        #[doc(alias = "GX_TEV_ADD")]
        Add = 0,
        #[doc(alias = "GX_TEV_SUB")]
        Sub = 1,
        #[doc(alias = "GX_TEV_COMP_R8_GT")]
        CompR8Gt = 8,
        #[doc(alias = "GX_TEV_COMP_R8_EQ")]
        CompR8Eq = 9,
        #[doc(alias = "GX_TEV_COMP_GR16_GT")]
        CompGr16Gt = 10,
        #[doc(alias = "GX_TEV_COMP_GR16_EQ")]
        CompGr16Eq = 11,
        #[doc(alias = "GX_TEV_COMP_BGR24_GT")]
        CompBgr24Gt = 12,
        #[doc(alias = "GX_TEV_COMP_BGR24_EQ")]
        CompBgr24Eq = 13,
        #[doc(alias = "GX_TEV_COMP_RGB8_GT", alias = "GX_TEV_COMP_A8_GT")]
        CompRgb8Gt = 14,
        #[doc(alias = "GX_TEV_COMP_RGB8_EQ", alias = "GX_TEV_COMP_A8_EQ")]
        CompRgb8Eq = 15,
    }
}

gx_enum! {
    /// Bias of a TEV stage.
    #[doc(alias = "GX_MAX_TEVBIAS")]
    TevBias: u8 {
        #[doc(alias = "GX_TB_ZERO")]
        Zero = 0,
        #[doc(alias = "GX_TB_ADDHALF")]
        AddHalf = 1,
        #[doc(alias = "GX_TB_SUBHALF")]
        SubHalf = 2,
    }
}

gx_enum! {
    /// Clamp mode of a TEV stage. Only early hardware has it.
    #[doc(alias = "GX_MAX_TEVCLAMPMODE")]
    TevClampMode: u8 {
        #[doc(alias = "GX_TC_LINEAR")]
        Linear = 0,
        #[doc(alias = "GX_TC_GE")]
        GreaterEqual = 1,
        #[doc(alias = "GX_TC_EQ")]
        Equal = 2,
        #[doc(alias = "GX_TC_LE")]
        LessEqual = 3,
    }
}

gx_enum! {
    /// Scale of a TEV stage.
    #[doc(alias = "GX_MAX_TEVSCALE")]
    TevScale: u8 {
        #[doc(alias = "GX_CS_SCALE_1")]
        Scale1 = 0,
        #[doc(alias = "GX_CS_SCALE_2")]
        Scale2 = 1,
        #[doc(alias = "GX_CS_SCALE_4")]
        Scale4 = 2,
        #[doc(alias = "GX_CS_DIVIDE_2")]
        Divide2 = 3,
    }
}

gx_enum! {
    /// Output register of a TEV stage.
    #[doc(alias = "GX_MAX_TEVREG")]
    TevReg: u8 {
        #[doc(alias = "GX_TEVPREV")]
        Prev = 0,
        #[doc(alias = "GX_TEVREG0")]
        Reg0 = 1,
        #[doc(alias = "GX_TEVREG1")]
        Reg1 = 2,
        #[doc(alias = "GX_TEVREG2")]
        Reg2 = 3,
    }
}

gx_enum! {
    /// Which side of a primitive is dropped.
    CullMode: u8 {
        #[doc(alias = "GX_CULL_NONE")]
        None = 0,
        #[doc(alias = "GX_CULL_FRONT")]
        Front = 1,
        #[doc(alias = "GX_CULL_BACK")]
        Back = 2,
        #[doc(alias = "GX_CULL_ALL")]
        All = 3,
    }
}

gx_enum! {
    /// A texture map slot.
    #[doc(alias = "GX_MAX_TEXMAP")]
    TexMapId: u8 {
        #[doc(alias = "GX_TEXMAP0")]
        Map0 = 0,
        #[doc(alias = "GX_TEXMAP1")]
        Map1 = 1,
        #[doc(alias = "GX_TEXMAP2")]
        Map2 = 2,
        #[doc(alias = "GX_TEXMAP3")]
        Map3 = 3,
        #[doc(alias = "GX_TEXMAP4")]
        Map4 = 4,
        #[doc(alias = "GX_TEXMAP5")]
        Map5 = 5,
        #[doc(alias = "GX_TEXMAP6")]
        Map6 = 6,
        #[doc(alias = "GX_TEXMAP7")]
        Map7 = 7,
    }
}

gx_enum! {
    /// How the two alpha comparisons combine.
    #[doc(alias = "GX_MAX_ALPHAOP")]
    AlphaOp: u8 {
        #[doc(alias = "GX_AOP_AND")]
        And = 0,
        #[doc(alias = "GX_AOP_OR")]
        Or = 1,
        #[doc(alias = "GX_AOP_XOR")]
        Xor = 2,
        #[doc(alias = "GX_AOP_XNOR")]
        Xnor = 3,
    }
}

gx_enum! {
    /// A constant color register.
    #[doc(alias = "GX_KCOLOR_MAX")]
    KColor: u8 {
        #[doc(alias = "GX_KCOLOR0")]
        K0 = 0,
        #[doc(alias = "GX_KCOLOR1")]
        K1 = 1,
        #[doc(alias = "GX_KCOLOR2")]
        K2 = 2,
        #[doc(alias = "GX_KCOLOR3")]
        K3 = 3,
    }
}

gx_enum! {
    /// Constant color input of a TEV stage.
    KColorSel: u8 {
        #[doc(alias = "GX_TEV_KCSEL_1")]
        One = 0x0,
        #[doc(alias = "GX_TEV_KCSEL_7_8")]
        SevenEighths = 0x1,
        #[doc(alias = "GX_TEV_KCSEL_3_4")]
        ThreeFourths = 0x2,
        #[doc(alias = "GX_TEV_KCSEL_5_8")]
        FiveEighths = 0x3,
        #[doc(alias = "GX_TEV_KCSEL_1_2")]
        Half = 0x4,
        #[doc(alias = "GX_TEV_KCSEL_3_8")]
        ThreeEighths = 0x5,
        #[doc(alias = "GX_TEV_KCSEL_1_4")]
        Fourth = 0x6,
        #[doc(alias = "GX_TEV_KCSEL_1_8")]
        Eighth = 0x7,
        #[doc(alias = "GX_TEV_KCSEL_K0")]
        K0 = 0xc,
        #[doc(alias = "GX_TEV_KCSEL_K1")]
        K1 = 0xd,
        #[doc(alias = "GX_TEV_KCSEL_K2")]
        K2 = 0xe,
        #[doc(alias = "GX_TEV_KCSEL_K3")]
        K3 = 0xf,
        #[doc(alias = "GX_TEV_KCSEL_K0_R")]
        K0R = 0x10,
        #[doc(alias = "GX_TEV_KCSEL_K1_R")]
        K1R = 0x11,
        #[doc(alias = "GX_TEV_KCSEL_K2_R")]
        K2R = 0x12,
        #[doc(alias = "GX_TEV_KCSEL_K3_R")]
        K3R = 0x13,
        #[doc(alias = "GX_TEV_KCSEL_K0_G")]
        K0G = 0x14,
        #[doc(alias = "GX_TEV_KCSEL_K1_G")]
        K1G = 0x15,
        #[doc(alias = "GX_TEV_KCSEL_K2_G")]
        K2G = 0x16,
        #[doc(alias = "GX_TEV_KCSEL_K3_G")]
        K3G = 0x17,
        #[doc(alias = "GX_TEV_KCSEL_K0_B")]
        K0B = 0x18,
        #[doc(alias = "GX_TEV_KCSEL_K1_B")]
        K1B = 0x19,
        #[doc(alias = "GX_TEV_KCSEL_K2_B")]
        K2B = 0x1a,
        #[doc(alias = "GX_TEV_KCSEL_K3_B")]
        K3B = 0x1b,
        #[doc(alias = "GX_TEV_KCSEL_K0_A")]
        K0A = 0x1c,
        #[doc(alias = "GX_TEV_KCSEL_K1_A")]
        K1A = 0x1d,
        #[doc(alias = "GX_TEV_KCSEL_K2_A")]
        K2A = 0x1e,
        #[doc(alias = "GX_TEV_KCSEL_K3_A")]
        K3A = 0x1f,
    }
}

gx_enum! {
    /// Constant alpha input of a TEV stage.
    KAlphaSel: u8 {
        #[doc(alias = "GX_TEV_KASEL_1")]
        One = 0x0,
        #[doc(alias = "GX_TEV_KASEL_7_8")]
        SevenEighths = 0x1,
        #[doc(alias = "GX_TEV_KASEL_3_4")]
        ThreeFourths = 0x2,
        #[doc(alias = "GX_TEV_KASEL_5_8")]
        FiveEighths = 0x3,
        #[doc(alias = "GX_TEV_KASEL_1_2")]
        Half = 0x4,
        #[doc(alias = "GX_TEV_KASEL_3_8")]
        ThreeEighths = 0x5,
        #[doc(alias = "GX_TEV_KASEL_1_4")]
        Fourth = 0x6,
        #[doc(alias = "GX_TEV_KASEL_1_8")]
        Eighth = 0x7,
        #[doc(alias = "GX_TEV_KASEL_K0_R")]
        K0R = 0x10,
        #[doc(alias = "GX_TEV_KASEL_K1_R")]
        K1R = 0x11,
        #[doc(alias = "GX_TEV_KASEL_K2_R")]
        K2R = 0x12,
        #[doc(alias = "GX_TEV_KASEL_K3_R")]
        K3R = 0x13,
        #[doc(alias = "GX_TEV_KASEL_K0_G")]
        K0G = 0x14,
        #[doc(alias = "GX_TEV_KASEL_K1_G")]
        K1G = 0x15,
        #[doc(alias = "GX_TEV_KASEL_K2_G")]
        K2G = 0x16,
        #[doc(alias = "GX_TEV_KASEL_K3_G")]
        K3G = 0x17,
        #[doc(alias = "GX_TEV_KASEL_K0_B")]
        K0B = 0x18,
        #[doc(alias = "GX_TEV_KASEL_K1_B")]
        K1B = 0x19,
        #[doc(alias = "GX_TEV_KASEL_K2_B")]
        K2B = 0x1a,
        #[doc(alias = "GX_TEV_KASEL_K3_B")]
        K3B = 0x1b,
        #[doc(alias = "GX_TEV_KASEL_K0_A")]
        K0A = 0x1c,
        #[doc(alias = "GX_TEV_KASEL_K1_A")]
        K1A = 0x1d,
        #[doc(alias = "GX_TEV_KASEL_K2_A")]
        K2A = 0x1e,
        #[doc(alias = "GX_TEV_KASEL_K3_A")]
        K3A = 0x1f,
    }
}

gx_enum! {
    /// A swap table entry.
    #[doc(alias = "GX_MAX_TEVSWAP")]
    TevSwap: u8 {
        #[doc(alias = "GX_TEV_SWAP0")]
        Swap0 = 0,
        #[doc(alias = "GX_TEV_SWAP1")]
        Swap1 = 1,
        #[doc(alias = "GX_TEV_SWAP2")]
        Swap2 = 2,
        #[doc(alias = "GX_TEV_SWAP3")]
        Swap3 = 3,
    }
}

gx_enum! {
    /// A color channel.
    Channel: u8 {
        #[doc(alias = "GX_CH_RED")]
        Red = 0,
        #[doc(alias = "GX_CH_GREEN")]
        Green = 1,
        #[doc(alias = "GX_CH_BLUE")]
        Blue = 2,
        #[doc(alias = "GX_CH_ALPHA")]
        Alpha = 3,
    }
}

gx_enum! {
    /// An indirect texture stage.
    #[doc(alias = "GX_MAX_INDTEXSTAGE")]
    IndTexStage: u8 {
        #[doc(alias = "GX_INDTEXSTAGE0")]
        Stage0 = 0,
        #[doc(alias = "GX_INDTEXSTAGE1")]
        Stage1 = 1,
        #[doc(alias = "GX_INDTEXSTAGE2")]
        Stage2 = 2,
        #[doc(alias = "GX_INDTEXSTAGE3")]
        Stage3 = 3,
    }
}

gx_enum! {
    /// Bits per component of an indirect offset.
    #[doc(alias = "GX_MAX_ITFORMAT")]
    IndTexFormat: u8 {
        #[doc(alias = "GX_ITF_8")]
        Bits8 = 0,
        #[doc(alias = "GX_ITF_5")]
        Bits5 = 1,
        #[doc(alias = "GX_ITF_4")]
        Bits4 = 2,
        #[doc(alias = "GX_ITF_3")]
        Bits3 = 3,
    }
}

gx_enum! {
    /// Components of an indirect offset that get a bias.
    #[doc(alias = "GX_MAX_ITBIAS")]
    IndTexBias: u8 {
        #[doc(alias = "GX_ITB_NONE")]
        None = 0,
        #[doc(alias = "GX_ITB_S")]
        S = 1,
        #[doc(alias = "GX_ITB_T")]
        T = 2,
        #[doc(alias = "GX_ITB_ST")]
        St = 3,
        #[doc(alias = "GX_ITB_U")]
        U = 4,
        #[doc(alias = "GX_ITB_SU")]
        Su = 5,
        #[doc(alias = "GX_ITB_TU")]
        Tu = 6,
        #[doc(alias = "GX_ITB_STU")]
        Stu = 7,
    }
}

gx_enum! {
    /// Matrix that an indirect offset goes through.
    IndTexMtx: u8 {
        #[doc(alias = "GX_ITM_OFF")]
        Off = 0,
        #[doc(alias = "GX_ITM_0")]
        Mtx0 = 1,
        #[doc(alias = "GX_ITM_1")]
        Mtx1 = 2,
        #[doc(alias = "GX_ITM_2")]
        Mtx2 = 3,
        #[doc(alias = "GX_ITM_S0")]
        S0 = 5,
        #[doc(alias = "GX_ITM_S1")]
        S1 = 6,
        #[doc(alias = "GX_ITM_S2")]
        S2 = 7,
        #[doc(alias = "GX_ITM_T0")]
        T0 = 9,
        #[doc(alias = "GX_ITM_T1")]
        T1 = 10,
        #[doc(alias = "GX_ITM_T2")]
        T2 = 11,
    }
}

gx_enum! {
    /// Wrap of the regular coordinate before the offset is added.
    #[doc(alias = "GX_MAX_ITWRAP")]
    IndTexWrap: u8 {
        #[doc(alias = "GX_ITW_OFF")]
        Off = 0,
        #[doc(alias = "GX_ITW_256")]
        Wrap256 = 1,
        #[doc(alias = "GX_ITW_128")]
        Wrap128 = 2,
        #[doc(alias = "GX_ITW_64")]
        Wrap64 = 3,
        #[doc(alias = "GX_ITW_32")]
        Wrap32 = 4,
        #[doc(alias = "GX_ITW_16")]
        Wrap16 = 5,
        #[doc(alias = "GX_ITW_0")]
        Wrap0 = 6,
    }
}

gx_enum! {
    /// Offset component that supplies the bump alpha.
    #[doc(alias = "GX_MAX_ITBALPHA")]
    IndTexAlphaSel: u8 {
        #[doc(alias = "GX_ITBA_OFF")]
        Off = 0,
        #[doc(alias = "GX_ITBA_S")]
        S = 1,
        #[doc(alias = "GX_ITBA_T")]
        T = 2,
        #[doc(alias = "GX_ITBA_U")]
        U = 3,
    }
}

gx_enum! {
    /// Divider for the coordinates of an indirect lookup.
    #[doc(alias = "GX_MAX_ITSCALE")]
    IndTexScale: u8 {
        #[doc(alias = "GX_ITS_1")]
        Div1 = 0,
        #[doc(alias = "GX_ITS_2")]
        Div2 = 1,
        #[doc(alias = "GX_ITS_4")]
        Div4 = 2,
        #[doc(alias = "GX_ITS_8")]
        Div8 = 3,
        #[doc(alias = "GX_ITS_16")]
        Div16 = 4,
        #[doc(alias = "GX_ITS_32")]
        Div32 = 5,
        #[doc(alias = "GX_ITS_64")]
        Div64 = 6,
        #[doc(alias = "GX_ITS_128")]
        Div128 = 7,
        #[doc(alias = "GX_ITS_256")]
        Div256 = 8,
    }
}

gx_enum! {
    /// Fog curve.
    FogType: u8 {
        #[doc(alias = "GX_FOG_NONE")]
        None = 0,
        #[doc(alias = "GX_FOG_PERSP_LIN", alias = "GX_FOG_LIN")]
        PerspLin = 2,
        #[doc(alias = "GX_FOG_PERSP_EXP", alias = "GX_FOG_EXP")]
        PerspExp = 4,
        #[doc(alias = "GX_FOG_PERSP_EXP2", alias = "GX_FOG_EXP2")]
        PerspExp2 = 5,
        #[doc(alias = "GX_FOG_PERSP_REVEXP", alias = "GX_FOG_REVEXP")]
        PerspRevExp = 6,
        #[doc(alias = "GX_FOG_PERSP_REVEXP2", alias = "GX_FOG_REVEXP2")]
        PerspRevExp2 = 7,
        #[doc(alias = "GX_FOG_ORTHO_LIN")]
        OrthoLin = 10,
        #[doc(alias = "GX_FOG_ORTHO_EXP")]
        OrthoExp = 12,
        #[doc(alias = "GX_FOG_ORTHO_EXP2")]
        OrthoExp2 = 13,
        #[doc(alias = "GX_FOG_ORTHO_REVEXP")]
        OrthoRevExp = 14,
        #[doc(alias = "GX_FOG_ORTHO_REVEXP2")]
        OrthoRevExp2 = 15,
    }
}

gx_enum! {
    /// Format of the embedded framebuffer.
    PixelFmt: u8 {
        #[doc(alias = "GX_PF_RGB8_Z24")]
        Rgb8Z24 = 0,
        #[doc(alias = "GX_PF_RGBA6_Z24")]
        Rgba6Z24 = 1,
        #[doc(alias = "GX_PF_RGB565_Z16")]
        Rgb565Z16 = 2,
        #[doc(alias = "GX_PF_Z24")]
        Z24 = 3,
        #[doc(alias = "GX_PF_Y8")]
        Y8 = 4,
        #[doc(alias = "GX_PF_U8")]
        U8 = 5,
        #[doc(alias = "GX_PF_V8")]
        V8 = 6,
        #[doc(alias = "GX_PF_YUV420")]
        Yuv420 = 7,
    }
}

gx_enum! {
    /// Compression of 16 bit depth values.
    ZFmt: u8 {
        #[doc(alias = "GX_ZC_LINEAR")]
        Linear = 0,
        #[doc(alias = "GX_ZC_NEAR")]
        Near = 1,
        #[doc(alias = "GX_ZC_MID")]
        Mid = 2,
        #[doc(alias = "GX_ZC_FAR")]
        Far = 3,
    }
}

gx_enum! {
    /// Edges that the vertical copy filter clamps.
    CopyClamp: u8 {
        #[doc(alias = "GX_CLAMP_NONE")]
        None = 0,
        #[doc(alias = "GX_CLAMP_TOP")]
        Top = 1,
        #[doc(alias = "GX_CLAMP_BOTTOM")]
        Bottom = 2,
        Both = 3,
    }
}

gx_enum! {
    /// Gamma correction of a display copy.
    Gamma: u8 {
        #[doc(alias = "GX_GM_1_0")]
        Gamma1_0 = 0,
        #[doc(alias = "GX_GM_1_7")]
        Gamma1_7 = 1,
        #[doc(alias = "GX_GM_2_2")]
        Gamma2_2 = 2,
    }
}

gx_enum! {
    /// Lines that a display copy takes.
    CopyMode: u8 {
        #[doc(alias = "GX_COPY_PROGRESSIVE")]
        Progressive = 0,
        #[doc(alias = "GX_COPY_INTLC_EVEN")]
        InterlacedEven = 2,
        #[doc(alias = "GX_COPY_INTLC_ODD")]
        InterlacedOdd = 3,
    }
}

gx_enum! {
    /// Alpha that the processor reads from a framebuffer without alpha.
    AlphaRead: u8 {
        #[doc(alias = "GX_READ_00")]
        Zero = 0,
        #[doc(alias = "GX_READ_FF")]
        Ff = 1,
        #[doc(alias = "GX_READ_NONE")]
        None = 2,
    }
}

gx_enum! {
    /// Size of a texture cache region.
    TexCacheSize: u8 {
        #[doc(alias = "GX_TEXCACHE_32K")]
        Kb32 = 0,
        #[doc(alias = "GX_TEXCACHE_128K")]
        Kb128 = 1,
        #[doc(alias = "GX_TEXCACHE_512K")]
        Kb512 = 2,
        #[doc(alias = "GX_TEXCACHE_NONE")]
        None = 3,
    }
}

gx_enum! {
    /// Falloff of a light over distance.
    DistAttnFn: u8 {
        #[doc(alias = "GX_DA_OFF")]
        Off = 0,
        #[doc(alias = "GX_DA_GENTLE")]
        Gentle = 1,
        #[doc(alias = "GX_DA_MEDIUM")]
        Medium = 2,
        #[doc(alias = "GX_DA_STEEP")]
        Steep = 3,
    }
}

gx_enum! {
    /// Falloff of a spotlight toward its edge.
    SpotFn: u8 {
        #[doc(alias = "GX_SP_OFF")]
        Off = 0,
        #[doc(alias = "GX_SP_FLAT")]
        Flat = 1,
        #[doc(alias = "GX_SP_COS")]
        Cos = 2,
        #[doc(alias = "GX_SP_COS2")]
        Cos2 = 3,
        #[doc(alias = "GX_SP_SHARP")]
        Sharp = 4,
        #[doc(alias = "GX_SP_RING1")]
        Ring1 = 5,
        #[doc(alias = "GX_SP_RING2")]
        Ring2 = 6,
    }
}

gx_enum! {
    /// Filter for shrunk textures.
    MinFilter: u8 {
        #[doc(alias = "GX_NEAR")]
        Near = 0,
        #[doc(alias = "GX_LINEAR")]
        Linear = 1,
        #[doc(alias = "GX_NEAR_MIP_NEAR")]
        NearMipNear = 2,
        #[doc(alias = "GX_LIN_MIP_NEAR")]
        LinMipNear = 3,
        #[doc(alias = "GX_NEAR_MIP_LIN")]
        NearMipLin = 4,
        #[doc(alias = "GX_LIN_MIP_LIN")]
        LinMipLin = 5,
    }
}

gx_enum! {
    /// Filter for enlarged textures.
    MagFilter: u8 {
        #[doc(alias = "GX_NEAR")]
        Near = 0,
        #[doc(alias = "GX_LINEAR")]
        Linear = 1,
    }
}

gx_enum! {
    /// Maximum anisotropic filter.
    #[doc(alias = "GX_MAX_ANISOTROPY")]
    Anisotropy: u8 {
        #[doc(alias = "GX_ANISO_1")]
        X1 = 0,
        #[doc(alias = "GX_ANISO_2")]
        X2 = 1,
        #[doc(alias = "GX_ANISO_4")]
        X4 = 2,
    }
}

gx_enum! {
    /// Attribute that the vertex cache counters watch.
    VCacheMetric: u8 {
        #[doc(alias = "GX_VC_POS")]
        Position = 0,
        #[doc(alias = "GX_VC_NRM")]
        Normal = 1,
        #[doc(alias = "GX_VC_CLR0")]
        Color0 = 2,
        #[doc(alias = "GX_VC_CLR1")]
        Color1 = 3,
        #[doc(alias = "GX_VC_TEX0")]
        Tex0 = 4,
        #[doc(alias = "GX_VC_TEX1")]
        Tex1 = 5,
        #[doc(alias = "GX_VC_TEX2")]
        Tex2 = 6,
        #[doc(alias = "GX_VC_TEX3")]
        Tex3 = 7,
        #[doc(alias = "GX_VC_TEX4")]
        Tex4 = 8,
        #[doc(alias = "GX_VC_TEX5")]
        Tex5 = 9,
        #[doc(alias = "GX_VC_TEX6")]
        Tex6 = 10,
        #[doc(alias = "GX_VC_TEX7")]
        Tex7 = 11,
        #[doc(alias = "GX_VC_ALL")]
        All = 15,
    }
}

gx_enum! {
    /// First performance counter.
    Perf0: u8 {
        #[doc(alias = "GX_PERF0_VERTICES")]
        Vertices = 0,
        #[doc(alias = "GX_PERF0_CLIP_VTX")]
        ClipVtx = 1,
        #[doc(alias = "GX_PERF0_CLIP_CLKS")]
        ClipClks = 2,
        #[doc(alias = "GX_PERF0_XF_WAIT_IN")]
        XfWaitIn = 3,
        #[doc(alias = "GX_PERF0_XF_WAIT_OUT")]
        XfWaitOut = 4,
        #[doc(alias = "GX_PERF0_XF_XFRM_CLKS")]
        XfXfrmClks = 5,
        #[doc(alias = "GX_PERF0_XF_LIT_CLKS")]
        XfLitClks = 6,
        #[doc(alias = "GX_PERF0_XF_BOT_CLKS")]
        XfBotClks = 7,
        #[doc(alias = "GX_PERF0_XF_REGLD_CLKS")]
        XfRegldClks = 8,
        #[doc(alias = "GX_PERF0_XF_REGRD_CLKS")]
        XfRegrdClks = 9,
        #[doc(alias = "GX_PERF0_CLIP_RATIO")]
        ClipRatio = 10,
        #[doc(alias = "GX_PERF0_TRIANGLES")]
        Triangles = 11,
        #[doc(alias = "GX_PERF0_TRIANGLES_CULLED")]
        TrianglesCulled = 12,
        #[doc(alias = "GX_PERF0_TRIANGLES_PASSED")]
        TrianglesPassed = 13,
        #[doc(alias = "GX_PERF0_TRIANGLES_SCISSORED")]
        TrianglesScissored = 14,
        #[doc(alias = "GX_PERF0_TRIANGLES_0TEX")]
        Triangles0tex = 15,
        #[doc(alias = "GX_PERF0_TRIANGLES_1TEX")]
        Triangles1tex = 16,
        #[doc(alias = "GX_PERF0_TRIANGLES_2TEX")]
        Triangles2tex = 17,
        #[doc(alias = "GX_PERF0_TRIANGLES_3TEX")]
        Triangles3tex = 18,
        #[doc(alias = "GX_PERF0_TRIANGLES_4TEX")]
        Triangles4tex = 19,
        #[doc(alias = "GX_PERF0_TRIANGLES_5TEX")]
        Triangles5tex = 20,
        #[doc(alias = "GX_PERF0_TRIANGLES_6TEX")]
        Triangles6tex = 21,
        #[doc(alias = "GX_PERF0_TRIANGLES_7TEX")]
        Triangles7tex = 22,
        #[doc(alias = "GX_PERF0_TRIANGLES_8TEX")]
        Triangles8tex = 23,
        #[doc(alias = "GX_PERF0_TRIANGLES_0CLR")]
        Triangles0clr = 24,
        #[doc(alias = "GX_PERF0_TRIANGLES_1CLR")]
        Triangles1clr = 25,
        #[doc(alias = "GX_PERF0_TRIANGLES_2CLR")]
        Triangles2clr = 26,
        #[doc(alias = "GX_PERF0_QUAD_0CVG")]
        Quad0cvg = 27,
        #[doc(alias = "GX_PERF0_QUAD_NON0CVG")]
        QuadNon0cvg = 28,
        #[doc(alias = "GX_PERF0_QUAD_1CVG")]
        Quad1cvg = 29,
        #[doc(alias = "GX_PERF0_QUAD_2CVG")]
        Quad2cvg = 30,
        #[doc(alias = "GX_PERF0_QUAD_3CVG")]
        Quad3cvg = 31,
        #[doc(alias = "GX_PERF0_QUAD_4CVG")]
        Quad4cvg = 32,
        #[doc(alias = "GX_PERF0_AVG_QUAD_CNT")]
        AvgQuadCnt = 33,
        #[doc(alias = "GX_PERF0_CLOCKS")]
        Clocks = 34,
        #[doc(alias = "GX_PERF0_NONE")]
        None = 35,
    }
}

gx_enum! {
    /// Second performance counter.
    Perf1: u8 {
        #[doc(alias = "GX_PERF1_TEXELS")]
        Texels = 0,
        #[doc(alias = "GX_PERF1_TX_IDLE")]
        TxIdle = 1,
        #[doc(alias = "GX_PERF1_TX_REGS")]
        TxRegs = 2,
        #[doc(alias = "GX_PERF1_TX_MEMSTALL")]
        TxMemstall = 3,
        #[doc(alias = "GX_PERF1_TC_CHECK1_2")]
        TcCheck12 = 4,
        #[doc(alias = "GX_PERF1_TC_CHECK3_4")]
        TcCheck34 = 5,
        #[doc(alias = "GX_PERF1_TC_CHECK5_6")]
        TcCheck56 = 6,
        #[doc(alias = "GX_PERF1_TC_CHECK7_8")]
        TcCheck78 = 7,
        #[doc(alias = "GX_PERF1_TC_MISS")]
        TcMiss = 8,
        #[doc(alias = "GX_PERF1_VC_ELEMQ_FULL")]
        VcElemqFull = 9,
        #[doc(alias = "GX_PERF1_VC_MISSQ_FULL")]
        VcMissqFull = 10,
        #[doc(alias = "GX_PERF1_VC_MEMREQ_FULL")]
        VcMemreqFull = 11,
        #[doc(alias = "GX_PERF1_VC_STATUS7")]
        VcStatus7 = 12,
        #[doc(alias = "GX_PERF1_VC_MISSREP_FULL")]
        VcMissrepFull = 13,
        #[doc(alias = "GX_PERF1_VC_STREAMBUF_LOW")]
        VcStreambufLow = 14,
        #[doc(alias = "GX_PERF1_VC_ALL_STALLS")]
        VcAllStalls = 15,
        #[doc(alias = "GX_PERF1_VERTICES")]
        Vertices = 16,
        #[doc(alias = "GX_PERF1_FIFO_REQ")]
        FifoReq = 17,
        #[doc(alias = "GX_PERF1_CALL_REQ")]
        CallReq = 18,
        #[doc(alias = "GX_PERF1_VC_MISS_REQ")]
        VcMissReq = 19,
        #[doc(alias = "GX_PERF1_CP_ALL_REQ")]
        CpAllReq = 20,
        #[doc(alias = "GX_PERF1_CLOCKS")]
        Clocks = 21,
        #[doc(alias = "GX_PERF1_NONE")]
        None = 22,
    }
}

gx_enum! {
    /// A palette slot.
    TlutName: u8 {
        #[doc(alias = "GX_TLUT0")]
        Tlut0 = 0,
        #[doc(alias = "GX_TLUT1")]
        Tlut1 = 1,
        #[doc(alias = "GX_TLUT2")]
        Tlut2 = 2,
        #[doc(alias = "GX_TLUT3")]
        Tlut3 = 3,
        #[doc(alias = "GX_TLUT4")]
        Tlut4 = 4,
        #[doc(alias = "GX_TLUT5")]
        Tlut5 = 5,
        #[doc(alias = "GX_TLUT6")]
        Tlut6 = 6,
        #[doc(alias = "GX_TLUT7")]
        Tlut7 = 7,
        #[doc(alias = "GX_TLUT8")]
        Tlut8 = 8,
        #[doc(alias = "GX_TLUT9")]
        Tlut9 = 9,
        #[doc(alias = "GX_TLUT10")]
        Tlut10 = 10,
        #[doc(alias = "GX_TLUT11")]
        Tlut11 = 11,
        #[doc(alias = "GX_TLUT12")]
        Tlut12 = 12,
        #[doc(alias = "GX_TLUT13")]
        Tlut13 = 13,
        #[doc(alias = "GX_TLUT14")]
        Tlut14 = 14,
        #[doc(alias = "GX_TLUT15")]
        Tlut15 = 15,
        #[doc(alias = "GX_BIGTLUT0")]
        Big0 = 16,
        #[doc(alias = "GX_BIGTLUT1")]
        Big1 = 17,
        #[doc(alias = "GX_BIGTLUT2")]
        Big2 = 18,
        #[doc(alias = "GX_BIGTLUT3")]
        Big3 = 19,
    }
}
