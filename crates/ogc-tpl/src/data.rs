// SPDX-License-Identifier: Zlib

use alloc::vec;
use alloc::vec::Vec;
use core::fmt;
use core::ops::{Deref, DerefMut};

/// The alignment that the graphics processor needs.
const ALIGN: usize = 32;

fn is_aligned(data: &[u8]) -> bool {
    data.as_ptr().addr().is_multiple_of(ALIGN)
}

/// Bytes on the heap that start at a multiple of 32.
pub struct AlignedBuf {
    storage: Vec<u8>,
    start: usize,
    len: usize,
}

impl AlignedBuf {
    /// Allocates `len` zero bytes.
    pub fn new(len: usize) -> Self {
        let storage = vec![0; len + ALIGN - 1];
        let start = storage.as_ptr().addr().wrapping_neg() % ALIGN;
        Self {
            storage,
            start,
            len,
        }
    }
}

impl Deref for AlignedBuf {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.storage[self.start..][..self.len]
    }
}

impl DerefMut for AlignedBuf {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.storage[self.start..][..self.len]
    }
}

impl fmt::Debug for AlignedBuf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AlignedBuf({} bytes)", self.len)
    }
}

/// Texels or palette entries, aligned for the graphics processor.
#[derive(Debug)]
pub enum Data<'a> {
    /// A part of the source.
    Borrowed(&'a [u8]),
    /// A copy.
    Owned(AlignedBuf),
}

impl Deref for Data<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Borrowed(data) => data,
            Self::Owned(data) => data,
        }
    }
}

/// Something that a TPL file can be read from.
#[doc(alias = "FHANDLE")]
pub trait Source<'a> {
    type Error;

    /// Fills `buf` with the bytes from `offset` on.
    fn read_at(&mut self, offset: u32, buf: &mut [u8]) -> Result<(), Self::Error>;

    /// Returns a part of the file without a copy, if it is in memory.
    fn slice(&self, offset: u32, len: usize) -> Option<&'a [u8]> {
        let _ = (offset, len);
        None
    }
}

/// The file ends before its data does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnexpectedEnd;

impl fmt::Display for UnexpectedEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the file ends early")
    }
}

impl core::error::Error for UnexpectedEnd {}

impl<'a> Source<'a> for &'a [u8] {
    type Error = UnexpectedEnd;

    fn read_at(&mut self, offset: u32, buf: &mut [u8]) -> Result<(), UnexpectedEnd> {
        buf.copy_from_slice(self.slice(offset, buf.len()).ok_or(UnexpectedEnd)?);
        Ok(())
    }

    fn slice(&self, offset: u32, len: usize) -> Option<&'a [u8]> {
        self.get(offset as usize..)?.get(..len)
    }
}

/// Reads `len` bytes, without a copy if they are in memory and aligned.
pub(crate) fn load<'a, S: Source<'a>>(
    source: &mut S,
    offset: u32,
    len: usize,
) -> Result<Data<'a>, S::Error> {
    if let Some(data) = source.slice(offset, len).filter(|data| is_aligned(data)) {
        return Ok(Data::Borrowed(data));
    }
    let mut buf = AlignedBuf::new(len);
    source.read_at(offset, &mut buf)?;
    Ok(Data::Owned(buf))
}
