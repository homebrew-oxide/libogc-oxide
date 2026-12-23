// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

use alloc::boxed::Box;

use crate::fixed::Fixed;
use crate::header::{Flags, Header, Layer};
use crate::stream::{Error, Options, Source, Stream};
use crate::{layer3, layer12};

/// Values of 32 subbands at up to 36 points in time.
pub type Subbands = [[Fixed; 32]; 36];

/// Second half of the last block of each subband, for layer III.
pub(crate) type Overlap = [[Fixed; 18]; 32];

/// A decoded frame. [`Synth`](crate::Synth) turns it into samples.
#[doc(alias = "mad_frame")]
#[derive(Clone, Debug)]
pub struct Frame {
    header: Header,
    options: Options,
    subbands: Box<[Subbands; 2]>,
    overlap: Box<[Overlap; 2]>,
}

impl Default for Frame {
    fn default() -> Self {
        Self::new()
    }
}

impl Frame {
    /// A silent frame.
    #[doc(alias = "mad_frame_init")]
    pub fn new() -> Frame {
        Frame {
            header: Header::default(),
            options: Options::empty(),
            subbands: Box::new([[[Fixed::ZERO; 32]; 36]; 2]),
            overlap: Box::new([[[Fixed::ZERO; 18]; 32]; 2]),
        }
    }

    /// Header of the last frame.
    pub fn header(&self) -> &Header {
        &self.header
    }

    pub(crate) fn options(&self) -> Options {
        self.options
    }

    /// Subbands of the two channels. A mono frame uses the first one. Only the
    /// first [`Header::subband_samples`] points in time count.
    pub fn subbands(&self) -> &[Subbands; 2] {
        &self.subbands
    }

    /// Access for filters, for example an equalizer.
    pub fn subbands_mut(&mut self) -> &mut [Subbands; 2] {
        &mut self.subbands
    }

    /// Finds the next frame and reads only its header. [`decode`](Self::decode) goes
    /// on with this frame, and calling this again skips it.
    pub fn decode_header(&mut self, stream: &mut Stream<'_>) -> Result<&Header, Error> {
        self.header.flags.remove(Flags::INCOMPLETE);
        self.header = Header::decode(stream)?;
        Ok(&self.header)
    }

    /// Decodes the next frame.
    ///
    /// After an [`Error`] that is recoverable, call this again to go on with the
    /// frame after it. After [`Error::BufferTooSmall`], add data first.
    #[doc(alias = "mad_frame_decode")]
    pub fn decode(&mut self, stream: &mut Stream<'_>) -> Result<(), Error> {
        let result = self.decode_parts(stream);
        if result.is_err() {
            stream.clear_ancillary();
        }
        result
    }

    fn decode_parts(&mut self, stream: &mut Stream<'_>) -> Result<(), Error> {
        self.options = stream.options;
        if !self.header.flags.contains(Flags::INCOMPLETE) {
            self.header = Header::decode(stream)?;
        }
        self.header.flags.remove(Flags::INCOMPLETE);

        let header = &mut self.header;
        let decode = match header.layer {
            Layer::I => layer12::decode_1,
            Layer::II => layer12::decode_2,
            Layer::III => {
                return layer3::decode(stream, header, &mut self.subbands, &mut self.overlap);
            }
        };
        let end = decode(stream, header, &mut self.subbands)?;
        let len = (stream.next_frame * 8).saturating_sub(end);
        stream.set_ancillary(Source::Data, end, len);
        Ok(())
    }

    /// Makes the frame silent. Do this after a jump in the stream.
    #[doc(alias = "mad_frame_mute")]
    pub fn mute(&mut self) {
        *self.subbands = [[[Fixed::ZERO; 32]; 36]; 2];
        *self.overlap = [[[Fixed::ZERO; 18]; 32]; 2];
    }
}
