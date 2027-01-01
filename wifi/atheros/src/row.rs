//! Several frames for the network in a row, which it answers all at once. It says which ones have arrived,
//! and the others are sent again. While one of them is missing, the network keeps those that come after it,
//! so there can only be so many between the first one that is missing and the last one.

use crate::air;
use crate::link::{Outcome, Part, WAYS, Way};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// The numbers of the frames go from 0 to this one, and then they start again.
const NUMBERS: u16 = 0x1000;
/// What goes before each frame, to find where it starts, and what is put when there is time to fill.
const GAP: usize = 4;

/// The mark of a frame that may have already arrived.
const IS_AGAIN: u8 = 1 << 3;

/// In the last byte of what comes back with each outcome, whose it is.
const IS_ROW: u8 = 2;
const IS_WARNING: u8 = 3;

/// How far a number is from another one that goes before it.
fn after(number: u16, first: u16) -> u16 {
    number.wrapping_sub(first) % NUMBERS
}

/// Whether it goes before the other one.
fn is_before(number: u16, first: u16) -> bool {
    after(number, first) >= NUMBERS / 2
}

struct Piece {
    number: u16,
    frame: Vec<u8>,
    /// In the air, with its check.
    size: usize,
    /// How many times it has already been tried.
    tries: u32,
    /// Not so with those of the keys, which go alone and slowly.
    is_usual: bool,
}

/// Those that go together.
struct Lot {
    id: u32,
    pieces: Vec<Piece>,
    /// Of the speeds with which it was sent.
    tag: u32,
    times: [u8; WAYS],
}

/// How much fits in one.
#[derive(Clone, Copy)]
pub struct Limits {
    /// What the network says that it takes, as it says it.
    pub network: u8,
    /// How long one can last, in microseconds.
    pub longest: u32,
    /// The chip shares the air with Bluetooth, which also needs its turn.
    pub is_shared: bool,
    /// Some chips need this many gaps before the second one.
    pub first_gaps: u8,
}

impl Limits {
    /// How much can go together with some speeds: as much as the slowest of them can.
    fn most(&self, ways: &[Way; WAYS]) -> usize {
        const MOST: usize = 0xFFFF;
        let theirs = (1 << (13 + (self.network & 3))) - 1;
        let used = ways.iter().filter(|way| way.times > 0);
        let own = used.map(|way| air::fits(way.rate, self.longest, way.has_short_pause));
        let own = own.min().unwrap_or(0);
        // Of the four milliseconds that it can last, a millisecond and a half.
        let own = if self.is_shared { own * 6 / 16 } else { own };
        own.min(theirs).min(MOST)
    }

    /// How many gaps go after a frame: the chip and the network need time between two.
    fn gaps(&self, size: usize, fastest: &Way, is_first: bool) -> u8 {
        const SHORTEST: usize = 256;
        const TIMES: [u32; 8] = [0, 1, 1, 1, 2, 4, 8, 16];
        let time = TIMES[usize::from(self.network >> 2 & 7)];
        let least = match time {
            0 => 0,
            time => air::passes(fastest.rate, time, fastest.has_short_pause),
        };
        let filled = SHORTEST.saturating_sub(size).div_ceil(GAP);
        let waited = least.saturating_sub(size) / GAP;
        let first = if is_first { self.first_gaps } else { 0 };
        filled.max(waited).max(usize::from(first)).min(0xFF) as u8
    }
}

/// What there is to do after one has gone out.
#[derive(Default)]
pub struct Settled {
    pub tag: u32,
    /// How many there were, and how many have arrived.
    pub count: u32,
    pub arrived: u32,
    pub is_sent: bool,
    /// The chip says that the network has answered, but not what.
    pub is_muddled: bool,
}

pub struct Row {
    /// The first one that the network may still be waiting for.
    first: u16,
    /// The one after the last that has been given here.
    next: u16,
    size: u16,
    limits: Limits,
    /// In order.
    waiting: VecDeque<Piece>,
    flying: VecDeque<Lot>,
    last_id: u32,
    /// Some have been lost for good, and the network has to know that they are not coming. How many times
    /// it is still going to be told.
    owes: u8,
    is_telling: bool,
    /// How many times the chip has been muddled, one after another.
    muddles: u8,
    /// The network has not answered to a whole one: how many go now one by one, with the slowest speed at the
    /// end, which those that go together do not have.
    careful: u8,
}

/// One that is ready to go.
pub struct Ready {
    pieces: Vec<Piece>,
    gaps: Vec<u8>,
    /// With everything that goes between them.
    pub size: usize,
}

impl Ready {
    pub fn parts(&self) -> Vec<Part<'_>> {
        let all = self.pieces.iter().zip(&self.gaps);
        all.map(|(piece, &gaps)| Part {
            frame: &piece.frame,
            size: piece.size,
            gaps,
        })
        .collect()
    }
}

impl Row {
    pub fn new(first: u16, size: u16, limits: Limits) -> Self {
        Self {
            first,
            next: first,
            size,
            limits,
            waiting: VecDeque::new(),
            flying: VecDeque::new(),
            last_id: 0,
            owes: 0,
            is_telling: false,
            muddles: 0,
            careful: 0,
        }
    }

    pub fn is_full(&self) -> bool {
        const MOST: usize = 256;
        self.waiting.len() >= MOST
    }

    /// One more, with the number that goes after that of the last one.
    pub fn add(&mut self, number: u16, frame: Vec<u8>, size: usize, is_usual: bool) {
        self.next = (number + 1) % NUMBERS;
        self.waiting.push_back(Piece {
            number,
            frame,
            size,
            tries: 0,
            is_usual,
        });
    }

    /// The next one to go, if it can go now: whether it is one of the usual ones.
    pub fn next(&self) -> Option<bool> {
        /// While one goes out, another one gets ready.
        const TOGETHER: usize = 2;
        let piece = self.waiting.front()?;
        let is_free = self.flying.len() < TOGETHER;
        (is_free && self.fits(piece)).then_some(piece.is_usual)
    }

    /// Whether the next one has to go alone.
    pub fn goes_alone(&self) -> bool {
        const MUDDLED: u8 = 3;
        self.careful > 0 || self.muddles >= MUDDLED
    }

    fn fits(&self, piece: &Piece) -> bool {
        after(piece.number, self.first) < self.size
    }

    /// Takes the next ones, as many as can go together, or only one.
    pub fn take(&mut self, ways: &[Way; WAYS], is_alone: bool, room: usize) -> Option<Ready> {
        self.next()?;
        let half = usize::from(self.size / 2);
        let is_alone = is_alone || self.goes_alone();
        self.careful = self.careful.saturating_sub(1);
        let count = if is_alone { 1 } else { half.clamp(1, room) };
        let most = self.limits.most(ways);
        let mut ready = Ready {
            pieces: Vec::new(),
            gaps: Vec::new(),
            size: 0,
        };
        let mut filled = 0;
        while let Some(piece) = self.waiting.front() {
            let is_first = ready.pieces.is_empty();
            let more = GAP + piece.size;
            let is_one = piece.is_usual && self.fits(piece) && ready.size + filled + more <= most;
            if ready.pieces.len() >= count || !is_first && !is_one {
                break;
            }
            ready.size += filled + more;
            let gaps = self.limits.gaps(piece.size, &ways[0], is_first);
            filled = more.next_multiple_of(GAP) - more + usize::from(gaps) * GAP;
            ready.gaps.push(gaps);
            ready.pieces.extend(self.waiting.pop_front());
        }
        if let [piece] = &ready.pieces[..] {
            ready.size = piece.size;
        }
        Some(ready)
    }

    /// What is given to the chip with it, to know it when it comes back.
    pub fn next_tag(&self) -> u32 {
        tag(self.last_id.wrapping_add(1), IS_ROW)
    }

    /// It has gone out.
    pub fn sent(&mut self, ready: Ready, tag: u32, ways: &[Way; WAYS]) {
        self.last_id = self.last_id.wrapping_add(1);
        self.flying.push_back(Lot {
            id: self.last_id & 0xFF_FFFF,
            pieces: ready.pieces,
            tag,
            times: ways.map(|way| way.times),
        });
    }

    /// There was no room for it.
    pub fn give_back(&mut self, ready: Ready) {
        for piece in ready.pieces {
            self.wait(piece);
        }
    }

    fn wait(&mut self, piece: Piece) {
        // The network has been told that it is not coming.
        if is_before(piece.number, self.first) {
            return;
        }
        let own = after(piece.number, self.first);
        let is_later = |other: &Piece| after(other.number, self.first) > own;
        let at = self.waiting.iter().position(is_later);
        self.waiting.insert(at.unwrap_or(self.waiting.len()), piece);
    }

    /// What has happened to one of these. `None` if it is of something else, or of before.
    pub fn settle(&mut self, outcome: &Outcome) -> Option<Settled> {
        /// How many times each one is tried, more or less.
        const MOST: u32 = 30;
        let at = self
            .flying
            .iter()
            .position(|lot| tag(lot.id, IS_ROW) == outcome.tag)?;
        let lot = self.flying.remove(at)?;
        let is_row = lot.pieces.len() > 1;
        // Now and then the chip says what the network has answered about others.
        let is_of_others = is_row && outcome.answer.is_some_and(|answer| answer.priority != 0);
        let is_sent = outcome.is_sent && !is_of_others;
        let answer = outcome.answer.filter(|_| is_sent);
        let is_muddled = is_row && is_sent && answer.is_none();
        if is_muddled {
            self.muddles = self.muddles.saturating_add(1);
        } else if is_row && is_sent {
            self.muddles = 0;
        }
        if is_row && !outcome.is_sent {
            const MANY: u8 = 8;
            self.careful = MANY;
        }
        let before = lot.times.iter().take(outcome.way);
        let tries = before.map(|&times| u32::from(times)).sum::<u32>();
        let tries = tries + u32::from(outcome.failures) + 1;
        let mut settled = Settled {
            tag: lot.tag,
            count: lot.pieces.len() as u32,
            arrived: 0,
            is_sent,
            is_muddled,
        };
        let mut lost = None;
        for mut piece in lot.pieces {
            let has_arrived = match answer {
                Some(answer) if is_row => {
                    let place = after(piece.number, answer.first);
                    place < 64 && answer.which >> place & 1 != 0
                }
                _ => is_sent && !is_row,
            };
            if has_arrived {
                settled.arrived += 1;
            } else if piece.tries < MOST {
                piece.tries += tries;
                piece.frame[1] |= IS_AGAIN;
                self.wait(piece);
            } else {
                lost = Some(piece.number);
            }
        }
        if let Some(lost) = lost.filter(|&lost| !is_before(lost, self.first)) {
            self.skip((lost + 1) % NUMBERS);
        }
        self.advance();
        Some(settled)
    }

    /// Those before that one are not going to be sent any more.
    fn skip(&mut self, first: u16) {
        const TIMES: u8 = 5;
        self.first = first;
        self.waiting.retain(|piece| !is_before(piece.number, first));
        self.owes = TIMES;
    }

    /// The network is no longer waiting for those that have arrived.
    fn advance(&mut self) {
        let flying = self.flying.iter().flat_map(|lot| &lot.pieces);
        let all = self.waiting.iter().chain(flying);
        let far = all
            .filter(|piece| !is_before(piece.number, self.first))
            .map(|piece| after(piece.number, self.first))
            .chain([after(self.next, self.first)]);
        let far = far.min().unwrap_or(0);
        self.first = (self.first + far) % NUMBERS;
    }

    /// From which one on the network has to wait, if it has to be told.
    pub fn owed(&self) -> Option<u16> {
        (self.owes > 0 && !self.is_telling).then_some(self.first)
    }

    pub fn telling(&mut self) -> u32 {
        self.is_telling = true;
        self.last_id = self.last_id.wrapping_add(1);
        tag(self.last_id, IS_WARNING)
    }

    /// Whether it was about that, which then may have to be said again.
    pub fn told(&mut self, outcome: &Outcome) -> bool {
        let is_it = outcome.tag.to_le_bytes()[3] == IS_WARNING;
        if is_it {
            self.is_telling = false;
            self.owes = if outcome.is_sent {
                0
            } else {
                self.owes.saturating_sub(1)
            };
        }
        is_it
    }

    /// The chip has been emptied: nothing is known of those that it had.
    pub fn recover(&mut self) {
        self.is_telling = false;
        for lot in core::mem::take(&mut self.flying) {
            for mut piece in lot.pieces {
                piece.frame[1] |= IS_AGAIN;
                self.wait(piece);
            }
        }
    }

    /// Those that the chip does not have, with whether they are of the usual ones.
    pub fn leftover(self) -> impl Iterator<Item = (Vec<u8>, usize, bool)> {
        let all = self.waiting.into_iter();
        all.map(|piece| (piece.frame, piece.size, piece.is_usual))
    }
}

fn tag(id: u32, what: u8) -> u32 {
    id & 0xFF_FFFF | u32::from(what) << 24
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Answer;
    use alloc::vec;

    const LIMITS: Limits = Limits {
        network: 3,
        longest: 4096,
        is_shared: false,
        first_gaps: 0,
    };

    fn ways(rate: u8) -> [Way; WAYS] {
        let mut ways = [Way::default(); WAYS];
        (ways[0].rate, ways[0].times) = (rate, 2);
        ways
    }

    fn row(first: u16, size: u16, count: u16) -> Row {
        let mut row = Row::new(first, size, LIMITS);
        for at in 0..count {
            row.add((first + at) % NUMBERS, vec![0; 100], 1500, true);
        }
        row
    }

    fn go(row: &mut Row) -> (u32, Vec<u16>) {
        let ready = row.take(&ways(0x8F), false, 63).unwrap();
        let numbers = ready.pieces.iter().map(|piece| piece.number).collect();
        let tag = row.next_tag();
        row.sent(ready, 0, &ways(0x8F));
        (tag, numbers)
    }

    fn outcome(tag: u32, answer: Option<(u16, u64)>) -> Outcome {
        Outcome {
            tag,
            is_sent: answer.is_some(),
            way: 0,
            failures: 1,
            answer: answer.map(|(first, which)| Answer {
                priority: 0,
                first,
                which,
            }),
        }
    }

    #[test]
    fn the_ones_that_are_missing_go_again() {
        // Around the last number.
        let mut row = row(4090, 16, 40);
        let (first, numbers) = go(&mut row);
        assert_eq!(numbers, [4090, 4091, 4092, 4093, 4094, 4095, 0, 1]);
        let (second, numbers) = go(&mut row);
        assert_eq!(numbers, [2, 3, 4, 5, 6, 7, 8, 9]);
        assert!(row.next().is_none(), "there are two already");
        // The third one is missing: from there on it cannot go further than the size.
        let settled = row
            .settle(&outcome(first, Some((4090, 0b1111_1011))))
            .unwrap();
        assert_eq!((settled.count, settled.arrived), (8, 7));
        let (third, numbers) = go(&mut row);
        assert_eq!(numbers, [4092, 10, 11]);
        row.settle(&outcome(second, Some((2, 0xFF)))).unwrap();
        assert!(row.next().is_none());
        row.settle(&outcome(third, Some((4092, !0)))).unwrap();
        assert_eq!(row.first, 12);
        assert!(row.settle(&outcome(third, None)).is_none());
    }

    #[test]
    fn one_that_never_arrives() {
        let mut row = row(0, 8, 8);
        let mut times = 0;
        while row.owed().is_none() {
            let (tag, numbers) = go(&mut row);
            // Alone, nobody answers it.
            let answer = (numbers.len() > 1).then_some((0, !0b100));
            row.settle(&outcome(tag, answer)).unwrap();
            times += 1;
            assert!(times < 50);
        }
        assert_eq!(row.owed(), Some(8));
        assert!(times > 5);
        let tag = row.telling();
        assert_eq!(row.owed(), None);
        assert!(row.told(&outcome(tag, None)));
        assert_eq!(row.owed(), Some(8));
        let tag = row.telling();
        row.told(&outcome(tag, Some((0, 0))));
        assert_eq!(row.owed(), None);
    }

    #[test]
    fn how_many_fit() {
        // At 6.5 Mb/s, two of 1500 do not fit in four milliseconds.
        let mut slow = row(0, 64, 40);
        assert_eq!(slow.take(&ways(0x80), false, 63).unwrap().pieces.len(), 2);
        let mut fast = row(0, 64, 40);
        let ready = fast.take(&ways(0x8F), false, 63).unwrap();
        // 1015 symbols of 520 bits, at most 65535 bytes; 8 KB if the network does not take more.
        assert_eq!(ready.pieces.len(), 32);
        let mut small = row(0, 64, 40);
        small.limits.network = 0;
        assert_eq!(small.take(&ways(0x8F), false, 63).unwrap().pieces.len(), 5);
        // The short ones go with what is missing up to 256 bytes, and with the time that the network needs.
        let way = &ways(0x87)[0];
        let gaps = |network, size, is_first, first_gaps| {
            let limits = Limits {
                network,
                first_gaps,
                ..LIMITS
            };
            limits.gaps(size, way, is_first)
        };
        assert_eq!(gaps(3, 100, true, 0), 39);
        assert_eq!(gaps(3, 1500, true, 0), 0);
        assert_eq!(gaps(3, 1500, true, 60), 60);
        assert_eq!(gaps(3, 1500, false, 60), 0);
        assert_eq!(gaps(3 | 7 << 2, 1500, false, 0), 0);
        assert_eq!(gaps(3 | 7 << 2, 104, false, 0), 38);
    }
}
