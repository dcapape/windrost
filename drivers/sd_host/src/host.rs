//! The controller and the card, by the public specifications of the SD Association: SD Host Controller
//! Simplified Specification and Physical Layer Simplified Specification. It does not use interrupts: whoever
//! asks for something waits for it.

use crate::ntoskrnl::*;

pub const SECTOR: usize = 512;
/// What fits in `data`, which is the most that the kernel asks for at once.
pub const MOST: usize = 256 * SECTOR;

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn KeStallExecutionProcessor(microseconds: u32);
}

mod register {
    pub const BLOCK_SIZE: usize = 0x04;
    pub const BLOCK_COUNT: usize = 0x06;
    pub const ARGUMENT: usize = 0x08;
    /// The way of the transfer and the command, together: writing them starts it.
    pub const COMMAND: usize = 0x0C;
    pub const RESPONSE: usize = 0x10;
    pub const DATA: usize = 0x20;
    pub const PRESENT: usize = 0x24;
    pub const CONTROL: usize = 0x28;
    pub const POWER: usize = 0x29;
    pub const CLOCK: usize = 0x2C;
    pub const PATIENCE: usize = 0x2E;
    pub const RESET: usize = 0x2F;
    /// What has happened and, in the upper half, what has gone wrong.
    pub const STATUS: usize = 0x30;
    pub const STATUS_ENABLE: usize = 0x34;
    pub const SIGNAL_ENABLE: usize = 0x38;
    pub const ABILITIES: usize = 0x40;
    pub const TABLE: usize = 0x58;
    pub const VERSION: usize = 0xFE;
}

mod status {
    pub const COMMAND_DONE: u32 = 1 << 0;
    pub const TRANSFER_DONE: u32 = 1 << 1;
    pub const CAN_WRITE: u32 = 1 << 4;
    pub const CAN_READ: u32 = 1 << 5;
    pub const REMOVED: u32 = 1 << 7;
    pub const ERRORS: u32 = 0xFFFF_0000;
    pub const COMMAND_TIMEOUT: u32 = 1 << 16;
}

mod present {
    pub const COMMAND_BUSY: u32 = 1 << 0;
    pub const DATA_BUSY: u32 = 1 << 1;
    pub const INSERTED: u32 = 1 << 16;
    pub const STABLE: u32 = 1 << 17;
    pub const CAN_WRITE: u32 = 1 << 19;
}

mod reset {
    pub const ALL: u8 = 1;
    pub const LINES: u8 = 2 | 4;
}

/// What the card answers, as the register of the command says it.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Nothing = 0x00,
    /// 136 bits.
    Long = 0x09,
    /// Without a checksum.
    Plain = 0x02,
    Short = 0x1A,
    /// The card may go on working afterwards.
    Busy = 0x1B,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Failure {
    /// The card does not answer.
    Silent,
    /// The controller says that something has gone wrong: its bits.
    Wrong(u32),
    Gone,
    /// It is not something that can be used.
    Strange,
}

type Result<T = ()> = core::result::Result<T, Failure>;

#[derive(Clone, Copy, PartialEq)]
enum Way {
    In,
    Out,
}

/// Memory that the controller also reaches: the data, and behind it the table that says where it is.
#[derive(Clone, Copy)]
pub struct Common {
    pub data: *mut u8,
    pub place: u64,
}

impl Common {
    pub const SIZE: usize = MOST + 4096;
}

#[derive(Clone, Copy)]
pub struct Card {
    pub sectors: u64,
    pub can_write: bool,
    /// It counts in sectors, and not in bytes.
    counts_sectors: bool,
    /// How it is called, where the commands want it.
    address: u32,
}

pub struct Host {
    registers: *mut u8,
    common: Common,
    /// The controller moves the data on its own (ADMA2).
    moves: bool,
    /// Of its clock, in kHz.
    base: u32,
    abilities: u32,
    version: u8,
}

fn sleep(milliseconds: i64) {
    let time = -milliseconds * 10_000;
    unsafe { KeDelayExecutionThread(0, 0, &time) };
}

impl Host {
    /// # Safety
    ///
    /// The registers and the memory last for as long as it does.
    pub unsafe fn new(registers: *mut u8, common: Common) -> Self {
        let mut own = Self {
            registers,
            common,
            moves: false,
            base: 0,
            abilities: 0,
            version: 0,
        };
        own.version = own.read_short(register::VERSION) as u8;
        own.abilities = own.read(register::ABILITIES);
        const ADMA2: u32 = 1 << 19;
        own.moves = own.abilities & ADMA2 != 0;
        let megahertz = own.abilities >> 8 & if own.version >= 2 { 0xFF } else { 0x3F };
        // One that does not say it: with a higher one than it has, the card only goes slower.
        own.base = if megahertz == 0 { 200 } else { megahertz } * 1000;
        own
    }

    fn read(&self, at: usize) -> u32 {
        unsafe { self.registers.add(at).cast::<u32>().read_volatile() }
    }

    fn read_short(&self, at: usize) -> u16 {
        unsafe { self.registers.add(at).cast::<u16>().read_volatile() }
    }

    fn read_byte(&self, at: usize) -> u8 {
        unsafe { self.registers.add(at).read_volatile() }
    }

    fn write(&self, at: usize, value: u32) {
        unsafe { self.registers.add(at).cast::<u32>().write_volatile(value) };
    }

    fn write_short(&self, at: usize, value: u16) {
        unsafe { self.registers.add(at).cast::<u16>().write_volatile(value) };
    }

    fn write_byte(&self, at: usize, value: u8) {
        unsafe { self.registers.add(at).write_volatile(value) };
    }

    /// What it is, for whoever reads the log.
    pub fn about(&self) -> (u32, u32) {
        (self.version.into(), self.abilities)
    }

    /// Repeats something until it says that it is done. At first without sleeping, because the shortest
    /// nap is longer than most of the waits.
    fn wait(&self, patience_ms: u64, mut is_done: impl FnMut() -> Result<bool>) -> Result {
        const UNITS: u64 = 10_000;
        let start = unsafe { KeQueryInterruptTime() };
        loop {
            if is_done()? {
                return Ok(());
            }
            let passed = unsafe { KeQueryInterruptTime() } - start;
            if passed > patience_ms * UNITS {
                return Err(Failure::Silent);
            }
            match passed < 5 * UNITS {
                true => unsafe { KeStallExecutionProcessor(5) },
                false => sleep(1),
            }
        }
    }

    fn reset(&self, what: u8) -> Result {
        self.write_byte(register::RESET, what);
        self.wait(200, || Ok(self.read_byte(register::RESET) & what == 0))
    }

    pub fn has_card(&self) -> bool {
        self.read(register::PRESENT) & present::INSERTED != 0
    }

    pub fn is_stable(&self) -> bool {
        self.read(register::PRESENT) & present::STABLE != 0
    }

    /// Whether it has been taken out since it started, even if there is one again.
    pub fn has_left(&self) -> bool {
        !self.has_card() || self.read(register::STATUS) & status::REMOVED != 0
    }

    /// Without a card, or before leaving it.
    pub fn stop(&self) {
        self.write_short(register::CLOCK, 0);
        self.write_byte(register::POWER, 0);
        // Until this is known to have been seen, a reader may not say that there is another one.
        self.write(register::STATUS, status::REMOVED);
    }

    fn set_clock(&self, kilohertz: u32) -> Result {
        const INTERNAL: u16 = 1;
        const IS_STABLE: u16 = 2;
        const TO_CARD: u16 = 4;
        self.write_short(register::CLOCK, 0);
        // It is divided by twice this, and zero is not to divide it.
        let mut half = self.base.div_ceil(kilohertz).div_ceil(2);
        if self.base <= kilohertz {
            half = 0;
        } else if self.version < 2 {
            half = half.next_power_of_two().min(0x80);
        }
        let half = half.min(0x3FF) as u16;
        let clock = (half & 0xFF) << 8 | half >> 8 << 6 | INTERNAL;
        self.write_short(register::CLOCK, clock);
        self.wait(
            150,
            || Ok(self.read_short(register::CLOCK) & IS_STABLE != 0),
        )?;
        self.write_short(register::CLOCK, clock | TO_CARD);
        Ok(())
    }

    fn power_on(&self) -> Result {
        const ON: u8 = 1;
        let volts = match self.abilities {
            one if one & 1 << 24 != 0 => 0xE,
            one if one & 1 << 25 != 0 => 0xC,
            _ => return Err(Failure::Strange),
        };
        self.write_byte(register::POWER, volts);
        self.write_byte(register::POWER, volts | ON);
        sleep(10);
        Ok(())
    }

    // --- Commands ---

    /// Waits for one of those bits, and takes it away.
    fn expect(&self, wanted: u32, patience_ms: u64) -> Result {
        self.wait(patience_ms, || {
            let now = self.read(register::STATUS);
            if now & status::ERRORS != 0 {
                return Err(match now & status::COMMAND_TIMEOUT != 0 {
                    true => Failure::Silent,
                    false => Failure::Wrong(now),
                });
            }
            if now & wanted == 0 {
                return match self.has_card() {
                    true => Ok(false),
                    false => Err(Failure::Gone),
                };
            }
            self.write(register::STATUS, now & wanted);
            Ok(true)
        })
    }

    fn start(&self, index: u8, argument: u32, answer: Answer, way: u32) -> Result {
        const HAS_DATA: u32 = 1 << 5;
        let mut busy = present::COMMAND_BUSY;
        if way != 0 || answer == Answer::Busy {
            busy |= present::DATA_BUSY;
        }
        self.wait(1000, || Ok(self.read(register::PRESENT) & busy == 0))?;
        // That it has been taken out is for whoever looks after it.
        self.write(register::STATUS, !status::REMOVED);
        self.write(register::ARGUMENT, argument);
        let data = if way != 0 { HAS_DATA } else { 0 };
        let command = u32::from(index) << 8 | answer as u32 | data;
        self.write(register::COMMAND, command << 16 | way);
        self.expect(status::COMMAND_DONE, 1000)
    }

    fn command(&self, index: u8, argument: u32, answer: Answer) -> Result<u32> {
        let result = self.start(index, argument, answer, 0);
        let result = result.and_then(|()| match answer {
            Answer::Busy => self.expect(status::TRANSFER_DONE, 1000),
            _ => Ok(()),
        });
        match result {
            Ok(()) => Ok(self.read(register::RESPONSE)),
            Err(error) => {
                _ = self.reset(reset::LINES);
                Err(error)
            }
        }
    }

    /// One of those that only some cards have.
    fn special(&self, address: u32, index: u8, argument: u32, answer: Answer) -> Result<u32> {
        self.command(55, address, Answer::Short)?;
        self.command(index, argument, answer)
    }

    // --- Data ---

    /// Moves what there is in `common`, in blocks.
    fn transfer(&self, index: u8, argument: u32, way: Way, block: usize, count: usize) -> Result {
        const MOVES: u32 = 1 << 0;
        const COUNTS: u32 = 1 << 1;
        /// It tells the card on its own that there is no more.
        const ENDS: u32 = 1 << 2;
        const READS: u32 = 1 << 4;
        const SEVERAL: u32 = 1 << 5;
        let mut how = COUNTS;
        if count > 1 {
            how |= SEVERAL | ENDS;
        }
        if way == Way::In {
            how |= READS;
        }
        if self.moves {
            how |= MOVES;
            self.write_table(block * count);
        }
        self.write_short(register::BLOCK_SIZE, block as u16);
        self.write_short(register::BLOCK_COUNT, count as u16);
        let all = || {
            self.start(index, argument, Answer::Short, how)?;
            if !self.moves {
                self.move_by_hand(way, block, count)?;
            }
            // A card may take its time to write.
            self.expect(status::TRANSFER_DONE, 5000)
        };
        let result = all();
        if result.is_err() {
            _ = self.reset(reset::LINES);
            if count > 1 && self.has_card() {
                _ = self.command(12, 0, Answer::Busy);
            }
        }
        result
    }

    fn write_table(&self, size: usize) {
        const PIECE: usize = 32 * 1024;
        const VALID: u32 = 1;
        const LAST: u32 = 2;
        const DATA: u32 = 0x20;
        let table = self.common.place as u32 + MOST as u32;
        // SAFETY: it has a whole page for it, and nobody else uses it.
        let target = unsafe { self.common.data.add(MOST).cast::<[u32; 2]>() };
        for (number, at) in (0..size).step_by(PIECE).enumerate() {
            let length = PIECE.min(size - at);
            let last = if at + length == size { LAST } else { 0 };
            let entry = [
                (length as u32) << 16 | DATA | last | VALID,
                self.common.place as u32 + at as u32,
            ];
            unsafe { target.add(number).write_volatile(entry) };
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.write(register::TABLE, table);
    }

    fn move_by_hand(&self, way: Way, block: usize, count: usize) -> Result {
        let all = self.common.data.cast::<u32>();
        let words = block / 4;
        for number in 0..count {
            let wanted = match way {
                Way::In => status::CAN_READ,
                Way::Out => status::CAN_WRITE,
            };
            self.expect(wanted, 1000)?;
            for word in number * words..(number + 1) * words {
                // SAFETY: what is asked for fits.
                unsafe {
                    match way {
                        Way::In => all.add(word).write(self.read(register::DATA)),
                        Way::Out => self.write(register::DATA, all.add(word).read()),
                    }
                }
            }
        }
        Ok(())
    }

    // --- The card ---

    /// Starts the one that is in.
    pub fn open(&self) -> Result<Card> {
        const SLOW: u32 = 400;
        const NORMAL: u32 = 25_000;
        const FAST: u32 = 50_000;
        const MOST_PATIENCE: u8 = 0xE;
        const ADMA2: u8 = 2 << 3;
        const FOUR_WIRES: u8 = 1 << 1;
        const HIGH_SPEED: u8 = 1 << 2;
        self.reset(reset::ALL)?;
        self.write(register::SIGNAL_ENABLE, 0);
        self.write(register::STATUS_ENABLE, u32::MAX);
        self.write(register::STATUS, u32::MAX);
        let mut control = if self.moves { ADMA2 } else { 0 };
        self.write_byte(register::CONTROL, control);
        self.write_byte(register::PATIENCE, MOST_PATIENCE);
        self.power_on()?;
        self.set_clock(SLOW)?;
        sleep(2);
        _ = self.command(0, 0, Answer::Nothing);
        // Those of before the version 2 do not answer.
        const CHECK: u32 = 0x1AA;
        let is_new = self.command(8, CHECK, Answer::Short).ok() == Some(CHECK);
        let counts_sectors = self.wake(is_new)?;
        self.command(2, 0, Answer::Long)?;
        let address = self.command(3, 0, Answer::Short)? & 0xFFFF_0000;
        self.command(9, address, Answer::Long)?;
        let about = About(core::array::from_fn(|at| {
            self.read(register::RESPONSE + at * 4)
        }));
        self.command(7, address, Answer::Busy)?;
        self.set_clock(NORMAL)?;
        if self.special(address, 6, 2, Answer::Short).is_ok() {
            control |= FOUR_WIRES;
            self.write_byte(register::CONTROL, control);
        }
        const CAN_BE_FAST: u32 = 1 << 21;
        if self.abilities & CAN_BE_FAST != 0 && about.can_switch() && self.speed_up() {
            self.write_byte(register::CONTROL, control | HIGH_SPEED);
            self.set_clock(FAST)?;
        }
        if !counts_sectors {
            self.command(16, SECTOR as u32, Answer::Short)?;
        }
        let card = Card {
            sectors: about.sectors().ok_or(Failure::Strange)?,
            can_write: !about.is_protected()
                && self.read(register::PRESENT) & present::CAN_WRITE != 0,
            counts_sectors,
            address,
        };
        // Whether what it has said is enough to understand each other.
        self.move_sectors(&card, 0, 1, Way::In)?;
        Ok(card)
    }

    /// Waits until it has started. Returns whether it counts in sectors.
    fn wake(&self, is_new: bool) -> Result<bool> {
        const VOLTS: u32 = 0x00FF_8000;
        const LARGE: u32 = 1 << 30;
        const READY: u32 = 1 << 31;
        let wanted = if is_new { VOLTS | LARGE } else { VOLTS };
        for _ in 0..150 {
            let now = self.special(0, 41, wanted, Answer::Plain)?;
            if now & READY != 0 {
                return Ok(now & LARGE != 0);
            }
            sleep(10);
        }
        Err(Failure::Silent)
    }

    /// Asks it to go at 50 MHz. Whether it does.
    fn speed_up(&self) -> bool {
        const TO_FAST: u32 = 0x80FF_FFF1;
        const SIZE: usize = 64;
        if self.transfer(6, TO_FAST, Way::In, SIZE, 1).is_err() {
            return false;
        }
        sleep(1);
        // SAFETY: it has just been read.
        let chosen = unsafe { self.common.data.add(16).read_volatile() };
        chosen & 0xF == 1
    }

    fn move_sectors(&self, card: &Card, sector: u64, count: usize, way: Way) -> Result {
        let index = match (way, count) {
            (Way::In, 1) => 17,
            (Way::In, _) => 18,
            (Way::Out, 1) => 24,
            (Way::Out, _) => 25,
        };
        let place = match card.counts_sectors {
            true => sector,
            false => sector * SECTOR as u64,
        };
        self.transfer(index, place as u32, way, SECTOR, count)?;
        match way {
            Way::In => Ok(()),
            Way::Out => self.settle(card),
        }
    }

    /// Waits until the card has written what it has.
    fn settle(&self, card: &Card) -> Result {
        const READY: u32 = 1 << 8;
        const TRANSFERS: u32 = 4;
        /// Those that say that something has gone wrong, except for that it has been locked.
        const WRONG: u32 = 0xFDF9_0008;
        self.wait(5000, || {
            let now = self.command(13, card.address, Answer::Short)?;
            if now & WRONG != 0 {
                return Err(Failure::Wrong(now));
            }
            Ok(now & READY != 0 && now >> 9 & 0xF == TRANSFERS)
        })
    }

    /// # Safety
    ///
    /// There is room for all of them in `target`.
    pub unsafe fn read_sectors(
        &self,
        card: &Card,
        at: u64,
        count: usize,
        target: *mut u8,
    ) -> Result {
        self.insist(|| self.move_sectors(card, at, count, Way::In))?;
        unsafe { target.copy_from_nonoverlapping(self.common.data, count * SECTOR) };
        Ok(())
    }

    /// # Safety
    ///
    /// All of them are in `source`.
    pub unsafe fn write_sectors(
        &self,
        card: &Card,
        at: u64,
        count: usize,
        source: *const u8,
    ) -> Result {
        unsafe {
            self.common
                .data
                .copy_from_nonoverlapping(source, count * SECTOR)
        };
        self.insist(|| self.move_sectors(card, at, count, Way::Out))
    }

    /// Something may go wrong once, as with a bad contact.
    fn insist(&self, action: impl Fn() -> Result) -> Result {
        const TIMES: usize = 3;
        let mut result = Err(Failure::Gone);
        for _ in 0..TIMES {
            // With another card, it would be that one that would be changed.
            if self.has_left() {
                return Err(Failure::Gone);
            }
            result = action();
            if result.is_ok() {
                break;
            }
        }
        result
    }
}

/// What the card says of itself (CSD), without its last eight bits, which the controller does not give.
struct About([u32; 4]);

impl About {
    /// From one bit to another, as the specification counts them.
    fn bits(&self, last: u32, first: u32) -> u32 {
        (first..=last).rev().fold(0, |all, bit| {
            let bit = bit - 8;
            all << 1 | self.0[bit as usize / 32] >> (bit % 32) & 1
        })
    }

    fn sectors(&self) -> Option<u64> {
        match self.bits(127, 126) {
            0 => {
                let size = u64::from(self.bits(73, 62)) + 1;
                let times = self.bits(49, 47) + 2;
                let block = self.bits(83, 80);
                (9..=11)
                    .contains(&block)
                    .then(|| size << times << (block - 9))
            }
            1 => Some((u64::from(self.bits(69, 48)) + 1) * 1024),
            _ => None,
        }
    }

    fn can_switch(&self) -> bool {
        const SWITCHES: u32 = 1 << 10;
        self.bits(95, 84) & SWITCHES != 0
    }

    fn is_protected(&self) -> bool {
        self.bits(13, 12) != 0
    }
}
