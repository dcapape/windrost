//! What is done with them before they can be used.

use super::firmware;
use crate::chip::Chip;
use crate::link::Link;
use crate::mac::{BEACONS, WITH_BEACONS, WITHOUT_ITS_CLOCK};
use crate::start::Step;
use crate::tables::{rtl8812a, rtl8821a};
use crate::watch::ANSWERS;
use crate::{Failure, Model, Result};
use wifi_card::wide::Width;

/// In its memory everything goes in pages, and each one says which one comes next.
const PAGES: u16 = 256;

mod register {
    pub const WORKS: u16 = 0x100;
    pub const QUEUES: u16 = 0x10C;
    pub const RECEIVED: u16 = 0x114;
    pub const NEXT: u16 = 0x1E0;
    pub const SHARES: u16 = 0x200;
    pub const PREPARES: u16 = 0x208;
    pub const SENDING: u16 = 0x420;
}

impl<L: Link> Chip<L> {
    /// What has to be known of it before anything else.
    pub(crate) fn ask_older(&mut self, file: &[u8]) -> Result<(), L::Error> {
        let program = firmware::read(self.model, file)?;
        self.step = Step::Open;
        self.link.restart()?;
        self.turn_on_to_ask()?;
        self.step = Step::Code;
        self.load_older(program)?;
        self.step = Step::FindOut;
        self.fuse = self.read_fuse()?;
        self.turn_off_after_asking()
    }

    pub(crate) fn prepare_older(&mut self, file: &[u8]) -> Result<(), L::Error> {
        let program = firmware::read(self.model, file)?;
        self.step = Step::Open;
        self.link.restart()?;
        if self.model == Model::Rtl8821a {
            const HAS_BLUETOOTH: u32 = 1 << 18;
            self.fuse.has_bluetooth = self.link.read(0x68)? & HAS_BLUETOOTH != 0;
        }
        self.radios = self.fuse.antennas;
        self.turn_off_older()?;
        self.turn_on_older()?;
        self.join_pages()?;
        const DROPS_THE_WRONG: u32 = 1 << 9;
        self.link.change(0x20C, 0, DROPS_THE_WRONG)?;
        self.step = Step::Code;
        self.load_older(program)?;
        self.step = Step::Prepare;
        self.link.write_byte(0x1CC, 0xF)?;
        self.load_mac(match self.model {
            Model::Rtl8812a => rtl8812a::MAC,
            _ => rtl8821a::MAC,
        })?;
        self.share_pages()?;
        self.choose_ways()?;
        self.set_older_times()?;
        self.set_older_rows()?;
        self.step = Step::Radio;
        self.prepare_older_radio()?;
        self.finish_older()
    }

    /// From here on it is not for the queues.
    fn boundary(&self) -> u16 {
        PAGES - self.model.traits().kept
    }

    fn join_pages(&mut self) -> Result<(), L::Error> {
        const LAST: u16 = 0xFF;
        let boundary = self.boundary();
        for page in 0..PAGES {
            let next = match page + 1 {
                PAGES => boundary,
                next if next == boundary => LAST,
                next => next,
            };
            self.join_page(page, next)?;
        }
        Ok(())
    }

    fn join_page(&mut self, page: u16, next: u16) -> Result<(), L::Error> {
        const WRITES: u32 = 1 << 30;
        const IS_BUSY: u32 = 0b11 << 30;
        const TRIES: u32 = 20;
        let order = WRITES | u32::from(page) << 8 | u32::from(next);
        self.link.write(register::NEXT, order)?;
        for _ in 0..TRIES {
            if self.link.read(register::NEXT)? & IS_BUSY == 0 {
                return Ok(());
            }
        }
        Err(Failure::Silent)
    }

    pub(crate) fn share_pages(&mut self) -> Result<(), L::Error> {
        const APART: u16 = 1;
        const APPLIES: u32 = 1 << 31;
        let boundary = self.boundary();
        let [high, low, normal, extra] = self.model.traits().shares;
        let is_same = !self.model.is_older();
        let has = |outputs: usize| is_same || self.link.outputs() > outputs;
        let low = if has(2) { low } else { 0 };
        let extra = if has(3) { extra } else { 0 };
        let common = boundary - high - low - normal - extra - APART;
        let word = |one: u16, at: u32| u32::from(one) << at;
        self.link
            .write(register::SHARES + 0x14, word(normal, 0) | word(extra, 16))?;
        let shares = word(high, 0) | word(low, 8) | word(common, 16);
        self.link.write(register::SHARES, shares | APPLIES)?;
        for at in [
            0x424,
            0x425,
            0x45D,
            register::RECEIVED,
            register::PREPARES + 1,
        ] {
            self.link.write_byte(at, boundary as u8)?;
        }
        Ok(())
    }

    /// Through which way each kind of traffic goes. It has to be the same as in `usb.rs`.
    fn choose_ways(&mut self) -> Result<(), L::Error> {
        const EXTRA: u16 = 0;
        const LOW: u16 = 1;
        const NORMAL: u16 = 2;
        const HIGH: u16 = 3;
        // Voice, video, the usual, the background, the management, and the rest.
        let ways = match self.link.outputs() {
            2 => [HIGH, HIGH, NORMAL, NORMAL, HIGH, HIGH],
            3 => [HIGH, NORMAL, LOW, LOW, HIGH, HIGH],
            4 => [NORMAL, NORMAL, LOW, LOW, EXTRA, HIGH],
            _ => return Err(Failure::Nonsense),
        };
        let joined = ways.iter().rev().fold(0, |all, way| all << 2 | way);
        self.link
            .change_half(register::QUEUES, !0b111, joined << 4)?;
        if self.link.outputs() == 4 {
            self.link.write_byte(0x5A7, 0xFF)?;
        }
        // How it says what has arrived.
        const FOR_PROGRAM: u32 = 128;
        const UNITS: u8 = 4;
        let received = self.model.traits().received - FOR_PROGRAM - 1;
        self.link
            .write_half(register::RECEIVED + 2, received as u16)?;
        if self.model == Model::Rtl8812a {
            const PAGES_OF_512: u8 = 3 << 4;
            self.link.write_byte(0x104, PAGES_OF_512)?;
        }
        self.link.write_byte(0x60F, UNITS)
    }

    fn set_older_times(&mut self) -> Result<(), L::Error> {
        const MICROSECOND: u8 = 80;
        const WAIT: u16 = 0x100A;
        let link = &mut self.link;
        link.write(0xB0, 0)?;
        link.write(0xB8, 0)?;
        link.put(register::WORKS, 0b11 << 16, 2)?;
        // Which kinds it lets in.
        link.write_half(0x6A0, 0xFFFF)?;
        link.write_half(0x6A2, 0x0400)?;
        link.write_half(0x6A4, 0xFFFF)?;
        link.write(0x620, !0)?;
        link.write(0x624, !0)?;
        link.put(ANSWERS, 0xF_FFFF, 0xF_FFF1)?;
        link.write_half(0x42A, 0x3030)?;
        for at in [0x428, 0x63A, 0x514, 0x516] {
            link.write_half(at, WAIT)?;
        }
        for (at, value) in [
            (0x508, 0x005E_A42B),
            (0x50C, 0x0000_A44F),
            (0x504, 0x005E_A324),
            (0x500, 0x002F_A226),
        ] {
            link.write(at, value)?;
        }
        link.write_byte(0x55C, MICROSECOND)?;
        link.write_byte(0x638, MICROSECOND)?;
        link.change_byte(register::SENDING, 0, 1 << 7)?;
        link.write_byte(0x640, 0x80)?;
        // How many things in each transfer.
        if self.model == Model::Rtl8821a {
            const TOGETHER: u8 = 6;
            link.put(register::PREPARES, 0xF0, TOGETHER.into())?;
            link.write_byte(0x228, TOGETHER << 1)?;
        } else {
            link.put(register::PREPARES, 0xF0, 1)?;
        }
        let beacons = match self.fuse.has_bluetooth {
            true => WITH_BEACONS,
            false => 0,
        };
        let how = [WITHOUT_ITS_CLOCK | beacons, WITHOUT_ITS_CLOCK];
        link.write_half(BEACONS, u16::from_le_bytes(how))?;
        link.put(0x540, 0xF_FFFF, 0x6404)?;
        link.write_byte(0x558, 5)?;
        link.write_byte(0x559, 2)?;
        link.write_half(0x510, 0x4413)?;
        link.write_byte(0x55D, 0xFF)?;
        link.open()
    }

    /// How long the frames that go in a row can be, and with which speeds they are tried again.
    fn set_older_rows(&mut self) -> Result<(), L::Error> {
        const MICROSECOND: u8 = 80;
        let is_smaller = self.model == Model::Rtl8821a;
        let link = &mut self.link;
        link.write_byte(0xF050, 1)?;
        link.write_half(0x288, 0x7400)?;
        link.write_byte(0x289, 0xF5)?;
        link.write_byte(0x456, if is_smaller { 0x5E } else { 0x70 })?;
        link.write(0x458, !0)?;
        link.write_byte(0x55C, MICROSECOND)?;
        link.write_byte(0x638, MICROSECOND)?;
        if link.is_super() {
            link.change_byte(0xF008, 0b11 << 3, 0)?;
        }
        link.change_byte(0x4C7, 0, 1 << 7)?;
        link.write_byte(0x60C, 0x18)?;
        link.write_byte(0x512, 0)?;
        link.write_half(0x4CA, 0x1F1F)?;
        if is_smaller {
            link.write_byte(register::SENDING, 0x80)?;
            link.write(0x460, 0x0308_7777)?;
        } else {
            link.change_byte(register::SENDING, 1 << 7, 0)?;
        }
        link.change_byte(0x1C, 0, 0b11 << 5)?;
        for (at, value) in [
            (0x444, 0x0000_0010),
            (0x448, 0xFFFF_F000),
            (0x44C, 0x0000_0010),
            (0x450, 0x003F_F000),
            (0x48C, 0x0000_0015),
            (0x490, 0x003F_F000),
            (0x494, 0x0000_0015),
            (0x498, 0xFFCF_F000),
        ] {
            link.write(at, value)?;
        }
        const SENDS_AND_RECEIVES: u8 = 0b11 << 6;
        link.change_byte(register::WORKS, 0, SENDS_AND_RECEIVES)
    }

    fn finish_older(&mut self) -> Result<(), L::Error> {
        const FORGETS_KEYS: u32 = 0b11 << 30;
        let link = &mut self.link;
        link.write(0x670, FORGETS_KEYS)?;
        link.write_byte(0x423, 0xFF)?;
        link.write(0x4CC, 0x0201_FFFF)?;
        link.write_byte(0x652, 0)?;
        link.change_byte(0x40, 1 << 5, 0)?;
        self.watch.start(self.link.get(0xC50, 0x7F)? as u8);
        self.forget_warmth()?;
        let link = &mut self.link;
        link.change_byte(0x4C6, 1 << 3, 0)?;
        link.write_byte(register::SENDING + 1, 0x0F)?;
        link.write_byte(0x2BF, 1)?;
        link.write_half(0x4F0, 0x3DF0)?;
        link.write_byte(0x70, 0)?;
        link.write_byte(0x3E, 0)?;
        link.write_byte(0xFE58, 0)?;
        link.change(register::SENDING, 0, 1 << 12)?;
        const IS_HIGH: u32 = 1 << 16;
        self.older.is_high = link.read(0x804)? & IS_HIGH != 0;
        Ok(())
    }

    /// How much goes in a row at most, given what the network takes.
    pub(crate) fn limit_older_rows(&mut self, limits: u8) -> Result<(), L::Error> {
        const IS_SINGLE: u32 = 1 << 31;
        let most = (8192 << (limits & 0b11)) - 1;
        self.link.write(0x458, IS_SINGLE | most)
    }

    /// Its antennas, how wide its channel can be, and whether it may speak 802.11ac.
    pub(crate) fn read_antennas(&mut self) -> Result<(u8, Width, bool), L::Error> {
        const ANTENNAS: [u16; 2] = [1019, 1018];
        const KINDS: [u16; 2] = [1021, 1020];
        if self.model == Model::Rtl8821a {
            return Ok((1, Width::Eighty, true));
        }
        let mut antennas = 0;
        for at in ANTENNAS {
            let byte = self.read_written(at)?.unwrap_or(0xFF);
            antennas = match byte >> 5 {
                0 => byte >> 1 & 0b111,
                some => some,
            };
            if antennas != 0 {
                break;
            }
        }
        let mut kind = 0;
        for at in KINDS {
            kind = self.read_written(at)?.unwrap_or(0xFF) >> 2 & 0b11;
            if kind != 0 {
                break;
            }
        }
        Ok(match (antennas, kind) {
            (1, _) => (1, Width::Eighty, true),
            (2, 2) => (2, Width::Forty, false),
            _ => (2, Width::Eighty, true),
        })
    }
}
