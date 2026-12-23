// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Memory map and conversions between physical and virtual addresses.

/// Physical address of the 24 MB main memory.
pub const MEM1: u32 = 0x0000_0000;
/// Physical address of the embedded framebuffer.
pub const EFB: u32 = 0x0800_0000;
pub const IO_CP: u32 = 0x0c00_0000;
pub const IO_PE: u32 = 0x0c00_1000;
pub const IO_VI: u32 = 0x0c00_2000;
pub const IO_PI: u32 = 0x0c00_3000;
pub const IO_MI: u32 = 0x0c00_4000;
pub const IO_DSP: u32 = 0x0c00_5000;
/// Block that holds DI, SI, EXI and AI. The Wii moved it, and also placed the
/// registers for talking to the I/O processor at its start.
pub const IO_PPC: u32 = if cfg!(feature = "wii") {
    0x0d00_0000
} else {
    0x0c00_0000
};
pub const IO_DI: u32 = IO_PPC | 0x6000;
pub const IO_SI: u32 = IO_PPC | 0x6400;
pub const IO_EXI: u32 = IO_PPC | 0x6800;
pub const IO_AI: u32 = IO_PPC | 0x6c00;
/// Registers of the chip around the I/O processor of the Wii that programs may use.
#[cfg(feature = "wii")]
pub const IO_HOLLYWOOD_PPC: u32 = 0x0d80_0000;
/// Physical address of the write gather pipe.
pub const WGPIPE: u32 = 0x0c00_8000;

pub const MEM1_SIZE: u32 = 0x0180_0000;
/// Physical address of the 64 MB of external memory on the Wii.
pub const MEM2: u32 = 0x1000_0000;
pub const MEM2_SIZE: u32 = 0x0400_0000;

/// Base of the cached mapping (`K0`).
pub const CACHED: u32 = 0x8000_0000;
/// Base of the uncached mapping (`K1`).
pub const UNCACHED: u32 = 0xc000_0000;

/// Start of the low memory globals.
pub const LOW_MEM: u32 = 0x8000_0000;
/// First exception vector.
pub const EXCEPTION_VECTORS: u32 = 0x8000_0100;
/// Return stub of the homebrew loader.
pub const BOOTSTUB: u32 = 0x8000_1800;
pub const BOOTSTUB_SIZE: u32 = 0x1800;
pub const LOW_MEM2: u32 = 0x8000_3000;
/// Wii part of the low memory globals.
pub const RVL_LOW_MEM: u32 = 0x8000_3100;
/// Lowest address an application may load at.
pub const APP_AREA: u32 = if cfg!(feature = "wii") {
    0x8000_3f00
} else {
    0x8000_3100
};
pub const APP_AREA_SIZE: u32 = LOADER_AREA - APP_AREA;
pub const APPLOADER_AREA: u32 = 0x8120_0000;
pub const APPLOADER_AREA_SIZE: u32 = 0x10_0000;
pub const LOADER_AREA: u32 = if cfg!(feature = "wii") {
    0x8133_0000
} else {
    0x8130_0000
};
pub const LOADER_AREA_SIZE: u32 = FST_AREA - LOADER_AREA;
pub const FST_AREA: u32 = 0x8170_0000;
pub const FST_AREA_SIZE: u32 = 0x10_0000;

/// Address of a physical location in the cached mapping.
#[doc(alias = "MM_CACHED")]
pub const fn cached(phys: u32) -> u32 {
    phys | CACHED
}

/// Address of a physical location in the uncached mapping.
#[doc(alias = "MM_UNCACHED")]
pub const fn uncached(phys: u32) -> u32 {
    phys | UNCACHED
}

/// Physical address behind a cached or uncached virtual address.
#[doc(alias = "MEM_VIRTUAL_TO_PHYSICAL")]
pub const fn virtual_to_physical(addr: u32) -> u32 {
    addr & !0xc000_0000
}

#[doc(alias = "MEM_PHYSICAL_TO_K0")]
pub const fn physical_to_k0(phys: u32) -> u32 {
    phys.wrapping_add(CACHED)
}

#[doc(alias = "MEM_PHYSICAL_TO_K1")]
pub const fn physical_to_k1(phys: u32) -> u32 {
    phys.wrapping_add(UNCACHED)
}

#[doc(alias = "MEM_K0_TO_PHYSICAL")]
pub const fn k0_to_physical(addr: u32) -> u32 {
    addr.wrapping_sub(CACHED)
}

#[doc(alias = "MEM_K1_TO_PHYSICAL")]
pub const fn k1_to_physical(addr: u32) -> u32 {
    addr.wrapping_sub(UNCACHED)
}

#[doc(alias = "MEM_K0_TO_K1")]
pub const fn k0_to_k1(addr: u32) -> u32 {
    addr.wrapping_add(UNCACHED - CACHED)
}

#[doc(alias = "MEM_K1_TO_K0")]
pub const fn k1_to_k0(addr: u32) -> u32 {
    addr.wrapping_sub(UNCACHED - CACHED)
}

/// Physical address of a value in memory, as devices expect it.
///
/// Off the console this is the low part of the host address, which is only good
/// for comparing.
pub fn physical_address<T: ?Sized>(ptr: *const T) -> u32 {
    virtual_to_physical(ptr.cast::<u8>().addr() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_conversions_round_trip() {
        assert_eq!(physical_to_k0(0x1234), 0x8000_1234);
        assert_eq!(k0_to_k1(0x8000_1234), 0xc000_1234);
        assert_eq!(k1_to_k0(0xd000_1234), 0x9000_1234);
        assert_eq!(k0_to_physical(0x9000_1234), 0x1000_1234);
        assert_eq!(k1_to_physical(0xd000_1234), 0x1000_1234);
        assert_eq!(virtual_to_physical(0xc000_1234), 0x1234);
        assert_eq!(virtual_to_physical(0x9000_1234), 0x1000_1234);
    }

    #[test]
    fn areas_are_contiguous() {
        assert_eq!(APP_AREA + APP_AREA_SIZE, LOADER_AREA);
        assert_eq!(LOADER_AREA + LOADER_AREA_SIZE, FST_AREA);
        assert_eq!(FST_AREA + FST_AREA_SIZE, cached(MEM1_SIZE));
    }
}
