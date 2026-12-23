// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

use core::fmt;

/// Reason that a server gives for a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Error class and code of the first SMB versions.
    Dos { class: u8, code: u16 },
    /// Status code of Windows NT.
    Nt(u32),
}

impl Status {
    /// Whether this is an error of the file system, given by both of its codes.
    fn is(self, dos: u16, nt: u32) -> bool {
        self == Self::Nt(nt)
            || self
                == Self::Dos {
                    class: 1,
                    code: dos,
                }
    }

    pub(crate) fn is_end_of_file(self) -> bool {
        self.is(38, 0xc000_0011)
    }

    pub(crate) fn is_end_of_search(self) -> bool {
        self.is(18, 0x8000_0006)
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dos { class, code } => write!(f, "error {code} of class {class}"),
            Self::Nt(status) => write!(f, "status {status:#010x}"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The server refused a request. The connection still works.
    #[doc(alias = "SMB_ERROR")]
    Refused(Status),
    /// The connection could not be made or was lost.
    Network,
    /// The server sent something that is not SMB.
    #[doc(alias = "SMB_BAD_PROTOCOL")]
    NotSmb,
    /// The server answered another request.
    #[doc(alias = "SMB_BAD_COMMAND")]
    WrongAnswer,
    /// The server does not know the dialect of this client.
    #[doc(alias = "SMB_PROTO_FAIL")]
    NoCommonDialect,
    /// The login challenge has an unknown size.
    #[doc(alias = "SMB_BAD_KEYLEN")]
    ChallengeLength,
    /// Lengths or offsets in an answer are wrong.
    #[doc(alias = "SMB_BAD_DATALEN")]
    Malformed,
    /// A name or the password in the login is too long, or the server has no
    /// address.
    #[doc(alias = "SMB_BAD_LOGINDATA")]
    InvalidLogin,
    /// The path is too long or contains a zero.
    InvalidPath,
    /// The file belongs to a connection that no longer exists.
    StaleFile,
}

impl Error {
    /// Whether the server and the client may no longer agree about the position in
    /// the stream.
    pub(crate) fn ends_connection(self) -> bool {
        !matches!(
            self,
            Self::Refused(_) | Self::InvalidPath | Self::StaleFile | Self::InvalidLogin
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Refused(status) => return write!(f, "the server refused: {status}"),
            Self::Network => "no connection to the server",
            Self::NotSmb => "the server does not speak SMB 1",
            Self::WrongAnswer => "the server answered another request",
            Self::NoCommonDialect => "the server does not know the dialect NT LM 0.12",
            Self::ChallengeLength => "the login challenge has an unknown size",
            Self::Malformed => "the answer of the server is damaged",
            Self::InvalidLogin => "a name or the password is not valid",
            Self::InvalidPath => "the path is not valid",
            Self::StaleFile => "the connection of the file was lost",
        })
    }
}

impl core::error::Error for Error {}
