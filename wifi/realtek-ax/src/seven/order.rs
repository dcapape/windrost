//! The orders for the program of one of wifi 7 that are not like those of the others: almost all are
//! longer.

use crate::card::{Card, Done};
use crate::link::{Link, Way};
use crate::names::*;
use crate::order::{Group, MAC, OTHER, bytes};
use alloc::vec::Vec;

/// From here on its program knows some of the orders in another form.
const NEWER_PROGRAM: u32 = 84 << 8;

/// One of its tables, of sixteen words, in which only some bits are changed.
struct Table {
    values: [u32; WORDS],
    which: [u32; WORDS],
}

const WORDS: usize = 16;

impl Table {
    const EMPTY: Self = Self {
        values: [0; WORDS],
        which: [0; WORDS],
    };

    fn set(&mut self, word: usize, mask: u32, value: u32) {
        self.values[word] |= value;
        self.which[word] |= mask;
    }
}

impl<L: Link> Card<L> {
    /// Whether its program knows the newer forms.
    pub fn has_newer_program(&self) -> bool {
        self.version & 0xFFFF >= NEWER_PROGRAM
    }

    /// Whether its two halves work apart.
    pub fn say_both_bands(&mut self, both: bool) -> Done<L, i32> {
        let order = [MAC, 8, H2C_FUNC_NOTIFY_DBCC];
        self.order(order, false, true, &bytes(&[both.into()]))?;
        Ok(0)
    }

    fn order_table_seven(&mut self, order: u32, done: bool, table: &Table) -> Done<L> {
        const CHANGES: u32 = 1 << 7;
        const CLASS: u32 = 5;
        let mut words = Vec::from([OTHER | CHANGES]);
        words.extend(table.values);
        words.extend(table.which);
        self.order([MAC, CLASS, order], false, done, &bytes(&words))
    }

    /// How it sends when nothing else is said.
    pub fn order_usual_seven(&mut self) -> Done<L> {
        const SPEED: u32 = 4;
        const ASKING_SPEED: u32 = 10;
        const ANSWERING: u32 = 11;
        const SAYS_WHAT_GOES: u32 = 1 << 21;
        // For each width, how long the other one needs at the end.
        const ENDS: u32 = 2 | 2 << 2 | 2 << 4 | 2 << 6 | 2 << 8;
        let says = if L::WAY == Way::Usb {
            SAYS_WHAT_GOES
        } else {
            0
        };
        let mut table = Table::EMPTY;
        table.set(0, 0xFFF7_FFFF, SPEED | says);
        table.set(1, !0, SPEED | ASKING_SPEED << 16 | SPEED << 28);
        table.set(2, !0, 0);
        table.set(3, !0, 0);
        table.set(4, 0xFFFF_DFFF, 0xFFFF << 16);
        table.set(5, 0xFFFF_7FFF, ENDS);
        table.set(6, 0x80FF_FFFF, ANSWERING << 12);
        table.set(
            7,
            0xEFFF_EFFF,
            1 | 1 << 3 | 1 << 8 | 1 << 15 | ANSWERING << 16,
        );
        table.set(8, 0xFFFF, 0);
        table.set(14, !0, 0);
        table.set(15, 0x0FFF_FFFF, 0);
        self.order_table_seven(H2C_FUNC_MAC_CCTLINFO_UD_G7, true, &table)?;

        // And the one with what each frame needs before it goes: nothing.
        let mut table = Table::EMPTY;
        table.which = [
            !0,
            !0,
            !0,
            !0,
            0xFFFF_FFE0,
            0xFFFF_FF0F,
            !0,
            !0,
            !0,
            !0,
            !0,
            !0,
            0xFFFF,
            0,
            0,
            0,
        ];
        self.order_table_seven(H2C_FUNC_MAC_DCTLINFO_UD_V2, false, &table)
    }

    /// And how it sends to a network.
    pub fn order_network_seven(&mut self, has_five: bool, number: u16) -> Done<L> {
        const NO_SLOWER: u32 = 1 << 25 | 1 << 26;
        const SLOWEST_5: u32 = 4;
        const TO_NETWORK: u32 = 1 << 31;
        let slowest = if has_five { SLOWEST_5 } else { 0 };
        let mut table = Table::EMPTY;
        table.set(0, NO_SLOWER, NO_SLOWER);
        table.set(1, 0xF << 28, slowest << 28);
        table.set(2, 1 << 6, 0);
        table.set(3, 1 << 30, 0);
        table.set(4, 7, 0);
        table.set(5, 0x3FF, 0);
        table.set(
            6,
            TO_NETWORK | 0xFFF,
            TO_NETWORK | u32::from(number & 0xFFF),
        );
        table.set(8, 1 << 1, 0);
        self.order_table_seven(H2C_FUNC_MAC_CCTLINFO_UD_G7, true, &table)
    }

    /// The network takes so many frames in a row, or none.
    pub fn order_row(&mut self, size: Option<u16>) -> Done<L> {
        const SHORT: u32 = 3;
        let kind = match size {
            Some(33..) => 0,
            _ => SHORT,
        };
        let mut table = Table::EMPTY;
        table.set(3, 7 << 12, kind << 12);
        self.order_table_seven(H2C_FUNC_MAC_CCTLINFO_UD_G7, false, &table)
    }

    pub fn order_flow_seven(&mut self) -> Done<L> {
        const WORDS: usize = 64;
        // Each one has four words: who stops, whom this is about, who sleeps, and again about whom.
        const ABOUT_STOP: usize = 4;
        const ABOUT_SLEEP: usize = 12;
        let mut words = [0; WORDS];
        words[ABOUT_STOP] = 1 << OTHER;
        words[ABOUT_SLEEP] = 1 << OTHER;
        let order = [MAC, 9, H2C_FUNC_MAC_MACID_PAUSE_SLEEP];
        self.order(order, true, false, &bytes(&words))
    }

    /// Which groups of frames it has to answer. The ones that do not change go apart.
    pub fn order_group_seven(&mut self, group: Group) -> Done<L> {
        const VALID: u32 = 1;
        const STARTS: u32 = 1 << 1;
        const OWN_KIND: u32 = 1 << 8;
        // The first ones it takes by itself.
        const ITS_OWN: u32 = 8;
        let place = u32::from(group.place) + ITS_OWN;
        let about = STARTS | u32::from(group.priority) << 4 | OTHER << 8;
        let first = match group.first {
            Some(start) => about | VALID | u32::from(start) << 20,
            None => about,
        };
        let words = [first, OWN_KIND | place << 24];
        self.order([MAC, 0xC, 1], false, true, &bytes(&words))
    }
}
