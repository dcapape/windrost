//! What the made-up chip does in another way when it is one of the newer ones: how it is spoken to, what
//! it is told of a network, and the turn that it has to give before anything goes out.

use super::{Fake, OWN, Section, half, parts, word};
use std::collections::HashMap;
use wifi::Mac;

/// What it knows that the others do not.
#[derive(Default)]
pub struct Newer {
    /// The number of the turn to stay that it has given, and what it was asked for.
    pub stay: Option<(u8, Vec<u8>)>,
    /// How many it has given, and how many it is not going to give.
    pub stays: u32,
    pub refuses_to_stay: u32,
    /// How long it stays.
    pub stays_for: Option<u32>,
    /// The last key of the data for everyone, with its number.
    group: Option<(u8, [u8; 16])>,
    /// What each entry of the table of speeds has.
    pub speeds: HashMap<u32, u32>,
    /// The half of its radio that it has been told to use, and whether they work on their own.
    half: Option<u8>,
    pub has_halves: bool,
    /// What it has been given of the part that is shared, and of the radio.
    pub shared: Vec<Vec<u8>>,
    pub is_signed: bool,
    pub radio: Vec<Section>,
    /// How many sections its patch has.
    pub patch: usize,
}

const TABLE: u32 = 0x820D_4380;
const SPEED: u32 = 0x820D_43B0;
/// Those of the last one.
const LAST_TABLE: u32 = 0x820D_4410;

impl Newer {
    /// Something has been written in one of its registers.
    pub fn write(
        &mut self,
        registers: &HashMap<u32, u32>,
        register: u32,
        value: u32,
        is_last: bool,
    ) {
        match register {
            LAST_TABLE if is_last => assert_ne!(value & 1 << 14, 0),
            0x820D_4380..0x820D_4500 if is_last => panic!("it does not take it from here"),
            TABLE => assert_ne!(value & 1 << 14, 0, "without clearing anything"),
            SPEED => {
                assert_eq!(value & !0x7F, 1 << 31 | 1 << 16);
                assert_eq!(registers[&0x820D_43BC], 1 << 6);
                self.speeds.insert(value & 0x7F, registers[&0x820D_43B8]);
            }
            0x820D_4230 | 0x820C_D000 | 0x820C_D004 => panic!("it is of the others"),
            _ => {}
        }
    }
}

/// The parts of a list, of which the last ones may have any size.
fn loose(mut data: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut all = Vec::new();
    while !data.is_empty() {
        let (kind, size) = (half(data, 0), usize::from(half(data, 2)));
        assert!(size >= 4 && size <= data.len(), "{data:x?}");
        all.push((kind, data[4..size].into()));
        data = &data[size..];
    }
    all
}

fn part(kind: u16, data: &[u8]) -> Vec<u8> {
    let size = 4 + data.len() as u16;
    [&kind.to_le_bytes()[..], &size.to_le_bytes(), data].concat()
}

/// The only part of an order that goes after four bytes, which it says where they go.
fn only(body: &[u8]) -> (u16, Vec<u8>) {
    assert_eq!(body[..4], [0; 4]);
    let mut all = loose(&body[4..]);
    assert_eq!(all.len(), 1);
    all.pop().unwrap()
}

impl Fake {
    /// Something that nobody has asked it for.
    pub fn tell_news(&mut self, kind: u8, parts: &[u8]) {
        const ON_ITS_OWN: u8 = 1 << 2;
        self.tell(kind, 0, ON_ITS_OWN, 0, &[&[0; 4][..], parts].concat());
    }

    pub fn finish_newer_search(&mut self) {
        // What it has found of the country does not say that it has finished.
        self.tell_news(0x0E, &part(2, &[0; 8]));
        self.tell_news(0x0E, &[part(2, &[0; 8]), part(0, &[0; 4])].concat());
    }

    /// It says that it stays in the channel.
    pub fn give_turn(&mut self, number: u8) {
        let asked = &self.newer.stay.as_ref().unwrap().1;
        let most = self.newer.stays_for.unwrap_or(word(asked, 12));
        let (channel, side, band) = (asked[2], asked[3], asked[4]);
        let start = [0, number, 0, channel, side, band, 0, channel, 0, 0, 0, 0];
        let own = [&start[..], &most.to_le_bytes()].concat();
        self.newer.stays += 1;
        self.tell_news(0x27, &[part(1, &[9; 16]), part(0, &own)].concat());
    }

    pub fn answer_newer(&mut self, number: u16, turn: u8, body: &[u8]) {
        match number {
            1..=3 => {
                self.learn_newer(number, body);
                // Something else that arrives first, and one of another order.
                self.tell_news(0x2D, b"hola");
                self.tell(1, turn, 0, 0, &[number as u8 + 1, 0, 0, 0, 9, 0, 0, 0]);
                self.tell(1, turn, 0, 0, &[number as u8, 0, 0, 0, 0, 0, 0, 0]);
                return;
            }
            // How long each kind of traffic waits.
            4 => {
                let all = parts(&body[4..]);
                assert_eq!((body[..4].to_vec(), all.len()), (vec![0; 4], 4));
                for (at, (kind, own)) in all.iter().enumerate() {
                    assert_eq!((*kind, own.len()), (0, 8));
                    assert_eq!(own[..2], [at as u8, 0xF]);
                }
            }
            8 => match only(body) {
                (8, own) => assert_eq!((word(&own, 0), word(&own, 4)), (0x92B, 2)),
                (12, own) => {
                    assert_eq!((own.len(), own[0], word(&own, 4)), (64, 0, 1 << 31));
                }
                other => panic!("{other:x?}"),
            },
            0x0B => assert_eq!(only(body), (0, vec![1, 0, 0, 0])),
            0x0D => {
                assert!(self.is_last);
                let (kind, own) = only(body);
                assert_eq!((kind, own.len()), (0, 8));
                let (register, value) = (word(&own, 0), word(&own, 4));
                self.registers.insert(register, value);
                if register == 0x820D_4440 {
                    assert_eq!(value & !0x7F, 1 << 31 | 1 << 16);
                    assert_eq!(self.register(0x820D_444C), 1 << 6);
                    let speed = self.register(0x820D_4448);
                    self.newer.speeds.insert(value & 0x7F, speed);
                }
            }
            0x28 => {
                assert!(self.is_double);
                assert_eq!(only(body), (0, vec![1, 0, 0, 0]));
                self.newer.has_halves = true;
            }
            0x0E => {
                let (kind, own) = only(body);
                if kind == 2 {
                    // Nobody answers these.
                    let size = usize::from(half(&own, 4));
                    assert_eq!((own.len(), own[8 + size - 1]), (328, 0));
                    assert!(own[8..8 + size - 1].iter().all(|&one| one != 0));
                    return;
                }
                assert_eq!((kind, own.len()), (3, 0));
                let radio = [1, 1, 1, 3, 2, 0, 1, 1, 1, 1, 3, 1, 1];
                let all = [part(0x20, &[9; 5]), part(7, &OWN), part(8, &radio)];
                self.tell(
                    0x0E,
                    turn,
                    0,
                    0,
                    &[&[3, 0, 0, 0], &all.concat()[..]].concat(),
                );
                return;
            }
            0x15 => {
                assert_eq!(body[..8], *b"00\0\0\x00\x03\x03\x00");
                let all = parts(&body[8..]);
                assert_eq!((all.len(), all[0].0), (1, 2));
                let count = usize::from(all[0].1[0]) + usize::from(all[0].1[1]);
                assert_eq!(all[0].1.len(), 4 + count * 8);
            }
            0x16 => {
                assert_eq!(body[1..4], [0; 3]);
                let half = self.newer.half.unwrap_or(0);
                assert_eq!(body[0] >> 7, u8::from(half == 1));
                let all = loose(&body[4..]);
                if self.is_last {
                    assert!(all.iter().all(|one| one.1.len() % 4 == 0));
                }
                if all == [(2, vec![0; 4])] {
                    self.search = None;
                } else {
                    assert!(self.search.is_none());
                    let kinds: Vec<u16> = all.iter().map(|one| one.0).collect();
                    assert_eq!(kinds[..5], [1, 10, 11, 12, 14]);
                    assert!(kinds[5..].iter().all(|&kind| kind == 13));
                    let sizes: Vec<usize> = all.iter().map(|one| one.1.len()).collect();
                    assert_eq!(sizes[..5], [16, 364, 12, 132, 8]);
                    self.search = Some(body.into());
                }
            }
            0x27 => match only(body) {
                (0, own) => {
                    assert_eq!(own.len(), 20);
                    assert!(self.newer.stay.is_none(), "it is already staying");
                    assert!(self.stations.contains_key(&1), "it does not know for whom");
                    assert_eq!((own[0], own[11], own[16]), (0, 0, 0xFF));
                    let number = own[1];
                    self.newer.stay = Some((number, own));
                    self.tell(1, turn, 0, 0, &[]);
                    if self.newer.refuses_to_stay > 0 {
                        self.newer.refuses_to_stay -= 1;
                    } else {
                        // That of another one does not count.
                        self.give_turn(number.wrapping_sub(1));
                        self.give_turn(number);
                    }
                    return;
                }
                (1, own) => {
                    let (number, _) = self.newer.stay.take().expect("it was not staying");
                    assert_eq!(own, [0, number, 0xFF, 0, 0, 0, 0, 0]);
                }
                other => panic!("{other:x?}"),
            },
            0x2C => {
                let (kind, own) = only(body);
                assert_eq!((kind, own.len()), (1, 44 + usize::from(own[4]) * 450));
            }
            0x2D => assert_eq!(only(body), (2, vec![0, 1, 0, 0])),
            other => panic!("nobody has said what {other:#x} is"),
        }
        self.tell(1, turn, 0, 0, &[]);
    }

    fn learn_newer(&mut self, number: u16, body: &[u8]) {
        match number {
            1 => {
                match self.is_double {
                    true => assert!(body[1] < 2 && self.newer.has_halves),
                    false => assert_eq!(body[1], 0xFF),
                }
                assert_eq!([body[0], body[2], body[3]], [0; 3]);
                let is_there = body[8];
                assert_eq!(
                    parts(&body[4..]),
                    [(0, [&[is_there, 0][..], &OWN].concat())]
                );
                if self.is_double {
                    // The half that it leaves is told first, once there is nothing in it.
                    let before = (is_there == 0).then_some(body[1]);
                    assert_eq!(self.newer.half, before);
                    assert!(self.network.is_empty());
                }
                self.newer.half = (is_there == 1).then_some(body[1]);
            }
            2 => {
                assert_eq!(body[..4], [0; 4]);
                let all = parts(&body[4..]);
                if let Some((_, basic)) = all.iter().find(|one| one.0 == 0) {
                    assert_eq!(all[0].0, 0, "it has to come first");
                    let is_there = basic[0];
                    assert_eq!(basic[1..4], [0, 0, self.newer.half.unwrap()]);
                    let is_out = basic[8] != 0;
                    let is_known = self.stations.contains_key(&1);
                    assert!(!is_out || !is_known, "someone is still in it");
                    self.network.clear();
                    if is_there == 0 {
                        assert!(is_out && self.is_double);
                        return;
                    }
                }
                self.network.extend(all);
            }
            _ => {
                let (whose, all) = (body[1], parts(&body[8..]));
                assert_eq!((body[0], body[4], body[6], body[7]), (0, 1, 0, 0));
                assert_eq!(usize::from(half(body, 2)), all.len());
                assert_eq!(body[5], if whose == 19 { 14 } else { 0 });
                assert_eq!(self.network[&0][8], 0, "it does not know the network");
                for (kind, own) in all {
                    self.record_newer(whose, kind, own);
                }
            }
        }
    }

    fn record_newer(&mut self, whose: u8, kind: u16, own: Vec<u8>) {
        const ROW: u16 = 6;
        const LINKS_OFF: u16 = 0x23;
        const GONE: u16 = 0x25;
        const KEY: u16 = 0x27;
        match kind {
            // That of the table of the others.
            13 | 17 => panic!("it does not have it"),
            GONE => {
                assert_eq!((whose, own), (1, vec![0; 4]));
                assert!(self.newer.stay.is_none(), "it is staying for it");
                assert!(self.stations.remove(&1).is_some());
                self.keys.remove(&1);
            }
            LINKS_OFF => assert!(own.is_empty()),
            KEY => self.take_key(whose, &own),
            _ => {
                assert!(kind != ROW || self.stations.contains_key(&whose));
                self.stations.entry(whose).or_default().insert(kind, own);
            }
        }
    }

    /// Keeps it as the others do.
    fn take_key(&mut self, whose: u8, own: &[u8]) {
        assert!(self.stations.contains_key(&whose), "it does not know it");
        // It has been told before that the network is encrypted.
        assert_eq!(self.network[&16], [7, 6, 4, 0]);
        let is_own = u8::from(whose == 1);
        assert_eq!((own.len(), &own[..4]), (64, &[1, is_own, is_own, 0][..]));
        assert_eq!((&own[4..10], own[10]), (&self.network[&0][10..16], 0));
        assert_eq!(own[14..16], [whose, 1]);
        assert_eq!(own[48..], [0; 16]);
        let (kind, number, size) = (own[11], own[12], own[13]);
        let first: [u8; 16] = own[16..32].try_into().unwrap();
        let second: [u8; 16] = own[32..48].try_into().unwrap();
        let key = match (kind, size) {
            (4, 16) => {
                assert_eq!(second, [0; 16]);
                if whose == 19 {
                    self.newer.group = Some((number, first));
                }
                (5, number, first)
            }
            (2, 32) => {
                assert_eq!(whose, 19);
                self.signing = Some(second);
                (4, number, first)
            }
            (6, 32) => {
                assert_eq!(self.newer.group, Some((number, first)));
                (10, 0, second)
            }
            other => panic!("{other:?}"),
        };
        let all = self.keys.entry(whose).or_default();
        all.retain(|(kind, number, _)| (*kind, *number) != (key.0, key.1));
        all.push(key);
    }

    /// Nothing goes out before it is in, unless it stays there.
    pub fn check_place(&self) {
        let is_in = self.stations[&1][&7][0] == 2;
        assert!(
            is_in || self.newer.stay.is_some(),
            "it is not in its channel"
        );
        if self.is_double {
            // That of the band where the network is.
            assert_eq!(self.newer.half, Some(self.network[&2][8] - 1));
        }
    }

    /// Whose network it is told that it is.
    pub fn network_mac(&self) -> Mac {
        self.network[&0][10..16].try_into().unwrap()
    }
}

/// The same thing from the air that the others would say, as the newer ones do: with two words more, and
/// some things in other places and with other sizes.
pub fn turn_around(words: [u32; 5], groups: &[u8]) -> ([u32; 5], Vec<u8>) {
    let [_, about, more, place, last] = words;
    let is_cut = about >> 27 & 1;
    let new_about = (about >> 11 & 0b1_1111) << 16 | about & 0b11_1111 << 21;
    let mut new_more = (about >> 16 & 0x1F) << 16 | more & 0b11 << 23;
    new_more |= (more >> 13 & 1) << 7 | (more >> 14 & 3) << 13;
    let words = [0, new_about, new_more, place | is_cut << 24, last];

    let (mut left, mut all) = (groups, Vec::new());
    let mut take = |bit: u32, size: usize| {
        let size = if about >> bit & 1 != 0 { size } else { 0 };
        let (own, rest) = left.split_at(size);
        left = rest;
        own
    };
    all.extend(take(14, 16));
    all.extend(take(11, 16));
    let times = take(12, 8);
    all.extend([times, times].concat());
    let mut heard = take(13, 8).to_vec();
    let more = take(15, 72);
    if let Some(from_more) = more.get(24..28) {
        heard[4..].copy_from_slice(from_more);
    }
    if !heard.is_empty() {
        // Here it is in the last word of its group.
        all.extend([&[0x11; 12], &heard[4..]].concat());
    }
    if !more.is_empty() {
        all.extend([0x22; 96]);
    }
    all.extend(left);
    (words, all)
}
