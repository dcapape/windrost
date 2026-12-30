//! What each protocol has handled since boot, apart for IPv4 and IPv6.

use alloc::boxed::Box;
use comun::nt::{NetworkCounters, counter};
use core::array;
use core::net::IpAddr;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

static ALL: [[AtomicU64; counter::COUNT]; 2] =
    [const { [const { AtomicU64::new(0) }; counter::COUNT] }; 2];
/// The ICMP messages of each type: for each version, those received and those sent.
static MESSAGES: [[[AtomicU32; 256]; 2]; 2] =
    [const { [const { [const { AtomicU32::new(0) }; 256] }; 2] }; 2];

/// `which` is one of `counter`. The address only says which version it is.
pub fn add(address: IpAddr, which: usize) {
    add_long(address.is_ipv6(), which);
}

pub fn add_long(is_long: bool, which: usize) {
    ALL[is_long as usize][which].fetch_add(1, Relaxed);
}

pub fn add_message(address: IpAddr, is_sent: bool, kind: u8) {
    MESSAGES[address.is_ipv6() as usize][is_sent as usize][kind as usize].fetch_add(1, Relaxed);
}

pub fn read() -> Box<NetworkCounters> {
    Box::new(NetworkCounters {
        all: array::from_fn(|long| array::from_fn(|which| ALL[long][which].load(Relaxed))),
        messages: array::from_fn(|long| {
            let of = |way: usize| array::from_fn(|kind| MESSAGES[long][way][kind].load(Relaxed));
            array::from_fn(of)
        }),
    })
}
