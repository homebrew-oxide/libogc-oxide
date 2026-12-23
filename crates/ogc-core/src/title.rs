// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 - 2025 Hector Martin (marcan)

//! Signed structures that describe titles on the Wii.
//!
//! Everything is big endian. The types here borrow or copy the bytes and decode
//! the fields on access.

use alloc::vec::Vec;

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from(u16_at(bytes, at)) << 16 | u32::from(u16_at(bytes, at + 2))
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from(u32_at(bytes, at)) << 32 | u64::from(u32_at(bytes, at + 4))
}

fn array_at<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    let mut out = [0; N];
    out.copy_from_slice(&bytes[at..at + N]);
    out
}

/// Kind of signature in front of a signed structure.
#[doc(alias = "sigtype")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum SignatureType {
    #[doc(alias = "ES_SIG_RSA4096")]
    Rsa4096 = 0x1_0000,
    #[doc(alias = "ES_SIG_RSA2048")]
    Rsa2048 = 0x1_0001,
    #[doc(alias = "ES_SIG_ECDSA")]
    Ecdsa = 0x1_0002,
}

impl SignatureType {
    /// Reads the type from the start of a signed structure.
    #[doc(alias = "IS_VALID_SIGNATURE")]
    pub fn of(signed: &[u8]) -> Option<SignatureType> {
        Some(match u32_at(signed.get(..4)?, 0) {
            0x1_0000 => SignatureType::Rsa4096,
            0x1_0001 => SignatureType::Rsa2048,
            0x1_0002 => SignatureType::Ecdsa,
            _ => return None,
        })
    }

    /// Size of the signature with its type and padding.
    #[doc(alias = "SIGNATURE_SIZE")]
    pub const fn size(self) -> usize {
        match self {
            SignatureType::Rsa4096 => 4 + 512 + 60,
            SignatureType::Rsa2048 => 4 + 256 + 60,
            SignatureType::Ecdsa => 4 + 60 + 64,
        }
    }

    /// Size of the signature alone, which starts at the fifth byte.
    #[doc(alias = "SIGNATURE_SIG")]
    pub const fn signature_len(self) -> usize {
        match self {
            SignatureType::Rsa4096 => 512,
            SignatureType::Rsa2048 => 256,
            SignatureType::Ecdsa => 60,
        }
    }
}

/// Splits a signed structure into its signature and the structure.
#[doc(alias = "SIGNATURE_PAYLOAD")]
#[doc(alias = "signed_blob")]
#[doc(alias = "sig_header")]
#[doc(alias = "sig_rsa4096")]
#[doc(alias = "sig_rsa2048")]
#[doc(alias = "sig_ecdsa")]
#[doc(alias = "_sig_rsa4096")]
#[doc(alias = "_sig_rsa2048")]
#[doc(alias = "_sig_ecdsa")]
pub fn split_signed(signed: &[u8]) -> Option<(&[u8], &[u8])> {
    let kind = SignatureType::of(signed)?;
    let (head, payload) = signed.split_at_checked(kind.size())?;
    Some((&head[4..4 + kind.signature_len()], payload))
}

/// Kind of key in a certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum CertificateType {
    #[doc(alias = "ES_CERT_RSA4096")]
    Rsa4096 = 0,
    #[doc(alias = "ES_CERT_RSA2048")]
    Rsa2048 = 1,
    #[doc(alias = "ES_CERT_ECDSA")]
    Ecdsa = 2,
}

/// Certificate without its signature.
#[doc(alias = "cert_header")]
#[doc(alias = "_cert_header")]
#[doc(alias = "cert_rsa4096")]
#[doc(alias = "cert_rsa2048")]
#[doc(alias = "cert_ecdsa")]
#[doc(alias = "_cert_rsa4096")]
#[doc(alias = "_cert_rsa2048")]
#[doc(alias = "_cert_ecdsa")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Certificate<'a>(&'a [u8]);

impl<'a> Certificate<'a> {
    const HEADER: usize = 64 + 4 + 64 + 4;

    /// Checks the type and size of a certificate at the start of `payload`.
    #[doc(alias = "IS_VALID_CERT")]
    #[doc(alias = "CERTIFICATE_SIZE")]
    pub fn parse(payload: &'a [u8]) -> Option<Certificate<'a>> {
        let size = Self::HEADER
            + match u32_at(payload.get(..Self::HEADER)?, 64) {
                0 => 512 + 4 + 0x34,
                1 => 256 + 4 + 0x34,
                2 => 30 + 30 + 0x3c,
                _ => return None,
            };
        payload.get(..size).map(Certificate)
    }

    /// Kind of key.
    pub fn kind(&self) -> CertificateType {
        match u32_at(self.0, 64) {
            0 => CertificateType::Rsa4096,
            1 => CertificateType::Rsa2048,
            _ => CertificateType::Ecdsa,
        }
    }

    /// Name of the signer, filled with zero bytes.
    #[doc(alias = "sig_issuer")]
    pub fn issuer(&self) -> [u8; 64] {
        array_at(self.0, 0)
    }

    /// Name of the owner, filled with zero bytes.
    pub fn name(&self) -> [u8; 64] {
        array_at(self.0, 68)
    }

    /// Number of the key.
    pub fn id(&self) -> u32 {
        u32_at(self.0, 132)
    }

    /// Modulus of an RSA key, or both coordinates of an elliptic key.
    pub fn key(&self) -> &'a [u8] {
        let len = match self.kind() {
            CertificateType::Rsa4096 => 512,
            CertificateType::Rsa2048 => 256,
            CertificateType::Ecdsa => 60,
        };
        &self.0[Self::HEADER..Self::HEADER + len]
    }

    /// Exponent of an RSA key.
    pub fn exponent(&self) -> Option<u32> {
        let key = self.key();
        (self.kind() != CertificateType::Ecdsa).then(|| u32_at(self.0, Self::HEADER + key.len()))
    }

    /// Bytes of the certificate.
    pub fn as_bytes(&self) -> &'a [u8] {
        self.0
    }
}

/// Iterates over a list of signed certificates. The list is damaged if an item
/// is `None`.
#[doc(alias = "ES_NextCert")]
pub fn certificates(list: &[u8]) -> impl Iterator<Item = Option<Certificate<'_>>> {
    let mut rest = list;
    core::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let next = split_signed(rest)
            .and_then(|(_, payload)| Some((Certificate::parse(payload)?, payload)));
        rest = next.map_or(&[], |(cert, payload)| &payload[cert.0.len()..]);
        Some(next.map(|(cert, _)| cert))
    })
}

/// Whether the bytes are a list of at least one signed certificate.
#[doc(alias = "SIGNED_CERT_SIZE")]
pub fn is_certificate_list(list: &[u8]) -> bool {
    !list.is_empty() && certificates(list).all(|cert| cert.is_some())
}

/// Limit on the use of a title.
#[doc(alias = "tiklimit")]
#[doc(alias = "_tiklimit")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limit {
    pub tag: u32,
    pub value: u32,
}

impl Limit {
    /// Size in bytes.
    pub const SIZE: usize = 8;

    /// Decodes a list of limits.
    pub fn parse_all(bytes: &[u8]) -> impl Iterator<Item = Limit> {
        bytes.as_chunks::<{ Self::SIZE }>().0.iter().map(|b| Limit {
            tag: u32_at(b, 0),
            value: u32_at(b, 4),
        })
    }
}

/// Fields that a ticket and its view share, from the ticket ID on.
macro_rules! ticket_fields {
    ($at:expr) => {
        #[doc(alias = "ticketid")]
        pub fn ticket_id(&self) -> u64 {
            u64_at(&self.0, $at)
        }

        /// Console that the ticket is for, or zero for all.
        pub fn device_id(&self) -> u32 {
            u32_at(&self.0, $at + 8)
        }

        pub fn title_id(&self) -> u64 {
            u64_at(&self.0, $at + 12)
        }

        pub fn access_mask(&self) -> u16 {
            u16_at(&self.0, $at + 20)
        }

        /// Bit for each content that the ticket allows.
        pub fn content_mask(&self) -> [u8; 64] {
            array_at(&self.0, $at + 82)
        }

        pub fn limits(&self) -> [Limit; 8] {
            let mut limits = [Limit::default(); 8];
            for (limit, parsed) in limits
                .iter_mut()
                .zip(Limit::parse_all(&self.0[$at + 148..]))
            {
                *limit = parsed;
            }
            limits
        }
    };
}

/// Public part of a ticket, which starts a title.
#[doc(alias = "tikview")]
#[doc(alias = "_tikview")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TicketView([u8; Self::SIZE]);

impl TicketView {
    /// Size in bytes.
    pub const SIZE: usize = 216;

    /// Wraps the bytes of a view.
    pub const fn new(bytes: [u8; Self::SIZE]) -> TicketView {
        TicketView(bytes)
    }

    /// Splits a list of views.
    pub fn parse_all(bytes: &[u8]) -> Vec<TicketView> {
        bytes
            .as_chunks::<{ Self::SIZE }>()
            .0
            .iter()
            .copied()
            .map(TicketView)
            .collect()
    }

    pub fn version(&self) -> u32 {
        u32_at(&self.0, 0)
    }

    ticket_fields!(4);

    /// Bytes of the view.
    pub fn as_bytes(&self) -> &[u8; Self::SIZE] {
        &self.0
    }
}

/// Ticket without its signature.
#[doc(alias = "tik")]
#[doc(alias = "_tik")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket([u8; Self::SIZE]);

impl Ticket {
    /// Size in bytes.
    pub const SIZE: usize = 356;
    /// Size of a ticket with its RSA signature.
    #[doc(alias = "STD_SIGNED_TIK_SIZE")]
    #[doc(alias = "SIGNED_TIK_SIZE")]
    pub const SIGNED_SIZE: usize = Self::SIZE + SignatureType::Rsa2048.size();

    /// Reads a signed ticket.
    pub fn parse(signed: &[u8]) -> Option<Ticket> {
        let (_, payload) = split_signed(signed)?;
        Some(Ticket(array_at(payload.get(..Self::SIZE)?, 0)))
    }

    /// Name of the signer, filled with zero bytes.
    pub fn issuer(&self) -> [u8; 64] {
        array_at(&self.0, 0)
    }

    /// Encrypted key of the contents.
    #[doc(alias = "aeskey")]
    pub fn title_key(&self) -> [u8; 16] {
        array_at(&self.0, 127)
    }

    ticket_fields!(144);
}

/// One content of a title.
#[doc(alias = "tmd_content")]
#[doc(alias = "_tmd_content")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Content {
    #[doc(alias = "cid")]
    pub id: u32,
    pub index: u16,
    /// Bit 15 marks a content that titles share.
    #[doc(alias = "type")]
    pub kind: u16,
    pub size: u64,
    #[doc(alias = "sha1")]
    pub hash: [u8; 20],
}

impl Content {
    const SIZE: usize = 36;

    /// Whether other titles use the same content.
    pub const fn is_shared(&self) -> bool {
        self.kind & 0x8000 != 0
    }
}

/// Metadata of a title without its signature.
#[doc(alias = "tmd")]
#[doc(alias = "_tmd")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tmd<'a>(&'a [u8]);

impl<'a> Tmd<'a> {
    const HEADER: usize = 164;
    /// Most contents that a title has.
    #[doc(alias = "MAX_NUM_TMD_CONTENTS")]
    pub const MAX_CONTENTS: usize = 512;
    /// Largest size without the signature.
    #[doc(alias = "MAX_TMD_SIZE")]
    pub const MAX_SIZE: usize = Self::HEADER + Self::MAX_CONTENTS * Content::SIZE;
    /// Largest size with an RSA signature.
    #[doc(alias = "MAX_SIGNED_TMD_SIZE")]
    pub const MAX_SIGNED_SIZE: usize = Self::MAX_SIZE + SignatureType::Rsa2048.size();

    /// Reads signed metadata.
    pub fn parse(signed: &'a [u8]) -> Option<Tmd<'a>> {
        let (_, payload) = split_signed(signed)?;
        let count = u16_at(payload.get(..Self::HEADER)?, 158);
        payload
            .get(..Self::HEADER + usize::from(count) * Content::SIZE)
            .map(Tmd)
    }

    /// Size with the signature in front.
    #[doc(alias = "SIGNED_TMD_SIZE")]
    #[doc(alias = "TMD_SIZE")]
    pub fn signed_size(signed: &[u8]) -> Option<usize> {
        Some(SignatureType::of(signed)?.size() + Tmd::parse(signed)?.0.len())
    }

    /// Name of the signer, filled with zero bytes.
    pub fn issuer(&self) -> [u8; 64] {
        array_at(self.0, 0)
    }

    pub fn version(&self) -> u8 {
        self.0[64]
    }

    /// Whether the title is made for the Wii mode of a Wii U.
    pub fn is_vwii(&self) -> bool {
        self.0[67] != 0
    }

    /// Title of the system program that this one needs.
    #[doc(alias = "sys_version")]
    pub fn system(&self) -> u64 {
        u64_at(self.0, 68)
    }

    pub fn title_id(&self) -> u64 {
        u64_at(self.0, 76)
    }

    pub fn title_type(&self) -> u32 {
        u32_at(self.0, 84)
    }

    pub fn group_id(&self) -> u16 {
        u16_at(self.0, 88)
    }

    pub fn region(&self) -> u16 {
        u16_at(self.0, 92)
    }

    pub fn ratings(&self) -> [u8; 16] {
        array_at(self.0, 94)
    }

    pub fn ipc_mask(&self) -> [u8; 12] {
        array_at(self.0, 122)
    }

    pub fn access_rights(&self) -> u32 {
        u32_at(self.0, 152)
    }

    pub fn title_version(&self) -> u16 {
        u16_at(self.0, 156)
    }

    /// Index of the content that starts.
    pub fn boot_index(&self) -> u16 {
        u16_at(self.0, 160)
    }

    /// Contents of the title.
    #[doc(alias = "TMD_CONTENTS")]
    pub fn contents(&self) -> impl ExactSizeIterator<Item = Content> + use<'a> {
        self.0[Self::HEADER..]
            .as_chunks::<{ Content::SIZE }>()
            .0
            .iter()
            .map(|b| Content {
                id: u32_at(b, 0),
                index: u16_at(b, 4),
                kind: u16_at(b, 6),
                size: u64_at(b, 8),
                hash: array_at(b, 16),
            })
    }
}

/// Content in a [`TmdView`].
#[doc(alias = "tmd_view_content")]
#[doc(alias = "_tmd_view_content")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentView {
    pub id: u32,
    pub index: u16,
    pub kind: u16,
    pub size: u64,
}

/// Public part of the metadata of a title.
#[doc(alias = "tmd_view")]
#[doc(alias = "_tmdview")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TmdView(Vec<u8>);

impl TmdView {
    const HEADER: usize = 92;
    const CONTENT: usize = 16;

    /// Checks the size of a view.
    pub fn parse(bytes: Vec<u8>) -> Option<TmdView> {
        let count = usize::from(u16_at(bytes.get(..Self::HEADER)?, 90));
        (bytes.len() >= Self::HEADER + count * Self::CONTENT).then_some(TmdView(bytes))
    }

    pub fn version(&self) -> u8 {
        self.0[0]
    }

    /// Title of the system program that this one needs.
    pub fn system(&self) -> u64 {
        u64_at(&self.0, 4)
    }

    pub fn title_id(&self) -> u64 {
        u64_at(&self.0, 12)
    }

    pub fn title_type(&self) -> u32 {
        u32_at(&self.0, 20)
    }

    pub fn group_id(&self) -> u16 {
        u16_at(&self.0, 24)
    }

    pub fn title_version(&self) -> u16 {
        u16_at(&self.0, 88)
    }

    pub fn contents(&self) -> impl Iterator<Item = ContentView> {
        let count = usize::from(u16_at(&self.0, 90));
        let (list, _) = self.0[Self::HEADER..].as_chunks::<{ Self::CONTENT }>();
        list[..count].iter().map(|b| ContentView {
            id: u32_at(b, 0),
            index: u16_at(b, 4),
            kind: u16_at(b, 6),
            size: u64_at(b, 8),
        })
    }
}

/// Selects a content of a title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKey {
    /// Position in the metadata.
    Index(u32),
    Id(u32),
}

impl ContentKey {
    /// Finds the content in the metadata.
    pub fn find(self, tmd: &Tmd<'_>) -> Option<Content> {
        tmd.contents().find(|content| match self {
            ContentKey::Index(index) => u32::from(content.index) == index,
            ContentKey::Id(id) => content.id == id,
        })
    }
}

/// Path of a content: `es:4`, `es:ID33`, `es:/100000002/4` or
/// `es:/100000002/ID33`, with hexadecimal numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentPath {
    /// The title, or `None` for the running one.
    pub title: Option<u64>,
    pub content: ContentKey,
}

fn hex(text: &str) -> Option<u64> {
    let digits = text
        .strip_prefix("0x")
        .or(text.strip_prefix("0X"))
        .unwrap_or(text);
    // `from_str_radix` accepts a sign.
    if !digits.starts_with(|c: char| c.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(digits, 16).ok()
}

impl ContentPath {
    /// Decodes a path.
    pub fn parse(path: &str) -> Option<ContentPath> {
        let path = path.strip_prefix("es:")?;
        let (title, content) = match path.strip_prefix('/') {
            Some(path) => {
                let (title, content) = path.split_once('/')?;
                (Some(hex(title)?), content)
            }
            None => (None, path),
        };
        let number = |text| hex(text).and_then(|n| u32::try_from(n).ok());
        let content = match content.strip_prefix("ID") {
            Some(id) => ContentKey::Id(number(id)?),
            None => ContentKey::Index(number(content)?),
        };
        Some(ContentPath { title, content })
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
        bytes[at..at + value.len()].copy_from_slice(value);
    }

    fn signed_tmd() -> Vec<u8> {
        let mut bytes = vec![0; 0x140 + 164 + 2 * 36];
        put(&mut bytes, 0, &0x1_0001_u32.to_be_bytes());
        // Offsets from the start of the file, as in the header of upstream.
        put(&mut bytes, 0x184, &0x1_0000_003a_u64.to_be_bytes());
        put(&mut bytes, 0x18c, &0x1_0000_0002_u64.to_be_bytes());
        put(&mut bytes, 0x19c, &2_u16.to_be_bytes());
        put(&mut bytes, 0x1dc, &513_u16.to_be_bytes());
        put(&mut bytes, 0x1de, &2_u16.to_be_bytes());
        put(&mut bytes, 0x1e0, &1_u16.to_be_bytes());
        put(
            &mut bytes,
            0x1e4 + 36,
            &[0, 0, 0, 0x33, 0, 1, 0x80, 1, 0, 0, 0, 0, 0, 0, 1, 0, 9],
        );
        bytes
    }

    #[test]
    fn metadata_is_decoded() {
        let bytes = signed_tmd();
        assert_eq!(Tmd::signed_size(&bytes), Some(bytes.len()));
        let tmd = Tmd::parse(&bytes).unwrap();
        assert_eq!(
            (tmd.system(), tmd.title_id()),
            (0x1_0000_003a, 0x1_0000_0002)
        );
        assert_eq!(
            (tmd.region(), tmd.title_version(), tmd.boot_index()),
            (2, 513, 1)
        );
        let content = ContentKey::Id(0x33).find(&tmd).unwrap();
        assert_eq!(
            (content.index, content.size, content.hash[0]),
            (1, 0x100, 9)
        );
        assert!(content.is_shared());
        assert_eq!(ContentKey::Index(1).find(&tmd), Some(content));
        assert_eq!(ContentKey::Index(2).find(&tmd), None);
        assert_eq!(Tmd::parse(&bytes[..bytes.len() - 1]), None);
        assert_eq!(Tmd::MAX_SIGNED_SIZE, 0x49e4);
    }

    #[test]
    fn tickets_are_decoded() {
        let mut bytes = vec![0; Ticket::SIGNED_SIZE];
        assert_eq!(bytes.len(), 0x2a4);
        put(&mut bytes, 0, &0x1_0001_u32.to_be_bytes());
        put(&mut bytes, 0x1bf, &[7; 16]);
        put(&mut bytes, 0x1d0, &5_u64.to_be_bytes());
        put(&mut bytes, 0x1dc, &6_u64.to_be_bytes());
        put(&mut bytes, 0x264, &[0, 0, 0, 1, 0, 0, 0, 60]);
        let ticket = Ticket::parse(&bytes).unwrap();
        assert_eq!((ticket.ticket_id(), ticket.title_id()), (5, 6));
        assert_eq!(ticket.title_key(), [7; 16]);
        assert_eq!(ticket.limits()[0], Limit { tag: 1, value: 60 });

        let mut view = [0; TicketView::SIZE];
        view[4..].copy_from_slice(&bytes[0x1d0..0x2a4]);
        let view = TicketView::new(view);
        assert_eq!((view.ticket_id(), view.title_id()), (5, 6));
        assert_eq!(view.limits(), ticket.limits());
        assert_eq!(TicketView::parse_all(&[0; 433]).len(), 2);
    }

    #[test]
    fn views_are_decoded() {
        let mut bytes = vec![0; 92 + 16];
        put(&mut bytes, 12, &0x1_0000_0002_u64.to_be_bytes());
        bytes[91] = 1;
        put(
            &mut bytes,
            92,
            &[0, 0, 0, 5, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 7],
        );
        assert_eq!(TmdView::parse(bytes[..107].to_vec()), None);
        let view = TmdView::parse(bytes).unwrap();
        assert_eq!(view.title_id(), 0x1_0000_0002);
        let content = view.contents().next().unwrap();
        assert_eq!(
            (content.id, content.index, content.kind, content.size),
            (5, 1, 2, 7)
        );
    }

    #[test]
    fn certificate_lists_are_checked() {
        let certificate = |signature: u32, sig_len: usize, kind: u8, len: usize| {
            let mut bytes = vec![0; sig_len + len];
            bytes[..4].copy_from_slice(&signature.to_be_bytes());
            bytes[sig_len + 67] = kind;
            bytes[sig_len + 135] = 9;
            bytes
        };
        // Sizes of the certificates in a retail chain.
        let mut list = certificate(0x1_0001, 0x140, 1, 0x1c0);
        list.extend(certificate(0x1_0000, 0x240, 1, 0x1c0));
        list.extend(certificate(0x1_0002, 0x80, 2, 0x100));
        assert!(is_certificate_list(&list));
        let kinds: Vec<_> = certificates(&list).map(|c| c.unwrap().kind()).collect();
        assert_eq!(kinds.len(), 3);
        assert_eq!(kinds[2], CertificateType::Ecdsa);
        assert_eq!(certificates(&list).next().unwrap().unwrap().id(), 9);
        assert!(!is_certificate_list(&list[..list.len() - 1]));
        assert!(!is_certificate_list(&[]));
    }

    #[test]
    fn content_paths_follow_the_device_format() {
        let path = |title, content| Some(ContentPath { title, content });
        assert_eq!(
            ContentPath::parse("es:00000004"),
            path(None, ContentKey::Index(4))
        );
        assert_eq!(
            ContentPath::parse("es:ID0x33"),
            path(None, ContentKey::Id(0x33))
        );
        assert_eq!(
            ContentPath::parse("es:/0000000100000002/ID00000033"),
            path(Some(0x1_0000_0002), ContentKey::Id(0x33))
        );
        for bad in ["4", "es:", "es:/", "es:/1", "es:/x/1", "es:1x", "es:+1"] {
            assert_eq!(ContentPath::parse(bad), None, "{bad}");
        }
    }
}
