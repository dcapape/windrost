//! Volumes of others that are not right. They are never written, and nothing in them makes the kernel
//! fail.

use crate::disk::{self, Disk, Image};
use crate::fs::fat::{ARCHIVE, DIRECTORY};
use crate::fs::volume::Volume;
use crate::subject::{START, Subject, store_all};
use crate::{Failure, Random, failed, read_tree};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

const SECTORS: u32 = 40 << 11;

/// A volume with something of everything, already finished.
fn sample(subject: Subject) -> Result<Image, Failure> {
    let (mut volume, events, mut image) = subject.make(SECTORS)?;
    let error = failed("al preparar uno");
    let root = volume.root();
    let folder = volume.create(&root, "Carpeta", DIRECTORY).map_err(&error)?;
    let mut files = Vec::new();
    for i in 0..30 {
        let parent = if i % 2 == 0 { &root } else { &folder };
        let name = format!("archivo número {i}.txt");
        files.push(volume.create(parent, &name, ARCHIVE).map_err(&error)?);
    }
    // In turns, so that they are in pieces.
    for turn in 0..3 {
        for (i, file) in files.iter_mut().enumerate() {
            let at = turn * 9000;
            volume
                .write(file, at, &vec![i as u8 + 1; 9000])
                .map_err(&error)?;
        }
    }
    volume.finish().map_err(&error)?;
    store_all(&mut image, &events);
    Ok(image)
}

/// Does a bit of everything, whatever it answers.
fn use_it(volume: &mut Volume, seed: u64) {
    let mut random = Random(seed | 1);
    _ = volume.check();
    _ = read_tree(volume);
    _ = volume.identity();
    _ = volume.free_clusters();
    let root = volume.root();
    for step in 0..40 {
        let parent = volume.find(&root, "Carpeta").ok().flatten();
        let parent = parent
            .filter(|entry| entry.is_directory())
            .unwrap_or(root.clone());
        let entries = volume.list(&parent).unwrap_or_default();
        let entry = (!entries.is_empty()).then(|| entries[random.below(entries.len())].clone());
        let entry = entry.filter(|entry| !matches!(entry.name.as_str(), "." | ".."));
        match (random.below(6), entry) {
            (0, _) | (_, None) => {
                _ = volume.create(&parent, &format!("nuevo {step}"), ARCHIVE);
            }
            (1, Some(entry)) => _ = volume.remove(&entry),
            (2, Some(entry)) => {
                _ = volume.rename(&entry, &root, &format!("cambiado {step}"), None);
            }
            (3, Some(mut entry)) => _ = volume.set_size(&mut entry, random.below(60_000) as u64),
            (4, Some(mut entry)) => {
                _ = volume.write(&mut entry, random.below(40_000) as u64, &[9; 5000]);
            }
            _ => _ = volume.flush(),
        }
    }
    _ = volume.set_label("otra");
    _ = volume.finish();
}

/// Uses an image in a thread of its own, in case it never ends, and returns whether it has been
/// written.
fn attempt(subject: Subject, image: Image, seed: u64) -> Result<bool, Failure> {
    const LONGEST: Duration = Duration::from_secs(60);
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let (disk, events) = Disk::new(SECTORS, image);
            if let Ok(mut volume) = subject.mount(disk) {
                let can_write = volume.can_write();
                use_it(&mut volume, seed);
                let is_written = !events.take().is_empty();
                return (can_write, is_written);
            }
            (false, !events.take().is_empty())
        }));
        _ = sender.send(result);
    });
    match receiver.recv_timeout(LONGEST) {
        Ok(Ok((can_write, is_written))) => match is_written && !can_write {
            true => Err("se ha escrito, aunque era solo para leer".into()),
            false => Ok(is_written),
        },
        Ok(Err(_)) => Err("el núcleo habría fallado".into()),
        Err(_) => Err("no acaba".into()),
    }
}

fn put(image: &mut Image, sector: u32, at: usize, data: &[u8]) {
    let place = image.entry(sector).or_insert([0; disk::SECTOR]);
    place[at..at + data.len()].copy_from_slice(data);
}

/// Each one of these leaves the volume only for reading.
fn exfat_cases(sane: &Image) -> Vec<(&'static str, Image)> {
    let boot = sane[&START];
    let number = |at: usize| u32::from_le_bytes(boot[at..at + 4].try_into().expect("son cuatro"));
    let (fat, heap, root) = (START + number(80), START + number(88), number(96));
    let unit = 1 << boot[109];
    let root = heap + (root - 2) * unit;
    let with = |change: &dyn Fn(&mut Image)| {
        let mut image = sane.clone();
        change(&mut image);
        image
    };
    // The first file of the root goes after its label, its bitmap and its table.
    let file = (0..16)
        .find(|i| sane[&root][i * 32] == 0x85)
        .expect("hay una carpeta");
    vec![
        (
            "con otra suma en el arranque",
            with(&|image| put(image, START + 11, 8, b"mala")),
        ),
        (
            "con un fallo del disco anotado",
            with(&|image| put(image, START, 106, &[4])),
        ),
        (
            "con otra suma en las mayúsculas",
            with(&|image| put(image, root, 2 * 32 + 4, b"mala")),
        ),
        (
            "con un conjunto a medias",
            with(&|image| put(image, root, file * 32 + 33, &[9])),
        ),
        (
            "con la raíz sin terminar",
            with(&|image| {
                let at = number(96) as usize * 4;
                put(
                    image,
                    fat + (at / 512) as u32,
                    at % 512,
                    &number(96).to_le_bytes(),
                );
            }),
        ),
        (
            "con el mapa vacío",
            with(&|image| {
                image.remove(&heap);
            }),
        ),
        (
            "en uso y con el mapa a medias",
            with(&|image| {
                put(image, START, 106, &[2]);
                put(image, heap, 1, &[0]);
            }),
        ),
        (
            "con dos tablas",
            with(&|image| put(image, START, 110, &[2])),
        ),
        (
            "con más grupos de los que caben",
            with(&|image| put(image, START, 92, &[0xFF; 4])),
        ),
    ]
}

/// A page of the log of Windows, that says whether it was closed.
fn log_page(is_closed: bool) -> [u8; 4096] {
    let mut page = [0; 4096];
    page[..4].copy_from_slice(b"RSTR");
    page[4..8].copy_from_slice(&[0x1E, 0, 9, 0]);
    page[24] = 0x30;
    page[0x30] = 1;
    page[0x30 + 12..][..2].fill(if is_closed { 0xFF } else { 0 });
    page[0x1E] = 1;
    for end in (512..=4096).step_by(512) {
        page[end - 2] = 1;
    }
    page
}

fn ntfs_cases(sane: &Image) -> Vec<(&'static str, Image)> {
    let first = u32::from_le_bytes(sane[&0][454..458].try_into().expect("son cuatro"));
    let boot = sane[&first];
    let unit = boot[13] as u32;
    let cluster = |at: usize| {
        first + u32::from_le_bytes(boot[at..at + 4].try_into().expect("son cuatro")) * unit
    };
    let (mft, mirror) = (cluster(48), cluster(56));
    let with = |change: &dyn Fn(&mut Image)| {
        let mut image = sane.clone();
        change(&mut image);
        image
    };
    // The information of the volume, in the two copies of its record.
    let volume = sane[&(mft + 6)];
    let kind = [0x70, 0, 0, 0, 0x28, 0, 0, 0];
    let at = volume.windows(8).position(|part| part == kind);
    let information = at.expect("el volumen tiene sus datos") + 24;
    let say = |at: usize, value: u8| {
        with(&|image| {
            put(image, mft + 6, information + at, &[value]);
            put(image, mirror + 6, information + at, &[value]);
        })
    };
    // The log goes right after the copy of the first records, which is a cluster.
    let log = mirror + unit;
    assert!(sane[&log].iter().all(|&byte| byte == 0xFF), "ahí no está");
    let logged = with(&|image| {
        for (i, data) in log_page(false).as_chunks().0.iter().enumerate() {
            disk::store(image, log + i as u32, data);
        }
    });
    let hibernated = {
        let (disk, events) = Disk::new(SECTORS, sane.clone());
        let mut volume = Volume::open(disk).expect("está bien");
        let root = volume.root();
        let mut file = volume.create(&root, "hiberfil.sys", ARCHIVE).expect("cabe");
        volume.write(&mut file, 0, &[b'H'; 5000]).expect("cabe");
        volume.finish().expect("se guarda");
        let mut image = sane.clone();
        store_all(&mut image, &events);
        image
    };
    vec![
        ("en uso", say(10, 1)),
        ("de otra versión", say(8, 1)),
        ("con una comprobación a medias", say(11, 0x80)),
        ("con el registro pendiente", logged),
        ("hibernado", hibernated),
        (
            "con la copia distinta",
            with(&|image| put(image, mirror, 100, b"otra")),
        ),
        (
            "con la MFT a medias",
            with(&|image| put(image, mft, 510, &[0x77, 0x77])),
        ),
        (
            "con la raíz a medias",
            with(&|image| put(image, mft + 11, 510, &[0x77, 0x77])),
        ),
        (
            "con más grupos de los que caben",
            with(&|image| put(image, first, 40, &[0xFF; 4])),
        ),
    ]
}

/// The log of Windows, closed, does not prevent changes, and is left blank before the first one.
pub fn closed_log() -> Result<usize, Failure> {
    let subject = Subject::TheirNtfs(false);
    let mut image = sample(subject)?;
    let first = u32::from_le_bytes(image[&0][454..458].try_into().expect("son cuatro"));
    let boot = image[&first];
    let mirror = u32::from_le_bytes(boot[56..60].try_into().expect("son cuatro"));
    let log = first + (mirror + 1) * boot[13] as u32;
    for (i, data) in log_page(true).as_chunks().0.iter().enumerate() {
        disk::store(&mut image, log + i as u32, data);
    }
    let error = failed("con el registro cerrado");
    let (disk, events) = Disk::new(SECTORS, image.clone());
    let mut volume = subject.mount(disk).map_err(&error)?;
    if !volume.can_write() || !events.take().is_empty() {
        return Err("con el registro cerrado: no se puede cambiar, o se ha tocado al abrir".into());
    }
    let root = volume.root();
    volume.create(&root, "nuevo", ARCHIVE).map_err(&error)?;
    volume.finish().map_err(&error)?;
    store_all(&mut image, &events);
    match image[&log].iter().all(|&byte| byte == 0xFF) {
        true => Ok(0),
        false => Err("el registro de Windows no ha quedado en blanco".into()),
    }
}

pub fn damaged(subject: Subject) -> Result<usize, Failure> {
    let sane = sample(subject)?;
    if !attempt(subject, sane.clone(), 1)? {
        return Err(format!("{subject:?}: uno sano no se ha podido cambiar"));
    }
    let cases = match subject {
        Subject::ExFat => exfat_cases(&sane),
        Subject::TheirNtfs(_) => ntfs_cases(&sane),
        Subject::Own(_) | Subject::Installed | Subject::TheirFat => Vec::new(),
    };
    for (name, image) in cases {
        match attempt(subject, image, 1) {
            Ok(false) => {}
            Ok(true) => return Err(format!("{subject:?} {name}: se ha escrito")),
            Err(error) => return Err(format!("{subject:?} {name}: {error}")),
        }
    }
    Ok(0)
}

/// Bytes changed at random, where the volume says how it is.
pub fn random_damage(subject: Subject, worker: u64) -> Result<usize, Failure> {
    const TIMES: u64 = 250;
    let sane = sample(subject)?;
    // The contents are nearly all equal bytes: what is left is what matters.
    let is_content = |data: &[u8; disk::SECTOR]| data.iter().all(|&byte| byte == data[0]);
    let mut places: Vec<u32> = sane
        .iter()
        .filter(|(_, data)| !is_content(data))
        .map(|(&n, _)| n)
        .collect();
    places.sort_unstable();
    for i in 0..TIMES {
        let seed = (worker * TIMES + i + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut random = Random(seed);
        let mut image = sane.clone();
        for _ in 0..1 + random.below(6) {
            let sector = places[random.below(places.len())];
            // Nearly all have little in them.
            let used: Vec<usize> = (0..disk::SECTOR)
                .filter(|&at| sane[&sector][at] != 0)
                .collect();
            let at = used[random.below(used.len())];
            let value = [0, 1, 0xFF, 0x80, random.below(256) as u8][random.below(5)];
            put(&mut image, sector, at, &[value]);
        }
        let result = attempt(subject, image, seed);
        result.map_err(|error| format!("{subject:?}, daño {seed:#x}: {error}"))?;
    }
    Ok(0)
}
