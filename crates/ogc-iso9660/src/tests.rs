// SPDX-License-Identifier: Zlib

use alloc::borrow::ToOwned;
use alloc::string::ToString;

use ogc_core::disc::{DeviceType, Features};

use super::*;

#[derive(Debug, PartialEq, Eq)]
struct OutOfRange;

#[derive(Debug)]
struct Image {
    data: Vec<u8>,
    sector_size: usize,
    inserted: bool,
}

impl Disc for Image {
    type Error = OutOfRange;

    fn device_type(&self) -> DeviceType {
        DeviceType::GAMECUBE_DVD
    }

    fn features(&self) -> Features {
        Features::READ | Features::GAMECUBE_DVD
    }

    fn sector_size(&self) -> usize {
        self.sector_size
    }

    fn is_inserted(&mut self) -> bool {
        self.inserted
    }

    fn read_sectors(&mut self, sector: u32, buffer: &mut [u8]) -> Result<(), OutOfRange> {
        assert!(buffer.len().is_multiple_of(self.sector_size));
        let start = sector as usize * self.sector_size;
        let data = self
            .data
            .get(start..start + buffer.len())
            .ok_or(OutOfRange)?;
        buffer.copy_from_slice(data);
        Ok(())
    }

    fn write_sectors(&mut self, _: u32, _: &[u8]) -> Result<(), OutOfRange> {
        Err(OutOfRange)
    }
}

fn record(name: &[u8], sector: u32, size: u32, flags: u8) -> Vec<u8> {
    let mut data = vec![0; (RECORD_HEADER + name.len()).next_multiple_of(2)];
    data[0] = data.len() as u8;
    data[2..6].copy_from_slice(&sector.to_le_bytes());
    data[6..10].copy_from_slice(&sector.to_be_bytes());
    data[10..14].copy_from_slice(&size.to_le_bytes());
    data[14..18].copy_from_slice(&size.to_be_bytes());
    data[25] = flags;
    data[32] = name.len() as u8;
    data[33..33 + name.len()].copy_from_slice(name);
    data
}

fn path_record(name: &[u8], sector: u32, parent: u16) -> Vec<u8> {
    let mut data = vec![name.len() as u8, 0];
    data.extend(sector.to_be_bytes());
    data.extend(parent.to_be_bytes());
    data.extend(name);
    data.resize(data.len().next_multiple_of(2), 0);
    data
}

const TABLE: u32 = 19;
const ROOT: u32 = 20;
const SUB: u32 = 22;
const NESTED: u32 = 23;
const HELLO: u32 = 24;
const LARGE: u32 = 25;
const LARGE_SIZE: u32 = 3 * SECTOR_SIZE as u32 + 5;
const SECTORS: usize = 29;

fn large(position: usize) -> u8 {
    (position / 7) as u8
}

fn image(joliet: bool) -> Image {
    let encode = |name: &str| -> Vec<u8> {
        if joliet {
            name.encode_utf16().flat_map(u16::to_be_bytes).collect()
        } else {
            name.bytes().collect()
        }
    };
    let mut data = vec![0; SECTORS * SECTOR_SIZE];
    let mut put = |sector: u32, offset: usize, bytes: &[u8]| {
        let start = sector as usize * SECTOR_SIZE + offset;
        data[start..start + bytes.len()].copy_from_slice(bytes);
    };
    let table = [
        path_record(&[0], ROOT, 1),
        path_record(&encode("SUB"), SUB, 1),
        path_record(&encode("NESTED"), NESTED, 2),
    ]
    .concat();
    put(TABLE, 0, &table);

    let mut descriptor = vec![0; SECTOR_SIZE];
    descriptor[0] = if joliet { 2 } else { 1 };
    descriptor[1..7].copy_from_slice(b"CD001\x01");
    let mut label = encode("MY DISC");
    while label.len() < 32 {
        label.extend(encode(" "));
    }
    descriptor[40..72].copy_from_slice(&label);
    descriptor[84..88].copy_from_slice(&(SECTORS as u32).to_be_bytes());
    descriptor[136..140].copy_from_slice(&(table.len() as u32).to_be_bytes());
    descriptor[148..152].copy_from_slice(&TABLE.to_be_bytes());
    let root_size = 2 * SECTOR_SIZE as u32;
    descriptor[156..190].copy_from_slice(&record(&[0], ROOT, root_size, FLAG_DIRECTORY));
    put(17, 0, &descriptor);
    put(18, 0, b"\xffCD001\x01");

    let itself = |sector, size| record(&[0], sector, size, FLAG_DIRECTORY);
    let parent = |sector, size| record(&[1], sector, size, FLAG_DIRECTORY);
    let size = SECTOR_SIZE as u32;
    let first = [
        itself(ROOT, root_size),
        parent(ROOT, root_size),
        record(&encode("HELLO.TXT;1"), HELLO, 5, 0),
    ];
    put(ROOT, 0, &first.concat());
    let second = [
        record(&encode("Large.bin"), LARGE, LARGE_SIZE, 0),
        record(&encode("SUB"), SUB, size, FLAG_DIRECTORY),
    ];
    put(ROOT + 1, 0, &second.concat());
    let sub = [
        itself(SUB, size),
        parent(ROOT, root_size),
        record(&encode("NESTED"), NESTED, size, FLAG_DIRECTORY),
    ];
    put(SUB, 0, &sub.concat());
    let nested = [
        itself(NESTED, size),
        parent(SUB, size),
        record(&encode("a;1"), HELLO, 5, 0),
    ];
    put(NESTED, 0, &nested.concat());
    put(HELLO, 0, b"hello");
    let contents: Vec<u8> = (0..LARGE_SIZE as usize).map(large).collect();
    put(LARGE, 0, &contents);
    Image {
        data,
        sector_size: SECTOR_SIZE,
        inserted: true,
    }
}

#[test]
fn reads_plain_and_joliet_volumes() {
    for joliet in [false, true] {
        let mut volume = Volume::mount(image(joliet)).ok().unwrap();
        assert_eq!(volume.label(), "MY DISC");
        let names = |entries: Vec<Entry>| -> Vec<String> {
            entries.into_iter().map(|entry| entry.name).collect()
        };
        let root = volume.read_dir("/").unwrap();
        assert_eq!(names(root), ["HELLO.TXT", "Large.bin", "SUB"]);
        assert_eq!(names(volume.read_dir("sub/").unwrap()), ["NESTED"]);
        assert_eq!(volume.read("/hello.txt").unwrap(), b"hello");
        assert_eq!(volume.read("//SUB//nested/A").unwrap(), b"hello");
        assert_eq!(
            volume.metadata("/sub/nested").unwrap(),
            Entry {
                name: "NESTED".to_owned(),
                sector: NESTED,
                size: SECTOR_SIZE as u32,
                is_dir: true,
            }
        );
    }
}

#[test]
fn reads_up_to_the_end_of_the_disc() {
    let mut volume = Volume::mount(image(false)).ok().unwrap();
    let mut file = volume.open("large.bin").unwrap();
    assert_eq!(file.size(), LARGE_SIZE);
    assert_eq!(file.seek(SeekFrom::End(-10)), Some(LARGE_SIZE - 10));
    let mut buffer = [0; 32];
    assert_eq!(file.read(&mut volume, &mut buffer), Ok(10));
    let expected: Vec<u8> = (LARGE_SIZE as usize - 10..).take(10).map(large).collect();
    assert_eq!(buffer[..10], expected);
    assert_eq!(file.read(&mut volume, &mut buffer), Ok(0));
    assert_eq!(file.seek(SeekFrom::Current(1)), None);
    assert_eq!(file.seek(SeekFrom::Current(-(LARGE_SIZE as i64) - 1)), None);
    assert_eq!(file.position(), LARGE_SIZE);
    assert_eq!(file.seek(SeekFrom::Start(2047)), Some(2047));
    assert_eq!(file.read(&mut volume, &mut buffer[..2]), Ok(2));
    assert_eq!(buffer[..2], [large(2047), large(2048)]);
}

#[test]
fn devices_with_small_sectors_work() {
    let mut volume = Volume::mount(Image {
        sector_size: 512,
        ..image(true)
    })
    .ok()
    .unwrap();
    assert_eq!(volume.read("HELLO.TXT").unwrap(), b"hello");
}

#[test]
fn relative_paths_start_at_the_current_directory() {
    let mut volume = Volume::mount(image(false)).ok().unwrap();
    volume.set_current_dir("sub").unwrap();
    assert!(volume.metadata("nested").unwrap().is_dir);
    volume.set_current_dir("nested").unwrap();
    assert_eq!(volume.read("a").unwrap(), b"hello");
    assert_eq!(volume.read("../../hello.txt").unwrap(), b"hello");
    assert_eq!(volume.metadata("../../..").unwrap().sector, ROOT);
    assert_eq!(volume.metadata("/").unwrap().sector, ROOT);
}

#[test]
fn wrong_paths_are_errors() {
    let mut volume = Volume::mount(image(false)).ok().unwrap();
    assert_eq!(volume.open("missing").unwrap_err(), Error::NotFound);
    assert_eq!(volume.open("missing/file").unwrap_err(), Error::NotFound);
    assert_eq!(volume.open("sub").unwrap_err(), Error::IsDirectory);
    assert_eq!(volume.open("hello.txt/").unwrap_err(), Error::NotDirectory);
    assert_eq!(
        volume.read_dir("hello.txt").unwrap_err(),
        Error::NotDirectory
    );
}

#[test]
fn broken_volumes_are_rejected() {
    let error = |image| Volume::mount(image).err().unwrap();
    let mut other = image(false);
    other.inserted = false;
    assert_eq!(error(other), Error::NoDisc);

    let mut other = image(false);
    other.sector_size = 4096;
    assert_eq!(error(other), Error::SectorSize);

    let mut other = image(false);
    other.data[17 * SECTOR_SIZE + 1] = b'X';
    assert_eq!(error(other), Error::NoVolume);

    // A directory whose parent comes later.
    let mut other = image(false);
    other.data[TABLE as usize * SECTOR_SIZE + 17] = 9;
    assert_eq!(error(other), Error::Corrupt);

    let mut other = image(false);
    other.data.truncate(10 * SECTOR_SIZE);
    assert_eq!(error(other), Error::Device(OutOfRange));
    assert_eq!(
        Error::Device(OutOfRange).to_string(),
        "device error: OutOfRange"
    );

    // A record that runs past the end of its sector.
    let mut other = image(false);
    let first = NESTED as usize * SECTOR_SIZE;
    for offset in (0..SECTOR_SIZE - 34).step_by(34) {
        let itself = record(&[0], NESTED, SECTOR_SIZE as u32, FLAG_DIRECTORY);
        other.data[first + offset..first + offset + 34].copy_from_slice(&itself);
    }
    other.data[first + 60 * 34] = 200;
    let mut volume = Volume::mount(other).ok().unwrap();
    assert_eq!(volume.read_dir("sub/nested").unwrap_err(), Error::Corrupt);
}

#[test]
fn works_as_a_device() {
    use ogc_fs::{EntryKind, Error, FileSystem, OpenOptions};

    fn check(volume: &mut impl FileSystem) {
        let options = OpenOptions::new().read(true);
        let mut file = volume.open("/large.bin", &options).ok().unwrap();
        let mut buffer = [0; 8];
        let end = u64::from(LARGE_SIZE);
        assert_eq!(volume.read(&mut file, end - 3, &mut buffer), Ok(3));
        assert_eq!(buffer[2], large(LARGE_SIZE as usize - 1));
        assert_eq!(volume.read(&mut file, 0, &mut buffer), Ok(8));
        assert_eq!(volume.read(&mut file, end + 1, &mut buffer), Ok(0));
        assert_eq!(volume.read(&mut file, 1 << 32, &mut buffer), Ok(0));
        let metadata = volume.file_metadata(&mut file).unwrap();
        assert_eq!(metadata, volume.metadata("/Large.bin").unwrap());
        assert_eq!((metadata.size, metadata.inode), (end, LARGE.into()));

        let entries = volume.read_dir("/").unwrap();
        assert_eq!(entries[2].name, "SUB");
        assert_eq!(entries[2].metadata.kind, EntryKind::Directory);
        assert_eq!(entries[2].metadata, volume.metadata("/sub").unwrap());

        let write = volume.open("/hello.txt", &options.write(true));
        assert_eq!(write.err(), Some(Error::ReadOnly));
        assert_eq!(
            volume.open("/sub", &options).err(),
            Some(Error::IsADirectory)
        );
        assert_eq!(volume.metadata("/a"), Err(Error::NotFound));
        assert_eq!(volume.remove_file("/hello.txt"), Err(Error::ReadOnly));
        let space = volume.space().unwrap();
        assert_eq!((space.free, space.total), (0, 29 * 2048));
    }

    check(&mut Volume::mount(image(true)).ok().unwrap());
}
