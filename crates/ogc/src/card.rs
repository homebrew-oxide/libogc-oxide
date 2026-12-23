// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute)

//! GameCube memory cards.
//!
//! All functions sleep until the card is done. Use a thread to do other things in
//! the meantime.

use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::time::Duration;

pub use ogc_core::card::{
    Attributes, BANNER_HEIGHT, BANNER_WIDTH, BannerFormat, Entry, Error, Geometry, ICON_HEIGHT,
    ICON_WIDTH, IconFormat, IconSpeed, Image, Images, MAX_FILES, MAX_ICONS, NAME_LEN, Owner,
};
use ogc_core::card::{Cipher, PAGE_SIZE, READ_SIZE, SYSTEM_BLOCKS, SYSTEM_SIZE, Serial, System};
use ogc_core::rom_font::Encoding;
use ogc_hw::dma::DmaBuf;
use ogc_hw::interrupt::{self, IrqCell};
use ogc_hw::mem;
use ogc_hw::mmio::{Block, Reg};

use crate::dsp::{self, Event, Program, Task};
use crate::exi::{self, Bus, Channel, Device, Flags, Presence, Selected, Speed};
use crate::sync::WaitQueue;
use crate::system;
use crate::time::{self, CLOCK};

/// Result of an operation on a card.
#[doc(alias = "CARD_ERROR_READY")]
pub type Result<T> = core::result::Result<T, Error>;

// SAFETY: the register only reports the state of the video output.
#[allow(unsafe_code)]
const VIDEO_STATUS: Reg<u16> = unsafe { Block::new(mem::IO_VI) }.half(0x6e);

/// Slot for a memory card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    #[doc(alias = "CARD_SLOTA")]
    A = 0,
    #[doc(alias = "CARD_SLOTB")]
    B = 1,
}

impl Slot {
    fn channel(self) -> Channel {
        match self {
            Slot::A => Channel::Zero,
            Slot::B => Channel::One,
        }
    }

    fn watch(self) -> &'static Watch {
        &WATCHES[self as usize]
    }
}

/// Function that is called when a card is removed. It runs as an interrupt
/// handler.
#[doc(alias = "cardcallback")]
pub type RemovalCallback = fn(Slot);

/// Progress of an erase or write.
#[derive(Clone, Copy)]
enum Operation {
    None,
    Running,
    /// The status that the card had at the end.
    Done(Result<u8>),
}

/// What interrupt handlers tell the thread that uses a card.
struct Watch {
    queue: WaitQueue,
    is_mounted: AtomicBool,
    operation: IrqCell<Operation>,
    is_removed: AtomicBool,
    /// The file system on the card is changing.
    is_changing: AtomicBool,
    on_removal: IrqCell<Option<RemovalCallback>>,
}

static WATCHES: [Watch; 2] = [const {
    Watch {
        queue: WaitQueue::new(),
        is_mounted: AtomicBool::new(false),
        operation: IrqCell::new(Operation::None),
        is_removed: AtomicBool::new(false),
        is_changing: AtomicBool::new(false),
        on_removal: IrqCell::new(None),
    }
}; 2];

impl Watch {
    /// Sleeps until the card finished an operation, and returns its status.
    fn wait(&self, timeout: Duration) -> Result<u8> {
        let _guard = interrupt::disable();
        let end = time::ticks() + CLOCK.duration_to_ticks(timeout);
        loop {
            if let Operation::Done(status) = self.operation.with(|o| *o) {
                return status;
            }
            if self.is_removed.load(Relaxed) {
                return Err(Error::NoCard);
            }
            let left = end.saturating_sub(time::ticks());
            if left == 0 {
                return Err(Error::Io);
            }
            self.queue.wait_timeout(CLOCK.ticks_to_duration(left));
        }
    }
}

fn slot_of(channel: Channel) -> Slot {
    match channel {
        Channel::One => Slot::B,
        _ => Slot::A,
    }
}

#[doc(alias = "__card_exihandler")]
fn on_done(channel: Channel, device: Device) {
    // The card asks for this interrupt until its status is cleared.
    let status = exi::try_lock(channel, device)
        .ok_or(Error::Io)
        .and_then(|mut bus| take_status(&mut bus));
    let watch = slot_of(channel).watch();
    watch.operation.with(|operation| {
        if let Operation::Running = operation {
            *operation = Operation::Done(status);
        }
    });
    watch.queue.broadcast();
}

#[doc(alias = "__card_exthandler")]
fn on_removed(channel: Channel, _: Device) {
    let slot = slot_of(channel);
    let watch = slot.watch();
    watch.is_removed.store(true, Relaxed);
    watch.queue.broadcast();
    if let Some(callback) = watch.on_removal.with(Option::take) {
        callback(slot);
    }
}

/// Holds a reset back while a file system is changing.
#[doc(alias = "__card_onreset")]
fn on_reset(last: bool) -> bool {
    last || WATCHES.iter().all(|w| !w.is_changing.load(Relaxed))
}

/// Program for the signal processor that finds the key of a locked card.
///
/// Cards are locked after they are inserted, and the boot ROM only unlocks the
/// ones that it uses. This crate has no such program.
#[derive(Clone, Copy, Debug)]
pub struct UnlockProgram<'a>(&'a [u8]);

impl<'a> UnlockProgram<'a> {
    /// # Safety
    ///
    /// The program must follow the protocol for tasks and only write to the
    /// buffer that it gets by mail, and to the start of audio memory or MEM2.
    #[allow(unsafe_code)]
    pub unsafe fn new(code: &'a [u8]) -> Self {
        Self(code)
    }
}

/// Checks a slot and returns the size of its card.
#[doc(alias = "CARD_Probe")]
#[doc(alias = "CARD_ProbeEx")]
pub fn probe(slot: Slot) -> Result<Geometry> {
    let channel = slot.channel();
    match exi::probe(channel) {
        Presence::Ready => {}
        Presence::Busy => return Err(Error::Busy),
        Presence::Empty => return Err(Error::NoCard),
    }
    let id = exi::device_id(channel, Device::Zero).ok_or(Error::Busy)?;
    Geometry::from_id(id).ok_or(Error::WrongDevice)
}

const STATUS_UNLOCKED: u8 = 0x40;
const STATUS_ERRORS: u8 = 0x18;
/// Bytes that pass while the card looks for data.
static DUMMY: [u8; READ_SIZE] = [0xff; READ_SIZE];

/// Access to the memory of a card.
#[derive(Debug)]
struct Port {
    slot: Slot,
    geometry: Geometry,
}

impl Drop for Port {
    #[doc(alias = "__card_dounmount")]
    fn drop(&mut self) {
        let channel = self.slot.channel();
        exi::set_interrupt_handler(channel, None);
        exi::detach(channel);
        let watch = self.slot.watch();
        watch.on_removal.with(Option::take);
        watch.is_mounted.store(false, Relaxed);
    }
}

fn select(bus: &mut Bus) -> Result<Selected<'_>> {
    bus.select(Speed::Mhz16).ok_or(Error::NoCard)
}

fn finish(card: Selected<'_>) -> Result<()> {
    card.finish().map_err(|_| Error::NoCard)
}

#[doc(alias = "ogc_card_readstatus")]
fn read_status(bus: &mut Bus) -> Result<u8> {
    let mut status = [0];
    let mut card = select(bus)?;
    card.write(&[0x83, 0]);
    card.read(&mut status);
    finish(card)?;
    Ok(status[0])
}

fn command(bus: &mut Bus, bytes: &[u8]) -> Result<()> {
    let mut card = select(bus)?;
    card.write(bytes);
    finish(card)
}

#[doc(alias = "__card_clearstatus")]
fn clear_status(bus: &mut Bus) -> Result<()> {
    command(bus, &[0x89])
}

/// Reads the status and clears it.
fn take_status(bus: &mut Bus) -> Result<u8> {
    let status = read_status(bus)?;
    clear_status(bus)?;
    Ok(status)
}

impl Port {
    /// Takes over a slot and unlocks its card.
    #[doc(alias = "__card_domount")]
    fn open(slot: Slot, unlock: Option<UnlockProgram<'_>>) -> Result<Port> {
        static HOLDS_RESET: AtomicBool = AtomicBool::new(false);
        if !HOLDS_RESET.swap(true, Relaxed) {
            system::on_reset(127, on_reset);
        }
        let channel = slot.channel();
        let watch = slot.watch();
        if watch.is_mounted.swap(true, Relaxed) {
            return Err(Error::Busy);
        }
        let attach = || {
            if exi::state(channel).contains(Flags::ATTACHED) {
                return Err(Error::WrongDevice);
            }
            let geometry = probe(slot)?;
            watch.is_removed.store(false, Relaxed);
            if !exi::attach(channel, Some(on_removed)) {
                return Err(Error::NoCard);
            }
            Ok(geometry)
        };
        let geometry = attach().inspect_err(|_| watch.is_mounted.store(false, Relaxed))?;
        let port = Port { slot, geometry };

        let mut bus = port.lock();
        clear_status(&mut bus)?;
        if read_status(&mut bus)? & STATUS_UNLOCKED == 0 {
            let program = unlock.ok_or(Error::Locked)?;
            let id = port.unlock(&mut bus, program)?;
            drop(bus);
            system::update_settings(|s| s.set_flash_id(slot as usize, &id));
            bus = port.lock();
        } else if system::settings().flash_id(slot as usize).is_none() {
            // Whoever unlocked the card stored its number.
            return Err(Error::Io);
        }
        command(&mut bus, &[0x81, 1])?;
        exi::set_interrupt_handler(channel, Some(on_done));
        drop(bus);
        Ok(port)
    }

    fn lock(&self) -> Bus {
        exi::lock(self.slot.channel(), Device::Zero)
    }

    /// Reads a locked card, whose answers are hidden.
    fn read_hidden(&self, bus: &mut Bus, address: u32, first: bool, data: &mut [u8]) -> Result<()> {
        let mut card = select(bus)?;
        card.write(&ogc_core::card::unlock_command(address, first));
        card.write(&DUMMY[..self.geometry.latency]);
        card.read(data);
        finish(card)
    }

    /// Unlocks the card and returns the number of its flash memory.
    #[doc(alias = "__dounlock")]
    fn unlock(&self, bus: &mut Bus, program: UnlockProgram<'_>) -> Result<[u8; 12]> {
        const CHALLENGE: usize = 20;
        let dummy_len = || ogc_core::card::dummy_len(time::tick);
        let mut data = [0; 64];

        let address = ogc_core::card::first_address(time::tick());
        let len = dummy_len();
        self.read_hidden(bus, address, true, &mut data[..len])?;
        let mut cipher = Cipher::start(address, len);
        let len = dummy_len();
        self.read_hidden(bus, 0, false, &mut data[..CHALLENGE + len])?;
        let answer = data.first_chunk().expect("the buffer is larger");
        let [a, b, c, challenge @ ..] = cipher.decode_challenge(answer, len);

        let key = find_key(program, challenge)?;
        let len = dummy_len();
        let address = cipher.apply(key) & !0xffff;
        self.read_hidden(bus, address, false, &mut data[..len])?;
        cipher.advance((len + self.geometry.latency + 4) * 8 + 1);
        let len = dummy_len();
        let address = cipher.apply(key << 16) & !0xffff;
        self.read_hidden(bus, address, false, &mut data[..len])?;
        if read_status(bus)? & STATUS_UNLOCKED == 0 {
            return Err(Error::Io);
        }
        let mut id = [0; 12];
        for (bytes, word) in id.as_chunks_mut::<4>().0.iter_mut().zip([a, b, c]) {
            *bytes = word.to_be_bytes();
        }
        Ok(id)
    }

    /// Starts an operation and waits for its end. The card tries three times.
    #[doc(alias = "__retry")]
    fn run(&self, timeout: Duration, bytes: &[&[u8]]) -> Result<()> {
        const TRIES: usize = 3;
        let watch = self.slot.watch();
        for _ in 0..TRIES {
            watch.operation.with(|o| *o = Operation::Running);
            let mut bus = self.lock();
            let mut card = select(&mut bus)?;
            for part in bytes {
                card.write(part);
            }
            finish(card)?;
            // The interrupt only arrives while the bus is free.
            drop(bus);
            if watch.wait(timeout)? & STATUS_ERRORS == 0 {
                return Ok(());
            }
        }
        Err(Error::Io)
    }

    #[doc(alias = "ogc_card_sectorerase")]
    fn erase(&self, address: usize) -> Result<()> {
        let timeout = Duration::from_secs(2 * (self.geometry.sector_size / 0x2000) as u64);
        let command = ogc_core::card::page_command(0xf1, address);
        self.run(timeout, &[&command[..3]])
    }

    /// Writes whole pages to erased memory.
    #[doc(alias = "ogc_card_write")]
    #[doc(alias = "ogc_card_writepage")]
    fn write(&self, address: usize, data: &[u8]) -> Result<()> {
        // A page goes out in a single transfer when its memory is aligned.
        let mut page = DmaBuf::zeroed(PAGE_SIZE);
        for (index, data) in data.as_chunks::<PAGE_SIZE>().0.iter().enumerate() {
            let command = ogc_core::card::page_command(0xf2, address + index * PAGE_SIZE);
            page.copy_from_slice(data);
            self.run(Duration::from_millis(100), &[&command, &page])?;
        }
        Ok(())
    }

    /// Reads any range.
    #[doc(alias = "ogc_card_read")]
    #[doc(alias = "ogc_card_readsegment")]
    fn read(&self, mut address: usize, mut data: &mut [u8]) -> Result<()> {
        let mut segment = DmaBuf::zeroed(READ_SIZE);
        while !data.is_empty() {
            let skip = address % READ_SIZE;
            let len = (READ_SIZE - skip).min(data.len());
            let mut bus = self.lock();
            let mut card = select(&mut bus)?;
            card.write(&ogc_core::card::page_command(0x52, address - skip));
            card.write(&DUMMY[..self.geometry.latency]);
            card.read(&mut segment);
            finish(card)?;
            let (part, rest) = data.split_at_mut(len);
            part.copy_from_slice(&segment[skip..skip + len]);
            (address, data) = (address + len, rest);
        }
        Ok(())
    }
}

/// Runs the unlock program with the challenge of a card.
#[doc(alias = "__dsp_initcallback")]
#[doc(alias = "__dsp_donecallback")]
fn find_key(program: UnlockProgram<'_>, challenge: [u32; 2]) -> Result<u32> {
    struct Answer {
        queue: WaitQueue,
        key: IrqCell<Option<u32>>,
    }
    const INPUT: usize = 32;
    const OUTPUT: usize = 64;

    let mut memory = DmaBuf::zeroed(96);
    let base = mem::cached(memory.physical());
    let scratch = if cfg!(feature = "wii") {
        0x1000_0000
    } else {
        0
    };
    let head = [base + INPUT as u32, 8, scratch, base + OUTPUT as u32];
    for (at, word) in [(0, head.as_slice()), (INPUT, &challenge)]
        .into_iter()
        .flat_map(|(start, words)| {
            words
                .iter()
                .enumerate()
                .map(move |(i, w)| (start + 4 * i, w))
        })
    {
        memory[at..at + 4].copy_from_slice(&word.to_be_bytes());
    }
    memory.flush();

    let answer = Arc::new(Answer {
        queue: WaitQueue::new(),
        key: IrqCell::new(None),
    });
    let shared = answer.clone();
    // The function owns the memory, so it stays as long as the task.
    let on_event = move |_: Task, event| match event {
        Event::Started => {
            for mail in [0xff00_0000, base] {
                // SAFETY: the program only writes to this buffer, which the creator
                // of the program promised.
                #[allow(unsafe_code)]
                unsafe {
                    dsp::send_mail(mail)
                };
                while dsp::is_mail_pending() {}
            }
        }
        Event::Finished => {
            memory.invalidate();
            let key = memory[OUTPUT..]
                .first_chunk()
                .map(|k| u32::from_be_bytes(*k));
            shared.key.with(|k| *k = key);
            shared.queue.broadcast();
        }
        Event::Resumed | Event::Request => {}
    };
    dsp::init();
    let program = Program {
        priority: 255,
        code: DmaBuf::copy_of(program.0),
        code_address: 0,
        data: DmaBuf::zeroed(0),
        data_address: 0,
        start: 0x10,
        resume: 0,
    };
    // SAFETY: the creator of the program promised that it behaves.
    #[allow(unsafe_code)]
    unsafe {
        Task::start(program, on_event)
    };
    Ok(answer.queue.wait_for(|| answer.key.with(Option::take)))
}

/// Memory card with its file system. Dropping it releases the slot.
///
/// Files have numbers below [`MAX_FILES`], which stay the same until the file is
/// deleted.
#[doc(alias = "card_file")]
#[doc(alias = "_card_file")]
#[doc(alias = "CARD_Unmount")]
#[derive(Debug)]
pub struct Card {
    port: Port,
    system: System,
    owner: Owner,
}

/// Marks the file system as changing until it is dropped.
struct Changing(&'static Watch);

impl Changing {
    fn new(slot: Slot) -> Changing {
        let watch = slot.watch();
        watch.is_changing.store(true, Relaxed);
        Changing(watch)
    }
}

impl Drop for Changing {
    fn drop(&mut self) {
        self.0.is_changing.store(false, Relaxed);
    }
}

fn seconds() -> u32 {
    CLOCK.ticks_to_secs(time::ticks()) as u32
}

impl Card {
    /// Reads the file system of a card. `owner` applies to new files and to
    /// searches.
    ///
    /// Locked cards need a program, and fail with [`Error::Locked`] without one.
    /// Use [`format`](Self::format) on cards that fail with [`Error::Broken`].
    #[doc(alias = "CARD_Init")]
    #[doc(alias = "CARD_Mount")]
    pub fn mount(slot: Slot, owner: Owner, unlock: Option<UnlockProgram<'_>>) -> Result<Card> {
        let port = Port::open(slot, unlock)?;
        let mut data = vec![0; SYSTEM_SIZE];
        let size = SYSTEM_SIZE / SYSTEM_BLOCKS;
        for (sector, part) in data.chunks_mut(size).enumerate() {
            port.read(sector * port.geometry.sector_size, part)?;
        }
        let system = System::load(port.geometry, data)?;
        Ok(Card {
            port,
            system,
            owner,
        })
    }

    /// Creates an empty file system on a card, which deletes all files.
    #[doc(alias = "CARD_Format")]
    pub fn format(slot: Slot, owner: Owner, unlock: Option<UnlockProgram<'_>>) -> Result<Card> {
        let port = Port::open(slot, unlock)?;
        let settings = system::settings();
        let serial = Serial {
            time: time::ticks(),
            flash_id: settings.flash_id(slot as usize).unwrap_or_default(),
            counter_bias: settings.counter_bias(),
            language: settings.language().map_or(0, |l| l as u32),
            video: VIDEO_STATUS.read(),
            encoding: match system::font_encoding() {
                Encoding::Ansi => 0,
                Encoding::Sjis => 1,
            },
        };
        let system = System::format(port.geometry, &serial);
        let _changing = Changing::new(slot);
        let address = |part| part * port.geometry.sector_size;
        for part in 0..SYSTEM_BLOCKS {
            port.erase(address(part))?;
        }
        for part in 0..SYSTEM_BLOCKS {
            port.write(address(part), system.part(part))?;
        }
        Ok(Card {
            port,
            system,
            owner,
        })
    }

    /// Whether the card is still in its slot.
    #[doc(alias = "CARD_GetErrorCode")]
    pub fn is_present(&self) -> bool {
        !self.port.slot.watch().is_removed.load(Relaxed)
    }

    /// Sets a function that is called once when the card is removed.
    pub fn on_removal(&self, callback: Option<RemovalCallback>) {
        self.port.slot.watch().on_removal.with(|c| *c = callback);
    }

    /// Sets the owner for new files and for searches.
    #[doc(alias = "CARD_SetGamecode")]
    #[doc(alias = "CARD_SetCompany")]
    pub fn set_owner(&mut self, owner: Owner) {
        self.owner = owner;
    }

    /// Size of the card and its blocks.
    #[doc(alias = "CARD_GetSectorSize")]
    #[doc(alias = "CARD_GetBlockCount")]
    pub fn geometry(&self) -> Geometry {
        self.port.geometry
    }

    /// Two numbers that tell cards apart.
    #[doc(alias = "CARD_GetSerialNo")]
    pub fn serial(&self) -> [u32; 2] {
        self.system.serial()
    }

    /// Encoding of the names on this card.
    pub fn encoding(&self) -> Encoding {
        match self.system.encoding() {
            0 => Encoding::Ansi,
            _ => Encoding::Sjis,
        }
    }

    #[doc(alias = "CARD_GetFreeBlocks")]
    pub fn free_blocks(&self) -> u16 {
        self.system.free_blocks()
    }

    /// Numbers and entries of all files. [`Owner::matches`] helps to pick those of
    /// a game.
    #[doc(alias = "CARD_FindFirst")]
    #[doc(alias = "CARD_FindNext")]
    #[doc(alias = "CARD_GetDirectory")]
    pub fn files(&self) -> impl Iterator<Item = (usize, Entry)> {
        self.system.entries()
    }

    /// Entry of a file.
    #[doc(alias = "CARD_GetStatus")]
    #[doc(alias = "CARD_GetStatusEx")]
    #[doc(alias = "CARD_GetAttributes")]
    #[doc(alias = "__card_getstatusex")]
    pub fn entry(&self, file: usize) -> Result<Entry> {
        self.system.entry(file).ok_or(Error::NoFile)
    }

    /// Finds a file of the current owner.
    #[doc(alias = "CARD_Open")]
    pub fn find(&self, name: impl AsRef<[u8]>) -> Result<usize> {
        self.system.find(name.as_ref(), self.owner)
    }

    /// Finds a file of any owner.
    #[doc(alias = "CARD_OpenEntry")]
    pub fn find_of(&self, name: impl AsRef<[u8]>, owner: Owner) -> Result<usize> {
        self.system.find(name.as_ref(), owner)
    }

    /// Writes one of the changed sectors.
    fn save(&mut self, part: usize) -> Result<()> {
        let address = part * self.port.geometry.sector_size;
        self.port.erase(address)?;
        self.port.write(address, self.system.part(part))?;
        self.system.written(part);
        Ok(())
    }

    fn save_directory(&mut self) -> Result<()> {
        let part = self.system.seal_directory();
        self.save(part)
    }

    fn save_map(&mut self) -> Result<()> {
        let part = self.system.seal_map();
        self.save(part)
    }

    /// Creates a file for the current owner. Its size is a multiple of the sector
    /// size. Returns its number.
    #[doc(alias = "CARD_Create")]
    pub fn create(&mut self, name: impl AsRef<[u8]>, size: usize) -> Result<usize> {
        self.create_of(name, size, self.owner)
    }

    /// Creates a file for any owner.
    #[doc(alias = "CARD_CreateEntry")]
    #[doc(alias = "__card_createfatcallback")]
    pub fn create_of(
        &mut self,
        name: impl AsRef<[u8]>,
        size: usize,
        owner: Owner,
    ) -> Result<usize> {
        let name = name.as_ref();
        let file = self.system.check_new(name, size, owner)?;
        let _changing = Changing::new(self.port.slot);
        let blocks = (size / self.port.geometry.sector_size) as u16;
        let block = self.system.allocate(blocks)?;
        self.save_map()?;
        let mut entry = Entry {
            game: owner.game.unwrap_or_default(),
            company: owner.company.unwrap_or_default(),
            banner: 0,
            name: [0; NAME_LEN],
            modified: seconds(),
            image_offset: None,
            icon_formats: 0,
            icon_speeds: IconSpeed::Fast as u16,
            attributes: Attributes::PUBLIC,
            copies: 0,
            block,
            blocks,
            comment_offset: None,
        };
        entry.name[..name.len()].copy_from_slice(name);
        self.system.set_entry(file, Some(&entry));
        self.save_directory()?;
        Ok(file)
    }

    /// Deletes a file.
    #[doc(alias = "CARD_Delete")]
    #[doc(alias = "CARD_DeleteEntry")]
    pub fn delete(&mut self, file: usize) -> Result<()> {
        let entry = self.entry(file)?;
        let _changing = Changing::new(self.port.slot);
        self.system.set_entry(file, None);
        self.save_directory()?;
        self.system.release(entry.block)?;
        self.save_map()
    }

    /// Finds the blocks for a range of a file.
    fn blocks(&self, file: usize, offset: usize, len: usize) -> Result<Vec<usize>> {
        let entry = self.entry(file)?;
        let size = self.port.geometry.sector_size;
        let end = offset.checked_add(len).ok_or(Error::Limit)?;
        if end > usize::from(entry.blocks) * size {
            return Err(Error::Limit);
        }
        let count = end.div_ceil(size) - offset / size;
        self.system
            .blocks(&entry, offset)
            .take(count)
            .map(|block| Ok(usize::from(block?)))
            .collect()
    }

    /// Reads from a file.
    #[doc(alias = "CARD_Read")]
    pub fn read(&self, file: usize, offset: usize, mut data: &mut [u8]) -> Result<()> {
        let size = self.port.geometry.sector_size;
        let mut skip = offset % size;
        for block in self.blocks(file, offset, data.len())? {
            let len = (size - skip).min(data.len());
            let (part, rest) = data.split_at_mut(len);
            self.port.read(block * size + skip, part)?;
            (data, skip) = (rest, 0);
        }
        Ok(())
    }

    /// Writes whole sectors of a file.
    #[doc(alias = "CARD_Write")]
    pub fn write(&mut self, file: usize, offset: usize, data: &[u8]) -> Result<()> {
        let size = self.port.geometry.sector_size;
        if !offset.is_multiple_of(size) || !data.len().is_multiple_of(size) {
            return Err(Error::Invalid);
        }
        let blocks = self.blocks(file, offset, data.len())?;
        let _changing = Changing::new(self.port.slot);
        for (block, data) in blocks.into_iter().zip(data.chunks(size)) {
            self.port.erase(block * size)?;
            self.port.write(block * size, data)?;
        }
        let entry = Entry {
            modified: seconds(),
            ..self.entry(file)?
        };
        self.system.set_entry(file, Some(&entry));
        self.save_directory()
    }

    /// Replaces the entry of a file. Its place and size stay.
    #[doc(alias = "CARD_SetStatusEx")]
    #[doc(alias = "__card_setstatusex")]
    pub fn set_entry(&mut self, file: usize, entry: &Entry) -> Result<()> {
        let _changing = Changing::new(self.port.slot);
        self.system.change_entry(file, entry)?;
        self.save_directory()
    }

    /// Changes what the console menu shows for a file, and the time of the last
    /// change. Only the fields for the images and the comment count.
    #[doc(alias = "CARD_SetStatus")]
    pub fn set_status(&mut self, file: usize, status: &Entry) -> Result<()> {
        const COMMENT_LEN: u32 = 64;
        let is_image_ok = status.image_offset.is_none_or(|at| at < READ_SIZE as u32);
        let is_comment_ok = status
            .comment_offset
            .is_none_or(|at| at % 0x2000 <= 0x2000 - COMMENT_LEN);
        if !is_image_ok || !is_comment_ok {
            return Err(Error::Invalid);
        }
        let mut entry = Entry {
            banner: status.banner,
            image_offset: status.image_offset,
            icon_formats: status.icon_formats,
            icon_speeds: status.icon_speeds,
            comment_offset: status.comment_offset,
            modified: seconds(),
            ..self.entry(file)?
        };
        if entry.image_offset.is_none() {
            entry.set_icon_speed(0, IconSpeed::Fast);
        }
        let _changing = Changing::new(self.port.slot);
        self.system.set_entry(file, Some(&entry));
        self.save_directory()
    }

    /// Changes what the console menu may do with a file.
    #[doc(alias = "CARD_SetAttributes")]
    pub fn set_attributes(&mut self, file: usize, attributes: Attributes) -> Result<()> {
        let entry = Entry {
            attributes,
            ..self.entry(file)?
        };
        self.set_entry(file, &entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_slots_have_no_card() {
        assert_eq!(probe(Slot::B), Err(Error::NoCard));
        let mount = || Card::mount(Slot::B, Owner::default(), None).err();
        assert_eq!(mount(), Some(Error::NoCard));
        // The slot is free again.
        assert_eq!(mount(), Some(Error::NoCard));
    }

    #[test]
    fn changes_hold_a_reset_back() {
        let changing = Changing::new(Slot::A);
        assert!(!on_reset(false));
        assert!(on_reset(true));
        drop(changing);
        assert!(on_reset(false));
    }
}
