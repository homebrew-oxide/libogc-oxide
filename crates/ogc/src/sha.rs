// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2023 Joris 'DacoTaco' Vermeylen

//! The SHA-1 engine.

use alloc::boxed::Box;

use crate::ipc::{self, Device, Mode, Result};

const RESET: u32 = 0;
const UPDATE: u32 = 1;
const FINISH: u32 = 2;

/// The engine works on blocks of this size and needs them aligned to it.
const BLOCK: usize = 64;

/// Longest run of data that goes to the engine at a time.
#[doc(alias = "SHA_MSGBLOCK_SIZE")]
const MAX_LEN: usize = 0x1_0000;

/// A SHA-1 hash.
pub type Digest = [u8; 20];

/// Hash of no data, which the engine cannot compute.
const EMPTY: Digest = [
    0xda, 0x39, 0xa3, 0xee, 0x5e, 0x6b, 0x4b, 0x0d, 0x32, 0x55, 0xbf, 0xef, 0x95, 0x60, 0x18, 0x90,
    0xaf, 0xd8, 0x07, 0x09,
];

/// Connection to the engine.
#[derive(Debug)]
pub struct Sha1(Device);

impl Sha1 {
    /// Connects to the engine. Dropping the result disconnects.
    #[doc(alias = "SHA_Init")]
    #[doc(alias = "SHA_Close")]
    pub fn open() -> Result<Sha1> {
        ipc::open("/dev/sha", Mode::None).map(Sha1)
    }

    /// Computes the hash of the data.
    #[doc(alias = "SHA_Calculate")]
    pub fn digest(&self, data: &[u8]) -> Result<Digest> {
        let mut hasher = self.hasher()?;
        hasher.update(data)?;
        hasher.finish()
    }

    /// Starts a hash of data that comes in parts.
    #[doc(alias = "SHA_InitializeContext")]
    pub fn hasher(&self) -> Result<Hasher<'_>> {
        let mut context = [0; 28];
        self.execute(RESET, &[], &mut context, &mut [])?;
        Ok(Hasher {
            engine: self,
            context,
            copy: Box::new(Copy([0; COPY_LEN])),
            pending: 0,
        })
    }

    fn execute(
        &self,
        command: u32,
        data: &[u8],
        context: &mut [u8; 28],
        digest: &mut [u8],
    ) -> Result<()> {
        // SAFETY: the engine only accesses its buffers.
        #[allow(unsafe_code)]
        unsafe {
            self.0.ioctlv(command, &[data], &mut [context, digest])?
        };
        Ok(())
    }
}

const COPY_LEN: usize = 0x1000;

/// Memory for data that is not aligned.
#[repr(align(64))]
struct Copy([u8; COPY_LEN]);

/// Hash of data that comes in parts.
#[doc(alias = "sha_context")]
pub struct Hasher<'a> {
    engine: &'a Sha1,
    context: [u8; 28],
    copy: Box<Copy>,
    /// Bytes in `copy` that the engine has not seen yet.
    pending: usize,
}

impl Hasher<'_> {
    /// Adds data. Long buffers that are aligned to 64 bytes avoid a copy.
    #[doc(alias = "SHA_Input")]
    pub fn update(&mut self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            if self.pending == COPY_LEN {
                self.execute(UPDATE, &mut [0; 20])?;
            }
            let direct = direct_len(data, self.pending);
            if direct > 0 {
                let (head, tail) = data.split_at(direct);
                self.engine
                    .execute(UPDATE, head, &mut self.context, &mut [0; 20])?;
                data = tail;
                continue;
            }
            let (head, tail) = data.split_at(data.len().min(COPY_LEN - self.pending));
            self.copy.0[self.pending..][..head.len()].copy_from_slice(head);
            self.pending += head.len();
            data = tail;
        }
        Ok(())
    }

    /// Sends the pending data.
    #[doc(alias = "SHA_ExecuteCommand")]
    fn execute(&mut self, command: u32, digest: &mut Digest) -> Result<()> {
        let data = &self.copy.0[..self.pending];
        self.pending = 0;
        self.engine
            .execute(command, data, &mut self.context, digest)
    }

    /// Returns the hash of all data.
    #[doc(alias = "SHA_Finalize")]
    pub fn finish(mut self) -> Result<Digest> {
        if self.pending == 0 {
            // `update` always keeps some data back.
            return Ok(EMPTY);
        }
        let mut digest = [0; 20];
        self.execute(FINISH, &mut digest)?;
        Ok(digest)
    }
}

/// How much of the data can go to the engine without a copy. The engine needs some
/// data at the end, so this is never all of it.
fn direct_len(data: &[u8], pending: usize) -> usize {
    if pending != 0 || !data.as_ptr().addr().is_multiple_of(BLOCK) {
        return 0;
    }
    let len = data.len().saturating_sub(1).min(MAX_LEN);
    len - len % BLOCK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_data_stays_for_the_end() {
        let copy = Copy([0; COPY_LEN]);
        let len = |range: core::ops::Range<usize>, pending| direct_len(&copy.0[range], pending);
        assert_eq!(len(0..64, 0), 0);
        assert_eq!(len(0..65, 0), 64);
        assert_eq!(len(0..4096, 0), 4032);
        assert_eq!(len(0..0, 0), 0);
        assert_eq!(len(1..4096, 0), 0);
        assert_eq!(len(64..4096, 3), 0);
    }
}
