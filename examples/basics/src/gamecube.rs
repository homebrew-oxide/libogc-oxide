// SPDX-License-Identifier: Zlib

//! Checks of the hardware that only the GameCube has.

use core::time::Duration;

use ogc::aram::{self, Priority, Transfer};
use ogc::disc::Disc;
use ogc::dvd::{self, DiscDrive, State};
use ogc::hw::dma::DmaBuf;
use ogc::sync::MessageQueue;
use ogc::{thread, time};

use crate::{MILLISECOND, pattern, show};

pub fn check() -> bool {
    check_aram() & check_disc()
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
