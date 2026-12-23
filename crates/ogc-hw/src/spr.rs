// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Special purpose registers, the machine state register and barriers.

use bitflags::bitflags;

/// Mask for a bit in PowerPC numbering, where bit 0 is the most significant.
#[doc(alias = "PPCBIT")]
pub const fn bit(n: u32) -> u32 {
    1 << (31 - n)
}

/// Numbers of the special purpose registers.
pub mod num {
    pub const PVR: u32 = 287;
    pub const HID0: u32 = 1008;
    pub const HID1: u32 = 1009;
    pub const HID2: u32 = 920;
    pub const HID4: u32 = 1011;
    pub const IBAT0U: u32 = 528;
    pub const IBAT0L: u32 = 529;
    pub const IBAT1U: u32 = 530;
    pub const IBAT1L: u32 = 531;
    pub const IBAT2U: u32 = 532;
    pub const IBAT2L: u32 = 533;
    pub const IBAT3U: u32 = 534;
    pub const IBAT3L: u32 = 535;
    pub const IBAT4U: u32 = 560;
    pub const IBAT4L: u32 = 561;
    pub const IBAT5U: u32 = 562;
    pub const IBAT5L: u32 = 563;
    pub const IBAT6U: u32 = 564;
    pub const IBAT6L: u32 = 565;
    pub const IBAT7U: u32 = 566;
    pub const IBAT7L: u32 = 567;
    pub const DBAT0U: u32 = 536;
    pub const DBAT0L: u32 = 537;
    pub const DBAT1U: u32 = 538;
    pub const DBAT1L: u32 = 539;
    pub const DBAT2U: u32 = 540;
    pub const DBAT2L: u32 = 541;
    pub const DBAT3U: u32 = 542;
    pub const DBAT3L: u32 = 543;
    pub const DBAT4U: u32 = 568;
    pub const DBAT4L: u32 = 569;
    pub const DBAT5U: u32 = 570;
    pub const DBAT5L: u32 = 571;
    pub const DBAT6U: u32 = 572;
    pub const DBAT6L: u32 = 573;
    pub const DBAT7U: u32 = 574;
    pub const DBAT7L: u32 = 575;
    pub const SDR1: u32 = 25;
    pub const SPRG0: u32 = 272;
    pub const SPRG1: u32 = 273;
    pub const SPRG2: u32 = 274;
    pub const SPRG3: u32 = 275;
    pub const DAR: u32 = 19;
    pub const DSISR: u32 = 18;
    pub const SRR0: u32 = 26;
    pub const SRR1: u32 = 27;
    pub const EAR: u32 = 282;
    pub const DABR: u32 = 1013;
    pub const WPAR: u32 = 921;
    pub const TBL: u32 = 284;
    pub const TBU: u32 = 285;
    pub const L2CR: u32 = 1017;
    pub const DEC: u32 = 22;
    pub const IABR: u32 = 1010;
    pub const DMAL: u32 = 923;
    pub const DMAU: u32 = 922;
    pub const GQR0: u32 = 912;
    pub const GQR1: u32 = 913;
    pub const GQR2: u32 = 914;
    pub const GQR3: u32 = 915;
    pub const GQR4: u32 = 916;
    pub const GQR5: u32 = 917;
    pub const GQR6: u32 = 918;
    pub const GQR7: u32 = 919;
    pub const UPMC1: u32 = 937;
    pub const UPMC2: u32 = 938;
    pub const UPMC3: u32 = 941;
    pub const UPMC4: u32 = 942;
    pub const UMMCR0: u32 = 936;
    pub const UMMCR1: u32 = 940;
    pub const USIA: u32 = 939;
    pub const PMC1: u32 = 953;
    pub const PMC2: u32 = 954;
    pub const PMC3: u32 = 957;
    pub const PMC4: u32 = 958;
    pub const MMCR0: u32 = 952;
    pub const MMCR1: u32 = 956;
    pub const SIA: u32 = 955;
    pub const THRM1: u32 = 1020;
    pub const THRM2: u32 = 1021;
    pub const THRM3: u32 = 1022;
    pub const TDCL: u32 = 1012;
    pub const TDCH: u32 = 1018;
    pub const ICTC: u32 = 1019;
}

bitflags! {
    /// Machine state register.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Msr: u32 {
        const POW = bit(13);
        const ILE = bit(15);
        const EE = bit(16);
        const PR = bit(17);
        const FP = bit(18);
        const ME = bit(19);
        const FE0 = bit(20);
        const SE = bit(21);
        const BE = bit(22);
        const FE1 = bit(23);
        const IP = bit(25);
        const IR = bit(26);
        const DR = bit(27);
        const PM = bit(29);
        const RI = bit(30);
        const LE = bit(31);
        const _ = !0;
    }
}

bitflags! {
    /// Cache and power configuration.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Hid0: u32 {
        const EMCP = bit(0);
        const DBP = bit(1);
        const EBA = bit(2);
        const EBD = bit(3);
        const BCLK = bit(4);
        const ECLK = bit(6);
        const PAR = bit(7);
        const DOZE = bit(8);
        const NAP = bit(9);
        const SLEEP = bit(10);
        const DPM = bit(11);
        const NHR = bit(15);
        const ICE = bit(16);
        const DCE = bit(17);
        const ILOCK = bit(18);
        const DLOCK = bit(19);
        const ICFI = bit(20);
        const DCFI = bit(21);
        const SPD = bit(22);
        const IFEM = bit(23);
        const SGE = bit(24);
        const DCFA = bit(25);
        const BTIC = bit(26);
        const ABE = bit(28);
        const BHT = bit(29);
        const NOOPTI = bit(31);
        const _ = !0;
    }
}

bitflags! {
    /// Paired single, write gather pipe and locked cache configuration.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Hid2: u32 {
        const LSQE = bit(0);
        const WPE = bit(1);
        const PSE = bit(2);
        const LCE = bit(3);
        const DCHERR = bit(8);
        const DNCERR = bit(9);
        const DCMERR = bit(10);
        const DQOERR = bit(11);
        const DCHEE = bit(12);
        const DNCEE = bit(13);
        const DCMEE = bit(14);
        const DQOEE = bit(15);
        const _ = !0;
    }
}

bitflags! {
    /// Broadway configuration, only present on the Wii.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Hid4: u32 {
        const H4A = bit(0);
        const BCO = bit(5);
        const SBE = bit(6);
        const ST0 = bit(7);
        const LPE = bit(8);
        const DBP = bit(9);
        const L2MUM = bit(10);
        const L2CFI = bit(11);
        const _ = !0;
    }
}

bitflags! {
    /// Control of the second level cache.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct L2cr: u32 {
        const L2E = bit(0);
        const L2CE = bit(1);
        const L2DO = bit(9);
        const L2I = bit(10);
        const L2WT = bit(12);
        const L2TS = bit(13);
        const L2IP = bit(31);
        const _ = !0;
    }
}

impl Hid4 {
    /// Fetch mode of the second level cache.
    #[doc(alias = "HID4_L2FM")]
    pub const fn l2_fetch_mode(mode: u32) -> Self {
        Self::from_bits_retain((mode & 3) << 29)
    }

    /// Bus pipeline depth.
    #[doc(alias = "HID4_BPD")]
    pub const fn bus_pipeline_depth(depth: u32) -> Self {
        Self::from_bits_retain((depth & 3) << 27)
    }
}

#[cfg(target_arch = "powerpc")]
mod imp {
    use core::arch::asm;

    #[inline(always)]
    pub fn read<const SPR: u32>() -> u32 {
        let value;
        // SAFETY: reading a special purpose register has no side effects.
        unsafe {
            asm!("mfspr {}, {}", out(reg) value, const SPR, options(nostack, preserves_flags))
        };
        value
    }

    #[inline(always)]
    pub unsafe fn write<const SPR: u32>(value: u32) {
        // SAFETY: the caller vouches for the effect of the new value.
        unsafe {
            asm!("mtspr {}, {}", const SPR, in(reg) value, options(nostack, preserves_flags))
        };
    }

    #[inline(always)]
    pub fn read_msr() -> u32 {
        let value;
        // SAFETY: reading the machine state has no side effects.
        unsafe { asm!("mfmsr {}", out(reg) value, options(nostack, preserves_flags)) };
        value
    }

    #[inline(always)]
    pub unsafe fn write_msr(value: u32) {
        // SAFETY: the caller vouches for the effect of the new value.
        unsafe { asm!("mtmsr {}", in(reg) value, options(nostack, preserves_flags)) };
    }

    #[inline(always)]
    pub fn time_base() -> (u32, u32) {
        let (hi, lo);
        // SAFETY: reading the time base has no side effects.
        unsafe {
            asm!(
                "2: mftbu {hi}",
                "mftb {lo}",
                "mftbu {again}",
                "cmpw {hi}, {again}",
                "bne- 2b",
                hi = out(reg) hi,
                lo = out(reg) lo,
                again = out(reg) _,
                out("cr0") _,
                options(nomem, nostack),
            );
        }
        (hi, lo)
    }

    #[inline(always)]
    pub unsafe fn write_time_base(hi: u32, lo: u32) {
        // SAFETY: the caller vouches for the effect of the new time. The lower
        // half is zeroed first so that it cannot carry into the upper half.
        unsafe {
            asm!("mttbl {zero}", "mttbu {hi}", "mttbl {lo}", zero = in(reg) 0, hi = in(reg) hi, lo = in(reg) lo,
                options(nomem, nostack, preserves_flags));
        }
    }

    macro_rules! barrier {
        ($($(#[$doc:meta])* $name:ident = $op:literal;)*) => {$(
            $(#[$doc])*
            #[inline(always)]
            pub fn $name() {
                // SAFETY: the instruction only orders memory accesses.
                unsafe { asm!($op, options(nostack, preserves_flags)) };
            }
        )*};
    }

    barrier! {
        nop = "nop";
        sync = "sync";
        isync = "isync";
        eieio = "eieio";
        system_call = "sc";
    }
}

/// Register file that stands in for the processor on the host.
#[cfg(not(target_arch = "powerpc"))]
mod imp {
    use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed, compiler_fence};

    static SPRS: [AtomicU32; 1024] = [const { AtomicU32::new(0) }; 1024];
    static TIME_BASE: AtomicU64 = AtomicU64::new(0);

    pub fn read<const SPR: u32>() -> u32 {
        SPRS[SPR as usize].load(Relaxed)
    }

    pub unsafe fn write<const SPR: u32>(value: u32) {
        SPRS[SPR as usize].store(value, Relaxed);
    }

    /// Host tests run several threads at once, so the state is constant: normal
    /// context, with interrupts off.
    pub fn read_msr() -> u32 {
        super::Msr::RI.bits()
    }

    pub unsafe fn write_msr(_value: u32) {}

    /// Advances on every read, so that loops which wait for time to pass end.
    pub fn time_base() -> (u32, u32) {
        let now = TIME_BASE.fetch_add(64, Relaxed);
        ((now >> 32) as u32, now as u32)
    }

    pub unsafe fn write_time_base(hi: u32, lo: u32) {
        TIME_BASE.store(u64::from(hi) << 32 | u64::from(lo), Relaxed);
    }

    macro_rules! barrier {
        ($($name:ident)*) => {$(
            pub fn $name() {
                compiler_fence(core::sync::atomic::Ordering::SeqCst);
            }
        )*};
    }

    barrier!(nop sync isync eieio system_call);
}

/// Reads a special purpose register. See [`num`] for the numbers.
#[doc(alias = "PPCMfspr")]
#[inline(always)]
pub fn read<const SPR: u32>() -> u32 {
    imp::read::<SPR>()
}

/// Writes a special purpose register. See [`num`] for the numbers.
///
/// # Safety
///
/// Many of these registers change address translation, caching or the state that
/// exception handlers rely on. The caller must make sure that running code still
/// works with the new value.
#[doc(alias = "PPCMtspr")]
#[inline(always)]
pub unsafe fn write<const SPR: u32>(value: u32) {
    // SAFETY: forwarded to the caller.
    unsafe { imp::write::<SPR>(value) }
}

/// Reads the machine state register.
#[doc(alias = "PPCMfmsr")]
#[inline(always)]
pub fn msr() -> Msr {
    Msr::from_bits_retain(imp::read_msr())
}

/// Writes the machine state register.
///
/// # Safety
///
/// The new state must keep address translation and the exception handlers in a
/// state that the running code works with.
#[doc(alias = "PPCMtmsr")]
#[inline(always)]
pub unsafe fn set_msr(value: Msr) {
    // SAFETY: forwarded to the caller.
    unsafe { imp::write_msr(value.bits()) }
}

/// Lower half of the time base.
#[doc(alias = "PPCMftb")]
#[doc(alias = "gettick")]
#[inline(always)]
pub fn time_base_low() -> u32 {
    imp::time_base().1
}

/// Upper half of the time base.
#[doc(alias = "PPCMftbu")]
#[inline(always)]
pub fn time_base_high() -> u32 {
    imp::time_base().0
}

/// The 64-bit time base, which counts at a quarter of the bus clock.
#[doc(alias = "PPCGetTickCount")]
#[doc(alias = "gettime")]
#[inline(always)]
pub fn time_base() -> u64 {
    let (hi, lo) = imp::time_base();
    u64::from(hi) << 32 | u64::from(lo)
}

/// Sets the time base. Timers that are already running keep their old target.
#[doc(alias = "settime")]
pub fn set_time_base(value: u64) {
    let _guard = crate::interrupt::disable();
    // SAFETY: the time base only feeds clocks, and with interrupts off nothing
    // reads it between the two halves.
    unsafe { imp::write_time_base((value >> 32) as u32, value as u32) }
}

/// Stops the compiler from moving memory accesses across this point.
#[doc(alias = "PPCCompilerBarrier")]
#[inline(always)]
pub fn compiler_barrier() {
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

#[doc(alias = "PPCNop")]
#[inline(always)]
pub fn nop() {
    imp::nop();
}

/// Waits until earlier memory accesses of this processor are done.
#[doc(alias = "PPCSyncInner")]
#[inline(always)]
pub fn sync() {
    imp::sync();
}

/// Discards prefetched instructions.
#[doc(alias = "PPCIsync")]
#[inline(always)]
pub fn isync() {
    imp::isync();
}

/// Keeps device accesses before and after this point in order.
#[doc(alias = "PPCEieioInner")]
#[inline(always)]
pub fn eieio() {
    imp::eieio();
}

/// Raises the system call exception, whose default handler does a [`full_sync`].
#[doc(alias = "PPCSc")]
#[inline(always)]
pub fn system_call() {
    imp::system_call();
}

/// Waits until earlier writes reached memory, so that other bus masters see them.
#[doc(alias = "PPCSync")]
#[doc(alias = "ppcsync")]
pub fn full_sync() {
    let _guard = crate::interrupt::disable();
    let hid0 = read::<{ num::HID0 }>();
    // SAFETY: address broadcast only makes `sync` wait for the bus. The old value
    // is restored right after.
    unsafe {
        write::<{ num::HID0 }>(hid0 | Hid0::ABE.bits());
        isync();
        sync();
        write::<{ num::HID0 }>(hid0);
    }
    isync();
}

macro_rules! accessors {
    ($($(#[$doc:meta])* $get:ident, $set:ident, $mf:literal, $mt:literal => $num:ident;)*) => {$(
        $(#[$doc])*
        #[doc(alias = $mf)]
        pub fn $get() -> u32 {
            read::<{ num::$num }>()
        }

        /// Counterpart of the getter with the same name.
        #[doc(alias = $mt)]
        pub fn $set(value: u32) {
            // SAFETY: the register only drives the performance counters.
            unsafe { write::<{ num::$num }>(value) }
        }
    )*};
}

accessors! {
    /// Performance monitor control 0.
    mmcr0, set_mmcr0, "mfmmcr0", "mtmmcr0" => MMCR0;
    /// Performance monitor control 1.
    mmcr1, set_mmcr1, "mfmmcr1", "mtmmcr1" => MMCR1;
    /// Performance counter 1.
    pmc1, set_pmc1, "mfpmc1", "mtpmc1" => PMC1;
    /// Performance counter 2.
    pmc2, set_pmc2, "mfpmc2", "mtpmc2" => PMC2;
    /// Performance counter 3.
    pmc3, set_pmc3, "mfpmc3", "mtpmc3" => PMC3;
    /// Performance counter 4.
    pmc4, set_pmc4, "mfpmc4", "mtpmc4" => PMC4;
}

macro_rules! config {
    ($($(#[$doc:meta])* $get:ident, $set:ident, $mf:literal, $mt:literal, $num:ident => $ty:ty, $from:expr, $to:expr;)*) => {$(
        $(#[$doc])*
        #[doc(alias = $mf)]
        pub fn $get() -> $ty {
            $from(read::<{ num::$num }>())
        }

        /// Counterpart of the getter with the same name.
        ///
        /// # Safety
        ///
        /// Same as [`write`].
        #[doc(alias = $mt)]
        pub unsafe fn $set(value: $ty) {
            // SAFETY: forwarded to the caller.
            unsafe { write::<{ num::$num }>($to(value)) }
        }
    )*};
}

config! {
    /// Processor version.
    pvr, set_pvr, "mfpvr", "mtpvr", PVR => u32, core::convert::identity, core::convert::identity;
    /// Decrementer, which raises an exception when it passes zero.
    dec, set_dec, "mfdec", "mtdec", DEC => u32, core::convert::identity, core::convert::identity;
    /// Address of the write gather pipe.
    wpar, set_wpar, "mfwpar", "mtwpar", WPAR => u32, core::convert::identity, core::convert::identity;
    hid0, set_hid0, "mfhid0", "mthid0", HID0 => Hid0, Hid0::from_bits_retain, |v: Hid0| v.bits();
    /// Clock configuration.
    hid1, set_hid1, "mfhid1", "mthid1", HID1 => u32, core::convert::identity, core::convert::identity;
    hid2, set_hid2, "mfhid2", "mthid2", HID2 => Hid2, Hid2::from_bits_retain, |v: Hid2| v.bits();
    hid4, set_hid4, "mfhid4", "mthid4", HID4 => Hid4, Hid4::from_bits_retain, |v: Hid4| v.bits();
    l2cr, set_l2cr, "mfl2cr", "mtl2cr", L2CR => L2cr, L2cr::from_bits_retain, |v: L2cr| v.bits();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_count_from_the_top() {
        assert_eq!(bit(0), 0x8000_0000);
        assert_eq!(Msr::EE.bits(), 0x8000);
        assert_eq!(Msr::RI.bits(), 2);
        assert_eq!(Hid2::PSE.bits() | Hid2::LSQE.bits(), 0xa000_0000);
        assert_eq!(Hid4::l2_fetch_mode(1).bits(), 0x2000_0000);
        assert_eq!(Hid4::bus_pipeline_depth(3).bits(), 0x1800_0000);
    }
}
