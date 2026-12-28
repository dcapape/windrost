//! Cortes de corriente simulados. Usa el sistema de archivos del núcleo sobre un disco en
//! memoria, hace operaciones al azar y, en miles de puntos, corta: de lo que el disco aún
//! no había asegurado se pierde una parte cualquiera. Después lo monta y comprueba que
//! está sano y que los archivos son los que había en algún momento, nunca una mezcla.

extern crate alloc;

mod disk;

/// Lo mismo que ve en el núcleo.
mod time {
    pub use comun::date::{Date, UNITS_PER_SECOND};
    use std::cell::Cell;

    thread_local!(static SECONDS: Cell<i64> = const { Cell::new(13_400_000_000) });

    pub fn now() -> i64 {
        SECONDS.set(SECONDS.get() + 2);
        SECONDS.get() * UNITS_PER_SECOND
    }
}

mod fs {
    pub(crate) use crate::disk as ata;
    #[path = "../../../kernel/src/fs/fat.rs"]
    #[allow(dead_code)]
    pub mod fat;
    #[path = "../../../kernel/src/fs/journal.rs"]
    #[allow(dead_code)]
    mod journal;
}

use comun::nt::Status;
use disk::{Disk, Event, Image};
use fs::fat::{ARCHIVE, DIRECTORY, Entry, Volume};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process::ExitCode;
use std::rc::Rc;
use std::thread;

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

/// Lo que debería haber en el disco: cada ruta con el número del archivo, que no cambia al
/// moverlo, y su contenido. Las carpetas no tienen contenido.
type Tree = BTreeMap<String, (u64, Option<Rc<Vec<u8>>>)>;

struct Simulation {
    volume: Volume,
    events: Rc<RefCell<Vec<Event>>>,
    sectors: u32,
    random: Random,
    /// Lo que seguro que sobrevive a un corte, y lo que quizá.
    durable: Image,
    uncertain: Vec<(u32, Box<[u8; disk::SECTOR]>)>,
    /// Cómo estaba todo tras cada operación, desde la última vez que se guardó.
    history: Vec<Tree>,
    next_id: u64,
    cuts: usize,
    /// Cada cuántos puntos se corta.
    spacing: usize,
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

/// Todas las rutas del volumen, con el contenido de los archivos.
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
            assert_eq!(read, data.len());
            tree.insert(path, Some(data));
        }
    }
    Ok(tree)
}

/// ¿Es `found` lo que había en ese momento? El contenido se cambia en su sitio, así que
/// cada byte puede ser también uno de los que se escribieron después.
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
    fn new(sectors: u32, seed: u64, spacing: usize) -> Result<Self, Failure> {
        let (disk, events) = Disk::new(sectors, Image::new());
        let volume = Volume::mount(disk).map_err(failed("al dar formato"))?;
        let mut simulation = Self {
            volume,
            events,
            sectors,
            random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            durable: Image::new(),
            uncertain: Vec::new(),
            history: vec![Tree::new()],
            next_id: 0,
            cuts: 0,
            spacing: usize::MAX,
        };
        // El formato no se corta: mientras no acaba, el disco cuenta como vacío.
        simulation.settle(true)?;
        simulation.spacing = spacing;
        Ok(simulation)
    }

    /// Repasa lo que la última operación ha hecho en el disco y corta en algunos puntos.
    /// `saved` dice si al volver prometía haberlo guardado todo.
    fn settle(&mut self, saved: bool) -> Result<(), Failure> {
        let events = self.events.take();
        for event in events {
            match event {
                Event::Write(sector, data) => self.uncertain.push((sector, data)),
                Event::Flush => {
                    // El peor momento: está todo pedido y nada asegurado.
                    if self.spacing != usize::MAX && self.random.one_in(self.spacing.div_ceil(8)) {
                        self.cut()?;
                    }
                    for (sector, data) in self.uncertain.drain(..) {
                        disk::store(&mut self.durable, sector, &data);
                    }
                }
            }
            if self.spacing != usize::MAX && self.random.one_in(self.spacing) {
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

    /// Lo que queda en el disco si se corta ahora.
    fn remains(
        random: &mut Random,
        durable: &Image,
        uncertain: &[(u32, Box<[u8; disk::SECTOR]>)],
    ) -> Image {
        let mut image = durable.clone();
        let kind = random.below(4);
        let end = random.below(uncertain.len() + 1);
        for (i, (sector, data)) in uncertain.iter().enumerate() {
            let survives = match kind {
                0 => i < end,          // en orden
                1 => i >= end,         // justo lo contrario
                2 => random.one_in(2), // cualquiera
                _ => i != end,         // todos menos uno
            };
            if survives {
                disk::store(&mut image, *sector, data);
            }
        }
        image
    }

    fn cut(&mut self) -> Result<(), Failure> {
        self.cuts += 1;
        let mut image = Self::remains(&mut self.random, &self.durable, &self.uncertain);
        // A veces se vuelve a cortar mientras se recupera.
        for _ in 0..self.random.below(3) {
            let (disk, events) = Disk::new(self.sectors, image.clone());
            Volume::mount(disk).map_err(failed("al montar"))?;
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
            image = Self::remains(&mut self.random, &image, &uncertain);
        }
        let (disk, _) = Disk::new(self.sectors, image);
        let mut volume = Volume::mount(disk).map_err(failed("al montar"))?;
        let problems = volume.check().map_err(failed("al comprobar"))?;
        if !problems.is_empty() {
            return Err(format!("disco dañado: {}", problems.join("; ")));
        }
        let found = read_tree(&mut volume)?;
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

    /// Cambia lo que debería haber, como un momento más.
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

    /// Una carpeta cualquiera y un nombre, que puede existir ya.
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

    fn step(&mut self) -> Result<(), Failure> {
        let mut saved = false;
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
                self.volume
                    .create(&parent, &name, kind)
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

    /// Lee un trozo de un archivo: lo que el volumen recuerda de él tiene que seguir valiendo.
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
        // Lo más importante es poner un archivo encima de otro: así guardan muchos programas.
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

/// Operaciones al azar sobre archivos pequeños.
fn random_operations(seed: u64) -> Result<usize, Failure> {
    let mut simulation = Simulation::new(SMALL_DISK, seed, 24)?;
    for step in 0..STEPS {
        let result = simulation.step();
        result.map_err(|e| format!("semilla {seed}, paso {step}: {e}"))?;
    }
    // Lo que hay sin cortes también tiene que ser lo esperado.
    let found = read_tree(&mut simulation.volume)?;
    if !agrees(&found, simulation.tree(), &[]) {
        return Err(format!(
            "semilla {seed}: sin cortes tampoco sale lo esperado"
        ));
    }
    Ok(simulation.cuts)
}

/// Un archivo tan grande que sus cambios no caben en el diario de una vez. Por el camino
/// puede quedar más corto, pero el disco tiene que seguir sano.
fn large_file() -> Result<usize, Failure> {
    const SIZE: u64 = 100 << 20;
    let sectors = LARGE_DISK;
    let (disk, events) = Disk::new(sectors, Image::new());
    let mut volume = Volume::mount(disk).map_err(failed("al dar formato"))?;
    let mut image = Image::new();
    let mut cuts = 0;
    let mut check = |saved: &mut Image, names: &[&str]| -> Result<(), Failure> {
        for event in events.take() {
            match event {
                Event::Write(sector, data) => disk::store(saved, sector, &data),
                Event::Flush => {
                    cuts += 1;
                    let mut volume = Volume::mount(Disk::new(sectors, saved.clone()).0)
                        .map_err(failed("al montar"))?;
                    let problems = volume.check().map_err(failed("al comprobar"))?;
                    let entries = volume.list(&volume.root()).map_err(failed("al leer"))?;
                    // Al sustituirlo, lo que falte por soltar se queda ocupado.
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
    // Sustituirlo por otro.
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
    // Y borrarlo.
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

fn main() -> ExitCode {
    let mut workers: Vec<thread::JoinHandle<Result<usize, Failure>>> = (0..WORKERS)
        .map(|worker| {
            thread::spawn(move || {
                (0..SEEDS_PER_WORKER)
                    .map(|i| random_operations(1 + worker + i * WORKERS))
                    .sum()
            })
        })
        .collect();
    workers.push(thread::spawn(large_file));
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
