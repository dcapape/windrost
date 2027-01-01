//! What has to be done with an older card before it can be used: measuring its radio with one program,
//! and preparing the other one.

use super::firmware::{Firmware, Program, ability};
use super::rings::{ASKS, FRAMES};
use super::{Old, orders as old};
use crate::card::Line;
use crate::chip::Chip;
use crate::orders::{Do, Order, kept, news};
use crate::start::{Step, chip, is_mac, word};
use crate::{Failure, Result, Slot};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use wifi::Channel;
use wifi_card::network::Body;

/// What its radio is like, as the first program measures it, by its kind and by the group of channels
/// that it is of.
type Measured = BTreeMap<(u16, u16), Vec<u8>>;

/// The parts of what the card has written inside.
mod part {
    pub const CHIP: u16 = 0;
    pub const PROGRAM: u16 = 1;
    pub const LAWS: u16 = 3;
    pub const CHANNELS: u16 = 8;
    pub const ADDRESS: u16 = 11;
    pub const RADIO: u16 = 12;
}

fn half(data: &[u8], at: usize) -> Result<u16> {
    let bytes = data.get(at..at + 2).ok_or(Failure::Nonsense)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

impl<S: Slot> Chip<S> {
    pub(crate) fn start_old(&mut self, file: &[u8], old: Old) -> Result<()> {
        let firmware = Firmware::read(file, old.age)?;
        self.identify()?;
        self.keep_trying(|chip| chip.start_old_once(&firmware, old))
    }

    fn start_old_once(&mut self, firmware: &Firmware, old: Old) -> Result<()> {
        self.step = Step::Open;
        self.card.wake_up()?;
        self.step = Step::Boot;
        self.boot_old(&firmware.measures, firmware.radio)?;
        self.step = Step::FindOut;
        let measured = self.measure(firmware, old)?;

        self.step = Step::Open;
        self.card.stop();
        self.card.wake_up()?;
        self.step = Step::Boot;
        self.boot_old(&firmware.usual, firmware.radio)?;
        if let [signature, pages] = &firmware.usual.more[..] {
            let (places, in_last) = self.card.store_pages(signature.data, pages.data);
            self.tell(Order::PAGES, &old::pages(&places, in_last))?;
        }
        self.step = Step::Prepare;
        self.prepare_old(firmware, old, &measured)?;
        self.step = Step::Ready;
        Ok(())
    }

    fn boot_old(&mut self, program: &Program, radio: u32) -> Result<()> {
        const WORKS: u16 = 0xCAFE;
        /// Where its processors say where they write why they fail, and where who shares out the queues
        /// has its memory.
        const FAULTS: [usize; 2] = [20, 60];
        const SHARES: usize = 40;
        self.card.faults_at = [0; 2];
        self.card.faults = None;
        self.card.launch_old(program, radio)?;
        let (group, code) = news::LOADED;
        let about = self.card.listen(group, code, 1000)?;
        if half(&about, 0)? != WORKS {
            return Err(Failure::Refused);
        }
        for (own, at) in self.card.faults_at.iter_mut().zip(FAULTS) {
            *own = word(&about, at)?;
        }
        self.card.open_old_rings(word(&about, SHARES)?)
    }

    /// With the first program, what it has written inside is read, and it measures its radio.
    fn measure(&mut self, firmware: &Firmware, old: Old) -> Result<Measured> {
        const PATIENCE: u64 = 2000;
        /// Of these there is one for each group of channels.
        const HAVE_GROUPS: [u16; 2] = [4, 5];
        if old.is_early() {
            self.tell_bluetooth()?;
            self.find_out_early(firmware, old)?;
        } else {
            self.find_out_late(firmware)?;
        }
        self.tell(Order::KEPT, &kept(false, false))?;
        self.tell(Order::ANTENNAS, &Body::default().word(self.sends).0)?;
        self.tell_own_radio(firmware, old, &firmware.measures)?;

        let mut measured = Measured::new();
        let mut is_ready = false;
        self.card.wait(PATIENCE, |card| {
            while let Some(packet) = card.next()? {
                let is = |(group, code): (u8, u8)| packet.is(group, code);
                if is(news::READY) {
                    is_ready = true;
                } else if is(old::news::MEASURED) {
                    let kind = half(&packet.data, 0)?;
                    let size = usize::from(half(&packet.data, 2)?);
                    let data = packet.data.get(4..4 + size).ok_or(Failure::Nonsense)?;
                    let group = match HAVE_GROUPS.contains(&kind) {
                        true => half(data, 0)?,
                        false => 0,
                    };
                    measured.insert((kind, group), data.into());
                }
            }
            Ok((is_ready && !measured.is_empty()).then_some(()))
        })?;
        Ok(measured)
    }

    fn tell_bluetooth(&mut self) -> Result<()> {
        const TOGETHER: u32 = 3;
        const ALSO_IN_FIVE: u32 = 1 << 4;
        let body = Body::default().word(TOGETHER).word(ALSO_IN_FIVE);
        self.tell(Order::BLUETOOTH, &body.0)
    }

    /// What its radio is, and when that program has to adjust it.
    fn tell_own_radio(&mut self, firmware: &Firmware, old: Old, program: &Program) -> Result<()> {
        const SHARES_CLOCK: u32 = 1 << 31;
        let shares = if old.shares_clock { SHARES_CLOCK } else { 0 };
        /// Of those that its file says, only the antennas that this card has.
        const ANTENNAS: u32 = 0xFF << 16;
        let own = self.sends << 16 | self.receives << 20;
        let radio = firmware.radio & !ANTENNAS | own;
        let [first, second] = program.adjusts;
        let body = Body::default().word(radio | shares);
        self.tell(Order::RADIO, &body.word(first).word(second).0)
    }

    /// Reads one of the parts of what it has written inside. Empty if it does not have it.
    fn read_part(&mut self, which: u16) -> Result<Vec<u8>> {
        const READS: [u8; 2] = [0; 2];
        const PIECE: u16 = 2048;
        const LONGEST: usize = 0x8000;
        const HEADER: usize = 8;
        let mut all = Vec::new();
        while all.len() < LONGEST {
            let body = Body::new(&READS).half(which);
            let body = body.half(all.len() as u16).half(PIECE);
            let answer = match self.ask(Order::OWN_MEMORY, &body.0) {
                Err(Failure::Nonsense) => break,
                answer => answer?,
            };
            let (at, size) = (half(&answer, 0)?, half(&answer, 2)?);
            let is_there = half(&answer, 6)? == 0;
            if !is_there {
                break;
            }
            let data = answer.get(HEADER..HEADER + usize::from(size));
            let data = data.ok_or(Failure::Nonsense)?;
            if usize::from(at) != all.len() || size > PIECE {
                return Err(Failure::Nonsense);
            }
            all.extend(data);
            if size < PIECE {
                break;
            }
        }
        Ok(all)
    }

    fn find_out_early(&mut self, firmware: &Firmware, old: Old) -> Result<()> {
        const ADDRESS: usize = 0x15 * 2;
        const ABOUT: usize = 2 * 2;
        const CHANNELS: usize = 0x20 * 2;
        let chip = self.read_part(part::CHIP)?;
        let program = self.read_part(part::PROGRAM)?;
        let mac = chip.get(ADDRESS..ADDRESS + 6).ok_or(Failure::Nonsense)?;
        // It is written with each two of its bytes the other way round.
        let mac = [mac[1], mac[0], mac[3], mac[2], mac[5], mac[4]];
        if !is_mac(mac) {
            return Err(Failure::Nonsense);
        }
        self.mac = mac;
        self.know_own(firmware, [0; 2], half(&program, ABOUT)?.into());
        // What each program can do is said by its file.
        self.has_laws = firmware.can(ability::LAWS);
        if old.has_channels_apart {
            let channels = self.read_part(part::CHANNELS)?;
            return self.know_channels(allowed(&channels));
        }
        self.know_channels(allowed(program.get(CHANNELS..).unwrap_or(&[])))
    }

    fn find_out_late(&mut self, firmware: &Firmware) -> Result<()> {
        const ABOUT: usize = 2 * 2;
        const ADDRESS: usize = 2;
        /// Where it says whether it wants to be told the laws, and where the first ones did.
        const LAWS: usize = 0x507 * 2;
        const OLD_LAWS: usize = 0x4C7 * 2;
        const WHEN_IT_CHANGED: u16 = 0xE39;
        const HAS_LAWS: u16 = 0b111;
        let program = self.read_part(part::PROGRAM)?;
        let radio = self.read_part(part::RADIO)?;
        let laws = self.read_part(part::LAWS)?;
        let given = self.read_part(part::ADDRESS)?;
        let given = given
            .get(ADDRESS..ADDRESS + 6)
            .and_then(|mac| mac.try_into().ok());
        self.mac = match given.filter(|&mac| is_mac(mac)) {
            Some(mac) => mac,
            None => self.card.read_old_mac()?,
        };
        if !is_mac(self.mac) {
            return Err(Failure::Nonsense);
        }
        let antennas = word(&radio, 0)?;
        let soldered = [antennas >> 24 & 0xF, antennas >> 28 & 0xF];
        self.know_own(firmware, soldered, word(&radio, ABOUT)?);
        let place = match half(&program, 0)? < WHEN_IT_CHANGED {
            true => OLD_LAWS,
            false => LAWS,
        };
        let wants_laws = half(&laws, place).unwrap_or(0) & HAS_LAWS != 0;
        self.has_laws = firmware.can(ability::LAWS) && wants_laws;
        self.know_channels(allowed(&laws))
    }

    /// What its program can do, and what this card has soldered, if it says it.
    fn know_own(&mut self, firmware: &Firmware, soldered: [u32; 2], about: u32) {
        const HAS_FIVE: u32 = 1 << 1;
        const IS_FASTER: u32 = 1 << 2;
        const HAS_ONLY_ONE: u32 = 1 << 5;
        self.know_antennas(firmware.antennas(), soldered, about & HAS_ONLY_ONE != 0);
        self.has_five = about & HAS_FIVE != 0;
        self.is_faster = about & IS_FASTER != 0;
    }

    fn prepare_old(&mut self, firmware: &Firmware, old: Old, measured: &Measured) -> Result<()> {
        const PLACES: u32 = 3;
        const IS_THERE: u32 = 1;
        self.tell(Order::ANTENNAS, &Body::default().word(self.sends).0)?;
        for ((kind, _), data) in measured {
            let body = Body::default().half(*kind).half(data.len() as u16);
            self.tell(Order::MEASURED, &body.bytes(data).0)?;
        }
        self.tell_own_radio(firmware, old, &firmware.usual)?;
        self.tell_bluetooth()?;
        if firmware.can(ability::CHIP) {
            self.tell(Order::CHIP, &chip(self.card.kind))?;
        }
        // That of the orders is the first one.
        self.tell(Order::CHOOSES_QUEUES, &[0; 4])?;
        self.card.start_queue(ASKS)?;
        self.tell(Order::FRAME_QUEUE, &old::open_queue(ASKS, true))?;
        self.ask_for(Order::PEER, &old::who_asks(old.age, ASKS), IS_THERE)?;
        let first = *self.channels.first().ok_or(Failure::Nonsense)?;
        for which in 0..PLACES {
            self.tell_place(which, first, Do::Add, 1)?;
        }
        if old.is_early() {
            // It does not have to go slower because of its heat yet.
            self.tell(Order::SLOWS, &[0; 4])?;
        }
        if self.card.has_latency {
            const IS_ON: u32 = 1;
            let body = Body::default().word(IS_ON).zeros(28);
            match self.tell(Order::LATENCY, &body.0) {
                // It is only to save power.
                Err(Failure::Nonsense) => {}
                result => result?,
            }
        }
        if firmware.can(ability::HEAT) {
            self.tell(Order::HEAT, &[0; 20])?;
        }
        // It never saves power.
        self.tell(Order::POWER, &[0; 4])?;
        if self.has_laws {
            /// Where it says how many channels there are.
            const COUNT: usize = 12;
            self.ask_laws(COUNT)?;
        }
        if !old.is_early() {
            let antennas = [self.sends, self.receives];
            let searches = old::searches(&self.channels, self.mac, antennas);
            self.tell(Order::SEARCHES, &searches)?;
        }
        self.card.start_queue(FRAMES)?;
        self.tell(Order::FRAME_QUEUE, &old::open_queue(FRAMES, false))?;
        self.card.open_queue(Line::Rest, FRAMES.into(), 0);
        // It hands over all the beacons.
        self.tell(Order::BEACONS, &[0; 44])
    }

    /// One of the places where it can be, with that many antennas listening.
    pub(crate) fn tell_place(
        &mut self,
        which: u32,
        channel: Channel,
        action: Do,
        count: u32,
    ) -> Result<()> {
        let Some(old) = self.card.kind.old else {
            return Ok(());
        };
        let antennas = [self.sends, self.receives];
        let place = old::place(old.age, which, channel, action, antennas, count);
        self.tell(Order::PLACE, &place)
    }
}

/// Which channels are allowed, in the order in which they are written.
fn allowed(flags: &[u8]) -> impl Iterator<Item = bool> {
    const IS_ALLOWED: u8 = 1;
    let flags = flags.as_chunks::<2>().0.iter();
    flags.map(|one| one[0] & IS_ALLOWED != 0)
}
