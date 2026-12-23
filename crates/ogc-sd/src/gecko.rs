// SPDX-License-Identifier: BSD-3-Clause AND Zlib
// SPDX-FileCopyrightText: Copyright (C) 2004 - 2025 Michael Wiedenbauer (shagkur), Dave Murphy (WinterMute), Sven Peter

//! Cards in an adapter for the memory card slots or serial port 2.

use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::time::Duration;

use ogc::disc::{DeviceType, Disc, Features};
use ogc::exi::{self, Channel, Device, Flags, Presence, Speed};
use ogc::{thread, time};

use crate::spi::{Card, Port, Wire};
use crate::{Addressing, Cid, Claim, Csd, Error, SECTOR_SIZE};

struct Slot {
    in_use: AtomicBool,
    /// Whether the card was started. The removal of the card clears this.
    is_ready: AtomicBool,
}

static SLOTS: [Slot; exi::CHANNELS] = [const {
    Slot {
        in_use: AtomicBool::new(false),
        is_ready: AtomicBool::new(false),
    }
}; exi::CHANNELS];

#[doc(alias = "__card_exthandler")]
fn on_removal(channel: Channel, _: Device) {
    SLOTS[channel as usize].is_ready.store(false, Relaxed);
}

struct Selected<'a>(exi::Selected<'a>);

impl Wire for Selected<'_> {
    fn read(&mut self, data: &mut [u8]) {
        // Cards look for commands while they send, and a DMA transfer does not
        // control what they see.
        data.fill(0xff);
        self.0.exchange(data);
    }

    fn write(&mut self, data: &[u8]) {
        self.0.write(data);
    }

    fn now(&self) -> Duration {
        time::now()
    }
}

struct Adapter {
    channel: Channel,
    speed: Speed,
}

impl Port for Adapter {
    fn select<R>(
        &mut self,
        transfer: impl FnOnce(&mut dyn Wire) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let mut bus = exi::lock(self.channel, Device::Zero);
        let selected = bus.select(self.speed).ok_or(Error::NoCard)?;
        transfer(&mut Selected(selected))
    }

    fn idle(&mut self, bytes: usize) -> Result<(), Error> {
        let mut bus = exi::lock(self.channel, Device::Zero);
        let selected = bus.select_none(self.speed).ok_or(Error::NoCard)?;
        let mut clock = Selected(selected);
        for _ in 0..bytes.div_ceil(128) {
            clock.read(&mut [0; 128]);
        }
        Ok(())
    }

    fn now(&self) -> Duration {
        time::now()
    }
}

/// An SD card in an adapter for the memory card slots or serial port 2.
///
/// When the card is replaced, the next access starts the new one.
#[doc(alias = "__io_gcsda")]
#[doc(alias = "__io_gcsdb")]
#[doc(alias = "__io_gcsd2")]
pub struct SdGecko {
    card: Card<Adapter>,
    _claim: Claim,
}

/// How often a card gets a chance to start.
const ATTEMPTS: u32 = 6;

impl SdGecko {
    /// Starts the card in a memory card slot, or with [`Channel::Two`] the one in
    /// serial port 2.
    #[doc(alias = "sdgecko_initIO")]
    #[doc(alias = "sdgecko_initIODefault")]
    pub fn open(channel: Channel) -> Result<Self, Error> {
        let claim = Claim::take(&SLOTS[channel as usize].in_use)?;
        let mut card = SdGecko {
            card: Card::new(Adapter {
                channel,
                speed: Speed::Mhz16,
            }),
            _claim: claim,
        };
        card.prepare()?;
        Ok(card)
    }

    fn slot(&self) -> &'static Slot {
        &SLOTS[self.card.port.channel as usize]
    }

    /// Starts the card if it is not running.
    #[doc(alias = "sdgecko_preIO")]
    fn prepare(&mut self) -> Result<(), Error> {
        if self.slot().is_ready.load(Relaxed) {
            return Ok(());
        }
        self.card.port.speed = Speed::Mhz16;
        for _ in 1..ATTEMPTS {
            match self.start() {
                Ok(()) => return Ok(()),
                Err(Error::NoCard) => return Err(Error::NoCard),
                Err(_) => {}
            }
        }
        self.start()
    }

    fn start(&mut self) -> Result<(), Error> {
        attach(self.card.port.channel)?;
        // A card that is removed from here on clears the flag again.
        self.slot().is_ready.store(true, Relaxed);
        let result = self.card.start();
        if result.is_err() {
            self.stop();
        }
        result
    }

    fn stop(&mut self) {
        self.slot().is_ready.store(false, Relaxed);
        if self.card.port.channel != Channel::Two {
            exi::detach(self.card.port.channel);
        }
    }

    /// Reads the identification of the card.
    #[doc(alias = "sdgecko_readCID")]
    pub fn cid(&mut self) -> Result<Cid, Error> {
        self.prepare()?;
        self.card.cid()
    }

    /// Reads the properties of the card.
    #[doc(alias = "sdgecko_readCSD")]
    pub fn csd(&mut self) -> Result<Csd, Error> {
        self.prepare()?;
        self.card.csd()
    }

    /// Reads the status of the card.
    #[doc(alias = "sdgecko_readStatus")]
    pub fn status(&mut self) -> Result<[u8; 64], Error> {
        self.prepare()?;
        self.card.status()
    }

    /// Clock rate of transfers.
    #[doc(alias = "sdgecko_getSpeed")]
    pub fn speed(&self) -> Speed {
        self.card.port.speed
    }

    /// Changes the clock rate until the card is replaced.
    #[doc(alias = "sdgecko_setSpeed")]
    pub fn set_speed(&mut self, speed: Speed) {
        self.card.port.speed = speed;
    }

    /// What the card counts in addresses.
    #[doc(alias = "sdgecko_getAddressingType")]
    pub fn addressing(&self) -> Addressing {
        self.card.addressing()
    }
}

/// Watches for the removal of the card in a slot. Cards do not answer when they are
/// asked for an identifier, so the bus reads ones.
#[doc(alias = "__card_check")]
fn attach(channel: Channel) -> Result<(), Error> {
    let settled = (0..100).any(|_| {
        let is_busy = exi::probe(channel) == Presence::Busy;
        if is_busy {
            thread::sleep(Duration::from_millis(10));
        }
        !is_busy
    });
    if !settled {
        return Err(Error::InUse);
    }
    if exi::device_id(channel, Device::Zero) != Some(u32::MAX) {
        return Err(Error::NoCard);
    }
    if channel == Channel::Two || exi::state(channel).contains(Flags::ATTACHED) {
        return Ok(());
    }
    if exi::attach(channel, Some(on_removal)) {
        Ok(())
    } else {
        Err(Error::NoCard)
    }
}

impl Drop for SdGecko {
    #[doc(alias = "sdgecko_doUnmount")]
    fn drop(&mut self) {
        self.stop();
    }
}

impl Disc for SdGecko {
    type Error = Error;

    fn device_type(&self) -> DeviceType {
        DeviceType::GAMECUBE_SD
    }

    fn features(&self) -> Features {
        Features::READ
            | Features::WRITE
            | match self.card.port.channel {
                Channel::Zero => Features::SLOT_A,
                Channel::One => Features::SLOT_B,
                Channel::Two => Features::PORT_2,
            }
    }

    fn sector_size(&self) -> usize {
        SECTOR_SIZE
    }

    fn is_inserted(&mut self) -> bool {
        self.status().is_ok()
    }

    #[doc(alias = "sdgecko_readSectors")]
    fn read_sectors(&mut self, sector: u32, buffer: &mut [u8]) -> Result<(), Error> {
        assert!(buffer.len().is_multiple_of(SECTOR_SIZE));
        if buffer.is_empty() {
            return Ok(());
        }
        self.prepare()?;
        self.card.read(sector, buffer)
    }

    #[doc(alias = "sdgecko_writeSectors")]
    fn write_sectors(&mut self, sector: u32, buffer: &[u8]) -> Result<(), Error> {
        assert!(buffer.len().is_multiple_of(SECTOR_SIZE));
        if buffer.is_empty() {
            return Ok(());
        }
        self.prepare()?;
        self.card.write(sector, buffer)
    }
}
