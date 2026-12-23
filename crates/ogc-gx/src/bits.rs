// SPDX-License-Identifier: Zlib

/// Returns the low `width` bits of `value`, moved up by `shift`.
pub(crate) const fn field(value: u32, shift: u32, width: u32) -> u32 {
    (value & ((1 << width) - 1)) << shift
}

/// Returns the `width` bits of `reg` that start at `shift`.
pub(crate) const fn get(reg: u32, shift: u32, width: u32) -> u32 {
    (reg >> shift) & ((1 << width) - 1)
}

/// Replaces the `width` bits of `reg` that start at `shift`.
pub(crate) const fn set(reg: &mut u32, value: u32, shift: u32, width: u32) {
    *reg = *reg & !field(u32::MAX, shift, width) | field(value, shift, width);
}

/// Truncates toward zero and wraps negative values to two's complement, like the processor does.
pub(crate) fn wrap(value: f32) -> u32 {
    value as i32 as u32
}

/// A physical address, which is what the graphics processor works with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct PhysAddr(u32);

impl PhysAddr {
    /// Converts a cached, uncached or physical address.
    pub const fn new(addr: u32) -> Self {
        Self(addr & !0xc000_0000)
    }

    /// Returns the physical address of data in memory.
    pub fn of<T: ?Sized>(data: *const T) -> Self {
        Self::new(data.cast::<u8>().addr() as u32)
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    /// Returns whether the address starts a 32 byte block.
    pub const fn is_aligned(self) -> bool {
        self.0.is_multiple_of(32)
    }

    /// The form that BP registers use: 32 byte units in 24 bits.
    pub(crate) const fn block(self) -> u32 {
        get(self.0, 5, 24)
    }
}
