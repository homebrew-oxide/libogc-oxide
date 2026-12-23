// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! External interrupts: which device raised one, masks and handlers.

use bitflags::bitflags;

use crate::interrupt::{IrqCell, disable};
use crate::mem;
use crate::mmio::Reg;

/// Sources of external interrupts, in the order in which they are served.
#[doc(alias = "KIrqId")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Irq {
    PiError,
    PiDebug,
    Mem0,
    Mem1,
    Mem2,
    Mem3,
    MemAddress,
    /// Reset button.
    PiResetSwitch,
    PiVi,
    PiPeToken,
    PiPeFinish,
    /// High speed port.
    PiHsp,
    DspAram,
    DspDsp,
    Ai,
    Exi0Exi,
    Exi0Tc,
    Exi0Ext,
    Exi1Exi,
    Exi1Tc,
    Exi1Ext,
    Exi2Exi,
    Exi2Tc,
    PiSi,
    PiDi,
    DspAi,
    PiCp,
    /// I/O processor of the Wii.
    PiAcr,
}

impl Irq {
    pub const COUNT: usize = 28;

    const ALL: [Self; Self::COUNT] = [
        Self::PiError,
        Self::PiDebug,
        Self::Mem0,
        Self::Mem1,
        Self::Mem2,
        Self::Mem3,
        Self::MemAddress,
        Self::PiResetSwitch,
        Self::PiVi,
        Self::PiPeToken,
        Self::PiPeFinish,
        Self::PiHsp,
        Self::DspAram,
        Self::DspDsp,
        Self::Ai,
        Self::Exi0Exi,
        Self::Exi0Tc,
        Self::Exi0Ext,
        Self::Exi1Exi,
        Self::Exi1Tc,
        Self::Exi1Ext,
        Self::Exi2Exi,
        Self::Exi2Tc,
        Self::PiSi,
        Self::PiDi,
        Self::DspAi,
        Self::PiCp,
        Self::PiAcr,
    ];

    /// Mask with only this interrupt.
    #[doc(alias = "IRQMASK")]
    pub const fn mask(self) -> IrqMask {
        IrqMask::from_bits_retain(crate::spr::bit(self as u32))
    }

    /// Number of the EXI channel that raises this interrupt.
    pub const fn exi_channel(self) -> Option<usize> {
        match self {
            Self::Exi0Exi | Self::Exi0Tc | Self::Exi0Ext => Some(0),
            Self::Exi1Exi | Self::Exi1Tc | Self::Exi1Ext => Some(1),
            Self::Exi2Exi | Self::Exi2Tc => Some(2),
            _ => None,
        }
    }
}

bitflags! {
    /// Set of interrupts.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct IrqMask: u32 {
        const PI_ERROR = Irq::PiError.mask().bits();
        const PI_DEBUG = Irq::PiDebug.mask().bits();
        const MEM0 = Irq::Mem0.mask().bits();
        const MEM1 = Irq::Mem1.mask().bits();
        const MEM2 = Irq::Mem2.mask().bits();
        const MEM3 = Irq::Mem3.mask().bits();
        const MEM_ADDRESS = Irq::MemAddress.mask().bits();
        const MEM = 0x1f << 25;
        const PI_RESET_SWITCH = Irq::PiResetSwitch.mask().bits();
        const PI_VI = Irq::PiVi.mask().bits();
        const PI_PE_TOKEN = Irq::PiPeToken.mask().bits();
        const PI_PE_FINISH = Irq::PiPeFinish.mask().bits();
        const PI_HSP = Irq::PiHsp.mask().bits();
        const DSP_ARAM = Irq::DspAram.mask().bits();
        const DSP_DSP = Irq::DspDsp.mask().bits();
        const DSP_AI = Irq::DspAi.mask().bits();
        const DSP = Self::DSP_ARAM.bits() | Self::DSP_DSP.bits() | Self::DSP_AI.bits();
        const AI = Irq::Ai.mask().bits();
        const EXI0_EXI = Irq::Exi0Exi.mask().bits();
        const EXI0_TC = Irq::Exi0Tc.mask().bits();
        const EXI0_EXT = Irq::Exi0Ext.mask().bits();
        const EXI0 = Self::EXI0_EXI.bits() | Self::EXI0_TC.bits() | Self::EXI0_EXT.bits();
        const EXI1_EXI = Irq::Exi1Exi.mask().bits();
        const EXI1_TC = Irq::Exi1Tc.mask().bits();
        const EXI1_EXT = Irq::Exi1Ext.mask().bits();
        const EXI1 = Self::EXI1_EXI.bits() | Self::EXI1_TC.bits() | Self::EXI1_EXT.bits();
        const EXI2_EXI = Irq::Exi2Exi.mask().bits();
        const EXI2_TC = Irq::Exi2Tc.mask().bits();
        const EXI2 = Self::EXI2_EXI.bits() | Self::EXI2_TC.bits();
        const EXI = Self::EXI0.bits() | Self::EXI1.bits() | Self::EXI2.bits();
        const PI_SI = Irq::PiSi.mask().bits();
        const PI_DI = Irq::PiDi.mask().bits();
        const PI_CP = Irq::PiCp.mask().bits();
        const PI_ACR = Irq::PiAcr.mask().bits();
        const PI = Self::PI_ERROR.bits() | Self::PI_DEBUG.bits() | Self::PI_RESET_SWITCH.bits()
            | Self::PI_VI.bits() | Self::PI_PE_TOKEN.bits() | Self::PI_PE_FINISH.bits()
            | Self::PI_HSP.bits() | Self::PI_SI.bits() | Self::PI_DI.bits() | Self::PI_CP.bits()
            | if cfg!(feature = "wii") { Self::PI_ACR.bits() } else { 0 };
    }
}

// SAFETY: these are the cause and mask registers of the
// devices. Writing them only acknowledges or masks interrupts, apart from control
// bits that are written back unchanged.
const PI_CAUSE: Reg<u32> = unsafe { Reg::new(mem::IO_PI) };
// SAFETY: see above.
const PI_MASK: Reg<u32> = unsafe { Reg::new(mem::IO_PI + 4) };
// SAFETY: see above.
const MI_MASK: Reg<u16> = unsafe { Reg::new(mem::IO_MI + 0x1c) };
// SAFETY: see above.
const MI_CAUSE: Reg<u16> = unsafe { Reg::new(mem::IO_MI + 0x1e) };
// SAFETY: see above.
const DSP_CONTROL: Reg<u16> = unsafe { Reg::new(mem::IO_DSP + 0x0a) };
// SAFETY: see above.
const AI_CONTROL: Reg<u32> = unsafe { Reg::new(mem::IO_AI) };
const EXI_STATUS: [Reg<u32>; 3] = [
    // SAFETY: see above.
    unsafe { Reg::new(mem::IO_EXI) },
    // SAFETY: see above.
    unsafe { Reg::new(mem::IO_EXI + 0x14) },
    // SAFETY: see above.
    unsafe { Reg::new(mem::IO_EXI + 0x28) },
];

/// Cause and mask registers, read at one moment.
#[derive(Clone, Copy, Default)]
struct Pending {
    pi: u32,
    mi: u32,
    dsp: u32,
    ai: u32,
    exi: [u32; 3],
}

impl Pending {
    /// Reads the registers of the devices that the processor interface names.
    fn read() -> Self {
        let pi = PI_CAUSE.read() & PI_MASK.read();
        let when = |bit: u32, read: &dyn Fn() -> u32| if pi & 1 << bit != 0 { read() } else { 0 };
        Self {
            pi,
            mi: when(7, &|| u32::from(MI_MASK.read() & MI_CAUSE.read())),
            dsp: when(6, &|| u32::from(DSP_CONTROL.read())),
            ai: when(5, &|| AI_CONTROL.read()),
            exi: core::array::from_fn(|i| when(4, &|| EXI_STATUS[i].read())),
        }
    }

    /// Picks the interrupt to serve first.
    fn cause(&self) -> Option<Irq> {
        let pi = |bit: u32| self.pi & 1 << bit != 0;

        if pi(0) {
            return Some(Irq::PiError);
        }
        if pi(12) {
            return Some(Irq::PiDebug);
        }
        if pi(7) && self.mi & 0x1f != 0 {
            return Some(Irq::ALL[Irq::Mem0 as usize + self.mi.trailing_zeros() as usize]);
        }
        for (bit, irq) in [
            (1, Irq::PiResetSwitch),
            (8, Irq::PiVi),
            (9, Irq::PiPeToken),
            (10, Irq::PiPeFinish),
            (13, Irq::PiHsp),
        ] {
            if pi(bit) {
                return Some(irq);
            }
        }

        // In the device registers each flag sits next to its mask.
        let dsp = if pi(6) { self.dsp & self.dsp >> 1 } else { 0 };
        if dsp & 1 << 5 != 0 {
            return Some(Irq::DspAram);
        }
        if dsp & 1 << 7 != 0 {
            return Some(Irq::DspDsp);
        }
        if pi(5) && self.ai & self.ai << 1 & 1 << 3 != 0 {
            return Some(Irq::Ai);
        }
        if pi(4) {
            for (channel, first) in [Irq::Exi0Exi, Irq::Exi1Exi, Irq::Exi2Exi]
                .into_iter()
                .enumerate()
            {
                let status = self.exi[channel] & self.exi[channel] << 1;
                let line = [1, 3, 11]
                    .into_iter()
                    .position(|bit| status & 1 << bit != 0);
                // The third channel has no external line.
                match line {
                    Some(line) if channel < 2 || line < 2 => {
                        return Some(Irq::ALL[first as usize + line]);
                    }
                    _ => {}
                }
            }
        }
        if pi(3) {
            return Some(Irq::PiSi);
        }
        if pi(2) {
            return Some(Irq::PiDi);
        }
        if dsp & 1 << 3 != 0 {
            return Some(Irq::DspAi);
        }
        if pi(11) {
            return Some(Irq::PiCp);
        }
        if cfg!(feature = "wii") && pi(14) {
            return Some(Irq::PiAcr);
        }
        None
    }
}

fn encode(mask: IrqMask, bits: &[(IrqMask, u32)]) -> u32 {
    bits.iter()
        .filter(|(irq, _)| mask.contains(*irq))
        .fold(0, |acc, (_, bit)| acc | 1 << bit)
}

const DSP_BITS: [(IrqMask, u32); 3] = [
    (IrqMask::DSP_ARAM, 6),
    (IrqMask::DSP_DSP, 8),
    (IrqMask::DSP_AI, 4),
];
const EXI_BITS: [&[(IrqMask, u32)]; 3] = [
    &[
        (IrqMask::EXI0_EXI, 0),
        (IrqMask::EXI0_TC, 2),
        (IrqMask::EXI0_EXT, 10),
    ],
    &[
        (IrqMask::EXI1_EXI, 0),
        (IrqMask::EXI1_TC, 2),
        (IrqMask::EXI1_EXT, 10),
    ],
    &[(IrqMask::EXI2_EXI, 0), (IrqMask::EXI2_TC, 2)],
];
const PI_BITS: &[(IrqMask, u32)] = &[
    (IrqMask::PI_ERROR, 0),
    (IrqMask::PI_DEBUG, 12),
    (IrqMask::PI_RESET_SWITCH, 1),
    (IrqMask::PI_VI, 8),
    (IrqMask::PI_PE_TOKEN, 9),
    (IrqMask::PI_PE_FINISH, 10),
    (IrqMask::PI_HSP, 13),
    (IrqMask::PI_SI, 3),
    (IrqMask::PI_DI, 2),
    (IrqMask::PI_CP, 11),
    #[cfg(feature = "wii")]
    (IrqMask::PI_ACR, 14),
];
/// Acknowledge bits in the status registers, which a read-modify-write must not
/// set by accident.
const EXI_ACK: [u32; 3] = [0x280a, 0x080a, 0x000a];

fn encode_mem(mask: IrqMask) -> u16 {
    // Bit order is reversed between the mask type and the register.
    ((mask.bits() >> 25 & 0x1f).reverse_bits() >> 27) as u16
}

fn modify(clear: IrqMask, set: IrqMask) {
    let _guard = disable();
    let changed = clear ^ set;
    let (clear, set) = (clear & changed, set & changed);

    if changed.intersects(IrqMask::MEM) {
        MI_MASK.modify(|v| v & !encode_mem(clear) | encode_mem(set));
    }
    if changed.intersects(IrqMask::DSP) {
        let (clear, set) = (
            encode(clear, &DSP_BITS) as u16,
            encode(set, &DSP_BITS) as u16,
        );
        DSP_CONTROL.modify(|v| v & !0xa8 & !clear | set);
    }
    if changed.intersects(IrqMask::AI) {
        let bit = |mask: IrqMask| u32::from(mask.contains(IrqMask::AI)) << 2;
        AI_CONTROL.modify(|v| v & !0x8 & !bit(clear) | bit(set));
    }
    for (channel, all) in [IrqMask::EXI0, IrqMask::EXI1, IrqMask::EXI2]
        .into_iter()
        .enumerate()
    {
        if changed.intersects(all) {
            let bits = EXI_BITS[channel];
            EXI_STATUS[channel]
                .modify(|v| v & !EXI_ACK[channel] & !encode(clear, bits) | encode(set, bits));
        }
    }
    if changed.intersects(IrqMask::PI) {
        PI_MASK.modify(|v| v & !encode(clear, PI_BITS) | encode(set, PI_BITS));
    }
}

/// Lets interrupts through.
#[doc(alias = "KIrqEnable")]
#[doc(alias = "__UnmaskIrq")]
pub fn enable(mask: IrqMask) {
    modify(IrqMask::empty(), mask);
}

/// Blocks interrupts.
#[doc(alias = "KIrqDisable")]
#[doc(alias = "__MaskIrq")]
pub fn mask(mask: IrqMask) {
    modify(mask, IrqMask::empty());
}

/// Function that serves an interrupt. It runs with interrupts off, on a stack of
/// its own, and must not block.
#[doc(alias = "KIrqHandlerFn")]
#[doc(alias = "raw_irq_handler_t")]
pub type Handler = fn(Irq);

static HANDLERS: IrqCell<[Option<Handler>; Irq::COUNT]> = IrqCell::new([None; Irq::COUNT]);

/// Current handler of an interrupt.
#[doc(alias = "KIrqGet")]
#[doc(alias = "IRQ_GetHandler")]
pub fn handler(irq: Irq) -> Option<Handler> {
    HANDLERS.with(|h| h[irq as usize])
}

/// Installs or removes a handler and returns the previous one. This does not
/// change the mask.
#[doc(alias = "KIrqSet")]
#[doc(alias = "KIrqClear")]
#[doc(alias = "IRQ_Request")]
#[doc(alias = "IRQ_Free")]
pub fn set_handler(irq: Irq, handler: Option<Handler>) -> Option<Handler> {
    HANDLERS.with(|h| core::mem::replace(&mut h[irq as usize], handler))
}

/// Blocks and acknowledges the interrupts of all devices, then turns interrupts
/// on.
///
/// # Safety
///
/// The exception vectors must be installed, and the running code must be able to
/// deal with interrupts from here on.
#[doc(alias = "KIrqInit")]
pub unsafe fn init() {
    PI_MASK.write(0);
    MI_MASK.write(0);
    DSP_CONTROL.modify(|v| v & !0x1f8);
    AI_CONTROL.modify(|v| v & !0x2c);
    for (status, bits) in EXI_STATUS.iter().zip([0x2c0f, 0x0c0f, 0x000f]) {
        status.modify(|v| v & !bits);
    }
    // The interfaces of MI, DSP, AI and EXI stay on and are masked one level down.
    PI_MASK.write(0xf0);
    // SAFETY: the caller vouches for the vectors.
    unsafe { crate::spr::set_msr(crate::spr::msr() | crate::spr::Msr::EE) };
}

/// Finds and serves the pending interrupt.
pub fn dispatch() {
    if let Some(irq) = Pending::read().cause()
        && let Some(handler) = handler(irq)
    {
        handler(irq);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn causes_follow_priority() {
        let all = Pending {
            pi: 0x7fff,
            mi: 0x1f,
            dsp: 0x1f8,
            ai: 0xc,
            exi: [0xc0f, 0xc0f, 0xf],
        };
        assert_eq!(all.cause(), Some(Irq::PiError));
        assert_eq!(
            Pending {
                pi: 1 << 7,
                mi: 0b10100,
                ..all
            }
            .cause(),
            Some(Irq::Mem2)
        );
        assert_eq!(
            Pending {
                pi: 1 << 7,
                mi: 0,
                ..all
            }
            .cause(),
            None
        );
        assert_eq!(
            Pending {
                pi: 1 << 6 | 1 << 3,
                dsp: 0x18,
                ..all
            }
            .cause(),
            Some(Irq::PiSi)
        );
        assert_eq!(
            Pending {
                pi: 1 << 6,
                dsp: 0x18,
                ..all
            }
            .cause(),
            Some(Irq::DspAi)
        );
        assert_eq!(
            Pending {
                pi: 1 << 6,
                dsp: 0x180,
                ..all
            }
            .cause(),
            Some(Irq::DspDsp)
        );
        assert_eq!(
            Pending {
                pi: 1 << 6,
                dsp: 0x80,
                ..all
            }
            .cause(),
            None
        );
        assert_eq!(Pending { pi: 1 << 5, ..all }.cause(), Some(Irq::Ai));
    }

    #[test]
    fn exi_causes_name_channel_and_line() {
        let exi = |exi| {
            Pending {
                pi: 1 << 4,
                exi,
                ..Pending::default()
            }
            .cause()
        };
        assert_eq!(exi([0xc00, 0, 0]), Some(Irq::Exi0Ext));
        assert_eq!(exi([0, 0xc, 0]), Some(Irq::Exi1Tc));
        assert_eq!(exi([0, 0, 3]), Some(Irq::Exi2Exi));
        assert_eq!(exi([0, 0, 0xc00]), None);
        assert_eq!(exi([0x2, 0, 0]), None);
    }

    #[test]
    fn masks_encode_to_register_bits() {
        assert_eq!(encode(IrqMask::PI_VI | IrqMask::PI_DI, PI_BITS), 0x104);
        assert_eq!(encode(IrqMask::DSP, &DSP_BITS), 0x150);
        assert_eq!(encode_mem(IrqMask::MEM0), 1);
        assert_eq!(encode_mem(IrqMask::MEM_ADDRESS), 0x10);
        assert_eq!(
            IrqMask::MEM,
            IrqMask::MEM0 | IrqMask::MEM1 | IrqMask::MEM2 | IrqMask::MEM3 | IrqMask::MEM_ADDRESS
        );
    }
}
