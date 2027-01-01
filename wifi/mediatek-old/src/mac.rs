//! The registers of the part that sends and receives the frames.

use crate::chip::Chip;
use crate::link::{CONFIG, Link, Way};
use crate::tables::{FIRST, PROTECTION};
use crate::{Failure, Result};
use wifi::Mac;
use wifi_card::network::Wait;

pub(crate) mod register {
    pub const DMA: u32 = 0x208;
    pub const WHO: u32 = 0x1000;
    pub const WORKS: u32 = 0x1004;
    pub const TIMES: u32 = 0x1100;
    pub const SLOTS: u32 = 0x1104;
    pub const BEACONS: u32 = 0x1114;
    pub const STATE: u32 = 0x1200;
    pub const TURNS: u32 = 0x1340;
    pub const TRIES: u32 = 0x1344;
    pub const PATIENCE: u32 = 0x1348;
    pub const FILTER: u32 = 0x1400;
    pub const ANSWERS: u32 = 0x1404;
    pub const HOLDS: u32 = 0x1608;
    pub const SENT: u32 = 0x1718;
    pub const SENT_MORE: u32 = 0x1798;
    /// Of the part that listens to the air.
    pub const AIR_BUSY: u32 = 0x2130;
    pub const AIR_RESET: u32 = 0x2010;
}

/// Of `WORKS`.
pub(crate) mod works {
    pub const SENDS: u32 = 1 << 2;
    pub const HEARS: u32 = 1 << 3;
}

/// Lets in what is for this computer and for everyone. The short frames, only when they say that others
/// are not going to be sent again.
const FILTER: u32 = 0x1_5F97;

/// Who each one is, and how it is known.
const TABLE: u32 = 0x1800;
const KINDS: u32 = 0xA800;
/// Which one of those that the chip knows is the network.
pub(crate) const NETWORK: u8 = 1;
/// The one for those that it does not know.
pub(crate) const NOBODY: u8 = 0xFF;

/// The first one it is, for the chip, of those that are guests.
const GUEST: u8 = 8;

/// Of `HOLDS` and `TURNS`: it does not speak in 40 MHz when somebody else is heard in one half.
const HOLDS_WIDE: u32 = 1 << 1;
const LISTENS_FIRST: u32 = 1 << 20;

impl<L: Link> Chip<L> {
    /// Waits until the chip answers.
    pub(crate) fn wait_for_chip(&mut self) -> Result<(), L::Error> {
        const TRIES: u32 = 500;
        for _ in 0..TRIES {
            if ![0, !0].contains(&self.link.read(register::WHO)?) {
                return Ok(());
            }
            self.link.sleep(5);
        }
        Err(Failure::Silent)
    }

    /// Waits until the memory is not moving anything.
    pub(crate) fn wait_for_dma(&mut self, milliseconds: u64) -> Result<(), L::Error> {
        const IS_BUSY: u32 = 1 << 1 | 1 << 3;
        self.link.until(register::DMA, IS_BUSY, 0, milliseconds)
    }

    /// How the registers have to be before anything else.
    pub(crate) fn prepare_mac(&mut self) -> Result<(), L::Error> {
        const RESETS: u32 = 0b11;
        const SHARED: u32 = 0x40;
        let is_usb = L::WAY == Way::Usb;
        self.wait_for_chip()?;
        if is_usb {
            self.link.write(register::DMA, 0b11 << 4)?;
        } else {
            self.link.change(register::DMA, 0b1111, 0b11 << 4)?;
            self.link.change(0x400, 0, 0x1F)?;
            self.link.change(0x400, 0x1F, 0)?;
        }
        self.link.write(0x408, 0xEFEF_3F1F)?;
        self.link.write(0x40C, 0xFEBF)?;
        for (at, value) in FIRST.into_iter().chain(PROTECTION) {
            self.link.write(at.into(), value)?;
        }
        if is_usb {
            self.link.write(0x1350, 0x1020)?;
            self.link.write(register::ANSWERS, 0x13)?;
            self.link.write(0x1018, 0x2F00)?;
            self.link.write(0x214, 0x2273)?;
            self.link.write(0x218, 0x2344)?;
            self.link.write(0x21C, 0x34AA)?;
        } else {
            self.tune_crystal()?;
        }
        self.link.change(register::WORKS, RESETS, 0)?;
        if self.is_7612() {
            // It has nobody with whom it has to share the air.
            self.link.change(SHARED, 1, 0)?;
        }
        self.link.change(0x141C, 0, 0xF000)?;
        self.link.change(0x13C0, 1 << 31, 0)?;
        if is_usb {
            self.tune_crystal()?;
        }
        Ok(())
    }

    fn tune_crystal(&mut self) -> Result<(), L::Error> {
        const TRIM: u32 = 0x7F << 8;
        const DRIVES: [u32; 2] = [0x5C1F_EE80, 0x5C1F_EED0];
        let is_usb = L::WAY == Way::Usb;
        let place = if is_usb { CONFIG } else { 0 };
        let drive = DRIVES.get(usize::from(self.fuse.crystal())).copied();
        self.link.put(place | 0x114, TRIM, self.fuse.trim())?;
        self.link.change(place | 0x118, 0, TRIM)?;
        if let Some(drive) = drive.filter(|_| !is_usb) {
            self.link.write(place | 0x11C, drive)?;
        }
        Ok(())
    }

    /// The last thing of the radio that is not its program's.
    pub(crate) fn finish_mac(&mut self) -> Result<(), L::Error> {
        const DRIVES: [u32; 2] = [0x5C1F_EE80, 0x5C1F_EED0];
        const WRITES_SIZE: u32 = 1 << 4;
        self.link.write(0x504, 0x0600_0000)?;
        self.link.write(0x50C, 0x0880_0000)?;
        self.link.sleep(5);
        self.link.write(0x504, 0)?;
        if L::WAY == Way::Pci {
            self.link.write(0x708, 0x1401)?;
            return self.link.change(0x80C, WRITES_SIZE, 0);
        }
        // An answer comes 13 µs after what it answers, not 16.
        self.link.put(register::TIMES, 0xFF << 8, 0xD)?;
        self.link.put(register::SLOTS, 0xF << 8, 1)?;
        self.link.change(0x80C, WRITES_SIZE, 0)?;
        // Not where the other ones of the crystal are: Linux writes it here too.
        match DRIVES.get(usize::from(self.fuse.crystal())) {
            Some(&drive) => self.link.write(0x11C, drive),
            None => Ok(()),
        }
    }

    /// Who it is.
    pub(crate) fn introduce(&mut self) -> Result<(), L::Error> {
        const OWN: u32 = 0x1008;
        const FAMILY: u32 = 0x1010;
        const ALL_OF_IT: u8 = 0xFF;
        /// It can be up to eight at once.
        const IS_MANY: u32 = 3 << 16 | 1 << 21;
        const WHICH_BITS: u32 = 0b111 << 18;
        const OTHERS: u32 = 0x1090;
        let [a, b, c, d, e, f] = self.mac;
        let (low, high) = (u32::from_le_bytes([a, b, c, d]), [e, f]);
        self.link.write(OWN, low)?;
        self.link
            .write(OWN + 4, u32::from_le_bytes([e, f, ALL_OF_IT, 0]))?;
        self.link.write(FAMILY, low)?;
        self.link
            .write(FAMILY + 4, u32::from(u16::from_le_bytes(high)) | IS_MANY)?;
        self.link.change(FAMILY + 4, 0, WHICH_BITS)?;
        for at in (OTHERS..).step_by(8).take(8) {
            self.link.write(at, 0)?;
            self.link.change(at + 4, 0xFFFF, 0)?;
        }
        Ok(())
    }

    /// When it is turned on, there is anything in the memory of the chip.
    pub(crate) fn forget_others(&mut self) -> Result<(), L::Error> {
        const ZEROS: [u8; 512] = [0; 512];
        const DROPS: u32 = 0x106C;
        const SPEEDS: u32 = 0x1C00;
        const SHARED_KEYS: [u32; 2] = [0xAC00, 0xB400];
        const SHARED_KINDS: [u32; 2] = [0xB000, 0xB3F0];
        if L::WAY == Way::Pci {
            self.link.write_many(DROPS, &ZEROS[..32])?;
            for at in (SPEEDS..).step_by(512).take(4) {
                self.link.write_many(at, &ZEROS)?;
            }
        }
        for at in (TABLE..).step_by(512).take(2) {
            self.link.write_many(at, &ZEROS)?;
        }
        for at in (KINDS..).step_by(512).take(2) {
            self.link.write_many(at, &ZEROS)?;
        }
        if L::WAY == Way::Pci {
            const LAST: u32 = 254;
            for which in 0..8 {
                self.link.write(KINDS + 4 * (LAST - which), which << 4)?;
            }
        }
        for at in SHARED_KEYS {
            for at in (at..).step_by(512).take(2) {
                self.link.write_many(at, &ZEROS)?;
            }
        }
        for at in SHARED_KINDS {
            self.link.write_many(at, &ZEROS[..16])?;
        }
        Ok(())
    }

    /// It does not announce any network.
    pub(crate) fn prepare_beacons(&mut self) -> Result<(), L::Error> {
        const ANNOUNCES: u32 = 1 << 16 | 1 << 19 | 1 << 20;
        const FOLLOWS: u32 = 0b11 << 17;
        const PLACES: u32 = 0x41C;
        self.link.change(register::BEACONS, ANNOUNCES, FOLLOWS)?;
        self.link.write(0x108C, 0xFFFF)?;
        let places = match L::WAY {
            Way::Usb => [[0, 25, 50, 75], [100, 0, 0, 0], [0; 4], [0; 4]],
            Way::Pci => [[0, 16, 32, 48], [64, 80, 96, 112], [0; 4], [0; 4]],
        };
        for (at, four) in (PLACES..).step_by(4).zip(places) {
            self.link.write(at, u32::from_le_bytes(four))?;
        }
        Ok(())
    }

    /// Starts to send and to hear, with everything counted from zero.
    pub(crate) fn let_go(&mut self) -> Result<(), L::Error> {
        const MOVES: u32 = 1 << 0 | 1 << 2 | 0b11 << 4;
        const WRITES_BACK: u32 = 1 << 6;
        const PATIENCE: u64 = 200;
        let counts = (0x1700..=0x1714).step_by(4);
        let rows = (0x1720..0x1740)
            .step_by(4)
            .chain((0x174C..0x176C).step_by(4));
        for at in counts.chain(rows) {
            self.link.read(at)?;
        }
        for _ in 0..16 {
            self.link.read(register::SENT)?;
        }
        self.link.write(register::WORKS, works::SENDS)?;
        self.wait_for_dma(PATIENCE)?;
        if L::WAY == Way::Pci {
            self.link.pause(50)?;
            self.link.change(register::DMA, WRITES_BACK, MOVES)?;
        }
        self.link.write(register::FILTER, FILTER)?;
        self.go_on()?;
        match L::WAY {
            Way::Usb => self.wait_for_dma(PATIENCE),
            Way::Pci => Ok(()),
        }
    }

    pub(crate) fn go_on(&mut self) -> Result<(), L::Error> {
        self.link
            .write(register::WORKS, works::SENDS | works::HEARS)
    }

    /// It neither sends nor hears until it goes on.
    pub(crate) fn hold(&mut self) -> Result<(), L::Error> {
        const LOOKS: u32 = 300;
        self.link.change(register::TURNS, LISTENS_FIRST, 0)?;
        self.link.change(register::HOLDS, HOLDS_WIDE, 0)?;
        self.link.write(register::WORKS, 0)?;
        let tries = self.link.read(register::TRIES)?;
        self.link.write(register::TRIES, tries & !0xFF)?;
        let mut is_quiet = false;
        for _ in 0..LOOKS {
            is_quiet = self.is_quiet(0b11)?;
            if is_quiet {
                break;
            }
            self.link.pause(1)?;
        }
        if !is_quiet && L::WAY == Way::Pci {
            self.reset_air()?;
        }
        self.link.write(register::TRIES, tries)
    }

    fn is_quiet(&mut self, mask: u32) -> Result<bool, L::Error> {
        let is_busy = self.link.read(register::STATE)? & mask != 0;
        Ok(!is_busy && self.link.read(register::AIR_BUSY)? == 0)
    }

    fn reset_air(&mut self) -> Result<(), L::Error> {
        for bit in [1 << 1, 1 << 0] {
            self.link.change(register::AIR_RESET, 0, bit)?;
            self.link.change(register::AIR_RESET, bit, 0)?;
        }
        Ok(())
    }

    /// By USB, nothing can be left on its way either.
    pub(crate) fn hold_all(&mut self) -> Result<(), L::Error> {
        const PORT: u32 = CONFIG | 0x9018;
        const SENDS: u32 = 1 << 31;
        const RECEIVES: u32 = 1 << 30;
        const PAGES: [u32; 2] = [0xA30, 0xA34];
        if L::WAY == Way::Pci {
            return self.hold();
        }
        let tries = self.link.read(register::TRIES)?;
        self.link.write(register::TRIES, tries & !0xFF)?;
        self.link.change(register::TURNS, LISTENS_FIRST, 0)?;
        self.link.change(register::HOLDS, HOLDS_WIDE, 0)?;
        self.wait_quietly(PORT, SENDS, 200)?;
        for _ in 0..200 {
            let is_empty = self.link.read(0x438)? == 0
                && self.link.read(PAGES[0])? & 0xFF == 0
                && self.link.read(PAGES[1])? & 0xFF00_FF00 == 0;
            if is_empty {
                break;
            }
            self.link.pause(10)?;
        }
        self.link
            .change(register::WORKS, works::SENDS | works::HEARS, 0)?;
        let mut is_quiet = false;
        for _ in 0..1000 {
            is_quiet = self.is_quiet(1)?;
            if is_quiet {
                break;
            }
            self.link.pause(10)?;
        }
        if !is_quiet {
            self.reset_air()?;
        }
        // It has to be empty several times, because what is in the air is still coming in.
        const TIMES: u32 = 10;
        let mut count = 0;
        for _ in 0..40 {
            let is_empty = self.link.read(0x430)? & 0xFF_0000 == 0
                && self.link.read(PAGES[0])? == 0
                && self.link.read(PAGES[1])? == 0;
            count += u32::from(is_empty);
            if count > TIMES {
                break;
            }
            self.link.sleep(if is_empty { 1 } else { 50 });
        }
        self.wait_quietly(register::STATE, 1 << 1, 20)?;
        self.wait_quietly(PORT, RECEIVES, 200)?;
        self.link.write(register::TRIES, tries)
    }

    /// If it does not finish, it is going to be stopped anyway.
    fn wait_quietly(&mut self, register: u32, mask: u32, time: u64) -> Result<(), L::Error> {
        match self.link.until(register, mask, 0, time) {
            Err(Failure::Silent) => Ok(()),
            result => result,
        }
    }

    /// Whose frames it answers, or nobody's.
    pub(crate) fn set_network(&mut self, mac: Option<Mac>) -> Result<(), L::Error> {
        const OF: u32 = 0x1090;
        let [a, b, c, d, e, f] = mac.unwrap_or_default();
        self.link.write(OF, u32::from_le_bytes([a, b, c, d]))?;
        self.link
            .put(OF + 4, 0xFFFF, u16::from_le_bytes([e, f]).into())?;
        let which = u32::from(NETWORK);
        let kind = match mac {
            Some(_) => u32::from(GUEST & 0b111) << 4 | u32::from(GUEST >> 3) << 11,
            None => 0,
        };
        self.link.write(KINDS + which * 4, kind)?;
        let entry = [a, b, c, d, e, f, 0, 0];
        self.link.write_many(TABLE + which * 8, &entry)
    }

    /// Whether the chip has to answer the rows of a priority.
    pub(crate) fn set_row(&mut self, priority: u8, is_on: bool) -> Result<(), L::Error> {
        const ROWS: u32 = TABLE + NETWORK as u32 * 8 + 4;
        let bit = 1 << (16 + u32::from(priority & 7));
        match is_on {
            true => self.link.change(ROWS, 0, bit),
            false => self.link.change(ROWS, bit, 0),
        }
    }

    /// How long a slot is, and how long it waits for an answer.
    pub(crate) fn set_slot(&mut self, slot: u32) -> Result<(), L::Error> {
        let before = self.link.read(register::TIMES)? >> 8 & 0xFF;
        self.link.put(register::SLOTS, 0xFF, slot)?;
        self.link.put(register::PATIENCE, 0xFF << 8, slot + before)
    }

    /// How everyone speaks in the network that it comes into.
    pub(crate) fn set_manners(&mut self, how: &Manners) -> Result<(), L::Error> {
        self.link
            .put(register::ANSWERS, 1 << 4, how.has_short_start.into())?;
        self.set_slot(how.slot)?;
        let interval = u32::from(how.interval) << 4;
        self.link.put(register::BEACONS, 0xFFFF, interval)?;

        const NOT_ALL: u16 = 1;
        const SOME_OLD: u16 = 3;
        const WIDE: u16 = 2;
        const SOME_CANNOT: u16 = 1 << 2;
        const RATE: u32 = 0xFFFF;
        const CARE: u32 = 0b11 << 16;
        const ASKS: u32 = 1 << 16;
        const WARNS: u32 = 1 << 17;
        let kind = how.protection & 0b11;
        let has_old = [NOT_ALL, SOME_OLD].contains(&kind);
        let cannot = how.protection & SOME_CANNOT != 0;
        self.link.change(0x1364, CARE, 0)?;
        let warns = if how.is_mixed { WARNS } else { 0 };
        self.link.change(0x1368, CARE, warns)?;
        for (at, rate, is_wide, is_other) in [
            (0x136C, 0x2004, false, false),
            (0x1370, 0x2084, true, false),
            (0x1374, 0x2004, false, true),
            (0x1378, 0x2084, true, true),
            // Those of 802.11ac, with 20, 40 and 80 MHz.
            (0x13E0, 0x2004, false, false),
            (0x13E4, 0x2084, true, false),
            (0x13E8, 0x2104, true, false),
        ] {
            const SLOW: u32 = 0x0003;
            let rate = if how.is_mixed { SLOW } else { rate };
            let is_protected = has_old || is_wide && kind == WIDE || is_other && cannot;
            let asks = if is_protected { ASKS } else { 0 };
            self.link.change(at, RATE | CARE, rate | asks)?;
        }
        Ok(())
    }

    /// How long each kind of traffic waits: the usual one, that of the background, that of video and
    /// that of voice.
    pub(crate) fn set_waits(&mut self, waits: [Wait; 4]) -> Result<(), L::Error> {
        const MOST: u32 = 0x220;
        const WAITS: u32 = 0x1300;
        for (queue, wait) in (0..).zip(waits) {
            let slots = u32::from(wait.slots) & 0xF;
            let [least, longest] = [wait.least, wait.longest].map(|most| {
                // How many bits it has, because they are one less than a power of two.
                (u16::BITS - most.leading_zeros()) & 0xF
            });
            let most = u32::from(wait.most) & 0xFF;
            self.link.write(
                WAITS + 4 * queue,
                longest << 16 | least << 12 | slots << 8 | most,
            )?;
            let half = 0xFFFF << (queue % 2 * 16);
            self.link
                .put(MOST + 4 * (queue / 2), half, wait.most.into())?;
            let nibble = 0xF << (queue * 4);
            self.link.put(0x214, nibble, slots)?;
            self.link.put(0x218, nibble, least)?;
            self.link.put(0x21C, nibble, longest)?;
        }
        Ok(())
    }
}

/// How a network wants its members to speak.
pub(crate) struct Manners {
    pub has_short_start: bool,
    /// There are some of 802.11b, and what is faster has to be announced.
    pub is_mixed: bool,
    pub slot: u32,
    /// How often it says that it is there.
    pub interval: u16,
    /// What it says of those that do not know 802.11n.
    pub protection: u16,
}
