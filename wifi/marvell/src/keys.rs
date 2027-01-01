//! How the chip is given a key. There are two ways, and each program knows one.

use crate::orders::{action, attach};
use alloc::vec::Vec;
use wifi::station::{Key, KeyKind};
use wifi::{EVERYONE, Mac};

const TKIP: u8 = 1;
const AES: u8 = 2;
const OF_ORDERS: u8 = 4;
/// It says which key of the orders is used, without giving it.
const CHOICE: u8 = 5;

/// What each one is for. The two ways have the first ones in common.
mod mark {
    pub const FOR_ALL: u16 = 1 << 0;
    pub const FOR_ONE: u16 = 1 << 1;
    pub const IS_ON: u16 = 1 << 2;
    pub const IS_USUAL: u16 = 1 << 3;
    pub const SENDS: u16 = 1 << 4;
    pub const RECEIVES: u16 = 1 << 5;
    pub const OF_ORDERS: u16 = 1 << 10;
}

/// How it is encrypted, and the key as the chip wants it.
fn data(key: &Key) -> (u8, Vec<u8>) {
    let mut data = key.key.to_vec();
    if let Some(signing) = key.signing {
        // First that of what is sent.
        let (network, computers) = signing.split_at(8);
        data.extend(computers);
        data.extend(network);
        return (TKIP, data);
    }
    match key.kind {
        KeyKind::Management => (OF_ORDERS, data),
        _ => (AES, data),
    }
}

fn counter(key: &Key) -> [u8; 8] {
    let mut counter = [0; 8];
    counter[..6].copy_from_slice(&key.sequence);
    counter
}

fn order(piece: u16, value: &[u8]) -> Vec<u8> {
    let mut order = Vec::from(action::SET.to_le_bytes());
    attach(&mut order, piece, value);
    order
}

fn new_start(mac: Mac, number: u8, cipher: u8, marks: u16) -> Vec<u8> {
    let mut value = Vec::from(mac);
    value.extend([number, cipher]);
    value.extend(marks.to_le_bytes());
    value
}

const NEW: u16 = 0x19C;

/// In the new way. `is_first` is that there was none for everyone until now.
pub(crate) fn new(key: &Key, network: Mac, is_first: bool) -> Vec<u8> {
    const ROOM: usize = 32;
    let usual = if is_first { mark::IS_USUAL } else { 0 };
    let (cipher, data) = data(key);
    let (mac, number, marks, room) = match key.kind {
        KeyKind::Pairwise => {
            let marks = mark::FOR_ONE | mark::IS_ON | mark::SENDS | mark::RECEIVES;
            (network, 0, marks | usual, ROOM)
        }
        KeyKind::Group => {
            let marks = mark::FOR_ALL | mark::IS_ON | mark::RECEIVES;
            (EVERYONE, key.number, marks | usual, ROOM)
        }
        KeyKind::Management => {
            let marks = mark::OF_ORDERS | mark::IS_ON | mark::RECEIVES;
            (EVERYONE, key.number, marks, data.len())
        }
    };
    let mut value = new_start(mac, number, cipher, marks);
    value.extend(counter(key));
    value.extend((data.len() as u16).to_le_bytes());
    let start = value.len();
    value.extend(data);
    value.resize(start + room, 0);
    order(NEW, &value)
}

/// After that of the orders, that it is the one in use.
pub(crate) fn choose(number: u8) -> Vec<u8> {
    let marks = mark::FOR_ALL | mark::IS_ON | mark::RECEIVES;
    order(NEW, &new_start(EVERYONE, number, CHOICE, marks))
}

/// In the old way, which says neither the number nor of whom it is.
pub(crate) fn old(key: &Key) -> Vec<u8> {
    const OLD: u16 = 0x100;
    let (cipher, own) = data(key);
    let (marks, data) = match key.kind {
        KeyKind::Pairwise => (mark::FOR_ONE | mark::IS_ON, own),
        KeyKind::Group => (mark::FOR_ALL | mark::IS_ON, own),
        KeyKind::Management => {
            let data = [&counter(key)[..], &own].concat();
            (mark::OF_ORDERS | mark::IS_ON, data)
        }
    };
    let mut value = Vec::new();
    for one in [cipher.into(), marks, data.len() as u16] {
        value.extend(one.to_le_bytes());
    }
    value.extend(data);
    order(OLD, &value)
}
