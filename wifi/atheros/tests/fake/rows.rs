//! What goes out, alone or in a row, and what the network answers. Written from what the Linux driver says
//! to the chip (`ath_tx_form_aggr`, `ath_buf_set_rate`) and from the standard, not from ours.

use super::{Fake, Sent};
use std::collections::HashMap;
use wifi_atheros::Model;
use wifi_card::air::{header, priority};

type Words = [u32; 32];

/// What the network does with them.
#[derive(Default)]
pub struct Rows {
    /// How many times each number is lost on the way.
    pub misses: HashMap<u16, u32>,
    /// Those that are told what the network has said of another thing, and those that are told nothing.
    pub of_others: u32,
    pub muddles: u32,
    /// How many of the ones that say that some are not coming are lost.
    pub unheard: u32,
    /// The chip was given the rest of the next one too late.
    pub runs_out: bool,
    /// What the network says that it takes, and how much time it needs between two, in microseconds.
    pub most: usize,
    pub pause: f64,
    /// The numbers of those that have arrived, in order.
    pub arrived: Vec<u16>,
    count: usize,
}

/// What is said of one, or of several.
#[derive(Default)]
pub struct Ended {
    pub way: u32,
    pub failures: u32,
    pub is_sent: bool,
    pub says: u32,
    pub end: u32,
    pub which: u64,
    pub more: u32,
}

/// The ways of sending it: which one, how many times, the speed, and how long it says that it takes.
fn ways(words: &Words) -> Vec<(u32, u32, u8, u32)> {
    let all = (0..4).map(|way| {
        let times = words[13] >> (16 + 4 * way) & 0xF;
        let lasts = words[15 + way as usize / 2] >> (16 * (way % 2)) & 0x7FFF;
        (way, times, (words[14] >> (8 * way)) as u8, lasts)
    });
    all.take_while(|&(_, times, ..)| times > 0).collect()
}

/// Bits in each microsecond, with the usual pause.
fn speed(rate: u8) -> f64 {
    const FIRST: [f64; 8] = [6.5, 13.0, 19.5, 26.0, 39.0, 52.0, 58.5, 65.0];
    FIRST[usize::from(rate % 8)] * f64::from(rate / 8 % 16 + 1)
}

fn number(frame: &[u8]) -> u16 {
    u16::from_le_bytes([frame[22], frame[23]]) >> 4
}

impl Fake {
    /// How it goes in the air. Returns in which way it ended, and how many times that one failed.
    fn try_ways(&self, words: &Words) -> (u32, u32, bool) {
        let ways = ways(words);
        assert!(!ways.is_empty());
        for &(way, _, rate, lasts) in &ways {
            let is_known = matches!(rate, 0x08..=0x0F | 0x18..=0x1B | 0x80..=0x97);
            assert!(is_known, "{rate:x}");
            assert_ne!(words[18] >> (5 * way + 2) & 7, 0, "with no antenna");
            assert_ne!(lasts, 0);
        }
        let heard = ways.iter().find(|one| !self.unheard.contains(&one.2));
        match heard {
            Some(&(way, ..)) => (way, 0, true),
            None => {
                let &(way, times, ..) = ways.last().unwrap();
                (way, times, false)
            }
        }
    }

    fn check_one(&self, words: &Words, frame: &mut Vec<u8>) {
        if let Some(start) = header(frame) {
            frame.drain(start..start + start % 4);
        } else {
            // One of the short ones: the network has to stop waiting.
            assert_eq!((frame[0], frame[1], frame.len()), (0x84, 0, 20));
            assert_eq!((frame[16], frame[17], frame[18] & 0xF), (4, 0, 0));
        }
        // What is in the air has a check too, but not what the memory needed.
        assert_eq!(words[11] as usize & 0xFFF, frame.len() + 4);
        assert_eq!(words[17] >> 26 & 3, 0, "it has no keys");
        let is_answered = words[12] >> 24 & 1 == 0;
        assert_eq!(is_answered, frame[4] & 1 == 0);
    }

    fn misses(&mut self, frame: &[u8]) -> bool {
        if frame[0] == 0x84 && self.rows.unheard > 0 {
            self.rows.unheard -= 1;
            return true;
        }
        if frame[0] != 0x88 || priority(frame) != Some(0) {
            return false;
        }
        match self.rows.misses.get_mut(&number(frame)) {
            Some(times) if *times > 0 => {
                *times -= 1;
                true
            }
            _ => false,
        }
    }

    fn went(&mut self, queue: usize, words: Words, frame: Vec<u8>, how: (usize, usize), ok: bool) {
        if ok && frame[0] == 0x88 && priority(&frame) == Some(0) {
            self.rows.arrived.push(number(&frame));
        }
        let channel = self.channels.last().copied().unwrap_or(0);
        self.sent.push(Sent {
            queue,
            words,
            frame,
            row: how,
            has_arrived: ok,
            channel,
        });
    }

    pub fn fly_all(&mut self, queue: usize, mut row: Vec<(Words, Vec<u8>)>) -> Ended {
        const IN_ROW: u32 = 1 << 30;
        let runs_out = std::mem::take(&mut self.rows.runs_out);
        let more = u32::from(runs_out) << 17;
        for (words, frame) in &mut row {
            self.check_one(words, frame);
        }
        if row.len() == 1 {
            let (words, frame) = row.pop().unwrap();
            assert_eq!(words[12] >> 29 & 3, 0, "it is alone");
            assert_eq!(words[17] & 0x3FC_FFFF, 0);
            let is_answered = frame[4] & 1 == 0;
            let (way, failures, is_heard) = self.try_ways(&words);
            let is_sent = !is_answered || is_heard && !self.misses(&frame);
            self.went(queue, words, frame, (1, 0), is_sent);
            return Ended {
                way: if is_answered { way } else { 0 },
                failures: if is_answered { failures } else { 0 },
                is_sent,
                more,
                ..Ended::default()
            };
        }

        self.check_row(&row);
        self.rows.count += 1;
        let first = row[0].0;
        let (way, failures, is_heard) = self.try_ways(&first);
        let count = row.len();
        // It answers about sixty-four, starting where it likes.
        let start = number(&row[0].1).wrapping_sub(3) & 0xFFF;
        let mut which = 0b111;
        for (at, (words, frame)) in row.into_iter().enumerate() {
            assert_ne!(words[12] & IN_ROW, 0);
            let has_arrived = is_heard && !self.misses(&frame);
            let place = number(&frame).wrapping_sub(start) & 0xFFF;
            if has_arrived {
                which |= 1_u64.checked_shl(place.into()).unwrap_or(0);
            }
            self.went(queue, words, frame, (count, at), has_arrived);
        }
        let mut ended = Ended {
            way,
            failures,
            is_sent: is_heard,
            more,
            ..Ended::default()
        };
        if !is_heard {
            return ended;
        }
        if self.rows.muddles > 0 {
            self.rows.muddles -= 1;
            return ended;
        }
        (ended.says, ended.which) = (1 << 30, which);
        ended.end = u32::from(start) << 1;
        if self.rows.of_others > 0 {
            self.rows.of_others -= 1;
            ended.end |= 3 << 28;
        }
        ended
    }

    /// Several with one answer: how each one has to be said to the chip.
    fn check_row(&self, row: &[(Words, Vec<u8>)]) {
        const HAS_MORE: u32 = 1 << 29;
        const IN_ROW: u32 = 1 << 30;
        const LONGEST: f64 = 4096.0;
        let first = &row[0].0;
        assert_ne!(self.model, Model::Ar2427, "it has nothing of this");
        assert!(row.len() <= 32, "half of what the network can wait for");
        let start = number(&row[0].1);
        let needs_many = !self.is_old()
            && self.model != Model::Ar9580
            && self.register(0x40D8) & 0x0080_0000 != 0;
        let fastest = speed(first[14] as u8);
        let mut size = 0;
        let mut last = None;
        for (at, (words, frame)) in row.iter().enumerate() {
            let is_last = at + 1 == row.len();
            assert_eq!((frame[0], priority(frame)), (0x88, Some(0)));
            assert!(number(frame).wrapping_sub(start) & 0xFFF < 64);
            assert!(last.is_none_or(|last| last < number(frame).wrapping_sub(start) & 0xFFF));
            last = Some(number(frame).wrapping_sub(start) & 0xFFF);
            let is_more = if is_last { 0 } else { HAS_MORE };
            assert_eq!(words[12] & (IN_ROW | HAS_MORE), IN_ROW | is_more);
            // In the first one is everything, and in the others nothing but how much goes after them.
            if self.is_old() && at > 0 {
                assert_eq!((words[13], words[14], words[18]), (0, 0, 0));
            } else {
                assert_eq!((words[13], words[14]), (first[13], first[14]));
            }
            assert_eq!(words[17] & 0xFFFF != 0, at == 0);
            let own = frame.len() + 4;
            size += 4 + own;
            let gaps = (words[17] >> 18 & 0xFF) as usize;
            if is_last {
                assert_eq!(gaps, 0);
                continue;
            }
            assert!(
                own + 4 * gaps >= 256
                    && (own < 256 || gaps == 0 || at == 0 || self.rows.pause > 0.)
            );
            let lasts = (own + 4 * gaps + 4) as f64 * 8.0 / fastest;
            assert!(lasts >= self.rows.pause, "{lasts} is too soon");
            assert!(!needs_many || at > 0 || gaps >= 60);
            size = size.next_multiple_of(4) + 4 * gaps;
        }
        assert_eq!(first[17] as usize & 0xFFFF, size);
        assert!(size <= self.rows.most, "{size} is too much");
        let warns = first[11] >> 31 != 0;
        let is_first = matches!(self.model, Model::Ar5416 | Model::Ar5418);
        assert!(!is_first || !warns || size <= 8192);
        for (_, _, rate, lasts) in ways(first) {
            assert!(rate >= 0x80, "the old ones do not go in a row");
            let least = size as f64 * 8.0 / speed(rate) * 0.9;
            assert!(f64::from(lasts) >= least && f64::from(lasts) <= LONGEST);
        }
    }
}
