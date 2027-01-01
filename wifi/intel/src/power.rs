//! Waking up the card, giving its program to it and switching it off.

use crate::card::{Card, happened, place, register, state};
use crate::firmware::Firmware;
use crate::old::Age;
use crate::{Failure, LATER_HALF, Result, Slot, chip_of};

/// The registers from further inside that are used here. In the new family, those of the second
/// processor are in another place: see [`Card::second`].
mod inside {
    pub const FEATURES: u32 = 0xA0_5C00;
    pub const CALL: u32 = 0xA0_5C04;
    pub const START: u32 = 0xA0_5C44;
    pub const LATENCIES: u32 = 0xA0_348C;
    pub const LATENCY: u32 = 0xA0_3480;
    pub const MEMORY: u32 = 0xA0_3440;
    pub const PROTECTION: u32 = 0xA0_4D00;
    pub const OLD_PROTECTION: u32 = 0xA0_4CE0;
    pub const POWER: u32 = 0xA0_3458;
    pub const RINGS: u32 = 0xA0_9820;
    pub const RINGS_STATE: u32 = 0xA0_9808;
    pub const NEW_RINGS: u32 = 0xA0_7880;
    pub const NEW_RINGS_STATE: u32 = 0xA0_7824;
    pub const SHARED: u32 = 0xA0_3030;
    pub const ABOUT: u32 = 0xA2_00B0;
}

/// The bits of [`register::HOW`].
mod how {
    pub const WAKES_LINK: u32 = 1 << 19;
    pub const IS_READY: u32 = 1 << 22;
    pub const GET_READY: u32 = 1 << 27;
    pub const CALLS: u32 = 1 << 28;
}

/// Those of [`register::RESET`].
mod reset {
    pub const WHOLE: u32 = 1 << 7;
    pub const IS_STILL: u32 = 1 << 8;
    pub const STAY_STILL: u32 = 1 << 9;
}

const WITHOUT_SAVING: u32 = 1 << 31;
/// The bit of [`register::HAPPENED_APART`] that says that the loader has already been read.
const HAS_LOADER: u32 = 1 << 1;

impl<S: Slot> Card<S> {
    /// Where that register of the second processor is.
    fn second(&self, register: u32) -> u32 {
        const FURTHER: u32 = 0x30_0000;
        register + if self.kind.is_new { FURTHER } else { 0 }
    }

    /// It may be in the hands of the program of the computer that manages it from afar.
    pub fn take(&mut self) -> Result<()> {
        const TRIES: u32 = 10;
        if self.is_ready()? {
            return Ok(());
        }
        self.change(register::LINK_POWER, 0, WITHOUT_SAVING);
        self.slot.sleep(1);
        for _ in 0..TRIES {
            self.change(register::HOW, 0, how::GET_READY);
            let ready = self.wait(150, |card| Ok(card.is_ready()?.then_some(())));
            match ready {
                Err(Failure::Silent) => self.slot.sleep(25),
                result => return result,
            }
        }
        Err(Failure::Silent)
    }

    fn is_ready(&mut self) -> Result<bool> {
        const IS_THERE: u32 = 1 << 5;
        self.change(register::HOW, 0, how::IS_READY);
        match self.until(register::HOW, how::IS_READY, how::IS_READY, 1) {
            Ok(()) => {
                self.change(register::COMPUTER, 0, IS_THERE);
                Ok(true)
            }
            Err(Failure::Silent) => Ok(false),
            Err(failure) => Err(failure),
        }
    }

    fn reset(&mut self) {
        if self.kind.is_newest {
            self.change(register::STATE, 0, state::newest::WHOLE_RESET);
            self.slot.sleep(20);
            return;
        }
        self.change(register::RESET, 0, reset::WHOLE);
        self.slot.sleep(6);
    }

    /// It never calls, and what has happened until now does not matter.
    pub(crate) fn hush(&mut self) {
        self.slot.write(register::INTERRUPTS, 0);
        self.slot.write(register::HAPPENED, !0);
        self.slot.write(register::HAPPENED_IN_RINGS, !0);
    }

    fn start_clock(&mut self) -> Result<()> {
        if self.kind.is_newest {
            // It stays awake until the first time that it is let go of.
            use state::newest::{IS_AWAKE, IS_STARTED, STAYS_AWAKE};
            self.change(register::STATE, 0, IS_STARTED | STAYS_AWAKE);
            return self.until(register::STATE, IS_AWAKE, IS_AWAKE, 25);
        }
        self.change(register::STATE, 0, state::IS_STARTED);
        if !self.is_early() {
            self.slot.rest(0);
        }
        self.until(register::STATE, state::CLOCK_WORKS, state::CLOCK_WORKS, 25)
    }

    /// Without this, a reset would leave part of its memory as it was.
    fn let_it_forget(&mut self) -> Result<()> {
        const KEEPS: u32 = 1 << 12;
        const IS_ALLOWED: u32 = 1 << 12;
        /// How it says that it is not there.
        const NONE: u32 = 0xA5A5_A5A0;
        let memory = self.read_inside(inside::MEMORY);
        if memory == NONE || memory & KEEPS == 0 {
            return Ok(());
        }
        let protection = match self.kind.old {
            Some(_) => inside::OLD_PROTECTION,
            None => inside::PROTECTION,
        };
        if self.read_inside(protection) & IS_ALLOWED != 0 {
            return Err(Failure::Refused);
        }
        self.write_inside(inside::MEMORY, memory & !KEEPS);
        Ok(())
    }

    /// The half that is in the processor's chip switches off for a moment.
    fn switch_off_inside(&mut self) -> Result<()> {
        const IS_FORCED: u32 = 1 << 10;
        const CAN_SWITCH_OFF: u32 = 1 << 0;
        const CAN_SLEEP: u32 = 1 << 1;
        self.awake(|card| {
            let steps = [
                (0, IS_FORCED),
                (0, CAN_SWITCH_OFF | CAN_SLEEP),
                (IS_FORCED, 0),
            ];
            for (cleared, set) in steps {
                let value = card.read_inside(inside::POWER);
                card.write_inside(inside::POWER, value & !cleared | set);
                card.slot.sleep(1);
            }
            Ok(())
        })
    }

    /// Leaves it awake and as new, still without a program.
    pub fn wake_up(&mut self) -> Result<()> {
        const CALLS_BY_WIRE: u32 = 1 << 24;
        self.hush();
        self.take()?;
        // The new family does both things well on its own, and most of the older ones do not have them.
        let has_new_rings = self.kind.old.is_none_or(|old| old.age == Age::Fourth);
        if !self.kind.is_new && has_new_rings {
            self.let_it_forget()?;
        }
        self.reset();
        if self.kind.is_newest {
            // With that it has let go of it.
            self.take()?;
        }
        let needs_switching_off = !self.kind.is_new && self.kind.old.is_none();
        if needs_switching_off && self.kind.inside.is_some() {
            self.start_clock()?;
            self.switch_off_inside()?;
            self.reset();
        }
        self.power_up()?;
        if has_new_rings {
            // Otherwise it would say what happens in other registers.
            self.awake(|card| {
                card.write_inside(card.second(inside::FEATURES), CALLS_BY_WIRE);
                Ok(())
            })?;
        }
        self.check_switch()
    }

    pub(crate) fn power_up(&mut self) -> Result<()> {
        const WITHOUT_SHORT_SLEEPS_WHEN_RECEIVING: u32 = 1 << 23;
        const LONGEST: u32 = 0xFFFF << 16;
        const WITHOUT_SHORT_SLEEPS: u32 = 1 << 1;
        self.prepare_old_clock();
        self.change(register::LINK_MORE, 0, WITHOUT_SHORT_SLEEPS_WHEN_RECEIVING);
        self.change(register::THRESHOLD, 0, LONGEST);
        self.change(register::HOW, 0, how::WAKES_LINK);
        self.change(register::LINK, 0, WITHOUT_SHORT_SLEEPS);
        self.start_clock()?;
        self.finish_old_clock()
    }

    /// Tells it what its own radio is, which it does not know until it has a program.
    fn describe(&mut self, radio: u32) {
        const KNOWN: u32 = 0xF | 0b11 << 8 | 0b11_1111 << 10;
        let step = self.slot.read(register::REVISION) & 0b11;
        let (kind, radio_step, dash) = (radio & 3, radio >> 2 & 3, radio >> 4 & 3);
        let own = step << 2 | kind << 10 | dash << 12 | radio_step << 14;
        self.change(register::HOW, KNOWN, own);
    }

    /// Gives it its program, and waits until it works.
    pub fn launch(&mut self, firmware: &Firmware) -> Result<()> {
        const IS_SWITCHED_OFF: u32 = 1 << 1;
        const IS_BLOCKED: u32 = 1 << 2;
        const SHADOWS: u32 = 0x800F_FFFF;
        const WAITS: u32 = 0x40;
        self.hush();
        for bit in [IS_SWITCHED_OFF, IS_BLOCKED] {
            self.slot.write(register::NOT_BLOCKED, bit);
        }
        self.power_up()?;
        if !self.kind.is_new {
            self.describe(firmware.radio);
        }
        self.change(register::INTERRUPTS_TOGETHER, 0xFF, WAITS);
        self.change(register::SHADOWS, 0, SHADOWS);

        self.clear_rings();
        match self.kind.is_new {
            true => self.write_new_table(firmware)?,
            false => self.write_table(firmware)?,
        }
        let falls_asleep = self.kind.is_newest || self.kind.is_new && self.kind.inside.is_some();
        if falls_asleep {
            self.slot.write(register::HAPPENED_APART, HAS_LOADER);
        }
        self.run()?;
        if falls_asleep {
            self.keep_busy();
        }
        self.wait(1000, |card| {
            let happened = card.check()?;
            Ok((happened & happened::LOADED != 0).then_some(()))
        })?;
        self.open_rings();
        Ok(())
    }

    /// It begins to read its program.
    fn run(&mut self) -> Result<()> {
        if self.kind.is_newest {
            const ALL: u32 = 0x0101_0101;
            self.slot.write(register::PARTS, ALL);
            self.change(register::STATE, 0, state::newest::RUNS);
            return Ok(());
        }
        self.awake(|card| {
            // Until its program says something else, it may be made to wait for 250 µs.
            const LATENCY: u32 = 0x88FA_88FA;
            match card.kind.inside {
                None => card.slot.write(register::LATENCY, LATENCY),
                // Here it cannot be told.
                Some(_) if card.kind.is_new => {}
                Some(_) => {
                    card.write_inside(inside::LATENCIES, 0xF);
                    card.write_inside(inside::LATENCY, LATENCY);
                }
            }
            card.write_inside(card.second(inside::START), 1);
            Ok(())
        })
    }

    /// Which one it is, for its table. The halves of the newest ones only say further inside of which
    /// batch they are.
    fn revision(&mut self) -> Result<u16> {
        const FIRST_HALF: u32 = 0x46;
        const SECOND_BATCH: u32 = 1;
        /// One of the first batch that works as those of the second one.
        const AS_SECOND: u32 = 0x930;
        const FOR_THE_COMPUTER: u32 = 1 << 31;
        let revision = self.slot.read(register::REVISION);
        let batch = match chip_of(revision) {
            LATER_HALF => SECOND_BATCH,
            FIRST_HALF => {
                let about = self.awake(|card| {
                    let shared = card.second(inside::SHARED);
                    let value = card.read_inside(shared);
                    card.write_inside(shared, value | FOR_THE_COMPUTER);
                    Ok(card.read_inside(inside::ABOUT))
                })?;
                match about >> 24 & 0xF {
                    0 if about & 0xFFF == AS_SECOND => SECOND_BATCH,
                    // There is no program for those, which were not sold.
                    0 => return Err(Failure::Model(about)),
                    batch => batch,
                }
            }
            _ => 0,
        };
        Ok((revision | batch) as u16)
    }

    /// While the half that is in the processor's chip reads its loader, it would be left waiting for the
    /// memory for too long, and it cannot be told how long it may wait. What helps is not to leave it
    /// alone until it has it, which takes some 30 ms. If that is not seen, its program may work anyway.
    fn keep_busy(&mut self) {
        const PATIENCE: u64 = 100;
        let start = self.slot.now();
        while self.slot.read(register::HAPPENED_APART) & HAS_LOADER == 0
            && self.slot.now().saturating_sub(start) < PATIENCE
        {
            self.slot.read(register::LATENCY_SAID);
        }
    }

    /// Leaves the program in the shared memory, and in a table where each part of it is.
    fn write_program(
        &mut self,
        firmware: &Firmware,
        table: &mut [u8],
        [first, second, more]: [usize; 3],
    ) -> Result<()> {
        self.free = place::PROGRAM;
        let parts = [
            (first, &firmware.first),
            (second, &firmware.second),
            (more, &firmware.more),
        ];
        for (list, sections) in parts {
            for (which, section) in sections.iter().enumerate() {
                let address = self.add(section)?;
                let at = list + which * 8;
                table[at..at + 4].copy_from_slice(&address.to_le_bytes());
            }
        }
        Ok(())
    }

    /// Leaves something else in the shared memory, and returns where it is for the card.
    fn add(&mut self, data: &[u8]) -> Result<u32> {
        let at = self.free;
        let end = at + data.len().next_multiple_of(crate::ALIGNMENT);
        if end > place::PROGRAM_END {
            return Err(Failure::File);
        }
        self.slot.store(at, data);
        self.free = end;
        Ok(self.address(at))
    }

    /// Leaves the program in the shared memory, and with it the table that says where everything is.
    fn write_table(&mut self, firmware: &Firmware) -> Result<()> {
        const SIZE: usize = 1792;
        const HOW: usize = 8;
        const RECEIVED: usize = 24;
        const ORDERS: usize = 48;
        const ORDERS_SIZE: usize = 56;
        const SECOND: usize = 192;
        const FIRST: usize = 704;
        const MORE: usize = 1216;
        const LONG_NOTES: u32 = 1 << 8;
        /// As exponents of two: how many places the ring of what arrives has, how many that of the
        /// orders has, which are counted from eight, and how long each piece is.
        const ARRIVES: u32 = 9 << 4;
        const SENDS: u8 = 8 - 3;
        const PIECE: u32 = 4 << 9;
        let mut table = alloc::vec![0; SIZE];
        let mut write =
            |at: usize, bytes: &[u8]| table[at..at + bytes.len()].copy_from_slice(bytes);
        let revision = self.slot.read(register::REVISION) as u16;
        write(0, &revision.to_le_bytes());
        write(4, &(SIZE as u16 / 4).to_le_bytes());
        write(HOW, &(LONG_NOTES | ARRIVES | PIECE).to_le_bytes());
        for (at, place) in [place::OFFERED, place::ARRIVED, place::TURN]
            .into_iter()
            .enumerate()
        {
            write(RECEIVED + at * 8, &self.address(place).to_le_bytes());
        }
        write(ORDERS, &self.address(place::ORDERS).to_le_bytes());
        write(ORDERS_SIZE, &[SENDS]);
        self.write_program(firmware, &mut table, [FIRST, SECOND, MORE])?;
        self.slot.store(place::TABLE, &table);
        let table = self.address(place::TABLE);
        self.slot.write(register::TABLE, table);
        self.slot.write(register::TABLE + 4, 0);
        Ok(())
    }

    /// The same for the new family, which has it in two tables, and which besides needs its loader.
    fn write_new_table(&mut self, firmware: &Firmware) -> Result<()> {
        const RUNS_LOADER: u32 = 1 << 1;
        const SIZE: usize = 104;
        const MORE_SIZE: usize = 1660;
        // The pieces are of 4 KB, and the notes are the long ones.
        const HOW: u32 = 1 << 16 | 1 << 17 | 0b11 << 18;
        const HAS_OWN_MEMORY: u32 = 1 << 1;
        const OFFERED: usize = 48;
        const LISTS: [usize; 3] = [636, 124, 1148];
        /// As exponents of two: how many places the ring of the orders has, which are counted from
        /// eight, and how many that of what arrives has.
        const PLACES: [u8; 4] = [8 - 3, 0, 9, 0];

        let mut more = alloc::vec![0; MORE_SIZE];
        let revision = self.revision()?;
        more[..2].copy_from_slice(&revision.to_le_bytes());
        more[4..6].copy_from_slice(&(MORE_SIZE as u16 / 4).to_le_bytes());
        let how = match self.kind.inside {
            Some(inside) if inside.has_own_memory => HOW | HAS_OWN_MEMORY,
            _ => HOW,
        };
        more[8..12].copy_from_slice(&how.to_le_bytes());
        let offered = self.address(place::OFFERED);
        more[OFFERED..OFFERED + 4].copy_from_slice(&offered.to_le_bytes());
        self.write_program(firmware, &mut more, LISTS)?;
        let loader = self.add(firmware.loader)?;

        let mut table = [0; SIZE];
        let places = [
            (8, place::ABOUT),
            (16, place::TURN),
            // It wants to have where to write two counts that are not used here.
            (24, place::ABOUT + 0x800),
            (32, place::ABOUT + 0xC00),
            (52, place::ORDERS),
            (60, place::ARRIVED),
            (88, place::MORE),
        ];
        for (at, place) in places {
            table[at..at + 4].copy_from_slice(&self.address(place).to_le_bytes());
        }
        table[68..72].copy_from_slice(&PLACES);
        table[96..100].copy_from_slice(&(MORE_SIZE as u32).to_le_bytes());

        self.slot.store(place::ABOUT, &[0; 4096]);
        self.slot.store(place::MORE, &more);
        self.slot.store(place::TABLE, &table);
        let table = self.address(place::TABLE);
        for (register, address) in [(register::NEW_TABLE, table), (register::LOADER, loader)] {
            self.slot.write(register, address);
            self.slot.write(register + 4, 0);
        }
        let size = firmware.loader.len() as u32;
        self.slot.write(register::LOADER_SIZE, size);
        self.change(register::HOW, 0, RUNS_LOADER);
        Ok(())
    }

    /// Its program works, and before anything else it waits for what its radio is told besides, if there
    /// is anything. Some want it whole and others want each part apart, with a list of where they are.
    pub fn tell_radio(&mut self, more: Option<&[&[u8]]>, in_parts: bool) -> Result<()> {
        const WHERE: usize = place::MORE + 16;
        const SIZE: usize = place::MORE + 24;
        const IS_THERE: u32 = 1 << 20;
        if let Some(more) = more {
            const PARTS: usize = 64;
            let address = if in_parts {
                let mut list = [0; PARTS * 8];
                if more.len() > PARTS {
                    return Err(Failure::File);
                }
                for (part, place) in more.iter().zip(list.as_chunks_mut::<8>().0) {
                    let address = self.add(part)?;
                    place[..4].copy_from_slice(&address.to_le_bytes());
                }
                self.add(&list)?
            } else {
                self.add(&more.concat())?
            };
            let size: usize = more.iter().map(|part| part.len()).sum();
            self.slot.set_word(WHERE, address);
            self.slot.set_word(SIZE, size as u32);
        }
        self.awake(|card| {
            card.write_inside(card.second(inside::CALL), IS_THERE);
            Ok(())
        })
    }

    /// Leaves it without a program, and without touching the memory.
    pub fn stop(&mut self) {
        self.slot.write(register::INTERRUPTS, 0);
        match self.kind.old {
            Some(_) => self.stop_old_rings(),
            None => self.stop_rings(),
        }
        self.change(register::LINK_POWER, 0, WITHOUT_SAVING);
        self.change(register::HOW, 0, how::GET_READY | how::CALLS);
        self.slot.sleep(1);
        self.change(register::LINK_POWER, WITHOUT_SAVING, 0);
        self.slot.sleep(5);
        if self.kind.is_newest {
            use state::newest::{IS_STARTED, IS_STILL, STAY_STILL, STAYS_AWAKE};
            self.change(register::STATE, 0, STAY_STILL);
            let _ = self.until(register::STATE, IS_STILL, IS_STILL, 1);
            self.slot.sleep(10);
            self.reset();
            self.change(register::STATE, IS_STARTED | STAYS_AWAKE, 0);
        } else {
            self.change(register::RESET, 0, reset::STAY_STILL);
            let _ = self.until(register::RESET, reset::IS_STILL, reset::IS_STILL, 1);
            self.change(register::STATE, state::IS_STARTED, 0);
            self.reset();
        }
        self.hush();
        self.close_queues();
    }

    fn stop_rings(&mut self) {
        const IS_STILL: u32 = 1 << 31;
        // Whether it works or not, the reset at the end is what counts.
        let _ = self.awake(|card| {
            let (rings, state) = match card.kind.is_new {
                true => (inside::NEW_RINGS, inside::NEW_RINGS_STATE),
                false => (inside::RINGS, inside::RINGS_STATE),
            };
            card.write_inside(card.second(rings), 0);
            card.wait(10, |card| {
                let state = card.read_inside(card.second(state));
                Ok((state & IS_STILL != 0).then_some(()))
            })
        });
    }
}
