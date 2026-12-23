// SPDX-License-Identifier: Zlib

//! Checks of the hardware that only the GameCube has.

use alloc::vec;
use core::time::Duration;

use ogc::aram::{self, Priority, Transfer};
use ogc::card::{self, Card, Owner, Slot};
use ogc::disc::Disc;
use ogc::dvd::{self, DiscDrive, State};
use ogc::hw::dma::DmaBuf;
use ogc::sync::MessageQueue;
use ogc::{thread, time};

use crate::{MILLISECOND, pattern, show};

pub fn check() -> bool {
    check_aram() & check_card() & check_disc()
}

fn check_aram() -> bool {
    static DONE: MessageQueue<DmaBuf> = MessageQueue::new(1);

    aram::init();
    let size = aram::size();
    let data = pattern(100_001);
    let address = aram::alloc(data.len() as u32).unwrap();
    aram::write(address, &data);
    let mut copy = pattern(0);
    copy.resize(data.len(), 0);
    aram::read(address, &mut copy);
    let mut ok = copy == data;

    // The same in the background.
    let ticket = Transfer::to_main(address, DmaBuf::zeroed(data.len()))
        .priority(Priority::High)
        .then(|buffer| assert!(DONE.try_send(buffer).is_ok()));
    ok &= DONE.receive()[..] == data && ticket.state() == aram::State::Finished;

    aram::reset();
    ok &= !aram::is_ready() && aram::size() == size && aram::alloc(32) == Some(aram::BASE);
    aram::free();
    show(
        "aram",
        ok,
        format_args!("{} MB, {} bytes there and back", size >> 20, data.len()),
    )
}

/// Works with a file of its own and deletes it again. It is fine if there is no card.
fn check_card() -> bool {
    let work = || {
        let sector_size = loop {
            match card::probe(Slot::A) {
                Err(card::Error::Busy) => thread::sleep(MILLISECOND),
                result => break result?.sector_size,
            }
        };
        let owner = Owner {
            game: Some(*b"OXID"),
            company: Some(*b"01"),
        };
        let mut card = Card::mount(Slot::A, owner, None)?;
        let free = card.free_blocks();
        // An earlier run may have stopped in the middle.
        if let Ok(file) = card.find("basics") {
            card.delete(file)?;
        }
        let data = pattern(2 * sector_size);
        let file = card.create("basics", data.len())?;
        card.write(file, 0, &data)?;
        // This reads everything from the card again.
        drop(card);
        let mut card = Card::mount(Slot::A, owner, None)?;
        let file = card.find("basics")?;
        let mut copy = vec![0; data.len()];
        card.read(file, 0, &mut copy)?;
        card.delete(file)?;
        Ok((copy == data, data.len(), free))
    };
    match work() {
        Ok((ok, len, free)) => show(
            "card",
            ok,
            format_args!("{len} bytes there and back, {free} blocks free"),
        ),
        Err(error) => show(
            "card",
            matches!(error, card::Error::NoCard | card::Error::Locked),
            format_args!("{error}"),
        ),
    }
}

/// It is fine if there is no disc.
fn check_disc() -> bool {
    static MOUNTED: MessageQueue<bool> = MessageQueue::new(1);

    let mount = dvd::mount().then(|result| {
        let _ = MOUNTED.try_send(result.is_ok());
    });
    let start = time::ticks();
    let mounted = loop {
        if let Some(mounted) = MOUNTED.try_receive() {
            break mounted;
        }
        let state = mount.state();
        if let State::NoDisc | State::CoverOpen = state {
            mount.cancel();
            return show("disc", true, format_args!("none, the drive says {state:?}"));
        }
        if time::between(start, time::ticks()) > Duration::from_secs(10) {
            return show("disc", false, format_args!("no answer, state {state:?}"));
        }
        thread::sleep(MILLISECOND);
    };
    let mut sector = [0; 2048];
    let read = mounted
        && DiscDrive::open().is_ok_and(|mut drive| drive.read_sectors(0, &mut sector).is_ok());
    let game = sector[..6].escape_ascii();
    show(
        "disc",
        read,
        format_args!("the first sector starts with {game}"),
    )
}
