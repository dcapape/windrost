//! How the coprocessor is given to windrost as a microphone (`kernel/src/driver/microphone.rs`).

use crate::acp::{Bus, Chip, Failure, Raw, SIZE};
use crate::ntoskrnl::*;

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    // Only windrost has these.
    #[allow(improper_ctypes, reason = "the context is only for us")]
    fn WindrostAttachMicrophone(offer: *const Offer, id: *mut u64) -> i32;
    fn WindrostDetachMicrophone(id: u64);
}

#[repr(C)]
struct Offer {
    size: u32,
    rate: u32,
    context: u64,
    start: unsafe extern "win64" fn(u64) -> i32,
    stop: unsafe extern "win64" fn(u64),
    read: unsafe extern "win64" fn(u64, *mut [i16; 2], u32) -> u32,
}

/// The coprocessor, and the memory that it goes round.
pub struct Recorder<B: Bus> {
    pub chip: Chip<B>,
    pub data: *const Raw,
}

unsafe extern "win64" fn start<B: Bus>(own: u64) -> i32 {
    let own = unsafe { &mut *(own as *mut Recorder<B>) };
    match own.chip.start() {
        Ok(()) => SUCCESS,
        Err(failure) => {
            say(failure);
            DEVICE_NOT_READY
        }
    }
}

unsafe extern "win64" fn stop<B: Bus>(own: u64) {
    unsafe { (*(own as *mut Recorder<B>)).chip.stop() };
}

unsafe extern "win64" fn read<B: Bus>(own: u64, room: *mut [i16; 2], most: u32) -> u32 {
    const FRAME: usize = size_of::<Raw>();
    let own = unsafe { &mut *(own as *mut Recorder<B>) };
    let (start, size) = own.chip.take(most as usize * FRAME);
    let (first, count) = (start / FRAME, size / FRAME);
    for index in 0..count {
        unsafe {
            let frame = own.data.add((first + index) % (SIZE / FRAME));
            let sides = frame.read_volatile().map(|side| (side >> 16) as i16);
            room.add(index).write(sides);
        }
    }
    count as u32
}

pub fn say(failure: Failure) {
    let what = match failure {
        Failure::Power => c"amd_microphone: it does not turn on\n",
        Failure::Reset => c"amd_microphone: it does not start again\n",
        Failure::Copy => c"amd_microphone: it does not record\n",
    };
    unsafe { DbgPrint(what.as_ptr()) };
}

/// Returns its number, or the error.
///
/// # Safety
///
/// It has to be there until `let_go`.
pub unsafe fn offer<B: Bus>(own: *mut Recorder<B>) -> Result<u64, i32> {
    let offer = Offer {
        size: size_of::<Offer>() as u32,
        rate: 48_000,
        context: own as u64,
        start: start::<B>,
        stop: stop::<B>,
        read: read::<B>,
    };
    let mut id = 0;
    match unsafe { WindrostAttachMicrophone(&offer, &mut id) } {
        0.. => Ok(id),
        status => Err(status),
    }
}

pub fn let_go(id: u64) {
    unsafe { WindrostDetachMicrophone(id) };
}
