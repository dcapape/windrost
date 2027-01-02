//! A disk where windrost has been installed: with a GPT table, a partition before its own and the journal
//! at the end of its own.

use crate::disk::{Disk, Event, Image, SECTOR, store};
use crate::fs::bounds::Bounds;
use crate::fs::ntfs;
use crate::fs::partitions;
use crate::fs::volume::{FormatOptions, Volume};
use crate::{Failure, failed};
use comun::nt::Status;
use gpt::{Guid, Partition, Table, mbr};

const OWN: Guid = Guid::random([7; 16]);
const OTHER: Guid = Guid::random([8; 16]);
/// The other partition, which is never touched: writing outside of the volume and its journal is a
/// failure of the disk itself.
const FIRST: u64 = 2048;
const MIDDLE: u64 = 4096;

fn table(sectors: u32) -> Table {
    let mut table = Table::new(Guid::random([9; 16]), sectors.into()).expect("it fits");
    let end = table.free()[0].end() + 1;
    for (kind, id, name, first, end) in [
        (Guid::EFI, OTHER, "EFI", FIRST, MIDDLE),
        (Guid::BASIC_DATA, OWN, "windrost", MIDDLE, end),
    ] {
        let new = Partition {
            kind,
            id,
            first,
            last: end - 1,
            attributes: 0,
            name: name.into(),
        };
        table.add(new).expect("it fits");
    }
    table
}

/// Opens it as the kernel does, whichever its table is.
pub fn mount(mut disk: Disk) -> Result<Volume, Status> {
    let mut first = [0; SECTOR];
    disk.read(0, &mut first)?;
    match mbr::is_protective(&first) {
        true => Volume::mount_partition(disk, OWN),
        false => Volume::mount(disk),
    }
}

fn after(mut image: Image, events: Vec<Event>) -> Image {
    for event in events {
        if let Event::Write(sector, data) = event {
            store(&mut image, sector, &data);
        }
    }
    image
}

/// One that has just been installed.
pub fn image(sectors: u32) -> Result<Image, Failure> {
    let (mut disk, events) = Disk::new(sectors, Image::new());
    let table = table(sectors);
    let own = table.find(OWN).expect("it is there");
    let place = partitions::place(own).ok_or("no cabe")?;
    let options = FormatOptions {
        label: "WINDROST",
        is_own: true,
        ..FormatOptions::default()
    };
    disk.limit(Bounds::new(0..sectors, 0..0));
    let volume = place.start..place.start + place.length;
    let mut disk = ntfs::format_at(disk, volume, &options).map_err(failed("al dar formato"))?;
    disk.limit(Bounds::new(0..sectors, 0..0));
    partitions::write(&mut disk, &table).map_err(failed("al escribir la tabla"))?;
    Ok(after(Image::new(), events.take()))
}

/// Neither a disk with another partition, nor one with both tables damaged, is used or written. With
/// only one of them, it is.
pub fn damaged() -> Result<usize, Failure> {
    const SECTORS: u32 = 40 << 11;
    const LAST: u32 = SECTORS - 1;
    let good = image(SECTORS)?;
    let without = |sectors: &[u32]| {
        let mut image = good.clone();
        for sector in sectors {
            store(&mut image, *sector, &[0x55; SECTOR]);
        }
        image
    };
    for (name, image, is_right) in [
        ("entera", good.clone(), true),
        ("sin la principal", without(&[1]), true),
        ("sin la lista principal", without(&[2]), true),
        ("sin la de reserva", without(&[LAST]), true),
        ("sin ninguna", without(&[1, LAST]), false),
        ("sin ninguna lista", without(&[2, LAST - 32]), false),
        ("sin volumen", without(&[MIDDLE as u32]), false),
    ] {
        let (disk, events) = Disk::new(SECTORS, image.clone());
        let result = Volume::mount_partition(disk, OWN);
        if result.is_ok() != is_right || !events.take().is_empty() {
            return Err(format!("tabla GPT {name}: {is_right} y no es así"));
        }
        // Any other identifier is that of another system.
        let (disk, events) = Disk::new(SECTORS, image.clone());
        if Volume::mount_partition(disk, OTHER).is_ok() || !events.take().is_empty() {
            return Err(format!("tabla GPT {name}: se usa otra partición"));
        }
        // And whoever does not know which one it is leaves it alone.
        let (disk, events) = Disk::new(SECTORS, image);
        if Volume::mount(disk).is_ok() || !events.take().is_empty() {
            return Err(format!("tabla GPT {name}: se usa sin decir cuál"));
        }
    }
    Ok(0)
}
