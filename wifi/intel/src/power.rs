//! Waking up the card, giving its program to it and switching it off.

use crate::card::{Card, happened, place, register, state};
use crate::firmware::Firmware;
use crate::{Failure, Result, Slot};
use alloc::vec::Vec;

/// The registers from further inside that are used here.
mod inside {
    pub const FEATURES: u32 = 0xA0_5C00;
    pub const START: u32 = 0xA0_5C44;
    pub const LATENCIES: u32 = 0xA0_348C;
    pub const LATENCY: u32 = 0xA0_3480;
    pub const MEMORY: u32 = 0xA0_3440;
    pub const PROTECTION: u32 = 0xA0_4D00;
    pub const POWER: u32 = 0xA0_3458;
    pub const RINGS: u32 = 0xA0_9820;
    pub const RINGS_STATE: u32 = 0xA0_9808;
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

impl<S: Slot> Card<S> {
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
        self.change(register::RESET, 0, reset::WHOLE);
        self.slot.sleep(6);
    }

    /// It never calls, and what has happened until now does not matter.
    fn hush(&mut self) {
        self.slot.write(register::INTERRUPTS, 0);
        self.slot.write(register::HAPPENED, !0);
        self.slot.write(register::HAPPENED_IN_RINGS, !0);
    }

    fn start_clock(&mut self) -> Result<()> {
        self.change(register::STATE, 0, state::IS_STARTED);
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
        if self.read_inside(inside::PROTECTION) & IS_ALLOWED != 0 {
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
        self.let_it_forget()?;
        self.reset();
        if self.inside.is_some() {
            self.start_clock()?;
            self.switch_off_inside()?;
            self.reset();
        }
        self.power_up()?;
        // Otherwise it would say what happens in other registers.
        self.awake(|card| {
            card.write_inside(inside::FEATURES, CALLS_BY_WIRE);
            Ok(())
        })?;
        self.check_switch()
    }

    fn power_up(&mut self) -> Result<()> {
        const WITHOUT_SHORT_SLEEPS_WHEN_RECEIVING: u32 = 1 << 23;
        const LONGEST: u32 = 0xFFFF << 16;
        const WITHOUT_SHORT_SLEEPS: u32 = 1 << 1;
        self.change(register::LINK_MORE, 0, WITHOUT_SHORT_SLEEPS_WHEN_RECEIVING);
        self.change(register::THRESHOLD, 0, LONGEST);
        self.change(register::HOW, 0, how::WAKES_LINK);
        self.change(register::LINK, 0, WITHOUT_SHORT_SLEEPS);
        self.start_clock()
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
        const LATENCY: u32 = 0x88FA_88FA;
        const WAITS: u32 = 0x40;
        self.hush();
        for bit in [IS_SWITCHED_OFF, IS_BLOCKED] {
            self.slot.write(register::NOT_BLOCKED, bit);
        }
        self.power_up()?;
        self.describe(firmware.radio);
        self.change(register::INTERRUPTS_TOGETHER, 0xFF, WAITS);
        self.change(register::SHADOWS, 0, SHADOWS);

        self.clear_rings();
        self.write_table(firmware)?;
        let table = self.address(place::TABLE);
        self.slot.write(register::TABLE, table);
        self.slot.write(register::TABLE + 4, 0);
        self.awake(|card| {
            // Until its program says something else, it may be made to wait for 250 µs.
            match card.inside {
                None => card.slot.write(register::LATENCY, LATENCY),
                Some(_) => {
                    card.write_inside(inside::LATENCIES, 0xF);
                    card.write_inside(inside::LATENCY, LATENCY);
                }
            }
            card.write_inside(inside::START, 1);
            Ok(())
        })?;
        self.wait(1000, |card| {
            let happened = card.check()?;
            Ok((happened & happened::LOADED != 0).then_some(()))
        })?;
        self.open_rings();
        Ok(())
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
        const EACH: usize = 4096;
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
        let mut at = place::PROGRAM;
        let parts: [(usize, &Vec<&[u8]>); 3] = [
            (FIRST, &firmware.first),
            (SECOND, &firmware.second),
            (MORE, &firmware.more),
        ];
        for (list, sections) in parts {
            for (which, section) in sections.iter().enumerate() {
                let end = at + section.len().next_multiple_of(EACH);
                if end > crate::MEMORY {
                    return Err(Failure::File);
                }
                self.slot.store(at, section);
                write(list + which * 8, &self.address(at).to_le_bytes());
                at = end;
            }
        }
        self.slot.store(place::TABLE, &table);
        Ok(())
    }

    /// Leaves it without a program, and without touching the memory.
    pub fn stop(&mut self) {
        const IS_STILL: u32 = 1 << 31;
        self.slot.write(register::INTERRUPTS, 0);
        // Whether each thing works or not, the reset at the end is what counts.
        let _ = self.awake(|card| {
            card.write_inside(inside::RINGS, 0);
            card.wait(10, |card| {
                let state = card.read_inside(inside::RINGS_STATE);
                Ok((state & IS_STILL != 0).then_some(()))
            })
        });
        self.change(register::LINK_POWER, 0, WITHOUT_SAVING);
        self.change(register::HOW, 0, how::GET_READY | how::CALLS);
        self.slot.sleep(1);
        self.change(register::LINK_POWER, WITHOUT_SAVING, 0);
        self.slot.sleep(5);
        self.change(register::RESET, 0, reset::STAY_STILL);
        let _ = self.until(register::RESET, reset::IS_STILL, reset::IS_STILL, 1);
        self.change(register::STATE, state::IS_STARTED, 0);
        self.reset();
        self.hush();
        self.close_queue();
    }
}
