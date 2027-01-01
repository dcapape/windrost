//! At which speed an older card sends, which the computer has to choose: it goes up while what is sent
//! arrives the first time, and down when it does not.

use crate::orders::ONLY;
use alloc::vec::Vec;
use wifi::Band;
use wifi::element;
use wifi::station::Network;
use wifi_card::network::{Body, Faster, ability, speeds};

const IS_NEW: u32 = 1 << 8;
const IS_OLDEST: u32 = 1 << 9;
const SHORT_PAUSE: u32 = 1 << 13;
const FIRST_ANTENNA: u32 = 1 << 14;
const BOTH_ANTENNAS: u32 = 0b11 << 14;

/// One of 802.11a, b or g: how fast it is, in units of 500 Kb/s, and how the card is told.
type Speed = (u8, u32);
/// Those of 802.11b are the first ones, as in what the network says.
const OLD: [Speed; 12] = [
    (2, IS_OLDEST | 10),
    (4, IS_OLDEST | 20),
    (11, IS_OLDEST | 55),
    (22, IS_OLDEST | 110),
    (12, 13),
    (18, 15),
    (24, 5),
    (36, 7),
    (48, 9),
    (72, 11),
    (96, 1),
    (108, 3),
];

/// Those that a band has.
fn of(band: Band) -> &'static [Speed] {
    const OLDEST: usize = 4;
    match band {
        Band::Two => &OLD,
        Band::Five | Band::Six => &OLD[OLDEST..],
    }
}

/// The slowest speed of those that the network wants everyone to have, which is the one that gets
/// furthest.
pub fn slowest(network: &Network, antenna: u32) -> u32 {
    let all = of(network.channel.band);
    let needed = speeds(network).needed;
    let wanted = all.iter().enumerate();
    let wanted = wanted.filter(|(at, _)| needed >> at & 1 != 0);
    let slowest = wanted.map(|(_, speed)| speed).min_by_key(|speed| speed.0);
    slowest.unwrap_or(&all[0]).1 | (antenna * FIRST_ANTENNA)
}

/// Those with which it can send to a network, and what has been seen of the one that it uses.
pub struct Speeds {
    /// From the slowest to the fastest.
    all: Vec<u32>,
    now: usize,
    /// For when none of the others gets there.
    slowest: u32,
    antenna: u32,
    /// Those that only understand the old have to be told before something is sent.
    warns: bool,
    /// How many have been sent with it, how many of them arrived the first time, and how many needed
    /// more than one speed.
    sent: u32,
    clean: u32,
    fell: u32,
    /// How many have to go well before going up, which grows if the next one does not work.
    needed: u32,
    /// It has just gone up.
    is_trying: bool,
    /// How many times it has changed, counting the first one: what was sent before the last one no
    /// longer says anything.
    pub turn: u32,
}

/// How many go well before it goes up for the first time, and at most.
const LEAST: u32 = 8;
const MOST: u32 = 256;

impl Speeds {
    pub fn new(network: &Network, faster: Option<Faster>, antennas: u8, antenna: u32) -> Self {
        const ONE_AT_A_TIME: u32 = 8;
        // The slower ones with both antennas are not faster than those with one.
        const WITH_BOTH: core::ops::Range<u32> = 12..16;
        let mut all = Vec::new();
        if let Some(faster) = faster {
            let has = |at: u32| faster.speeds[at as usize / 8] >> (at % 8) & 1 != 0;
            let both = WITH_BOTH.filter(|_| antennas > 1);
            all.extend((0..ONE_AT_A_TIME).chain(both).filter(|&at| has(at)));
            for speed in &mut all {
                *speed |= IS_NEW;
            }
            if faster.abilities & ability::SHORT_PAUSE != 0
                && let Some(&last) = all.last()
            {
                all.push(last | SHORT_PAUSE);
            }
        }
        if all.is_empty() {
            let known = speeds(network).all;
            let old = of(network.channel.band).iter().enumerate();
            let old = old.filter(|(at, _)| known >> at & 1 != 0);
            let mut old: Vec<Speed> = old.map(|(_, &speed)| speed).collect();
            // They are all different. The other way of sorting needs too much of the stack.
            old.sort_unstable_by_key(|speed| speed.0);
            all.extend(old.into_iter().map(|speed| speed.1));
        }
        let slowest = slowest(network, antenna);
        if all.is_empty() {
            all.push(slowest & !BOTH_ANTENNAS);
        }
        const OLD_ONES: u8 = 42;
        const PROTECT: u8 = 1 << 1;
        let says = element::find(&network.elements, OLD_ONES);
        let warns = says.is_some_and(|one| one.body.first().is_some_and(|one| one & PROTECT != 0));
        Self {
            all,
            now: 0,
            slowest,
            antenna,
            warns,
            sent: 0,
            clean: 0,
            fell: 0,
            needed: LEAST,
            is_trying: false,
            turn: 1,
        }
    }

    pub fn warns(&self) -> bool {
        self.warns
    }

    /// What has happened with a frame that was sent in that turn: whether it has arrived, and how many
    /// times it has been repeated. True if it is better to go on with another speed.
    pub fn answer(&mut self, turn: u32, has_arrived: bool, repeated: u8) -> bool {
        /// With the first ones of a new speed it is already seen whether it is too much.
        const FIRST: u32 = 4;
        if turn != self.turn {
            return false;
        }
        self.sent += 1;
        self.clean += u32::from(has_arrived && repeated == 0);
        self.fell += u32::from(!has_arrived || repeated >= SAME as u8);
        let is_bad = self.sent >= FIRST && self.fell * 3 >= self.sent;
        if is_bad && self.now > 0 {
            if self.is_trying {
                self.needed = (self.needed * 2).min(MOST);
            }
            self.change(self.now - 1, false);
            return true;
        }
        if self.sent < self.needed {
            return false;
        }
        let is_good = self.clean * 4 >= self.sent * 3;
        if is_good && self.now + 1 < self.all.len() {
            if !self.is_trying {
                self.change(self.now + 1, true);
                return true;
            }
            // The one that was being tried works.
            self.needed = LEAST;
        }
        self.start(false);
        false
    }

    fn change(&mut self, now: usize, is_trying: bool) {
        self.now = now;
        self.turn = self.turn.wrapping_add(1).max(1);
        self.start(is_trying);
    }

    fn start(&mut self, is_trying: bool) {
        (self.sent, self.clean, self.fell) = (0, 0, 0);
        self.is_trying = is_trying;
    }

    /// What the card is told: each time that a frame has to be repeated, it goes with the next one.
    pub fn table(&self) -> Vec<u8> {
        const PLACES: usize = 16;
        const WARNS: u8 = 1;
        const BOTH: u8 = 0b11;
        const LONGEST_ROW: u16 = 4000;
        const ROWS: [u8; 2] = [3, 0x3F];
        let mut table = Vec::new();
        for &speed in self.all[..=self.now].iter().rev() {
            table.extend([speed; SAME]);
        }
        table.truncate(PLACES - SAME);
        // Those with both antennas go first, and it wants to know how many there are.
        let both = table.iter().filter(|&&speed| is_with_both(speed)).count();
        for speed in &mut table {
            *speed |= match is_with_both(*speed) {
                true => BOTH_ANTENNAS,
                false => self.antenna * FIRST_ANTENNA,
            };
        }
        table.resize(PLACES, self.slowest);
        let warns = if self.warns { WARNS } else { 0 };
        let body = Body::new(&[ONLY as u8, 0, 0, 0]);
        let body = body.bytes(&[warns, both as u8, self.antenna as u8, BOTH]);
        let body = body.zeros(4).half(LONGEST_ROW).bytes(&ROWS).zeros(4);
        let body = table.into_iter().fold(body, Body::word);
        body.zeros(4).0
    }
}

/// How many times each speed is tried in a row.
const SAME: usize = 2;

fn is_with_both(speed: u32) -> bool {
    speed & IS_NEW != 0 && speed & 0x7F >= 8
}
