//! Those of Intel. All of them are children of the first PRO/1000: they have the same registers and nearly
//! the same rings, and what changes is how they are started.
//!
//! Based on Intel's public manuals for programmers and on its own drivers, as OpenBSD has them (`em` and
//! `igc`), under the license in `LICENSE-intel`. What is left out: saving power, several queues, and
//! letting the card do checksums.

use super::*;

/// What tells apart those that are started in the same way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Family {
    /// The ones of PCI, which virtual machines have.
    Classic,
    /// The first ones of PCI Express, on a card of their own: 82571 to 82574, and 82583.
    Express,
    /// Those that are half in the chipset of the computer: from the 82577 to the I219.
    Chipset(Chipset),
    /// 82575, 82576, 82580, I350, I354, I210 and I211.
    Server,
    /// I225 and I226, of 2.5 gigabits.
    Fast,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Chipset {
    /// 82577, 82578, 82579 and I217.
    First,
    /// I218, which can switch nearly all of itself off without a cable.
    Sleepy,
    /// The first I219, which corrupt what they send if nothing is done about it.
    Skylake,
    Later,
}

const VENDOR: u16 = 0x8086;

/// Of which family the card with that maker and product is, if it is known.
pub fn find(vendor: u16, product: u16) -> Option<Family> {
    use Chipset::*;
    if vendor != VENDOR {
        return None;
    }
    Some(match product {
        0x1004 | 0x100E | 0x100F => Family::Classic,
        0x105E | 0x107D | 0x108B | 0x108C | 0x109A | 0x10B9 | 0x10D3 | 0x10F6 | 0x150C => {
            Family::Express
        }
        0x10EA | 0x10EB | 0x10EF | 0x10F0 | 0x1502 | 0x1503 | 0x153A | 0x153B => {
            Family::Chipset(First)
        }
        0x1559 | 0x155A | 0x15A0..=0x15A3 => Family::Chipset(Sleepy),
        0x156F | 0x1570 | 0x15B7..=0x15B9 | 0x15D6..=0x15D8 | 0x15E3 => Family::Chipset(Skylake),
        0x0D4C..=0x0D4F
        | 0x0D53
        | 0x0D55
        | 0x0DC5..=0x0DC8
        | 0x15BB..=0x15BE
        | 0x15DF..=0x15E2
        | 0x15F4
        | 0x15F5
        | 0x15F9..=0x15FC
        | 0x1A1C..=0x1A1F
        | 0x550A..=0x5511
        | 0x57A0
        | 0x57A1
        | 0x57B3
        | 0x57B4
        | 0x57B7
        | 0x57B8 => Family::Chipset(Later),
        0x10A7
        | 0x10C9
        | 0x10D6
        | 0x10E8
        | 0x150A
        | 0x150E
        | 0x1516
        | 0x1521
        | 0x1526
        | 0x1533..=0x1535
        | 0x1539
        | 0x157B
        | 0x1F41 => Family::Server,
        0x0D9F | 0x125B..=0x125D | 0x15F2 | 0x15F3 | 0x15F8 | 0x3100..=0x3102 | 0x5502 | 0x5503 => {
            Family::Fast
        }
        _ => return None,
    })
}

/// How much there is of its registers, which are in its first region.
pub const REGISTERS: u64 = 128 * 1024;

mod register {
    pub const CONTROL: u32 = 0x0000;
    pub const STATUS: u32 = 0x0008;
    pub const MORE_CONTROL: u32 = 0x0018;
    /// Reads and writes the registers of the part that deals with the cable.
    pub const CABLE: u32 = 0x0020;
    pub const RECEIVE_CONTROL: u32 = 0x0100;
    pub const TRANSMIT_CONTROL: u32 = 0x0400;
    pub const TRANSMIT_GAP: u32 = 0x0410;
    /// Who uses what the programs of the computer and those of the card share.
    pub const SHARED: u32 = 0x0F00;
    pub const SKYLAKE: u32 = 0x0F28;
    pub const RECEIVE_RING: u32 = 0x2800;
    pub const TRANSMIT_RING: u32 = 0x3800;
    /// How what arrives is written down, in those that can do it in several ways.
    pub const RECEIVE_STYLE: u32 = 0x280C;
    pub const TURNS: [u32; 2] = [0x3840, 0x3940];
    pub const MULTICAST_TABLE: u32 = 0x5200;
    pub const ADDRESS_LOW: u32 = 0x5400;
    pub const ADDRESS_HIGH: u32 = 0x5404;
    /// What is asked of the program of the card, and what it says.
    pub const ASK_PROGRAM: u32 = 0x5B50;
    pub const PROGRAM: u32 = 0x5B54;
    pub const LATER_FIXES: u32 = 0x5BBC;
}
use register::*;

// Within a ring.
const BASE_LOW: u32 = 0x00;
const BASE_HIGH: u32 = 0x04;
const LENGTH: u32 = 0x08;
const HEAD: u32 = 0x10;
const TAIL: u32 = 0x18;
const RING_CONTROL: u32 = 0x28;
const RING_ENABLE: u32 = 1 << 25;

/// Where it says why it interrupts, and what it can do it for.
struct Interrupts {
    /// It is cleared by reading it or by writing the same.
    cause: u32,
    set: u32,
    clear: u32,
}

const CABLE_CHANGED: u32 = 1 << 2;
/// Something has arrived, there is little room left or there was none.
const ARRIVALS: u32 = 1 << 7 | 1 << 4 | 1 << 6;
const REASONS: u32 = ARRIVALS | CABLE_CHANGED;

const AUTO_SPEED: u32 = 1 << 5;
const LINK_UP: u32 = 1 << 6;
/// The opposite: the speed and the duplex are imposed.
const IMPOSED: u32 = 1 << 11 | 1 << 12;
const MEMORY_REST: u32 = 1 << 2;
const RESET: u32 = 1 << 26;
const FAST_RESET: u32 = 1 << 29;

const STATUS_UP: u32 = 1 << 1;
const STATUS_MEMORY: u32 = 1 << 19;

const DRIVER_LOADED: u32 = 1 << 28;
const ALWAYS: u32 = 1 << 22;
/// Parts that are switched off while they are not used.
const POWER_GATING: u32 = 1 << 3;

const RECEIVE_ENABLE: u32 = 1 << 1;
const RECEIVE_ALL_GROUPS: u32 = 1 << 4;
const RECEIVE_BROADCAST: u32 = 1 << 15;
const RECEIVE_STRIP_CHECKSUM: u32 = 1 << 26;

const TRANSMIT_ENABLE: u32 = 1 << 1;
const TRANSMIT_PAD_SHORT: u32 = 1 << 3;
// Values that the manual recommends for full duplex.
const TRANSMIT_COLLISIONS: u32 = 0x10 << 4 | 0x40 << 12;
const TRANSMIT_SEVERAL: u32 = 1 << 28;
const TRANSMIT_AGAIN: u32 = 1 << 24;
const GAP_CLASSIC: u32 = 10 | 8 << 10 | 6 << 20;
const GAP: u32 = 8 | 8 << 10 | 6 << 20;

const DONE: u32 = 1 << 0;
const END_OF_PACKET: u32 = 1 << 1;
/// End of packet, with the checksum added by the card and a notice when it is done.
const SEND: u32 = 0b1011 << 24;
/// The same in the newer way, which needs to say what it is.
const SEND_NEW: u32 = SEND | 1 << 29 | 0b11 << 20;

impl Family {
    /// The newer ones are given each thing in another way.
    fn is_new(self) -> bool {
        matches!(self, Self::Server | Self::Fast)
    }

    fn interrupts(self) -> Interrupts {
        let (cause, set, clear) = if self == Self::Fast {
            (0x1500, 0x1508, 0x150C)
        } else {
            (0x00C0, 0x00D0, 0x00D8)
        };
        Interrupts { cause, set, clear }
    }
}

/// Whether it has interrupted. If so, it keeps quiet.
pub fn attend(slot: &impl Slot, family: Family) -> bool {
    let registers = family.interrupts();
    let cause = slot.read(registers.cause);
    slot.write(registers.cause, cause);
    let is_own = cause & REASONS != 0;
    if is_own {
        slot.write(registers.clear, u32::MAX);
    }
    is_own
}

pub struct Intel<S: Slot> {
    slot: S,
    family: Family,
    mac: Mac,
    receive_next: usize,
    transmit_next: usize,
}

impl<S: Slot> Intel<S> {
    /// Starts it. Without an address of its own, which would be strange, it is of no use.
    pub fn start(slot: S, family: Family) -> Option<Self> {
        let mut card = Self {
            slot,
            family,
            mac: [0; 6],
            receive_next: 0,
            transmit_next: 0,
        };
        // The firmware of the computer may have left it there.
        let before = card.address();
        card.reset();
        card.mac = card.address().or(before)?;
        card.set_address();
        card.set_up_link();
        card.set_up_rings();
        Some(card)
    }

    fn set(&self, register: u32, bits: u32) {
        self.slot.write(register, self.slot.read(register) | bits);
    }

    fn clear(&self, register: u32, bits: u32) {
        self.slot.write(register, self.slot.read(register) & !bits);
    }

    fn address(&self) -> Option<Mac> {
        let [a, b, c, d] = self.slot.read(ADDRESS_LOW).to_le_bytes();
        let [e, f, ..] = self.slot.read(ADDRESS_HIGH).to_le_bytes();
        let mac = [a, b, c, d, e, f];
        // One of a group is not that of a card.
        (mac != [0; 6] && a & 1 == 0).then_some(mac)
    }

    fn set_address(&self) {
        const VALID: u32 = 1 << 31;
        let [a, b, c, d, e, f] = self.mac;
        self.slot
            .write(ADDRESS_LOW, u32::from_le_bytes([a, b, c, d]));
        self.slot
            .write(ADDRESS_HIGH, u32::from_le_bytes([e, f, 0, 0]) | VALID);
    }

    /// Stops everything that it was doing, without forgetting how it is configured.
    fn quiet(&self) {
        self.slot.write(self.family.interrupts().clear, u32::MAX);
        self.slot.write(RECEIVE_CONTROL, 0);
        self.slot.write(TRANSMIT_CONTROL, TRANSMIT_PAD_SHORT);
        // What it had halfway.
        self.slot.pause(10_000);
        if let Family::Chipset(Chipset::Skylake | Chipset::Later) = self.family {
            self.empty_rings();
        }
        if self.family != Family::Classic {
            // If it is restarted while it waits for the memory, the bus gets stuck.
            self.set(CONTROL, MEMORY_REST);
            let is_done = || self.slot.read(STATUS) & STATUS_MEMORY == 0;
            wait(&self.slot, 800, 100, is_done);
        }
    }

    /// The I219 get stuck when they are restarted with something in their rings.
    fn empty_rings(&self) {
        const STATE: u8 = 0xE4;
        const IS_STUCK: u32 = 1 << 8;
        const NO_SEVERAL_FIX: u32 = 1 << 13;
        self.set(LATER_FIXES, NO_SEVERAL_FIX);
        let is_stuck = || self.slot.config(STATE) & IS_STUCK != 0;
        if !is_stuck() || self.slot.read(TRANSMIT_RING + LENGTH) == 0 {
            return;
        }
        // Something that nobody will see is sent, with rings of our own: those that there were belong to
        // whoever used it before.
        self.set_ring(TRANSMIT_RING, TRANSMIT_ENTRIES, TRANSMIT_COUNT);
        let address = self.slot.address() + SENT as u64;
        self.write_entry(TRANSMIT_ENTRIES, [address as u32, (address >> 32) as u32]);
        self.slot.set_word(TRANSMIT_ENTRIES + 8, 1 << 25 | 512);
        self.set(TRANSMIT_CONTROL, TRANSMIT_ENABLE);
        self.slot.write(TRANSMIT_RING + TAIL, 1);
        self.slot.pause(250);
        if is_stuck() {
            // The other one is emptied by enabling it for a moment, with other thresholds.
            self.clear(RECEIVE_CONTROL, RECEIVE_ENABLE);
            self.slot.pause(150);
            self.set_ring(RECEIVE_RING, RECEIVE_ENTRIES, RECEIVE_COUNT);
            let control = self.slot.read(RECEIVE_RING + RING_CONTROL) & !0x3FFF;
            self.slot.write(
                RECEIVE_RING + RING_CONTROL,
                control | 0x1F | 1 << 8 | 1 << 24,
            );
            self.set(RECEIVE_CONTROL, RECEIVE_ENABLE);
            self.slot.pause(150);
            self.clear(RECEIVE_CONTROL, RECEIVE_ENABLE);
        }
        self.clear(TRANSMIT_CONTROL, TRANSMIT_ENABLE);
    }

    fn reset(&self) {
        self.quiet();
        let is_chipset = matches!(self.family, Family::Chipset(_));
        let is_shared = is_chipset && self.take_shared();
        let bit = match self.family {
            Family::Fast => FAST_RESET,
            _ => RESET,
        };
        self.set(CONTROL, bit);
        self.slot.pause(20_000);
        if is_shared {
            self.leave_shared();
        }
        let interrupts = self.family.interrupts();
        self.slot.write(interrupts.clear, u32::MAX);
        self.slot.read(interrupts.cause);
    }

    /// Nobody else touches the part of the cable meanwhile. Returns whether it has been given.
    fn take_shared(&self) -> bool {
        const OURS: u32 = 1 << 5;
        let is_ours = || self.slot.read(SHARED) & OURS != 0;
        if !wait(&self.slot, 100, 1000, || !is_ours()) {
            return false;
        }
        self.set(SHARED, OURS);
        let is_given = wait(&self.slot, 400, 1000, is_ours);
        if !is_given {
            self.clear(SHARED, OURS);
        }
        is_given
    }

    fn leave_shared(&self) {
        self.clear(SHARED, 1 << 5);
    }

    /// A register of the part of the cable.
    fn cable(&self, number: u32, value: Option<u16>) -> Option<u16> {
        const WRITE: u32 = 1 << 26;
        const READ: u32 = 1 << 27;
        const READY: u32 = 1 << 28;
        const FAILED: u32 = 1 << 30;
        let place = match self.family {
            Family::Chipset(_) => 2,
            Family::Fast => 0,
            _ => 1,
        };
        let order = value.map_or(READ, |value| WRITE | u32::from(value));
        self.slot.write(CABLE, number << 16 | place << 21 | order);
        let is_ready = || self.slot.read(CABLE) & READY != 0;
        let answers = wait(&self.slot, 2000, 50, is_ready);
        let answer = self.slot.read(CABLE);
        (answers && answer & FAILED == 0).then_some(answer as u16)
    }

    /// Another system may have switched off the part of the cable when it was shut down, or left it without
    /// agreeing on a speed.
    fn wake_cable(&self) {
        const CONTROL: u32 = 0;
        const IS_OFF: u16 = 1 << 11;
        const AGREE: u16 = 1 << 12 | 1 << 9;
        if let Some(control) = self.cable(CONTROL, None)
            && (control & IS_OFF != 0 || !self.is_up())
        {
            self.cable(CONTROL, Some(control & !IS_OFF | AGREE));
        }
    }

    /// Asks its program to leave the state in which it only waits for a cable. Without a program, it
    /// leaves it when it is plugged in.
    fn leave_deep_sleep(&self) {
        const HAS_PROGRAM: u32 = 1 << 15;
        const IS_ASLEEP: u32 = 1 << 10;
        const SLEEP: u32 = 1 << 11;
        const DO_IT: u32 = 1 << 12;
        if self.slot.read(PROGRAM) & HAS_PROGRAM == 0 {
            return;
        }
        let order = self.slot.read(ASK_PROGRAM) & !SLEEP;
        self.slot.write(ASK_PROGRAM, order | DO_IT);
        let is_done = || self.slot.read(PROGRAM) & IS_ASLEEP == 0;
        wait(&self.slot, 30, 10_000, is_done);
        self.clear(ASK_PROGRAM, DO_IT);
    }

    fn set_up_link(&self) {
        if self.family == Family::Classic {
            self.slot.write(CONTROL, AUTO_SPEED | LINK_UP);
            return;
        }
        // Its program leaves it to us.
        self.set(MORE_CONTROL, DRIVER_LOADED);
        if let Family::Chipset(which) = self.family {
            self.set(MORE_CONTROL, ALWAYS);
            if which == Chipset::Later {
                self.clear(MORE_CONTROL, POWER_GATING);
            }
            if which >= Chipset::Sleepy {
                self.leave_deep_sleep();
            }
        }
        let control = self.slot.read(CONTROL) & !(IMPOSED | MEMORY_REST);
        self.slot.write(CONTROL, control | LINK_UP);
        let is_chipset = matches!(self.family, Family::Chipset(_));
        if !is_chipset {
            self.wake_cable();
        } else if self.take_shared() {
            self.wake_cable();
            self.leave_shared();
        }
    }

    fn write_entry(&self, at: usize, address: [u32; 2]) {
        self.slot.set_word(at, address[0]);
        self.slot.set_word(at + 4, address[1]);
    }

    fn set_ring(&self, ring: u32, at: usize, count: usize) {
        let address = self.slot.address() + at as u64;
        self.slot.write(ring + BASE_LOW, address as u32);
        self.slot.write(ring + BASE_HIGH, (address >> 32) as u32);
        self.slot.write(ring + LENGTH, (count * ENTRY) as u32);
        self.slot.write(ring + HEAD, 0);
        self.slot.write(ring + TAIL, 0);
    }

    /// Gives the card a place for something to arrive.
    fn offer(&self, index: usize) {
        let at = RECEIVE_ENTRIES + index * ENTRY;
        let address = self.slot.address() + (RECEIVED + index * BUFFER) as u64;
        // What it writes about what has arrived goes on top.
        self.slot.set_word(at + 8, 0);
        self.slot.set_word(at + 12, 0);
        self.write_entry(at, [address as u32, (address >> 32) as u32]);
    }

    fn set_up_rings(&self) {
        let groups = match self.family {
            Family::Classic | Family::Express => {
                for index in 0..128 {
                    // All the groups: those of no interest are discarded later.
                    self.slot.write(MULTICAST_TABLE + index * 4, u32::MAX);
                }
                0
            }
            // In these, the table is not always as long.
            _ => RECEIVE_ALL_GROUPS,
        };
        for index in 0..RECEIVE_COUNT {
            self.offer(index);
        }
        for index in 0..TRANSMIT_COUNT {
            self.slot
                .set_word(TRANSMIT_ENTRIES + index * ENTRY + 12, DONE);
        }
        self.set_ring(RECEIVE_RING, RECEIVE_ENTRIES, RECEIVE_COUNT);
        self.set_ring(TRANSMIT_RING, TRANSMIT_ENTRIES, TRANSMIT_COUNT);
        self.set_up_transmit();
        if self.family.is_new() {
            /// Each thing in a buffer, told in the newer way.
            const ONE_BUFFER: u32 = 1 << 25;
            const KILOBYTES: u32 = BUFFER as u32 / 1024;
            self.slot.write(RECEIVE_STYLE, ONE_BUFFER | KILOBYTES);
            let control = self.slot.read(RECEIVE_RING + RING_CONTROL);
            self.slot
                .write(RECEIVE_RING + RING_CONTROL, control | RING_ENABLE);
            let is_on = || self.slot.read(RECEIVE_RING + RING_CONTROL) & RING_ENABLE != 0;
            wait(&self.slot, 10, 1000, is_on);
        }
        self.slot.write(
            RECEIVE_CONTROL,
            RECEIVE_ENABLE | RECEIVE_BROADCAST | RECEIVE_STRIP_CHECKSUM | groups,
        );
        // The last entry is left free: with the tail equal to the head, the card would think there are
        // none.
        self.slot
            .write(RECEIVE_RING + TAIL, RECEIVE_COUNT as u32 - 1);
    }

    fn set_up_transmit(&self) {
        let control = TRANSMIT_ENABLE | TRANSMIT_PAD_SHORT | TRANSMIT_COLLISIONS;
        let ring = TRANSMIT_RING + RING_CONTROL;
        match self.family {
            Family::Classic => {
                self.slot.write(TRANSMIT_GAP, GAP_CLASSIC);
                self.slot.write(TRANSMIT_CONTROL, control);
            }
            Family::Express | Family::Chipset(_) => {
                self.set(ring, ALWAYS);
                self.set_turns();
                self.slot.write(TRANSMIT_GAP, GAP);
                self.slot
                    .write(TRANSMIT_CONTROL, control | TRANSMIT_SEVERAL);
            }
            Family::Server => {
                self.set(ring, RING_ENABLE);
                self.slot.write(TRANSMIT_CONTROL, control | TRANSMIT_AGAIN);
            }
            Family::Fast => {
                /// When it reads what there is to send, and that it says so one by one.
                const THRESHOLDS: u32 = 0x1F | 1 << 8 | 1 << 16 | 1 << 24;
                self.slot.write(ring, THRESHOLDS | ALWAYS | RING_ENABLE);
                self.slot.write(TRANSMIT_CONTROL, control | TRANSMIT_AGAIN);
            }
        }
    }

    /// How its two queues take turns. They are values that Intel asks for without saying why.
    fn set_turns(&self) {
        const RESERVED: u32 = 0b1111 << 27;
        let [first, second] = TURNS;
        let mut value = self.slot.read(first) & !RESERVED;
        if let Family::Chipset(which) = self.family {
            value |= 0x0D80_0000;
            // The bit 28 is the opposite of sending several things at once.
            let other = self.slot.read(second) & !(1 << 28);
            self.slot.write(second, other | 0x4500_0000);
            if which == Chipset::Skylake {
                // It corrupts what it sends if it asks the memory for more than two things at once.
                self.set(SKYLAKE, 1 << 16);
                value = value & !(0b11 << 28) | 1 << 29;
            }
        }
        self.slot.write(first, value);
    }

    /// The length of what has arrived and whether it is right, or nothing if it has not.
    fn look(&self, at: usize) -> Option<(usize, bool)> {
        if self.family.is_new() {
            const FAILED: u32 = 1 << 31;
            let state = self.slot.word(at + 8);
            let length = self.slot.word(at + 12) as u16;
            let is_whole = state & (END_OF_PACKET | FAILED) == END_OF_PACKET;
            (state & DONE != 0).then_some((length.into(), is_whole))
        } else {
            let state = self.slot.word(at + 12);
            let length = self.slot.word(at + 8) as u16;
            let [flags, errors, ..] = state.to_le_bytes();
            let is_whole = u32::from(flags) & END_OF_PACKET != 0 && errors == 0;
            (state & DONE != 0).then_some((length.into(), is_whole))
        }
    }
}

impl<S: Slot> Card for Intel<S> {
    fn mac(&self) -> Mac {
        self.mac
    }

    fn is_up(&self) -> bool {
        let status = self.slot.read(STATUS);
        // All ones: it is no longer there.
        status != u32::MAX && status & STATUS_UP != 0
    }

    fn receive(&mut self, target: &mut Vec<u8>) -> bool {
        loop {
            let index = self.receive_next;
            let Some((length, is_whole)) = self.look(RECEIVE_ENTRIES + index * ENTRY) else {
                return false;
            };
            let is_right = is_whole && length <= BUFFER;
            if is_right {
                take(&self.slot, index, length, target);
            }
            self.offer(index);
            self.slot.write(RECEIVE_RING + TAIL, index as u32);
            self.receive_next = (index + 1) % RECEIVE_COUNT;
            if is_right {
                return true;
            }
        }
    }

    fn send(&mut self, frame: &[u8]) -> bool {
        let index = self.transmit_next;
        let at = TRANSMIT_ENTRIES + index * ENTRY;
        if self.slot.word(at + 12) & DONE == 0 || frame.len() > BUFFER {
            return false;
        }
        let length = put(&self.slot, index, frame) as u32;
        let address = self.slot.address() + (SENT + index * BUFFER) as u64;
        self.write_entry(at, [address as u32, (address >> 32) as u32]);
        let (order, rest) = if self.family.is_new() {
            (SEND_NEW, length << 14)
        } else {
            (SEND, 0)
        };
        self.slot.set_word(at + 8, order | length);
        self.slot.set_word(at + 12, rest);
        self.transmit_next = (index + 1) % TRANSMIT_COUNT;
        self.slot
            .write(TRANSMIT_RING + TAIL, self.transmit_next as u32);
        true
    }

    fn rearm(&self) {
        self.slot.write(self.family.interrupts().set, REASONS);
    }

    fn stop(&mut self) {
        self.quiet();
        if self.family != Family::Classic {
            self.clear(CONTROL, MEMORY_REST);
            self.clear(MORE_CONTROL, DRIVER_LOADED);
        }
    }
}
