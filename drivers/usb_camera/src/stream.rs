//! The images that arrive, and those who wait for them.

use crate::ntoskrnl::*;
use crate::shared::Image;
use crate::usb::*;
use core::ffi::c_void;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, AtomicI32, Ordering::SeqCst};

const TAG: u32 = u32::from_le_bytes(*b"wCAM");
/// Requests that are going round, and packets in each one.
const REQUESTS: usize = 10;
pub const PACKETS: usize = 32;
/// While one is filled and another one is read, there is room for the rest.
const IMAGES: usize = 4;

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn IoAllocateIrp(stack: i8, quota: u8) -> *mut Irp;
    fn IoFreeIrp(irp: *mut Irp);
    fn IoReuseIrp(irp: *mut Irp, status: i32);
}

/// `USBD_ISO_PACKET_DESCRIPTOR`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Packet {
    at: u32,
    size: u32,
    status: u32,
}

/// `_URB_ISOCH_TRANSFER`.
#[repr(C)]
struct Steady {
    head: Head,
    pipe: u64,
    flags: u32,
    size: u32,
    buffer: *mut u8,
    mdl: u64,
    link: u64,
    area: [u64; 8],
    start: u32,
    count: u32,
    errors: u32,
    packets: [Packet; PACKETS],
}

const _: () = {
    assert!(core::mem::offset_of!(Steady, start) == 128);
    assert!(core::mem::offset_of!(Steady, packets) == 140);
};

struct Going {
    stream: *mut Stream,
    irp: *mut Irp,
    urb: Steady,
    data: *mut u8,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Free,
    Filling,
    Ready,
    Reading,
}

#[derive(Clone, Copy)]
struct Room {
    state: State,
    about: Image,
}

pub struct Stream {
    below: *mut Device,
    pipe: u64,
    load: u32,
    /// All of them together, and how much each one takes up.
    images: *mut u8,
    largest: usize,
    /// Without compressing, all of them have to be of this size.
    exact: Option<usize>,
    going: [*mut Going; REQUESTS],
    /// Of what follows.
    lock: u64,
    rooms: [Room; IMAGES],
    number: u32,
    /// The camera changes it with each image.
    turn: Option<u8>,
    is_bad: bool,
    is_over: AtomicBool,
    /// The requests that have not come back.
    out: AtomicI32,
    has_news: Event,
    all_back: Event,
}

impl Stream {
    /// Starts everything. `null` if there is no memory for it.
    pub unsafe fn start(
        below: *mut Device,
        pipe: u64,
        load: u32,
        largest: usize,
        exact: Option<usize>,
    ) -> *mut Self {
        unsafe {
            let own = ExAllocatePoolWithTag(NON_PAGED, size_of::<Self>(), TAG).cast::<Self>();
            if own.is_null() {
                return null_mut();
            }
            own.write(Self {
                below,
                pipe,
                load,
                images: ExAllocatePoolWithTag(NON_PAGED, largest * IMAGES, TAG),
                largest,
                exact,
                going: [null_mut(); REQUESTS],
                lock: 0,
                rooms: [Room {
                    state: State::Free,
                    about: Image {
                        time: 0,
                        size: 0,
                        number: 0,
                    },
                }; IMAGES],
                number: 0,
                turn: None,
                is_bad: false,
                is_over: AtomicBool::new(false),
                out: AtomicI32::new(1),
                has_news: Event([0; 3]),
                all_back: Event([0; 3]),
            });
            KeInitializeEvent(&raw mut (*own).has_news, 1, 0);
            KeInitializeEvent(&raw mut (*own).all_back, 0, 0);
            let mut is_well = !(*own).images.is_null();
            for at in 0..REQUESTS {
                is_well = is_well && Self::prepare(own, at);
            }
            if !is_well {
                Self::stop(own);
                return null_mut();
            }
            for at in 0..REQUESTS {
                (*own).out.fetch_add(1, SeqCst);
                Self::send((*own).going[at]);
            }
            own
        }
    }

    unsafe fn prepare(own: *mut Self, at: usize) -> bool {
        unsafe {
            let one = ExAllocatePoolWithTag(NON_PAGED, size_of::<Going>(), TAG).cast::<Going>();
            if one.is_null() {
                return false;
            }
            one.write_bytes(0, 1);
            (*own).going[at] = one;
            (*one).stream = own;
            (*one).irp = IoAllocateIrp(*(*own).below.cast::<i8>().add(STACK_SIZE), 0);
            (*one).data = ExAllocatePoolWithTag(NON_PAGED, (*own).load as usize * PACKETS, TAG);
            !(*one).irp.is_null() && !(*one).data.is_null()
        }
    }

    unsafe fn send(one: *mut Going) {
        const STEADY: u16 = 0x0A;
        const IN_AS_SOON_AS_POSSIBLE: u32 = 1 | 2 | 4;
        unsafe {
            let own = (*one).stream;
            let load = (*own).load;
            (*one).urb = Steady {
                head: Head::new::<Steady>(STEADY),
                pipe: (*own).pipe,
                flags: IN_AS_SOON_AS_POSSIBLE,
                size: load * PACKETS as u32,
                buffer: (*one).data,
                mdl: 0,
                link: 0,
                area: [0; 8],
                start: 0,
                count: PACKETS as u32,
                errors: 0,
                packets: core::array::from_fn(|at| Packet {
                    at: at as u32 * load,
                    size: 0,
                    status: 0,
                }),
            };
            IoReuseIrp((*one).irp, 0);
            let urb = (&raw mut (*one).urb).cast();
            send_with((*own).below, (*one).irp, urb, arrived, one.cast());
        }
    }

    /// Nothing else arrives. It waits until everything has come back.
    pub unsafe fn stop(own: *mut Self) {
        const ABORT: u16 = 0x02;
        unsafe {
            Self::end(own);
            about_pipe((*own).below, ABORT, (*own).pipe);
            Self::leave(own);
            let event = (&raw mut (*own).all_back).cast();
            KeWaitForSingleObject(event, 0, 0, 0, null());
            for one in (*own).going {
                if one.is_null() {
                    continue;
                }
                if !(*one).irp.is_null() {
                    IoFreeIrp((*one).irp);
                }
                if !(*one).data.is_null() {
                    ExFreePoolWithTag((*one).data, TAG);
                }
                ExFreePoolWithTag(one.cast(), TAG);
            }
            if !(*own).images.is_null() {
                ExFreePoolWithTag((*own).images, TAG);
            }
            ExFreePoolWithTag(own.cast(), TAG);
        }
    }

    /// Whoever waits for an image does not wait any more.
    pub unsafe fn end(own: *mut Self) {
        unsafe {
            (*own).is_over.store(true, SeqCst);
            KeSetEvent(&raw mut (*own).has_news, 0, 0);
        }
    }

    unsafe fn leave(own: *mut Self) {
        unsafe {
            if (*own).out.fetch_sub(1, SeqCst) == 1 {
                KeSetEvent(&raw mut (*own).all_back, 0, 0);
            }
        }
    }

    unsafe fn image(&self, at: usize) -> *mut u8 {
        unsafe { self.images.add(at * self.largest) }
    }

    fn find(&self, state: State) -> Option<usize> {
        let all = self.rooms.iter().enumerate();
        all.filter(|(_, one)| one.state == state)
            .min_by_key(|(_, one)| one.about.number)
            .map(|(at, _)| at)
    }

    /// What has arrived in a packet. With the lock.
    unsafe fn take(&mut self, data: &[u8]) {
        const TURN: u8 = 1;
        const IS_LAST: u8 = 2;
        const IS_WRONG: u8 = 0x40;
        let (Some(&size), Some(&flags)) = (data.first(), data.get(1)) else {
            return;
        };
        let size = usize::from(size);
        if size < 2 || size > data.len() {
            self.is_bad = true;
            return;
        }
        if self.turn.is_some_and(|turn| turn != flags & TURN) {
            unsafe { self.close() };
        }
        self.turn = Some(flags & TURN);
        self.is_bad |= flags & IS_WRONG != 0;
        let data = &data[size..];
        if !data.is_empty() {
            unsafe { self.add(data) };
        }
        if flags & IS_LAST != 0 {
            unsafe { self.close() };
            // The next ones may take a while to change it.
            self.turn = None;
        }
    }

    unsafe fn add(&mut self, data: &[u8]) {
        let at = match self.find(State::Filling) {
            Some(at) => at,
            None => {
                // If nobody reads them, the oldest one is lost.
                let free = self.find(State::Free).or(self.find(State::Ready));
                let Some(at) = free else { return };
                self.number += 1;
                self.rooms[at] = Room {
                    state: State::Filling,
                    about: Image {
                        time: unsafe { KeQueryInterruptTime() },
                        size: 0,
                        number: self.number,
                    },
                };
                at
            }
        };
        let used = self.rooms[at].about.size as usize;
        if used + data.len() > self.largest {
            self.is_bad = true;
            return;
        }
        unsafe {
            let target = self.image(at).add(used);
            target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        self.rooms[at].about.size += data.len() as u32;
    }

    /// The image has ended.
    unsafe fn close(&mut self) {
        const START_OF_JPEG: [u8; 2] = [0xFF, 0xD8];
        let is_bad = core::mem::take(&mut self.is_bad);
        let Some(at) = self.find(State::Filling) else {
            return;
        };
        let size = self.rooms[at].about.size as usize;
        let is_whole = match self.exact {
            Some(exact) => size == exact,
            None => {
                let start = unsafe { self.image(at).cast::<[u8; 2]>().read() };
                size > 2 && start == START_OF_JPEG
            }
        };
        if is_bad || !is_whole {
            self.rooms[at].state = State::Free;
            return;
        }
        self.rooms[at].state = State::Ready;
        unsafe { KeSetEvent(&mut self.has_news, 0, 0) };
    }

    /// The next image, in `target`. Returns how much it takes up.
    pub unsafe fn next(own: *mut Self, target: *mut u8, room: usize) -> Result<usize, i32> {
        const SECOND: i64 = -10_000_000;
        const TOO_SMALL: i32 = 0xC000_0023_u32 as i32;
        const HEAD: usize = size_of::<Image>();
        unsafe {
            let limit = KeQueryInterruptTime() + SECOND.unsigned_abs();
            let at = loop {
                if (*own).is_over.load(SeqCst) {
                    return Err(CANCELLED);
                }
                let irql = KeAcquireSpinLockRaiseToDpc(&raw mut (*own).lock);
                let found = (*own).find(State::Ready);
                if let Some(at) = found {
                    (*own).rooms[at].state = State::Reading;
                }
                KeReleaseSpinLock(&raw mut (*own).lock, irql);
                if let Some(at) = found {
                    break at;
                }
                let now = KeQueryInterruptTime();
                if now >= limit {
                    return Err(0xC000_00B5_u32 as i32);
                }
                let left = -((limit - now) as i64);
                KeWaitForSingleObject((&raw mut (*own).has_news).cast(), 0, 0, 0, &left);
            };
            let about = (*own).rooms[at].about;
            let size = about.size as usize;
            let fits = HEAD + size <= room;
            if fits {
                target.cast::<Image>().write_unaligned(about);
                target
                    .add(HEAD)
                    .copy_from_nonoverlapping((*own).image(at), size);
            }
            let irql = KeAcquireSpinLockRaiseToDpc(&raw mut (*own).lock);
            (*own).rooms[at].state = State::Free;
            KeReleaseSpinLock(&raw mut (*own).lock, irql);
            if fits {
                Ok(HEAD + size)
            } else {
                Err(TOO_SMALL)
            }
        }
    }
}

/// Where the size of its stack is in a `DEVICE_OBJECT`.
const STACK_SIZE: usize = 0x4C;

unsafe extern "win64" fn arrived(_: *mut Device, irp: *mut Irp, one: *mut c_void) -> i32 {
    const MORE_PROCESSING_REQUIRED: i32 = 0xC000_0016_u32 as i32;
    unsafe {
        let one = one.cast::<Going>();
        let own = (*one).stream;
        let urb = &(*one).urb;
        // Those that only have packets that failed are also sent again.
        const ALL_FAILED: u32 = 0xC000_0B00;
        let is_well = (*irp).status >= 0 || urb.head.status == ALL_FAILED;
        if !is_well || (*own).is_over.load(SeqCst) {
            if !is_well {
                // Nobody is going to send anything else.
                Stream::end(own);
            }
            Stream::leave(own);
            return MORE_PROCESSING_REQUIRED;
        }
        let irql = KeAcquireSpinLockRaiseToDpc(&raw mut (*own).lock);
        for packet in &urb.packets {
            if packet.status != 0 {
                (*own).is_bad = true;
                continue;
            }
            let size = packet.size.min((*own).load) as usize;
            let start = (*one).data.add(packet.at as usize);
            (*own).take(core::slice::from_raw_parts(start, size));
        }
        KeReleaseSpinLock(&raw mut (*own).lock, irql);
        Stream::send(one);
    }
    MORE_PROCESSING_REQUIRED
}
