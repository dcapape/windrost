//! The microphone that a driver offers, which takes the place of that of the sound card. Here there are only
//! frames that arrive; where they come from is known by the driver.

use super::enter;
use crate::sound::{self, Frame, Microphone, RATE};
use alloc::sync::Arc;
use comun::nt::Status;
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

/// What the driver gives. Its routines are called one at a time, where it is possible to wait, though not
/// for long: meanwhile nothing sounds.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Offer {
    size: u32,
    rate: u32,
    context: u64,
    start: unsafe extern "win64" fn(u64) -> Status,
    stop: unsafe extern "win64" fn(u64),
    /// Where, and how many fit. Returns how many there were since the last time.
    read: unsafe extern "win64" fn(u64, *mut Frame, u32) -> u32,
}

struct Offered {
    id: u64,
    offer: Offer,
}

// SAFETY of the three: the driver is there until it takes it away, and then it is no longer called.
impl Microphone for Offered {
    fn id(&self) -> u64 {
        self.id
    }

    fn start(&self) -> bool {
        enter(|| unsafe { (self.offer.start)(self.offer.context) })
            .ok()
            .is_ok()
    }

    fn stop(&self) {
        enter(|| unsafe { (self.offer.stop)(self.offer.context) });
    }

    fn read(&self, room: &mut [Frame]) -> usize {
        let (place, most) = (room.as_mut_ptr(), room.len() as u32);
        let count = enter(|| unsafe { (self.offer.read)(self.offer.context, place, most) });
        count.min(most) as usize
    }
}

/// There is a microphone. Returns the number by which it is known in `target`.
pub unsafe extern "win64" fn attach(offer: *const Offer, target: *mut u64) -> Status {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let offer = unsafe { *offer };
    if offer.size as usize != size_of::<Offer>() || offer.rate != RATE {
        return Status::INVALID_PARAMETER;
    }
    let id = NEXT.fetch_add(1, SeqCst);
    if !sound::add_microphone(Arc::new(Offered { id, offer })) {
        return Status::DEVICE_BUSY;
    }
    unsafe { *target = id };
    Status::SUCCESS
}

/// It is no longer there. When it returns, the driver is not called for it again.
pub extern "win64" fn detach(id: u64) {
    sound::remove_microphone(id);
}
