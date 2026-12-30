//! The keyboards that can be typed with, which one is in use and how they behave. The layouts are in a
//! file, except for the Spanish one, which is always there.

use crate::fs::{self, OpenOptions};
use crate::sync::Mutex;
use crate::{input, kept, window};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::keyboard::{
    Chosen, FILE, KeyboardOptions, Layout, Listed, NEXT, OPTIONS, PREVIOUS, SPANISH, header,
};
use comun::nt::Status;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

type Result<T = ()> = core::result::Result<T, Status>;

const NAME: &str = "keyboard";
/// More would not be of use, and each one takes up memory.
const MOST: usize = 32;

struct Keyboard {
    chosen: Chosen,
    layout: Arc<[u16]>,
}

struct Keyboards {
    /// Without any, it is the Spanish one.
    all: Vec<Keyboard>,
    used: usize,
    options: KeyboardOptions,
}

static KEYBOARDS: Mutex<Keyboards> = Mutex::new(Keyboards {
    all: Vec::new(),
    used: 0,
    options: KeyboardOptions::USUAL,
});
/// How many there are, to know it without waiting for anybody.
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// What there is on disk. It is held while writing.
static ON_DISK: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn spanish() -> &'static [u16] {
    let size = SPANISH[header::SIZE] as usize;
    &SPANISH[..size]
}

const SPANISH_ID: u32 = 0x0000_040A;

/// The words of a layout.
fn read_layout(id: u32) -> Result<Arc<[u16]>> {
    // More than any of Windows has.
    const LARGEST: u32 = 1 << 17;
    let found = from_file(id, LARGEST);
    match found {
        Err(_) if id == SPANISH_ID => Ok(spanish().into()),
        found => found,
    }
}

fn from_file(id: u32, largest: u32) -> Result<Arc<[u16]>> {
    const MOST_LISTED: u32 = 1024;
    let (file, _) = fs::open(&alloc::format!(r"\??\{FILE}"), &OpenOptions::read_only())?;
    let mut count = [0; 4];
    file.read(0, &mut count)?;
    let count = u32::from_le_bytes(count).min(MOST_LISTED) as usize;
    let mut list = alloc::vec![0; count * size_of::<Listed>()];
    file.read(4, &mut list)?;
    let mut rows = list.as_chunks::<4>().0.chunks_exact(3);
    let number = |row: &[[u8; 4]], at: usize| u32::from_le_bytes(row[at]);
    let row = rows.find(|row| number(row, 0) == id);
    let row = row.ok_or(Status::NOT_FOUND)?;
    let (start, size) = (number(row, 1), number(row, 2));
    if size > largest {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut bytes = alloc::vec![0; size as usize];
    file.read(start as u64, &mut bytes)?;
    let words = bytes.as_chunks::<2>().0.iter();
    let words: Arc<[u16]> = words.map(|&word| u16::from_le_bytes(word)).collect();
    match Layout::new(&words) {
        Some(layout) if layout.id() == id => Ok(words),
        _ => Err(Status::INVALID_PARAMETER),
    }
}

/// Reads its layout and completes its `HKL`.
fn load(chosen: Chosen) -> Result<Keyboard> {
    let words = read_layout(chosen.id)?;
    let layout = Layout::new(&words).ok_or(Status::INVALID_PARAMETER)?;
    let own = layout.handle();
    let handle = match chosen.language() {
        0 => own,
        language => own & 0xFFFF_0000 | language as u32,
    };
    let chosen = Chosen { handle, ..chosen };
    Ok(Keyboard {
        chosen,
        layout: words,
    })
}

/// The words of the one in use.
pub fn current() -> Arc<[u16]> {
    let keyboards = KEYBOARDS.lock();
    match keyboards.all.get(keyboards.used) {
        Some(keyboard) => keyboard.layout.clone(),
        None => spanish().into(),
    }
}

/// Whether the Alt on the right is also Control.
pub fn has_alt_gr() -> bool {
    Layout::new(&current()).is_some_and(|layout| layout.has(header::HAS_ALT_GR))
}

pub fn options() -> KeyboardOptions {
    KEYBOARDS.lock().options
}

/// All of them, and which one is in use.
pub fn list() -> (Vec<Chosen>, usize) {
    let keyboards = KEYBOARDS.lock();
    if keyboards.all.is_empty() {
        let handle = Layout::new(&SPANISH).map_or(0, |layout| layout.handle());
        let id = SPANISH_ID;
        return (
            alloc::vec![Chosen {
                id,
                handle,
                is_temporary: 0
            }],
            0,
        );
    }
    let all = keyboards.all.iter().map(|keyboard| keyboard.chosen);
    (all.collect(), keyboards.used)
}

/// The words of a keyboard, or of the one in use with zero.
pub fn layout(handle: u32) -> Result<Arc<[u16]>> {
    if handle == 0 {
        return Ok(current());
    }
    {
        let keyboards = KEYBOARDS.lock();
        let mut all = keyboards.all.iter();
        if let Some(found) = all.find(|keyboard| keyboard.chosen.handle == handle) {
            return Ok(found.layout.clone());
        }
    }
    let (all, _) = list();
    let is_there = all.iter().any(|chosen| chosen.handle == handle);
    is_there.then(current).ok_or(Status::NOT_FOUND)
}

/// Changes which ones there are. None of them changes if one cannot be read.
pub fn set(chosen: &[Chosen], used: usize) -> Result {
    if chosen.is_empty() || chosen.len() > MOST || used >= chosen.len() {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut all: Vec<Keyboard> = Vec::new();
    for &chosen in chosen {
        let new = load(chosen)?;
        if all.iter().any(|old| old.chosen.handle == new.chosen.handle) {
            return Err(Status::INVALID_PARAMETER);
        }
        all.push(new);
    }
    let (before, was_used) = list();
    COUNT.store(all.len(), Relaxed);
    {
        let mut keyboards = KEYBOARDS.lock();
        keyboards.all = all;
        keyboards.used = used;
    }
    let (now, _) = list();
    kept::changed();
    if before[was_used].handle != now[used].handle {
        announce(now[used].handle);
    }
    Ok(())
}

/// Starts using another one: an `HKL`, or the next or the previous one.
pub fn switch(to: u32) -> Result {
    let handle = {
        let mut keyboards = KEYBOARDS.lock();
        let count = keyboards.all.len();
        let used = keyboards.used;
        let next = match to {
            _ if count < 2 && matches!(to, NEXT | PREVIOUS) => return Ok(()),
            NEXT => (used + 1) % count,
            PREVIOUS => (used + count - 1) % count,
            handle => {
                let mut all = keyboards.all.iter();
                let at = all.position(|keyboard| keyboard.chosen.handle == handle);
                match at {
                    Some(at) => at,
                    None if count == 0 && handle == Layout::new(&SPANISH).unwrap().handle() => 0,
                    None => return Err(Status::NOT_FOUND),
                }
            }
        };
        if next == used {
            return Ok(());
        }
        keyboards.used = next;
        keyboards.all[next].chosen.handle
    };
    kept::changed();
    announce(handle);
    Ok(())
}

/// Tells all the windows that what is typed is now with another one.
fn announce(handle: u32) {
    const EVERYBODY: u32 = 0xFFFF;
    const LANGUAGE_CHANGE: u32 = 0x51;
    const ANSI: u64 = 0;
    // An `HKL` is extended with its sign.
    let handle = handle as i32 as i64 as u64;
    // Whoever has its queue full finds out some other way.
    _ = window::post(EVERYBODY, LANGUAGE_CHANGE, ANSI, handle);
}

/// Whether there is something to switch to.
pub fn has_several() -> bool {
    COUNT.load(Relaxed) > 1
}

pub fn set_options(new: KeyboardOptions) -> Result {
    if !new.is_valid() {
        return Err(Status::INVALID_PARAMETER);
    }
    let old = core::mem::replace(&mut KEYBOARDS.lock().options, new);
    if (old.delay, old.speed) != (new.delay, new.speed) {
        input::set_repeat(new.delay, new.speed);
    }
    if old != new {
        kept::changed();
    }
    Ok(())
}

// --- What is kept ---

/// The options, which one is in use, and the number and language of each one.
fn numbers() -> Vec<u32> {
    let (all, used) = list();
    let used = all[used];
    let kept: Vec<Chosen> = all
        .into_iter()
        .filter(|one| one.is_temporary == 0)
        .collect();
    let at = kept.iter().position(|one| *one == used).unwrap_or(0);
    let mut numbers = Vec::from(options().numbers());
    numbers.push(at as u32);
    numbers.extend(kept.iter().flat_map(|one| [one.id, one.language() as u32]));
    numbers
}

/// Puts what there was the last time, if there is anything.
pub fn restore() {
    let numbers_now = numbers();
    let Some(saved) = kept::read(NAME) else {
        *ON_DISK.lock() = numbers_now;
        return;
    };
    if let Some((&options, rest)) = saved.split_first_chunk::<OPTIONS>()
        && let Some((&used, rows)) = rest.split_first()
    {
        _ = set_options(KeyboardOptions::from_numbers(options));
        let all: Vec<Chosen> = rows
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[id, language]| Chosen {
                id,
                handle: language,
                is_temporary: 0,
            })
            .collect();
        _ = set(&all, used as usize);
    }
    *ON_DISK.lock() = saved;
}

/// Writes it, if it is not what is on disk.
pub fn save() {
    let now = numbers();
    let mut on_disk = ON_DISK.lock();
    if now != *on_disk && kept::write(NAME, &now).is_ok() {
        *on_disk = now;
    }
}
