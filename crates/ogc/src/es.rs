// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Hector Martin (marcan)

//! Titles that are installed on the console: their metadata, contents and start.
//!
//! Signed structures are passed as bytes. [`title`](ogc_core::title) decodes them.
//! Keys, certificates and other data of the console never come with the library.
//!
//! [`Contents`] connects this module to [`fs`].

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use ogc_hw::interrupt::IrqCell;

pub use ogc_core::title::*;

use crate::fs;
use crate::ipc::{self, Device, DmaBuf, Error, Fd, Mode, Result, Whence};
use crate::isfs::{self, flash};

/// Error codes of this module.
pub mod error {
    use super::Error;

    #[doc(alias = "ES_EINVAL")]
    pub const INVALID: Error = Error(-0x1004);
    #[doc(alias = "ES_ENOMEM")]
    pub const NO_MEMORY: Error = Error(-0x100c);
    #[doc(alias = "ES_ENOTINIT")]
    pub const NOT_INITIALIZED: Error = Error(-0x1100);
    #[doc(alias = "ES_EALIGN")]
    pub const BAD_ALIGNMENT: Error = Error(-0x1101);
}

/// Numbers of the keys that every console has.
pub mod key {
    #[doc(alias = "ES_KEY_NANDFS")]
    pub const NAND: u32 = 2;
    #[doc(alias = "ES_KEY_COMMON")]
    pub const COMMON: u32 = 4;
    #[doc(alias = "ES_KEY_BACKUP")]
    pub const BACKUP: u32 = 5;
    #[doc(alias = "ES_KEY_SDCARD")]
    pub const SD_CARD: u32 = 6;
    #[doc(alias = "ES_KEY_KOREAN")]
    pub const KOREAN: u32 = 11;
}

/// Commands of the service.
mod command {
    pub const ADD_TICKET: u32 = 0x01;
    pub const ADD_TITLE_START: u32 = 0x02;
    pub const ADD_CONTENT_START: u32 = 0x03;
    pub const ADD_CONTENT_DATA: u32 = 0x04;
    pub const ADD_CONTENT_FINISH: u32 = 0x05;
    pub const ADD_TITLE_FINISH: u32 = 0x06;
    pub const GET_DEVICE_ID: u32 = 0x07;
    pub const LAUNCH: u32 = 0x08;
    pub const OPEN_CONTENT: u32 = 0x09;
    pub const READ_CONTENT: u32 = 0x0a;
    pub const CLOSE_CONTENT: u32 = 0x0b;
    pub const GET_OWNED_TITLE_COUNT: u32 = 0x0c;
    pub const GET_OWNED_TITLES: u32 = 0x0d;
    pub const GET_TITLE_COUNT: u32 = 0x0e;
    pub const GET_TITLES: u32 = 0x0f;
    pub const GET_TITLE_CONTENT_COUNT: u32 = 0x10;
    pub const GET_TITLE_CONTENTS: u32 = 0x11;
    pub const GET_VIEW_COUNT: u32 = 0x12;
    pub const GET_VIEWS: u32 = 0x13;
    pub const GET_TMD_VIEW_SIZE: u32 = 0x14;
    pub const GET_TMD_VIEW: u32 = 0x15;
    pub const GET_CONSUMPTION: u32 = 0x16;
    pub const DELETE_TITLE: u32 = 0x17;
    pub const DELETE_TICKET: u32 = 0x18;
    pub const DI_GET_TMD_VIEW_SIZE: u32 = 0x19;
    pub const DI_GET_TMD_VIEW: u32 = 0x1a;
    pub const DI_GET_TICKET_VIEW: u32 = 0x1b;
    pub const DI_VERIFY: u32 = 0x1c;
    pub const GET_DATA_DIR: u32 = 0x1d;
    pub const GET_DEVICE_CERTIFICATE: u32 = 0x1e;
    pub const IMPORT_BOOT: u32 = 0x1f;
    pub const GET_TITLE_ID: u32 = 0x20;
    pub const SET_UID: u32 = 0x21;
    pub const DELETE_TITLE_CONTENT: u32 = 0x22;
    pub const SEEK_CONTENT: u32 = 0x23;
    pub const OPEN_TITLE_CONTENT: u32 = 0x24;
    pub const EXPORT_TITLE_INIT: u32 = 0x26;
    pub const EXPORT_CONTENT_BEGIN: u32 = 0x27;
    pub const EXPORT_CONTENT_DATA: u32 = 0x28;
    pub const EXPORT_CONTENT_END: u32 = 0x29;
    pub const EXPORT_TITLE_DONE: u32 = 0x2a;
    pub const REIMPORT_TITLE_INIT: u32 = 0x2b;
    pub const ENCRYPT: u32 = 0x2c;
    pub const DECRYPT: u32 = 0x2d;
    pub const GET_BOOT2_VERSION: u32 = 0x2e;
    pub const ADD_TITLE_CANCEL: u32 = 0x2f;
    pub const SIGN: u32 = 0x30;
    pub const VERIFY_SIGN: u32 = 0x31;
    pub const GET_STORED_CONTENT_COUNT: u32 = 0x32;
    pub const GET_STORED_CONTENTS: u32 = 0x33;
    pub const GET_STORED_TMD_SIZE: u32 = 0x34;
    pub const GET_STORED_TMD: u32 = 0x35;
    pub const GET_SHARED_CONTENT_COUNT: u32 = 0x36;
    pub const GET_SHARED_CONTENTS: u32 = 0x37;
    pub const DI_VERIFY_WITH_VIEW: u32 = 0x3b;
    pub const CHECK_HAS_KOREAN_KEY: u32 = 0x45;
}

static DEVICE: IrqCell<Option<Device>> = IrqCell::new(None);

/// Connects to the service.
#[doc(alias = "__ES_Init")]
#[doc(alias = "__ES_Reset")]
pub(crate) fn init() -> Result<()> {
    if DEVICE.with(|d| d.as_ref().is_some_and(|d| !d.is_stale())) {
        return Ok(());
    }
    let device = ipc::open("/dev/es", Mode::None)?;
    let old = DEVICE.with(|d| d.replace(device));
    drop(old);
    Ok(())
}

#[doc(alias = "__ES_Close")]
pub(crate) fn close() {
    // Closing sleeps, so it must happen outside of the cell.
    let device = DEVICE.with(Option::take);
    drop(device);
}

fn device() -> Result<Fd> {
    DEVICE
        .with(|d| d.as_ref().map(Device::fd))
        .ok_or(error::NOT_INITIALIZED)
}

fn call(command: u32, inputs: &[&[u8]], outputs: &mut [&mut [u8]]) -> Result<u32> {
    // SAFETY: the service only uses the buffers, no command takes an address.
    #[allow(unsafe_code)]
    unsafe {
        device()?.ioctlv(command, inputs, outputs)
    }
}

/// Sends a command that answers with a number.
fn number(command: u32, inputs: &[&[u8]]) -> Result<u32> {
    let mut out = [0; 4];
    call(command, inputs, &mut [&mut out])?;
    Ok(u32::from_be_bytes(out))
}

/// Reads a list with a number of items, which the command also takes.
fn list(count: u32, command: u32, size: usize, inputs: &[&[u8]]) -> Result<DmaBuf> {
    let mut out = ipc::buffer(count as usize * size);
    if count > 0 {
        let count = count.to_be_bytes();
        let inputs: Vec<&[u8]> = inputs.iter().copied().chain([&count[..]]).collect();
        call(command, &inputs, &mut [&mut out])?;
    }
    Ok(out)
}

fn u64s(bytes: &[u8]) -> Vec<u64> {
    let (words, _) = bytes.as_chunks();
    words.iter().copied().map(u64::from_be_bytes).collect()
}

fn u32s(bytes: &[u8]) -> Vec<u32> {
    let (words, _) = bytes.as_chunks();
    words.iter().copied().map(u32::from_be_bytes).collect()
}

fn check_signed(signed: &[u8]) -> Result<()> {
    split_signed(signed).map(drop).ok_or(error::INVALID)
}

fn check_tmd(signed: &[u8]) -> Result<usize> {
    let tmd = Tmd::parse(signed).ok_or(error::INVALID)?;
    if Tmd::signed_size(signed) != Some(signed.len()) {
        return Err(error::INVALID);
    }
    Ok(tmd.contents().len())
}

fn check_certificates(list: &[u8]) -> Result<()> {
    is_certificate_list(list)
        .then_some(())
        .ok_or(error::INVALID)
}

/// Copy of data at a multiple of 64 bytes, for commands that hash it in place.
struct HashInput {
    buf: DmaBuf,
    start: usize,
    len: usize,
}

impl HashInput {
    fn new(data: &[u8]) -> HashInput {
        let mut buf = ipc::buffer(data.len() + 32);
        let start = buf.as_ptr().addr() % 64;
        buf[start..start + data.len()].copy_from_slice(data);
        HashInput {
            buf,
            start,
            len: data.len(),
        }
    }

    fn get(&self) -> &[u8] {
        &self.buf[self.start..self.start + self.len]
    }
}

/// ID of the running title.
#[doc(alias = "ES_GetTitleID")]
pub fn title_id() -> Result<u64> {
    let mut out = [0; 8];
    call(command::GET_TITLE_ID, &[], &mut [&mut out])?;
    Ok(u64::from_be_bytes(out))
}

/// Takes the file permissions of another title.
#[doc(alias = "ES_SetUID")]
pub fn set_uid(title: u64) -> Result<()> {
    call(command::SET_UID, &[&title.to_be_bytes()], &mut [])?;
    // The file system remembers the permissions from when it was opened.
    isfs::reopen();
    Ok(())
}

/// Directory with the saved data of a title.
#[doc(alias = "ES_GetDataDir")]
pub fn data_dir(title: u64) -> Result<String> {
    let mut path = [0; 30];
    call(
        command::GET_DATA_DIR,
        &[&title.to_be_bytes()],
        &mut [&mut path],
    )?;
    let end = path.iter().position(|&c| c == 0).unwrap_or(path.len());
    Ok(String::from_utf8_lossy(&path[..end]).into_owned())
}

fn launch_with(title: u64, view: &TicketView, background: bool) -> Result<()> {
    let inputs = vec![
        ipc::buffer_of(&title.to_be_bytes()),
        ipc::buffer_of(view.as_bytes()),
    ];
    // SAFETY: the command only reads its inputs.
    #[allow(unsafe_code)]
    unsafe { device()?.ioctlv_restart(command::LAUNCH, inputs, background) }.map(drop)
}

/// Starts a title in place of this program. It only returns when that fails.
/// [`wiilaunch::launch`](crate::wiilaunch::launch) also prepares the title.
#[doc(alias = "ES_LaunchTitle")]
pub fn launch(title: u64, view: &TicketView) -> Result<()> {
    launch_with(title, view, false)
}

/// Starts another system program while this program keeps running.
#[doc(alias = "ES_LaunchTitleBackground")]
pub(crate) fn launch_in_background(title: u64, view: &TicketView) -> Result<()> {
    launch_with(title, view, true)
}

/// Views of the tickets for a title.
#[doc(alias = "ES_GetNumTicketViews")]
#[doc(alias = "ES_GetTicketViews")]
pub fn ticket_views(title: u64) -> Result<Vec<TicketView>> {
    let title = title.to_be_bytes();
    let count = number(command::GET_VIEW_COUNT, &[&title])?;
    let views = list(count, command::GET_VIEWS, TicketView::SIZE, &[&title])?;
    Ok(TicketView::parse_all(&views))
}

/// Titles that the console has a ticket for.
#[doc(alias = "ES_GetNumOwnedTitles")]
#[doc(alias = "ES_GetOwnedTitles")]
pub fn owned_titles() -> Result<Vec<u64>> {
    let count = number(command::GET_OWNED_TITLE_COUNT, &[])?;
    Ok(u64s(&list(count, command::GET_OWNED_TITLES, 8, &[])?))
}

/// Titles that are installed.
#[doc(alias = "ES_GetNumTitles")]
#[doc(alias = "ES_GetTitles")]
pub fn titles() -> Result<Vec<u64>> {
    let count = number(command::GET_TITLE_COUNT, &[])?;
    Ok(u64s(&list(count, command::GET_TITLES, 8, &[])?))
}

/// IDs of the contents in signed metadata that the console has stored.
#[doc(alias = "ES_GetNumStoredTMDContents")]
#[doc(alias = "ES_GetStoredTMDContents")]
pub fn stored_contents(tmd: &[u8]) -> Result<Vec<u32>> {
    check_signed(tmd)?;
    if tmd.len() > Tmd::MAX_SIGNED_SIZE {
        return Err(error::INVALID);
    }
    let tmd = HashInput::new(tmd);
    let count = number(command::GET_STORED_CONTENT_COUNT, &[tmd.get()])?;
    Ok(u32s(&list(
        count,
        command::GET_STORED_CONTENTS,
        4,
        &[tmd.get()],
    )?))
}

/// IDs of the contents of a title that are installed.
#[doc(alias = "ES_GetTitleContentsCount")]
#[doc(alias = "ES_GetTitleContents")]
pub fn title_contents(title: u64) -> Result<Vec<u32>> {
    let title = title.to_be_bytes();
    let count = number(command::GET_TITLE_CONTENT_COUNT, &[&title])?;
    Ok(u32s(&list(
        count,
        command::GET_TITLE_CONTENTS,
        4,
        &[&title],
    )?))
}

/// Size of the signed metadata of an installed title.
#[doc(alias = "ES_GetStoredTMDSize")]
pub fn stored_tmd_size(title: u64) -> Result<u32> {
    number(command::GET_STORED_TMD_SIZE, &[&title.to_be_bytes()])
}

/// Signed metadata of an installed title.
#[doc(alias = "ES_GetStoredTMD")]
pub fn stored_tmd(title: u64) -> Result<Vec<u8>> {
    let size = stored_tmd_size(title)?;
    if size as usize > Tmd::MAX_SIGNED_SIZE {
        return Err(error::INVALID);
    }
    Ok(list(size, command::GET_STORED_TMD, 1, &[&title.to_be_bytes()])?.to_vec())
}

/// Public part of the metadata of an installed title.
#[doc(alias = "ES_GetTMDViewSize")]
#[doc(alias = "ES_GetTMDView")]
pub fn tmd_view(title: u64) -> Result<TmdView> {
    let title = title.to_be_bytes();
    let size = number(command::GET_TMD_VIEW_SIZE, &[&title])?;
    let view = list(size, command::GET_TMD_VIEW, 1, &[&title])?;
    TmdView::parse(view.to_vec()).ok_or(error::INVALID)
}

/// How much of each limit in a ticket was used.
#[doc(alias = "ES_GetConsumptionCount")]
#[doc(alias = "ES_GetConsumption")]
pub fn consumption(ticket: u64) -> Result<Vec<Limit>> {
    let ticket = ticket.to_be_bytes();
    let mut count = [0; 4];
    call(
        command::GET_CONSUMPTION,
        &[&ticket],
        &mut [&mut [], &mut count],
    )?;
    let mut limits = vec![0; u32::from_be_bytes(count) as usize * Limit::SIZE];
    if !limits.is_empty() {
        call(
            command::GET_CONSUMPTION,
            &[&ticket],
            &mut [&mut limits, &mut count],
        )?;
    }
    Ok(Limit::parse_all(&limits).collect())
}

/// Public part of signed metadata, or of the title on the disc without it.
#[doc(alias = "ES_DiGetTMDViewSize")]
#[doc(alias = "ES_DiGetTMDView")]
pub fn di_tmd_view(tmd: Option<&[u8]>) -> Result<TmdView> {
    let tmd = match tmd {
        Some(tmd) => {
            check_tmd(tmd)?;
            tmd
        }
        None => &[],
    };
    let size = number(command::DI_GET_TMD_VIEW_SIZE, &[tmd])?;
    let view = list(size, command::DI_GET_TMD_VIEW, 1, &[tmd])?;
    TmdView::parse(view.to_vec()).ok_or(error::INVALID)
}

/// View of a signed ticket, or of the title on the disc without it.
#[doc(alias = "ES_DiGetTicketView")]
pub fn di_ticket_view(ticket: Option<&[u8]>) -> Result<TicketView> {
    if ticket.is_some_and(|t| t.len() != Ticket::SIGNED_SIZE) {
        return Err(error::INVALID);
    }
    let mut view = [0; TicketView::SIZE];
    call(
        command::DI_GET_TICKET_VIEW,
        &[ticket.unwrap_or_default()],
        &mut [&mut view],
    )?;
    Ok(TicketView::new(view))
}

/// Hashes of the contents that titles share.
#[doc(alias = "ES_GetNumSharedContents")]
#[doc(alias = "ES_GetSharedContents")]
pub fn shared_contents() -> Result<Vec<[u8; 20]>> {
    let count = number(command::GET_SHARED_CONTENT_COUNT, &[])?;
    let hashes = list(count, command::GET_SHARED_CONTENTS, 20, &[])?;
    Ok(hashes.as_chunks().0.to_vec())
}

/// Connects again, because the service keeps permissions per connection.
fn reconnect() -> Result<()> {
    close();
    init()
}

/// Takes the permissions of the title that the signed structures describe.
/// Returns the number of its key.
#[doc(alias = "ES_Identify")]
pub fn identify(certificates: &[u8], tmd: &[u8], ticket: &[u8]) -> Result<u32> {
    if ticket.len() != Ticket::SIGNED_SIZE || tmd.len() > Tmd::MAX_SIGNED_SIZE {
        return Err(error::INVALID);
    }
    check_signed(ticket)?;
    check_certificates(certificates)?;
    let contents = Tmd::parse(tmd).ok_or(error::INVALID)?.contents().len();
    let mut key = [0; 4];
    let mut hashes = vec![0; contents * 20];
    call(
        command::DI_VERIFY,
        &[certificates, &[], ticket, tmd],
        &mut [&mut key, &mut hashes],
    )?;
    reconnect()?;
    Ok(u32::from_be_bytes(key))
}

/// Same as [`identify`] with the view of a ticket that the console has. The
/// certificates may be empty, and otherwise fill a multiple of 64 bytes.
#[doc(alias = "ES_DiVerifyWithTicketView")]
pub fn identify_with_view(certificates: &[u8], tmd: &[u8], view: &TicketView) -> Result<u32> {
    let contents = check_tmd(tmd)?;
    if !certificates.is_empty() {
        check_certificates(certificates)?;
    }
    if !certificates.len().is_multiple_of(64) {
        return Err(error::INVALID);
    }
    let mut key = [0; 4];
    let mut hashes = vec![0; contents * 20];
    call(
        command::DI_VERIFY_WITH_VIEW,
        &[certificates, &[], view.as_bytes(), tmd],
        &mut [&mut key, &mut hashes],
    )?;
    reconnect()?;
    Ok(u32::from_be_bytes(key))
}

/// Installs a signed ticket. The revocation list may be empty.
#[doc(alias = "ES_AddTicket")]
pub fn add_ticket(ticket: &[u8], certificates: &[u8], revocations: &[u8]) -> Result<()> {
    if ticket.len() != Ticket::SIGNED_SIZE {
        return Err(error::INVALID);
    }
    check_signed(ticket)?;
    if !revocations.is_empty() {
        check_signed(revocations)?;
    }
    check_certificates(certificates)?;
    call(
        command::ADD_TICKET,
        &[ticket, certificates, revocations],
        &mut [],
    )
    .map(drop)
}

/// Removes a ticket.
#[doc(alias = "ES_DeleteTicket")]
pub fn delete_ticket(view: &TicketView) -> Result<()> {
    call(command::DELETE_TICKET, &[view.as_bytes()], &mut []).map(drop)
}

/// Export of an installed title. One can run at a time.
#[derive(Debug)]
pub struct Export {
    title: u64,
}

impl Export {
    /// Starts the export and fills `tmd` with the signed metadata, whose size is
    /// [`stored_tmd_size`].
    #[doc(alias = "ES_ExportTitleInit")]
    pub fn begin(title: u64, tmd: &mut [u8]) -> Result<Export> {
        if tmd.is_empty() || tmd.len() > Tmd::MAX_SIGNED_SIZE {
            return Err(error::INVALID);
        }
        call(
            command::EXPORT_TITLE_INIT,
            &[&title.to_be_bytes()],
            &mut [tmd],
        )?;
        Ok(Export { title })
    }

    /// Opens a content for [`read`](Self::read).
    #[doc(alias = "ES_ExportContentBegin")]
    pub fn begin_content(&mut self, content: u32) -> Result<u32> {
        let inputs: [&[u8]; 2] = [&self.title.to_be_bytes(), &content.to_be_bytes()];
        call(command::EXPORT_CONTENT_BEGIN, &inputs, &mut [])
    }

    /// Reads the next encrypted bytes. The size must be a multiple of 32.
    #[doc(alias = "ES_ExportContentData")]
    pub fn read(&mut self, content: u32, data: &mut [u8]) -> Result<u32> {
        if data.is_empty() || !data.len().is_multiple_of(32) {
            return Err(error::BAD_ALIGNMENT);
        }
        call(
            command::EXPORT_CONTENT_DATA,
            &[&content.to_be_bytes()],
            &mut [data],
        )
    }

    /// Closes a content.
    #[doc(alias = "ES_ExportContentEnd")]
    pub fn end_content(&mut self, content: u32) -> Result<()> {
        call(
            command::EXPORT_CONTENT_END,
            &[&content.to_be_bytes()],
            &mut [],
        )
        .map(drop)
    }

    /// Ends the export.
    #[doc(alias = "ES_ExportTitleDone")]
    pub fn finish(self) -> Result<()> {
        call(command::EXPORT_TITLE_DONE, &[], &mut []).map(drop)
    }
}

/// Installation of a title. One can run at a time. It is canceled when it is
/// dropped before [`finish`](Self::finish).
#[derive(Debug)]
pub struct Import {
    title: u64,
}

impl Import {
    /// Starts the installation with signed metadata. The revocation list may be
    /// empty.
    #[doc(alias = "ES_AddTitleStart")]
    pub fn begin(tmd: &[u8], certificates: &[u8], revocations: &[u8]) -> Result<Import> {
        check_tmd(tmd)?;
        if !revocations.is_empty() {
            check_signed(revocations)?;
        }
        check_certificates(certificates)?;
        let inputs = [tmd, certificates, revocations, &[0, 0, 0, 1]];
        call(command::ADD_TITLE_START, &inputs, &mut [])?;
        Import::of(tmd)
    }

    /// Starts to replace contents of an installed title.
    #[doc(alias = "ES_ReimportTitleInit")]
    pub fn begin_again(tmd: &[u8]) -> Result<Import> {
        check_tmd(tmd)?;
        call(command::REIMPORT_TITLE_INIT, &[tmd], &mut [])?;
        Import::of(tmd)
    }

    fn of(tmd: &[u8]) -> Result<Import> {
        let title = Tmd::parse(tmd).ok_or(error::INVALID)?.title_id();
        Ok(Import { title })
    }

    /// Starts a content and returns the number for the other calls.
    #[doc(alias = "ES_AddContentStart")]
    pub fn begin_content(&mut self, content: u32) -> Result<u32> {
        let inputs: [&[u8]; 2] = [&self.title.to_be_bytes(), &content.to_be_bytes()];
        call(command::ADD_CONTENT_START, &inputs, &mut [])
    }

    /// Adds encrypted bytes to a content.
    #[doc(alias = "ES_AddContentData")]
    pub fn write(&mut self, content: u32, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Err(error::INVALID);
        }
        call(
            command::ADD_CONTENT_DATA,
            &[&content.to_be_bytes(), data],
            &mut [],
        )
        .map(drop)
    }

    /// Ends a content.
    #[doc(alias = "ES_AddContentFinish")]
    pub fn end_content(&mut self, content: u32) -> Result<()> {
        call(
            command::ADD_CONTENT_FINISH,
            &[&content.to_be_bytes()],
            &mut [],
        )
        .map(drop)
    }

    /// Completes the installation.
    #[doc(alias = "ES_AddTitleFinish")]
    pub fn finish(self) -> Result<()> {
        let result = call(command::ADD_TITLE_FINISH, &[], &mut []).map(drop);
        if result.is_ok() {
            core::mem::forget(self);
        }
        result
    }
}

impl Drop for Import {
    #[doc(alias = "ES_AddTitleCancel")]
    fn drop(&mut self) {
        let _ = call(command::ADD_TITLE_CANCEL, &[], &mut []);
    }
}

/// Installs a new second stage boot loader. A wrong one makes the console
/// unusable.
#[doc(alias = "ES_ImportBoot")]
pub fn import_boot(
    ticket: &[u8],
    ticket_certificates: &[u8],
    tmd: &[u8],
    tmd_certificates: &[u8],
    content: &[u8],
) -> Result<()> {
    let inputs = [
        ticket,
        ticket_certificates,
        tmd,
        tmd_certificates,
        &[],
        content,
    ];
    if inputs.iter().filter(|i| i.is_empty()).count() > 1 {
        return Err(error::INVALID);
    }
    call(command::IMPORT_BOOT, &inputs, &mut []).map(drop)
}

/// Removes a title with its ticket.
#[doc(alias = "ES_DeleteTitle")]
pub fn delete_title(title: u64) -> Result<()> {
    call(command::DELETE_TITLE, &[&title.to_be_bytes()], &mut []).map(drop)
}

/// Removes the contents of a title and keeps its saved data.
#[doc(alias = "ES_DeleteTitleContent")]
pub fn delete_title_contents(title: u64) -> Result<()> {
    call(
        command::DELETE_TITLE_CONTENT,
        &[&title.to_be_bytes()],
        &mut [],
    )
    .map(drop)
}

fn crypt(
    command: u32,
    key: u32,
    iv: &mut [u8; 16],
    source: &[u8],
    target: &mut [u8],
) -> Result<()> {
    if source.is_empty() || source.len() != target.len() {
        return Err(error::INVALID);
    }
    if !source.len().is_multiple_of(16) {
        return Err(error::BAD_ALIGNMENT);
    }
    let first = *iv;
    call(
        command,
        &[&key.to_be_bytes(), &first, source],
        &mut [iv, target],
    )
    .map(drop)
}

/// Encrypts whole blocks with a [`key`] of the console. `iv` becomes the one for
/// the data that follows.
#[doc(alias = "ES_Encrypt")]
pub fn encrypt(key: u32, iv: &mut [u8; 16], source: &[u8], target: &mut [u8]) -> Result<()> {
    crypt(command::ENCRYPT, key, iv, source, target)
}

/// Decrypts whole blocks with a [`key`] of the console. `iv` becomes the one for
/// the data that follows.
#[doc(alias = "ES_Decrypt")]
pub fn decrypt(key: u32, iv: &mut [u8; 16], source: &[u8], target: &mut [u8]) -> Result<()> {
    crypt(command::DECRYPT, key, iv, source, target)
}

/// Size of a signature by the console.
pub const SIGNATURE_SIZE: usize = 0x3c;
/// Size of a certificate of the console.
pub const CERTIFICATE_SIZE: usize = 0x180;

/// Signs up to 64 KB with the key of the running title. Returns the signature
/// and the certificate for it.
#[doc(alias = "ES_Sign")]
pub fn sign(data: &[u8]) -> Result<([u8; SIGNATURE_SIZE], [u8; CERTIFICATE_SIZE])> {
    if data.is_empty() || data.len() > 0x1_0000 {
        return Err(error::INVALID);
    }
    let data = HashInput::new(data);
    let (mut signature, mut certificate) = ([0; SIGNATURE_SIZE], [0; CERTIFICATE_SIZE]);
    call(
        command::SIGN,
        &[data.get()],
        &mut [&mut signature, &mut certificate],
    )?;
    Ok((signature, certificate))
}

/// Checks a signature from [`sign`].
#[doc(alias = "ES_VerifySign")]
pub fn verify(data: &[u8], signature: &[u8; SIGNATURE_SIZE], certificates: &[u8]) -> Result<()> {
    if data.is_empty() || data.len() > 0x1_0000 {
        return Err(error::INVALID);
    }
    check_certificates(certificates)?;
    let data = HashInput::new(data);
    call(
        command::VERIFY_SIGN,
        &[data.get(), signature, certificates],
        &mut [],
    )
    .map(drop)
}

/// Certificate of the console.
#[doc(alias = "ES_GetDeviceCert")]
pub fn device_certificate() -> Result<[u8; CERTIFICATE_SIZE]> {
    let mut certificate = [0; CERTIFICATE_SIZE];
    call(
        command::GET_DEVICE_CERTIFICATE,
        &[],
        &mut [&mut certificate],
    )?;
    Ok(certificate)
}

/// Number of the console.
#[doc(alias = "ES_GetDeviceID")]
pub fn device_id() -> Result<u32> {
    number(command::GET_DEVICE_ID, &[])
}

/// Version of the second stage boot loader.
#[doc(alias = "ES_GetBoot2Version")]
pub fn boot2_version() -> Result<u32> {
    number(command::GET_BOOT2_VERSION, &[])
}

/// Succeeds when the console has the key for Korean titles.
#[doc(alias = "ES_CheckHasKoreanKey")]
pub fn check_korean_key() -> Result<()> {
    call(command::CHECK_HAS_KOREAN_KEY, &[], &mut []).map(drop)
}

/// Content of a title that is open for reading.
#[derive(Debug)]
pub struct ContentFile {
    fd: u32,
    title: Option<u64>,
    content: Content,
}

impl ContentFile {
    /// Opens a content of the running title, or of another one.
    #[doc(alias = "ES_OpenContent")]
    #[doc(alias = "ES_OpenTitleContent")]
    pub fn open(path: ContentPath) -> Result<ContentFile> {
        let running = title_id()?;
        let content = content_info(path, running)?;
        let index = u32::from(content.index).to_be_bytes();
        let title = path.title.filter(|&title| title != running);
        let fd = match title {
            None => call(command::OPEN_CONTENT, &[&index], &mut [])?,
            Some(title) => {
                let views = ticket_views(title)?;
                let view = views.first().ok_or(ipc::Error::NOT_FOUND)?;
                let inputs: [&[u8]; 3] = [&title.to_be_bytes(), view.as_bytes(), &index];
                call(command::OPEN_TITLE_CONTENT, &inputs, &mut [])?
            }
        };
        Ok(ContentFile { fd, title, content })
    }

    /// Description of the content.
    pub fn content(&self) -> &Content {
        &self.content
    }

    /// The title, unless it is the running one.
    pub fn title(&self) -> Option<u64> {
        self.title
    }

    /// Reads up to `data.len()` bytes and returns how many there were.
    #[doc(alias = "ES_ReadContent")]
    pub fn read(&mut self, data: &mut [u8]) -> Result<u32> {
        if data.is_empty() {
            return Ok(0);
        }
        call(
            command::READ_CONTENT,
            &[&self.fd.to_be_bytes()],
            &mut [data],
        )
    }

    /// Moves the position and returns the new one.
    #[doc(alias = "ES_SeekContent")]
    pub fn seek(&mut self, to: i32, whence: Whence) -> Result<u32> {
        let inputs: [&[u8]; 3] = [
            &self.fd.to_be_bytes(),
            &to.to_be_bytes(),
            &(whence as u32).to_be_bytes(),
        ];
        call(command::SEEK_CONTENT, &inputs, &mut [])
    }
}

impl Drop for ContentFile {
    #[doc(alias = "ES_CloseContent")]
    fn drop(&mut self) {
        let _ = call(command::CLOSE_CONTENT, &[&self.fd.to_be_bytes()], &mut []);
    }
}

fn content_info(path: ContentPath, running: u64) -> Result<Content> {
    let tmd = stored_tmd(path.title.unwrap_or(running))?;
    let tmd = Tmd::parse(&tmd).ok_or(error::INVALID)?;
    path.content.find(&tmd).ok_or(Error::NOT_FOUND)
}

/// Describes a content without opening it.
pub fn content(path: ContentPath) -> Result<Content> {
    content_info(path, title_id()?)
}

/// The contents of titles as a device for [`fs::mount`](crate::fs::mount).
///
/// Paths have the format of [`ContentPath`], so the usual name is `es`. The device
/// can only read files, and does not list them.
#[derive(Clone, Copy, Debug)]
pub struct Contents;

fn content_path(path: &str) -> fs::Result<ContentPath> {
    let path = path.trim_start_matches('/');
    // Only a path with a title keeps its slash.
    let start = if path.contains('/') { "es:/" } else { "es:" };
    ContentPath::parse(&[start, path].concat()).ok_or(fs::Error::InvalidPath)
}

fn file_metadata(content: &Content) -> fs::Metadata {
    fs::Metadata {
        inode: content.id.into(),
        ..fs::Metadata::new(fs::EntryKind::File, content.size)
    }
}

impl fs::FileSystem for Contents {
    type File = ContentFile;

    fn open(&mut self, path: &str, options: &fs::OpenOptions) -> fs::Result<ContentFile> {
        if options.can_change() {
            return Err(fs::Error::ReadOnly);
        }
        ContentFile::open(content_path(path)?).map_err(flash::error)
    }

    fn read(
        &mut self,
        file: &mut ContentFile,
        offset: u64,
        buffer: &mut [u8],
    ) -> fs::Result<usize> {
        if offset >= file.content.size {
            return Ok(0);
        }
        let to = i32::try_from(offset).map_err(|_| fs::Error::InvalidInput)?;
        file.seek(to, Whence::Start).map_err(flash::error)?;
        Ok(file.read(buffer).map_err(flash::error)? as usize)
    }

    fn file_metadata(&mut self, file: &mut ContentFile) -> fs::Result<fs::Metadata> {
        Ok(file_metadata(&file.content))
    }

    fn metadata(&mut self, path: &str) -> fs::Result<fs::Metadata> {
        let content = content(content_path(path)?).map_err(flash::error)?;
        Ok(file_metadata(&content))
    }

    fn read_dir(&mut self, _: &str) -> fs::Result<Vec<fs::DirEntry>> {
        Err(fs::Error::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_of_the_device_name_contents() {
        let path = |title, content| Ok(ContentPath { title, content });
        assert_eq!(content_path("/4"), path(None, ContentKey::Index(4)));
        assert_eq!(content_path("/ID33"), path(None, ContentKey::Id(0x33)));
        assert_eq!(
            content_path("/100000002/ID33"),
            path(Some(0x1_0000_0002), ContentKey::Id(0x33))
        );
        assert_eq!(content_path("/"), Err(fs::Error::InvalidPath));
    }
}
