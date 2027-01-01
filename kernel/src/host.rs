//! The computer that runs the virtual machine, when it is VirtualBox: windrost talks to the device that
//! its guest additions use.
//!
//! - The pointer goes where that of the computer is, so the mouse does not have to be captured.
//! - The screen takes the size of the window.
//! - The clock recovers what it misses while the computer sleeps or the machine is paused: ours
//!   stops, and nobody else says so. It only serves to know how much has been missed: whoever has
//!   chosen another time keeps it.
//! - The clipboard is shared (see `clipboard.rs`), and so are the folders that the user chooses
//!   (see `folders.rs`).

mod clipboard;
pub mod folders;
mod service;

use crate::arch::port::outl;
use crate::arch::{lines, pci};
use crate::device::Registers;
use crate::inventory;
use crate::memory::frames;
use crate::memory::{PAGE_SIZE, phys_to_virt};
use crate::sync::Mutex;
use crate::time::{self, UNITS_PER_SECOND};
use crate::{display, fs, scheduler};
use alloc::boxed::Box;
use core::sync::atomic::{AtomicBool, Ordering, fence};

const VIRTUALBOX: (u16, u16) = (0x80EE, 0xCAFE);
/// The version of what is asked, and that of whoever asks.
const REQUEST_VERSION: u32 = 0x10001;
const GUEST_VERSION: u32 = 0x10004;
const HOST_TIME: u32 = 10;
/// Before saying what the guest is, it answers nothing else.
const GUEST_INFO: u32 = 50;
const UNITS_PER_MS: i64 = UNITS_PER_SECOND / 1000;

const EVERY_MS: u64 = 100;
const CLOCK_EVERY_MS: u64 = 5000;
/// Less than this is not worth moving the clock for.
const TOLERANCE: i64 = UNITS_PER_SECOND;
/// VirtualBox makes up for the short delays by running faster. In the meantime, the difference
/// changes more than this between two questions.
const STILL: i64 = UNITS_PER_SECOND / 10;

/// Where the pointer is, and who decides it.
const MOUSE: u32 = 1;
const SET_MOUSE: u32 = 2;
/// This is what has happened since the last time it was asked.
const EVENTS: u32 = 41;
const WANTED_EVENTS: u32 = 42;
const SCREEN_SIZE: u32 = 54;
const ABILITIES: u32 = 56;

/// The guest can be told the place of the pointer, and the host wants to tell it.
const GUEST_CAN_PLACE: u32 = 1;
const HOST_PLACES: u32 = 1 << 1;
const SIZE_CHANGED: u32 = 1 << 2;
/// Without saying that it can follow the size of the window, it is not told.
const FOLLOWS_SIZE: u32 = 1 << 2;

/// The region of its memory, and where it says there whether something has happened.
const MEMORY: u8 = 1;
const HAS_EVENTS: u64 = 8;
/// The interrupt has been told that the size has changed.
static HAS_NEW_SIZE: AtomicBool = AtomicBool::new(false);

/// What every request starts with, in numbers of 32 bits: size, version, kind, result and two that
/// are reserved.
const HEADER: usize = 6;
const RESULT: usize = 3;
const REFUSED: i32 = -1;

fn header(size: usize, kind: u32) -> [u32; HEADER] {
    [size as u32, REQUEST_VERSION, kind, REFUSED as u32, 0, 0]
}

/// A way to ask: each one has its own page, so that several threads can do it at the same time.
pub struct Host {
    port: u16,
    /// Physical address of the page with the request, or of the first one if it takes several.
    page: u64,
    pages: usize,
}

impl Host {
    /// The first one, which also says what the guest is.
    fn find() -> Option<Self> {
        let device = pci::devices().find(|device| device.id() == VIRTUALBOX)?;
        scheduler::spare_last_processor();
        let port = device.ports(0)?;
        device.enable_ports();
        let host = Self::on(port, 1)?;
        // The other number is the kind of system: unknown.
        host.ask(GUEST_INFO, [GUEST_VERSION, 0])?;
        inventory::attach(device, "virtualbox");
        Some(host)
    }

    fn on(port: u16, pages: usize) -> Option<Self> {
        let host = Self {
            port,
            page: frames::allocate_together(pages).ok()?,
            pages,
        };
        // Its address is 32-bit.
        (host.page + pages as u64 * PAGE_SIZE <= 1 << 32).then_some(host)
    }

    fn another(&self) -> Option<Self> {
        Self::on(self.port, 1)
    }

    /// Hands over the page as it is.
    fn submit(&self) {
        fence(Ordering::SeqCst);
        // SAFETY: the port belongs to the device, and the page has a request.
        unsafe { outl(self.port, self.page as u32) };
        fence(Ordering::SeqCst);
    }

    fn ask<const N: usize>(&self, kind: u32, data: [u32; N]) -> Option<[u32; N]> {
        let request = phys_to_virt::<u32>(self.page);
        let size = (HEADER + N) * size_of::<u32>();
        // SAFETY: the page is ours, and the device has finished with it when the port returns.
        unsafe {
            for (at, word) in header(size, kind).into_iter().chain(data).enumerate() {
                request.add(at).write_volatile(word);
            }
            self.submit();
            let result = request.add(RESULT).read_volatile() as i32;
            let answer = |at| request.add(HEADER + at).read_volatile();
            (result >= 0).then(|| core::array::from_fn(answer))
        }
    }

    /// How far the clock of the computer is ahead of the time since boot. It only changes if one of
    /// the two stops or is changed.
    fn offset(&self) -> Option<i64> {
        let [low, high] = self.ask(HOST_TIME, [0; 2])?;
        let ms = (high as i64) << 32 | low as i64;
        Some(ms * UNITS_PER_MS - time::uptime())
    }

    /// The size that the window of the machine has now, if it has changed.
    fn new_size(&self) -> Option<(u32, u32)> {
        let [events] = self.ask(EVENTS, [0])?;
        if !HAS_NEW_SIZE.swap(false, Ordering::Relaxed) && events & SIZE_CHANGED == 0 {
            return None;
        }
        let [width, height, _, _, screen] = self.ask(SCREEN_SIZE, [0, 0, 0, SIZE_CHANGED, 0])?;
        // Zero is that it does not matter.
        (screen == 0 && width != 0 && height != 0).then_some((width, height))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // SAFETY: the device only uses it during a request.
        unsafe { frames::free_together(self.page, self.pages) };
    }
}

/// The one that asks for the pointer.
static POINTER: Mutex<Option<Host>> = Mutex::new(None);

/// Where the host wants the pointer, from 0 to `0xFFFF` in each direction of the screen. Nothing if
/// what counts is how far the mouse moves: without VirtualBox, or with its integration off.
pub fn pointer() -> Option<[u32; 2]> {
    let pointer = POINTER.lock();
    let [who, x, y] = pointer.as_ref()?.ask(MOUSE, [0; 3])?;
    (who & HOST_PLACES != 0).then_some([x, y])
}

/// Decides when the clock has to be moved.
pub struct Follower {
    /// The difference with which it is right.
    right: i64,
    latest: i64,
}

impl Follower {
    pub fn new(offset: i64) -> Self {
        Self {
            right: offset,
            latest: offset,
        }
    }

    /// How much it has to be moved, with the difference there is now.
    pub fn follow(&mut self, offset: i64) -> Option<i64> {
        let is_still = (offset - self.latest).abs() < STILL;
        self.latest = offset;
        let missed = offset - self.right;
        if !is_still || missed.abs() < TOLERANCE {
            return None;
        }
        self.right = offset;
        Some(missed)
    }
}

/// Starts what depends on it, if there is someone to ask. Without memory for something, windrost goes
/// on without it.
pub fn init() {
    let Some(host) = Host::find() else {
        return;
    };
    if let Some(other) = host.another()
        && other.ask(SET_MOUSE, [GUEST_CAN_PLACE, 0, 0]).is_some()
    {
        *POINTER.lock() = Some(other);
    }
    if let Some(other) = host.another() {
        _ = scheduler::spawn("portapapeles", scheduler::NORMAL, move || {
            clipboard::serve(&other)
        });
    }
    if let Some(other) = host.another() {
        folders::init(other);
        fs::share();
    }
    if let Some(other) = host.another() {
        attend(other);
    }
    // What to turn on, and what to turn off.
    host.ask(WANTED_EVENTS, [SIZE_CHANGED, 0]);
    host.ask(ABILITIES, [FOLLOWS_SIZE, 0]);
    _ = scheduler::spawn("anfitrión", scheduler::NORMAL, move || follow(&host));
}

/// From when something happens until it is asked, it goes on interrupting, and its line may be that of the
/// disk: with nobody to attend it, the line would be given up as broken for both.
fn attend(host: Host) {
    let device = pci::devices().find(|device| device.id() == VIRTUALBOX);
    let Some(device) = device else {
        return;
    };
    let Ok(Some(memory)) = Registers::map(device, MEMORY, 0, HAS_EVENTS + 4) else {
        return;
    };
    let attend = move || {
        if memory.read::<u32>(HAS_EVENTS) & 0xFF == 0 {
            return false;
        }
        if let Some([events]) = host.ask(EVENTS, [0])
            && events & SIZE_CHANGED != 0
        {
            HAS_NEW_SIZE.store(true, Ordering::Relaxed);
        }
        true
    };
    lines::listen(device, Box::new(attend));
}

/// Follows the size of the window and the clock. Asking costs little. The interrupt only notes down
/// that the size has changed.
fn follow(host: &Host) {
    let mut follower = host.offset().map(Follower::new);
    let mut next = scheduler::deadline(CLOCK_EVERY_MS);
    loop {
        scheduler::sleep_ms(EVERY_MS);
        if let Some((width, height)) = host.new_size() {
            display::follow(width, height);
        }
        if scheduler::ticks() < next {
            continue;
        }
        next = scheduler::deadline(CLOCK_EVERY_MS);
        if let Some(follower) = &mut follower
            && let Some(offset) = host.offset()
            && let Some(missed) = follower.follow(offset)
        {
            time::shift(missed);
        }
    }
}
