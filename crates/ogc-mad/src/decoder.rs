// SPDX-License-Identifier: GPL-2.0-or-later
// SPDX-FileCopyrightText: Copyright (C) 2000-2003 Underbit Technologies, Inc.

use crate::frame::Frame;
use crate::header::Header;
use crate::stream::{Error, Options, Stream};
use crate::synth::{Pcm, Synth};

/// What to do after a step.
#[doc(alias = "mad_flow")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Flow {
    /// Go on.
    #[doc(alias = "MAD_FLOW_CONTINUE")]
    Continue = 0x00,
    /// End the decoding.
    #[doc(alias = "MAD_FLOW_STOP")]
    Stop = 0x10,
    /// End the decoding with an error.
    #[doc(alias = "MAD_FLOW_BREAK")]
    Break = 0x11,
    /// Leave out the rest of the steps for this frame. After an error this plays the
    /// frame anyway.
    #[doc(alias = "MAD_FLOW_IGNORE")]
    Ignore = 0x20,
}

/// Steps of [`decode`] that a program fills in.
#[doc(alias = "mad_decoder")]
pub trait Handler {
    /// Gives the stream its first or more data, usually with [`Stream::push`].
    /// Returns [`Flow::Stop`] at the end.
    fn input(&mut self, stream: &mut Stream<'_>) -> Flow;

    /// Looks at the header of a frame before the rest is decoded.
    fn header(&mut self, _header: &Header) -> Flow {
        Flow::Continue
    }

    /// Changes a frame before it is turned into samples.
    fn filter(&mut self, _stream: &Stream<'_>, _frame: &mut Frame) -> Flow {
        Flow::Continue
    }

    /// Receives samples.
    fn output(&mut self, header: &Header, pcm: &Pcm) -> Flow;

    /// Decides what happens after a recoverable error. `None` stands for the usual
    /// way, which plays a frame with a wrong checksum, silences more of them in a row
    /// and leaves out frames with other errors.
    fn error(&mut self, _error: Error, _stream: &Stream<'_>, _frame: &mut Frame) -> Option<Flow> {
        None
    }
}

/// A [`Handler`] returned [`Flow::Break`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken;

impl core::fmt::Display for Broken {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("the handler ended the decoding with an error")
    }
}

impl core::error::Error for Broken {}

/// Decodes a stream from start to end.
#[doc(alias = "mad_decoder_init")]
#[doc(alias = "mad_decoder_options")]
#[doc(alias = "mad_decoder_run")]
pub fn decode(handler: &mut impl Handler, options: Options) -> Result<(), Broken> {
    let mut stream = Stream::new(&[][..]);
    stream.set_options(options);
    let mut frame = Frame::new();
    let mut synth = Synth::new();
    let mut is_last_bad = false;

    loop {
        match handler.input(&mut stream) {
            Flow::Continue => {}
            Flow::Ignore => continue,
            Flow::Stop => return Ok(()),
            Flow::Break => return Err(Broken),
        }
        loop {
            let mut result = frame.decode_header(&mut stream).map(|_| ());
            if result.is_ok() {
                match handler.header(frame.header()) {
                    Flow::Continue => {}
                    Flow::Ignore => continue,
                    Flow::Stop => return Ok(()),
                    Flow::Break => return Err(Broken),
                }
                result = frame.decode(&mut stream);
            }
            match result {
                Ok(()) => is_last_bad = false,
                Err(error) if !error.is_recoverable() => break,
                Err(error) => {
                    let flow = handler.error(error, &stream, &mut frame);
                    let flow = flow.unwrap_or_else(|| {
                        if error != Error::BadCrc {
                            return Flow::Continue;
                        }
                        if is_last_bad {
                            frame.mute();
                        }
                        is_last_bad = true;
                        Flow::Ignore
                    });
                    match flow {
                        Flow::Ignore => {}
                        Flow::Continue => continue,
                        Flow::Stop => return Ok(()),
                        Flow::Break => return Err(Broken),
                    }
                }
            }
            match handler.filter(&stream, &mut frame) {
                Flow::Continue => {}
                Flow::Ignore => continue,
                Flow::Stop => return Ok(()),
                Flow::Break => return Err(Broken),
            }
            match handler.output(frame.header(), synth.render(&frame)) {
                Flow::Continue | Flow::Ignore => {}
                Flow::Stop => return Ok(()),
                Flow::Break => return Err(Broken),
            }
        }
    }
}
