// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Graphics processor.
//!
//! [`Graphics::new`] starts it. The value gives access to all methods of [`Gx`],
//! which send commands, and adds the ones that need the hardware.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

pub use ogc_gx::*;
use ogc_hw::cache;
use ogc_hw::dma::DmaBuf;
use ogc_hw::gp::{GpRegisters, PixelRegisters};
use ogc_hw::interrupt::IrqCell;
use ogc_hw::irq::{self, Irq, IrqMask};
use ogc_hw::wgpipe::WriteGatherPipe;
use ogc_tpl::Texture;

use crate::sync::WaitQueue;
use crate::system;
use crate::thread::{self, Thread};
use crate::video::Framebuffer;

/// Size of the FIFO that most programs use.
pub const DEFAULT_FIFO_SIZE: usize = 256 * 1024;

const CONSOLE: Console = if cfg!(feature = "wii") {
    Console::Wii
} else {
    Console::GameCube
};

/// The thread that sends commands.
#[derive(Clone, Copy, Debug)]
pub struct Writer(Thread);

impl GpThread for Writer {
    fn suspend(&mut self) {
        self.0.suspend();
    }

    fn resume(&mut self) {
        self.0.resume();
    }
}

static FIFO: IrqCell<Option<GpFifo<Writer>>> = IrqCell::new(None);

/// # Safety
///
/// Register writes must keep to the contract of [`GpRegisters::new`].
#[allow(unsafe_code)]
unsafe fn registers() -> GpRegisters {
    // SAFETY: forwarded to the caller.
    unsafe { GpRegisters::new() }
}

#[derive(Clone, Copy, Default)]
struct Callbacks {
    draw_done: Option<fn()>,
    draw_sync: Option<fn(u16)>,
    break_pt: Option<fn()>,
}

static CALLBACKS: IrqCell<Callbacks> = IrqCell::new(Callbacks {
    draw_done: None,
    draw_sync: None,
    break_pt: None,
});

/// Sets the function that is called when everything before
/// [`Gx::set_draw_done`] is drawn, and returns the one before. It runs as an
/// interrupt handler.
#[doc(alias = "GX_SetDrawDoneCallback")]
pub fn set_draw_done_callback(callback: Option<fn()>) -> Option<fn()> {
    CALLBACKS.with(|c| core::mem::replace(&mut c.draw_done, callback))
}

/// Sets the function that receives the tokens of [`Gx::set_draw_sync`], and
/// returns the one before. It runs as an interrupt handler.
#[doc(alias = "GX_SetDrawSyncCallback")]
pub fn set_draw_sync_callback(callback: Option<fn(u16)>) -> Option<fn(u16)> {
    CALLBACKS.with(|c| core::mem::replace(&mut c.draw_sync, callback))
}

/// Sets the function that is called at the breakpoint of
/// [`GpFifo::enable_break_pt`], and returns the one before. It runs as an
/// interrupt handler.
#[doc(alias = "GX_SetBreakPtCallback")]
pub fn set_break_pt_callback(callback: Option<fn()>) -> Option<fn()> {
    CALLBACKS.with(|c| core::mem::replace(&mut c.break_pt, callback))
}

static DRAWN: AtomicBool = AtomicBool::new(false);
static WAITING: WaitQueue = WaitQueue::new();

/// Lets the calling thread sleep until everything is drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct DrawDone;

impl DrawDoneSignal for DrawDone {
    fn arm(&mut self) {
        DRAWN.store(false, Relaxed);
    }

    fn wait(&mut self) {
        WAITING.wait_until(|| DRAWN.load(Relaxed));
    }
}

#[derive(Default)]
struct Events {
    break_pt: bool,
}

impl GpEvents for Events {
    fn draw_done(&mut self) {
        DRAWN.store(true, Relaxed);
        if let Some(callback) = CALLBACKS.with(|c| c.draw_done) {
            callback();
        }
        WAITING.broadcast();
    }

    fn draw_sync(&mut self, token: u16) {
        if let Some(callback) = CALLBACKS.with(|c| c.draw_sync) {
            callback(token);
        }
    }

    fn break_pt(&mut self) {
        // The FIFO is locked now, but the function may want to use it.
        self.break_pt = true;
    }
}

fn on_irq(irq: Irq) {
    // SAFETY: the handlers only change what the FIFO already uses.
    #[allow(unsafe_code)]
    let mut regs = unsafe { registers() };
    let mut events = Events::default();
    match irq {
        Irq::PiPeToken => regs.handle_token_interrupt(&mut events),
        Irq::PiPeFinish => regs.handle_finish_interrupt(&mut events),
        _ => FIFO.with(|fifo| {
            if let Some(fifo) = fifo {
                fifo.handle_interrupt(&mut regs, &mut events);
            }
        }),
    }
    if events.break_pt
        && let Some(callback) = CALLBACKS.with(|c| c.break_pt)
    {
        callback();
    }
}

const INTERRUPTS: IrqMask = IrqMask::PI_PE_TOKEN
    .union(IrqMask::PI_PE_FINISH)
    .union(IrqMask::PI_CP);

/// Stops the graphics processor, so that it no longer uses memory.
#[doc(alias = "__gx_onreset")]
fn stop(last: bool) -> bool {
    if !last {
        // SAFETY: this only takes the FIFO away from the hardware.
        #[allow(unsafe_code)]
        let mut regs = unsafe { registers() };
        if let Some(mut fifo) = FIFO.with(Option::take) {
            fifo.stop(&mut regs);
        }
    }
    true
}

/// Resets the graphics processor after a crash, whatever state it is in.
#[cfg(target_arch = "powerpc")]
pub(crate) fn abort_after_crash() {
    // SAFETY: a reset stops all access to memory.
    #[allow(unsafe_code)]
    let mut regs = unsafe { registers() };
    regs.set_pi(PiReg::GpReset, 1);
    regs.delay(50);
    regs.set_pi(PiReg::GpReset, 0);
    regs.delay(5);
}

/// Texels in main memory that the graphics processor can read.
#[derive(Clone, Debug)]
pub struct SharedTexture(Arc<Texture<'static>>);

impl From<Texture<'static>> for SharedTexture {
    fn from(texture: Texture<'static>) -> Self {
        cache::store_slice(texture.data());
        cache::store_slice(texture.palette_data().unwrap_or_default());
        SharedTexture(Arc::new(texture))
    }
}

impl Deref for SharedTexture {
    type Target = Texture<'static>;

    fn deref(&self) -> &Texture<'static> {
        &self.0
    }
}

/// The running graphics processor. Dropping it stops the processor.
///
/// It belongs to the thread that created it, because that one is stopped when it
/// sends commands too fast.
pub struct Graphics {
    gx: Gx<WriteGatherPipe>,
    pixels: PixelRegisters,
    /// Textures that the maps refer to.
    bound: [Option<SharedTexture>; 8],
    /// Textures that commands may still refer to.
    retired: Vec<SharedTexture>,
    _fifo: DmaBuf,
    not_send: PhantomData<*mut ()>,
}

impl Graphics {
    /// Starts the graphics processor with a FIFO of the given size and sends the
    /// default state for a video mode.
    ///
    /// # Panics
    ///
    /// Panics when it already runs, and when the size is not a multiple of 32 or
    /// less than [`FIFO_MIN_SIZE`].
    #[doc(alias = "GX_Init")]
    pub fn new(mode: &RenderMode, fifo_size: usize) -> Graphics {
        assert!(
            FIFO.with(|f| f.is_none()),
            "the graphics processor is in use"
        );
        let mut memory = DmaBuf::zeroed(fifo_size);
        memory.invalidate();
        let object = FifoObj::new(PhysAddr::new(memory.physical()), fifo_size as u32)
            .expect("the size does not suit a FIFO");
        // SAFETY: the memory belongs to the FIFO until `drop` has stopped the
        // processor. Only the encoder writes to the pipe. It keeps copies inside of
        // targets that an unsafe function has set aside.
        #[allow(unsafe_code)]
        let (fifo, mut pipe) = unsafe {
            let writer = Writer(thread::current());
            let fifo = GpFifo::new(CONSOLE, &mut registers(), &object, writer);
            (fifo, WriteGatherPipe::new())
        };
        FIFO.with(|f| *f = Some(fifo));
        pipe.enable();
        system::remove_reset_function(stop);
        system::on_reset(127, stop);
        for irq in [Irq::PiPeToken, Irq::PiPeFinish, Irq::PiCp] {
            irq::set_handler(irq, Some(on_irq));
        }
        irq::enable(INTERRUPTS);
        Graphics {
            gx: Gx::new(pipe, CONSOLE, mode),
            pixels: PixelRegisters::default(),
            bound: [const { None }; 8],
            retired: Vec::new(),
            _fifo: memory,
            not_send: PhantomData,
        }
    }

    /// Waits until everything sent so far is drawn.
    #[doc(alias = "GX_DrawDone")]
    pub fn draw_done(&mut self) {
        self.gx.draw_done(&mut DrawDone);
        self.retired.clear();
    }

    /// Copies the picture to a frame buffer and waits until it is there. Set the
    /// area with [`Gx::set_disp_copy_src`] and [`Gx::set_disp_copy_dst`] before.
    pub fn copy_to_framebuffer(
        &mut self,
        framebuffer: &mut Framebuffer,
        clear: bool,
    ) -> Result<(), CopyError> {
        let len = 4 * framebuffer.words().len() as u32;
        // SAFETY: the copy is over before the borrow ends.
        #[allow(unsafe_code)]
        let target = unsafe { CopyTarget::new(PhysAddr::new(framebuffer.physical()), len) };
        self.gx.copy_disp(&target, clear)?;
        self.draw_done();
        Ok(())
    }

    /// Uses a texture with direct colors for a map. The texture stays in memory for
    /// as long as commands may refer to it.
    ///
    /// Call [`Gx::invalidate_tex_all`] after textures were created.
    pub fn load_texture(&mut self, texture: &SharedTexture, map: TexMapId) -> Result<(), TexError> {
        let object = texture.tex_obj()?;
        self.gx.load_tex_obj(&object, map);
        self.bind(texture, map);
        Ok(())
    }

    /// Same as [`load_texture`](Self::load_texture) for an indexed format. The
    /// palette gets the name `tlut`.
    pub fn load_texture_ci(
        &mut self,
        texture: &SharedTexture,
        map: TexMapId,
        tlut: TlutName,
    ) -> Result<(), TexError> {
        let (object, palette) = texture.tex_obj_ci(tlut)?;
        self.gx.load_tlut(&palette, tlut);
        self.gx.load_tex_obj(&object, map);
        self.bind(texture, map);
        Ok(())
    }

    fn bind(&mut self, texture: &SharedTexture, map: TexMapId) {
        let same = |other: &SharedTexture| Arc::ptr_eq(&other.0, &texture.0);
        let slot = &mut self.bound[map as usize];
        if slot.as_ref().is_some_and(same) {
            return;
        }
        self.retired.extend(slot.replace(texture.clone()));
    }

    /// Resets the graphics processor and drops all commands that it did not run
    /// yet, see [`GpFifo::abort_frame`].
    #[doc(alias = "GX_AbortFrame")]
    pub fn abort_frame(&mut self) {
        // SAFETY: the pointers of the FIFO stay inside of its memory.
        #[allow(unsafe_code)]
        unsafe {
            self.with_fifo(|fifo, regs, gx| fifo.abort_frame(regs, gx))
        };
    }

    /// Access to the FIFO, for example to use other memory for it. Interrupts are
    /// off meanwhile.
    ///
    /// # Safety
    ///
    /// The registers may only name memory that is set aside for the FIFO. Another
    /// FIFO must be replaced by the one from before when its memory is needed for
    /// something else.
    ///
    /// # Panics
    ///
    /// Panics after a reset function has stopped the graphics processor.
    #[allow(unsafe_code)]
    pub unsafe fn with_fifo<R>(
        &mut self,
        f: impl FnOnce(&mut GpFifo<Writer>, &mut GpRegisters, &mut Gx<WriteGatherPipe>) -> R,
    ) -> R {
        // SAFETY: forwarded to the caller.
        let mut regs = unsafe { registers() };
        FIFO.with(|fifo| {
            let fifo = fifo.as_mut().expect("the graphics processor was stopped");
            f(fifo, &mut regs, &mut self.gx)
        })
    }

    /// The embedded framebuffer and the state for access from the processor.
    pub fn pixels(&mut self) -> &mut PixelRegisters {
        &mut self.pixels
    }

    /// State of the command processor.
    #[doc(alias = "GX_GetGPStatus")]
    pub fn status(&self) -> GpStatus {
        self.regs().gp_status()
    }

    /// Clears the performance counters.
    #[doc(alias = "GX_ClearGPMetric")]
    pub fn clear_metrics(&mut self) {
        self.regs().clear_gp_metric();
    }

    /// Reads the counters of [`GpRegs::xf_ras_metric`].
    #[doc(alias = "GX_ReadXfRasMetric")]
    pub fn xf_ras_metric(&self) -> XfRasCounters {
        self.regs().xf_ras_metric()
    }

    /// Reads the counters of [`GpRegs::vcache_metric`].
    #[doc(alias = "GX_ReadVCacheMetric")]
    pub fn vcache_metric(&self) -> VCacheCounters {
        self.regs().vcache_metric()
    }

    fn regs(&self) -> GpRegisters {
        // SAFETY: the callers only use counters and the status.
        #[allow(unsafe_code)]
        unsafe {
            registers()
        }
    }
}

impl Deref for Graphics {
    type Target = Gx<WriteGatherPipe>;

    fn deref(&self) -> &Self::Target {
        &self.gx
    }
}

impl DerefMut for Graphics {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.gx
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        // Data that stays in the pipe would end up in the next FIFO.
        self.gx.flush();
        irq::mask(INTERRUPTS);
        stop(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupts_reach_the_callbacks() {
        static TOKEN: IrqCell<u16> = IrqCell::new(0);
        static DONE: AtomicBool = AtomicBool::new(false);

        let mode = RenderMode::NTSC_480_INT_DF;
        let mut graphics = Graphics::new(&mode, DEFAULT_FIFO_SIZE);
        set_draw_sync_callback(Some(|token| TOKEN.with(|t| *t = token)));
        set_draw_done_callback(Some(|| DONE.store(true, Relaxed)));
        graphics.pixels().set_pe(PeReg::Token, 0x1234);
        on_irq(Irq::PiPeToken);
        assert_eq!(TOKEN.with(|t| *t), 0x1234);

        graphics.set_draw_done(&mut DrawDone);
        assert!(!DRAWN.load(Relaxed));
        on_irq(Irq::PiPeFinish);
        assert!(DRAWN.load(Relaxed) && DONE.load(Relaxed));

        drop(graphics);
        assert!(FIFO.with(|f| f.is_none()));
    }
}
