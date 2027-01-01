//! Whose turn it is in 2.4 GHz, when Bluetooth is in the same chip. Its program says what it is doing,
//! and with that and with what wifi is doing one of the ways of sharing the time is chosen. Here it is
//! only chosen: `coex` is the one that tells the chip.

use wifi::Band;

/// The devices that Bluetooth has, and whether it is looking for more.
mod does {
    pub const IS_CONNECTED: u8 = 1 << 0;
    pub const HAS_CALL: u8 = 1 << 1;
    pub const SEARCHES: u8 = 1 << 2;
    pub const HAS_INPUT: u8 = 1 << 5;
    pub const HAS_MUSIC: u8 = 1 << 6;
    pub const HAS_FILES: u8 = 1 << 7;
    /// It is being tested.
    pub const EVERYTHING: u8 = 0xFF;
}

/// The six bytes in which Bluetooth says what it is doing.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct Info(pub [u8; 6]);

impl Info {
    fn does(self, what: u8) -> bool {
        self.0[0] & what != 0
    }

    fn has(self, byte: usize, bit: u8) -> bool {
        self.0[byte] & 1 << bit != 0
    }

    fn is_searching(self) -> bool {
        self.does(does::SEARCHES)
    }

    /// It is calling a device, instead of looking for the ones that there are.
    fn is_calling(self) -> bool {
        self.has(1, 7)
    }

    fn is_simple(self) -> bool {
        self.has(3, 0)
    }

    /// It has started again and does not know where wifi is.
    pub fn has_forgotten(self) -> bool {
        self.has(3, 1)
    }

    fn is_connecting(self) -> bool {
        self.has(3, 2)
    }

    /// It does not listen to what wifi asks for, without having a reason.
    pub fn is_deaf(self) -> bool {
        self.has(3, 3) && !self.is_connecting()
    }

    fn has_several(self) -> bool {
        self.has(3, 7)
    }

    fn plays_now(self) -> bool {
        self.has(4, 2)
    }

    fn is_guest(self) -> bool {
        self.has(4, 3)
    }

    fn input_slots(self) -> u8 {
        self.0[4] >> 4 & 0b11
    }

    fn inputs(self) -> u8 {
        self.0[4] >> 6
    }

    /// The music comes to this computer.
    fn is_speaker(self) -> bool {
        self.has(5, 7)
    }

    /// How many kinds of devices it has.
    fn kinds(self) -> u32 {
        use does::{HAS_CALL, HAS_FILES, HAS_INPUT, HAS_MUSIC};
        match self.does(does::IS_CONNECTED) {
            true => (self.0[0] & (HAS_CALL | HAS_FILES | HAS_INPUT | HAS_MUSIC)).count_ones(),
            false => 0,
        }
    }

    fn has_kind(self, kind: u8) -> bool {
        self.does(does::IS_CONNECTED) && self.does(kind)
    }

    /// It has devices or it wants them, but it is not doing anything with them.
    fn is_idle(self) -> bool {
        !self.is_searching() && (!self.does(does::IS_CONNECTED) || self.0[0] == does::IS_CONNECTED)
    }

    fn needs_room(self) -> bool {
        self.does(does::IS_CONNECTED) || self.is_searching()
    }
}

/// What it has sent and received in the last two seconds, first the urgent things.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct Counts {
    pub urgent: [u16; 2],
    pub rest: [u16; 2],
}

impl Counts {
    fn rest(self) -> u32 {
        self.rest.into_iter().map(u32::from).sum()
    }
}

/// Everything that counts to choose.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moment {
    pub band: Band,
    pub is_bluetooth_on: bool,
    pub info: Info,
    pub counts: Counts,
    /// It is connecting to one of its devices, or it was a moment ago.
    pub is_pairing: bool,
    pub had_several: bool,
    /// Wifi is in a network, coming into it, or looking for them.
    pub is_in: bool,
    pub is_joining: bool,
    pub is_searching: bool,
    /// A lot goes by, or it did a moment ago.
    pub is_busy: bool,
    pub is_near: bool,
    pub is_noisy: bool,
    /// The network speaks with the speeds of 802.11b.
    pub is_old: bool,
}

/// How the time is shared: the numbers of the tables of the manufacturer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Way {
    /// Who goes first.
    pub first: u8,
    /// How long each one has.
    pub turn: u8,
    /// The time is divided in four, and not in two.
    pub is_in_four: bool,
    /// The program changes who goes first as it goes along.
    pub changes: bool,
}

const fn way(first: u8, turn: u8) -> Way {
    Way {
        first,
        turn,
        is_in_four: false,
        changes: false,
    }
}

impl Way {
    const fn in_four(self) -> Self {
        Self {
            is_in_four: true,
            ..self
        }
    }

    const fn changing(self) -> Self {
        Self {
            changes: true,
            ..self
        }
    }
}

impl Moment {
    /// Bluetooth may break what wifi sends, and it has to try again and lose less each time.
    pub fn is_limited(&self) -> bool {
        self.band == Band::Two && self.is_bluetooth_on && self.info.needs_room()
    }

    /// Wifi asks Bluetooth to leave it more room.
    pub fn wants_room(&self) -> bool {
        self.is_searching || self.is_joining || self.is_busy
    }

    pub fn choose(&self, shares_antenna: bool) -> Way {
        match shares_antenna {
            true => self.with_one(),
            false => self.with_two(),
        }
    }

    fn is_being_tested(&self) -> bool {
        self.info.0[0] == does::EVERYTHING
    }

    /// The same antenna for both.
    fn with_one(&self) -> Way {
        let Self { info, is_busy, .. } = *self;
        if self.band != Band::Two {
            return way(0, 0);
        }
        if !self.is_bluetooth_on {
            return way(if self.is_in { 2 } else { 1 }, 0);
        }
        if self.is_being_tested() {
            return way(2, 0);
        }
        if self.is_pairing {
            return match is_busy {
                true if info.has_kind(does::HAS_INPUT) && info.kinds() == 1 => {
                    way(26, 20).in_four()
                }
                true => way(26, 20),
                false => way(1, 0),
            };
        }
        let has_music = info.has_kind(does::HAS_MUSIC);
        if info.is_searching() {
            return match (self.is_searching || self.is_joining, is_busy) {
                (true, _) if info.kinds() > 0 => way(15, 10),
                (true, _) if self.is_joining => way(15, 6),
                (true, _) if !info.is_calling() => way(15, 8),
                (true, _) => way(15, 9),
                (_, true) if info.kinds() == 0 => way(12, 18),
                (_, true) if info.kinds() == 1 && !has_music => way(12, 20).in_four(),
                (_, true) => way(12, 26).in_four(),
                _ if self.is_in => way(9, 27),
                _ => way(1, 0),
            };
        }
        if info.is_idle() && self.is_in {
            const A_LOT: u32 = 250;
            return match (is_busy, info.does(does::IS_CONNECTED)) {
                (false, _) => way(10, 3),
                (true, true) => way(12, 7),
                (true, false) if self.counts.rest() > A_LOT => way(11, 17),
                (true, false) => way(11, 7),
            };
        }
        if self.is_searching || self.is_joining {
            return match has_music {
                true => way(if is_busy { 26 } else { 9 }, 11).in_four(),
                false => way(9, 7),
            };
        }
        if !self.is_in {
            return way(1, 0);
        }
        let has_room = is_busy && !self.is_noisy;
        match self.devices() {
            Devices::Nothing if !is_busy => way(10, 3),
            Devices::Nothing => way(12, 7),
            Devices::Call => way(10, 5),
            Devices::Input => self.input_with_one(),
            Devices::Music if info.is_speaker() => way(28, if is_busy { 20 } else { 26 }),
            Devices::Music => {
                way(if has_room { 12 } else { 9 }, if is_busy { 13 } else { 14 }).in_four()
            }
            Devices::Files => way(
                if has_room { 14 } else { 10 },
                if is_busy { 17 } else { 20 },
            ),
            Devices::MusicAndInput => {
                let first = if info.is_simple() && !self.is_simple_input() {
                    26
                } else {
                    9
                };
                match is_busy {
                    false => way(first, 14).in_four(),
                    true if self.is_fast_input() => way(first, 23).in_four().changing(),
                    true => way(first, 13).in_four(),
                }
            }
            Devices::MusicAndFiles => way(
                if has_room { 14 } else { 10 },
                if is_busy { 15 } else { 20 },
            ),
            Devices::FilesAndInput => way(9, if is_busy { 18 } else { 19 }),
            Devices::Everything => way(10, if is_busy { 15 } else { 20 }),
        }
    }

    /// A keyboard or a mouse of those that speak little, which say that they are what they are not.
    fn is_simple_input(&self) -> bool {
        const FEW: u16 = 100;
        let [sent, received] = self.counts.urgent;
        self.info.is_simple()
            && self.info.input_slots() == 1
            && received.saturating_add(FEW) < sent
            && received < FEW
    }

    /// One that wants to speak very often.
    fn is_fast_input(&self) -> bool {
        self.info.inputs() > 0 && self.info.input_slots() >= 2
    }

    fn input_with_one(&self) -> Way {
        const A_LOT: u32 = 360;
        let Self { info, is_busy, .. } = *self;
        if info.is_simple() && !self.is_simple_input() {
            return way(26, 2);
        }
        if info.plays_now() {
            return way(9, 18);
        }
        let is_loaded = self.counts.rest() > A_LOT || info.is_guest() || self.had_several;
        if info.kinds() == 1 && info.has_several() && is_loaded {
            return way(if is_busy && self.is_old { 13 } else { 12 }, 26);
        }
        match is_busy {
            true if self.is_fast_input() => way(32, 27).in_four().changing(),
            true if self.is_simple_input() => way(36, 0),
            _ => way(9, 9),
        }
    }

    /// Each one with its own. They are still too close to each other.
    fn with_two(&self) -> Way {
        let Self { info, is_busy, .. } = *self;
        const ALONE: Way = way(0, 0);
        if self.band != Band::Two || !self.is_bluetooth_on || self.is_being_tested() {
            return ALONE;
        }
        if self.is_pairing {
            return way(if is_busy { 15 } else { 0 }, 0);
        }
        if info.is_searching() {
            return match (self.is_searching || self.is_joining, is_busy) {
                (true, _) if info.kinds() > 0 => way(14, 10),
                (true, _) if self.is_joining => way(14, 6),
                (true, _) if !info.is_calling() => way(14, 8),
                (true, _) => way(14, 9),
                (_, true) => way(14, 21),
                _ => way(1, 0),
            };
        }
        if info.is_idle() && self.is_in {
            return way(12, if is_busy { 3 } else { 4 });
        }
        if self.is_searching || self.is_joining {
            return match info.has_kind(does::HAS_MUSIC) {
                true => way(12, 11).in_four(),
                false => way(12, 7),
            };
        }
        if !self.is_in {
            return ALONE;
        }
        let with_music = if self.is_near { 12 } else { 13 };
        let is_simple = info.is_simple() && !self.is_simple_input();
        match self.devices() {
            Devices::Nothing => way(12, if is_busy { 3 } else { 4 }),
            Devices::Call if info.has_several() => way(12, 17),
            Devices::Call => way(5, 0),
            Devices::Input if is_simple => way(21, 2),
            Devices::Input => way(13, if info.plays_now() { 18 } else { 4 }),
            Devices::Music if info.is_speaker() => way(19, 20),
            Devices::Music => way(12, with_music).in_four(),
            Devices::Files => way(12, if is_busy { 17 } else { 19 }),
            Devices::MusicAndInput => way(if is_simple { 21 } else { 13 }, with_music).in_four(),
            Devices::MusicAndFiles => way(12, if is_busy { 15 } else { 20 }),
            Devices::FilesAndInput => way(13, if is_busy { 17 } else { 19 }),
            Devices::Everything => way(13, if is_busy { 15 } else { 20 }),
        }
    }

    /// A call together with something else counts as a keyboard, which also cannot wait.
    fn devices(&self) -> Devices {
        let info = self.info;
        let has = |kind| info.has_kind(kind);
        let has_input = has(does::HAS_INPUT) || has(does::HAS_CALL);
        match (has_input, has(does::HAS_MUSIC), has(does::HAS_FILES)) {
            (false, false, false) => Devices::Nothing,
            (true, false, false) if has(does::HAS_INPUT) => Devices::Input,
            (true, false, false) => Devices::Call,
            // There may be more than the ones that it says.
            (false, true, false) if info.has_several() && info.inputs() > 0 => {
                Devices::MusicAndInput
            }
            (false, true, false) if info.has_several() => Devices::MusicAndFiles,
            (false, true, false) => Devices::Music,
            (false, false, true) => Devices::Files,
            (true, true, false) => Devices::MusicAndInput,
            (false, true, true) => Devices::MusicAndFiles,
            (true, false, true) => Devices::FilesAndInput,
            (true, true, true) => Devices::Everything,
        }
    }
}

enum Devices {
    Nothing,
    Call,
    Input,
    Music,
    Files,
    MusicAndInput,
    MusicAndFiles,
    FilesAndInput,
    Everything,
}

/// What is remembered from one time to the next.
#[derive(Default)]
pub(crate) struct Turns {
    pub is_on: bool,
    /// Since when, to know whether it is still finding its devices.
    on_since: u64,
    pub info: Info,
    /// What it has said while coming into a network, which waits until it has been done.
    waiting: Option<Info>,
    pub counts: Counts,
    pairing_until: u64,
    several_until: u64,
    search_until: u64,
    joining_until: u64,
    busy_until: u64,
    frames: [u32; 2],
    is_busy_now: bool,
    is_near: bool,
    pub is_old: bool,
    /// How many times in a row it has been quiet, not so much, or noisy.
    noise: [u8; 3],
    /// It has to be told again where wifi is.
    pub has_forgotten: bool,
    pub is_deaf: bool,
    /// It has said that it has been turned on or off.
    pub asks_look: bool,
    pub now: Option<(Way, Band)>,
    pub changes: bool,
    pub is_in_four: bool,
    /// What there was before limiting it.
    pub limited: Option<Limits>,
    /// The antenna is not waited for any more, because it never comes.
    pub is_stuck: bool,
}

/// How many times it tries again, with which speeds, and how long it may take.
#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub speeds: [u32; 2],
    pub times: u16,
    pub longest: u8,
}

impl Turns {
    pub fn set_on(&mut self, is_on: bool, now: u64) {
        if self.is_on != is_on {
            (self.is_on, self.on_since) = (is_on, now);
            if !is_on {
                (self.info, self.waiting) = Default::default();
            }
        }
    }

    /// What its program says, and where it has it from.
    pub fn hear(&mut self, news: &[u8], now: u64) {
        const ANSWER: u8 = 1;
        const BY_ITSELF: u8 = 2;
        const BOARD: u8 = 4;
        let [from, about @ ..] = news else {
            return;
        };
        match from & 0xF {
            BOARD => self.asks_look = true,
            ANSWER | BY_ITSELF => {
                self.set_on(true, now);
                let Ok(about) = about.try_into() else {
                    return;
                };
                self.know(Info(about), now);
            }
            _ => {}
        }
    }

    fn know(&mut self, info: Info, now: u64) {
        const STARTING: u64 = 15_000;
        const LONG: u64 = 6000;
        const SHORT: u64 = 1000;
        const AFTER_SEVERAL: u64 = 3000;
        const AFTER_SEARCH: u64 = 4000;
        let before = self.waiting.unwrap_or(self.info);
        if before == info {
            return;
        }
        if info.is_connecting() {
            let is_starting = now < self.on_since + STARTING;
            self.pairing_until = now + if is_starting { LONG } else { SHORT };
        }
        if before.has_several() && !info.has_several() {
            self.several_until = now + AFTER_SEVERAL;
        }
        if before.is_searching() && !info.is_searching() {
            self.search_until = now + AFTER_SEARCH;
        }
        self.has_forgotten |= info.has_forgotten();
        self.is_deaf |= info.is_deaf();
        if now < self.joining_until && !info.is_connecting() {
            self.waiting = Some(info);
        } else {
            (self.info, self.waiting) = (info, None);
        }
    }

    pub fn start_joining(&mut self, now: u64) {
        const LONGEST: u64 = 5000;
        self.joining_until = now + LONGEST;
    }

    pub fn finish_joining(&mut self) {
        self.joining_until = 0;
    }

    /// Something has gone out, or has arrived.
    pub fn count(&mut self, has_arrived: bool) {
        self.frames[usize::from(has_arrived)] += 1;
    }

    /// What has gone by since the last time, how the network is heard, and how many things of 802.11b.
    pub fn look(&mut self, signal: Option<u8>, near: u8, old: u32, now: u64) {
        const MANY: u32 = 100;
        const STILL: u64 = 12_000;
        const MARGIN: u8 = 2;
        const QUIET: u32 = 100;
        const NOISY: u32 = 250;
        const TIMES: u8 = 5;
        self.is_busy_now = self.frames.iter().any(|&one| one > MANY);
        self.frames = [0; 2];
        if self.is_busy_now {
            self.busy_until = now + STILL;
        }
        let margin = if self.is_near { 0 } else { MARGIN };
        self.is_near = signal.is_some_and(|signal| signal >= near + margin);
        if now >= self.busy_until {
            let which = match old {
                ..QUIET => 0,
                QUIET..=NOISY => 1,
                _ => 2,
            };
            let times = (self.noise[which] + 1).min(TIMES);
            if times == TIMES {
                self.noise = [0; 3];
            }
            self.noise[which] = times;
        }
    }

    /// Bluetooth is told that the turns are not for it to rely on.
    pub fn trusts_turns(&self, now: u64) -> bool {
        let is_busy_with_music = self.info.has_kind(does::HAS_MUSIC)
            && (self.info.is_searching() || now < self.search_until || self.info.has_several());
        self.is_busy_now && !is_busy_with_music
    }

    pub fn moment(&mut self, band: Band, is_in: bool, is_searching: bool, now: u64) -> Moment {
        const TIMES: u8 = 5;
        let is_joining = now < self.joining_until;
        if !is_joining && let Some(info) = self.waiting.take() {
            self.info = info;
        }
        Moment {
            band,
            is_bluetooth_on: self.is_on,
            info: self.info,
            counts: self.counts,
            is_pairing: now < self.pairing_until,
            had_several: now < self.several_until,
            is_in,
            is_joining,
            is_searching,
            is_busy: now < self.busy_until,
            is_near: self.is_near,
            is_noisy: self.noise[1..].contains(&TIMES),
            is_old: self.is_old,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MUSIC: u8 = does::IS_CONNECTED | does::HAS_MUSIC | 1 << 3;

    fn news(info: [u8; 6]) -> Vec<u8> {
        [&[2][..], &info].concat()
    }

    extern crate alloc;
    use alloc::vec::Vec;

    #[test]
    fn it_depends_on_what_both_do() {
        let mut turns = Turns::default();
        let mut choose = |info, is_in, is_searching, now| {
            turns.hear(&news(info), now);
            let moment = turns.moment(Band::Two, is_in, is_searching, now);
            (moment.choose(true), moment.choose(false))
        };
        assert_eq!(choose([0; 6], true, false, 0), (way(10, 3), way(12, 4)));
        assert_eq!(choose([0; 6], false, false, 0), (way(1, 0), way(0, 0)));
        let music = [MUSIC, 0, 0, 0, 0, 0];
        assert_eq!(
            choose(music, true, false, 0),
            (way(9, 14).in_four(), way(12, 13).in_four())
        );
        assert_eq!(
            choose(music, true, true, 0),
            (way(9, 11).in_four(), way(12, 11).in_four())
        );
        // With a mouse too, and looking for more.
        let more = [MUSIC | does::HAS_INPUT, 0, 0, 0, 0, 0];
        assert_eq!(choose(more, true, false, 0).0, way(9, 14).in_four());
        let searching = [MUSIC | does::SEARCHES, 0, 0, 0, 0, 0];
        assert_eq!(choose(searching, true, false, 0).0, way(9, 27));
        assert_eq!(choose(searching, true, true, 0).0, way(15, 10));
        // It connects to one, and a while later it has already done it.
        let connecting = [1, 0, 0, 1 << 2, 0, 0];
        assert_eq!(choose(connecting, true, false, 20_000).0, way(1, 0));
        assert_eq!(choose(connecting, true, false, 21_000).0, way(10, 3));
    }

    #[test]
    fn it_is_busy_for_a_while() {
        let mut turns = Turns::default();
        turns.hear(&news([MUSIC, 0, 0, 0, 0, 0]), 0);
        (0..101).for_each(|_| turns.count(true));
        turns.look(Some(60), 45, 0, 2000);
        assert!(turns.trusts_turns(2000));
        let way_at = |turns: &mut Turns, now| {
            let moment = turns.moment(Band::Two, true, false, now);
            moment.choose(true)
        };
        assert_eq!(way_at(&mut turns, 2000), way(12, 13).in_four());
        turns.look(Some(60), 45, 0, 4000);
        assert!(!turns.trusts_turns(4000));
        assert_eq!(way_at(&mut turns, 13_999), way(12, 13).in_four());
        assert_eq!(way_at(&mut turns, 14_000), way(9, 14).in_four());
        // In 5 GHz it does not matter.
        let five = turns.moment(Band::Five, true, false, 2000);
        assert_eq!((five.choose(true), five.is_limited()), (way(0, 0), false));
    }

    #[test]
    fn what_it_says_while_coming_in_waits() {
        let mut turns = Turns::default();
        turns.start_joining(0);
        turns.hear(&news([MUSIC, 0, 0, 0, 0, 0]), 10);
        let before = turns.moment(Band::Two, false, false, 10);
        assert_eq!(before.choose(true), way(9, 7));
        turns.finish_joining();
        let after = turns.moment(Band::Two, true, false, 20);
        assert_eq!(after.choose(true), way(9, 14).in_four());
    }

    #[test]
    fn garbage_is_not_believed() {
        let mut turns = Turns::default();
        for news in [&[][..], &[2], &[1, 0xFF], &[2; 9], &[7; 7]] {
            turns.hear(news, 0);
        }
        assert_eq!(turns.info, Info::default());
    }
}
