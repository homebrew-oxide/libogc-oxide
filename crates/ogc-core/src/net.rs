// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 bushing

//! Messages of the network services on the I/O processor of the Wii.

use alloc::string::String;
use alloc::vec::Vec;
use core::net::{Ipv4Addr, SocketAddrV4};

macro_rules! errors {
    ($($variant:ident = $code:literal $text:literal),* $(,)?) => {
        /// Why a network call failed.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Error {
            $(#[doc = $text] $variant,)*
            /// Another code of the service.
            Other(i32),
        }

        impl Error {
            /// Decodes a negative result of the service.
            #[doc(alias = "_net_convert_error")]
            pub const fn from_code(code: i32) -> Error {
                match code.wrapping_neg() {
                    $($code => Error::$variant,)*
                    _ => Error::Other(code),
                }
            }

            const fn text(self) -> &'static str {
                match self {
                    $(Error::$variant => $text,)*
                    Error::Other(_) => "unknown network error",
                }
            }
        }
    };
}

errors! {
    ArgumentListTooLong = 1 "argument list too long",
    PermissionDenied = 2 "permission denied",
    AddrInUse = 3 "address in use",
    AddrNotAvailable = 4 "address not available",
    AddrFamilyNotSupported = 5 "address family not supported",
    WouldBlock = 6 "the call would block",
    AlreadyInProgress = 7 "connection already in progress",
    BadSocket = 8 "bad socket number",
    BadMessage = 9 "bad message",
    Busy = 10 "device or resource busy",
    Canceled = 11 "operation canceled",
    NoChild = 12 "no child process",
    ConnectionAborted = 13 "connection aborted",
    ConnectionRefused = 14 "connection refused",
    ConnectionReset = 15 "connection reset",
    Deadlock = 16 "resource deadlock would occur",
    DestinationRequired = 17 "destination address required",
    Domain = 18 "argument out of domain",
    QuotaExceeded = 19 "disk quota exceeded",
    AlreadyExists = 20 "file exists",
    BadAddress = 21 "bad address",
    FileTooLarge = 22 "file too large",
    HostUnreachable = 23 "host is unreachable",
    IdentifierRemoved = 24 "identifier removed",
    IllegalSequence = 25 "illegal byte sequence",
    InProgress = 26 "operation in progress",
    Interrupted = 27 "interrupted call",
    InvalidArgument = 28 "invalid argument",
    Io = 29 "input or output error",
    IsConnected = 30 "socket is connected",
    IsDirectory = 31 "is a directory",
    TooManyLinksFollowed = 32 "too many symbolic links",
    TooManyOpenFiles = 33 "too many open sockets",
    TooManyLinks = 34 "too many links",
    MessageTooLong = 35 "message too long",
    Multihop = 36 "multihop attempted",
    NameTooLong = 37 "name too long",
    NetworkDown = 38 "network is down",
    NetworkReset = 39 "connection aborted by network",
    NetworkUnreachable = 40 "network is unreachable",
    FileTableFull = 41 "too many open files in the system",
    NoBufferSpace = 42 "no buffer space available",
    NoData = 43 "no data available",
    NoDevice = 44 "no such device",
    NotFound = 45 "no such file",
    ExecFormat = 46 "bad executable format",
    NoLocks = 47 "no locks available",
    NoLink = 48 "link has been severed",
    OutOfMemory = 49 "not enough memory",
    NoMessage = 50 "no message of this type",
    ProtocolOptionNotAvailable = 51 "protocol option not available",
    NoSpace = 52 "no space left",
    NoStreamResources = 53 "no stream resources",
    NotStream = 54 "not a stream",
    NotImplemented = 55 "function not implemented",
    NotConnected = 56 "socket is not connected",
    NotDirectory = 57 "not a directory",
    DirectoryNotEmpty = 58 "directory not empty",
    NotSocket = 59 "not a socket",
    NotSupported = 60 "operation not supported",
    NotTerminal = 61 "inappropriate control operation",
    NotInitialized = 62 "the network is not running",
    OperationNotSupported = 63 "operation not supported on socket",
    Overflow = 64 "value too large",
    NotPermitted = 65 "operation not permitted",
    BrokenPipe = 66 "broken pipe",
    Protocol = 67 "protocol error",
    ProtocolNotSupported = 68 "protocol not supported",
    WrongProtocol = 69 "wrong protocol for socket type",
    OutOfRange = 70 "result too large",
    ReadOnly = 71 "read only file system",
    IllegalSeek = 72 "invalid seek",
    NoProcess = 73 "no such process",
    Stale = 74 "stale file handle",
    TimerExpired = 75 "timer expired",
    TimedOut = 76 "connection timed out",
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Error::Other(code) => write!(f, "{} ({code})", self.text()),
            _ => f.write_str(self.text()),
        }
    }
}

impl core::error::Error for Error {}

/// Size of an encoded address.
#[doc(alias = "wii_sockaddr_in")]
pub const ADDRESS_SIZE: usize = 8;

/// Encodes an address: its size, the family, the port and the IP address.
pub fn encode_address(address: SocketAddrV4) -> [u8; ADDRESS_SIZE] {
    let [port_high, port_low] = address.port().to_be_bytes();
    let [a, b, c, d] = address.ip().octets();
    [ADDRESS_SIZE as u8, 2, port_high, port_low, a, b, c, d]
}

/// Decodes an address.
pub fn decode_address(bytes: &[u8; ADDRESS_SIZE]) -> SocketAddrV4 {
    let [_, _, port_high, port_low, a, b, c, d] = *bytes;
    SocketAddrV4::new(
        Ipv4Addr::new(a, b, c, d),
        u16::from_be_bytes([port_high, port_low]),
    )
}

/// Answer to a name lookup.
#[doc(alias = "hostent")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Host {
    pub name: String,
    pub aliases: Vec<String>,
    pub addresses: Vec<Ipv4Addr>,
}

impl Host {
    /// Size of the buffer that the service needs.
    pub const SIZE: usize = 0x460;
    /// Position of the name, to which the first pointer refers.
    const NAME: u32 = 0x10;

    /// Decodes the answer. Its pointers are only used relative to the first one.
    /// `None` means that one of them is outside of the answer.
    pub fn parse(answer: &[u8]) -> Option<Host> {
        let word = |at: usize| {
            let bytes = answer.get(at..)?.first_chunk()?;
            Some(u32::from_be_bytes(*bytes))
        };
        let base = word(0)?.wrapping_sub(Self::NAME);
        let position = |pointer: u32| pointer.wrapping_sub(base) as usize;
        let text = |at: usize| {
            let rest = answer.get(at..)?;
            let end = rest.iter().position(|&c| c == 0)?;
            Some(String::from_utf8_lossy(&rest[..end]).into_owned())
        };
        let list = |at: usize| {
            let table = position(word(at)?);
            (0..0x40)
                .map(|i| word(table.checked_add(4 * i)?))
                .take_while(|entry| *entry != Some(0))
                .map(|entry| entry.map(position))
                .collect::<Option<Vec<usize>>>()
        };
        Some(Host {
            name: text(Self::NAME as usize)?,
            aliases: list(4)?.into_iter().map(text).collect::<Option<_>>()?,
            addresses: list(12)?
                .into_iter()
                .map(|at| word(at).map(Ipv4Addr::from))
                .collect::<Option<_>>()?,
        })
    }
}

/// Finds the gateway in the routing table of the service.
pub fn find_gateway(table: &[u8]) -> Option<Ipv4Addr> {
    let word = |entry: &[u8; 24], i: usize| {
        u32::from_be_bytes([entry[i], entry[i + 1], entry[i + 2], entry[i + 3]])
    };
    let (entries, _) = table.as_chunks::<24>();
    entries
        .iter()
        // The default route covers all addresses and is up.
        .find(|e| word(e, 0) == 0 && word(e, 4) == 0 && word(e, 12) & 1 == 1)
        .map(|e| Ipv4Addr::from(word(e, 8)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_named() {
        assert_eq!(Error::from_code(-6), Error::WouldBlock);
        assert_eq!(Error::from_code(-26), Error::InProgress);
        assert_eq!(Error::from_code(-62), Error::NotInitialized);
        assert_eq!(Error::from_code(-76), Error::TimedOut);
        assert_eq!(Error::from_code(-77), Error::Other(-77));
        assert_eq!(Error::from_code(i32::MIN), Error::Other(i32::MIN));
    }

    #[test]
    fn addresses_round_trip() {
        let address = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 2), 8080);
        let bytes = encode_address(address);
        assert_eq!(bytes, [8, 2, 0x1f, 0x90, 192, 168, 1, 2]);
        assert_eq!(decode_address(&bytes), address);
    }

    #[test]
    fn host_answers_are_relocated() {
        let mut answer = [0; Host::SIZE];
        let base = 0x1234_0000_u32;
        let mut put = |at: usize, bytes: &[u8]| answer[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, &(base + 0x10).to_be_bytes());
        put(4, &(base + 0x40).to_be_bytes());
        put(12, &(base + 0x50).to_be_bytes());
        put(0x10, b"example.org\0");
        put(0x40, &(base + 0x20).to_be_bytes());
        put(0x20, b"www\0");
        put(0x50, &(base + 0x60).to_be_bytes());
        put(0x54, &(base + 0x64).to_be_bytes());
        put(0x60, &[1, 2, 3, 4, 5, 6, 7, 8]);
        let host = Host::parse(&answer).unwrap();
        assert_eq!((&*host.name, host.aliases.len()), ("example.org", 1));
        assert_eq!(host.addresses[1], Ipv4Addr::new(5, 6, 7, 8));
        answer[0x50] = 0xff;
        assert_eq!(Host::parse(&answer), None);
    }

    #[test]
    fn the_default_route_names_the_gateway() {
        let mut table = [0; 48];
        table[..4].copy_from_slice(&[10, 0, 0, 0]);
        table[32..36].copy_from_slice(&[10, 0, 0, 1]);
        assert_eq!(find_gateway(&table), None);
        table[39] = 1;
        assert_eq!(find_gateway(&table), Some(Ipv4Addr::new(10, 0, 0, 1)));
    }
}
