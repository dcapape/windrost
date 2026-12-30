//! The volume that is kept on disk.

use super::ENGINE;
use crate::kept;
use crate::sync::Mutex;
use alloc::vec::Vec;
use comun::nt::sound;

const NAME: &str = "sonido";

/// What is kept of the card.
#[derive(Clone, Copy, PartialEq)]
pub struct Saved {
    pub volume: [u32; 2],
    pub is_muted: bool,
    pub is_mono: bool,
}

/// What there is on disk. It is held while writing, so that nobody writes at the same time.
static ON_DISK: Mutex<Option<Saved>> = Mutex::new(None);

fn parse(numbers: &[u32]) -> Option<Saved> {
    // The first versions did not save the last one.
    let (&[left, right, muted], rest) = numbers.split_first_chunk()?;
    let volume = [left, right];
    let is_valid = volume.iter().all(|&side| side <= sound::FULL);
    is_valid.then_some(Saved {
        volume,
        is_muted: muted != 0,
        is_mono: rest.first().is_some_and(|&mono| mono != 0),
    })
}

/// What there was the last time, if there is anything.
pub fn read() -> Option<Saved> {
    let saved = parse(&kept::read(NAME)?);
    *ON_DISK.lock() = saved;
    saved
}

/// Writes it, if it is not what is on disk.
pub fn save() {
    let now = ENGINE.lock().as_ref().map(|engine| engine.chosen);
    let mut on_disk = ON_DISK.lock();
    let Some(chosen) = now.filter(|_| now != *on_disk) else {
        return;
    };
    let mut numbers = Vec::from(chosen.volume);
    numbers.extend([chosen.is_muted, chosen.is_mono].map(u32::from));
    // Without a disk, or with a full one, the only thing that is lost is this.
    if kept::write(NAME, &numbers).is_ok() {
        *on_disk = now;
    }
}
