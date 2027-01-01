//! A made-up wifi card, with access points around it, for the machines of the tests. Behind each one
//! there is a small network, with somebody who gives addresses and answers to `ping`.
//!
//! Nothing is really encrypted. The card says with which key it would do it, and what goes with
//! another one, or without any, does not arrive.

use crate::Result;
use crate::radio::Side;
use wifi::frame::{Frame, kind};
use wifi::security::Method;
use wifi::station::{Heard, Key, KeyKind};
use wifi::wire::{self, Joiner, Report, Told};
use wifi::{Band, Channel, Mac};
use wifi_keys::access_point::{AccessPoint, Sent};
use wifi_keys::handshake::Shared;

type Random = fn(&mut [u8; 32]) -> bool;

const OWN: Mac = [0x02, 0x4D, 0x49, 0x4F, 0x53, 0x01];
const PASSWORD: &str = "contrasena";

/// Different numbers each time, which is enough here.
fn random(target: &mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    for part in target.chunks_mut(8) {
        part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
    }
    true
}

struct Place {
    point: AccessPoint<Random>,
    channel: Channel,
    signal: i8,
    is_on: bool,
    is_hidden: bool,
}

pub struct Air {
    places: Vec<Place>,
    joiner: Joiner,
    /// The machine has said that it is there.
    is_started: bool,
    last_heard: u64,
    last_hello: u64,
    now: u64,
    /// When the search ends, and the name that is called.
    search: Option<(u64, Vec<u8>)>,
    /// The access point that it listens to.
    joined: Option<Mac>,
    /// When it realizes that it no longer hears it.
    loses: Option<u64>,
    keys: Vec<Key>,
    out: Vec<Report>,
    log: Vec<String>,
}

impl Air {
    pub fn new() -> Self {
        let place = |number, name: &str, method, band, channel, signal| {
            let mac = [0x02, 0x4D, 0x49, 0x4F, 0xAA, number];
            let password = PASSWORD.as_bytes();
            let mut point =
                AccessPoint::new(mac, name.as_bytes(), method, password, random as Random);
            point.number = channel;
            Place {
                point,
                channel: Channel {
                    band,
                    number: channel,
                },
                signal,
                is_on: true,
                is_hidden: false,
            }
        };
        let mut places = vec![
            place(1, "Casa", Some(Method::Password), Band::Two, 6, -71),
            place(2, "Casa", Some(Method::Password), Band::Five, 36, -58),
            place(3, "Estudio ñ", Some(Method::Sae), Band::Five, 100, -49),
            place(4, "Plaza", None, Band::Two, 11, -80),
            place(5, "Secreta", Some(Method::Sae), Band::Two, 1, -66),
        ];
        // As many of the routers that the companies give.
        places[0].point.has_old_group = true;
        places[1].point.has_old_group = true;
        places[2].point.is_direct = true;
        places[4].is_hidden = true;
        Self {
            places,
            joiner: Joiner::default(),
            is_started: false,
            last_heard: 0,
            last_hello: 0,
            now: 0,
            search: None,
            joined: None,
            loses: None,
            keys: Vec::new(),
            out: Vec::new(),
            log: Vec::new(),
        }
    }

    fn note(&mut self, text: String) {
        self.log.push(format!("{:>7} {text}", self.now));
    }

    fn has_key(&self, kind: KeyKind, key: &[u8; 16], signing: Option<[u8; 16]>) -> bool {
        let mut all = self.keys.iter();
        all.any(|one| one.kind == kind && one.key == *key && one.signing == signing)
    }

    /// Whether what goes with the keys of that access point is understood. `for_all` is what
    /// everyone receives.
    fn understands(&self, point: &AccessPoint<Random>, for_all: bool) -> bool {
        let Some(network) = &point.keys else {
            return false;
        };
        match for_all {
            true => {
                let group = &network.group;
                self.has_key(KeyKind::Group, &group.key, group.signing)
            }
            false => {
                let own = network.keys.as_ref();
                own.is_some_and(|own| self.has_key(KeyKind::Pairwise, &own.data, None))
            }
        }
    }

    /// The machine hears what an access point has sent.
    fn deliver(&mut self, place: usize, (frame, was_protected): Sent) {
        let one = &self.places[place];
        let for_all = frame.get(4).is_some_and(|byte| byte & 1 != 0);
        if was_protected && !self.understands(&one.point, for_all) {
            return self.note("it does not have the key of what it hears".into());
        }
        let heard = Heard {
            channel: one.channel,
            signal: one.signal,
            was_protected,
        };
        self.out.push(Report::Frame(frame, heard));
    }

    fn obey(&mut self, told: Told) {
        match told {
            Told::Start => {
                self.is_started = true;
                (self.search, self.joined, self.loses) = (None, None, None);
                self.keys.clear();
                self.note("start".into());
            }
            Told::Scan(name) => {
                const TIME: u64 = 300;
                self.note(format!("scan «{}»", String::from_utf8_lossy(&name)));
                self.search = Some((self.now + TIME, name));
            }
            Told::Join(mac, channel) => {
                self.note(format!("join {mac:02x?} {channel:?}"));
                let is_there = |one: &Place| one.point.mac == mac && one.channel == channel;
                self.joined = self.places.iter().any(is_there).then_some(mac);
                self.loses = None;
                self.keys.clear();
            }
            Told::Enter(number) => self.note(format!("enter {number:#x}")),
            Told::Install(key) => {
                self.note(format!("install {:?} {}", key.kind, key.number));
                self.keys.retain(|one| one.kind != key.kind);
                self.keys.push(key);
            }
            Told::Leave => {
                self.note("leave".into());
                self.joined = None;
                self.keys.clear();
            }
            Told::Send {
                frame,
                is_protected,
            } => self.carry(&frame, is_protected),
        }
    }

    /// What the machine sends to the access point that it listens to.
    fn carry(&mut self, frame: &[u8], is_protected: bool) {
        const KEY_MESSAGE: [u8; 2] = [0x88, 0x8E];
        let is_it = |one: &Place| one.is_on && Some(one.point.mac) == self.joined;
        let Some(place) = self.places.iter().position(is_it) else {
            return;
        };
        let read = Frame::read(frame);
        let is_data = |one: &Frame| {
            matches!(one.kind, kind::DATA | kind::PRIORITY_DATA) && !one.body.is_empty()
        };
        let is_key = |one: &Frame| one.body.get(6..8) == Some(&KEY_MESSAGE);
        let is_plain_data = read
            .as_ref()
            .is_some_and(|one| is_data(one) && !is_key(one));
        let point = &self.places[place].point;
        if is_protected && !self.understands(point, false) {
            return self.note("the network does not understand what it is sent".into());
        }
        if is_plain_data && !is_protected && point.method.is_some() {
            return self.note("it sends data without encrypting".into());
        }
        let point = &mut self.places[place].point;
        let mut answers = point.receive(frame);
        let arrived = std::mem::take(&mut point.arrived);
        for ethernet in arrived {
            let point = &self.places[place].point;
            let number = point.mac[5];
            let answer = Gateway { number }.answer(&ethernet);
            answers.extend(answer.map(|answer| point.send(&answer)));
        }
        for answer in answers {
            self.deliver(place, answer);
        }
    }

    fn finish_search(&mut self, called: &[u8]) {
        for place in 0..self.places.len() {
            let one = &mut self.places[place];
            if !one.is_on {
                continue;
            }
            let name = one.point.name.clone();
            if one.is_hidden && name != called {
                one.point.name.clear();
            }
            let beacon = one.point.beacon();
            one.point.name = name;
            self.deliver(place, (beacon, false));
        }
        self.out.push(Report::Scanned);
    }

    fn named(&self, name: &str) -> Result<Vec<usize>> {
        let all = self.places.iter().enumerate();
        let found = all.filter(|(_, one)| one.point.name == name.as_bytes());
        let found: Vec<usize> = found.map(|(place, _)| place).collect();
        match found[..] {
            [] => Err(format!("there is no network «{name}»").into()),
            _ => Ok(found),
        }
    }
}

impl Side for Air {
    fn restart(&mut self) {
        (self.is_started, self.last_heard, self.last_hello) = (false, 0, 0);
        self.now = 0;
        self.joiner = Joiner::default();
    }

    fn serve(&mut self, bytes: &[u8], now: u64) -> Vec<u8> {
        const HELLO: u64 = 40;
        const SILENCE: u64 = 1000;
        self.now = now;
        if !bytes.is_empty() {
            self.last_heard = now;
        }
        self.joiner.push(bytes);
        self.joiner.skip_to_start();
        while let Some(told) = self.joiner.take_told() {
            self.obey(told);
        }
        // The machine may have been restarted without unplugging anything.
        let is_quiet = !self.is_started || now - self.last_heard > SILENCE;
        if is_quiet && now - self.last_hello >= HELLO {
            self.last_hello = now;
            self.out.push(Report::Hello(OWN));
        }
        if let Some((_, name)) = self.search.take_if(|(end, _)| now >= *end) {
            self.finish_search(&name);
        }
        if self.loses.take_if(|at| now >= *at).is_some() {
            self.note("lost".into());
            self.out.push(Report::Lost);
        }
        let out = std::mem::take(&mut self.out);
        out.iter().flat_map(wire::write_report).collect()
    }

    /// `off`, `on`, `rekey` and `put-out`, with the name of the network.
    fn act(&mut self, action: &str) -> Result {
        let (verb, name) = action.split_once(' ').unwrap_or((action, ""));
        let places = self.named(name)?;
        self.note(format!("{verb} {name}"));
        for place in places {
            const NOTICES: u64 = 1500;
            let is_joined = Some(self.places[place].point.mac) == self.joined;
            match verb {
                "off" => {
                    self.places[place].is_on = false;
                    if is_joined {
                        self.loses = Some(self.now + NOTICES);
                    }
                }
                "on" => self.places[place].is_on = true,
                "rekey" if is_joined => {
                    let group = Shared {
                        number: 2,
                        key: [0x22; 16],
                        signing: None,
                        sequence: [0; 6],
                    };
                    let sent = self.places[place].point.change(group);
                    let sent = sent.ok_or("there is nobody to change the key of")?;
                    self.deliver(place, sent);
                }
                "put-out" if is_joined => {
                    const INACTIVE: u16 = 4;
                    let point = &self.places[place].point;
                    let is_protected = point.method == Some(Method::Sae);
                    let sent = point.put_out(OWN, INACTIVE, is_protected);
                    self.deliver(place, sent);
                }
                "rekey" | "put-out" => {}
                _ => return Err(format!("the air does not know how to do «{action}»").into()),
            }
        }
        Ok(())
    }

    fn log(&self) -> Vec<String> {
        self.log.clone()
    }
}

/// Whoever is behind an access point: it gives addresses of 192.168.(100 + its number).0/24.
struct Gateway {
    number: u8,
}

fn sum(parts: &[&[u8]]) -> u16 {
    let mut total = 0;
    for part in parts {
        for pair in part.chunks(2) {
            total += u32::from(pair[0]) << 8 | u32::from(*pair.get(1).unwrap_or(&0));
        }
    }
    while total > 0xFFFF {
        total = (total & 0xFFFF) + (total >> 16);
    }
    !(total as u16)
}

impl Gateway {
    fn mac(&self) -> Mac {
        [0x02, 0x4D, 0x49, 0x4F, 0xBB, self.number]
    }

    fn address(&self, last: u8) -> [u8; 4] {
        [192, 168, 100 + self.number, last]
    }

    fn answer(&self, frame: &[u8]) -> Option<Vec<u8>> {
        const IP: [u8; 2] = [8, 0];
        const ARP: [u8; 2] = [8, 6];
        let (header, body) = frame.split_at_checked(14)?;
        let guest = &header[6..12];
        let kind = [header[12], header[13]];
        let answer = match kind {
            ARP => self.say_who(body)?,
            IP => self.packet(body)?,
            _ => return None,
        };
        Some([guest, &self.mac(), &kind, &answer].concat())
    }

    fn say_who(&self, body: &[u8]) -> Option<Vec<u8>> {
        let (start, own) = (body.get(..6)?, self.address(1));
        if body.get(6..8)? != [0, 1] || body.get(24..28)? != own {
            return None;
        }
        Some([start, &[0, 2], &self.mac(), &own, &body[8..18]].concat())
    }

    fn packet(&self, packet: &[u8]) -> Option<Vec<u8>> {
        const ICMP: u8 = 1;
        const UDP: u8 = 17;
        let header = usize::from(packet.first()? & 15) * 4;
        let size = usize::from(u16::from_be_bytes([*packet.get(2)?, *packet.get(3)?]));
        let data = packet.get(header..size)?;
        let from = packet.get(12..16)?;
        match packet[9] {
            ICMP if packet[16..20] == self.address(1) && data.first() == Some(&8) => {
                let mut answer = data.to_vec();
                (answer[0], answer[2], answer[3]) = (0, 0, 0);
                let check = sum(&[&answer]).to_be_bytes();
                answer[2..4].copy_from_slice(&check);
                Some(self.wrap(ICMP, from.try_into().ok()?, &answer))
            }
            UDP if data.get(2..4)? == [0, 67] => {
                let answer = self.lease(&data[8..])?;
                let size = (answer.len() as u16 + 8).to_be_bytes();
                let header = [&[0, 67, 0, 68][..], &size, &[0, 0]].concat();
                Some(self.wrap(UDP, [255; 4], &[header, answer].concat()))
            }
            _ => None,
        }
    }

    fn wrap(&self, protocol: u8, to: [u8; 4], data: &[u8]) -> Vec<u8> {
        let size = (20 + data.len() as u16).to_be_bytes();
        let mut header = vec![0x45, 0, size[0], size[1], 0, 0, 0, 0, 64, protocol, 0, 0];
        header.extend(self.address(1));
        header.extend(to);
        let check = sum(&[&header]).to_be_bytes();
        header[10..12].copy_from_slice(&check);
        header.extend(data);
        header
    }

    /// DHCP: always the same address.
    fn lease(&self, asked: &[u8]) -> Option<Vec<u8>> {
        const OPTIONS: usize = 240;
        let mut options = asked.get(OPTIONS..)?;
        let kind = loop {
            match *options {
                [53, 1, kind, ..] => break kind,
                [0, ref rest @ ..] => options = rest,
                [_, size, ref rest @ ..] => options = rest.get(usize::from(size)..)?,
                _ => return None,
            }
        };
        let answer = match kind {
            1 => 2,
            3 => 5,
            _ => return None,
        };
        let mut message = asked[..OPTIONS].to_vec();
        message[0] = 2;
        message[16..20].copy_from_slice(&self.address(50));
        let own = self.address(1);
        message.extend([53, 1, answer, 54, 4]);
        message.extend(own);
        message.extend([51, 4, 0, 0, 14, 16, 1, 4, 255, 255, 255, 0, 3, 4]);
        message.extend(own);
        message.extend([6, 4]);
        message.extend(own);
        message.push(255);
        Some(message)
    }
}
