// SPDX-License-Identifier: BSD-3-Clause
// SPDX-FileCopyrightText: Copyright (c) 2003 EISLAB, Lulea University of Technology

use core::fmt;

/// Address of a Bluetooth device, with the bytes in the order of the packets.
#[doc(alias("bd_addr", "BD_ADDR", "BD_ADDR_LEN"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Address(pub [u8; 6]);

impl Address {
    /// All zeros.
    #[doc(alias = "BD_ADDR_ANY")]
    pub const ANY: Address = Address([0; 6]);
    #[doc(alias = "BD_ADDR_LOCAL")]
    pub const LOCAL: Address = Address([0, 0, 0, 0xff, 0xff, 0xff]);

    /// Address from bytes in the order that people write and that the system
    /// settings use.
    #[doc(alias = "BD_ADDR_FROM_BYTES")]
    pub const fn from_bytes(b: [u8; 6]) -> Address {
        Address([b[5], b[4], b[3], b[2], b[1], b[0]])
    }

    /// Reverse of [`Address::from_bytes`].
    #[doc(alias = "BYTES_FROM_BD_ADDR")]
    pub const fn to_bytes(self) -> [u8; 6] {
        Address::from_bytes(self.0).0
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g] = self.to_bytes();
        write!(f, "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{g:02x}")
    }
}

#[cfg(test)]
mod tests {
    use std::string::ToString;

    use super::*;

    #[test]
    fn text_starts_with_the_vendor() {
        let address = Address([6, 5, 4, 3, 2, 1]);
        assert_eq!(address.to_string(), "01:02:03:04:05:06");
        assert_eq!(Address::from_bytes([1, 2, 3, 4, 5, 6]), address);
        assert_eq!(address.to_bytes(), [1, 2, 3, 4, 5, 6]);
    }
}
