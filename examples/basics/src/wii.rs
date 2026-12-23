// SPDX-License-Identifier: Zlib

//! Checks of the services on the I/O processor of the Wii.

use ogc::fs::{self, File, OpenOptions, SeekFrom};
use ogc::isfs::{self, Flash};
use ogc::{conf, es, ios, ipc};
use ogc_di::{Drive, SECTOR_SIZE};

use crate::{pattern, show};

pub fn check() -> bool {
    check_services() & check_files() & check_disc()
}

fn check_services() -> bool {
    let ask = || {
        conf::init()?;
        es::device_id()?;
        Ok::<_, ipc::Error>((ios::version()?, es::titles()?.len(), conf::language()?))
    };
    match ask() {
        Ok((version, titles, language)) => show(
            "services",
            titles != 0,
            format_args!("IOS {version}, titles: {titles}, language: {language:?}"),
        ),
        Err(error) => show("services", false, format_args!("{error}")),
    }
}

/// Works in a directory of the flash memory that the system clears at its start.
fn work_with_files() -> fs::Result<usize> {
    fs::mount("nand", Flash::new().map_err(|_| fs::Error::NoDevice)?)?;
    // An earlier run may have stopped in the middle.
    let _ = isfs::delete("/tmp/basics").wait();
    fs::set_current_dir("nand:/tmp")?;
    fs::create_dir("basics")?;
    fs::set_current_dir("basics")?;

    let data = pattern(100_001);
    fs::write("a", &data)?;
    let mut file = File::open_with("a", OpenOptions::new().read(true).append(true))?;
    file.write_all(b"the end")?;
    file.seek(SeekFrom::Start(100_000))?;
    let mut end = [0; 9];
    let len = file.read(&mut end)?;
    file.close()?;
    assert_eq!((len, end[0]), (8, data[100_000]));
    assert_eq!(&end[1..8], b"the end");

    fs::create_dir("b")?;
    fs::rename("a", "b/a")?;
    assert_eq!(fs::metadata("a"), Err(fs::Error::NotFound));
    let contents = fs::read("b/a")?;
    assert_eq!(contents[..100_001], data);
    let entries = fs::read_dir("/tmp/basics/b")?;
    assert_eq!((entries.len(), &*entries[0].name), (1, "a"));
    assert_eq!(entries[0].metadata.size, 100_008);

    // The service moves files, but does not give them another name.
    assert_eq!(fs::rename("b/a", "b/c"), Err(fs::Error::InvalidInput));

    fs::write("b/a", b"short")?;
    assert_eq!(fs::read("b/a")?, b"short");
    assert_eq!(fs::remove_dir("b"), Err(fs::Error::DirectoryNotEmpty));
    fs::remove_file("b/a")?;
    fs::remove_dir("b")?;
    fs::set_current_dir("..")?;
    fs::remove_dir("basics")?;
    let space = fs::space("")?;
    assert!(space.free <= space.total && space.free != 0);
    fs::unmount("nand")?;
    Ok(contents.len())
}

fn check_files() -> bool {
    match work_with_files() {
        Ok(len) => show(
            "files",
            true,
            format_args!("{len} bytes to the flash memory and back"),
        ),
        Err(error) => show("files", false, format_args!("{error}")),
    }
}

/// It is fine if there is no disc.
fn check_disc() -> bool {
    let mut sector = [0; SECTOR_SIZE];
    let mut read = || {
        let mut drive = Drive::open()?;
        drive.mount()?;
        drive.read_sectors(0, &mut sector)
    };
    match read() {
        Ok(()) => show(
            "disc",
            true,
            format_args!(
                "the first sector starts with {}",
                sector[..6].escape_ascii()
            ),
        ),
        Err(error) => show(
            "disc",
            matches!(error, ogc_di::Error::NoDisc | ogc_di::Error::NoAccess),
            format_args!("{error}"),
        ),
    }
}
