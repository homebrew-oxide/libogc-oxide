// SPDX-License-Identifier: Zlib
//! TPL texture files and texture conversion.
//!
//! [`Tpl::open`] reads the headers from a [`Source`], which is a byte slice or something with
//! random access like a file. [`Tpl::load`] gets the texels of one image, and [`Texture`] turns
//! them into objects for the graphics processor.
//!
//! ```
//! # fn example(file: &[u8], gx: &mut ogc_gx::Gx<Vec<u8>>) -> Result<(), Box<dyn std::error::Error>> {
//! use ogc_gx::TexMapId;
//! use ogc_tpl::Tpl;
//!
//! let mut tpl = Tpl::open(file)?;
//! let texture = tpl.load(0)?;
//! // Write `texture.data()` back from the data cache here.
//! gx.load_tex_obj(&texture.tex_obj()?, TexMapId::Map0);
//! # Ok(())
//! # }
//! ```

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod convert;
mod data;
mod file;

pub use convert::make_texture_565;
pub use data::{AlignedBuf, Data, Source, UnexpectedEnd};
pub use file::{Error, Image, Palette, Texture, Tpl};
