//! The program of a made-up chip: what it does with the orders, whatever the way they come. It demands what
//! the real ones need, and complains of what they would not forgive.

use std::collections::{HashMap, HashSet, VecDeque};
use wifi::frame::{self, kind};
use wifi::{Band, Channel, Mac};

pub const OWN: Mac = [2, 0, 0, 0, 0, 1];
pub const UNKNOWN: i32 = -23;
const WRONG: i32 = -2;
const NOT_NOW: i32 = -8;

pub fn word(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

pub fn half(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(data[at..at + 2].try_into().unwrap())
}

/// What the chip says without being asked.
#[derive(Clone, Debug)]
pub enum Out {
    News(Vec<u8>),
    Frame(Vec<u8>),
}

/// A network that there is around.
#[derive(Clone)]
pub struct Near {
    pub beacon: Vec<u8>,
    pub channel: Channel,
    pub signal: i16,
    /// It only says its name to whoever already knows it.
    pub hidden: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Search {
    pub version: u32,
    pub channels: Vec<Channel>,
    pub names: Vec<Vec<u8>>,
    pub only_listens: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    pub data: Vec<u8>,
    pub cipher: u32,
    pub is_for_all: bool,
    pub sequence: u64,
    pub mac: Mac,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: Vec<u8>,
    pub mac: Mac,
    pub channel: Channel,
    /// It was asked in the way that all of them know.
    pub is_short: bool,
}

/// What each program knows, and what goes wrong.
#[derive(Clone)]
pub struct How {
    pub mac: Mac,
    pub limits: Option<Vec<u8>>,
    pub is_old_dialect: bool,
    pub scan_version: Option<u16>,
    pub wireless_version: Option<(u16, u16)>,
    pub join_version: Option<u16>,
    pub protects_orders: bool,
    pub has_long_events: bool,
    pub has_five: bool,
    pub refuses: Vec<&'static str>,
    pub is_mute: Option<fn(u32, &str) -> bool>,
    /// What it answers instead.
    pub says: HashMap<&'static str, Vec<u8>>,
}

pub struct Program {
    pub how: How,
    pub is_up: bool,
    pub variables: HashMap<String, Vec<u8>>,
    pub numbers: HashMap<u32, u32>,
    pub limits: Vec<u8>,
    are_limits_whole: bool,
    pub events: Vec<u8>,
    pub search: Option<Search>,
    pub searches: Vec<Search>,
    pub near: Vec<Near>,
    pub heard: HashSet<u8>,
    pub entering: Option<Entry>,
    pub network: Option<Mac>,
    pub answer: Vec<u8>,
    pub keys: HashMap<u8, Installed>,
    pub pairwise: Option<Installed>,
    /// The frames that have gone out, and whether they were encrypted.
    pub sent: Vec<(Vec<u8>, bool)>,
    pub left: Vec<u32>,
    pub out: VecDeque<Out>,
    pub signal: i32,
}

pub fn channels(is_whole: bool) -> Vec<Channel> {
    let two = (1..=13).map(|number| (Band::Two, number));
    let five = [
        36, 40, 44, 48, 52, 56, 60, 64, 100, 104, 108, 112, 116, 120, 124, 128, 132, 136, 140, 149,
        153, 157, 161, 165,
    ];
    let five = five
        .into_iter()
        .filter(|_| is_whole)
        .map(|number| (Band::Five, number));
    let all = two.chain(five);
    all.map(|(band, number)| Channel { band, number }).collect()
}

impl Program {
    pub fn new(how: How) -> Self {
        Self {
            how,
            is_up: false,
            variables: HashMap::new(),
            numbers: HashMap::new(),
            limits: Vec::new(),
            are_limits_whole: false,
            events: Vec::new(),
            search: None,
            searches: Vec::new(),
            near: Vec::new(),
            heard: HashSet::new(),
            entering: None,
            network: None,
            answer: Vec::new(),
            keys: HashMap::new(),
            pairwise: None,
            sent: Vec::new(),
            left: Vec::new(),
            out: VecDeque::new(),
            signal: -35,
        }
    }

    /// Everything that is lost when it is started again. What there is in the air stays.
    pub fn restart(&mut self) {
        let near = std::mem::take(&mut self.near);
        *self = Self::new(self.how.clone());
        self.near = near;
    }

    pub fn write_channel(&self, channel: Channel) -> u16 {
        let is_five = channel.band == Band::Five;
        let start = match (self.how.is_old_dialect, is_five) {
            (true, false) => 0x2B00,
            (true, true) => 0x1B00,
            (false, false) => 0x1000,
            (false, true) => 0xD000,
        };
        start | u16::from(channel.number)
    }

    fn read_channel(&self, number: u16) -> Channel {
        let all = channels(self.how.has_five);
        let own = all
            .into_iter()
            .find(|one| self.write_channel(*one) == number);
        own.unwrap_or_else(|| panic!("there is no channel {number:x}"))
    }

    fn number(&self, name: &str) -> u32 {
        self.variables.get(name).map_or(0, |data| word(data, 0))
    }

    /// `None` if it does not answer.
    pub fn order(&mut self, number: u32, data: &[u8], size: usize) -> Option<Result<Vec<u8>, i32>> {
        const GET: u32 = 262;
        const SET: u32 = 263;
        let (name, rest) = match number {
            GET | SET => {
                let end = data
                    .iter()
                    .position(|byte| *byte == 0)
                    .expect("a name has an end");
                let name = std::str::from_utf8(&data[..end]).unwrap();
                (name.to_owned(), &data[end + 1..])
            }
            _ => (String::new(), data),
        };
        if self.how.is_mute.is_some_and(|is_one| is_one(number, &name)) {
            return None;
        }
        if self.how.refuses.contains(&&*name) {
            return Some(Err(WRONG));
        }
        let result = match number {
            GET => self.get(&name, rest),
            SET => self.set(&name, rest).map(|()| data.to_vec()),
            _ => self.command(number, data),
        };
        Some(result.map(|mut answer| {
            if self.how.says.contains_key(&*name) {
                answer.truncate(size);
            }
            assert!(answer.len() <= size, "it does not fit: {number} {name}");
            // It gives the whole room that it was given.
            answer.resize(size, 0);
            answer
        }))
    }

    fn command(&mut self, number: u32, data: &[u8]) -> Result<Vec<u8>, i32> {
        match number {
            1 => return Ok(u32::to_le_bytes(if self.how.is_old_dialect { 1 } else { 2 }).to_vec()),
            2 => {
                assert!(!self.events.is_empty(), "nobody would hear what it says");
                self.is_up = true;
            }
            26 => {
                assert_eq!(data.len(), 52);
                self.enter(data, 36, true)?;
            }
            50 => {
                // Its only channel is the one of stopping.
                assert_eq!(half(data, data.len() - 2), 0xFFFF);
                assert_eq!(word(data, data.len() - 6), 1);
                self.search = None;
            }
            52 => {
                if !data.is_empty() {
                    assert_eq!(data.len(), 12);
                    self.left.push(word(data, 0));
                }
                (self.network, self.entering, self.pairwise) = (None, None, None);
            }
            127 => {
                self.network.ok_or(NOT_NOW)?;
                assert_eq!(data.len(), 12);
                return Ok([&self.signal.to_le_bytes()[..], &data[4..]].concat());
            }
            20 | 86 | 185 | 187 | 219 | 258 => {
                self.numbers.insert(number, word(data, 0));
            }
            _ => return Err(UNKNOWN),
        }
        Ok(data.to_vec())
    }

    fn get(&mut self, name: &str, given: &[u8]) -> Result<Vec<u8>, i32> {
        if let Some(said) = self.how.says.get(name) {
            return Ok(said.clone());
        }
        let number = |value: u32| Ok(value.to_le_bytes().to_vec());
        let halves = |all: &[u16]| Ok(all.iter().flat_map(|one| one.to_le_bytes()).collect());
        match name {
            "cur_etheraddr" => Ok(self.how.mac.to_vec()),
            "rxchain" => number(0b11),
            "nmode" => number(1),
            "vhtmode" => number(u32::from(!self.how.is_old_dialect)),
            "mfp" if self.how.protects_orders => number(0),
            "scan_ver" => match self.how.scan_version {
                Some(version) => halves(&[1, 6, version]),
                None => Err(UNKNOWN),
            },
            "wlc_ver" => match self.how.wireless_version {
                Some((major, minor)) => halves(&[1, 16, 9, 9, 9, 9, major, minor]),
                None => Err(UNKNOWN),
            },
            "join_ver" => match self.how.join_version {
                Some(version) => halves(&[1, 8, version, 0]),
                None => Err(UNKNOWN),
            },
            "event_msgs_ext" if self.how.has_long_events => {
                assert_eq!(given[..4], [1, 0, 27, 27]);
                Ok([&[1, 0, 27, 27][..], &[0; 27]].concat())
            }
            "chanspecs" => {
                let mut all: Vec<u32> = channels(self.how.has_five)
                    .into_iter()
                    .map(|one| self.write_channel(one).into())
                    .collect();
                if !self.how.is_old_dialect {
                    // One of 80 MHz, and one that there is not.
                    all.extend([0xE02A, 0x4001]);
                }
                all.insert(0, all.len() as u32);
                Ok(all.into_iter().flat_map(u32::to_le_bytes).collect())
            }
            "per_chan_info" => {
                let all = channels(self.how.has_five);
                let is_it = |one: &Channel| self.write_channel(*one) == half(given, 0);
                let channel = all.into_iter().find(is_it).ok_or(WRONG)?;
                let is_quiet = channel.number == 3;
                let has_radar = (52..=140).contains(&channel.number);
                number(u32::from(is_quiet) << 5 | u32::from(has_radar) << 3 | 3)
            }
            "wsec" => number(self.number(name)),
            "assoc_info" => {
                self.network.ok_or(NOT_NOW)?;
                Ok([
                    &[20, 0, 0, 0],
                    &(self.answer.len() as u32).to_le_bytes()[..],
                ]
                .concat())
            }
            "assoc_resp_ies" => Ok(self.answer.clone()),
            _ => Err(UNKNOWN),
        }
    }

    fn set(&mut self, name: &str, data: &[u8]) -> Result<(), i32> {
        const NUMBERS: [&str; 13] = [
            "mpc",
            "txbf",
            "bcn_timeout",
            "roam_off",
            "arp_ol",
            "arpoe",
            "ndoe",
            "allmulti",
            "wpa_auth",
            "auth",
            "wsec",
            "sup_wpa",
            "mfp",
        ];
        match name {
            "mfp" if !self.how.protects_orders => return Err(UNKNOWN),
            _ if NUMBERS.contains(&name) => assert_eq!(data.len(), 4, "{name}"),
            "cur_etheraddr" => self.how.mac = data.try_into().unwrap(),
            "join_pref" => assert!(data.ends_with(&[1, 2, 0, 0])),
            "wpaie" => {}
            "clmload" => self.take_limits(data),
            "event_msgs" => {
                assert!(!self.how.has_long_events);
                self.listen(data);
            }
            "event_msgs_ext" if self.how.has_long_events => {
                assert_eq!(data[..4], [1, 3, 27, 0]);
                self.listen(&data[4..]);
            }
            "escan" => return self.search(data),
            "join" => {
                let is_new = self.how.join_version == Some(1)
                    || matches!(self.how.wireless_version, Some((17.., _)));
                if is_new {
                    assert_eq!((data.len(), half(data, 0), half(data, 60)), (78, 1, 1));
                    return self.enter(&data[4..], 60, false);
                }
                assert_eq!(data.len(), 70);
                return self.enter(data, 56, false);
            }
            "wsec_key" => return self.install(data),
            _ => return Err(UNKNOWN),
        }
        self.variables.insert(name.to_owned(), data.to_vec());
        Ok(())
    }

    fn listen(&mut self, mask: &[u8]) {
        assert!(self.how.limits.is_none() || self.are_limits_whole);
        assert_eq!(mask.len(), 27);
        self.events = mask.to_vec();
    }

    fn take_limits(&mut self, data: &[u8]) {
        let (flags, kind, size) = (half(data, 0), half(data, 2), word(data, 4) as usize);
        assert_eq!((flags & 0xF000, kind, word(data, 8)), (0x1000, 2, 0));
        assert_eq!(size, data.len() - 12);
        assert!(size <= 1400 && !self.are_limits_whole);
        assert_eq!(flags & 2 != 0, self.limits.is_empty());
        self.limits.extend(&data[12..]);
        if flags & 4 != 0 {
            self.are_limits_whole = true;
            assert_eq!(Some(&self.limits), self.how.limits.as_ref());
        }
    }

    fn search(&mut self, data: &[u8]) -> Result<(), i32> {
        assert!(self.is_up);
        if self.search.is_some() || self.entering.is_some() {
            return Err(NOT_NOW);
        }
        let version = word(data, 0);
        assert_eq!(version, self.how.scan_version.unwrap_or(1).into());
        assert_eq!((half(data, 4), half(data, 6)), (1, 0x1234));
        let how = &data[8..];
        let start = if version > 1 {
            assert_eq!(
                (u32::from(half(how, 0)), usize::from(half(how, 2))),
                (version, how.len())
            );
            4
        } else {
            0
        };
        // No name of its own, any network, and any kind.
        assert_eq!(how[start..start + 36], [0; 36]);
        assert_eq!(how[start + 36..start + 43], [&[0xFF; 6][..], &[2]].concat());
        let (kind, mut at) = match version {
            1 => (how[43].into(), 44),
            _ => (word(how, 48), 52),
        };
        if version == 4 {
            assert_eq!(word(how, at), 0);
            at += 4;
        }
        assert_eq!(how[at..at + 16], [0xFF; 16]);
        let count = word(how, at + 16);
        let (names, count) = ((count >> 16) as usize, (count & 0xFFFF) as usize);
        let list = &how[at + 20..];
        let numbers: Vec<Channel> = (0..count)
            .map(|one| self.read_channel(half(list, 2 * one)))
            .collect();
        let list = &list[(2 * count).next_multiple_of(4)..];
        assert_eq!(list.len(), names * 36);
        let names = list
            .chunks(36)
            .map(|one| one[4..4 + word(one, 0) as usize].to_vec());
        let search = Search {
            version,
            channels: numbers,
            names: names.collect(),
            only_listens: kind == 1,
        };
        if !search.only_listens {
            for one in &search.channels {
                self.check_country(*one);
            }
        }
        self.search = Some(search.clone());
        self.searches.push(search);
        Ok(())
    }

    /// Where nobody has been heard, only the channels that are of everyone can be used.
    fn check_country(&self, channel: Channel) {
        let is_of_all = channel.band == Band::Two && channel.number <= 11 && channel.number != 3;
        assert!(
            is_of_all || self.heard.contains(&channel.number),
            "{channel:?}"
        );
    }

    /// Ends the part of the search that it is doing, with what there is around.
    pub fn finish_search(&mut self) {
        let Some(search) = self.search.take() else {
            return;
        };
        for one in self.near.clone() {
            if !search.channels.contains(&one.channel) {
                continue;
            }
            self.heard.insert(one.channel.number);
            let answers = |name| search.names.contains(name);
            let name = one.hidden.as_ref().filter(|name| answers(*name));
            let found = self.describe(&one, name.map(|name| &name[..]));
            self.say(69, 8, 0, 0, [0; 6], &found);
        }
        self.say(69, 0, 0, 0, [0; 6], &[]);
    }

    /// A network, as it is said in the news.
    pub fn describe(&self, near: &Near, name: Option<&[u8]>) -> Vec<u8> {
        let body = &near.beacon[24..];
        let mut elements = body[12..].to_vec();
        if let Some(name) = name {
            let old = 2 + usize::from(elements[1]);
            elements.splice(..old, [&[0, name.len() as u8], name].concat());
        }
        let mut one = vec![0; 128];
        one[..4].copy_from_slice(&109_u32.to_le_bytes());
        one[4..8].copy_from_slice(&(128 + elements.len() as u32).to_le_bytes());
        one[8..14].copy_from_slice(&near.beacon[16..22]);
        one[14..18].copy_from_slice(&body[8..12]);
        one[72..74].copy_from_slice(&self.write_channel(near.channel).to_le_bytes());
        one[78..80].copy_from_slice(&near.signal.to_le_bytes());
        one[88] = near.channel.number;
        one[116..118].copy_from_slice(&128_u16.to_le_bytes());
        one[120..124].copy_from_slice(&(elements.len() as u32).to_le_bytes());
        one.extend(elements);
        let mut all = Vec::from((12 + one.len() as u32).to_le_bytes());
        all.extend(109_u32.to_le_bytes());
        all.extend([0x34, 0x12, 1, 0]);
        all.extend(one);
        all
    }

    fn enter(&mut self, data: &[u8], at: usize, is_short: bool) -> Result<(), i32> {
        assert!(self.is_up && self.search.is_none());
        assert_eq!(self.numbers.get(&20), Some(&1));
        assert_eq!(self.numbers.get(&86), Some(&0));
        if !is_short {
            let times = [16, 320, 400, 0xFFFF_FFFF].map(u32::to_le_bytes).concat();
            assert_eq!(
                (&data[36..40], &data[40..56]),
                (&[0xFF, 0, 0, 0][..], &times[..])
            );
        }
        let place = &data[at..];
        assert_eq!(word(place, 8), 1);
        let channel = self.read_channel(half(place, 12));
        assert!(self.heard.contains(&channel.number));
        // What it says of the security has to be the same everywhere.
        let element = &self.variables["wpaie"];
        let (methods, ciphers) = (self.number("wpa_auth"), self.number("wsec"));
        if element.is_empty() {
            assert_eq!((methods, ciphers), (0, 0));
        } else {
            assert_eq!(element.len(), usize::from(element[1]) + 2);
            assert!(matches!(methods, 0x80 | 0x8000) && ciphers & 4 != 0);
        }
        assert_eq!((self.number("auth"), self.number("sup_wpa")), (0, 0));
        self.entering = Some(Entry {
            name: data[4..4 + word(data, 0) as usize].to_vec(),
            mac: place[..6].try_into().unwrap(),
            channel,
            is_short,
        });
        Ok(())
    }

    /// What it says to the network to be let in.
    pub fn ask_in(&self) -> [Vec<u8>; 2] {
        let one = self.entering.as_ref().unwrap();
        let prove = frame::management(kind::PROVE, one.mac, OWN, one.mac, &[0, 0, 1, 0, 0, 0]);
        let mut body = vec![0x11, 0, 10, 0, 0, one.name.len() as u8];
        body.extend(&one.name);
        body.extend(&self.variables["wpaie"]);
        let ask = frame::management(kind::ASK_IN, one.mac, OWN, one.mac, &body);
        [prove, ask]
    }

    /// The network has answered, with those elements if it lets it in.
    pub fn answered(&mut self, elements: Option<&[u8]>) {
        let one = self.entering.take().unwrap();
        let Some(elements) = elements else {
            self.say(0, 1, 0, 0, one.mac, &[]);
            return;
        };
        (self.network, self.answer) = (Some(one.mac), elements.to_vec());
        self.say(16, 0, 0, 1, one.mac, &[]);
        self.say(0, 0, 0, 0, one.mac, &[]);
    }

    fn install(&mut self, data: &[u8]) -> Result<(), i32> {
        assert_eq!(data.len(), 164);
        let (number, size, cipher) = (word(data, 0) as u8, word(data, 4) as usize, word(data, 112));
        let flags = word(data, 116);
        assert!(matches!(flags, 0 | 2));
        if size == 0 {
            self.keys.remove(&number);
            return Ok(());
        }
        self.network.ok_or(NOT_NOW)?;
        assert_eq!(word(data, 132), 1);
        let one = Installed {
            data: data[8..8 + size].to_vec(),
            cipher,
            is_for_all: flags == 2,
            sequence: u64::from(word(data, 140)) << 16 | u64::from(half(data, 144)),
            mac: data[156..162].try_into().unwrap(),
        };
        assert_eq!(size, if cipher == 2 { 32 } else { 16 });
        if one.is_for_all {
            assert_eq!(one.mac, [0; 6]);
            self.keys.insert(number, one);
        } else {
            assert_eq!((number, Some(one.mac)), (0, self.network));
            self.pairwise = Some(one);
        }
        Ok(())
    }

    pub fn send(&mut self, ethernet: &[u8]) {
        assert!(self.network.is_some(), "there is nobody to send it to");
        assert_eq!(ethernet[6..12], self.how.mac);
        self.sent.push((ethernet.to_vec(), self.pairwise.is_some()));
    }

    /// Something has happened to it.
    pub fn say(&mut self, what: u32, status: u32, reason: u32, flags: u16, mac: Mac, data: &[u8]) {
        if self
            .events
            .get(what as usize / 8)
            .is_some_and(|byte| byte >> (what % 8) & 1 != 0)
        {
            let news = news(what, status, reason, flags, mac, data);
            self.out.push_back(Out::News(news));
        }
    }

    /// Something that the network sends, that it has already decrypted.
    pub fn hear(&mut self, ethernet: &[u8]) {
        self.out.push_back(Out::Frame(ethernet.to_vec()));
    }
}

pub fn news(what: u32, status: u32, reason: u32, flags: u16, mac: Mac, data: &[u8]) -> Vec<u8> {
    let mut all = [
        &OWN[..],
        &OWN,
        &[0x88, 0x6C, 0x80, 1, 0, 0, 0, 0, 0x10, 0x18, 0, 1],
    ]
    .concat();
    all.extend([0, 2]);
    all.extend(flags.to_be_bytes());
    for number in [what, status, reason, 0, data.len() as u32] {
        all.extend(number.to_be_bytes());
    }
    all.extend(mac);
    all.extend(b"wl0\0\0\0\0\0\0\0\0\0\0\0\0\0");
    all.extend([0, 0]);
    all.extend(data);
    all
}
