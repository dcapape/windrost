//! What is put to the test: the volumes of windrost, which have a journal, and those that are plugged
//! in, which do not.

use crate::disk::{self, Disk, Event, Image};
use crate::fs::exfat;
use crate::fs::volume::{Format, Volume, permission};
use crate::{Failure, Tree, failed};
use comun::nt::Status;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub type Events = Rc<RefCell<Vec<Event>>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Subject {
    Own(Format),
    ExFat,
    /// An NTFS volume of another system. With `true`, a cut may leave a record half written.
    TheirNtfs(bool),
}

/// Where the volume starts in those that are plugged in.
pub const START: u32 = 2048;

pub fn store_all(image: &mut Image, events: &Events) {
    for event in events.take() {
        if let Event::Write(sector, data) = event {
            disk::store(image, sector, &data);
        }
    }
}

/// A partition table with a single one, which takes up the rest.
pub fn table(image: &mut Image, kind: u8, sectors: u32) {
    let mut table = [0; disk::SECTOR];
    table[446 + 4] = kind;
    table[446 + 8..][..4].copy_from_slice(&START.to_le_bytes());
    table[446 + 12..][..4].copy_from_slice(&(sectors - START).to_le_bytes());
    table[510..].copy_from_slice(&[0x55, 0xAA]);
    image.insert(0, table);
}

impl Subject {
    /// An empty volume, what is asked of its disk and what the disk had before.
    pub fn make(self, sectors: u32) -> Result<(Volume, Events, Image), Failure> {
        let error = failed("al dar formato");
        match self {
            Self::Own(format) => {
                let blank = Image::from([(0, permission(sectors, format))]);
                let (disk, events) = Disk::new(sectors, blank);
                Ok((Volume::mount(disk).map_err(error)?, events, Image::new()))
            }
            Self::TheirNtfs(_) => {
                let (volume, events, mut image) = Self::Own(Format::Ntfs).make(sectors)?;
                volume.unmount().map_err(&error)?;
                store_all(&mut image, &events);
                // Without our name, it is as if it were of anyone.
                let is_boot = |data: &&mut [u8; disk::SECTOR]| data[3..11] == *b"NTFS    ";
                for boot in image.values_mut().filter(is_boot) {
                    boot[84..92].fill(0);
                }
                let (disk, events) = Disk::new(sectors, image.clone());
                Ok((self.mount(disk).map_err(&error)?, events, image))
            }
            Self::ExFat => {
                let (disk, events) = Disk::new(sectors, Image::new());
                let label: Vec<u16> = "Prueba ñ".encode_utf16().collect();
                exfat::format(disk, START..sectors, &label, None).map_err(&error)?;
                let mut image = Image::new();
                store_all(&mut image, &events);
                table(&mut image, 7, sectors);
                let (disk, events) = Disk::new(sectors, image.clone());
                Ok((self.mount(disk).map_err(&error)?, events, image))
            }
        }
    }

    pub fn mount(self, disk: Disk) -> Result<Volume, Status> {
        match self {
            Self::Own(_) => Volume::mount(disk),
            Self::ExFat | Self::TheirNtfs(_) => Volume::open(disk),
        }
    }

    pub fn has_journal(self) -> bool {
        matches!(self, Self::Own(_))
    }

    /// Of what is wrong after a cut, what should not be. Without a journal there may be clusters that
    /// are of nobody, and a file that was being moved may be in both places.
    pub fn serious(self, mut problems: Vec<String>) -> Vec<String> {
        if !self.has_journal() {
            let is_mild = |problem: &String| {
                problem.ends_with("no son de nadie") || problem.ends_with("también en otro sitio")
            };
            problems.retain(|problem| !is_mild(problem));
        }
        problems
    }
}

/// What is left after a cut: the files, how many cannot be read and what is wrong.
pub struct Remains {
    pub files: BTreeMap<String, Option<Vec<u8>>>,
    pub broken: usize,
    pub problems: Vec<String>,
}

/// An NTFS volume of another system that was cut is only read until Windows repairs it. What matters is
/// what it will find in its records.
pub fn remains(volume: &mut Volume, with_data: bool) -> Result<Option<Remains>, Failure> {
    let Volume::Ntfs(ntfs) = volume else {
        return Ok(None);
    };
    if ntfs.only_read().is_none() {
        return Ok(None);
    }
    let survey = ntfs.survey().map_err(failed("al repasar los registros"))?;
    let (mut files, mut broken) = (BTreeMap::new(), survey.broken);
    for (i, (name, entry)) in survey.files.into_iter().enumerate() {
        let mut data = (!entry.is_directory()).then(Vec::new);
        if with_data && let Some(data) = &mut data {
            data.resize(entry.size as usize, 0);
            if volume.read(&entry, 0, data).is_err() {
                broken += 1;
                continue;
            }
        }
        files.insert(format!("{i}\\{name}"), data);
    }
    Ok(Some(Remains {
        files,
        broken,
        problems: survey.problems,
    }))
}

fn leaf(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

/// Without a journal, what was done together may be there only in part. But each file is one that there
/// was, whole, and none of those that were all the time is missing, save for those half written.
pub fn is_possible(
    found: &BTreeMap<String, Option<Vec<u8>>>,
    history: &[Tree],
    mut broken: usize,
) -> Result<(), String> {
    type Versions<'a> = BTreeMap<u64, (BTreeSet<&'a str>, Vec<Option<&'a Vec<u8>>>, usize)>;
    let mut all = Versions::new();
    for tree in history {
        for (path, (id, data)) in tree {
            let (names, versions, moments) = all.entry(*id).or_default();
            names.insert(leaf(path));
            versions.push(data.as_deref());
            *moments += 1;
        }
    }
    let is_it = |path: &str, data: &Option<Vec<u8>>, id: &u64| {
        let (names, versions, _) = &all[id];
        let Some(data) = data else {
            return names.contains(leaf(path)) && versions.contains(&None);
        };
        let versions: Vec<&Vec<u8>> = versions.iter().flatten().copied().collect();
        let has = |(at, byte): (usize, &u8)| versions.iter().any(|v| v.get(at) == Some(byte));
        names.contains(leaf(path))
            && versions.iter().any(|version| version.len() == data.len())
            && (versions.contains(&data) || data.iter().enumerate().all(has))
    };
    for (path, data) in found {
        if !all.keys().any(|id| is_it(path, data, id)) {
            let named = all.iter().filter(|(_, (names, _, _))| names.contains(leaf(path)));
            let known: Vec<String> = named
                .map(|(id, (_, versions, _))| {
                    let sizes: Vec<_> = versions.iter().map(|v| v.map(Vec::len)).collect();
                    format!("{id}: {sizes:?}")
                })
                .collect();
            let size = data.as_ref().map(Vec::len);
            return Err(format!("{path} ({size:?}) no es como fue nunca: {known:?}"));
        }
    }
    for (id, (names, _, moments)) in &all {
        let is_there = || found.iter().any(|(path, data)| is_it(path, data, id));
        if *moments == history.len() && !is_there() {
            if broken > 0 {
                broken -= 1;
                continue;
            }
            return Err(format!("falta {names:?}"));
        }
    }
    Ok(())
}
