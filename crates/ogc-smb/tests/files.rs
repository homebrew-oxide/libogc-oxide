// SPDX-License-Identifier: LGPL-2.1-or-later
// SPDX-FileCopyrightText: Copyright softdev
// SPDX-FileContributor: Modified by Tantric and rodries

//! Work with files on a server.

mod common;

use common::{Net, TIME, login};
use ogc_smb::{
    Access, Attributes, Client, DiskSpace, Error, File, FileTime, Login, OpenMode, Sharing, Status,
};

fn client(net: &Net) -> Client<Net> {
    Client::new(net.clone(), login()).unwrap()
}

fn open(client: &mut Client<Net>, path: &str, mode: OpenMode) -> Result<File, Error> {
    client.open(path, Access::ReadWrite, Sharing::DenyNone, mode)
}

fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 + i / 251) as u8).collect()
}

fn names(client: &mut Client<Net>, pattern: &str, attributes: Attributes) -> Vec<String> {
    client
        .search(pattern, attributes)
        .unwrap()
        .map(|entry| entry.unwrap().name)
        .collect()
}

fn write_and_read(net: &Net) {
    let mut client = client(net);
    client.create_directory("/saves").unwrap();
    let path = "saves/Pokémon 😀.sav";
    let path = if net.0.borrow().is_unicode {
        path
    } else {
        "saves/game.sav"
    };
    let file = open(&mut client, path, OpenMode::CREATE).unwrap();
    assert_eq!(net.0.borrow().access, 0x42);
    let data = pattern(200_000);
    assert_eq!(client.write(&file, 0, &data), Ok(data.len()));
    assert_eq!(client.write(&file, 5, b"hello"), Ok(5));
    assert_eq!(client.write(&file, 0, &[]), Ok(0));

    let mut expected = data;
    expected[5..10].copy_from_slice(b"hello");
    let mut read = vec![0; 300_000];
    assert_eq!(client.read(&file, 0, &mut read), Ok(200_000));
    assert!(read[..200_000] == expected);
    assert_eq!(client.read(&file, 199_990, &mut read[..100]), Ok(10));
    assert_eq!(client.read(&file, 1 << 33, &mut read), Ok(0));
    client.close(file).unwrap();

    let entry = client.entry(path).unwrap();
    assert_eq!(entry.size, 200_000);
    assert_eq!(entry.attributes, Attributes::ARCHIVE);
    let name = path.rsplit('/').next().unwrap();
    assert_eq!(names(&mut client, "/saves/*", Attributes::empty()), [name]);
}

#[test]
fn data_survives() {
    write_and_read(&Net::new());
}

#[test]
fn old_servers_without_unicode() {
    let net = Net::new();
    net.0.borrow_mut().is_unicode = false;
    write_and_read(&net);
}

#[test]
fn large_transfers() {
    let net = Net::new();
    {
        let mut server = net.0.borrow_mut();
        // Large reads and writes.
        server.capabilities = 0xc000;
        server.max_buffer = 0x1_0000;
        server.chunk = usize::MAX;
    }
    write_and_read(&net);
    let transfers = |command| {
        let log = &net.0.borrow().log;
        log.iter().filter(|logged| **logged == command).count()
    };
    // 200000 bytes take 4 commands, and there is one short write.
    assert_eq!(transfers(0x2f), 5);
}

#[test]
fn only_netbios() {
    let net = Net::new();
    net.0.borrow_mut().ports = [false, true];
    write_and_read(&net);
}

#[test]
fn directories_and_names() {
    let net = Net::new();
    let mut client = client(&net);
    client.create_directory("a").unwrap();
    client.create_directory("\\a\\b").unwrap();
    for name in ["a/one", "a/two", "a/three"] {
        let file = open(&mut client, name, OpenMode::CREATE).unwrap();
        client.close(file).unwrap();
    }
    assert_eq!(
        names(&mut client, "a/*", Attributes::DIRECTORY),
        ["b", "one", "three", "two"]
    );
    client.rename("a/one", "a/four").unwrap();
    client.delete("a/two").unwrap();
    client.delete_directory("a/b").unwrap();
    assert_eq!(
        names(&mut client, "a/*", Attributes::DIRECTORY),
        ["four", "three"]
    );
    assert_eq!(names(&mut client, "b/*", Attributes::DIRECTORY), [""; 0]);

    // Dropping a search early closes it on the server.
    drop(client.search("a/*", Attributes::empty()).unwrap());
    assert_eq!(net.0.borrow().log.last(), Some(&0x34));
    let mut search = client.search("a/*", Attributes::empty()).unwrap();
    assert_eq!(search.by_ref().count(), 2);
    drop(search);
    assert_eq!(net.0.borrow().log.last(), Some(&0x32));
}

#[test]
fn entries_have_local_times() {
    let mut client = client(&Net::new());
    let entry = client.entry("").unwrap();
    assert!(entry.is_directory());
    // The server is one hour ahead of UTC.
    let hour = 3600 * 10_000_000;
    assert_eq!(entry.created, FileTime(TIME + hour));
    assert_eq!(entry.accessed, FileTime(TIME + hour + 10_000_000));
    assert_eq!(entry.modified, FileTime(TIME + hour + 20_000_000));
    assert_eq!(entry.created.unix_seconds(), 1_577_836_800 + 3600);
    assert_eq!(FileTime(0).unix_seconds(), -11_644_473_600);
}

#[test]
fn space_on_the_share() {
    assert_eq!(
        client(&Net::new()).disk_space(),
        Ok(DiskSpace {
            block_size: 512,
            blocks: 64_000,
            free_blocks: 16_000,
        })
    );
}

#[test]
fn modes_decide_about_existing_files() {
    let net = Net::new();
    let mut client = client(&net);
    let refused = |code| Error::Refused(Status::Dos { class: 1, code });
    assert_eq!(open(&mut client, "x", OpenMode::OPEN), Err(refused(2)));
    let file = open(&mut client, "x", OpenMode::CREATE).unwrap();
    client.write(&file, 0, b"data").unwrap();
    client.close(file).unwrap();
    assert_eq!(open(&mut client, "x", OpenMode::CREATE), Err(refused(80)));
    let file = open(&mut client, "x", OpenMode::TRUNCATE).unwrap();
    client.close(file).unwrap();
    assert_eq!(client.entry("x").unwrap().size, 0);
    assert_eq!(client.delete("y"), Err(refused(2)));
    // Refusals do not cost the connection.
    assert_eq!(net.0.borrow().connections, 1);
}

#[test]
fn a_lost_connection_is_replaced() {
    let net = Net::new();
    let mut client = client(&net);
    let file = open(&mut client, "x", OpenMode::CREATE).unwrap();
    client.write(&file, 0, b"data").unwrap();

    net.0.borrow_mut().is_cut = true;
    assert_eq!(client.read(&file, 0, &mut [0; 4]), Err(Error::Network));
    assert_eq!(client.read(&file, 0, &mut [0; 4]), Err(Error::StaleFile));
    assert_eq!(client.entry("x").unwrap().size, 4);
    assert_eq!(client.write(&file, 0, b"new"), Err(Error::StaleFile));
    assert_eq!(client.close(file), Err(Error::StaleFile));

    net.0.borrow_mut().is_cut = true;
    client.rename("x", "y").unwrap();
    assert_eq!(net.0.borrow().connections, 3);

    net.0.borrow_mut().is_cut = true;
    net.0.borrow_mut().ports = [false, true];
    assert_eq!(client.delete("y"), Err(Error::Network));
    net.0.borrow_mut().ports = [true, true];
    client.delete("y").unwrap();
}

#[test]
fn logins_are_checked() {
    let net = Net::new();
    let attempt = |login| Client::new(net.clone(), login).map(drop);
    let wrong = Login {
        password: "password".into(),
        ..login()
    };
    // One failure is enough for one attempt.
    let refused = Status::Dos { class: 2, code: 2 };
    assert_eq!(attempt(wrong), Err(Error::Refused(refused)));
    assert_eq!(net.0.borrow().connections, 1);

    for long in [
        Login {
            server: "s".repeat(81),
            ..login()
        },
        Login {
            share: "s".repeat(81),
            ..login()
        },
        Login {
            user: "s".repeat(21),
            ..login()
        },
        Login {
            password: "s".repeat(128),
            ..login()
        },
    ] {
        assert_eq!(attempt(long), Err(Error::InvalidLogin));
    }
    net.0.borrow_mut().ports = [false, false];
    assert_eq!(attempt(login()), Err(Error::Network));
    assert!(!format!("{:?}", login()).contains("Password"));
}

#[test]
fn paths_are_checked() {
    let mut client = client(&Net::new());
    assert_eq!(client.delete("a\0b"), Err(Error::InvalidPath));
    assert_eq!(client.delete(&"a".repeat(4096)), Err(Error::InvalidPath));
}
