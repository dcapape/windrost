//! Bluetooth, which is in the same chip and may use the same antenna. In 5 GHz each one has its own
//! part. In 2.4 GHz the chip shares the antenna out by itself, frame by frame, following what it is told
//! here: who goes first, and how long each one has, which `turns` chooses from what both are doing.

use crate::chip::Chip;
use crate::link::Link;
use crate::tables::turns::{self as tables, DISTURBS, First, Shares};
use crate::turns::{Limits, Turns, Way};
use crate::{Model, Result};
use wifi::Band;
use wifi_card::wide::Place;

/// Who the antenna is for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Whose {
    /// While it is not known yet.
    Bluetooth,
    Wifi,
    /// Whoever the chip decides each time.
    Both,
    Five,
}

/// Where the antenna is connected.
#[derive(Clone, Copy, PartialEq)]
enum To {
    Two,
    Five,
    Bluetooth,
    /// To both at once.
    Shared,
}

mod register {
    pub const FUNCTIONS: u16 = 0x02;
    pub const PINS: u16 = 0x40;
    pub const LIGHTS: u16 = 0x4C;
    pub const PADS: u16 = 0x64;
    pub const KIND: u16 = 0x67;
    pub const BUS: u16 = 0x70;
    pub const BOARD: u16 = 0xAA;
    pub const SWITCH: u16 = 0xCB4;
    pub const TURNED: u16 = 0xCBD;
    pub const SHARED: u16 = 0x1700;
    pub const SHARED_8723D: u16 = 0x7C0;
    /// Which of the two ways out of an RTL8723D is that of wifi, and whose its antenna is.
    pub const WAY_OUT: u16 = 0x948;
}

/// The register of who has permission to send.
const PERMISSIONS: u16 = 0x38;

/// What is left written for the program of Bluetooth.
mod said {
    pub const IS_NEW: u16 = 1 << 15;
    pub const ALWAYS: u16 = 1 << 1;
    pub const WORKS: u16 = 1 << 0 | 1 << 1;
    pub const NEEDS_ROOM: u16 = 1 << 2;
    pub const HAS_AMPLIFIER: u16 = 1 << 8;
    pub const HAS_TURNS: u16 = 1 << 9;
    pub const ANY_SPEED: u16 = 1 << 10;
}

/// What its program is told of this, after its number.
mod order {
    pub const TURN: u8 = 0x60;
    pub const ASK: u8 = 0x61;
    pub const IGNORE_WIFI: u8 = 0x63;
    pub const PLACE: u8 = 0x66;
    pub const TIMES: u8 = 0x69;
}

/// And of how the time is measured.
mod times {
    pub const DIVISION: u8 = 0x0B;
    pub const LONGER: u8 = 0x0C;
    pub const FIRST: u8 = 0x0D;
    pub const CHANGES: u8 = 0x07;
}

/// Inside the second radio of the RTL8822C, how it goes along with Bluetooth.
const OF_ANTENNA: u8 = 0x01;
/// What goes first in any case.
const PRIORITIES: u16 = 0x6CC;

impl<L: Link> Chip<L> {
    /// Where the registers that both share are asked for.
    fn shared(&self) -> u16 {
        match self.model {
            Model::Rtl8723d => register::SHARED_8723D,
            _ => register::SHARED,
        }
    }

    /// Reads one of the registers that both share.
    pub(crate) fn read_shared(&mut self, register: u16) -> Result<u32, L::Error> {
        const READS: u32 = 0x800F_0000;
        self.wait_for_shared()?;
        let at = self.shared();
        self.link.write(at, READS | u32::from(register))?;
        self.link.read(at + 8)
    }

    pub(crate) fn write_shared(&mut self, register: u16, value: u32) -> Result<(), L::Error> {
        const WRITES: u32 = 0xC00F_0000;
        self.wait_for_shared()?;
        let at = self.shared();
        self.link.write(at + 4, value)?;
        self.link.write(at, WRITES | u32::from(register))
    }

    fn wait_for_shared(&mut self) -> Result<(), L::Error> {
        const IS_FREE: u32 = 1 << 29;
        self.link.until(self.shared(), IS_FREE, IS_FREE, 50)
    }

    fn change_shared(&mut self, register: u16, mask: u32, value: u32) -> Result<(), L::Error> {
        let before = self.read_shared(register)?;
        self.write_shared(register, before & !mask | value & mask)
    }

    pub(crate) fn prepare_antenna(&mut self) -> Result<(), L::Error> {
        if self.model.is_older() {
            return match self.prepare_older_antenna()? {
                true => self.start_turns(),
                false => Ok(()),
            };
        }
        if self.model.has_four() {
            return self.prepare_antenna_8814a();
        }
        self.link.change_byte(register::FUNCTIONS, 0, 0b11)?;
        self.know_board()?;
        self.give_antenna(Whose::Bluetooth)?;
        self.share_out(true)?;
        self.link.write_byte(0xFF1A, 0)?;
        // Some pins that are only for testing.
        if self.model == Model::Rtl8723d {
            const TESTS: [(u16, u8); 8] = [
                (0x4E, 1 << 6),
                (0x67, 1 << 0),
                (0x4A, 1 << 4),
                (0x42, 1 << 1),
                (0x67, 1 << 1),
                (0x66, 1 << 7),
                (0x09, 1 << 1),
                (0x73, 1 << 3),
            ];
            for (at, bit) in TESTS {
                self.link.change_byte(at, bit, 0)?;
            }
        } else {
            self.link
                .change(register::PADS, 1 << 20 | 1 << 24 | 1 << 15, 0)?;
            self.link.change(register::PINS, 1 << 19, 0)?;
            let tests = match self.model {
                Model::Rtl8821c => 1 << 27 | 1 << 18,
                _ => 1 << 27,
            };
            self.link.change(register::BUS, tests, 0)?;
        }

        self.know_board()?;
        const ASKS_BLUETOOTH: u32 = 1 << 5 | 1 << 9;
        self.link
            .change_byte(crate::mac::BEACONS, 0, crate::mac::WITH_BEACONS)?;
        self.link.change_byte(0x790, 0x3F, 5)?;
        self.link.write_byte(0x778, 1)?;
        self.link.change(register::PINS, 0, ASKS_BLUETOOTH)?;
        if self.model == Model::Rtl8723d {
            self.link.change_byte(0x4C6, 0, 1 << 4)?;
        } else {
            self.link.change_byte(0x4C6, 1 << 5, 1 << 4)?;
            self.link.change_half(0x762, 0, 1 << 12)?;
        }
        if self.model == Model::Rtl8822c {
            self.link.change_byte(0x4FC, 0b11, 0)?;
            self.write_radio(1, OF_ANTENNA, !0, 0x40000)?;
        }
        self.set_priorities()?;

        let whose = match self.fuse.has_bluetooth {
            true => Whose::Both,
            false => Whose::Wifi,
        };
        self.give_antenna(whose)?;
        self.tell_bluetooth(said::WORKS, true)?;
        self.start_turns()
    }

    /// What answers and the beacons go first.
    pub(crate) fn set_priorities(&mut self) -> Result<(), L::Error> {
        const FIRST: u32 = 1 << 3 | 1 << 4 | 1 << 27;
        self.link.change(PRIORITIES, 0, FIRST)
    }

    fn start_turns(&mut self) -> Result<(), L::Error> {
        self.share_out(true)?;
        self.without_turns()?;
        if self.fuse.has_bluetooth {
            const NEVER: u8 = 1;
            self.turns = Turns::default();
            self.order(order::TIMES, &[times::LONGER, NEVER])?;
            self.look_at_bluetooth()?;
            self.ask_bluetooth()?;
        }
        Ok(())
    }

    pub(crate) fn ask_bluetooth(&mut self) -> Result<(), L::Error> {
        self.order(order::ASK, &[1])
    }

    /// Whether Bluetooth is on, which it leaves written.
    fn look_at_bluetooth(&mut self) -> Result<(), L::Error> {
        const IS_ON: u16 = 1 << 1;
        if self.model.is_older() {
            // It does not say it: it is believed to be on until it is seen doing nothing.
            let is_on = self.turns.is_on || self.older.still == 0;
            self.turns.set_on(is_on, self.link.now());
            return Ok(());
        }
        let is_on = self.link.read_half(register::BOARD)? & IS_ON != 0;
        self.turns.set_on(is_on, self.link.now());
        Ok(())
    }

    /// What has to be looked at every two seconds. `old` is how many things of 802.11b have been heard.
    pub(crate) fn look_at_both(&mut self, signal: Option<u8>, old: u32) -> Result<(), L::Error> {
        const URGENT: u16 = 0x770;
        const REST: u16 = 0x774;
        const COUNT: u16 = 0x76E;
        const STARTS_AGAIN: u8 = 1 << 3 | 1 << 2;
        if !self.fuse.has_bluetooth || self.model == Model::Rtl8812a {
            return Ok(());
        }
        self.look_at_bluetooth()?;
        let halves = |both: u32| [both as u16, (both >> 16) as u16];
        self.turns.counts.urgent = halves(self.link.read(URGENT)?);
        self.turns.counts.rest = halves(self.link.read(REST)?);
        self.link.write_byte(COUNT, STARTS_AGAIN)?;
        let near = self.model.traits().near;
        self.turns.look(signal, near, old, self.link.now());
        match self.model.is_older() {
            true => self.watch_older_bluetooth(),
            false => Ok(()),
        }
    }

    /// Chooses how the time is shared, and if it is not as it was, the chip is told.
    pub(crate) fn take_turns(&mut self) -> Result<(), L::Error> {
        let has_turns = self.fuse.has_bluetooth && self.model != Model::Rtl8812a;
        let Some(channel) = self.channel().filter(|_| has_turns) else {
            return Ok(());
        };
        if core::mem::take(&mut self.turns.asks_look) {
            self.look_at_bluetooth()?;
        }
        if core::mem::take(&mut self.turns.has_forgotten) {
            self.say_place(self.is_in())?;
        }
        if core::mem::take(&mut self.turns.is_deaf) {
            self.order(order::IGNORE_WIFI, &[0])?;
        }
        let now = self.link.now();
        let (is_in, is_searching) = (self.is_in(), self.is_searching());
        let moment = self.turns.moment(channel.band, is_in, is_searching, now);
        let is_five = channel.band != Band::Two;
        let way = moment.choose(self.fuse.shares_antenna);
        self.tell_bluetooth(said::NEEDS_ROOM, moment.wants_room())?;
        let before = self.turns.now.replace((way, channel.band));
        if before.is_none_or(|(_, band)| band != channel.band) {
            self.wait_for_calibration()?;
            self.give_antenna(if is_five { Whose::Five } else { Whose::Both })?;
        }
        if is_five {
            self.tell_bluetooth(said::ANY_SPEED, true)?;
        }
        if before != Some((way, channel.band)) {
            self.share_time(way)?;
        }
        self.limit(moment.is_limited())
    }

    fn shares(&self) -> &'static Shares {
        match (self.model, self.fuse.shares_antenna) {
            (Model::Rtl8821c | Model::Rtl8821a | Model::Rtl8812a, true) => {
                &tables::RTL8821C_TOGETHER
            }
            (Model::Rtl8821c, false) => &tables::RTL8821C_APART,
            (Model::Rtl8821a | Model::Rtl8812a, false) => &tables::RTL8821A_APART,
            // It has no Bluetooth.
            (Model::Rtl8822b | Model::Rtl8814a, true) => &tables::RTL8822B_TOGETHER,
            (Model::Rtl8822b | Model::Rtl8814a, false) => &tables::RTL8822B_APART,
            (Model::Rtl8723d, true) => &tables::RTL8723D_TOGETHER,
            (Model::Rtl8723d, false) => &tables::RTL8723D_APART,
            (Model::Rtl8822c, true) => &tables::RTL8822C_TOGETHER,
            (Model::Rtl8822c, false) => &tables::RTL8822C_APART,
        }
    }

    fn share_time(&mut self, way: Way) -> Result<(), L::Error> {
        /// Who goes first every other time.
        const OTHER: u32 = 0x5A5A_5AAA;
        /// The turn is one of those in which its program changes who goes first.
        const CHANGES: u8 = 1 << 2;
        const EACH: u8 = 1;
        let shares = self.shares();
        let first = shares.first[usize::from(way.first)];
        let turn = shares.turns[usize::from(way.turn)];
        self.set_first(first)?;
        let had_changed = core::mem::replace(&mut self.turns.changes, turn[0] & CHANGES != 0);
        if way.changes || had_changed {
            let [a, b, c, d] = first[1].to_le_bytes();
            self.order(order::TIMES, &[times::FIRST, 1, a, b, c, d])?;
        }
        if way.changes {
            let [a, b, c, d] = OTHER.to_le_bytes();
            self.order(order::TIMES, &[times::CHANGES, EACH, a, b, c, d])?;
        }
        if self.turns.is_in_four != way.is_in_four {
            self.turns.is_in_four = way.is_in_four;
            let joined = self.joined();
            let interval = joined.map_or(0, |joined| joined.network.interval);
            let division = division(way.is_in_four, interval);
            self.order(order::TIMES, &[times::DIVISION, division])?;
        }
        let has_turns = self.turns.trusts_turns(self.link.now());
        self.tell_bluetooth(said::HAS_TURNS, has_turns)?;
        self.order(order::TURN, &turn)
    }

    /// While Bluetooth has a lot to do, what does not arrive is tried fewer times and never waits for
    /// long.
    fn limit(&mut self, is_limited: bool) -> Result<(), L::Error> {
        const SPEEDS: [u16; 2] = [0x430, 0x434];
        const TIMES: u16 = 0x42A;
        const LONGEST: u16 = 0x455;
        const EXPIRES: u16 = 0x426;
        const HOW: u16 = 0x45E;
        const KNOWS_BLUETOOTH: u8 = 1 << 3;
        if self.model.is_older() || self.turns.limited.is_some() == is_limited {
            return Ok(());
        }
        let link = &mut self.link;
        let (all, set, limits) = match self.turns.limited.take() {
            Some(before) => (0xF, 0, before),
            None => {
                self.turns.limited = Some(Limits {
                    speeds: [link.read(SPEEDS[0])?, link.read(SPEEDS[1])?],
                    times: link.read_half(TIMES)?,
                    longest: link.read_byte(LONGEST)?,
                });
                let limits = Limits {
                    speeds: [0x0100_0000, 0x0403_0201],
                    times: 0x0808,
                    longest: 0x20,
                };
                (0, 0xF, limits)
            }
        };
        let knows = if is_limited { KNOWS_BLUETOOTH } else { 0 };
        link.change_byte(HOW, KNOWS_BLUETOOTH, knows)?;
        link.change_byte(EXPIRES, all, set)?;
        link.write_half(TIMES, limits.times)?;
        for (register, value) in SPEEDS.into_iter().zip(limits.speeds) {
            link.write(register, value)?;
        }
        link.write_byte(LONGEST, limits.longest)
    }

    /// It has come into a network, or it has left it: Bluetooth has to know which channel to avoid.
    pub(crate) fn say_place(&mut self, is_in: bool) -> Result<(), L::Error> {
        const HEARS_OLD: u32 = 1 << 28;
        if !self.fuse.has_bluetooth || self.model == Model::Rtl8812a {
            return Ok(());
        }
        let is_two = is_in && self.is_in_two();
        let first = if is_two { HEARS_OLD } else { 0 };
        self.link.change(PRIORITIES, HEARS_OLD, first)?;
        let own = self.place.filter(|_| is_in);
        let place = place(own, self.model, self.fuse.shares_antenna);
        self.order(order::PLACE, &place)
    }

    /// The antenna cannot be moved while one of the two is measuring its radio.
    fn wait_for_calibration(&mut self) -> Result<(), L::Error> {
        const OF_WIFI: u16 = 0x49C;
        const IS_MEASURED: u8 = 1 << 0;
        const OF_BLUETOOTH: u16 = 1 << 5;
        const PATIENCE: u64 = 600;
        const EACH: u64 = 10;
        let goes_through = match self.model {
            Model::Rtl8821c => self.fuse.is_through_bluetooth(),
            Model::Rtl8822b | Model::Rtl8812a | Model::Rtl8821a | Model::Rtl8814a => false,
            Model::Rtl8822c => self.fuse.shares_antenna,
            Model::Rtl8723d => true,
        };
        if !goes_through || self.turns.is_stuck {
            return Ok(());
        }
        let start = self.link.now();
        while self.link.read_half(register::BOARD)? & OF_BLUETOOTH != 0
            || self.link.read_byte(OF_WIFI)? & IS_MEASURED != 0
        {
            if self.link.now().saturating_sub(start) > PATIENCE {
                self.turns.is_stuck = true;
                break;
            }
            self.link.sleep(EACH);
        }
        Ok(())
    }

    /// Bluetooth has the antenna for itself again.
    pub(crate) fn return_antenna(&mut self) -> Result<(), L::Error> {
        self.link.write_half(register::BOARD, said::IS_NEW)
    }

    fn know_board(&mut self) -> Result<(), L::Error> {
        if self.model == Model::Rtl8821c {
            return Ok(());
        }
        const ALONE: u32 = 1 << 7;
        if self.model == Model::Rtl8822b {
            self.tell_bluetooth(said::HAS_AMPLIFIER, self.fuse.board == 2)?;
            self.link.write_byte(0x974, 0xFF)?;
            self.link.change_byte(0x1991, 0b11, 0)?;
            self.link.change_byte(0xCBE, 1 << 3, 0)?;
        }
        if self.model == Model::Rtl8723d {
            let how = match (self.fuse.shares_antenna, self.fuse.is_second) {
                (true, true) => 0x80,
                (true, false) => 0x200,
                (false, true) => 0x280,
                (false, false) => 0,
            };
            self.link.write_half(register::WAY_OUT, how)?;
        }
        self.change_shared(PERMISSIONS, ALONE, 0)?;
        self.change_shared(0xA0, 0xFFFF, 0xFFFF)?;
        self.change_shared(0xA4, 0xFFFF, 0xFFFF)
    }

    fn tell_bluetooth(&mut self, what: u16, is_so: bool) -> Result<(), L::Error> {
        if self.model.is_older() {
            return Ok(());
        }
        let before = self.said;
        let said = if is_so { before | what } else { before & !what } | said::ALWAYS;
        if said != before {
            self.said = said;
            self.link.write_half(register::BOARD, said | said::IS_NEW)?;
        }
        Ok(())
    }

    fn give_antenna(&mut self, whose: Whose) -> Result<(), L::Error> {
        if self.model.is_older() {
            return self.give_older_antenna(whose);
        }
        const OF_BLUETOOTH: u32 = 0xCC00;
        const OF_WIFI: u32 = 0x3300;
        const NEVER: u32 = 0x5555;
        const ALWAYS: u32 = 0xFFFF;
        const DECIDES: u8 = 1 << 2;
        let permissions = match whose {
            Whose::Bluetooth => None,
            Whose::Wifi => Some((NEVER, ALWAYS)),
            Whose::Both => Some((0, 0)),
            Whose::Five => Some((0, ALWAYS)),
        };
        if let Some((bluetooth, wifi)) = permissions {
            self.change_shared(PERMISSIONS, OF_BLUETOOTH, bluetooth)?;
            self.change_shared(PERMISSIONS, OF_WIFI, wifi)?;
        }
        let set = if permissions.is_some() { DECIDES } else { 0 };
        self.link.change_byte(register::BUS + 3, DECIDES, set)?;
        if self.model == Model::Rtl8723d {
            // It has no switch: this is who its radio is for.
            const OF_WIFI: u8 = 1 << 7;
            let set = if permissions.is_some() { OF_WIFI } else { 0 };
            return self.link.change_byte(register::KIND, OF_WIFI, set);
        }
        let to = match whose {
            Whose::Bluetooth => Some(To::Bluetooth),
            Whose::Wifi => Some(To::Two),
            Whose::Five => Some(To::Five),
            Whose::Both => None,
        };
        self.connect_antenna(to)
    }

    /// Moves the switch of the antenna, or lets the chip do it.
    fn connect_antenna(&mut self, to: Option<To>) -> Result<(), L::Error> {
        const BY_CHIP: u8 = 0x66;
        const BY_HAND: u8 = 0x77;
        let board = self.fuse.board;
        let is_first = self.model == Model::Rtl8821c;
        if self.model == Model::Rtl8822c {
            return self.connect_radio_8822c();
        }
        if is_first && board == 6 {
            // It has no switch.
            return Ok(());
        }
        // One board has it the other way round.
        let is_reversed = is_first && board == 4;
        let to = match (is_first, board) {
            (true, 2) => Some(To::Shared),
            (true, 4) => Some(To::Five),
            _ => to,
        };
        let how = match to {
            None | Some(To::Two) => 2,
            Some(To::Shared) if !matches!(board, 2 | 4) => 3,
            Some(To::Shared) => 2,
            Some(To::Five | To::Bluetooth) => 1,
        };
        let how = if is_reversed { how ^ 0b11 } else { how };
        let by = if to.is_none() { BY_CHIP } else { BY_HAND };
        self.link.change(register::LIGHTS, 1 << 23, 1 << 24)?;
        self.link.write_byte(register::SWITCH, by)?;
        if is_first {
            self.link.put(register::SWITCH, 0xF << 28, how)?;
            self.link.change_byte(register::KIND, 0, 1 << 5 | 1 << 4)
        } else {
            self.link.change_byte(register::TURNED, 0b11, how as u8)
        }
    }

    /// This one has no switch: it is its second radio that listens, or not, to who has the antenna.
    fn connect_radio_8822c(&mut self) -> Result<(), L::Error> {
        const VERSION: u16 = 0xF1;
        const OLDEST: u32 = 0x21;
        const IS_SHARED: u32 = 1 << 13;
        const IGNORES: u8 = 1 << 3;
        let version = self.link.read_byte(VERSION)? >> 4;
        let is_shared = self.fuse.shares_antenna;
        let is_five = !self.is_in_two();
        let mut own = 0x40000;
        if version == 0 && is_five {
            own |= OLDEST;
        }
        if is_shared {
            own |= IS_SHARED;
        }
        self.write_radio(1, OF_ANTENNA, !0, own)?;
        let link = &mut self.link;
        link.change_byte(0x1C32, 0, 1 << 6)?;
        link.change_byte(0x1C39, 1 << 4, 0)?;
        link.change_byte(0x1C3B, 0, 1 << 4)?;
        link.change_byte(0x4160, 0, IGNORES)?;
        let is_apart = is_five || !is_shared;
        let ignores = is_apart && version < 3;
        link.change_byte(0x1860, IGNORES, if ignores { IGNORES } else { 0 })?;
        if version >= 3 {
            link.change_byte(0x1CA7, IGNORES, if is_apart { IGNORES } else { 0 })?;
        }
        Ok(())
    }

    /// Who goes first when both want to send.
    pub(crate) fn share_out(&mut self, is_two: bool) -> Result<(), L::Error> {
        const EQUAL: u32 = 0x5555_5555;
        const WIFI: u32 = 0xFFFF_FFFF;
        let is_shared = self.fuse.shares_antenna;
        let is_first = matches!(self.model, Model::Rtl8821c | Model::Rtl8821a);
        let table = match (is_shared, is_two || is_first) {
            (true, true) => EQUAL,
            _ => WIFI,
        };
        self.set_first([table; 2])
    }

    fn set_first(&mut self, [bluetooth, wifi]: First) -> Result<(), L::Error> {
        const BREAKS: u32 = 0xF0FF_FFFF;
        self.link.write(0x6C0, bluetooth)?;
        self.link.write(0x6C4, wifi)?;
        self.link.write(0x6C8, BREAKS)
    }

    fn without_turns(&mut self) -> Result<(), L::Error> {
        let none = &self.shares().turns[0];
        self.order(order::TURN, none)
    }
}

/// How the time is divided, given how long goes by between the beacons of the network.
fn division(is_in_four: bool, interval: u16) -> u8 {
    const FOUR: u8 = 0xC1;
    const TWO: u8 = 1;
    const BY_HUNDREDS: u8 = 1 << 7;
    const MOST: u16 = 0x3F;
    match interval {
        ..120 if is_in_four => FOUR,
        1..80 => 100_u16.div_ceil(interval) as u8,
        180.. => {
            let whole = interval / 100 - u16::from(interval % 100 <= 80);
            BY_HUNDREDS | whole.min(MOST) as u8
        }
        _ => TWO,
    }
}

/// What Bluetooth has to avoid: of which kind, where and how much. With the same antenna it already
/// has its turns.
fn place(own: Option<Place>, model: Model, shares_antenna: bool) -> [u8; 3] {
    let width = if model.has_small_processor() {
        0x20
    } else {
        0x24
    };
    match own {
        None => [0; 3],
        Some(own) if own.channel.band == Band::Two => match shares_antenna {
            true => [0; 3],
            false => [1, own.channel.number, width],
        },
        Some(own) => {
            let number = own.center();
            let mut all = DISTURBS.iter();
            match all.find(|one| model == Model::Rtl8822b && one[0] == number) {
                Some(&[_, at, width]) => [3, at, width],
                None => [0, number, own.width as u8],
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wifi::Channel;
    use wifi_card::wide::Width;

    #[test]
    fn the_time_is_divided_by_the_beacons() {
        assert_eq!([0, 100, 119].map(|one| division(true, one)), [0xC1; 3]);
        assert_eq!([0, 100, 179].map(|one| division(false, one)), [1; 3]);
        assert_eq!([30, 50].map(|one| division(false, one)), [4, 2]);
        assert_eq!(
            [180, 200, 290].map(|one| division(true, one)),
            [0x80, 0x81, 0x82]
        );
    }

    #[test]
    fn bluetooth_avoids_the_channel() {
        let at = |band, number| Some(Place::narrow(Channel { band, number }));
        assert_eq!(place(at(Band::Two, 6), Model::Rtl8821c, true), [0; 3]);
        assert_eq!(
            place(at(Band::Two, 6), Model::Rtl8821c, false),
            [1, 6, 0x24]
        );
        assert_eq!(
            place(at(Band::Five, 149), Model::Rtl8822b, true),
            [3, 62, 8]
        );
        assert_eq!(place(at(Band::Five, 36), Model::Rtl8822b, true), [0, 36, 0]);
        let mut wide = at(Band::Five, 36);
        wide.as_mut().unwrap().width = Width::Eighty;
        assert_eq!(place(wide, Model::Rtl8821c, true), [0, 42, 2]);
        assert_eq!(place(None, Model::Rtl8822b, false), [0; 3]);
    }
}
