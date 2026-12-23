// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! Volatile access to device registers.

use core::marker::PhantomData;

mod sealed {
    pub trait Sealed {}
    impl Sealed for u8 {}
    impl Sealed for u16 {}
    impl Sealed for u32 {}
}

/// Integer that a register can hold.
pub trait Value: sealed::Sealed + Copy {
    #[doc(hidden)]
    unsafe fn load(phys: u32) -> Self;
    #[doc(hidden)]
    unsafe fn store(phys: u32, value: Self);
}

#[cfg(target_arch = "powerpc")]
macro_rules! value {
    ($($ty:ty),*) => {$(
        impl Value for $ty {
            #[inline(always)]
            unsafe fn load(phys: u32) -> Self {
                let ptr = core::ptr::with_exposed_provenance::<$ty>(crate::mem::uncached(phys) as usize);
                // SAFETY: the caller guarantees that `phys` names a register.
                unsafe { ptr.read_volatile() }
            }

            #[inline(always)]
            unsafe fn store(phys: u32, value: Self) {
                let ptr = core::ptr::with_exposed_provenance_mut::<$ty>(crate::mem::uncached(phys) as usize);
                // SAFETY: the caller guarantees that `phys` names a register.
                unsafe { ptr.write_volatile(value) }
            }
        }
    )*};
}

#[cfg(not(target_arch = "powerpc"))]
macro_rules! value {
    ($($ty:ty),*) => {$(
        impl Value for $ty {
            unsafe fn load(phys: u32) -> Self {
                let mut bytes = [0; size_of::<$ty>()];
                sim::read(phys, &mut bytes);
                <$ty>::from_be_bytes(bytes)
            }

            unsafe fn store(phys: u32, value: Self) {
                sim::write(phys, &value.to_be_bytes());
            }
        }
    )*};
}

value!(u8, u16, u32);

/// Memory that stands in for the registers when not running on a console.
#[cfg(not(target_arch = "powerpc"))]
mod sim {
    use core::sync::atomic::{AtomicU8, Ordering};

    const SIZE: usize = 0x2_0000;
    static REGISTERS: [AtomicU8; SIZE] = [const { AtomicU8::new(0) }; SIZE];

    /// Both register blocks fit in 64 KB, and bit 24 tells them apart.
    fn index(phys: u32) -> usize {
        ((phys >> 24 & 1) << 16 | phys & 0xffff) as usize
    }

    pub fn read(phys: u32, out: &mut [u8]) {
        for (byte, reg) in out.iter_mut().zip(&REGISTERS[index(phys)..]) {
            *byte = reg.load(Ordering::Relaxed);
        }
    }

    pub fn write(phys: u32, bytes: &[u8]) {
        for (byte, reg) in bytes.iter().zip(&REGISTERS[index(phys)..]) {
            reg.store(*byte, Ordering::Relaxed);
        }
    }
}

/// A device register at a fixed physical address.
pub struct Reg<T> {
    phys: u32,
    value: PhantomData<fn() -> T>,
}

impl<T: Value> Reg<T> {
    /// # Safety
    ///
    /// `phys` must name a register of this width, and no value written to it may
    /// make the device write to memory that Rust code owns.
    pub const unsafe fn new(phys: u32) -> Self {
        Self {
            phys,
            value: PhantomData,
        }
    }

    /// Physical address of the register.
    pub const fn address(&self) -> u32 {
        self.phys
    }

    #[inline(always)]
    pub fn read(&self) -> T {
        // SAFETY: `new` requires a valid register address.
        unsafe { T::load(self.phys) }
    }

    #[inline(always)]
    pub fn write(&self, value: T) {
        // SAFETY: `new` requires that writes cannot break memory safety.
        unsafe { T::store(self.phys, value) }
    }

    #[inline(always)]
    pub fn modify(&self, f: impl FnOnce(T) -> T) {
        self.write(f(self.read()));
    }
}

/// The registers of one device.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    base: u32,
}

impl Block {
    /// # Safety
    ///
    /// `base` must be the physical address of a device. The caller promises to
    /// use the registers so that the device only accesses memory that was lent to
    /// it for that purpose.
    pub const unsafe fn new(base: u32) -> Self {
        Self { base }
    }

    /// 32-bit register at a byte offset.
    pub const fn word(self, offset: u32) -> Reg<u32> {
        // SAFETY: `new` passes the duty to the driver.
        unsafe { Reg::new(self.base + offset) }
    }

    /// 16-bit register at a byte offset.
    pub const fn half(self, offset: u32) -> Reg<u16> {
        // SAFETY: `new` passes the duty to the driver.
        unsafe { Reg::new(self.base + offset) }
    }
}

/// Reads any 32-bit device register, then waits for the access to finish.
///
/// # Safety
///
/// `phys` must name a readable 32-bit register or memory location.
pub unsafe fn read32(phys: u32) -> u32 {
    // SAFETY: forwarded to the caller.
    let value = unsafe { u32::load(phys) };
    crate::spr::sync();
    value
}

/// Writes any 32-bit device register.
///
/// # Safety
///
/// `phys` must name a writable 32-bit location, and the write must not break
/// memory that Rust code owns.
pub unsafe fn write32(phys: u32, value: u32) {
    // SAFETY: forwarded to the caller.
    unsafe { u32::store(phys, value) };
    crate::spr::eieio();
}

/// Clears and sets bits of a 32-bit device register.
///
/// # Safety
///
/// Same as [`read32`] and [`write32`].
pub unsafe fn mask32(phys: u32, clear: u32, set: u32) {
    // SAFETY: forwarded to the caller.
    unsafe { write32(phys, read32(phys) & !clear | set) }
}

/// Reads any 16-bit device register, then waits for the access to finish.
///
/// # Safety
///
/// `phys` must name a readable 16-bit register or memory location.
pub unsafe fn read16(phys: u32) -> u16 {
    // SAFETY: forwarded to the caller.
    let value = unsafe { u16::load(phys) };
    crate::spr::sync();
    value
}

/// Writes any 16-bit device register.
///
/// # Safety
///
/// Same as [`write32`], for a 16-bit location.
pub unsafe fn write16(phys: u32, value: u16) {
    // SAFETY: forwarded to the caller.
    unsafe { u16::store(phys, value) };
    crate::spr::eieio();
}

/// Reads any 8-bit device register, then waits for the access to finish.
///
/// # Safety
///
/// `phys` must name a readable 8-bit register or memory location.
pub unsafe fn read8(phys: u32) -> u8 {
    // SAFETY: forwarded to the caller.
    let value = unsafe { u8::load(phys) };
    crate::spr::sync();
    value
}

/// Writes any 8-bit device register.
///
/// # Safety
///
/// Same as [`write32`], for an 8-bit location.
pub unsafe fn write8(phys: u32, value: u8) {
    // SAFETY: forwarded to the caller.
    unsafe { u8::store(phys, value) };
    crate::spr::eieio();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_are_big_endian() {
        // SAFETY: an unused part of the simulated register block.
        let (word, half) = unsafe { (Reg::<u32>::new(0x0c00_7f00), Reg::<u16>::new(0x0c00_7f02)) };
        word.write(0x1234_5678);
        assert_eq!(half.read(), 0x5678);
        half.modify(|v| v | 0x8000);
        assert_eq!(word.read(), 0x1234_d678);
        // SAFETY: same registers as above.
        unsafe {
            mask32(word.address(), 0xff, 0x01);
            assert_eq!(read32(word.address()), 0x1234_d601);
            assert_eq!(read8(word.address()), 0x12);
            write8(word.address(), 0);
            write16(word.address() + 2, 7);
            assert_eq!(read16(word.address()), 0x34);
        }
        assert_eq!(word.read(), 0x0034_0007);
    }
}
