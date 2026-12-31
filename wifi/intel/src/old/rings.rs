//! The rings of an older card, which it is told by its registers.

use super::Age;
use crate::card::{ARRIVES, Card, FIRST, SENDS, place, register};
use crate::{Result, Slot};

/// That of the orders, the one with which it asks on its own when it searches, and that of the frames.
const ORDERS: u32 = 0;
pub const ASKS: u8 = 1;
pub const FRAMES: u8 = 5;
/// All those that it has.
const QUEUES: u32 = 31;
/// How long each note is, and what there is for the sizes of each queue: that of the first ones is
/// written twice, so that it can read them in a row when it gets to the end.
const NOTE: usize = 128;
const SIZES: usize = 640;
const AGAIN: u32 = 64;
/// How many queues there are to move memory.
const CHANNELS: u32 = 8;

/// The registers from further inside that are used here.
mod inside {
    /// Those of who shares out the queues.
    pub const SIZES: u32 = 0xA0_2C08;
    pub const WORKS: u32 = 0xA0_2C10;
    pub const STARTS: u32 = 0xA0_2C68;
    pub const STATES: u32 = 0xA0_2D0C;
    pub const HOW: u32 = 0xA0_2DA8;
    pub const GO_ON: u32 = 0xA0_2E44;
    pub const IN_A_ROW: u32 = 0xA0_2E48;
    pub const ARE_OPEN: u32 = 0xA0_2E54;

    /// Those of what arrives, in the last family.
    pub const OFFERED: u32 = 0xA0_8000;
    pub const OFFERED_UP_TO: u32 = 0xA0_8080;
    pub const TAKEN_UP_TO: u32 = 0xA0_80C0;
    pub const ARRIVED: u32 = 0xA0_8100;
    pub const ARRIVED_UP_TO: u32 = 0xA0_8180;
    pub const TURN: u32 = 0xA0_8200;
    pub const SEES: u32 = 0xA0_9800;
    pub const RECEIVES_STATE: u32 = 0xA0_9808;
    pub const RECEIVES_IN: u32 = 0xA0_980C;
    pub const RECEIVES: u32 = 0xA0_9820;
}

/// The registers of what arrives, in the other ones.
mod early {
    pub const TURN: u32 = 0x1BC0;
    pub const OFFERED: u32 = 0x1BC4;
    pub const OFFERED_UP_TO: u32 = 0x1BC8;
    pub const TAKEN_UP_TO: u32 = 0x1BCC;
    pub const RECEIVES: u32 = 0x1C00;
    pub const WRITTEN_UP_TO: u32 = 0x1C08;
    pub const EMPTIES: u32 = 0x1C10;
    pub const STATE: u32 = 0x1C44;
}

/// How each channel to move memory works.
const CHANNEL: u32 = 0x1D00;
const CHANNELS_STATE: u32 = 0x1EB0;
/// Where the notes of each queue are.
fn notes_of(queue: u32) -> u32 {
    match queue {
        0..16 => 0x19D0 + 4 * queue,
        16..20 => 0x1BF0 + 4 * (queue - 16),
        _ => 0x1B20 + 4 * (queue - 20),
    }
}

impl<S: Slot> Card<S> {
    /// In the last family, what arrives is offered and taken as in the AX200.
    fn has_new_arrivals(&self) -> bool {
        self.kind.old.is_none_or(|old| old.age == Age::Fourth)
    }

    /// How many pieces there are for what arrives.
    pub(crate) fn arrives(&self) -> u32 {
        const EARLY: u32 = 256;
        if self.has_new_arrivals() {
            ARRIVES
        } else {
            EARLY
        }
    }

    /// Where it is told up to which piece it has been given.
    pub(crate) fn offered(&self) -> u32 {
        match self.has_new_arrivals() {
            true => register::OFFERED,
            false => early::OFFERED_UP_TO,
        }
    }

    /// The early ones do not say which piece they have used: it is always the next one.
    pub(crate) fn uses_pieces_in_order(&self) -> bool {
        !self.has_new_arrivals()
    }

    pub(super) fn prepare_old_rings(&mut self) -> Result<()> {
        /// It takes them eight at a time.
        const FIRST_ONES: u32 = 8;
        const WAITS: u32 = 0x40;
        /// Without this, the first family would lose some of its calls.
        const CALLS_AS_BEFORE: u32 = 1 << 31;
        if self.has_new_arrivals() {
            self.prepare_new_arrivals()?;
        } else {
            self.prepare_arrivals()?;
        }
        self.change(register::INTERRUPTS_TOGETHER, 0xFF, WAITS);
        if self.is_age(Age::First) {
            self.change(register::INTERRUPTS_TOGETHER, 0, CALLS_AS_BEFORE);
        }
        let offered = self.offered();
        self.slot.write(offered, FIRST_ONES);

        const KEPT_WARM: u32 = 0x197C;
        const HAS_ALL: u32 = 1 << 0;
        const STARTS_ALONE: u32 = 1 << 18;
        self.awake(|card| {
            card.write_inside(inside::WORKS, 0);
            // A page that it reads now and then so that the memory does not fall asleep.
            let warm = card.address(place::ABOUT);
            card.slot.write(KEPT_WARM, warm >> 4);
            for queue in 0..QUEUES {
                let notes = card.address(match queue {
                    ORDERS => place::ORDERS,
                    _ if queue == FRAMES.into() => place::FRAMES,
                    _ => place::NO_NOTES,
                });
                card.slot.write(notes_of(queue), notes >> 8);
            }
            card.change_inside(inside::HOW, 0, HAS_ALL | STARTS_ALONE);
            Ok(())
        })
    }

    fn prepare_arrivals(&mut self) -> Result<()> {
        const IS_ON: u32 = 1 << 31;
        /// Because of a fault that it has.
        const IGNORES_EMPTY: u32 = 1 << 2;
        const CALLS: u32 = 1 << 12;
        const WAITS: u32 = 0x11 << 4;
        /// 256 pieces, as an exponent of two.
        const PIECES: u32 = 8 << 20;
        self.stop_receiving()?;
        let [offered, turn] = [place::OFFERED, place::TURN].map(|one| self.address(one));
        self.awake(|card| {
            let steps = [
                (early::WRITTEN_UP_TO, 0),
                (early::EMPTIES, 0),
                (early::TAKEN_UP_TO, 0),
                (early::OFFERED_UP_TO, 0),
                (early::OFFERED, offered >> 8),
                (early::TURN, turn >> 4),
                (
                    early::RECEIVES,
                    IS_ON | IGNORES_EMPTY | CALLS | WAITS | PIECES,
                ),
            ];
            for (register, value) in steps {
                card.slot.write(register, value);
            }
            Ok(())
        })
    }

    fn prepare_new_arrivals(&mut self) -> Result<()> {
        const IS_ON: u32 = 1 << 31;
        const PIECE: u32 = 4 << 16;
        const AT_LEAST_EIGHT: u32 = 3 << 24;
        const DROPS_LONG_ONES: u32 = 1 << 26;
        /// 512 pieces, as an exponent of two.
        const PIECES: u32 = 9 << 20;
        /// It sees what the processor has not written in the memory yet.
        const SEES: u32 = 0b11;
        const IN_BIG_BLOCKS: u32 = 1 << 4;
        /// The first ring, for what it receives and for what it is given.
        const ONLY_FIRST: u32 = 1 << 16 | 1 << 0;
        let places = [
            (inside::OFFERED, place::OFFERED),
            (inside::ARRIVED, place::ARRIVED),
            (inside::TURN, place::TURN),
        ];
        self.awake(|card| {
            card.write_inside(inside::RECEIVES, 0);
            card.write_inside(inside::RECEIVES_IN, 0);
            for (register, place) in places {
                let address = card.address(place);
                card.write_inside(register, address);
                card.write_inside(register + 4, 0);
            }
            for register in [
                inside::OFFERED_UP_TO,
                inside::TAKEN_UP_TO,
                inside::ARRIVED_UP_TO,
            ] {
                card.write_inside(register, 0);
            }
            let how = IS_ON | PIECE | AT_LEAST_EIGHT | DROPS_LONG_ONES | PIECES;
            card.write_inside(inside::RECEIVES, how);
            let blocks = match card.kind.inside {
                Some(_) => 0,
                None => IN_BIG_BLOCKS,
            };
            card.write_inside(inside::SEES, SEES | blocks);
            card.write_inside(inside::RECEIVES_IN, ONLY_FIRST);
            Ok(())
        })
    }

    /// Its program works, and says where who shares out the queues has its memory: that of the orders
    /// can start.
    pub fn open_old_rings(&mut self, shares: u32) -> Result<()> {
        const MEMORY_WRITE_AT: u32 = 0x410;
        const MEMORY_WRITTEN: u32 = 0x418;
        /// What it keeps of each queue.
        const QUEUES_AT: u32 = 0x600;
        const END: u32 = 0x808;
        const FOR_ORDERS: u32 = 7;
        const CAN_CHANGE: u32 = 1 << 19;
        const IS_OPEN: u32 = 1 << 3;
        const HAS_WINDOW: u32 = 1 << 4;
        const KNOWN: u32 = 0x017F_0000;
        /// How many it takes in a row.
        const WINDOW: u32 = 64 << 16 | 64;
        const ALL: u32 = 0xFF;
        const MOVES: u32 = 1 << 31 | 1 << 3;
        const MORE: u32 = 0x1E98;
        const TRIES_AGAIN: u32 = 1 << 1;
        let sizes = self.address(place::OLD_SIZES);
        self.awake(|card| {
            card.slot.write(MEMORY_WRITE_AT, shares + QUEUES_AT);
            for _ in (QUEUES_AT..END).step_by(4) {
                card.slot.write(MEMORY_WRITTEN, 0);
            }
            card.write_inside(inside::SIZES, sizes >> 10);
            card.write_inside(inside::GO_ON, 0);

            card.slot.write(register::SENT, ORDERS << 8);
            card.write_inside(inside::STATES + 4 * ORDERS, CAN_CHANGE);
            card.change_inside(inside::IN_A_ROW, 1 << ORDERS, 0);
            card.write_inside(inside::STARTS + 4 * ORDERS, 0);
            let about = shares + QUEUES_AT + 8 * ORDERS;
            card.slot.write(MEMORY_WRITE_AT, about);
            card.slot.write(MEMORY_WRITTEN, 0);
            card.slot.write(MEMORY_WRITTEN, WINDOW);
            let state = IS_OPEN | HAS_WINDOW | KNOWN | FOR_ORDERS;
            card.write_inside(inside::STATES + 4 * ORDERS, state);
            card.change_inside(inside::ARE_OPEN, 0, 1 << ORDERS);

            card.write_inside(inside::WORKS, ALL);
            for channel in 0..CHANNELS {
                card.slot.write(CHANNEL + 0x20 * channel, MOVES);
            }
            card.change(MORE, 0, TRIES_AGAIN);
            Ok(())
        })?;
        self.let_link_sleep()
    }

    /// A queue that is going to be opened starts at its first place.
    pub(super) fn start_queue(&mut self, queue: u8) -> Result<()> {
        self.awake(|card| {
            card.slot.write(register::SENT, u32::from(queue) << 8);
            Ok(())
        })
    }

    pub(super) fn stop_sending(&mut self) {
        const PATIENCE: u64 = 4;
        self.write_inside(inside::WORKS, 0);
        for channel in 0..CHANNELS {
            self.slot.write(CHANNEL + 0x20 * channel, 0);
            let is_still = 1 << (16 + channel);
            let _ = self.until(CHANNELS_STATE, is_still, is_still, PATIENCE);
        }
    }

    pub(super) fn stop_receiving(&mut self) -> Result<()> {
        const PATIENCE: u64 = 10;
        const IS_STILL: u32 = 1 << 24;
        const IS_STILL_INSIDE: u32 = 1 << 31;
        self.awake(|card| {
            if card.has_new_arrivals() {
                card.write_inside(inside::RECEIVES, 0);
                card.wait(PATIENCE, |card| {
                    let state = card.read_inside(inside::RECEIVES_STATE);
                    Ok((state & IS_STILL_INSIDE != 0).then_some(()))
                })
            } else {
                card.slot.write(early::RECEIVES, 0);
                card.until(early::STATE, IS_STILL, IS_STILL, PATIENCE)
            }
        })
    }

    /// Writes where something that is sent is, as [`Card::write_note`] does.
    pub(crate) fn write_old_note(&mut self, ring: usize, at: u32, own: usize, sizes: &[usize]) {
        let mut note = alloc::vec![0; 4];
        let (mut from, mut count) = (own, 0);
        let mut add = |size: usize| {
            if size > 0 {
                note.extend(self.address(from).to_le_bytes());
                note.extend(((size as u16) << 4).to_le_bytes());
                from += size;
                count += 1;
            }
        };
        let (first, rest) = sizes.split_first().expect("there is always one");
        add((*first).min(FIRST));
        add(first.saturating_sub(FIRST));
        for &size in rest {
            add(size);
        }
        note[3] = count;
        note.resize(NOTE, 0);
        self.slot.store(ring + at as usize * NOTE, &note);
    }

    /// It knows how much there is in each place by a table of its own, besides the note.
    pub(crate) fn set_old_size(&mut self, queue: u8, at: u32, size: u16) {
        let own = place::OLD_SIZES + usize::from(queue) * SIZES;
        let mut store = |at: u32| {
            let place = own + at as usize * 2;
            self.slot.store(place, &size.to_le_bytes());
        };
        store(at);
        if at < AGAIN {
            store(SENDS + at);
        }
    }

    /// What is left to say of a frame that is already in its place, and of which `about` is said: where
    /// the card can write about it, and how long it is.
    pub(crate) fn finish_old_frame(&mut self, queue: u8, at: u32, own: usize, about: &[u8]) {
        const WRITTEN: usize = 8;
        const HOW: usize = 17;
        const WHERE: usize = 44;
        /// What goes after a frame, and what the encryption adds at its end.
        const MORE: usize = 8;
        const SIGNATURE: usize = 8;
        let written = self.address(own + WRITTEN);
        self.slot.set_word(own + WHERE, written);
        let size = usize::from(u16::from_le_bytes([about[0], about[1]]));
        let signature = if about[HOW] != 0 { SIGNATURE } else { 0 };
        let size = (size + signature + MORE).div_ceil(4);
        self.set_old_size(queue, at, size as u16);
    }
}
