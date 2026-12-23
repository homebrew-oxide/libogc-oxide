// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2022 GaryOderNichts, Joris 'DacoTaco' Vermeylen

//! The AES engine: AES-128 in CBC mode.

use crate::ipc::{self, Device, Error, Mode, Result};

const ENCRYPT: u32 = 2;
const DECRYPT: u32 = 3;

/// Longest run of data that goes to the engine at a time.
#[doc(alias = "AES_BLOCK_SIZE")]
const MAX_LEN: usize = 0x1_0000;

/// Connection to the engine.
#[derive(Debug)]
pub struct Aes(Device);

impl Aes {
    /// Connects to the engine. Dropping the result disconnects.
    #[doc(alias = "AES_Init")]
    #[doc(alias = "AES_Close")]
    pub fn open() -> Result<Aes> {
        ipc::open("/dev/aes", Mode::None).map(Aes)
    }

    /// Encrypts data. The lengths have to be the same multiple of 16. The vector is
    /// replaced with the one for the data that follows.
    ///
    /// Buffers of whole cache lines avoid a copy.
    #[doc(alias = "AES_Encrypt")]
    pub fn encrypt(
        &self,
        key: &[u8; 16],
        vector: &mut [u8; 16],
        input: &[u8],
        output: &mut [u8],
    ) -> Result<()> {
        self.execute(ENCRYPT, key, vector, input, output)
    }

    /// Decrypts data, with the same rules as [`encrypt`](Self::encrypt).
    #[doc(alias = "AES_Decrypt")]
    pub fn decrypt(
        &self,
        key: &[u8; 16],
        vector: &mut [u8; 16],
        input: &[u8],
        output: &mut [u8],
    ) -> Result<()> {
        self.execute(DECRYPT, key, vector, input, output)
    }

    #[doc(alias = "AES_ExecuteCommand")]
    fn execute(
        &self,
        command: u32,
        key: &[u8; 16],
        vector: &mut [u8; 16],
        input: &[u8],
        output: &mut [u8],
    ) -> Result<()> {
        if input.len() != output.len() || !input.len().is_multiple_of(16) {
            return Err(Error::INVALID);
        }
        for (input, output) in input.chunks(MAX_LEN).zip(output.chunks_mut(MAX_LEN)) {
            // SAFETY: the engine only accesses its buffers.
            #[allow(unsafe_code)]
            unsafe {
                self.0
                    .ioctlv(command, &[input, key], &mut [output, vector])?
            };
        }
        Ok(())
    }
}
