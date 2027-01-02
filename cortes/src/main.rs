//! Simulated power cuts. Uses the kernel's file system on an in-memory disk, performs random
//! operations and, at thousands of points, cuts: any part of what the disk had not yet secured is
//! lost. Then it mounts it and checks that it is healthy and that the files are those that existed
//! at some moment, never a mixture.

extern crate alloc;

mod damage;
mod disk;
mod formatted;
mod installed;
mod shapes;
mod subject;

// As it is called in the kernel.
pub(crate) use std::println;

/// The same as it sees in the kernel.
mod time {
    pub use comun::date::{Date, UNITS_PER_SECOND};
    use std::cell::Cell;

    thread_local!(static SECONDS: Cell<i64> = const { Cell::new(13_400_000_000) });

    pub fn now() -> i64 {
        SECONDS.set(SECONDS.get() + 2);
        SECONDS.get() * UNITS_PER_SECOND
    }
}

/// There is a single thread: nothing to wait for.
mod scheduler {
    pub fn block_while(_key: usize, _is_waiting: impl Fn() -> bool) {
        unreachable!("no hay lecturas aparte");
    }

    pub fn wake(_key: usize) {}
}

/// Those of the kernel.
#[path = "../../kernel/src/fs"]
mod fs {
    pub(crate) use crate::disk;
    #[path = "bounds.rs"]
    pub mod bounds;
    #[path = "exfat/mod.rs"]
    #[allow(dead_code)]
    pub mod exfat;
    #[path = "fat.rs"]
    #[allow(dead_code)]
    pub mod fat;
    #[path = "flight.rs"]
    #[allow(dead_code)]
    pub mod flight;
    #[path = "journal.rs"]
    #[allow(dead_code)]
    mod journal;
    #[path = "ntfs/mod.rs"]
    #[allow(dead_code)]
    pub mod ntfs;
    #[path = "partitions.rs"]
    #[allow(dead_code)]
    pub mod partitions;
    #[path = "reformat.rs"]
    pub mod reformat;
    #[path = "unix.rs"]
    #[allow(dead_code)]
    pub mod unix;
    #[path = "volume.rs"]
    #[allow(dead_code)]
    pub mod volume;
}

use comun::nt::Status;
use disk::{Disk, Event, Image};
use fs::fat::{ARCHIVE, DIRECTORY, Entry};
use fs::volume::{Format, Volume, permission};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process::ExitCode;
use std::rc::Rc;
use std::thread;
use subject::{Subject, is_possible, remains};

const STEPS: usize = 400;
const WORKERS: u64 = 4;
const SEEDS_PER_WORKER: u64 = 40;
const SMALL_DISK: u32 = 40 << 11;
const LARGE_DISK: u32 = 130 << 11;

type Failure = String;

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % limit as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
}

/// What should be on the disk: each path with the number of the file, which does not change when it
/// is moved, and its contents. Folders have no contents.
type Tree = BTreeMap<String, (u64, Option<Rc<Vec<u8>>>)>;

struct Simulation {
    subject: Subject,
    volume: Volume,
    events: Rc<RefCell<Vec<Event>>>,
    sectors: u32,
    random: Random,
    /// What surely survives a cut, and what may.
    durable: Image,
    uncertain: Vec<(u32, Box<[u8; disk::SECTOR]>)>,
    /// How everything was after each operation, since the last time it was saved.
    history: Vec<Tree>,
    next_id: u64,
    cuts: usize,
    /// Every how many points a cut is made.
    spacing: usize,
}

/// A blank disk that may be formatted.
fn blank(sectors: u32, format: Format) -> Image {
    Image::from([(0, permission(sectors, format))])
}

fn failed(what: &str) -> impl Fn(Status) -> Failure {
    move |status| format!("{what}: error {:#x}", status.0)
}

fn find(volume: &mut Volume, path: &str) -> Result<Entry, Failure> {
    path.split('\\')
        .filter(|part| !part.is_empty())
        .try_fold(volume.root(), |folder, name| {
            let entry = volume.find(&folder, name).map_err(failed(path))?;
            entry.ok_or_else(|| format!("falta {path}"))
        })
}

/// All the paths of the volume, with the contents of the files.
fn read_tree(volume: &mut Volume) -> Result<BTreeMap<String, Option<Vec<u8>>>, Failure> {
    let mut tree = BTreeMap::new();
    let mut folders = vec![(String::new(), volume.root())];
    while let Some((path, folder)) = folders.pop() {
        for entry in volume.list(&folder).map_err(failed("al leer"))? {
            let path = format!("{path}\\{}", entry.name);
            if entry.is_directory() {
                if !matches!(entry.name.as_str(), "." | "..") {
                    tree.insert(path.clone(), None);
                    folders.push((path, entry));
                }
                continue;
            }
            let mut data = vec![0; entry.size as usize];
            let read = volume
                .read(&entry, 0, &mut data)
                .map_err(failed("al leer"))?;
            if read != data.len() {
                return Err(format!("{path}: la carpeta dice otro tamaño"));
            }
            tree.insert(path, Some(data));
        }
    }
    Ok(tree)
}

/// Is `found` what there was at that moment? The contents are changed in place, so each byte can
/// also be one of those written later.
fn agrees(found: &BTreeMap<String, Option<Vec<u8>>>, at: &Tree, later: &[Tree]) -> bool {
    if !found.keys().eq(at.keys()) {
        return false;
    }
    found.values().zip(at.values()).all(|(found, (id, data))| {
        let (Some(found), Some(data)) = (found, data) else {
            return found.is_none() && data.is_none();
        };
        if found.len() != data.len() {
            return false;
        }
        if found == &**data {
            return true;
        }
        let versions: Vec<&Rc<Vec<u8>>> = later
            .iter()
            .flat_map(|tree| tree.values())
            .filter(|(other, _)| other == id)
            .filter_map(|(_, data)| data.as_ref())
            .chain([data])
            .collect();
        found
            .iter()
            .enumerate()
            .all(|(i, byte)| versions.iter().any(|v| v.get(i) == Some(byte)))
    })
}

impl Simulation {
    fn new(sectors: u32, subject: Subject, seed: u64, spacing: usize) -> Result<Self, Failure> {
        let (volume, events, durable) = subject.make(sectors)?;
        let mut simulation = Self {
            subject,
            volume,
            events,
            sectors,
            random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            durable,
            uncertain: Vec::new(),
            history: vec![Tree::new()],
            next_id: 0,
            cuts: 0,
            spacing: usize::MAX,
        };
        // Formatting is not cut: until it finishes, the disk counts as empty.
        simulation.settle(true)?;
        simulation.spacing = spacing;
        Ok(simulation)
    }

    /// Goes over what the last operation has done on the disk and cuts at some points. `saved`
    /// tells whether, on returning, it promised to have saved everything.
    fn settle(&mut self, saved: bool) -> Result<(), Failure> {
        let events = self.events.take();
        for event in events {
            // In the middle of a record there is no cut if its two sectors go together.
            let is_half = self.subject == Subject::TheirNtfs(false)
                && matches!(event, Event::Write(sector, _) if sector % 2 == 0);
            match event {
                Event::Write(sector, data) => self.uncertain.push((sector, data)),
                Event::Flush => {
                    // The worst moment: everything is requested and nothing is secured.
                    if self.spacing != usize::MAX && self.random.one_in(self.spacing.div_ceil(8)) {
                        self.cut()?;
                    }
                    for (sector, data) in self.uncertain.drain(..) {
                        disk::store(&mut self.durable, sector, &data);
                    }
                }
            }
            if !is_half && self.spacing != usize::MAX && self.random.one_in(self.spacing) {
                self.cut()?;
            }
        }
        if saved {
            let last = self.history.pop();
            self.history = last.into_iter().collect();
            if self.spacing != usize::MAX {
                self.cut()?;
            }
        }
        Ok(())
    }

    /// What is left on the disk if it is cut now.
    fn remains(
        subject: Subject,
        random: &mut Random,
        durable: &Image,
        uncertain: &[(u32, Box<[u8; disk::SECTOR]>)],
    ) -> Image {
        let mut image = durable.clone();
        let kind = random.below(4);
        let end = random.below(uncertain.len() + 1);
        // Nearly all the disks write whole the two sectors of a record.
        let in_pairs = subject == Subject::TheirNtfs(false);
        let (mut last, mut number) = (None, 0);
        for (i, (sector, data)) in uncertain.iter().enumerate() {
            if in_pairs && last.is_some_and(|last| last % 2 == 0 && last + 1 == *sector) {
                if number != 0 {
                    disk::store(&mut image, *sector, data);
                }
                last = None;
                continue;
            }
            last = Some(*sector);
            let survives = match kind {
                0 => i < end,          // in order
                1 => i >= end,         // exactly the opposite
                2 => random.one_in(2), // cualquiera
                _ => i != end,         // todos menos uno
            };
            number = survives as u32;
            if survives {
                disk::store(&mut image, *sector, data);
            }
        }
        image
    }

    fn cut(&mut self) -> Result<(), Failure> {
        self.cuts += 1;
        let mut image = Self::remains(
            self.subject,
            &mut self.random,
            &self.durable,
            &self.uncertain,
        );
        // Sometimes it is cut again while recovering.
        for _ in 0..self.random.below(3) {
            let (disk, events) = Disk::new(self.sectors, image.clone());
            match self.subject.mount(disk) {
                Err(Status::FILE_CORRUPT) if self.subject == Subject::TheirNtfs(true) => {}
                result => _ = result.map_err(failed("al montar"))?,
            }
            let mut uncertain = Vec::new();
            let events = events.take();
            let end = self.random.below(events.len() + 1);
            for event in events.into_iter().take(end) {
                match event {
                    Event::Write(sector, data) => uncertain.push((sector, data)),
                    Event::Flush => {
                        for (sector, data) in uncertain.drain(..) {
                            disk::store(&mut image, sector, &data);
                        }
                    }
                }
            }
            image = Self::remains(self.subject, &mut self.random, &image, &uncertain);
        }
        let (disk, _) = Disk::new(self.sectors, image);
        let mut volume = match self.subject.mount(disk) {
            // The root itself may be half written, and then only Windows can repair it.
            Err(Status::FILE_CORRUPT) if self.subject == Subject::TheirNtfs(true) => return Ok(()),
            result => result.map_err(failed("al montar"))?,
        };
        if let Some(left) = remains(&mut volume, true)? {
            if left.broken > 0 && self.subject == Subject::TheirNtfs(false) {
                return Err(format!("tras el corte, {} sin poder leer", left.broken));
            }
            if !left.problems.is_empty() {
                return Err(format!("disco dañado: {}", left.problems.join("; ")));
            }
            let result = is_possible(&left.files, &self.history, left.broken);
            return result.map_err(|error| format!("tras el corte, {error}"));
        }
        let problems = volume.check().map_err(failed("al comprobar"))?;
        let problems = self.subject.serious(problems);
        if !problems.is_empty() {
            return Err(format!("disco dañado: {}", problems.join("; ")));
        }
        let found = read_tree(&mut volume)?;
        if !self.subject.has_journal() {
            let result = is_possible(&found, &self.history, 0);
            return result.map_err(|error| format!("tras el corte, {error}"));
        }
        let mut moments = (0..self.history.len()).rev();
        if moments.any(|i| agrees(&found, &self.history[i], &self.history[i..])) {
            return Ok(());
        }
        let names = |keys: Vec<&String>| keys.into_iter().cloned().collect::<Vec<_>>().join(", ");
        Err(format!(
            "tras el corte hay algo que no hubo nunca.\n  Hay: {}\n  Había: {}",
            names(found.keys().collect()),
            names(self.history[0].keys().collect()),
        ))
    }

    fn tree(&self) -> &Tree {
        self.history.last().expect("siempre hay uno")
    }

    /// Changes what there should be, as one more moment.
    fn expect(&mut self, change: impl FnOnce(&mut Tree)) {
        let mut tree = self.tree().clone();
        change(&mut tree);
        self.history.push(tree);
    }

    fn pick(&mut self, wanted: impl Fn(&str, bool) -> bool) -> Option<String> {
        let tree = self.history.last().expect("siempre hay uno");
        let paths: Vec<&String> = tree
            .iter()
            .filter(|(path, (_, data))| wanted(path, data.is_none()))
            .map(|(path, _)| path)
            .collect();
        (!paths.is_empty()).then(|| paths[self.random.below(paths.len())].clone())
    }

    /// Any folder and a name, which may already exist.
    fn pick_place(&mut self) -> (String, String) {
        let folder = if self.random.one_in(3) {
            None
        } else {
            self.pick(|_, folder| folder)
        };
        let number = self.random.below(12);
        let name = match self.random.below(3) {
            0 => format!("A{number}.BIN"),
            1 => format!("nombre largo de verdad, el {number}.txt"),
            _ => format!("{}{number}", "x".repeat(90)),
        };
        (folder.unwrap_or_default(), name)
    }

    fn write(&mut self, path: &str, at: usize, length: usize) -> Result<(), Failure> {
        let data: Vec<u8> = (0..length)
            .map(|_| 1 + self.random.below(255) as u8)
            .collect();
        let mut entry = find(&mut self.volume, path)?;
        self.volume
            .write(&mut entry, at as u64, &data)
            .map_err(failed("al escribir"))?;
        self.expect(|tree| {
            let content = tree.get_mut(path).and_then(|(_, data)| data.as_mut());
            let content = Rc::make_mut(content.expect("es un archivo"));
            content.resize(content.len().max(at + length), 0);
            content[at..at + length].copy_from_slice(&data);
        });
        Ok(())
    }

    /// Gives a security descriptor to anything. There are few, so some files share theirs.
    fn secure(&mut self) -> Result<(), Failure> {
        if !self.volume.has_security() {
            return Ok(());
        }
        let Some(path) = self.pick(|_, _| true) else {
            return Ok(());
        };
        let entry = find(&mut self.volume, &path)?;
        let descriptor = shapes::descriptor(self.random.below(60));
        let error = failed("al cambiar la seguridad");
        self.volume
            .set_security(&entry, &descriptor)
            .map_err(&error)?;
        match self.volume.security(&entry).map_err(&error)? {
            Some(found) if found == descriptor => Ok(()),
            _ => Err(format!("{path}: no tiene la seguridad que se le ha dado")),
        }
    }

    fn step(&mut self) -> Result<(), Failure> {
        let mut saved = false;
        if self.random.one_in(5) {
            self.secure()?;
            self.settle(false)?;
        }
        let is_file = |_: &str, folder: bool| !folder;
        match self.random.below(20) {
            0..5 => {
                let (folder, name) = self.pick_place();
                let path = format!("{folder}\\{name}");
                if self.tree().contains_key(&path) {
                    return Ok(());
                }
                let make_folder = self.random.one_in(4);
                let kind = if make_folder { DIRECTORY } else { ARCHIVE };
                let parent = find(&mut self.volume, &folder)?;
                let descriptor = shapes::descriptor(self.random.below(60));
                let descriptor = self.random.one_in(2).then_some(&descriptor[..]);
                self.volume
                    .create_with(&parent, &name, kind, descriptor)
                    .map_err(failed("al crear"))?;
                self.next_id += 1;
                let id = self.next_id;
                let data = (!make_folder).then(Rc::default);
                self.expect(|tree| {
                    tree.insert(path, (id, data));
                });
            }
            5..10 => {
                if let Some(path) = self.pick(is_file) {
                    let (at, length) = (self.random.below(6000), 1 + self.random.below(5000));
                    self.write(&path, at, length)?;
                }
            }
            10..12 => {
                if let Some(path) = self.pick(is_file) {
                    let size = if self.random.one_in(3) {
                        0
                    } else {
                        self.random.below(9000)
                    };
                    let mut entry = find(&mut self.volume, &path)?;
                    self.volume
                        .set_size(&mut entry, size as u64)
                        .map_err(failed("al cambiar el tamaño"))?;
                    self.expect(|tree| {
                        let content = tree.get_mut(&path).and_then(|(_, data)| data.as_mut());
                        Rc::make_mut(content.expect("es un archivo")).resize(size, 0);
                    });
                }
            }
            12..15 => self.rename()?,
            15..17 => {
                let tree = self.tree().clone();
                let empty = |path: &str, folder: bool| {
                    let inside = format!("{path}\\");
                    !folder || !tree.keys().any(|other| other.starts_with(&inside))
                };
                if let Some(path) = self.pick(empty) {
                    let entry = find(&mut self.volume, &path)?;
                    self.volume.remove(&entry).map_err(failed("al borrar"))?;
                    self.expect(|tree| {
                        tree.remove(&path);
                    });
                }
            }
            17 => {
                self.volume.flush().map_err(failed("al guardar"))?;
                saved = true;
            }
            _ => {
                self.volume.tick().map_err(failed("al guardar"))?;
                saved = true;
            }
        }
        self.settle(saved)?;
        self.read_part()
    }

    /// Reads a piece of a file: what the volume remembers about it has to remain valid.
    fn read_part(&mut self) -> Result<(), Failure> {
        let Some(path) = self.pick(|_, folder| !folder) else {
            return Ok(());
        };
        let (at, length) = (self.random.below(9000), 1 + self.random.below(5000));
        let entry = find(&mut self.volume, &path)?;
        let mut data = vec![0; length];
        let read = self
            .volume
            .read(&entry, at as u64, &mut data)
            .map_err(failed("al leer un trozo"))?;
        let content = self.tree()[&path].1.as_ref().expect("es un archivo");
        let expected = content.get(at..).unwrap_or_default();
        if data[..read] != expected[..expected.len().min(length)] {
            return Err(format!("{path}: mal leídos {length} bytes desde el {at}"));
        }
        Ok(())
    }

    fn rename(&mut self) -> Result<(), Failure> {
        let Some(from) = self.pick(|_, _| true) else {
            return Ok(());
        };
        let (mut folder, mut name) = self.pick_place();
        let is_folder = self.tree()[&from].1.is_none();
        // The most important thing is putting one file on top of another: that is how many programs
        // save.
        if !is_folder
            && self.random.one_in(2)
            && let Some(target) = self.pick(|_, folder| !folder)
        {
            let (a, b) = target.rsplit_once('\\').expect("empieza por la barra");
            (folder, name) = (a.into(), b.into());
        }
        let to = format!("{folder}\\{name}");
        let inside = format!("{from}\\");
        let target = self.tree().get(&to).map(|(_, data)| data.is_none());
        if to == from || to.starts_with(&inside) || target.is_some_and(|dir| dir || is_folder) {
            return Ok(());
        }
        let entry = find(&mut self.volume, &from)?;
        let parent = find(&mut self.volume, &folder)?;
        let replaced = match target {
            Some(_) => Some(find(&mut self.volume, &to)?),
            None => None,
        };
        self.volume
            .rename(&entry, &parent, &name, replaced.as_ref())
            .map_err(failed("al cambiar el nombre"))?;
        self.expect(|tree| {
            let moved: Vec<String> = tree
                .keys()
                .filter(|path| **path == from || path.starts_with(&inside))
                .cloned()
                .collect();
            for old in moved {
                let value = tree.remove(&old).expect("se acaba de ver");
                tree.insert(format!("{to}{}", &old[from.len()..]), value);
            }
        });
        Ok(())
    }
}

/// One of those that have failed, alone.
fn one_seed(half: bool, seed: u64) -> Result<(), Failure> {
    random_operations(Subject::TheirNtfs(half), seed).map(|_| ())
}

/// Random operations on small files.
fn random_operations(subject: Subject, seed: u64) -> Result<usize, Failure> {
    let mut simulation = Simulation::new(SMALL_DISK, subject, seed, 24)?;
    for step in 0..STEPS {
        let result = simulation.step();
        result.map_err(|e| format!("{subject:?}, semilla {seed}, paso {step}: {e}"))?;
    }
    // What there is without cuts also has to be what is expected.
    let found = read_tree(&mut simulation.volume)?;
    if !agrees(&found, simulation.tree(), &[]) {
        return Err(format!(
            "{subject:?}, semilla {seed}: sin cortes tampoco sale lo esperado"
        ));
    }
    Ok(simulation.cuts)
}

/// A file so large that its changes do not fit in the journal at once. Along the way it may end up
/// shorter, but the disk has to remain healthy.
fn large_file(subject: Subject) -> Result<usize, Failure> {
    const SIZE: u64 = 100 << 20;
    let sectors = LARGE_DISK;
    let (mut volume, events, mut image) = subject.make(sectors)?;
    let mut cuts = 0;
    let mut check = |saved: &mut Image, names: &[&str]| -> Result<(), Failure> {
        for event in events.take() {
            match event {
                Event::Write(sector, data) => disk::store(saved, sector, &data),
                Event::Flush => {
                    cuts += 1;
                    let mut volume = subject
                        .mount(Disk::new(sectors, saved.clone()).0)
                        .map_err(failed("al montar"))?;
                    if let Some(left) = remains(&mut volume, false)? {
                        let is_there = |name: &str| {
                            left.files
                                .keys()
                                .any(|path| path.ends_with(&format!("\\{name}")))
                        };
                        if !left.problems.is_empty() {
                            return Err(format!("archivo grande: {}", left.problems.join("; ")));
                        }
                        if left.broken == 0 && !names.iter().all(|name| is_there(name)) {
                            return Err("archivo grande: se ha perdido".into());
                        }
                        continue;
                    }
                    let problems = volume.check().map_err(failed("al comprobar"))?;
                    let problems = subject.serious(problems);
                    let entries = volume.list(&volume.root()).map_err(failed("al leer"))?;
                    // When it is replaced, whatever is still to be freed stays in use.
                    let lost = |p: &String| names.is_empty() || !p.ends_with("no son de nadie");
                    if problems.iter().any(lost) {
                        return Err(format!("archivo grande: {}", problems.join("; ")));
                    }
                    if !names.iter().all(|n| entries.iter().any(|e| e.name == *n)) {
                        return Err("archivo grande: se ha perdido".into());
                    }
                }
            }
        }
        Ok(())
    };
    let root = volume.root();
    for event in events.take() {
        if let Event::Write(sector, data) = event {
            disk::store(&mut image, sector, &data);
        }
    }
    let error = failed("archivo grande");
    let mut large = volume.create(&root, "GRANDE", ARCHIVE).map_err(&error)?;
    volume.flush().map_err(&error)?;
    check(&mut image, &[])?;
    volume.set_size(&mut large, SIZE).map_err(&error)?;
    volume.flush().map_err(&error)?;
    check(&mut image, &[])?;
    volume.set_size(&mut large, 1000).map_err(&error)?;
    volume.flush().map_err(&error)?;
    check(&mut image, &[])?;
    // Replace it with another one.
    volume.set_size(&mut large, SIZE).map_err(&error)?;
    let mut new = volume.create(&root, "NUEVO", ARCHIVE).map_err(&error)?;
    volume.write(&mut new, 0, b"nuevo").map_err(&error)?;
    volume.flush().map_err(&error)?;
    check(&mut image, &[])?;
    let renamed = volume
        .rename(&new, &root, "GRANDE", Some(&large))
        .map_err(&error)?;
    volume.flush().map_err(&error)?;
    check(&mut image, &["GRANDE"])?;
    // And delete it.
    let mut large = renamed;
    volume.set_size(&mut large, SIZE).map_err(&error)?;
    volume.remove(&large).map_err(&error)?;
    volume.finish().map_err(&error)?;
    check(&mut image, &[])?;
    let problems = volume.check().map_err(&error)?;
    if !problems.is_empty() {
        return Err(format!("archivo grande, al final: {}", problems.join("; ")));
    }
    Ok(cuts)
}

/// The journal of a disk that names sectors which are not of its volume, with a right checksum.
fn journal_of(sectors: &[u32]) -> Vec<[u8; disk::SECTOR]> {
    let mut data = vec![0; (2 + sectors.len()) * disk::SECTOR];
    data[..8].copy_from_slice(b"MIOSDIAR");
    data[8] = 1;
    data[16..20].copy_from_slice(&(sectors.len() as u32).to_le_bytes());
    for (i, sector) in sectors.iter().enumerate() {
        data[disk::SECTOR + i * 4..][..4].copy_from_slice(&sector.to_le_bytes());
        data[(2 + i) * disk::SECTOR..][..disk::SECTOR].fill(0xAB);
    }
    let words = data.as_chunks().0.iter();
    let sum = words.fold(0xCBF2_9CE4_8422_2325, |hash, &word| {
        let mixed = (hash ^ u64::from_le_bytes(word)).wrapping_mul(0x0000_0100_0000_01B3);
        mixed ^ mixed >> 32
    });
    data[24..32].copy_from_slice(&sum.to_le_bytes());
    data.as_chunks().0.to_vec()
}

/// Nothing is written on a disk that is not known to be ours.
fn other_disks() -> Result<usize, Failure> {
    /// Where the volume starts, and an entry of the table.
    const START: u32 = 2048;
    const TABLE: usize = 446;
    /// The rest of the disk, that of someone else.
    const LENGTH: u32 = SMALL_DISK - START;
    let sectors = SMALL_DISK + 4096;
    let entry = |image: &mut Image, at: usize, kind: u8, start: u32, length: u32| {
        let place = &mut image.get_mut(&0).expect("tiene tabla")[TABLE + at * 16..][..16];
        place[4] = kind;
        place[8..12].copy_from_slice(&start.to_le_bytes());
        place[12..].copy_from_slice(&length.to_le_bytes());
    };
    // One of ours, with room behind for the partition of someone else.
    let (disk, events) = Disk::new(SMALL_DISK, blank(SMALL_DISK, Format::Fat32));
    let mut volume = Volume::mount(disk).map_err(failed("al dar formato"))?;
    volume.finish().map_err(failed("al dar formato"))?;
    let mut ours = Image::new();
    for event in events.take() {
        if let Event::Write(sector, data) = event {
            disk::store(&mut ours, sector, &data);
        }
    }
    let with = |change: &dyn Fn(&mut Image)| {
        let mut image = ours.clone();
        change(&mut image);
        image
    };
    let data = [0x5A; disk::SECTOR];
    let mut large = permission(sectors + 1, Format::Fat32);
    let others = [
        ("vacío", Image::new()),
        (
            "con el principio vacío",
            Image::from([(1, data), (5000, data)]),
        ),
        ("con el permiso de otro", Image::from([(0, large)])),
        ("con algo tras el permiso", {
            large = permission(sectors, Format::Fat32);
            large[511] = 1;
            Image::from([(0, large)])
        }),
        (
            "FAT32 de otro sistema",
            with(&|image| {
                let boot = image.get_mut(&START).expect("tiene volumen");
                boot[3..11].copy_from_slice(b"MSDOS5.0");
            }),
        ),
        ("sin tabla", {
            let mut boot = ours[&START];
            boot[3..11].copy_from_slice(b"MSDOS5.0");
            Image::from([(0, boot)])
        }),
        ("GPT", with(&|image| entry(image, 0, 0xEE, 1, sectors - 1))),
        (
            "GPT con otra tabla",
            with(&|image| entry(image, 1, 0xEE, 1, START - 1)),
        ),
        (
            "con algo en el hueco",
            with(&|image| {
                image.insert(1, data);
            }),
        ),
        (
            "con una partición en el hueco",
            with(&|image| entry(image, 1, 0x83, 100, 100)),
        ),
        (
            "con una partición encima",
            with(&|image| entry(image, 1, 0x83, START + LENGTH - 1, 100)),
        ),
        (
            "con un volumen mayor que su partición",
            with(&|image| entry(image, 0, 0x0C, START, LENGTH - 1)),
        ),
    ];
    let count = others.len();
    for (name, image) in others {
        let (disk, events) = Disk::new(sectors, image.clone());
        let result = Volume::mount(disk);
        if result.is_ok() || !events.take().is_empty() {
            return Err(format!("disco {name}: se ha usado"));
        }
        // Plugged in, it may be used, but not formatted.
        let (disk, events) = Disk::new(sectors, image);
        _ = Volume::open(disk);
        if !events.take().is_empty() {
            return Err(format!("disco {name}, enchufado: se ha escrito en él"));
        }
    }
    // What the journal names is only repeated if all of it is in the volume.
    for outside in [0, 1, START, START + LENGTH, sectors - 1] {
        let mut image = ours.clone();
        let journal = journal_of(&[START + 40, outside]);
        for (sector, data) in (1..).zip(&journal) {
            disk::store(&mut image, sector, data);
        }
        let (disk, events) = Disk::new(sectors, image);
        Volume::mount(disk).map_err(failed("con un diario ajeno"))?;
        if !events.take().is_empty() {
            return Err(format!(
                "se repite un diario que nombra el sector {outside}"
            ));
        }
    }
    // And with one that is right, it is: otherwise, the above would prove nothing.
    let mut image = ours.clone();
    for (sector, data) in (1..).zip(&journal_of(&[START + LENGTH - 1])) {
        disk::store(&mut image, sector, data);
    }
    let (disk, events) = Disk::new(sectors, image);
    Volume::mount(disk).map_err(failed("con un diario"))?;
    if events.take().is_empty() {
        return Err("no se repite un diario que vale".into());
    }
    println!("{count} discos ajenos, sin tocar");
    Ok(0)
}

fn main() -> ExitCode {
    // `--save FILE` leaves an NTFS image for another system to read, and `--read FILE [NEW]` reads that
    // of another one, and leaves in `NEW` what is left after some changes.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        [] => return simulate(false),
        ["--plugged"] => return simulate(true),
        ["--seed", half, seed] => one_seed(half == "half", seed.parse().unwrap_or(1)),
        ["--save-sticks", folder] => shapes::save_sticks(folder),
        ["--save", path] => shapes::save(path),
        ["--read", path] => shapes::read(path, None),
        ["--read", path, new] => shapes::read(path, Some(new)),
        _ => Err("solo se admite --plugged, --save-sticks CARPETA, --seed half|whole N, --save ARCHIVO y --read ARCHIVO [NUEVO]".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// With `plugged`, only the volumes without a journal.
fn simulate(only_plugged: bool) -> ExitCode {
    let wanted = |subject: Subject| !only_plugged || !subject.has_journal();
    let mut workers: Vec<thread::JoinHandle<Result<usize, Failure>>> = Vec::new();
    let all = [
        Subject::Own(Format::Ntfs),
        Subject::Own(Format::Fat32),
        Subject::ExFat,
        Subject::TheirNtfs(false),
        Subject::TheirNtfs(true),
    ];
    for subject in all.into_iter().filter(|subject| wanted(*subject)) {
        workers.extend((0..WORKERS).map(|worker| {
            thread::spawn(move || {
                (0..SEEDS_PER_WORKER)
                    .map(|i| random_operations(subject, 1 + worker + i * WORKERS))
                    .sum()
            })
        }));
        workers.push(thread::spawn(move || large_file(subject)));
        workers.push(thread::spawn(move || shapes::shapes(subject)));
        workers.push(thread::spawn(move || shapes::folder_dates(subject)));
        if !subject.has_journal() {
            workers.push(thread::spawn(move || damage::damaged(subject)));
            let random = |worker| thread::spawn(move || damage::random_damage(subject, worker));
            workers.extend((0..WORKERS).map(random));
        }
    }
    workers.push(thread::spawn(damage::closed_log));
    workers.push(thread::spawn(formatted::targets));
    if !only_plugged {
        workers.extend((0..WORKERS).map(|worker| {
            thread::spawn(move || {
                (0..SEEDS_PER_WORKER)
                    .map(|i| random_operations(Subject::Installed, 1 + worker + i * WORKERS))
                    .sum()
            })
        }));
        workers.push(thread::spawn(installed::damaged));
        workers.push(thread::spawn(shapes::many_descriptors));
        workers.push(thread::spawn(other_disks));
        workers.push(thread::spawn(shapes::larger_disk));
        workers.push(thread::spawn(shapes::huge_file));
        workers.push(thread::spawn(shapes::used_by_another));
    }
    let mut cuts = 0;
    let mut failures = 0;
    for worker in workers {
        match worker.join() {
            Ok(Ok(count)) => cuts += count,
            Ok(Err(error)) => {
                println!("{error}");
                failures += 1;
            }
            Err(_) => failures += 1,
        }
    }
    println!("{cuts} cortes simulados");
    if failures == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
