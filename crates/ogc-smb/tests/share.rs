// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

//! A share as a file system.

mod common;

use common::{Net, TIME, TIME_ZONE, login};
use ogc_fs::{EntryKind, Error, FileSystem, OpenOptions, Space, TimeStamps};
use ogc_smb::{Attributes, Share, ShareFile};

const READ: u8 = 0x2e;
const WRITE: u8 = 0x2f;
const PAGE: usize = 65472;

const RO: OpenOptions = OpenOptions::new().read(true);
const RW: OpenOptions = RO.write(true);

fn share(net: &Net) -> Share<Net> {
    Share::new(net.clone(), login()).unwrap()
}

/// How often a command came since the last call.
fn count(net: &Net, command: u8) -> usize {
    let log = std::mem::take(&mut net.0.borrow_mut().log);
    log.into_iter().filter(|other| *other == command).count()
}

fn put(net: &Net, path: &str, data: Option<Vec<u8>>) {
    net.0.borrow_mut().nodes.insert(path.into(), data);
}

fn content(net: &Net, path: &str) -> Vec<u8> {
    net.0.borrow().nodes[path].clone().unwrap()
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 + i / 251) as u8).collect()
}

fn write_all(share: &mut Share<Net>, file: &mut ShareFile, mut offset: u64, data: &[u8]) {
    for part in data.chunks(1000) {
        assert_eq!(share.write(file, offset, part), Ok(part.len()));
        offset += part.len() as u64;
    }
}

/// Answers a command with an error code of DOS.
fn refuse(net: &Net, command: u8, code: u16) {
    let status = u32::from(code) << 16 | 1;
    net.0.borrow_mut().tamper = Box::new(move |frames| {
        if frames[12] == command {
            frames[13..17].copy_from_slice(&status.to_le_bytes());
        }
    });
}

fn accept(net: &Net) {
    net.0.borrow_mut().tamper = Box::new(|_| {});
}

#[test]
fn small_writes_are_collected() {
    let net = Net::new();
    net.0.borrow_mut().max_buffer = 130_000;
    net.0.borrow_mut().capabilities = 0x8000 | 0x4000;
    let mut share = share(&net);
    let data = pattern(100_000);
    let mut file = share.open("/a", &RW.create(true)).unwrap();
    assert_eq!(net.0.borrow().access, 2);
    write_all(&mut share, &mut file, 0, &data);
    assert_eq!(share.file_metadata(&mut file).unwrap().size, 100_000);
    // One full buffer, and the rest when it is needed.
    assert_eq!(content(&net, "\\a").len(), 60 * 1024);
    let writes = count(&net, WRITE);
    assert_eq!(share.metadata("/a").unwrap().size, 100_000);
    assert!(content(&net, "\\a") == data);
    assert_eq!(count(&net, WRITE), writes);

    // A write in another place sends what waits.
    share.write(&mut file, 100_000, b"end").unwrap();
    share.write(&mut file, 5, b"hello").unwrap();
    assert_eq!(content(&net, "\\a")[100_000..], *b"end");
    let mut start = [0; 10];
    assert_eq!(share.read(&mut file, 0, &mut start), Ok(10));
    assert_eq!(start[..5], data[..5]);
    assert_eq!(start[5..], *b"hello");
    let hole = share.write(&mut file, 100_004, b"hole");
    assert_eq!(hole, Err(Error::InvalidInput));
    assert_eq!(share.set_len(&mut file, 0), Err(Error::Unsupported));
    share.close(file).unwrap();
}

#[test]
fn data_that_waits_is_written_in_the_end() {
    let net = Net::new();
    let mut share = share(&net);
    let mut file = share.open("/a", &RW.create_new(true)).unwrap();
    share.write(&mut file, 0, b"one").unwrap();
    // The first call only sees that there was a write.
    share.flush_idle();
    assert_eq!(content(&net, "\\a"), b"");
    share.flush_idle();
    assert_eq!(content(&net, "\\a"), b"one");
    share.write(&mut file, 3, b"two").unwrap();
    share.sync(&mut file).unwrap();
    assert_eq!(content(&net, "\\a"), b"onetwo");

    let mut other = share.open("/b", &RW.create(true)).unwrap();
    share.write(&mut file, 6, b"three").unwrap();
    share.write(&mut other, 0, b"four").unwrap();
    assert_eq!(content(&net, "\\a"), b"onetwothree");
    assert_eq!(content(&net, "\\b"), b"");
    drop(share);
    assert_eq!(content(&net, "\\b"), b"four");
}

#[test]
fn reads_ahead_in_pages() {
    let net = Net::new();
    net.0.borrow_mut().max_buffer = 130_000;
    net.0.borrow_mut().capabilities = 0x8000 | 0x4000;
    let data = pattern(9 * PAGE + 10);
    put(&net, "\\a", Some(data.clone()));
    let mut share = share(&net);
    let mut file = share.open("/a", &RO).unwrap();
    assert_eq!(net.0.borrow().access, 0);

    let mut buffer = [0; 1000];
    let mut read = |offset: usize, len: usize| {
        let size = share.read(&mut file, offset as u64, &mut buffer[..len]);
        assert_eq!(size, Ok(len.min(data.len() - offset)));
        assert_eq!(
            buffer[..size.unwrap()],
            data[offset..offset + size.unwrap()]
        );
        count(&net, READ)
    };
    let page = read(0, 1000);
    assert!(page > 0);
    assert_eq!(read(1000, 1000), 0);
    assert_eq!(read(PAGE - 10, 10), 0);
    // This one ends in the next page.
    assert_eq!(read(PAGE - 10, 20), page);
    for index in 2..8 {
        assert_eq!(read(index * PAGE, 1), page);
    }
    // All pages are in use, and the first one was used last.
    assert_eq!(read(0, 1), 0);
    assert_eq!(read(8 * PAGE, 1), page);
    assert_eq!(read(0, 1), 0);
    assert_eq!(read(PAGE, 1), page);
    // A page that overlaps with others replaces them.
    assert_eq!(read(5 * PAGE - 1, 1), 0);
    assert_eq!(read(9 * PAGE + 5, 100), 1);
    assert_eq!(read(data.len(), 100), 0);
    share.close(file).unwrap();
}

#[test]
fn writes_replace_what_was_read() {
    let net = Net::new();
    put(&net, "\\a", Some(b"0123456789".to_vec()));
    let mut share = share(&net);
    let mut file = share.open("/a", &RW).unwrap();
    let mut buffer = [0; 20];
    assert_eq!(share.read(&mut file, 2, &mut buffer), Ok(8));
    share.write(&mut file, 4, b"abc").unwrap();
    share.write(&mut file, 10, b"de").unwrap();
    assert_eq!(share.read(&mut file, 0, &mut buffer), Ok(12));
    assert_eq!(buffer[..12], *b"0123abc789de");
    share.close(file).unwrap();

    let truncated = share.open("/a", &RW.truncate(true)).unwrap();
    assert_eq!(content(&net, "\\a"), b"");
    share.close(truncated).unwrap();
}

#[test]
fn files_survive_a_lost_connection() {
    let net = Net::new();
    let data = pattern(100_000);
    put(&net, "\\a", Some(data.clone()));
    let mut share = share(&net);
    let mut file = share.open("/a", &RW).unwrap();
    let mut buffer = [0; 8];
    net.0.borrow_mut().is_cut = true;
    assert_eq!(share.read(&mut file, 0, &mut buffer), Ok(8));
    assert_eq!(buffer, data[..8]);
    assert_eq!(net.0.borrow().connections, 2);

    share.write(&mut file, 3, b"new").unwrap();
    net.0.borrow_mut().is_cut = true;
    share.sync(&mut file).unwrap();
    assert_eq!(content(&net, "\\a")[3..6], *b"new");
    assert_eq!(net.0.borrow().connections, 3);

    net.0.borrow_mut().is_cut = true;
    assert_eq!(share.metadata("/a").unwrap().size, 100_000);
    net.0.borrow_mut().is_cut = true;
    share.check_connection().unwrap();
    assert_eq!(net.0.borrow().connections, 5);

    // The server is gone for a while.
    net.0.borrow_mut().is_cut = true;
    net.0.borrow_mut().ports = [false; 2];
    assert_eq!(share.read(&mut file, 80_000, &mut buffer), Err(Error::Io));
    net.0.borrow_mut().ports = [true; 2];
    assert_eq!(share.read(&mut file, 80_000, &mut buffer), Ok(8));
    assert_eq!(buffer, data[80_000..80_008]);

    // The file is gone for good.
    net.0.borrow_mut().is_cut = true;
    net.0.borrow_mut().nodes.remove("\\a");
    let gone = share.read(&mut file, 0, &mut buffer);
    assert_eq!(gone, Err(Error::NotFound));
    share.close(file).unwrap();
}

#[test]
fn late_errors_reach_their_file() {
    const DISK_FULL: u16 = 112;
    let net = Net::new();
    let mut share = share(&net);
    let mut file = share.open("/a", &RW.create(true)).unwrap();
    let mut other = share.open("/b", &RW.create(true)).unwrap();

    share.write(&mut file, 0, b"one").unwrap();
    refuse(&net, WRITE, DISK_FULL);
    share.write(&mut other, 0, b"two").unwrap();
    accept(&net);
    assert_eq!(share.write(&mut file, 0, b"1"), Err(Error::NoSpace));
    // It comes only once.
    share.write(&mut file, 0, b"1").unwrap();
    share.sync(&mut file).unwrap();
    share.sync(&mut other).unwrap();

    share.write(&mut file, 1, b"3").unwrap();
    refuse(&net, WRITE, DISK_FULL);
    assert_eq!(share.close(file), Err(Error::NoSpace));
    share.write(&mut other, 3, b"4").unwrap();
    share.flush_idle();
    share.flush_idle();
    accept(&net);
    assert_eq!(share.read(&mut other, 0, &mut [0]), Err(Error::NoSpace));
    share.close(other).unwrap();
}

#[test]
fn paths_and_directories() {
    let net = Net::new();
    let mut share = share(&net);
    share.create_dir("/games").unwrap();
    assert_eq!(share.create_dir("/games"), Err(Error::AlreadyExists));
    put(&net, "\\games\\..", None);
    put(&net, "\\games\\a", Some(vec![1; 7]));
    put(&net, "\\games\\new", None);
    let entries = share.read_dir("/games").unwrap();
    let names: Vec<_> = entries.iter().map(|entry| &*entry.name).collect();
    assert_eq!(names, ["a", "new"]);
    assert_eq!(entries[0].metadata, share.metadata("/games/a").unwrap());
    assert_eq!(entries[0].metadata.size, 7);
    assert_eq!(entries[1].metadata.kind, EntryKind::Directory);
    // The local time of the server.
    let created = TIME / 10_000_000 - 11_644_473_600 + u64::from(TIME_ZONE.unsigned_abs()) * 60;
    let times = TimeStamps {
        created,
        accessed: created + 1,
        modified: created + 2,
    };
    assert_eq!(entries[0].metadata.time_stamps, Some(times));
    share.set_search_attributes(Attributes::empty());
    assert_eq!(share.read_dir("/games").unwrap().len(), 1);
    assert_eq!(share.read_dir("/games/new").unwrap(), []);
    assert_eq!(share.read_dir("/games/a"), Err(Error::NotADirectory));
    assert_eq!(share.read_dir("/none"), Err(Error::NotFound));
    assert!(share.metadata("/").unwrap().is_dir());

    assert_eq!(share.open("/none", &RW).unwrap_err(), Error::NotFound);
    assert_eq!(share.open("/games", &RO).unwrap_err(), Error::IsADirectory);
    let again = share.open("/games/a", &RW.create_new(true));
    assert_eq!(again.unwrap_err(), Error::AlreadyExists);

    share.rename("/games/a", "/b").unwrap();
    assert_eq!(content(&net, "\\b"), [1; 7]);
    share.remove_file("/b").unwrap();
    assert_eq!(share.remove_file("/b"), Err(Error::NotFound));
    share.remove_dir("/games/new").unwrap();
    let space = Space {
        free: 250 * 64 * 512,
        total: 1000 * 64 * 512,
    };
    assert_eq!(share.space(), Ok(space));
}
