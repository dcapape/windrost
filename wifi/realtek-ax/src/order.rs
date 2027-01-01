//! The orders for the program of the chip: which network it is in, how it has to send to it and what
//! it has to answer on its own.

use crate::air;
use crate::card::{Card, Done};
use crate::link::{Link, Queue};
use crate::names::*;
use alloc::vec::Vec;

/// The one that it uses to know each one with whom it speaks. There is only one.
pub(crate) const OTHER: u32 = 0;
/// How many registers of a radio go in each order.
pub(crate) const RADIO_PAGE: usize = 500;

/// The network in which it is, or in which it was.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Home {
    pub own: [u8; 6],
    pub network: [u8; 6],
    /// Which one of the network this is.
    pub number: u16,
    pub is_in: bool,
}

/// With which speeds a frame can go.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(crate) struct Speeds {
    /// 1 those of 802.11b, 2 those of 802.11a/g, 4 those of 802.11n, 8 those of 802.11ac.
    pub kinds: u8,
    /// From 0: those of 802.11b, those of 802.11a/g, and those of each number of antennas.
    pub which: u64,
    /// 0 for 20 MHz, 1 for 40 and 2 for 80.
    pub width: u8,
    pub has_two: bool,
    pub has_short_pause: bool,
    pub has_correction: bool,
    /// Whether it hears the network well, from 0 to 3.
    pub start: u8,
}

/// The groups of frames that others send in a row.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Group {
    pub place: u8,
    pub priority: u8,
    /// The first one, or `None` if it has ended.
    pub first: Option<u16>,
}

/// The part of the chip that has to do each order, its class, and which one it is.
type Which = [u32; 3];
pub(crate) const MAC: u32 = 1;
pub(crate) const OUT: u32 = 2;

/// Why the addresses change, which only the newest programs want to know.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Why {
    Begins = 0,
    Changes = 3,
    ComesOrGoes = 4,
}

pub(crate) fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// A table of the program in which only some bits are changed: the values, and after them which ones
/// count.
#[derive(Default)]
struct Changes {
    values: [u32; 8],
    which: [u32; 8],
}

impl Changes {
    fn set(&mut self, word: usize, mask: u32, value: u32) {
        self.values[word - 1] |= value << mask.trailing_zeros() & mask;
        self.which[word - 1] |= mask;
    }
}

impl<L: Link> Card<L> {
    /// Sends a piece of the program, without anything else.
    pub fn send_code(&mut self, piece: &[u8]) -> Done<L> {
        let before = air::before_order(self.chip.chip_id, piece.len(), true);
        self.wire.send(Queue::Orders, &before, piece)
    }

    /// The first piece goes as an order.
    pub fn send_first(&mut self, header: &[u8]) -> Done<L> {
        self.order([MAC, 3, 0], false, false, header)
    }

    pub fn order(&mut self, which: Which, heard: bool, done: bool, content: &[u8]) -> Done<L> {
        const HEADER: usize = 8;
        const HEARD: u32 = 1 << 14;
        const DONE: u32 = 1 << 15;
        let [part, class, order] = which;
        let number = self.sequence;
        // The program wants to answer one of each four, except those of wifi 7.
        let heard = heard || number % 4 == 0 && !self.chip.is_seven();
        let is_first = which == [MAC, 3, 0];
        let mut size = (HEADER + content.len()) as u32;
        if !is_first {
            self.sequence = number.wrapping_add(1);
            size |= if heard { HEARD } else { 0 } | if done { DONE } else { 0 };
        }
        let first = part | class << 2 | order << 8 | u32::from(number) << 24;
        let mut all = bytes(&[first, size]);
        all.extend(content);
        let before = air::before_order(self.chip.chip_id, all.len(), false);
        self.wire.send(Queue::Orders, &before, &all)
    }

    /// Only later chips have it.
    pub fn init_group_users(&mut self, users: u8, start: u8, band: u8) -> Done<L> {
        let word = u32::from(users) | u32::from(start) << 12 | u32::from(band) << 24;
        self.order([MAC, 0xC, 2], false, true, &bytes(&[word]))
    }

    /// What the program can do on its own.
    pub fn order_help(&mut self) -> Done<L> {
        self.order([MAC, 9, 0x14], false, true, &[9, 0, 0, 0, 0x5E, 0, 0, 0])
    }

    pub fn order_radio(&mut self, radio: u8, page: u8, words: &[u32]) -> Done<L> {
        const FIRST: u32 = 8;
        let which = [OUT, FIRST + u32::from(radio), page.into()];
        self.order(which, false, false, &bytes(words))
    }

    /// Where its radios have been calibrated. It could be in two places in turns; here, in one.
    pub fn order_channel(&mut self) -> Done<L> {
        let own = u32::from(self.channel.channel);
        let band = self.channel.band_type;
        let words: &[u32] = match self.chip.chip_id {
            RTL8852C => &[own, 0, band, 0, own, band],
            _ => &[own, own, 0, 0, own],
        };
        self.order([OUT, 0xA, 2], false, false, &bytes(words))
    }

    fn order_table(&mut self, changes: &Changes) -> Done<L> {
        const CHANGES: u32 = 1 << 7;
        let mut words = Vec::from([OTHER | CHANGES]);
        words.extend(changes.values);
        words.extend(changes.which);
        let which = [MAC, 5, self.chip.h2c_cctl_func_id];
        self.order(which, false, true, &bytes(&words))
    }

    /// How it sends when nothing else is said.
    pub fn order_usual(&mut self) -> Done<L> {
        const BOTH: u32 = 3;
        if self.chip.is_seven() {
            return self.order_usual_seven();
        }
        let mut table = Changes::default();
        if self.chip.h2c_cctl_func_id == H2C_FUNC_MAC_CCTLINFO_UD {
            let radios = match (self.chip.rf_path_num, self.hal.antenna_tx) {
                (1, _) => 1,
                (_, 0) => BOTH,
                (_, some) => some,
            };
            table.set(5, 7 << 9, 0);
            table.set(6, 0xF << 16, radios);
            table.set(6, 3 << 20, 0);
            table.set(6, 3 << 22, u32::from(radios == BOTH));
            table.set(6, 3 << 24, 0);
            table.set(6, 3 << 26, 0);
            table.set(6, 0xF << 28, 0);
        }
        // What was sent is only told in USB.
        table.set(1, 1 << 21, u32::from(L::WAY == crate::Way::Usb));
        table.set(7, 3 << 18, 0);
        table.set(7, 0xF << 24, 0);
        self.order_table(&table)
    }

    /// And how it sends to a network.
    pub fn order_network(&mut self, has_five: bool, number: u16) -> Done<L> {
        const SLOWEST: u32 = 0;
        const SLOWEST_5: u32 = 4;
        if self.chip.is_seven() {
            return self.order_network_seven(has_five, number);
        }
        let mut table = Changes::default();
        table.set(1, 1 << 25, 1);
        table.set(1, 1 << 26, 1);
        table.set(2, 0xF << 28, if has_five { SLOWEST_5 } else { SLOWEST });
        table.set(2, 1 << 11, 0);
        table.set(3, 1 << 6, 0);
        table.set(7, 1 << 17, 1);
        table.set(5, 7, 0);
        if self.chip.h2c_cctl_func_id == H2C_FUNC_MAC_CCTLINFO_UD {
            table.set(7, 3 << 20, 0);
            table.set(7, 3 << 22, 0);
            table.set(7, 3 << 30, 0);
            table.set(8, 3 << 28, 0);
        } else {
            table.set(7, 0xFF, 0);
        }
        self.order_table(&table)
    }

    /// It is a station, or it no longer is.
    pub fn order_role(&mut self, is_one: bool) -> Done<L> {
        const REMOVE: u32 = 1;
        const STATION: u32 = 1;
        let change = if is_one { 0 } else { REMOVE };
        let word = OTHER | change << 10 | STATION << 13;
        self.order([MAC, 8, 4], false, true, &bytes(&[word]))
    }

    pub fn order_joined(&mut self, home: &Home) -> Done<L> {
        const LEFT: u32 = 1 << 8;
        const IN_NETWORK: u32 = 2 << 24;
        const STATION: u32 = 1 << 26;
        // In those of wifi 7, that there is only one link, and how long it would take to change.
        const ONE_LINK: u32 = 1 << 12 | 4 << 16 | 5 << 19;
        let state = if home.is_in { IN_NETWORK } else { LEFT };
        let words = [OTHER | state | STATION, OTHER << 4 | ONE_LINK, 0];
        let count = if self.chip.is_seven() { words.len() } else { 1 };
        self.order([MAC, 8, 0], false, true, &bytes(&words[..count]))
    }

    /// Lets the queues for the network go.
    pub fn order_flow(&mut self) -> Done<L> {
        const GROUPS: usize = 8;
        if self.chip.is_seven() {
            return self.order_flow_seven();
        }
        let mut words = [0; GROUPS];
        words[GROUPS / 2] = 1 << OTHER;
        self.order([MAC, 9, 8], true, false, &bytes(&words))
    }

    /// Which addresses it has to answer.
    pub fn order_addresses(&mut self, home: &Home, why: Why) -> Done<L> {
        const SIZE: u32 = 0x40;
        const SMALL_SIZE: u32 = 0x20;
        const NETWORK_SIZE: u32 = 8;
        const VALID: u32 = 1;
        const ALL_BYTES: u32 = 0x3F << 2;
        const IN_NETWORK: u32 = 2;
        let (own, network) = (home.own, home.network);
        let sum = |address: [u8; 6]| u32::from(address.into_iter().fold(0, |sum, byte| sum ^ byte));
        let size = match self.chip.chip_id {
            RTL8852C | RTL8922A => SMALL_SIZE,
            _ => SIZE,
        };
        let state = if home.is_in { IN_NETWORK } else { 0 };
        let number = if home.is_in { home.number & 0xFFF } else { 0 };
        let words = [
            0,
            size << 16,
            VALID | state << 1 | sum(own) << 16 | sum(network) << 24,
            0,
            u32::from_le_bytes([own[0], own[1], own[2], own[3]]),
            u32::from_le_bytes([own[4], own[5], network[0], network[1]]),
            u32::from_le_bytes([network[2], network[3], network[4], network[5]]),
            0,
            OTHER,
            number.into(),
            0,
            0,
            NETWORK_SIZE << 16,
            VALID | ALL_BYTES | u32::from_le_bytes([0, 0, network[0], network[1]]),
            u32::from_le_bytes([network[2], network[3], network[4], network[5]]),
            why as u32,
        ];
        let says_why = self.chip.is_seven() && self.has_newer_program();
        let count = words.len() - usize::from(!says_why);
        self.order([MAC, 6, 0], false, true, &bytes(&words[..count]))
    }

    /// Among which speeds it has to choose.
    /// `is_new` is to begin again with the speed that it is told, and not with the one that it uses.
    pub fn order_speeds(&mut self, speeds: &Speeds, is_new: bool) -> Done<L> {
        let flag = |is: bool, bit: u32| u32::from(is) << bit;
        let first = u32::from(speeds.kinds) << 1
            | u32::from(speeds.width) << 6
            | OTHER << 8
            | u32::from(speeds.start) << 18
            | flag(speeds.has_short_pause, 21)
            | flag(speeds.has_correction, 22)
            | flag(speeds.has_two, 24)
            | flag(is_new, 20);
        let which = speeds.which;
        // Those of wifi 7 have three bits more: the kinds and the width go twice.
        let mut words = [
            first,
            which as u32,
            (which >> 32) as u32 & 0x7FFF_FFFF,
            0,
            0,
            0,
        ];
        let mut count = 4;
        if self.chip.is_seven() {
            words[3] = self.channel.band_type << 29;
            words[4] = u32::from(speeds.kinds) | u32::from(speeds.width) << 8;
            count = words.len();
        }
        self.order([OUT, 1, 0], false, false, &bytes(&words[..count]))
    }

    /// How long each kind of traffic waits before it speaks: 0 the usual one, 1 the background, 2 video
    /// and 3 voice.
    pub fn order_waits(&mut self, kind: u32, value: u32) -> Done<L> {
        let which = kind << 5;
        let order = [MAC, 9, H2C_FUNC_USR_EDCA];
        self.order(order, false, true, &bytes(&[which, value]))
    }

    /// Which groups of frames it has to answer.
    pub fn order_group(&mut self, group: Group) -> Done<L> {
        const VALID: u32 = 1;
        const STARTS: u32 = 1 << 1;
        const OWN_KIND: u32 = 1 << 8;
        if self.chip.is_seven() {
            return self.order_group_seven(group);
        }
        let place = u32::from(group.place);
        // One of the chips has the ones that do not change apart.
        let is_extended = self.chip.bacam_ver == RTW89_BACAM_V0_EXT;
        let mut first = OTHER << 8;
        if !is_extended {
            first |= place << 2;
        }
        let second = match (is_extended, group.first) {
            (true, Some(_)) => OWN_KIND | place << 28,
            (true, None) => place << 28,
            _ => 0,
        };
        if let Some(start) = group.first {
            first |= VALID | STARTS | u32::from(group.priority) << 4 | u32::from(start) << 20;
        }
        self.order([MAC, 0xC, 0], false, true, &bytes(&[first, second]))
    }
}
