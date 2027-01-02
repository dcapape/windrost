//! What only windrost gives to these drivers.

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicPtr, Ordering::SeqCst};
use wifi::Mac;
use wifi::apart::{Host, VERSION, collect};

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    /// Null if the kernel does not have that version.
    fn WindrostWifi(version: u32) -> *const Host;
}

static HOST: AtomicPtr<Host> = AtomicPtr::new(null_mut());

/// Before anything else. False if this driver is not for this windrost.
pub fn find() -> bool {
    // SAFETY: what it gives is never freed.
    let found = unsafe { WindrostWifi(VERSION) };
    HOST.store(found.cast_mut(), SeqCst);
    // SAFETY: as above.
    unsafe { found.as_ref() }
        .is_some_and(|host| host.version == VERSION && host.size as usize >= size_of::<Host>())
}

pub fn get() -> &'static Host {
    // SAFETY: without it, `DriverEntry` has failed, and nothing else is called.
    unsafe { &*HOST.load(SeqCst) }
}

pub fn say(text: &str) {
    if !HOST.load(SeqCst).is_null() {
        // SAFETY: the text lasts until it returns.
        unsafe { (get().say)(text.as_ptr(), text.len()) };
    }
}

/// In milliseconds.
pub fn now() -> u64 {
    // SAFETY: it needs nothing.
    unsafe { (get().now)() }
}

/// The time between two questions to a card, when so many milliseconds have already been waited.
pub fn rest(waited: u64) {
    // SAFETY: it is only called from threads.
    unsafe { (get().rest)(waited) };
}

pub fn sleep(milliseconds: u64) {
    // SAFETY: as above.
    unsafe { (get().sleep)(milliseconds) };
}

/// For a card that comes without its address.
pub fn random_mac() -> Mac {
    let mut mac = [0; 6];
    // SAFETY: it writes that much.
    unsafe { (get().fill)(mac.as_mut_ptr(), mac.len()) };
    mac
}

/// What a function gives through `collect`.
pub fn gather<T>(ask: impl FnOnce(*mut c_void) -> T) -> (T, Vec<u8>) {
    let mut all = Vec::<u8>::new();
    let result = ask((&raw mut all).cast());
    (result, all)
}

/// A file of firmware.
pub fn read(folder: &str, name: &str) -> Option<Vec<u8>> {
    // SAFETY: the texts last until it returns, and so does what `collect` wants.
    let (is_there, data) = gather(|to| unsafe {
        let (folder, name) = (folder.as_bytes(), name.as_bytes());
        (get().read)(
            folder.as_ptr(),
            folder.len(),
            name.as_ptr(),
            name.len(),
            to,
            collect,
        )
    });
    (is_there != 0).then_some(data)
}

/// What the computer says that it is.
#[derive(Default)]
pub struct Computer {
    /// What it calls the board of a card of Qualcomm, if it does: some need numbers for the radio that are
    /// only good with its own antennas.
    pub variant: String,
    pub maker: String,
    pub product: String,
    pub board_maker: String,
    pub board: String,
    pub board_serial: String,
}

pub fn computer() -> Computer {
    // SAFETY: `collect` wants just that.
    let ((), data) = gather(|to| unsafe { (get().computer)(to, collect) });
    let mut all = data
        .split(|&byte| byte == 0)
        .map(|one| String::from_utf8_lossy(one).into_owned());
    let mut next = || all.next().unwrap_or_default();
    Computer {
        variant: next(),
        maker: next(),
        product: next(),
        board_maker: next(),
        board: next(),
        board_serial: next(),
    }
}
