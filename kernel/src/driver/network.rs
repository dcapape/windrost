//! The card that a driver offers to the network. Drivers do it through `ndis.sys`, which is the one
//! that talks to them: here there are only frames that come and go. There is one at most, because the
//! network only uses one, and it is not taken if the kernel already drives another.

use super::{enter, threads};
use crate::net::{self, Mac, Nic, Owner};
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use comun::nt::{Status, Traffic};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

/// Frames that can wait for the network. The following ones are lost.
const QUEUE: usize = 1024;
/// Larger than any of those of a cable.
const LARGEST: usize = 64 * 1024;

/// What the driver gives.
#[repr(C)]
pub struct Card {
    size: u32,
    mac: [u8; 6],
    is_up: u8,
    context: u64,
    /// It returns when the frame is no longer needed.
    send: unsafe extern "win64" fn(u64, *const u8, u32),
}

/// Where a part of a frame is.
#[repr(C)]
pub struct Piece {
    address: *const u8,
    size: u64,
}

static RECEIVED: SpinLock<VecDeque<Vec<u8>>> = SpinLock::new(VecDeque::new());
/// Only one can be there.
static HAS_CARD: AtomicBool = AtomicBool::new(false);
static IS_UP: AtomicBool = AtomicBool::new(false);
/// What the network has been told, which takes a while to know it.
static WAS_UP: AtomicBool = AtomicBool::new(false);
/// Frames received and sent, and their bytes.
static TRAFFIC: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn count(what: usize, size: usize) {
    TRAFFIC[what].fetch_add(1, SeqCst);
    TRAFFIC[what + 1].fetch_add(size as u64, SeqCst);
}

/// The card, as the network sees it.
struct Offered {
    mac: Mac,
    context: u64,
    send: unsafe extern "win64" fn(u64, *const u8, u32),
}

impl Nic for Offered {
    fn mac(&self) -> Mac {
        self.mac
    }

    fn traffic(&self) -> Traffic {
        let [received, received_bytes, sent, sent_bytes] =
            core::array::from_fn(|at| TRAFFIC[at].load(SeqCst));
        Traffic {
            received,
            received_bytes,
            sent,
            sent_bytes,
        }
    }

    fn receive(&mut self, target: &mut Vec<u8>) -> bool {
        let Some(frame) = RECEIVED.lock().pop_front() else {
            return false;
        };
        *target = frame;
        true
    }

    fn send(&mut self, frame: &[u8]) {
        if !IS_UP.load(SeqCst) {
            return;
        }
        count(2, frame.len());
        // SAFETY: whoever has offered it waits in `detach` until nobody is here.
        enter(|| unsafe { (self.send)(self.context, frame.as_ptr(), frame.len() as u32) });
    }

    fn rearm(&mut self) -> bool {
        RECEIVED.lock().is_empty()
    }

    fn is_of_driver(&self) -> bool {
        true
    }

    fn is_up(&self) -> bool {
        IS_UP.load(SeqCst)
    }
}

/// A card of a driver is ready. Without a cable, `is_up` is zero until it is connected.
pub unsafe extern "win64" fn attach(card: *const Card) -> Status {
    let card = unsafe { &*card };
    if card.size as usize != size_of::<Card>() {
        return Status::INVALID_PARAMETER;
    }
    if HAS_CARD.swap(true, SeqCst) {
        return Status::DEVICE_BUSY;
    }
    RECEIVED.lock().clear();
    TRAFFIC.iter().for_each(|one| one.store(0, SeqCst));
    let is_up = card.is_up != 0;
    IS_UP.store(is_up, SeqCst);
    WAS_UP.store(is_up, SeqCst);
    let offered = Offered {
        mac: card.mac,
        context: card.context,
        send: card.send,
    };
    if !net::attach(Box::new(offered)) {
        HAS_CARD.store(false, SeqCst);
        return Status::DEVICE_BUSY;
    }
    net::link_changed(Owner::Driver, is_up);
    Status::SUCCESS
}

/// It goes away. When it returns, nothing else is sent.
pub extern "win64" fn detach() {
    IS_UP.store(false, SeqCst);
    net::detach(Owner::Driver);
    RECEIVED.lock().clear();
    HAS_CARD.store(false, SeqCst);
}

/// A frame has arrived, in several pieces. It can be called from a DPC.
pub unsafe extern "win64" fn receive(pieces: *const Piece, number: u32) {
    let pieces = unsafe { core::slice::from_raw_parts(pieces, number as usize) };
    let size = pieces
        .iter()
        .fold(0usize, |all, one| all.saturating_add(one.size as usize));
    if size > LARGEST || !HAS_CARD.load(SeqCst) || RECEIVED.lock().len() >= QUEUE {
        return;
    }
    let mut frame = Vec::new();
    if frame.try_reserve_exact(size).is_err() {
        return;
    }
    for piece in pieces {
        // SAFETY: the driver says that it is there.
        let part = unsafe { core::slice::from_raw_parts(piece.address, piece.size as usize) };
        frame.extend_from_slice(part);
    }
    count(0, size);
    RECEIVED.lock().push_back(frame);
    net::look_now();
}

/// The cable has been connected, or disconnected. It can be called from a DPC, or while it sends.
pub extern "win64" fn change_link(is_up: u8) {
    if !HAS_CARD.load(SeqCst) || IS_UP.swap(is_up != 0, SeqCst) == (is_up != 0) {
        return;
    }
    threads::ENDS.push(Box::new(|| {
        let is_up = IS_UP.load(SeqCst);
        if WAS_UP.swap(is_up, SeqCst) != is_up {
            net::link_changed(Owner::Driver, is_up);
        }
    }));
}
