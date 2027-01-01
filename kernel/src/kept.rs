//! What is chosen for the volume, the screen, the keyboard, the mouse, Bluetooth, wifi and the firewall,
//! which is kept on disk so that the next time the machine starts it is the same.

use crate::fs::{self, OpenOptions};
use crate::scheduler::{self, WaitFor, ticks};
use crate::{bluetooth, display, layouts, net, notification, pointer, sound, wifi};
use alloc::vec::Vec;
use comun::nt::{Status, file};
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

const FOLDER: &str = r"C:\Windows\System32\config";

/// How many times something has been changed. Its address is also the wait key.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// Starts the thread that saves it. Without memory for it, it is only saved when powering off.
pub fn init() {
    _ = scheduler::spawn("ajustes", scheduler::NORMAL, || keep());
}

/// The numbers there were in a file the last time, if there is one.
pub fn read(name: &str) -> Option<Vec<u32>> {
    let bytes = fs::read_file(&alloc::format!(r"{FOLDER}\{name}")).ok()?;
    let (numbers, []) = bytes.as_chunks::<4>() else {
        return None;
    };
    Some(numbers.iter().copied().map(u32::from_le_bytes).collect())
}

pub fn write(name: &str, numbers: &[u32]) -> Result<(), Status> {
    let options = OpenOptions {
        access: file::GENERIC_WRITE,
        share: file::SHARE_READ,
        disposition: file::OPEN_IF,
        options: file::NON_DIRECTORY_FILE,
        attributes: 0,
    };
    let bytes: Vec<u8> = numbers.iter().copied().flat_map(u32::to_le_bytes).collect();
    // The first time, the folder may not be there yet.
    fs::create_folders(FOLDER)?;
    let (opened, _) = fs::open(&alloc::format!(r"\??\{FOLDER}\{name}"), &options)?;
    opened.write(Some(0), &bytes)?;
    opened.set_size(bytes.len() as u64)
}

/// Something has changed. It is not written right away: whoever drags a control changes it many
/// times.
pub fn changed() {
    CHANGES.fetch_add(1, SeqCst);
    scheduler::wake(CHANGES.as_ptr() as usize);
}

/// Writes what is not on disk yet.
pub fn save() {
    bluetooth::save();
    sound::save();
    display::save();
    layouts::save();
    pointer::save();
    wifi::save();
    net::firewall::save();
    notification::save();
}

/// Writes it once a second has gone by without anything changing again.
fn keep() {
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
