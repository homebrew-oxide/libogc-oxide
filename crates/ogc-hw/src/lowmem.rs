// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright fincs, devkitPro

//! Low memory globals that the boot code and other programs share.

use core::marker::PhantomData;

/// Identification at the start of a disc.
#[doc(alias = "EnvDiscId")]
#[doc(alias = "dvddiskid")]
#[doc(alias = "_dvddiskid")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct DiscId {
    pub game_code: [u8; 4],
    pub maker_code: [u8; 2],
    pub disc_number: u8,
    pub version: u8,
    pub streaming: u8,
    pub stream_buffer_size: u8,
    pub reserved: [u8; 14],
    pub wii_magic: u32,
    pub gamecube_magic: u32,
}

impl DiscId {
    /// Reads the first bytes of a disc.
    pub fn from_bytes(bytes: &[u8; 32]) -> Self {
        let word = |at: usize| u32::from_be_bytes(core::array::from_fn(|i| bytes[at + i]));
        Self {
            game_code: core::array::from_fn(|i| bytes[i]),
            maker_code: [bytes[4], bytes[5]],
            disc_number: bytes[6],
            version: bytes[7],
            streaming: bytes[8],
            stream_buffer_size: bytes[9],
            reserved: core::array::from_fn(|i| bytes[10 + i]),
            wii_magic: word(24),
            gamecube_magic: word(28),
        }
    }

    /// The bytes as they are on the disc.
    pub fn to_bytes(&self) -> [u8; 32] {
        let mut bytes = [0; 32];
        bytes[..4].copy_from_slice(&self.game_code);
        bytes[4..6].copy_from_slice(&self.maker_code);
        bytes[6] = self.disc_number;
        bytes[7] = self.version;
        bytes[8] = self.streaming;
        bytes[9] = self.stream_buffer_size;
        bytes[10..24].copy_from_slice(&self.reserved);
        bytes[24..28].copy_from_slice(&self.wii_magic.to_be_bytes());
        bytes[28..].copy_from_slice(&self.gamecube_magic.to_be_bytes());
        bytes
    }
}

/// Location of the program and file table on a disc.
#[doc(alias = "EnvDiscBB2")]
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct DiscBb2 {
    pub dol_offset: u32,
    pub fst_offset: u32,
    pub fst_size: u32,
    pub fst_max_size: u32,
    pub fst_address: u32,
    pub user_offset: u32,
    pub user_size: u32,
    pub reserved: u32,
}

/// Entry of the file table of a disc.
#[doc(alias = "EnvFstEntry")]
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct FstEntry {
    /// Directory flag in the top byte, offset of the name below.
    pub flags_and_name: u32,
    /// File offset, or index of the parent directory.
    pub offset: u32,
    /// File length, or index of the entry after the directory.
    pub length: u32,
}

impl FstEntry {
    pub const fn flags(&self) -> u8 {
        (self.flags_and_name >> 24) as u8
    }

    pub const fn name_offset(&self) -> u32 {
        self.flags_and_name & 0xff_ffff
    }
}

#[doc(alias = "EnvBootInfo")]
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct BootInfo {
    pub disc_id: DiscId,
    pub magic: u32,
    pub version: u32,
    pub physical_memory: u32,
    pub console_type: u32,
    pub arena_lo: u32,
    pub arena_hi: u32,
    pub fst: u32,
    pub fst_max_size: u32,
}

#[doc(alias = "EnvBootInfo2")]
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct BootInfo2 {
    pub debug_monitor_size: u32,
    pub simulated_memory: u32,
    pub arg_offset: u32,
    pub debug_flag: u32,
    pub track_location: u32,
    pub track_size: u32,
    pub country_code: u32,
    pub unknown_1c: u32,
}

/// First 256 bytes of memory.
#[doc(alias = "EnvLowMem")]
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct LowMem {
    pub boot_info: BootInfo,
    pub reserved_40: [u32; 35],
    pub tv_mode: u32,
    pub aram_size: u32,
    pub reserved_d4: [u32; 5],
    pub debug_monitor_size: u32,
    pub debug_monitor: u32,
    pub simulated_memory: u32,
    pub boot_info2: u32,
    pub bus_clock: u32,
    pub core_clock: u32,
}

/// Header of the stub that a homebrew loader leaves behind.
#[doc(alias = "EnvBootstubHeader")]
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct BootstubHeader {
    pub first_instruction: u32,
    pub magic: [u32; 3],
}

impl BootstubHeader {
    /// Whether the header belongs to a stub that programs can return to.
    pub fn is_present(&self) -> bool {
        self.magic
            .windows(2)
            .any(|w| w == [BOOTSTUB_MAGIC1, BOOTSTUB_MAGIC2])
    }
}

/// Globals behind the exception vectors.
#[doc(alias = "EnvLowMem2")]
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct LowMem2 {
    pub reserved_00: [u32; 48],
    pub exi_probe_start_time: [u32; 2],
    pub reserved_c8: [u32; 3],
    pub app_load_size: u32,
    pub system_time: u64,
    pub unknown_e0: u32,
    pub pad4_buttons: u16,
    pub unknown_e6: [u16; 3],
    pub unknown_ec: u32,
    pub unknown_f0: [u32; 4],
}

#[doc(alias = "EnvRvlMemInfo")]
#[derive(Clone, Copy, Debug, Default)]
#[repr(C)]
pub struct RvlMemInfo {
    pub physical_size: u32,
    pub simulated_size: u32,
    pub unknown_08: u32,
    pub arena_lo: u32,
    pub arena_hi: u32,
    pub unknown_14: u32,
}

/// Globals that the I/O processor of the Wii fills in.
#[doc(alias = "EnvRvlLowMem")]
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct RvlLowMem {
    pub mem1: RvlMemInfo,
    pub mem2: RvlMemInfo,
    pub ios_ipc_lo: u32,
    pub ios_ipc_hi: u32,
    pub hollywood_version: u32,
    pub unknown_3c: u32,
    pub ios_version: u32,
    pub ios_build_date: u32,
    pub ios_heap_lo: u32,
    pub ios_heap_hi: u32,
    pub unknown_50: [u32; 2],
    pub gddr_vendor_code: u32,
    pub unknown_5c: [u32; 41],
}

/// Header of a DOL executable.
#[doc(alias = "EnvDolHeader")]
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct DolHeader {
    pub text_offsets: [u32; DOL_TEXT_SECTIONS],
    pub data_offsets: [u32; DOL_DATA_SECTIONS],
    pub text_addresses: [u32; DOL_TEXT_SECTIONS],
    pub data_addresses: [u32; DOL_DATA_SECTIONS],
    pub text_sizes: [u32; DOL_TEXT_SECTIONS],
    pub data_sizes: [u32; DOL_DATA_SECTIONS],
    pub bss_address: u32,
    pub bss_size: u32,
    pub entry_point: u32,
    pub unknown_e4: [u32; 7],
}

const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<DiscId>() == 0x20);
    assert!(size_of::<DiscBb2>() == 0x20);
    assert!(size_of::<FstEntry>() == 12);
    assert!(size_of::<BootInfo>() == 0x40);
    assert!(size_of::<BootInfo2>() == 0x20);
    assert!(size_of::<LowMem>() == 0x100);
    assert!(offset_of!(LowMem, tv_mode) == 0xcc);
    assert!(offset_of!(LowMem, bus_clock) == 0xf8);
    assert!(size_of::<BootstubHeader>() == 0x10);
    assert!(size_of::<LowMem2>() == 0x100);
    assert!(offset_of!(LowMem2, exi_probe_start_time) == 0xc0);
    assert!(offset_of!(LowMem2, system_time) == 0xd8);
    assert!(offset_of!(LowMem2, pad4_buttons) == 0xe4);
    assert!(size_of::<RvlMemInfo>() == 0x18);
    assert!(size_of::<RvlLowMem>() == 0x100);
    assert!(offset_of!(RvlLowMem, hollywood_version) == 0x38);
    assert!(offset_of!(RvlLowMem, gddr_vendor_code) == 0x58);
    assert!(size_of::<DolHeader>() == 0x100);
    assert!(offset_of!(DolHeader, entry_point) == 0xe0);
};

pub const GAMECUBE_DISC_MAGIC: u32 = 0xc233_9f3d;
pub const WII_DISC_MAGIC: u32 = 0x5d1c_9ea3;

pub const DISC_ID_OFFSET: u32 = 0x00000;
pub const DISC_NAME_OFFSET: u32 = 0x00020;
pub const DISC_BB2_OFFSET: u32 = 0x00420;
pub const DISC_BI2_OFFSET: u32 = 0x00440;
pub const DISC_APPLOADER_OFFSET: u32 = 0x02440;
pub const DISC_WII_TABLE_OFFSET: u32 = 0x40000;
pub const DISC_WII_INFO_OFFSET: u32 = 0x4e000;

pub const BOOT_INFO_MAGIC: u32 = 0x0d15_ea5e;
pub const BOOT_INFO2_SIZE: u32 = 0x2000;

pub const COUNTRY_JP: u32 = 0;
pub const COUNTRY_US: u32 = 1;
pub const COUNTRY_EU: u32 = 2;
pub const COUNTRY_OTHER: u32 = 3;

pub const DOL_TEXT_SECTIONS: usize = 7;
pub const DOL_DATA_SECTIONS: usize = 11;

/// "STUB"
pub const BOOTSTUB_MAGIC1: u32 = 0x5354_5542;
/// "HAXX"
pub const BOOTSTUB_MAGIC2: u32 = 0x4841_5858;

mod sealed {
    /// Types for which every bit pattern is valid.
    ///
    /// # Safety
    ///
    /// Only for plain integers and structures of them.
    pub unsafe trait Plain: Copy {}
    // SAFETY: plain integers without padding.
    unsafe impl Plain for u8 {}
    // SAFETY: see above.
    unsafe impl Plain for u16 {}
    // SAFETY: see above.
    unsafe impl Plain for u32 {}
    // SAFETY: see above.
    unsafe impl Plain for u64 {}
    // SAFETY: see above.
    unsafe impl Plain for super::LowMem {}
    // SAFETY: see above.
    unsafe impl Plain for super::LowMem2 {}
    // SAFETY: see above.
    unsafe impl Plain for super::RvlLowMem {}
    // SAFETY: see above.
    unsafe impl Plain for super::BootstubHeader {}
    // SAFETY: see above.
    unsafe impl Plain for super::DiscId {}
}

/// Value at a fixed address in low memory.
pub struct Global<T> {
    addr: u32,
    value: PhantomData<fn() -> T>,
}

/// Low memory on the host.
#[cfg(not(target_arch = "powerpc"))]
static HOST: crate::interrupt::IrqCell<crate::dma::Align32<[u8; 0x3400]>> =
    crate::interrupt::IrqCell::new(crate::dma::Align32([0; 0x3400]));

impl<T: sealed::Plain> Global<T> {
    /// # Safety
    ///
    /// `addr` must be a cached address in low memory that Rust code does not own,
    /// aligned for `T`.
    const unsafe fn new(addr: u32) -> Self {
        Self {
            addr,
            value: PhantomData,
        }
    }

    /// Runs `f` with a pointer to the value.
    fn access<R>(&self, f: impl FnOnce(*mut T) -> R) -> R {
        #[cfg(target_arch = "powerpc")]
        return f(core::ptr::with_exposed_provenance_mut(self.addr as usize));
        #[cfg(not(target_arch = "powerpc"))]
        HOST.with(|low| {
            let at = (self.addr & 0xffff) as usize;
            f(low[at..at + size_of::<T>()].as_mut_ptr().cast())
        })
    }

    pub fn read(&self) -> T {
        // SAFETY: `new` requires a valid address, and any bytes are a valid value.
        self.access(|p| unsafe { p.read_volatile() })
    }

    /// Reads the value from memory instead of the cache, for globals that another
    /// processor changes.
    pub fn read_uncached(&self) -> T {
        crate::cache::flush(self.addr as usize, size_of::<T>());
        self.read()
    }

    pub fn write(&self, value: T) {
        // SAFETY: `new` requires an address that no Rust object lives at.
        self.access(|p| unsafe { p.write_volatile(value) });
    }

    /// Writes the value to memory as well, for globals that another processor
    /// reads or changes.
    pub fn write_uncached(&self, value: T) {
        self.write(value);
        crate::cache::flush(self.addr as usize, size_of::<T>());
    }
}

// SAFETY: the addresses belong to the globals named here.
#[doc(alias = "g_envLowMem")]
pub const LOW_MEM: Global<LowMem> = unsafe { Global::new(0x8000_0000) };
/// Identification of the disc that the program came from or mounted.
// SAFETY: see above.
pub const DISC_ID: Global<DiscId> = unsafe { Global::new(0x8000_0000) };
// SAFETY: see above.
#[doc(alias = "g_envBootstub")]
pub const BOOTSTUB: Global<BootstubHeader> = unsafe { Global::new(0x8000_1800) };
// SAFETY: see above.
#[doc(alias = "g_envLowMem2")]
pub const LOW_MEM2: Global<LowMem2> = unsafe { Global::new(0x8000_3000) };
// SAFETY: see above.
#[doc(alias = "g_envRvlLowMem")]
pub const RVL_LOW_MEM: Global<RvlLowMem> = unsafe { Global::new(0x8000_3100) };
/// Version of the program on the I/O processor of the Wii, with its revision in
/// the low half. It is zero while the processor restarts.
// SAFETY: see above.
pub const IOS_VERSION: Global<u32> = unsafe { Global::new(0x8000_3140) };
// SAFETY: see above.
pub const TV_MODE: Global<u32> = unsafe { Global::new(0x8000_00cc) };
/// Size of the audio memory in bytes.
// SAFETY: see above.
pub const ARAM_SIZE: Global<u32> = unsafe { Global::new(0x8000_00d0) };
/// Start of the last probe of the two memory card slots, in units of 1.024 ms.
// SAFETY: see above.
pub const EXI_PROBE_START: [Global<u32>; 2] =
    unsafe { [Global::new(0x8000_30c0), Global::new(0x8000_30c4)] };
/// Time base value that belongs to the start of the clock.
// SAFETY: see above.
pub const BOOT_TIME: Global<u64> = unsafe { Global::new(0x8000_30d8) };
/// Set before a reset that comes from the program.
// SAFETY: see above.
pub const RESET_CODE: Global<u8> = unsafe { Global::new(0x8000_30e2) };
/// Mask of pads that the boot code should not recalibrate.
// SAFETY: see above.
pub const PAD_RECALIBRATE: Global<u8> = unsafe { Global::new(0x8000_30e3) };

/// Sets up the globals for a program that runs instead of the boot ROM.
pub fn init_for_ipl(console_type: u32) {
    let clock = if cfg!(feature = "wii") {
        243_000_000
    } else {
        162_000_000
    };
    for addr in (0x8000_0000..0x8000_0100).chain(0x8000_3000..0x8000_3100) {
        // SAFETY: the ranges cover globals only.
        unsafe { Global::<u8>::new(addr) }.write(0);
    }
    let mut low = LOW_MEM.read();
    low.boot_info.physical_memory = crate::mem::MEM1_SIZE;
    low.boot_info.console_type = console_type;
    low.simulated_memory = crate::mem::MEM1_SIZE;
    low.bus_clock = clock;
    low.core_clock = clock * 3;
    LOW_MEM.write(low);
    crate::cache::flush(crate::mem::LOW_MEM as usize, 0x100);
    crate::cache::flush(crate::mem::LOW_MEM2 as usize, 0x100);
}

/// Tells the boot ROM that a restart was asked for.
#[cfg(target_arch = "powerpc")]
pub fn prepare_restart() {
    for addr in [0x817f_fffc, 0x817f_fff8] {
        // SAFETY: these are globals of the boot ROM above all programs.
        unsafe { Global::<u32>::new(addr) }.write(0);
    }
    for (addr, value) in (0x8000_30e2..).zip([0, 0, 0, 1]) {
        // SAFETY: see above.
        unsafe { Global::<u8>::new(addr) }.write(value);
    }
}

/// Clears the globals that tell the next program about this one.
pub fn clear_for_reset() {
    const RANGES: [(u32, u32); 6] = [
        (0x8000_0040, 140),
        (0x8000_00d4, 20),
        (0x8000_00f4, 4),
        (0x8000_3000, 192),
        (0x8000_30c8, 12),
        (0x8000_30e2, 1),
    ];
    for (start, len) in RANGES {
        for addr in start..start + len {
            // SAFETY: the ranges cover globals only.
            unsafe { Global::<u8>::new(addr) }.write(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_ids_keep_their_bytes() {
        let bytes: [u8; 32] = core::array::from_fn(|i| i as u8);
        let id = DiscId::from_bytes(&bytes);
        assert_eq!(id.game_code, [0, 1, 2, 3]);
        assert_eq!(id.gamecube_magic, 0x1c1d_1e1f);
        assert_eq!(id.to_bytes(), bytes);
    }

    #[test]
    fn stub_header_accepts_both_layouts() {
        let header = |magic| BootstubHeader {
            first_instruction: 0,
            magic,
        };
        assert!(header([BOOTSTUB_MAGIC1, BOOTSTUB_MAGIC2, 0]).is_present());
        assert!(header([0, BOOTSTUB_MAGIC1, BOOTSTUB_MAGIC2]).is_present());
        assert!(!header([BOOTSTUB_MAGIC2, BOOTSTUB_MAGIC1, 0]).is_present());
    }

    #[test]
    fn fst_entry_splits_the_first_word() {
        let entry = FstEntry {
            flags_and_name: 0x0100_1234,
            ..FstEntry::default()
        };
        assert_eq!((entry.flags(), entry.name_offset()), (1, 0x1234));
    }

    #[test]
    fn globals_overlap_their_structure() {
        TV_MODE.write(5);
        assert_eq!(LOW_MEM.read().tv_mode, 5);
        TV_MODE.write(0);
    }
}
