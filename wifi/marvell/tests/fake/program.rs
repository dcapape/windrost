//! What the program of the chip does, whatever the way to it. It demands the order and the layouts of the
//! description, and complains if something is not as it says.

use std::collections::{HashMap, VecDeque};
use wifi::{Band, Channel, Mac};

pub const OWN: Mac = [0, 0x50, 0x43, 1, 2, 3];

pub fn half(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

pub fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

pub fn piece(kind: u16, value: &[u8]) -> Vec<u8> {
    let start = [kind, value.len() as u16].map(u16::to_le_bytes).concat();
    [start, value.to_vec()].concat()
}

/// They have to fill all that there is.
pub fn pieces(mut data: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut all = Vec::new();
    while !data.is_empty() {
        let (kind, size) = (half(data, 0), usize::from(half(data, 2)));
        all.push((kind, data[4..4 + size].to_vec()));
        data = &data[4 + size..];
    }
    all
}

/// What each one is like.
#[derive(Clone)]
pub struct How {
    pub has_rings: bool,
    pub has_long_search: bool,
    pub longest: u16,
    /// The one that it accepts, which may be smaller.
    pub accepts: u16,
    pub antennas: u8,
    pub generation: u8,
    pub has_new_keys: bool,
    pub has_five: bool,
    pub fast: u32,
    pub faster: u32,
    /// The channels, and how each one is.
    pub channels: Option<Vec<[u8; 2]>>,
    pub refuses: Vec<u16>,
    /// It no longer answers those.
    pub is_mute: Vec<u16>,
    pub mac: Mac,
    /// It does not say that a piece of the search has found nothing.
    pub hides_nothing: bool,
    /// It does not say when what is marked goes out.
    pub hides_marks: bool,
}

pub enum Out {
    Answer(Vec<u8>),
    News(Vec<u8>),
    Frame(Vec<u8>),
}

/// A network that can be heard.
#[derive(Clone)]
pub struct Near {
    pub mac: Mac,
    pub channel: Channel,
    pub signal: i8,
    pub abilities: u16,
    pub elements: Vec<u8>,
    /// What it says when it is asked by its name.
    pub hidden: Option<(Vec<u8>, Vec<u8>)>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Searched {
    pub channels: Vec<Channel>,
    pub names: Vec<Vec<u8>>,
    pub only_listens: bool,
    pub has_pauses: bool,
}

#[derive(Clone, Debug)]
pub struct Entering {
    pub network: Mac,
    pub abilities: u16,
    pub interval: u16,
    pub pieces: Vec<(u16, Vec<u8>)>,
}

impl Entering {
    pub fn get(&self, kind: u16) -> Option<&[u8]> {
        let found = self.pieces.iter().find(|one| one.0 == kind);
        found.map(|one| &one.1[..])
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Installed {
    pub cipher: u16,
    pub marks: u16,
    pub key: Vec<u8>,
    pub counter: Option<[u8; 8]>,
    pub number: Option<u8>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Sent {
    pub ethernet: Vec<u8>,
    pub priority: u8,
    pub mark: u8,
    /// When it goes out there already is a key.
    pub is_protected: bool,
}

pub struct Program {
    pub how: How,
    pub now: u64,
    /// The numbers of the orders since it began.
    pub orders: Vec<(u16, Vec<u8>)>,
    pub out: VecDeque<Out>,
    pub near: Vec<Near>,
    pub searches: Vec<Searched>,
    /// It leaves the searches half done until `finish_search`.
    pub is_slow: bool,
    unfinished: Vec<(u16, Vec<u8>)>,
    results: Vec<Vec<u8>>,
    pub entering: Option<Entering>,
    pub entered: Vec<Entering>,
    pub network: Option<Mac>,
    pub left: Vec<(Mac, u16)>,
    pub pairwise: Option<Installed>,
    pub group: Option<Installed>,
    pub management: Option<Installed>,
    pub chosen: Option<u8>,
    pub sent: Vec<Sent>,
    /// The messages that are not of data.
    pub said: Vec<Vec<u8>>,
    pub gives: u32,
    pub stays: Option<(Channel, u64)>,
    pub stops: u32,
    pub signal: i16,
    number: u16,
    /// The next frame comes in the short way of Ethernet.
    is_short: bool,
    pub settings: HashMap<u16, u16>,
    is_open: bool,
}

/// The orders with which it begins, after that of the rings.
const FIRST: [u16; 9] = [0xA9, 0x03, 0xD9, 0xE4, 0x242, 0xDF, 0x28, 0x16, 0xCD];

impl Program {
    pub fn new(how: How) -> Self {
        Self {
            how,
            now: 0,
            orders: Vec::new(),
            out: VecDeque::new(),
            near: Vec::new(),
            searches: Vec::new(),
            is_slow: false,
            unfinished: Vec::new(),
            results: Vec::new(),
            entering: None,
            entered: Vec::new(),
            network: None,
            left: Vec::new(),
            pairwise: None,
            group: None,
            management: None,
            chosen: None,
            sent: Vec::new(),
            said: Vec::new(),
            gives: 0,
            stays: None,
            stops: 0,
            signal: -50,
            number: 100,
            is_short: false,
            settings: HashMap::new(),
            is_open: false,
        }
    }

    /// As when it has just been brought.
    pub fn restart(&mut self) {
        let near = std::mem::take(&mut self.near);
        let now = self.now;
        *self = Self::new(self.how.clone());
        (self.near, self.now) = (near, now);
    }

    fn say(&mut self, number: u16, counter: u16, result: u16, body: &[u8]) {
        if self.how.is_mute.contains(&number) {
            return;
        }
        let size = 8 + body.len() as u16;
        let start = [number | 0x8000, size, counter, result];
        let start = start.map(u16::to_le_bytes).concat();
        self.out.push_back(Out::Answer([&start[..], body].concat()));
    }

    pub fn news(&mut self, what: u16, body: &[u8]) {
        let all = [&u32::from(what).to_le_bytes()[..], body].concat();
        self.out.push_back(Out::News(all));
    }

    /// An order, from its header on.
    pub fn order(&mut self, data: &[u8]) {
        let [number, size, counter, result] = [0, 2, 4, 6].map(|at| half(data, at));
        assert_eq!(usize::from(size), data.len(), "{number:x}");
        assert!(data.len() <= 2048 && counter < 256 && result == 0);
        assert!(self.entering.is_none(), "{number:x} while it comes in");
        assert!(self.unfinished.iter().all(|one| one.0 != 6));
        let body = &data[8..];
        let first = self.orders.len();
        let has_rings = usize::from(self.how.has_rings);
        if first == 0 && self.how.has_rings {
            assert_eq!(number, 0xFA);
        } else if first < FIRST.len() + has_rings {
            assert_eq!(number, FIRST[first - has_rings]);
        }
        self.orders.push((number, body.to_vec()));
        if self.how.refuses.contains(&number) {
            return self.say(number, counter, 1, body);
        }
        let mut answer = body.to_vec();
        match number {
            0xFA => assert!(self.how.has_rings && body.len() == 44),
            0xA9 => {
                assert!(body.is_empty());
                self.is_open = true;
            }
            0xAA => {
                assert!(body.is_empty());
                (self.is_open, self.network) = (false, None);
                self.stops += 1;
            }
            0x03 => {
                assert_eq!(body.len(), 63);
                assert!(body[8..14] == [0xFF; 6] && body[..8] == [0; 8]);
                assert!(body[14..].iter().all(|&byte| byte == 0));
                answer = self.who();
            }
            0xD9 => {
                assert_eq!(body, halves(&[1, self.how.longest, 0, 0]));
                answer = halves(&[1, self.how.accepts, 0, 0]);
            }
            0xE4 => assert_eq!(body, [0xFE, 0, 0x11, 0]),
            0x242 => {
                assert_eq!(body, [0, 0]);
                if let Some(list) = &self.how.channels {
                    answer.extend(piece(0x199, &[1, 2, 3]));
                    answer.extend(piece(0x1ED, &list.concat()));
                }
            }
            0xDF => assert_eq!(body, halves(&[1, 1, 0])),
            0x28 => assert_eq!(word(body, 0), 0x0001_0113),
            0x16 => {
                assert_eq!((body.len(), half(body, 0), half(body, 4)), (8, 1, 2));
                self.settings.insert(half(body, 2), half(body, 6));
            }
            0xCD => assert_eq!(body, halves(&[1, 0x72, 0, 0])),
            0x06 | 0x107 => {
                assert_eq!(number == 0x107, self.how.has_long_search);
                return self.search(number, counter, body);
            }
            0x12 => return self.enter(body),
            0x24 => {
                let mac: Mac = body[..6].try_into().unwrap();
                assert_eq!(body.len(), 8);
                self.left.push((mac, half(body, 6)));
                self.forget_network();
            }
            0x5E => self.key(body),
            0xA4 => {
                assert_eq!(body[..6], [0, 0, 8, 0, 8, 0]);
                assert!(body.len() == 32 && body[6..] == [0; 26]);
                answer[14..16].copy_from_slice(&(-99i16).to_le_bytes());
                answer[18..20].copy_from_slice(&self.signal.to_le_bytes());
            }
            0x71 => {
                assert_eq!(body, [0; 92]);
                answer = piece(0x110, &[1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
                answer.extend(piece(0x110, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
            }
            0xCE => {
                assert_eq!((body.len(), body[0]), (14, 0));
                assert_eq!(Some(&body[1..7]), self.network.as_ref().map(|one| &one[..]));
                assert!(body[7] != 0 && half(body, 8) & 0xFFC2 == 64 << 6 | 2);
                assert_eq!(body[10..], [0xFF, 0xFF, 0, 0]);
            }
            0xCF => assert_eq!(body.len(), 16),
            0xD0 => assert_eq!(body.len(), 12),
            0x10C => {
                assert_eq!((body.len(), half(body, 0)), (6, 1));
                self.gives = word(body, 2);
            }
            0x10D => self.stay(body),
            other => panic!("the order {other:x} is not known"),
        }
        self.say(number, counter, 0, &answer);
    }

    fn who(&self) -> Vec<u8> {
        let how = &self.how;
        let mut body = vec![0; 63];
        let mut put = |at: usize, data: &[u8]| body[at..at + data.len()].copy_from_slice(data);
        put(8, &how.mac);
        put(14, &[0x10, 0]);
        put(18, &[19, 68, how.generation, 21]);
        let five = if how.has_five { 1 << 10 } else { 0 };
        let faster = if how.faster != 0 { 1 << 13 } else { 0 };
        put(34, &(0x0B00u32 | five | faster).to_le_bytes());
        put(38, &how.fast.to_le_bytes());
        put(42, &[how.antennas * 0x11]);
        put(55, &how.faster.to_le_bytes());
        let map: u16 = if how.antennas == 2 { 0xFFFA } else { 0xFFFE };
        put(59, &halves(&[map, map]));
        body.extend(piece(0x1C7, &[2, 0, 9, 9]));
        body.extend(piece(0x1C7, &[1, 0, 1 + u8::from(how.has_new_keys), 0]));
        body.extend(piece(0x1C7, &[5, 0, 7, 0]));
        body
    }

    fn stay(&mut self, body: &[u8]) {
        assert_eq!((body.len(), body[2], body[3]), (10, 0, 0));
        match half(body, 0) {
            1 => {
                assert_eq!(word(body, 6), 2400);
                self.stays = Some((channel(body[4], body[5]), self.now + 2400));
            }
            4 => {
                assert_eq!(body[4..], [0; 6]);
                self.stays = None;
            }
            other => panic!("{other}"),
        }
    }

    pub fn forget_network(&mut self) {
        (self.network, self.pairwise, self.group) = (None, None, None);
        (self.management, self.chosen) = (None, None);
    }

    fn search(&mut self, number: u16, counter: u16, body: &[u8]) {
        let is_long = number == 0x107;
        let start = if is_long { 4 } else { 7 };
        let fixed: &[u8] = if is_long {
            &[0; 4]
        } else {
            &[3, 0, 0, 0, 0, 0, 0]
        };
        assert_eq!(body[..start], *fixed);
        let mut all = pieces(&body[start..]).into_iter().peekable();
        let mut names = Vec::new();
        while let Some((_, value)) = all.next_if(|one| one.0 == 0x112) {
            assert_eq!(value[0], if value.len() == 1 { 32 } else { 0 });
            names.push(value[1..].to_vec());
        }
        let pause = all.next_if(|one| one.0 == 0x1C5);
        if let Some((_, value)) = &pause {
            assert!(value == &[50, 0] && self.how.generation == 15 && self.network.is_some());
        }
        if is_long {
            assert_eq!(all.next(), Some((0x1CE, vec![3])));
        }
        let (kind, value) = all.next().unwrap();
        assert_eq!((kind, value.len() % 7), (0x101, 0));
        let mut channels = Vec::new();
        let mut time = 0;
        let only_listens = value[2] & 1 != 0;
        for one in value.chunks(7) {
            let where_it_is = channel(one[0], one[1]);
            let (how, most) = if only_listens { (0x13, 110) } else { (2, 40) };
            assert_eq!((one[2], half(one, 3), half(one, 5)), (how, most, most));
            if !only_listens && !where_it_is.is_free() {
                // Only where one that hides its name has been heard.
                let is_there = |one: &Near| one.channel == where_it_is && one.hidden.is_some();
                assert!(self.near.iter().any(is_there), "{where_it_is:?}");
            }
            time += most;
            channels.push(where_it_is);
        }
        assert!(time < 9000);
        let has_any = names.iter().any(Vec::is_empty);
        let most = match self.network {
            _ if !has_any => 14,
            Some(_) => 2,
            None => 4,
        };
        assert!((1..=most).contains(&channels.len()));
        let is_full = |one: &Channel| [1, 6, 11].contains(&one.number);
        assert!(!has_any || channels.len() == 1 || !channels.iter().any(is_full));
        let band = channels[0].band;
        assert!(channels.iter().all(|one| one.band == band));
        let rates = [2, 4, 11, 22, 12, 18, 24, 36, 48, 72, 96, 108];
        let from = if band == Band::Two { 0 } else { 4 };
        assert_eq!(all.next(), Some((1, rates[from..].to_vec())));
        assert_eq!(all.next(), None);

        let mut found = Vec::new();
        for near in self
            .near
            .iter()
            .filter(|one| channels.contains(&one.channel))
        {
            let mut near = near.clone();
            if let Some((name, elements)) = near.hidden.take()
                && !only_listens
                && names.contains(&name)
            {
                near.elements = elements;
            }
            found.push(near);
        }
        self.searches.push(Searched {
            channels,
            names,
            only_listens,
            has_pauses: pause.is_some(),
        });
        self.unfinished
            .push((number, counter.to_le_bytes().to_vec()));
        let news = match is_long {
            true => {
                self.say(number, counter, 0, &[0; 4]);
                long_result(&found, self.how.hides_nothing)
            }
            false => vec![short_result(&found)],
        };
        self.results = news;
        if !self.is_slow {
            self.finish_search();
        }
    }

    /// Says what it has found.
    pub fn finish_search(&mut self) {
        let Some((number, counter)) = self.unfinished.pop() else {
            return;
        };
        for one in std::mem::take(&mut self.results) {
            match number {
                0x107 => self.news(0x58, &one),
                _ => self.say(number, half(&counter, 0), 0, &one),
            }
        }
    }

    fn enter(&mut self, body: &[u8]) {
        assert!(self.unfinished.is_empty(), "a search is not over");
        assert_eq!((half(body, 8), body[12]), (10, 0));
        assert_eq!(half(body, 6) & 0xDA00, 0);
        let entering = Entering {
            network: body[..6].try_into().unwrap(),
            abilities: half(body, 6),
            interval: half(body, 10),
            pieces: pieces(&body[13..]),
        };
        // The order in which they are known to work.
        const ORDER: [u16; 23] = [
            0, 3, 4, 1, 0x11F, 0x253, 0x1101, 0x233, 0x30, 0x2D, 0x101, 0x48, 0x7F, 0xBF, 0xC0,
            0xC7, 0x10A, 0xDD, 0x110A, 0x113, 0x21, 0x20, 0x210A,
        ];
        let kinds: Vec<u16> = entering.pieces.iter().map(|one| one.0).collect();
        let mut left = ORDER.iter();
        for kind in &kinds {
            let is_it = |one: &&u16| **one & 0xFFF == *kind;
            assert!(left.any(|one| is_it(&one)), "{kinds:x?}");
        }
        for kind in [0, 3, 4, 1, 0x11F, 0x113] {
            assert!(kinds.contains(&kind), "{kinds:x?}");
        }
        let get = |kind| entering.get(kind);
        assert_eq!(get(4), Some(&[0; 6][..]));
        assert_eq!(get(0x113).unwrap().len(), 16);
        let rates = get(1).unwrap();
        assert!((1..=14).contains(&rates.len()));
        // With several bands it always has to know in which one the network is.
        let is_there = get(0x101);
        assert!(is_there.is_some() || !self.how.has_five);
        if let Some(there) = is_there {
            let is_five = get(3).unwrap()[0] > 14;
            assert_eq!((there.len(), there[0] & 3), (7, u8::from(is_five)));
            assert_eq!((there[1], &there[2..]), (get(3).unwrap()[0], &[0; 5][..]));
        }
        if let Some(fast) = get(0x2D) {
            assert_eq!(fast.len(), 26);
            assert_eq!(get(0xDD), Some(&[0x00, 0x50, 0xF2, 2, 0, 1, 0][..]));
        }
        if let Some(faster) = get(0xBF) {
            assert_eq!((faster.len(), get(0x2D).is_some()), (12, true));
        }
        assert!(self.settings.contains_key(&10));
        let has_rules = entering.abilities & 1 << 8 != 0;
        assert_eq!(self.settings[&10], has_rules.into());
        assert_eq!(get(0x21).is_some(), has_rules);
        assert!(self.stays.is_none());
        assert!(self.network.is_none(), "it is still in another one");
        self.entered.push(entering.clone());
        self.entering = Some(entering);
    }

    /// How it has gone: the three first numbers, and the elements of the network.
    pub fn answer_entry(&mut self, numbers: [u16; 3], elements: &[u8]) {
        let entering = self.entering.take().unwrap();
        let mut body = Vec::new();
        if entering.get(0x233).is_some() {
            // As it was in the air.
            body.extend([0x10, 0, 0, 0]);
            for mac in [OWN, entering.network, entering.network] {
                body.extend(mac);
            }
            body.extend([0; 2]);
        }
        body.extend(halves(&numbers));
        body.extend(elements);
        if numbers[1] == 0 {
            self.network = Some(entering.network);
        }
        let counter = 0;
        self.say(0x12, counter, 0, &body);
    }

    fn key(&mut self, body: &[u8]) {
        let network = self.network.expect("it is in none");
        assert_eq!(half(body, 0), 1);
        let all = pieces(&body[2..]);
        let [(kind, value)] = &all[..] else {
            panic!("{all:?}")
        };
        let is_first = self.group.is_none();
        let usual = if is_first { 8 } else { 0 };
        if *kind == 0x19C {
            assert!(self.how.has_new_keys);
            let (number, cipher, marks) = (value[6], value[7], half(value, 8));
            if cipher == 5 {
                assert_eq!((value.len(), &value[..6]), (10, &[0xFF; 6][..]));
                assert_eq!(marks, 0x25);
                self.chosen = Some(number);
                return;
            }
            let size = usize::from(half(value, 18));
            let one = Installed {
                cipher: cipher.into(),
                marks,
                key: value[20..20 + size].to_vec(),
                counter: Some(value[10..18].try_into().unwrap()),
                number: Some(number),
            };
            assert!(value[20 + size..].iter().all(|&byte| byte == 0));
            let whole = (cipher, value.len(), size);
            assert!([(1, 52, 32), (2, 52, 16), (4, 36, 16)].contains(&whole));
            if marks & 2 != 0 {
                assert_eq!((&value[..6], number), (&network[..], 0));
                assert_eq!((marks, cipher), (0x36 | usual, 2));
                self.pairwise = Some(one);
            } else {
                assert_eq!(value[..6], [0xFF; 6]);
                if cipher == 4 {
                    assert_eq!(marks, 0x424);
                    self.management = Some(one);
                } else {
                    assert_eq!(marks, 0x25 | usual);
                    self.group = Some(one);
                }
            }
            return;
        }
        assert_eq!(*kind, 0x100);
        assert!(!self.how.has_new_keys);
        let (cipher, marks, size) = (half(value, 0), half(value, 2), half(value, 4));
        assert_eq!(value.len(), 6 + usize::from(size));
        let one = Installed {
            cipher,
            marks,
            key: value[6..].to_vec(),
            counter: None,
            number: None,
        };
        match (marks, cipher, size) {
            (6, 2, 16) => self.pairwise = Some(one),
            (5, 2, 16) | (5, 1, 32) => self.group = Some(one),
            (0x404, 4, 24) => self.management = Some(one),
            other => panic!("{other:?}"),
        }
    }

    /// Something to be sent, from its header on.
    pub fn frame(&mut self, data: &[u8]) {
        assert!(data.len() <= usize::from(self.how.accepts));
        let (size, start) = (usize::from(half(data, 2)), usize::from(half(data, 4)));
        assert_eq!((data[0], data[1], word(data, 8)), (0, 0, 0));
        assert_eq!((half(data, 15), half(data, 18)), (0, 0));
        assert_eq!(start + size, data.len());
        let body = &data[start..];
        match half(data, 6) {
            0 => {
                let (flags, mark) = (data[13], data[17]);
                assert_eq!(flags, if mark == 0 { 0 } else { 0x20 });
                assert!(mark < 16 && start >= 20 && body.len() >= 14);
                assert!(self.network.is_some());
                self.sent.push(Sent {
                    ethernet: body.to_vec(),
                    priority: data[12],
                    mark,
                    is_protected: self.pairwise.is_some(),
                });
                if mark != 0 && !self.how.hides_marks {
                    self.news(0x74, &[0, mark, 0]);
                }
            }
            0xE5 => {
                assert_eq!((data[12], start), (7, 28));
                assert_eq!((word(data, 20), word(data, 24)), (0xE5, 0));
                assert_eq!(usize::from(half(body, 0)), body.len() - 2);
                assert_eq!(body[26..32], [0xFF; 6]);
                let (_, until) = self.stays.expect("it is not there");
                assert!(self.now < until);
                self.said.push([&body[2..26], &body[32..]].concat());
            }
            other => panic!("{other:x}"),
        }
    }

    pub fn arrives(&mut self, what: u16, number: u16, priority: u8, body: &[u8]) {
        let mut all = vec![0; 19 + 5];
        all[2..4].copy_from_slice(&(body.len() as u16).to_le_bytes());
        all[4] = 24;
        all[6..8].copy_from_slice(&what.to_le_bytes());
        all[8..10].copy_from_slice(&number.to_le_bytes());
        all[10] = priority;
        // 45 dB above a noise of -90 dBm.
        (all[12], all[13]) = (45, -90i8 as u8);
        all.extend(body);
        self.out.push_back(Out::Frame(all));
    }

    /// An Ethernet frame that comes from the network.
    pub fn hear(&mut self, ethernet: &[u8]) {
        self.number = (self.number + 1) % 4096;
        self.is_short = !self.is_short;
        let mut body = ethernet.to_vec();
        if !self.is_short {
            let size = (6 + ethernet.len() - 12) as u16;
            let front = [&size.to_be_bytes()[..], &[0xAA, 0xAA, 3, 0, 0, 0]].concat();
            body.splice(12..12, front);
        }
        self.arrives(0, self.number, 0, &body);
    }

    /// A message that is not of data, as it is in the air.
    pub fn hear_order(&mut self, frame: &[u8]) {
        if self.gives >> (frame[0] >> 4) & 1 == 0 {
            return;
        }
        let whole = [&frame[..24], &[0; 6], &frame[24..]].concat();
        let body = [&(whole.len() as u16).to_le_bytes()[..], &whole].concat();
        self.arrives(0xE5, 0, 0, &body);
    }

    /// The network, or the chip, ends it.
    pub fn lose(&mut self, what: u16, reason: u16) {
        self.forget_network();
        self.news(what, &reason.to_le_bytes());
    }
}

pub fn halves(all: &[u16]) -> Vec<u8> {
    all.iter().flat_map(|one| one.to_le_bytes()).collect()
}

pub fn channel(band: u8, number: u8) -> Channel {
    let band = [Band::Two, Band::Five][usize::from(band)];
    Channel { band, number }
}

fn described(one: &Near) -> Vec<u8> {
    let mut all = vec![7; 8];
    all.extend(halves(&[100, one.abilities]));
    all.extend(&one.elements);
    all
}

fn short_result(found: &[Near]) -> Vec<u8> {
    let mut list = Vec::new();
    let (mut times, mut places) = (Vec::new(), Vec::new());
    for one in found {
        let mut own = Vec::from(one.mac);
        own.push(-one.signal as u8);
        own.extend(described(one));
        list.extend((own.len() as u16).to_le_bytes());
        list.extend(own);
        times.extend(0x1234_5678u64.to_le_bytes());
        places.extend([u8::from(one.channel.band == Band::Five), one.channel.number]);
    }
    let mut all = Vec::from((list.len() as u16).to_le_bytes());
    all.push(found.len() as u8);
    all.extend(list);
    all.extend(piece(0x113, &times));
    all.extend(piece(0x12A, &places));
    all
}

/// Each network in its own piece of news.
fn long_result(found: &[Near], hides_nothing: bool) -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    for (at, one) in found.iter().enumerate() {
        let network = piece(0x156, &[&one.mac[..], &described(one)].concat());
        let mut how = halves(&[i16::from(one.signal) as u16, 0]);
        let band = u8::from(one.channel.band == Band::Five);
        how.extend([9, band, one.channel.number, 0]);
        how.extend(0x1234_5678u64.to_le_bytes());
        let body = [network, piece(0x157, &how)].concat();
        let has_more = u8::from(at + 1 < found.len());
        let mut news = vec![has_more, 0, 0, 0];
        news.extend((body.len() as u16).to_le_bytes());
        news.push(1);
        news.extend(body);
        all.push(news);
    }
    if found.is_empty() && !hides_nothing {
        all.push(vec![0; 7]);
    }
    all
}
