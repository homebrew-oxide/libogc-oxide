// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

use core::fmt;

use crate::bits::field;
use crate::context::dirty;
use crate::enums::{AlphaRead, BlendMode, Compare, DstFactor, LogicOp, SrcFactor};
use crate::{Console, CpReg, FifoSink, GpRegs, Gx, MiReg, PeReg, PhysAddr, PiReg};

/// Smallest size of a FIFO.
#[doc(alias = "GX_FIFO_MINSIZE")]
pub const FIFO_MIN_SIZE: u32 = 64 * 1024;

/// Default distance of the high watermark from the end.
#[doc(alias = "GX_FIFO_HIWATERMARK")]
pub const FIFO_HI_WATERMARK: u32 = 16 * 1024;

/// Reasons why memory can't be used as a FIFO.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FifoError {
    /// Start, size or a pointer isn't a multiple of 32 bytes.
    Unaligned,
    /// The size is less than [`FIFO_MIN_SIZE`].
    TooSmall,
    /// A pointer is outside of the FIFO.
    OutOfRange,
}

impl fmt::Display for FifoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unaligned => "FIFO addresses have to be multiples of 32",
            Self::TooSmall => "a FIFO needs at least 64 KiB",
            Self::OutOfRange => "the pointer is outside of the FIFO",
        })
    }
}

impl core::error::Error for FifoError {}

/// Describes FIFO memory, its limits and how far it is filled.
#[doc(alias = "GXFifoObj")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FifoObj {
    base: PhysAddr,
    size: u32,
    hi_mark: u32,
    lo_mark: u32,
    rd_ptr: PhysAddr,
    wt_ptr: PhysAddr,
    count: u32,
    wrapped: bool,
}

impl FifoObj {
    /// Describes an empty FIFO with default limits.
    #[doc(alias = "GX_InitFifoBase")]
    pub fn new(base: PhysAddr, size: u32) -> Result<Self, FifoError> {
        if !base.is_aligned() || !size.is_multiple_of(32) {
            return Err(FifoError::Unaligned);
        }
        if size < FIFO_MIN_SIZE {
            return Err(FifoError::TooSmall);
        }
        Ok(Self {
            base,
            size,
            hi_mark: size - FIFO_HI_WATERMARK,
            lo_mark: (size >> 1) & 0x7fff_ffe0,
            rd_ptr: base,
            wt_ptr: base,
            count: 0,
            wrapped: false,
        })
    }

    /// Sets the fill levels that stop the writing thread and let it go on.
    #[doc(alias = "GX_InitFifoLimits")]
    pub fn set_limits(&mut self, hi_mark: u32, lo_mark: u32) {
        self.hi_mark = hi_mark;
        self.lo_mark = lo_mark;
    }

    /// Sets where the next commands are read from and written to.
    #[doc(alias = "GX_InitFifoPtrs")]
    pub fn set_ptrs(&mut self, rd_ptr: PhysAddr, wt_ptr: PhysAddr) -> Result<(), FifoError> {
        for ptr in [rd_ptr, wt_ptr] {
            if !ptr.is_aligned() {
                return Err(FifoError::Unaligned);
            }
            if ptr < self.base || ptr.get() - self.base.get() >= self.size {
                return Err(FifoError::OutOfRange);
            }
        }
        self.rd_ptr = rd_ptr;
        self.wt_ptr = wt_ptr;
        self.count = self.distance();
        Ok(())
    }

    fn distance(&self) -> u32 {
        let distance = self.wt_ptr.get().wrapping_sub(self.rd_ptr.get());
        if self.wt_ptr < self.rd_ptr {
            distance.wrapping_add(self.size)
        } else {
            distance
        }
    }

    /// Returns the read pointer and the write pointer.
    #[doc(alias = "GX_GetFifoPtrs")]
    pub fn ptrs(&self) -> (PhysAddr, PhysAddr) {
        (self.rd_ptr, self.wt_ptr)
    }

    #[doc(alias = "GX_GetFifoBase")]
    pub fn base(&self) -> PhysAddr {
        self.base
    }

    #[doc(alias = "GX_GetFifoSize")]
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Returns how many bytes wait to be read.
    #[doc(alias = "GX_GetFifoCount")]
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Returns whether the write pointer went past the end and started over.
    #[doc(alias = "GX_GetFifoWrap")]
    pub fn wrapped(&self) -> bool {
        self.wrapped
    }

    /// The hardware wants the address of the last word.
    fn end(&self) -> u32 {
        self.base.get() + self.size - 4
    }

    fn same_memory(&self, other: &Self) -> bool {
        self.base == other.base && self.size == other.size
    }
}

/// Reacts to interrupts of the graphics processor.
///
/// The methods run in interrupt context. `T` identifies the thread that sends commands.
#[doc(
    alias = "GXBreakPtCallback",
    alias = "GXDrawDoneCallback",
    alias = "GXDrawSyncCallback",
    alias = "GX_SetBreakPtCallback",
    alias = "GX_SetDrawDoneCallback",
    alias = "GX_SetDrawSyncCallback"
)]
pub trait GpEvents {
    /// Everything before [`Gx::set_draw_done`] is drawn.
    ///
    /// Has to release [`DrawDoneSignal::wait`].
    fn draw_done(&mut self);

    /// The graphics processor reached the token of a [`Gx::set_draw_sync`].
    fn draw_sync(&mut self, token: u16) {
        let _ = token;
    }

    /// The graphics processor reached the breakpoint, see [`GpFifo::enable_break_pt`].
    fn break_pt(&mut self) {}
}

/// Stops and wakes the thread that sends commands, so that it can't overrun the FIFO.
pub trait GpThread {
    fn suspend(&mut self);
    fn resume(&mut self);
}

/// Lets a thread wait for [`GpEvents::draw_done`].
pub trait DrawDoneSignal {
    /// Forgets earlier events.
    fn arm(&mut self);

    /// Blocks until [`GpEvents::draw_done`] ran after the last [`arm`](Self::arm).
    #[doc(alias = "GX_WaitDrawDone")]
    fn wait(&mut self);
}

/// The FIFO between the processor and the graphics processor.
///
/// The processor writes commands to one [`FifoObj`] and the graphics processor reads them from
/// another. Usually both are the same memory. The hardware then watches the fill level, and `T` is
/// the thread that gets suspended when it runs too full.
///
/// Interrupt handlers use this type too, so keep it behind a lock that masks interrupts.
pub struct GpFifo<T> {
    console: Console,
    cpu: Option<FifoObj>,
    gp: Option<FifoObj>,
    linked: bool,
    redirected: bool,
    control: u16,
    suspended: bool,
    overflows: u32,
    thread: T,
}

const READ_ENABLE: u16 = 1 << 0;
const BREAK_PT: u16 = 1 << 1 | 1 << 5;
const BREAK_PT_INTERRUPT: u16 = 1 << 5;
const OVERFLOW_INTERRUPT: u16 = 1 << 2;
const UNDERFLOW_INTERRUPT: u16 = 1 << 3;
const LINK: u16 = 1 << 4;

impl<T: GpThread> GpFifo<T> {
    /// Uses `fifo` for both sides and sets the defaults for access from the processor. `thread` is
    /// the calling thread.
    ///
    /// Turn the write gather pipe and the interrupts on after this, and create the [`Gx`] context
    /// last.
    ///
    /// # Safety
    ///
    /// See [`set_gp_fifo`](Self::set_gp_fifo).
    #[doc(alias = "GX_Init")]
    #[allow(unsafe_code)]
    pub unsafe fn new(console: Console, regs: &mut impl GpRegs, fifo: &FifoObj, thread: T) -> Self {
        let mut this = Self {
            console,
            cpu: None,
            gp: None,
            linked: false,
            redirected: false,
            control: 0,
            suspended: false,
            overflows: 0,
            thread,
        };
        // SAFETY: the caller sets the memory aside for this FIFO.
        unsafe {
            this.set_cpu_fifo(regs, fifo);
            this.set_gp_fifo(regs, fifo);
        }
        regs.set_pe(PeReg::Interrupt, 0x0f);
        regs.set_cp(CpReg::PerfSelect, 0);

        regs.poke_color_update(true);
        regs.poke_alpha_update(true);
        regs.poke_dither(false);
        regs.poke_blend_mode(
            BlendMode::None,
            SrcFactor::Zero,
            DstFactor::One,
            LogicOp::Set,
        );
        regs.poke_alpha_mode(Compare::Always, 0);
        regs.poke_alpha_read(AlphaRead::Ff);
        regs.poke_dst_alpha(None);
        regs.poke_z_mode(true, Compare::Always, true);
        regs.clear_gp_metric();
        this
    }

    fn set_control(&mut self, regs: &mut impl GpRegs, clear: u16, set: u16) {
        self.control = self.control & !clear | set;
        regs.set_cp(CpReg::Control, self.control);
    }

    fn link(&mut self, regs: &mut impl GpRegs, on: bool) {
        self.set_control(regs, LINK, if on { LINK } else { 0 });
    }

    fn enable_interrupts(&mut self, regs: &mut impl GpRegs, which: u16) {
        self.set_control(regs, OVERFLOW_INTERRUPT | UNDERFLOW_INTERRUPT, which);
    }

    fn write_cpu_ptrs(regs: &mut impl GpRegs, fifo: &FifoObj) {
        regs.set_pi(PiReg::FifoBase, fifo.base.get());
        regs.set_pi(PiReg::FifoEnd, fifo.end());
        regs.set_pi(PiReg::FifoWritePtr, fifo.wt_ptr.get() & 0x1fff_ffe0);
    }

    fn write_gp_ptrs(regs: &mut impl GpRegs, fifo: &FifoObj) {
        regs.set_cp32(CpReg::DISTANCE, fifo.count);
        regs.set_cp32(CpReg::WRITE_PTR, fifo.wt_ptr.get());
        regs.set_cp32(CpReg::READ_PTR, fifo.rd_ptr.get());
        regs.sync();
    }

    fn is_shared(&self) -> bool {
        matches!((&self.cpu, &self.gp), (Some(cpu), Some(gp)) if cpu.same_memory(gp))
    }

    /// Sets the FIFO that the processor writes to.
    ///
    /// # Safety
    ///
    /// The memory must not be used for anything else until another FIFO is set and all commands
    /// are done.
    #[doc(alias = "GX_SetCPUFifo")]
    #[allow(unsafe_code)]
    pub unsafe fn set_cpu_fifo(&mut self, regs: &mut impl GpRegs, fifo: &FifoObj) {
        self.cpu = Some(*fifo);
        if self.is_shared() {
            self.linked = true;
            Self::write_cpu_ptrs(regs, fifo);
            regs.set_cp(CpReg::Clear, 3);
            self.enable_interrupts(regs, OVERFLOW_INTERRUPT);
            self.link(regs, true);
            return;
        }
        if self.linked {
            self.link(regs, false);
            self.linked = false;
        }
        self.enable_interrupts(regs, 0);
        Self::write_cpu_ptrs(regs, fifo);
        regs.sync();
    }

    /// Takes the FIFO away from the processor. Doesn't touch the hardware.
    pub fn detach_cpu_fifo(&mut self) {
        self.cpu = None;
        self.linked = false;
    }

    /// Returns the FIFO that the processor writes to, with its current pointers.
    #[doc(alias = "GX_GetCPUFifo")]
    pub fn cpu_fifo<F: FifoSink>(&mut self, regs: &impl GpRegs, gx: &mut Gx<F>) -> Option<FifoObj> {
        self.cpu?;
        gx.flush();
        self.save(regs);
        self.cpu
    }

    /// Sets the FIFO that the graphics processor reads from, and starts it.
    ///
    /// # Safety
    ///
    /// The memory must not be used for anything else until another FIFO is set and all commands
    /// are done. What lies between its pointers has to be whole commands, which is the case for an
    /// empty FIFO and for the result of [`cpu_fifo`](Self::cpu_fifo) as long as nothing else was
    /// written to the memory.
    #[doc(alias = "GX_SetGPFifo")]
    #[allow(unsafe_code)]
    pub unsafe fn set_gp_fifo(&mut self, regs: &mut impl GpRegs, fifo: &FifoObj) {
        self.set_control(regs, READ_ENABLE, 0);
        self.enable_interrupts(regs, 0);
        self.gp = Some(*fifo);

        regs.set_cp32(CpReg::FIFO_BASE, fifo.base.get());
        regs.set_cp32(CpReg::FIFO_END, fifo.end());
        regs.set_cp32(CpReg::HIGH_WATERMARK, fifo.hi_mark);
        regs.set_cp32(CpReg::LOW_WATERMARK, fifo.lo_mark);
        Self::write_gp_ptrs(regs, fifo);

        self.linked = self.is_shared();
        self.enable_interrupts(regs, if self.linked { OVERFLOW_INTERRUPT } else { 0 });
        self.link(regs, self.linked);
        regs.set_cp(CpReg::Clear, 3);
        self.set_control(regs, 0, READ_ENABLE);
    }

    /// Stops the graphics processor and takes its FIFO away.
    pub fn detach_gp_fifo(&mut self, regs: &mut impl GpRegs) {
        self.set_control(regs, READ_ENABLE, 0);
        self.enable_interrupts(regs, 0);
        self.gp = None;
        self.linked = false;
        self.link(regs, false);
    }

    /// Returns the FIFO that the graphics processor reads from, with its current pointers.
    #[doc(alias = "GX_GetGPFifo")]
    pub fn gp_fifo(&mut self, regs: &impl GpRegs) -> Option<FifoObj> {
        self.gp?;
        self.save(regs);
        self.gp
    }

    /// Reads the pointers back from the hardware.
    fn save(&mut self, regs: &impl GpRegs) {
        if let Some(cpu) = &mut self.cpu {
            let ptr = regs.pi(PiReg::FifoWritePtr);
            cpu.wt_ptr = PhysAddr::new(ptr & 0x1fff_ffe0);
            cpu.wrapped = ptr & 0x2000_0000 != 0;
        }
        if let Some(gp) = &mut self.gp {
            gp.rd_ptr = PhysAddr::new(regs.cp32(CpReg::READ_PTR));
            gp.count = regs.cp32(CpReg::DISTANCE);
        }
        match (&mut self.cpu, &mut self.gp) {
            (Some(cpu), Some(gp)) if self.linked => {
                cpu.rd_ptr = gp.rd_ptr;
                cpu.count = gp.count;
                gp.wt_ptr = cpu.wt_ptr;
            }
            (Some(cpu), _) => cpu.count = cpu.distance(),
            _ => {}
        }
    }

    /// Returns how often the writing thread had to wait for the graphics processor.
    #[doc(alias = "GX_GetOverflowCount")]
    pub fn overflow_count(&self) -> u32 {
        self.overflows
    }

    /// Sets the overflow count to zero and returns the old value.
    #[doc(alias = "GX_ResetOverflowCount")]
    pub fn reset_overflow_count(&mut self) -> u32 {
        core::mem::take(&mut self.overflows)
    }

    /// Returns the thread that gets suspended when the FIFO runs full.
    #[doc(alias = "GX_GetCurrentGXThread")]
    pub fn thread(&self) -> &T {
        &self.thread
    }

    /// Makes another thread the one that gets suspended. Returns the previous one.
    ///
    /// Only the thread that sends commands may be set here.
    #[doc(alias = "GX_SetCurrentGXThread")]
    pub fn set_thread(&mut self, thread: T) -> T {
        core::mem::replace(&mut self.thread, thread)
    }

    /// Sends what goes through the write gather pipe to `dest` instead of the FIFO.
    ///
    /// # Safety
    ///
    /// Everything written to the pipe lands at `dest`, in blocks of 32 bytes. The memory there has
    /// to be set aside for that until
    /// [`restore_write_gather_pipe`](Self::restore_write_gather_pipe).
    #[doc(alias = "GX_RedirectWriteGatherPipe")]
    #[allow(unsafe_code)]
    pub unsafe fn redirect_write_gather_pipe<F: FifoSink>(
        &mut self,
        regs: &mut impl GpRegs,
        gx: &mut Gx<F>,
        dest: PhysAddr,
    ) {
        gx.flush();
        regs.reset_write_gather_pipe();
        if self.linked {
            self.link(regs, false);
            self.enable_interrupts(regs, 0);
        }
        if let Some(cpu) = &mut self.cpu {
            let ptr = regs.pi(PiReg::FifoWritePtr);
            cpu.wt_ptr = PhysAddr::new(ptr & !0x0400_0000 & 0x1fff_ffe0);
        }
        regs.set_pi(PiReg::FifoBase, 0);
        regs.set_pi(PiReg::FifoEnd, 0x0400_0000);
        regs.set_pi(PiReg::FifoWritePtr, dest.get() & 0x3bff_ffe0);
        regs.sync();
        self.redirected = true;
    }

    /// Ends [`redirect_write_gather_pipe`](Self::redirect_write_gather_pipe).
    ///
    /// Fills up the last block with zeros. A data size that is a multiple of 32 leads to a block
    /// of zeros after the data.
    #[doc(alias = "GX_RestoreWriteGatherPipe")]
    pub fn restore_write_gather_pipe<F: FifoSink>(
        &mut self,
        regs: &mut impl GpRegs,
        gx: &mut Gx<F>,
    ) {
        if !core::mem::take(&mut self.redirected) {
            return;
        }
        gx.nops();
        regs.sync();
        regs.reset_write_gather_pipe();
        if let Some(cpu) = &self.cpu {
            Self::write_cpu_ptrs(regs, cpu);
        }
        if self.linked {
            regs.set_cp(CpReg::Clear, 3);
            self.enable_interrupts(regs, OVERFLOW_INTERRUPT);
            self.link(regs, true);
        }
    }

    /// Stops the graphics processor when it reaches `ptr`, and calls [`GpEvents::break_pt`].
    #[doc(alias = "GX_EnableBreakPt")]
    pub fn enable_break_pt(&mut self, regs: &mut impl GpRegs, ptr: PhysAddr) {
        self.set_control(regs, READ_ENABLE, 0);
        regs.set_cp32(CpReg::BREAK_PT, ptr.get());
        self.set_control(regs, 0, BREAK_PT);
        self.set_control(regs, 0, READ_ENABLE);
    }

    /// Lets the graphics processor go on after a breakpoint.
    #[doc(alias = "GX_DisableBreakPt")]
    pub fn disable_break_pt(&mut self, regs: &mut impl GpRegs) {
        self.set_control(regs, BREAK_PT, 0);
    }

    /// Resets the graphics processor and drops all commands that it didn't run yet.
    ///
    /// Registers keep unknown values if their commands got dropped. Vertex descriptors and formats
    /// are sent again.
    #[doc(alias = "GX_AbortFrame")]
    pub fn abort_frame<F: FifoSink>(&mut self, regs: &mut impl GpRegs, gx: &mut Gx<F>) {
        // Pushes a partial command out of the pipe, it must not end up at the new start.
        gx.finish_primitive();
        gx.nops();
        self.reset(regs);
        if self.gp.is_none() {
            return;
        }
        self.drop_commands(regs);
        if self.console == Console::Wii {
            gx.init_rev_bits();
            gx.st.dirty = 0;
            gx.flush();
        }
        gx.st.vat_dirty = 0xff;
        gx.st.dirty |= dirty::VCD | dirty::VAT;
    }

    /// Stops the graphics processor for good and drops all commands, so that the FIFO memory can be
    /// used for something else.
    pub fn stop(&mut self, regs: &mut impl GpRegs) {
        self.reset(regs);
        self.detach_gp_fifo(regs);
        self.detach_cpu_fifo();
    }

    #[doc(alias = "__GX_Abort")]
    fn reset(&self, regs: &mut impl GpRegs) {
        if self.console == Console::Wii && self.gp.is_some() {
            wait_for_pixel_engine(regs);
        }
        regs.set_pi(PiReg::GpReset, 1);
        regs.delay(50);
        regs.set_pi(PiReg::GpReset, 0);
        regs.delay(5);
    }

    fn drop_commands(&mut self, regs: &mut impl GpRegs) {
        let Some(gp) = &mut self.gp else { return };
        gp.rd_ptr = gp.wt_ptr;
        gp.count = 0;
        let gp = *gp;
        self.set_control(regs, READ_ENABLE, 0);
        self.enable_interrupts(regs, 0);
        Self::write_gp_ptrs(regs, &gp);
        if let Some(cpu) = self.cpu.as_mut().filter(|_| self.linked) {
            cpu.rd_ptr = gp.rd_ptr;
            cpu.wt_ptr = gp.wt_ptr;
            cpu.count = 0;
            regs.set_pi(PiReg::FifoWritePtr, field(gp.wt_ptr.get(), 0, 29));
            self.enable_interrupts(regs, OVERFLOW_INTERRUPT);
            self.link(regs, true);
        }
        self.set_control(regs, BREAK_PT, 0);
        regs.set_cp(CpReg::Clear, 3);
        self.set_control(regs, 0, READ_ENABLE);
    }

    /// Handles the command processor's interrupt.
    pub fn handle_interrupt(&mut self, regs: &mut impl GpRegs, events: &mut impl GpEvents) {
        // Drops interrupts whose cause is gone. The others stay pending.
        regs.set_cp(CpReg::Clear, 3);
        let status = regs.gp_status();
        if status.under_low {
            if self.suspended {
                self.suspended = false;
                self.thread.resume();
                self.enable_interrupts(regs, OVERFLOW_INTERRUPT);
            }
        } else if status.over_high && !self.suspended {
            self.suspended = true;
            self.overflows += 1;
            self.enable_interrupts(regs, UNDERFLOW_INTERRUPT);
            self.thread.suspend();
        }
        if status.breakpoint && self.control & BREAK_PT_INTERRUPT != 0 {
            self.set_control(regs, BREAK_PT_INTERRUPT, 0);
            events.break_pt();
        }
    }
}

/// Reads how many memory requests the pixel engine made.
fn pixel_engine_requests(regs: &impl GpRegs) -> u32 {
    let mut high = regs.mi(MiReg::PixelEngineHi);
    loop {
        let low = regs.mi(MiReg::PixelEngineLo);
        let again = regs.mi(MiReg::PixelEngineHi);
        if again == high {
            return u32::from(high) << 16 | u32::from(low);
        }
        high = again;
    }
}

/// Waits until the pixel engine stops accessing memory.
fn wait_for_pixel_engine(regs: &mut impl GpRegs) {
    let mut count = pixel_engine_requests(regs);
    loop {
        regs.delay(8);
        let next = pixel_engine_requests(regs);
        if next == count {
            return;
        }
        count = next;
    }
}
