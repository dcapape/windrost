//! What random operations on a few small files do not reach: folders of several levels, files in many
//! pieces, links and a table of files that has to grow. And images for other systems to read.

use crate::disk::{self, Disk, Event, Image};
use crate::fs::fat::{ARCHIVE, DIRECTORY, Entry, LINK};
use crate::fs::volume::{Format, Volume};
use crate::subject::{START, Subject};
use crate::{Failure, Random, blank, failed, find, read_tree};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::rc::Rc;

const SECTORS: u32 = 200 << 11;

type Contents = BTreeMap<String, Vec<u8>>;

struct Shapes {
    subject: Subject,
    volume: Volume,
    events: Rc<RefCell<Vec<Event>>>,
    image: Image,
    random: Random,
    expected: Contents,
    cuts: usize,
}

impl Shapes {
    fn new(subject: Subject) -> Result<Self, Failure> {
        let (volume, events, image) = subject.make(SECTORS)?;
        Ok(Self {
            subject,
            volume,
            events,
            image,
            random: Random(0x1234_5678_9ABC_DEF1),
            expected: Contents::new(),
            cuts: 0,
        })
    }

    /// Everything as it is now, and as it is after a cut, has to be healthy.
    fn verify(&mut self, when: &str) -> Result<(), Failure> {
        let flushes = self.store();
        self.healthy(when)?;
        // A cut here loses what has not been saved, but breaks nothing.
        let (disk, _) = Disk::new(SECTORS, self.image.clone());
        let mut volume = self.subject.mount(disk).map_err(failed(when))?;
        let problems = self.subject.serious(volume.check().map_err(failed(when))?);
        self.cuts += flushes.min(1);
        match problems.is_empty() {
            true => Ok(()),
            false => Err(format!(
                "{when}, tras un corte: {}",
                problems[..problems.len().min(9)].join("; ")
            )),
        }
    }

    fn store(&mut self) -> usize {
        let mut flushes = 0;
        for event in self.events.take() {
            match event {
                Event::Write(sector, data) => disk::store(&mut self.image, sector, &data),
                Event::Flush => flushes += 1,
            }
        }
        flushes
    }

    fn healthy(&mut self, when: &str) -> Result<(), Failure> {
        let problems = self.volume.check().map_err(failed(when))?;
        if !problems.is_empty() {
            return Err(format!(
                "{when}: {}",
                problems[..problems.len().min(9)].join("; ")
            ));
        }
        let found = read_tree(&mut self.volume)?;
        let found: Contents = found
            .into_iter()
            .filter_map(|(path, data)| Some((path, data?)))
            .collect();
        if found == self.expected {
            return Ok(());
        }
        let is_wrong = |(path, data): &(&String, &Vec<u8>)| found.get(*path) != Some(data);
        let wrong = self.expected.iter().filter(is_wrong).map(|(path, _)| path);
        let wrong: Vec<_> = wrong.take(5).collect();
        let (have, expected) = (found.len(), self.expected.len());
        Err(format!(
            "{when}: hay {have} archivos de {expected}; mal {wrong:?}"
        ))
    }

    fn create(&mut self, folder: &str, name: &str, data: &[u8]) -> Result<Entry, Failure> {
        let parent = find(&mut self.volume, folder)?;
        let created = self.volume.create(&parent, name, ARCHIVE);
        let mut entry = created.map_err(failed("al crear"))?;
        let written = self.volume.write(&mut entry, 0, data);
        written.map_err(failed("al escribir"))?;
        self.expected
            .insert(format!("{folder}\\{name}"), data.to_vec());
        Ok(entry)
    }

    fn remove(&mut self, path: &str) -> Result<(), Failure> {
        let entry = find(&mut self.volume, path)?;
        self.volume.remove(&entry).map_err(failed("al borrar"))?;
        self.expected.remove(path);
        Ok(())
    }

    /// A folder with thousands of names, put in and taken out in any order.
    fn many_names(&mut self) -> Result<(), Failure> {
        const COUNT: usize = 3000;
        let root = self.volume.root();
        let made = self.volume.create(&root, "Muchos", DIRECTORY);
        made.map_err(failed("al crear"))?;
        let mut paths = Vec::new();
        for i in 0..COUNT {
            let number = self.random.below(1 << 30);
            let name = format!("{number:x} ñÑ {i}{}", "z".repeat(self.random.below(180)));
            self.create("\\Muchos", &name, name.as_bytes())?;
            paths.push(format!("\\Muchos\\{name}"));
            if i % 1000 == 999 {
                self.verify("con muchos nombres")?;
            }
        }
        for left in (0..COUNT).rev() {
            let path = paths.swap_remove(self.random.below(paths.len()));
            self.remove(&path)?;
            if left % 500 == 0 || (left < 40 && left % 4 == 0) {
                self.verify("al quitar muchos nombres")?;
            }
            if left == COUNT / 2 {
                // And with some in between, they are also changed.
                for i in 0..300 {
                    let at = self.random.below(paths.len());
                    let (from, to) = (paths[at].clone(), format!("a {i}{}", "y".repeat(i / 2)));
                    let entry = find(&mut self.volume, &from)?;
                    let parent = find(&mut self.volume, "\\Muchos")?;
                    let renamed = self.volume.rename(&entry, &parent, &to, None);
                    renamed.map_err(failed("al cambiar el nombre"))?;
                    let data = self.expected.remove(&from).expect("estaba");
                    paths[at] = format!("\\Muchos\\{to}");
                    self.expected.insert(paths[at].clone(), data);
                }
                self.verify("al cambiar nombres")?;
            }
        }
        Ok(())
    }

    /// Two files that grow in turns: neither has its clusters together.
    fn many_pieces(&mut self) -> Result<(), Failure> {
        const TURNS: usize = 1500;
        let mut files = Vec::new();
        for i in 0..2 {
            files.push((self.create("", &format!("Trozos {i}"), &[])?, Vec::new()));
        }
        // Between them, clusters taken here and there, so that not even their distances are alike.
        for turn in 0..TURNS {
            for (entry, data) in &mut files {
                let piece = vec![1 + turn as u8 % 255; 4096 * (1 + turn % 3)];
                let written = self.volume.write(entry, data.len() as u64, &piece);
                written.map_err(failed("a trozos"))?;
                data.extend(piece);
            }
        }
        for (entry, data) in &files {
            self.expected
                .insert(format!("\\{}", entry.name), data.clone());
        }
        self.verify("a trozos")?;
        for (step, size) in [9_000_000, 5_000_123, 400_000, 100].into_iter().enumerate() {
            let (entry, data) = &mut files[step % 2];
            data.truncate(size);
            let shorter = self.volume.set_size(entry, data.len() as u64);
            shorter.map_err(failed("al acortar"))?;
            self.expected
                .insert(format!("\\{}", entry.name), data.clone());
            self.verify("al acortar")?;
        }
        self.remove("\\Trozos 1")?;
        self.verify("al borrar uno a trozos")
    }

    /// Until there is no room, and then everything out.
    fn full(&mut self) -> Result<(), Failure> {
        let mut count = 0;
        loop {
            let name = format!("Lleno {count}");
            let data = vec![count as u8 | 1; 3_000_000];
            let root = self.volume.root();
            let mut entry = match self.volume.create(&root, &name, ARCHIVE) {
                Ok(entry) => entry,
                Err(_) => break,
            };
            let result = self.volume.write(&mut entry, 0, &data);
            let written = if result.is_ok() { data } else { Vec::new() };
            self.expected.insert(format!("\\{name}"), written);
            count += 1;
            if result.is_err() {
                break;
            }
        }
        self.verify("lleno")?;
        for i in 0..count {
            self.remove(&format!("\\Lleno {i}"))?;
        }
        self.verify("al vaciarlo")
    }

    fn links(&mut self) -> Result<(), Failure> {
        const NAMES: usize = 40;
        let error = failed("con enlaces");
        let root = self.volume.root();
        let folder = self
            .volume
            .create(&root, "Enlaces", DIRECTORY)
            .map_err(&error)?;
        let mut first = self.create("\\Enlaces", "original", b"uno")?;
        for i in 0..NAMES {
            // Long enough for the names not to fit in a record.
            let name = format!("otro nombre {i} {}", "w".repeat(60));
            let place = if i % 2 == 0 { &folder } else { &root };
            let link = self.volume.link(&first, place, &name).map_err(&error)?;
            let path = if i % 2 == 0 { "\\Enlaces\\" } else { "\\" };
            self.expected
                .insert(format!("{path}{name}"), b"uno".to_vec());
            first = link;
        }
        if self.volume.links(&first).map_err(&error)? != NAMES as u32 + 1 {
            return Err("no cuadra cuántos nombres hay".into());
        }
        self.volume
            .write(&mut first, 0, "dos y más".as_bytes())
            .map_err(&error)?;
        for data in self.expected.values_mut().filter(|data| *data == b"uno") {
            *data = b"dos y m\xC3\xA1s".to_vec();
        }
        self.verify("con enlaces")?;
        self.remove("\\Enlaces\\original")?;
        self.verify("sin el primer nombre")?;

        let mut link = self
            .volume
            .create(&folder, "simbólico", 0)
            .map_err(&error)?;
        let mut data = 0xA000_000C_u32.to_le_bytes().to_vec();
        let target: Vec<u8> = "..\\Trozos 0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let length = target.len() as u16;
        for value in [12 + length * 2, 0, 0, length, length, length, 1, 0] {
            data.extend(value.to_le_bytes());
        }
        data.extend(&target);
        data.extend(&target);
        self.volume.set_link(&mut link, &data).map_err(&error)?;
        let again = find(&mut self.volume, "\\Enlaces\\simbólico")?;
        if again.attributes & LINK == 0 || again.size != data.len() as u64 {
            return Err("el enlace no lo es".into());
        }
        self.expected.insert("\\Enlaces\\simbólico".into(), data);
        self.verify("con un enlace simbólico")?;
        self.remove("\\Enlaces\\simbólico")?;
        self.verify("sin él")
    }
}

/// The date of a folder changes with the names it has, and a cut does not separate one from the
/// other.
pub fn folder_dates(subject: Subject) -> Result<usize, Failure> {
    let mut shapes = Shapes::new(subject)?;
    let result = shapes.folder_dates();
    result.map_err(|e| format!("{subject:?}, fechas de carpetas: {e}"))?;
    Ok(shapes.cuts)
}

impl Shapes {
    /// The date of each folder and the names it has.
    fn dated(volume: &mut Volume) -> Result<Vec<(i64, Vec<String>)>, Failure> {
        let error = failed("al mirar las fechas");
        let look = |path| {
            let folder = find(volume, path)?;
            let [_, date] = volume.times(&folder).map_err(&error)?;
            let above = if path == "\\A\\B" { "\\A" } else { "\\" };
            // What the folder above says is the same.
            let above = find(volume, above)?;
            let entries = volume.list(&above).map_err(&error)?;
            if !entries.iter().any(|entry| entry.modified == date) {
                return Err(format!("la de encima no dice la fecha de {path}"));
            }
            let names = volume.list(&folder).map_err(&error)?;
            Ok((date, names.into_iter().map(|entry| entry.name).collect()))
        };
        ["\\A", "\\A\\B", "\\C"].into_iter().map(look).collect()
    }

    /// Does something, and looks at it after a cut at any point.
    fn dates_after(
        &mut self,
        what: &str,
        changed: [bool; 3],
        action: impl FnOnce(&mut Volume) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let before = Self::dated(&mut self.volume)?;
        action(&mut self.volume)?;
        let after = Self::dated(&mut self.volume)?;
        for ((before, after), changed) in before.iter().zip(&after).zip(changed) {
            if (after.0 > before.0) != changed || !changed && after != before {
                return Err(format!("{what}: {before:?}, {after:?}"));
            }
        }
        self.volume.flush().map_err(failed(what))?;
        for event in self.events.take() {
            let Event::Write(sector, data) = event else {
                continue;
            };
            disk::store(&mut self.image, sector, &data);
            if !self.subject.has_journal() {
                // Each thing may be there without the other.
                continue;
            }
            let (disk, _) = Disk::new(SECTORS, self.image.clone());
            let mut volume = Volume::mount(disk).map_err(failed(what))?;
            let found = Self::dated(&mut volume)?;
            if found != before && found != after {
                return Err(format!("{what}, tras un corte: {found:?}"));
            }
            self.cuts += 1;
        }
        Ok(())
    }

    fn folder_dates(&mut self) -> Result<(), Failure> {
        let error = failed("fechas");
        let root = self.volume.root();
        let mut create = |parent: &Entry, name| {
            let folder = self.volume.create(parent, name, DIRECTORY);
            folder.map_err(&error)
        };
        let a = create(&root, "A")?;
        create(&a, "B")?;
        create(&root, "C")?;
        self.volume.flush().map_err(&error)?;
        self.store();
        self.dates_after("crear", [true, false, false], |volume| {
            let folder = find(volume, "\\A")?;
            let file = volume.create(&folder, "un nombre largo.txt", ARCHIVE);
            file.map(drop).map_err(&error)
        })?;
        self.dates_after("escribir", [false; 3], |volume| {
            let mut file = find(volume, "\\A\\un nombre largo.txt")?;
            volume.write(&mut file, 0, &[7; 9000]).map_err(&error)?;
            volume.set_size(&mut file, 100).map_err(&error)
        })?;
        let rename = |volume: &mut Volume, from, to, name, replaced: Option<&str>| {
            let (entry, parent) = (find(volume, from)?, find(volume, to)?);
            let replaced = replaced.map(|path| find(volume, path)).transpose()?;
            let renamed = volume.rename(&entry, &parent, name, replaced.as_ref());
            renamed.map(drop).map_err(failed(from))
        };
        self.dates_after("cambiar el nombre", [true, false, false], |volume| {
            rename(volume, "\\A\\un nombre largo.txt", "\\A", "D", None)
        })?;
        self.dates_after("mover", [true, true, false], |volume| {
            rename(volume, "\\A\\D", "\\A\\B", "D", None)
        })?;
        self.dates_after("crear otro", [false, false, true], |volume| {
            let folder = find(volume, "\\C")?;
            let file = volume.create(&folder, "D", ARCHIVE);
            file.map(drop).map_err(&error)
        })?;
        self.dates_after("poner encima", [false, true, true], |volume| {
            rename(volume, "\\C\\D", "\\A\\B", "D", Some("\\A\\B\\D"))
        })?;
        self.dates_after("borrar", [false, true, false], |volume| {
            let file = find(volume, "\\A\\B\\D")?;
            volume.remove(&file).map_err(&error)
        })
    }
}

/// A file of more than 4 GB, which FAT32 does not admit, and which does not fit in 32 bits.
pub fn huge_file() -> Result<usize, Failure> {
    const DISK: u32 = 6 << 21;
    const SIZE: u64 = 5 << 30;
    const WRITTEN: u64 = (4 << 30) + (200 << 20);
    const PIECE: usize = 8 << 20;
    let error = failed("con un archivo de 5 GB");
    let (disk, events) = Disk::new(DISK, blank(DISK, Format::Ntfs));
    let mut image = Image::new();
    let mut store = || {
        for event in events.take() {
            if let Event::Write(sector, data) = event {
                disk::store(&mut image, sector, &data);
            }
        }
    };
    let mut volume = Volume::mount(disk).map_err(&error)?;
    let root = volume.root();
    let mut entry = volume.create(&root, "Enorme", ARCHIVE).map_err(&error)?;
    volume.set_size(&mut entry, SIZE).map_err(&error)?;
    // Each piece says which one it is; the rest is zeros, which take up nothing here.
    let mut piece = vec![0; PIECE];
    for offset in (0..WRITTEN).step_by(PIECE) {
        piece[..8].copy_from_slice(&(offset + 1).to_le_bytes());
        volume.write(&mut entry, offset, &piece).map_err(&error)?;
        store();
    }
    volume.finish().map_err(&error)?;
    store();

    let (disk, _) = Disk::new(DISK, image);
    let mut volume = Volume::mount(disk).map_err(&error)?;
    let entry = find(&mut volume, "\\Enorme")?;
    if entry.size != SIZE {
        return Err(format!("el archivo de 5 GB mide {}", entry.size));
    }
    for offset in (0..SIZE).step_by(PIECE) {
        let mut mark = [1; 8];
        let count = volume.read(&entry, offset, &mut mark).map_err(&error)?;
        let expected = if offset < WRITTEN { offset + 1 } else { 0 };
        if (count, u64::from_le_bytes(mark)) != (8, expected) {
            return Err(format!("el archivo de 5 GB tiene otra cosa en {offset}"));
        }
    }
    let problems = volume.check().map_err(&error)?;
    match problems.first() {
        Some(problem) => Err(format!("con un archivo de 5 GB: {problem}")),
        None => Ok(0),
    }
}

pub fn shapes(subject: Subject) -> Result<usize, Failure> {
    let mut shapes = Shapes::new(subject)?;
    let all = |shapes: &mut Shapes| -> Result<(), Failure> {
        shapes.many_pieces()?;
        shapes.many_names()?;
        if subject == Subject::Own(Format::Ntfs) {
            shapes.links()?;
        }
        shapes.full()
    };
    all(&mut shapes).map_err(|e| format!("{subject:?}: {e}"))?;
    Ok(shapes.cuts)
}

/// What there is in an image once mounted, if it is healthy.
fn contents(sectors: u32, image: &Image, when: &str) -> Result<(Contents, u32), Failure> {
    let (disk, _) = Disk::new(sectors, image.clone());
    let mut volume = Volume::mount(disk).map_err(failed(when))?;
    let problems = volume.check().map_err(failed(when))?;
    if !problems.is_empty() {
        return Err(format!("{when}: {}", problems.join("; ")));
    }
    let found = read_tree(&mut volume)?.into_iter();
    let found = found.filter_map(|(path, data)| Some((path, data?)));
    Ok((found.collect(), volume.geometry().0))
}

/// A volume that goes to a larger disk takes it up whole, and a cut halfway changes nothing.
pub fn larger_disk() -> Result<usize, Failure> {
    const LENGTH: usize = 446 + 12;
    let mut cuts = 0;
    for larger in [SECTORS + 200, SECTORS + 5000, SECTORS * 2, SECTORS * 20 + 7] {
        let mut shapes = Shapes::new(Subject::Own(Format::Ntfs))?;
        shapes.many_pieces()?;
        shapes.links()?;
        shapes.volume.finish().map_err(failed("al terminar"))?;
        shapes.store();
        let mut image = shapes.image;
        let before = contents(SECTORS, &image, "antes de crecer")?;
        let table = image.get_mut(&0).expect("tiene tabla");
        table[LENGTH..][..4].copy_from_slice(&(larger - 2048).to_le_bytes());
        let (disk, events) = Disk::new(larger, image.clone());
        drop(Volume::mount(disk).map_err(failed("al crecer"))?);
        let events = events.take();
        let every = events.len().div_ceil(20);
        for (i, event) in events.into_iter().enumerate() {
            if i % every == 0 {
                let after = contents(larger, &image, "a medio crecer")?;
                if after.0 != before.0 {
                    return Err("al crecer a medias cambia algo".into());
                }
                cuts += 1;
            }
            if let Event::Write(sector, data) = event {
                disk::store(&mut image, sector, &data);
            }
        }
        let after = contents(larger, &image, "tras crecer")?;
        if after.0 != before.0 || after.1 != (larger - 2048 - 1) / 8 {
            return Err(format!("no crece bien: {} de {larger}", after.1));
        }
    }
    Ok(cuts)
}

/// Windows leaves its log in the volumes that it uses. If it finished with it, everything is as it
/// left it and our journal, from before, does not count. If not, it is not touched.
pub fn used_by_another() -> Result<usize, Failure> {
    let mut shapes = Shapes::new(Subject::Own(Format::Ntfs))?;
    shapes.create("", "algo", b"contenido")?;
    shapes.volume.finish().map_err(failed("al terminar"))?;
    shapes.store();
    let before = contents(SECTORS, &shapes.image, "antes")?;
    // The log is the first thing that is all ones.
    let full = [0xFF; disk::SECTOR];
    let log = shapes.image.iter().filter(|(_, data)| **data == full);
    let log = log
        .map(|(&sector, _)| sector)
        .min()
        .expect("tiene registro");
    for (flags, is_closed) in [(2_u16, true), (0, false)] {
        let mut page = vec![0_u8; 4096];
        page[..4].copy_from_slice(b"RSTR");
        page[4..8].copy_from_slice(&[0x1E, 0, 9, 0]); // the fixups, and how many
        page[24] = 0x30;
        page[0x30..][..8].copy_from_slice(&77_u64.to_le_bytes());
        page[0x30 + 12..][..2].copy_from_slice(&0_u16.to_le_bytes());
        page[0x30 + 14..][..2].copy_from_slice(&flags.to_le_bytes());
        page[0x1E] = 5;
        for end in (510..4096).step_by(512) {
            page[end] = 5;
        }
        let mut image = shapes.image.clone();
        for (sector, data) in (log..).zip(page.as_chunks().0) {
            disk::store(&mut image, sector, data);
        }
        // If it were repeated, it would break the first record of the table of files.
        let mut boot = [0; 8];
        boot.copy_from_slice(&image[&2048][48..56]);
        let table = 2048 + u64::from_le_bytes(boot) as u32 * 8;
        for (sector, data) in (1..).zip(&crate::journal_of(&[table])) {
            disk::store(&mut image, sector, data);
        }
        let (disk, events) = Disk::new(SECTORS, image.clone());
        match (Volume::mount(disk), is_closed) {
            (Ok(volume), true) => {
                drop(volume);
                for event in events.take() {
                    if let Event::Write(sector, data) = event {
                        disk::store(&mut image, sector, &data);
                    }
                }
                if contents(SECTORS, &image, "usado por otro")? != before || image[&log] != full {
                    return Err("tras usarlo otro no queda igual".into());
                }
            }
            (Err(_), false) if events.take().is_empty() => {}
            (Ok(_), false) => return Err("se usa uno que otro no ha soltado".into()),
            (Err(error), _) => return Err(failed("usado por otro")(error)),
        }
    }
    Ok(0)
}

/// A security descriptor with an owner, a group and as many rules as it takes to be of its own size.
/// Each number has a different one.
pub fn descriptor(number: usize) -> Vec<u8> {
    const HEADER: usize = 20;
    let sid = |last: u32| {
        let mut sid = vec![1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0];
        sid.extend(last.to_le_bytes());
        sid
    };
    let count = 1 + number % 23;
    let mut rules = Vec::new();
    for i in 0..count {
        rules.extend([0, 3, 24, 0]);
        rules.extend(0x12_0089_u32.to_le_bytes());
        rules.extend(sid(1000 + (number * 32 + i) as u32));
    }
    let size = (8 + rules.len()) as u16;
    let mut data = vec![1, 0, 4, 0x80];
    let owner = HEADER + size as usize;
    for at in [owner, owner + 16, 0, HEADER] {
        data.extend((at as u32).to_le_bytes());
    }
    data.extend(
        [2, size, count as u16, 0]
            .iter()
            .flat_map(|n| n.to_le_bytes()),
    );
    data.extend(rules);
    data.extend(sid(544));
    data.extend(sid(545));
    data
}

/// So many security descriptors that their list takes several blocks, each with its copy.
pub fn many_descriptors() -> Result<usize, Failure> {
    const COUNT: usize = 2500;
    let mut shapes = Shapes::new(Subject::Own(Format::Ntfs))?;
    let error = failed("con muchos descriptores");
    let files: Vec<_> = (0..50)
        .map(|i| shapes.create("", &format!("archivo {i}"), b"algo"))
        .collect::<Result<_, _>>()?;
    for number in 0..COUNT {
        let entry = &files[number % files.len()];
        let given = shapes.volume.set_security(entry, &descriptor(number));
        given.map_err(&error)?;
        if number % 250 == 0 {
            shapes.volume.flush().map_err(&error)?;
            shapes.verify("con muchos descriptores")?;
        }
    }
    shapes.volume.finish().map_err(&error)?;
    shapes.verify("con muchos descriptores")?;
    // What it knows by heart is also in the disk.
    let (disk, _) = Disk::new(SECTORS, shapes.image.clone());
    let mut volume = Volume::mount(disk).map_err(&error)?;
    for (i, entry) in files.iter().enumerate() {
        let expected = descriptor(COUNT - files.len() + i);
        if volume.security(entry).map_err(&error)? != Some(expected) {
            return Err(format!("el archivo {i} no tiene el suyo"));
        }
    }
    Ok(shapes.cuts)
}

/// Leaves in a file a volume with a bit of everything, and next to it, what there should be.
pub fn save(path: &str) -> Result<(), Failure> {
    let mut shapes = Shapes::new(Subject::Own(Format::Ntfs))?;
    shapes.many_pieces()?;
    shapes.links()?;
    for i in 0..700 {
        let name = format!("archivo {i}{}", "ñ".repeat(i % 90));
        let data = vec![1 + i as u8 % 250; i * 37 % 9000];
        let folder = if i % 3 == 0 { "\\Enlaces" } else { "" };
        shapes.create(folder, &name, &data)?;
    }
    let mut hole = shapes.create("", "Con ceros", b"principio")?;
    let error = failed("al guardar la imagen");
    shapes.volume.set_size(&mut hole, 200_000).map_err(&error)?;
    let data = shapes
        .expected
        .get_mut("\\Con ceros")
        .expect("se acaba de crear");
    data.resize(200_000, 0);
    let root = shapes.volume.root();
    for (i, entry) in (0..).zip(shapes.volume.list(&root).map_err(&error)?) {
        let given = shapes.volume.set_security(&entry, &descriptor(i * 3));
        given.map_err(&error)?;
    }
    shapes.healthy("al guardar la imagen")?;
    shapes.volume.finish().map_err(&error)?;
    shapes.store();
    shapes.write_image(path)
}

/// Leaves in a folder the volumes of some sticks that have been formatted and used here, for `fsck` to
/// look at them.
pub fn save_sticks(folder: &str) -> Result<(), Failure> {
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    for (name, subject) in [
        ("fat32", Subject::TheirFat),
        ("exfat", Subject::ExFat),
        ("ntfs", Subject::TheirNtfs(false)),
    ] {
        save_stick(subject, &format!("{folder}/{name}.img"))?;
    }
    Ok(())
}

fn save_stick(subject: Subject, path: &str) -> Result<(), Failure> {
    let mut shapes = Shapes::new(subject)?;
    shapes.many_pieces()?;
    let root = shapes.volume.root();
    let error = failed("al guardar la imagen");
    let made = shapes.volume.create(&root, "Carpeta", DIRECTORY);
    made.map_err(&error)?;
    for i in 0..700 {
        let name = format!("archivo {i}{}", "ñ".repeat(i % 90));
        let data = vec![1 + i as u8 % 250; i * 37 % 9000];
        let folder = if i % 3 == 0 { "\\Carpeta" } else { "" };
        shapes.create(folder, &name, &data)?;
    }
    for i in (0..700).step_by(7) {
        let folder = if i % 3 == 0 { "\\Carpeta" } else { "" };
        shapes.remove(&format!("{folder}\\archivo {i}{}", "ñ".repeat(i % 90)))?;
    }
    let mut hole = shapes.create("", "Con ceros", b"principio")?;
    shapes.volume.set_size(&mut hole, 200_000).map_err(&error)?;
    let data = shapes.expected.get_mut("\\Con ceros");
    data.expect("se acaba de crear").resize(200_000, 0);
    shapes.healthy("al guardar la imagen")?;
    shapes.volume.finish().map_err(&error)?;
    shapes.store();
    // Only the volume: those programs do not know about tables.
    let volume = shapes.image.iter().filter(|(sector, _)| **sector >= START);
    shapes.image = volume
        .map(|(sector, data)| (sector - START, *data))
        .collect();
    shapes.write_image(path)?;
    let file = std::fs::OpenOptions::new().write(true).open(path);
    let length = (SECTORS - START) as u64 * disk::SECTOR as u64;
    let cut = file.and_then(|file| file.set_len(length));
    cut.map_err(|e| e.to_string())
}

impl Shapes {
    fn write_image(&self, path: &str) -> Result<(), Failure> {
        let file = || -> std::io::Result<()> {
            let mut file = File::create(path)?;
            file.set_len(SECTORS as u64 * disk::SECTOR as u64)?;
            for (sector, data) in &self.image {
                file.seek(SeekFrom::Start(*sector as u64 * disk::SECTOR as u64))?;
                file.write_all(data)?;
            }
            let mut list = File::create(format!("{path}.txt"))?;
            write_list(&mut list, &self.expected)
        };
        file().map_err(|e| e.to_string())
    }
}

fn write_list(to: &mut dyn Write, files: &Contents) -> std::io::Result<()> {
    for (path, data) in files {
        let sum = data.iter().fold(0xCBF2_9CE4_8422_2325_u64, |hash, &byte| {
            (hash ^ byte as u64).wrapping_mul(0x0000_0100_0000_01B3)
        });
        writeln!(to, "{sum:016x} {} {path}", data.len())?;
    }
    Ok(())
}

/// Checks the volume of an image and lists what is in it. The image stays as it is, unless `rewrite`
/// is where to leave it once some things have changed.
pub fn read(path: &str, rewrite: Option<&str>) -> Result<(), Failure> {
    let mut data = Vec::new();
    let read = File::open(path).and_then(|mut file| file.read_to_end(&mut data));
    read.map_err(|e| e.to_string())?;
    let mut image = Image::new();
    for (sector, data) in (0..).zip(data.as_chunks().0) {
        disk::store(&mut image, sector, data);
    }
    let sectors = (data.len() / disk::SECTOR) as u32;
    let (disk, events) = Disk::new(sectors, image.clone());
    let mut volume = Volume::open(disk).map_err(failed("al abrir"))?;
    let problems = volume.check().map_err(failed("al comprobar"))?;
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    if let Some(rewrite) = rewrite {
        let error = failed("al cambiarlo");
        let root = volume.root();
        for i in 0..200 {
            let name = format!("de vuelta {i}");
            let mut entry = volume.create(&root, &name, ARCHIVE).map_err(&error)?;
            volume
                .write(&mut entry, 0, &vec![7; i * 100])
                .map_err(&error)?;
        }
        for entry in volume.list(&root).map_err(&error)? {
            if !entry.is_directory() && entry.name.contains('5') {
                volume.remove(&entry).map_err(&error)?;
            }
        }
        let problems = volume.check().map_err(&error)?;
        if !problems.is_empty() {
            return Err(format!("cambiado: {}", problems.join("\n")));
        }
        volume.finish().map_err(&error)?;
        for event in events.take() {
            if let Event::Write(sector, data) = event {
                disk::store(&mut image, sector, &data);
            }
        }
        let mut data = vec![0; sectors as usize * disk::SECTOR];
        for (sector, part) in &image {
            data[*sector as usize * disk::SECTOR..][..disk::SECTOR].copy_from_slice(part);
        }
        std::fs::write(rewrite, data).map_err(|e| e.to_string())?;
    }
    let tree = read_tree(&mut volume)?;
    let files = tree
        .into_iter()
        .filter_map(|(path, data)| Some((path, data?)));
    write_list(&mut std::io::stdout().lock(), &files.collect()).map_err(|e| e.to_string())
}
