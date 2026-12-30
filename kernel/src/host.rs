//! The clock of the computer that runs the virtual machine. While it sleeps, or the machine is
//! paused, ours stops, and nobody else says so. VirtualBox gives the time through the device that its
//! guest additions use, and here it only serves to know how much has been missed: whoever has chosen
//! another time keeps it.

use crate::arch::pci;
use crate::arch::port::outl;
use crate::memory::frames;
use crate::memory::{PAGE_SIZE, phys_to_virt};
use crate::scheduler;
use crate::time::{self, UNITS_PER_SECOND};
use core::sync::atomic::{Ordering, fence};

const VIRTUALBOX: (u16, u16) = (0x80EE, 0xCAFE);
/// The version of what is asked, and that of whoever asks.
const REQUEST_VERSION: u32 = 0x10001;
const GUEST_VERSION: u32 = 0x10004;
const HOST_TIME: u32 = 10;
/// Before saying what the guest is, it answers nothing else.
const GUEST_INFO: u32 = 50;
const UNITS_PER_MS: i64 = UNITS_PER_SECOND / 1000;

const EVERY_MS: u64 = 5000;
/// Less than this is not worth moving the clock for.
const TOLERANCE: i64 = UNITS_PER_SECOND;
/// VirtualBox makes up for the short delays by running faster. In the meantime, the difference
/// changes more than this between two questions.
const STILL: i64 = UNITS_PER_SECOND / 10;

/// All those used here have the same size.
#[repr(C)]
#[derive(Clone, Copy)]
struct Request {
    size: u32,
    version: u32,
    kind: u32,
    result: i32,
    reserved: [u32; 2],
    data: [u32; 2],
}

struct Host {
    port: u16,
    /// Physical address of the page with the request.
    page: u64,
}

impl Host {
    fn find() -> Option<Self> {
        let device = pci::devices().find(|device| device.id() == VIRTUALBOX)?;
        let port = device.ports(0)?;
        device.enable_ports();
        let page = frames::allocate().ok()?;
        let host = Self { port, page };
        // Its address is 32-bit.
        let is_ready = page + PAGE_SIZE <= 1 << 32
            // The other number is the kind of system: unknown.
            && host.ask(GUEST_INFO, [GUEST_VERSION, 0]).is_some();
        if !is_ready {
            // SAFETY: the device only uses it during a request.
            unsafe { frames::free(page) };
            return None;
        }
        Some(host)
    }

    fn ask(&self, kind: u32, data: [u32; 2]) -> Option<[u32; 2]> {
        const REFUSED: i32 = -1;
        let request = phys_to_virt::<Request>(self.page);
        let value = Request {
            size: size_of::<Request>() as u32,
            version: REQUEST_VERSION,
            kind,
            result: REFUSED,
            reserved: [0; 2],
            data,
        };
        // SAFETY: the page is ours, and the device has finished with it when the port returns.
        let answer = unsafe {
            request.write_volatile(value);
            fence(Ordering::SeqCst);
            outl(self.port, self.page as u32);
            fence(Ordering::SeqCst);
            request.read_volatile()
        };
        (answer.result >= 0).then_some(answer.data)
    }

    /// How far the clock of the computer is ahead of the time since boot. It only changes if one of
    /// the two stops or is changed.
    fn offset(&self) -> Option<i64> {
        let [low, high] = self.ask(HOST_TIME, [0; 2])?;
        let ms = (high as i64) << 32 | low as i64;
        Some(ms * UNITS_PER_MS - time::uptime())
    }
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

/// Starts the thread that follows it, if there is someone to ask. Without memory for it, the clock
/// stays as it is.
pub fn init() {
    let Some(host) = Host::find() else {
        return;
    };
    _ = scheduler::spawn("reloj", scheduler::NORMAL, move || {
        let Some(offset) = host.offset() else {
            return;
        };
        let mut follower = Follower::new(offset);
        loop {
            scheduler::sleep_ms(EVERY_MS);
            let missed = host.offset().and_then(|offset| follower.follow(offset));
            if let Some(missed) = missed {
                time::shift(missed);
            }
        }
    });
}
