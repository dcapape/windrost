//! The volume, which is kept on disk so that the next time the machine starts it is the same.

use super::ENGINE;
use crate::fs::{self, OpenOptions};
use crate::scheduler::{self, WaitFor, ticks};
use crate::sync::Mutex;
use comun::nt::{Status, file, sound};
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// The two sides, and whether it is muted.
type Saved = ([u32; 2], bool);

const FOLDER: &str = r"C:\Windows\System32\config";
const PATH: &str = r"C:\Windows\System32\config\sonido";
const SIZE: usize = 12;

/// How many times it has been changed. Its address is also the wait key.
static CHANGES: AtomicU64 = AtomicU64::new(0);
/// What there is on disk. It is held while writing, so that nobody writes at the same time.
static ON_DISK: Mutex<Option<Saved>> = Mutex::new(None);

fn parse(bytes: &[u8]) -> Option<Saved> {
    let (numbers, []) = bytes.as_chunks::<4>() else {
        return None;
    };
    let &[left, right, muted] = numbers else {
        return None;
    };
    let volume = [left, right].map(u32::from_le_bytes);
    let is_valid = volume.iter().all(|&side| side <= sound::FULL);
    is_valid.then_some((volume, u32::from_le_bytes(muted) != 0))
}

/// What there was the last time, if there is anything.
pub fn read() -> Option<Saved> {
    let saved = parse(&fs::read_file(PATH).ok()?);
    *ON_DISK.lock() = saved;
    saved
}

/// It has changed. It is not written right away: whoever drags the control changes it many times.
pub fn changed() {
    CHANGES.fetch_add(1, SeqCst);
    scheduler::wake(CHANGES.as_ptr() as usize);
}

/// Writes it, if it is not what is on disk.
pub fn save() {
    let now = ENGINE
        .lock()
        .as_ref()
        .map(|engine| (engine.volume, engine.is_muted));
    let mut on_disk = ON_DISK.lock();
    let Some((volume, is_muted)) = now.filter(|_| now != *on_disk) else {
        return;
    };
    let mut bytes = [0; SIZE];
    let numbers = [volume[0], volume[1], is_muted as u32];
    for (target, number) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
        *target = number.to_le_bytes();
    }
    // Without a disk, or with a full one, the only thing that is lost is this.
    if write(&bytes).is_ok() {
        *on_disk = now;
    }
}

fn write(bytes: &[u8]) -> Result<(), Status> {
    let options = OpenOptions {
        access: file::GENERIC_WRITE,
        share: file::SHARE_READ,
        disposition: file::OPEN_IF,
        options: file::NON_DIRECTORY_FILE,
        attributes: 0,
    };
    // The first time, the folder may not be there yet.
    fs::create_folders(FOLDER)?;
    let (opened, _) = fs::open(&alloc::format!(r"\??\{PATH}"), &options)?;
    opened.write(Some(0), bytes)?;
    opened.set_size(bytes.len() as u64)
}

/// The thread that writes it, once a second has gone by without it changing again.
pub fn keep() {
    const CALM: u64 = scheduler::TICKS_PER_SECOND;
    let key = CHANGES.as_ptr() as usize;
    let mut seen = 0;
    loop {
        scheduler::block_while(key, || CHANGES.load(SeqCst) == seen);
        while CHANGES.load(SeqCst) != seen {
            seen = CHANGES.load(SeqCst);
            let end = ticks() + CALM;
            scheduler::block(WaitFor::Key(0), Some(end), || ticks() < end);
        }
        save();
    }
}
