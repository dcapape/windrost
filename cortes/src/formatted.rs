//! Formatting: what is erased of each disk, and that nothing else is.

use crate::disk::{self, Disk, Event, Image};
use crate::fs::fat::ARCHIVE;
use crate::fs::reformat::{format, target};
use crate::fs::volume::{Format, FormatOptions, Volume};
use crate::{Failure, failed};
use comun::nt::Status;
use std::ops::Range;

const SECTORS: u32 = 200 << 11;
const FORMATS: [Format; 3] = [Format::Fat32, Format::ExFat, Format::Ntfs];

type Line = (u8, u32, u32);

fn table(lines: &[Line]) -> [u8; disk::SECTOR] {
    let mut table = [0; disk::SECTOR];
    for (line, (kind, start, length)) in table[446..].as_chunks_mut::<16>().0.iter_mut().zip(lines)
    {
        line[4] = *kind;
        line[8..12].copy_from_slice(&start.to_le_bytes());
        line[12..].copy_from_slice(&length.to_le_bytes());
    }
    table[510..].copy_from_slice(&[0x55, 0xAA]);
    table
}

/// Formats an image, looks at what has been written and uses the volume.
fn attempt(image: &Image, kind: Format, place: &Range<u32>) -> Result<Image, Failure> {
    let options = FormatOptions {
        label: "NUEVA",
        ..FormatOptions::default()
    };
    let error = failed("al dar formato");
    let (mut disk, events) = Disk::new(SECTORS, image.clone());
    // What the question says that is going to be lost.
    let bytes = target(&mut disk).map_err(&error)?.bytes();
    let whole = SECTORS as u64 * disk::SECTOR as u64;
    if bytes != place.len() as u64 * disk::SECTOR as u64 && bytes != whole {
        return Err(format!("{kind:?}: se dice que se borran {bytes}"));
    }
    format(disk, kind, &options).map_err(&error)?;
    let mut image = image.clone();
    let apply = |image: &mut Image, can_be_table: bool| {
        for event in events.take() {
            if let Event::Write(sector, data) = event {
                if !(place.contains(&sector) || can_be_table && sector == 0) {
                    return Err(format!("{kind:?}: se escribe fuera, en {sector}"));
                }
                disk::store(image, sector, &data);
            }
        }
        Ok(())
    };
    apply(&mut image, true)?;
    let (disk, events) = Disk::new(SECTORS, image.clone());
    let mut volume = Volume::open(disk).map_err(&error)?;
    let system = volume.system();
    let wanted = match kind {
        Format::Fat32 => "FAT32",
        Format::ExFat => "exFAT",
        Format::Ntfs => "NTFS",
    };
    let (_, label) = volume.identity().map_err(&error)?;
    let problems = volume.check().map_err(&error)?;
    if (system, &*label, volume.can_write(), problems.len()) != (wanted, "NUEVA", true, 0) {
        return Err(format!("{kind:?}: sale {system} «{label}»: {problems:?}"));
    }
    let root = volume.root();
    let list = volume.list(&root).map_err(&error)?;
    // Those of NTFS itself are not files of anyone.
    if list
        .iter()
        .any(|entry| !entry.name.starts_with('$') && entry.name != ".")
    {
        return Err(format!("{kind:?}: no ha quedado vacía"));
    }
    let mut file = volume.create(&root, "uno.txt", ARCHIVE).map_err(&error)?;
    let written = volume.write(&mut file, 0, &[7; 100_000]);
    written.map_err(&error)?;
    volume.finish().map_err(&error)?;
    for event in events.take() {
        if let Event::Write(sector, data) = event {
            if !place.contains(&sector) {
                return Err(format!("{kind:?}: al usarla se escribe fuera, en {sector}"));
            }
            disk::store(&mut image, sector, &data);
        }
    }
    Ok(image)
}

pub fn targets() -> Result<usize, Failure> {
    let data = [0x5A; disk::SECTOR];
    let middle = SECTORS / 2;
    // What does not say what it is.
    let with = |lines: &[Line]| Image::from([(0, table(lines)), (40, data), (middle + 9, data)]);
    let whole = 2048..SECTORS;
    let some = 4096..SECTORS - 100;
    let single = (0x83, some.start, some.end - some.start);
    let good = [
        ("en blanco", Image::new(), whole.clone()),
        (
            "con cualquier cosa",
            Image::from([(0, data)]),
            whole.clone(),
        ),
        ("con una tabla vacía", with(&[]), whole.clone()),
        ("con una partición", with(&[single]), some.clone()),
        (
            "con una partición, la tercera",
            with(&[(0, 0, 0), (0, 0, 0), single]),
            some,
        ),
    ];
    for (name, image, place) in good {
        let named = |error| format!("{name}: {error}");
        let mut image = image;
        // One after another, so that each finds what the others have left.
        for kind in FORMATS.into_iter().chain(FORMATS.into_iter().rev()) {
            image = attempt(&image, kind, &place).map_err(named)?;
        }
        if place.start > 2048 && image.get(&40) != Some(&data) {
            return Err(format!("{name}: se ha perdido lo de antes"));
        }
    }
    // Without a table, as the ones that start with the volume: it stays so.
    for kind in FORMATS {
        let inside =
            attempt(&Image::new(), kind, &whole).map_err(|error| format!("sin tabla: {error}"))?;
        let moved = inside.iter().filter(|(sector, _)| **sector >= 2048);
        let image: Image = moved.map(|(sector, data)| (sector - 2048, *data)).collect();
        for other in FORMATS {
            let image = attempt(&image, other, &(0..SECTORS));
            image.map_err(|error| format!("sin tabla: {error}"))?;
        }
    }
    // With several, the one that is used, and the other one stays as it was.
    let second = (0x0C, middle, SECTORS - middle);
    let first = attempt(
        &with(&[(0x07, 2048, middle - 2048)]),
        Format::Ntfs,
        &(2048..middle),
    )?;
    let mut two = first.clone();
    two.insert(0, table(&[(0x07, 2048, middle - 2048), second]));
    two.insert(middle + 9, data);
    for kind in FORMATS {
        let image =
            attempt(&two, kind, &(2048..middle)).map_err(|error| format!("con dos: {error}"))?;
        if image.get(&(middle + 9)) != Some(&data) {
            return Err("con dos: se ha tocado la otra".into());
        }
    }
    let gpt = Image::from([
        (0, table(&[(0xEE, 1, SECTORS - 1)])),
        (1, {
            let mut head = [0; disk::SECTOR];
            head[..8].copy_from_slice(b"EFI PART");
            head
        }),
    ]);
    let mut lone = gpt.clone();
    lone.remove(&0);
    let bad = [
        ("con GPT", gpt),
        ("con GPT sin su primera tabla", lone),
        (
            "con dos que no se conocen",
            with(&[(0x83, 2048, 5000), (0x83, 9000, 5000)]),
        ),
        (
            "con dos que se pisan",
            with(&[(0x07, 2048, 5000), (0x0C, 4000, 5000)]),
        ),
        ("con una que se sale", with(&[(0x07, 2048, SECTORS)])),
        ("con una que empieza en la tabla", with(&[(0x17, 0, 5000)])),
    ];
    for (name, image) in bad {
        let (mut disk, events) = Disk::new(SECTORS, image.clone());
        if target(&mut disk) != Err(Status::NOT_SUPPORTED) {
            return Err(format!("disco {name}: se podría dar formato"));
        }
        let result = format(disk, Format::ExFat, &FormatOptions::default());
        if result.is_ok() || !events.take().is_empty() {
            return Err(format!("disco {name}: se ha escrito"));
        }
    }
    // What is not valid is refused before erasing anything.
    let refuse = |sectors: u32, kind, label: &str, cluster, expected| {
        let (disk, events) = Disk::new(sectors, first.clone());
        let options = FormatOptions {
            label,
            cluster,
            ..FormatOptions::default()
        };
        match format(disk, kind, &options) {
            Err(error) if error == expected && events.take().is_empty() => Ok(()),
            _ => Err(format!(
                "{kind:?}, {label}, {cluster:?}: no se rechaza a tiempo"
            )),
        }
    };
    let (name, bad) = (Status::INVALID_VOLUME_LABEL, Status::INVALID_PARAMETER);
    refuse(SECTORS, Format::Fat32, "doce letras!", None, name)?;
    refuse(SECTORS, Format::Fat32, "a*b", None, name)?;
    refuse(SECTORS, Format::ExFat, "doce letras!", None, name)?;
    refuse(SECTORS, Format::Ntfs, &"x".repeat(33), None, name)?;
    refuse(SECTORS, Format::Ntfs, "", Some(16), bad)?;
    refuse(SECTORS, Format::Fat32, "", Some(3), bad)?;
    refuse(SECTORS, Format::Fat32, "", Some(64), Status::DISK_FULL)?;
    Ok(0)
}
