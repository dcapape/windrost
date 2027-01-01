//! This computer in a network: which ones there are, coming into one and staying there.
//!
//! What it wants from the card comes out of `next_action`, in order, and what whoever has the
//! passwords needs to know, out of `next_event`.

use crate::element::{self, kind as piece};
use crate::frame::{self, Frame, flag, kind};
use crate::security::{self, Kind, Skills};
use crate::{Band, Channel, EVERYONE, Mac};
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// How long a network that is no longer heard is remembered.
const FORGET: u64 = 30_000;
/// How long an answer is waited for, and how many times it is asked.
const ANSWER: u64 = 500;
const TRIES: u8 = 4;
/// How long the keys may take: whoever has to accept may be a person, or a slow network.
const KEYS: u64 = 10_000;
/// More networks than there can be around.
const MOST: usize = 256;
const KEY_MESSAGE: [u8; 2] = [0x88, 0x8E];

/// A network that is heard. Several access points can be of the same one: they share the name.
#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub mac: Mac,
    /// Without any encoding in particular, although it is usually UTF-8. Empty if it hides it.
    pub name: Vec<u8>,
    pub channel: Channel,
    /// In dBm: from -30, next to it, to -90, when it is hardly heard.
    pub signal: i8,
    pub kind: Kind,
    pub abilities: u16,
    /// How long goes by between two beacons, in units of 1.024 ms.
    pub interval: u16,
    pub elements: Vec<u8>,
    pub seen: u64,
}

impl Network {
    /// Its elements of security, as it announces them.
    pub fn security(&self) -> Option<&[u8]> {
        element::find(&self.elements, piece::SECURITY).map(|one| one.whole)
    }

    pub fn more_security(&self) -> Option<&[u8]> {
        element::find(&self.elements, piece::MORE_SECURITY).map(|one| one.whole)
    }

    fn has_priorities(&self) -> bool {
        const PRIORITIES: [u8; 5] = [0x00, 0x50, 0xF2, 2, 1];
        let mut all = element::read(&self.elements);
        all.any(|one| one.kind == piece::VENDOR && one.body.starts_with(&PRIORITIES))
            || element::find(&self.elements, piece::HT).is_some()
    }
}

/// What the card says of a frame that it has received.
#[derive(Clone, Copy, Debug)]
pub struct Heard {
    pub channel: Channel,
    pub signal: i8,
    /// It came encrypted, and it was well encrypted.
    pub was_protected: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyKind {
    Pairwise,
    Group,
    /// Of the orders that are for everyone.
    Management,
}

/// All of them are of AES, of 16 bytes, but that of everyone can be of TKIP.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Key {
    pub kind: KeyKind,
    pub number: u8,
    pub key: [u8; 16],
    /// Only in one of TKIP: with what each frame is signed, first those of the network and then those of
    /// the computers.
    pub signing: Option<[u8; 16]>,
    /// What has already been used of it: what comes with less is a repetition.
    pub sequence: [u8; 6],
}

/// What the card has to do.
#[derive(Clone, PartialEq, Debug)]
pub enum Action {
    /// Listens on all its channels, asking by that name where it is allowed, and says when it is done.
    Scan(Vec<u8>),
    /// Stays on the channel of a network, with it as the only one it listens to.
    Join(Network),
    Send {
        frame: Vec<u8>,
        /// With the pairwise key.
        is_protected: bool,
    },
    /// The network has accepted: the number it gives to this computer, and what it has said.
    Enter {
        number: u16,
        elements: Vec<u8>,
        has_priorities: bool,
    },
    Install(Key),
    /// Forgets the network and its keys.
    Leave,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    /// It was wanted here.
    Asked,
    /// It has not answered.
    Silent,
    /// It has not let this computer in, for the reason with that number (9.4.1.9).
    Refused(u16),
    /// It has put it out, for the reason with that number (9.4.1.7).
    PutOut(u16),
    /// The password is another one.
    WrongPassword,
    /// The keys have not arrived. In WPA2 it usually means the same.
    WithoutKeys,
    /// What the network says when it gives the keys is not what it announced.
    Changed,
    /// It is no longer heard.
    Lost,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    /// The list of networks is new.
    Scanned,
    /// A message of WPA3 from the network.
    Proof {
        step: u16,
        status: u16,
        body: Vec<u8>,
    },
    /// The network has accepted, and now the keys are missing.
    Entered,
    /// A message about keys, from its header on.
    KeyMessage(Vec<u8>),
    /// Data can go through.
    Connected,
    Left(Reason),
}

/// How a network is entered.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Way {
    Open,
    /// With keys. These are the security elements to ask with, and whether the messages of WPA3 go
    /// first.
    Protected {
        asked: Vec<u8>,
        has_proof: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Out,
    /// Showing that the password is known, or in an open network, nothing.
    Proving,
    /// Asking to come in.
    Asking,
    /// In, but without keys.
    Waiting,
    Connected,
}

struct Target {
    network: Network,
    way: Way,
    /// The last thing that was sent, in case it has to be repeated.
    last: Vec<u8>,
    /// Of the messages of WPA3, the last one that was sent. Zero if there is none.
    step: u16,
    tries: u8,
    deadline: Option<u64>,
    has_pairwise: bool,
}

impl Target {
    /// Both have said that they can, and there already is a key for it.
    fn protects_orders(&self) -> bool {
        let is_agreed = match &self.way {
            Way::Open => false,
            Way::Protected { asked, .. } => security::is_protected(asked),
        };
        self.has_pairwise && is_agreed
    }
}

pub struct Station {
    own: Mac,
    /// The elements that say what the card can do, in each band.
    abilities: Vec<(Band, Vec<u8>)>,
    skills: Skills,
    /// The card does by itself what goes before being in, when it is asked to come in.
    is_slow: bool,
    networks: Vec<Network>,
    is_scanning: bool,
    state: State,
    target: Option<Target>,
    actions: VecDeque<Action>,
    events: VecDeque<Event>,
}

impl Station {
    pub fn new(own: Mac, abilities: Vec<(Band, Vec<u8>)>) -> Self {
        Self {
            own,
            abilities,
            skills: Skills::ALL,
            is_slow: false,
            networks: Vec::new(),
            is_scanning: false,
            state: State::Out,
            target: None,
            actions: VecDeque::new(),
            events: VecDeque::new(),
        }
    }

    /// With a card that may not be able to do everything.
    pub fn with_skills(self, skills: Skills) -> Self {
        Self { skills, ..self }
    }

    /// With a card that comes in by itself when the frame that asks for it is sent, and only then answers.
    pub fn with_slow_entry(self, is_slow: bool) -> Self {
        Self { is_slow, ..self }
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// The one that it is in, or that it is coming into.
    pub fn current(&self) -> Option<&Network> {
        self.target.as_ref().map(|target| &target.network)
    }

    pub fn networks(&self) -> &[Network] {
        &self.networks
    }

    pub fn is_scanning(&self) -> bool {
        self.is_scanning
    }

    pub fn next_action(&mut self) -> Option<Action> {
        self.actions.pop_front()
    }

    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Looks for the networks that there are. Those that hide only answer to their `name`.
    pub fn scan(&mut self, name: &[u8]) {
        if !core::mem::replace(&mut self.is_scanning, true) {
            self.actions.push_back(Action::Scan(name.into()));
        }
    }

    /// The card has finished.
    pub fn scanned(&mut self, now: u64) {
        self.is_scanning = false;
        let own = self.current().map(|network| network.mac);
        let is_recent = |one: &Network| now.saturating_sub(one.seen) < FORGET;
        self.networks
            .retain(|one| is_recent(one) || Some(one.mac) == own);
        self.events.push_back(Event::Scanned);
    }

    /// What a card without its own search has to send in each channel where it can.
    pub fn probe(&self, name: &[u8], band: Band) -> Vec<u8> {
        let mut body = Vec::new();
        element::write(&mut body, piece::NAME, name);
        element::write_rates(&mut body, rates(band));
        body.extend(self.abilities_in(band));
        frame::management(kind::PROBE, EVERYONE, self.own, EVERYONE, &body)
    }

    fn abilities_in(&self, band: Band) -> &[u8] {
        let own = self.abilities.iter().find(|one| one.0 == band);
        own.map_or(&[], |(_, elements)| elements)
    }

    /// Comes into one of the networks that are heard, leaving the one where it was. False if it is
    /// not known, or if `way` is not for it.
    pub fn join(&mut self, network: Mac, way: Way, now: u64) -> bool {
        let Some(network) = self.networks.iter().find(|one| one.mac == network) else {
            return false;
        };
        let is_right = match (&network.kind, &way) {
            (Kind::Open, Way::Open) => true,
            (Kind::Password(_), Way::Protected { asked, .. }) => !asked.is_empty(),
            _ => false,
        };
        if !is_right {
            return false;
        }
        let network = network.clone();
        if self.target.is_some() {
            self.leave();
        }
        let has_proof = matches!(
            way,
            Way::Protected {
                has_proof: true,
                ..
            }
        );
        self.actions.push_back(Action::Join(network.clone()));
        self.target = Some(Target {
            network,
            way,
            last: Vec::new(),
            step: 0,
            tries: 0,
            // With WPA3, the first message has to be brought by whoever has the password.
            deadline: Some(now + KEYS),
            has_pairwise: false,
        });
        self.state = State::Proving;
        if !has_proof {
            // The open way, which WPA2 also uses: the keys come later.
            self.send_proof([0, 1, 0], &[], now);
        }
        true
    }

    /// Sends a message of WPA3: the first or the second `step`.
    pub fn prove(&mut self, step: u16, status: u16, body: &[u8], now: u64) {
        const SAE: u16 = 3;
        if let (State::Proving, Some(target)) = (self.state, &mut self.target) {
            target.step = step;
            self.send_proof([SAE, step, status], body, now);
        }
    }

    fn send_proof(&mut self, numbers: [u16; 3], more: &[u8], now: u64) {
        let mut body: Vec<u8> = numbers.into_iter().flat_map(u16::to_le_bytes).collect();
        body.extend(more);
        self.ask(kind::PROVE, &body, now);
    }

    /// Sends the network something that has an answer.
    fn ask(&mut self, what: u8, body: &[u8], now: u64) {
        let Some(target) = &mut self.target else {
            return;
        };
        let network = target.network.mac;
        target.last = frame::management(what, network, self.own, network, body);
        let takes_long = self.is_slow && what == kind::ASK_IN;
        // There it is the card that repeats what is needed.
        (target.tries, target.deadline) = match takes_long {
            true => (TRIES, Some(now + KEYS)),
            false => (1, Some(now + ANSWER)),
        };
        let (frame, is_protected) = (target.last.clone(), false);
        self.actions.push_back(Action::Send {
            frame,
            is_protected,
        });
    }

    /// The network has shown that it also knows the password.
    pub fn proved(&mut self, now: u64) {
        if self.state == State::Proving {
            self.ask_in(now);
        }
    }

    fn ask_in(&mut self, now: u64) {
        const IS_NETWORK: u16 = 1;
        const IS_PRIVATE: u16 = 1 << 4;
        /// Every how many beacons it listens.
        const LISTENS: u16 = 10;
        const PRIORITIES: [u8; 7] = [0x00, 0x50, 0xF2, 2, 0, 1, 0];
        let Some(target) = &self.target else {
            return;
        };
        let network = &target.network;
        // The preambles and the short slots that the network has.
        let mut abilities = IS_NETWORK | network.abilities & (1 << 5 | 1 << 10);
        if let Way::Protected { .. } = target.way {
            abilities |= IS_PRIVATE;
        }
        let mut body = Vec::from(abilities.to_le_bytes());
        body.extend(LISTENS.to_le_bytes());
        element::write(&mut body, piece::NAME, &network.name);
        element::write_rates(&mut body, &common_rates(network));
        if let Way::Protected { asked, .. } = &target.way {
            body.extend(asked);
        }
        if network.has_priorities() {
            body.extend(self.abilities_in(network.channel.band));
            element::write(&mut body, piece::VENDOR, &PRIORITIES);
        }
        self.state = State::Asking;
        self.ask(kind::ASK_IN, &body, now);
    }

    /// Sends a message about keys.
    pub fn send_key_message(&mut self, message: &[u8]) {
        if let Some(target) = &self.target {
            let mut ethernet = Vec::from(target.network.mac);
            ethernet.extend(self.own);
            ethernet.extend(KEY_MESSAGE);
            ethernet.extend(message);
            self.send_data(&ethernet);
        }
    }

    pub fn install(&mut self, key: Key) {
        let Some(target) = &mut self.target else {
            return;
        };
        if [State::Waiting, State::Connected].contains(&self.state) {
            target.has_pairwise |= key.kind == KeyKind::Pairwise;
            self.actions.push_back(Action::Install(key));
        }
    }

    /// The keys are there: data can go through.
    pub fn open(&mut self) {
        let Some(target) = &mut self.target else {
            return;
        };
        if self.state == State::Waiting && target.has_pairwise {
            target.deadline = None;
            self.state = State::Connected;
            self.events.push_back(Event::Connected);
        }
    }

    /// Sends an Ethernet frame. False if there is no network for it.
    pub fn send(&mut self, ethernet: &[u8]) -> bool {
        self.state == State::Connected && self.send_data(ethernet)
    }

    fn send_data(&mut self, ethernet: &[u8]) -> bool {
        let Some(target) = &self.target else {
            return false;
        };
        let priority = target.network.has_priorities().then_some(0);
        let Some(frame) = frame::from_ethernet(ethernet, target.network.mac, priority) else {
            return false;
        };
        let is_protected = target.has_pairwise;
        self.actions.push_back(Action::Send {
            frame,
            is_protected,
        });
        true
    }

    pub fn leave(&mut self) {
        const LEAVING: u16 = 3;
        self.finish(Some(LEAVING), Reason::Asked);
    }

    /// The card says that the network is no longer heard.
    pub fn lost(&mut self) {
        self.finish(None, Reason::Lost);
    }

    /// Whoever has the password says that the other one does not have it, or that something does not
    /// fit.
    pub fn give_up(&mut self, reason: Reason) {
        const LEAVING: u16 = 3;
        self.finish(Some(LEAVING), reason);
    }

    /// With a `farewell`, the network is told, for that reason.
    fn finish(&mut self, farewell: Option<u16>, reason: Reason) {
        let Some(target) = self.target.take() else {
            return;
        };
        if let Some(number) = farewell {
            let network = target.network.mac;
            let body = number.to_le_bytes();
            self.actions.push_back(Action::Send {
                frame: frame::management(kind::PUT_OUT, network, self.own, network, &body),
                is_protected: target.protects_orders(),
            });
        }
        self.state = State::Out;
        self.actions.push_back(Action::Leave);
        self.events.push_back(Event::Left(reason));
    }

    /// What has run out of time.
    pub fn tick(&mut self, now: u64) {
        let Some(target) = &mut self.target else {
            return;
        };
        if target.deadline.is_none_or(|deadline| now < deadline) {
            return;
        }
        if self.state == State::Waiting {
            return self.give_up(Reason::WithoutKeys);
        }
        if target.last.is_empty() || target.tries >= TRIES {
            return self.finish(None, Reason::Silent);
        }
        target.tries += 1;
        target.deadline = Some(now + ANSWER);
        let mut frame = target.last.clone();
        frame[1] |= flag::AGAIN;
        self.actions.push_back(Action::Send {
            frame,
            is_protected: false,
        });
    }

    /// Reads a frame that the card has received. The Ethernet ones that it brings go to `take`.
    pub fn receive(&mut self, data: &[u8], heard: Heard, now: u64, take: impl FnMut(&[u8])) {
        let Some(frame) = Frame::read(data) else {
            return;
        };
        if matches!(frame.kind, kind::BEACON | kind::ANSWER_PROBE) {
            self.found(&frame, heard, now);
            return;
        }
        let network = self.target.as_ref().map(|target| target.network.mac);
        // From here on, only the own network matters, and what is for this computer or for everyone.
        let is_for_us = frame.to == self.own || frame.to[0] & 1 != 0;
        if network != Some(frame.from) || !is_for_us {
            return;
        }
        match frame.kind {
            kind::PROVE => self.answered_proof(&frame, now),
            kind::ANSWER_IN => self.answered_in(&frame, now),
            kind::PUT_OUT | kind::LEAVE => self.put_out(&frame, heard),
            kind::ACTION => self.ordered(&frame, heard),
            kind::DATA | kind::PRIORITY_DATA => self.receive_data(data, &frame, heard, take),
            _ => {}
        }
    }

    fn found(&mut self, frame: &Frame, heard: Heard, now: u64) {
        const IS_NETWORK: u16 = 1;
        const IS_PRIVATE: u16 = 1 << 4;
        // The first eight bytes are its clock.
        let Some((&[a, b, c, d], elements)) = frame
            .body
            .get(8..)
            .and_then(|rest| rest.split_first_chunk())
        else {
            return;
        };
        let (interval, abilities) = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
        if abilities & IS_NETWORK == 0 {
            return;
        }
        let name = element::find(elements, piece::NAME).map_or(&[][..], |name| name.body);
        // Some fill the hidden name with zeros.
        let is_hidden = name.iter().all(|&byte| byte == 0);
        let name = if is_hidden { &[][..] } else { name };
        if name.len() > 32 {
            return;
        }
        // What is heard in 2.4 GHz may come from the channel next to it: the network says which one.
        let mut channel = heard.channel;
        if channel.band == Band::Two
            && let Some(own) = element::find(elements, piece::CHANNEL)
            && let &[number] = own.body
        {
            channel.number = number;
        }
        let mut network = Network {
            mac: frame.third,
            name: name.into(),
            channel,
            signal: heard.signal,
            kind: security::kind_for(elements, abilities & IS_PRIVATE != 0, self.skills),
            abilities,
            interval,
            elements: elements.into(),
            seen: now,
        };
        let has_room = self.networks.len() < MOST;
        let known = self.networks.iter_mut().find(|one| one.mac == network.mac);
        match known {
            Some(known) => {
                // Its beacons do not say the name that it has said when asked for it.
                if network.name.is_empty() {
                    network.name = core::mem::take(&mut known.name);
                }
                *known = network;
            }
            None if has_room => self.networks.push(network),
            None => {}
        }
    }

    fn answered_proof(&mut self, frame: &Frame, now: u64) {
        const SAE: u16 = 3;
        let Some((numbers, rest)) = frame.body.split_first_chunk::<6>() else {
            return;
        };
        let number = |at: usize| u16::from_le_bytes([numbers[at], numbers[at + 1]]);
        let (way, step, status) = (number(0), number(2), number(4));
        let Some(target) = self.target.as_mut() else {
            return;
        };
        let has_proof = matches!(
            target.way,
            Way::Protected {
                has_proof: true,
                ..
            }
        );
        if self.state != State::Proving || (way == SAE) != has_proof {
            return;
        }
        if has_proof {
            // A first message after having sent the second is one that the network has repeated.
            if target.step == 0 || step < target.step {
                return;
            }
            // Until whoever has the password answers.
            target.deadline = Some(now + KEYS);
            target.last.clear();
            self.events.push_back(Event::Proof {
                step,
                status,
                body: rest.into(),
            });
            return;
        }
        match (way, step, status) {
            (0, 2, 0) => self.ask_in(now),
            (0, 2, status) => self.finish(None, Reason::Refused(status)),
            _ => {}
        }
    }

    fn answered_in(&mut self, frame: &Frame, now: u64) {
        let Some((numbers, elements)) = frame.body.split_first_chunk::<6>() else {
            return;
        };
        let Some(target) = self.target.as_mut() else {
            return;
        };
        if self.state != State::Asking {
            return;
        }
        let number = |at: usize| u16::from_le_bytes([numbers[at], numbers[at + 1]]);
        let status = number(2);
        if status != 0 {
            return self.finish(None, Reason::Refused(status));
        }
        self.actions.push_back(Action::Enter {
            number: number(4) & 0x3FFF,
            elements: elements.into(),
            has_priorities: target.network.has_priorities(),
        });
        self.events.push_back(Event::Entered);
        if target.way == Way::Open {
            target.deadline = None;
            self.state = State::Connected;
            self.events.push_back(Event::Connected);
        } else {
            target.deadline = Some(now + KEYS);
            self.state = State::Waiting;
        }
    }

    /// Whether an order can be believed: in networks that protect them, anyone could send one that is
    /// not.
    fn is_believed(&self, heard: Heard) -> bool {
        let target = self.target.as_ref();
        heard.was_protected || !target.is_some_and(Target::protects_orders)
    }

    fn put_out(&mut self, frame: &Frame, heard: Heard) {
        if self.is_believed(heard) {
            let reason = frame
                .body
                .first_chunk()
                .map_or(0, |two| u16::from_le_bytes(*two));
            self.finish(None, Reason::PutOut(reason));
        }
    }

    fn ordered(&mut self, frame: &Frame, heard: Heard) {
        const BLOCKS: u8 = 3;
        const ARE_YOU_THERE: u8 = 8;
        const REFUSED: [u8; 2] = 37u16.to_le_bytes();
        let Some(target) = self.target.as_ref().filter(|_| self.is_believed(heard)) else {
            return;
        };
        let answer = match *frame.body {
            // Someone has asked to come in with the address of this computer: it is still here.
            [ARE_YOU_THERE, 0, a, b, ..] => Vec::from([ARE_YOU_THERE, 1, a, b]),
            // Several frames in a row with a single answer. They would have to be put in order.
            [BLOCKS, 0, token, a, b, c, d, ..] => {
                let mut answer = Vec::from([BLOCKS, 1, token]);
                answer.extend(REFUSED);
                answer.extend([a, b, c, d]);
                answer
            }
            _ => return,
        };
        let network = target.network.mac;
        self.actions.push_back(Action::Send {
            frame: frame::management(kind::ACTION, network, self.own, network, &answer),
            is_protected: target.protects_orders(),
        });
    }

    fn receive_data(
        &mut self,
        data: &[u8],
        frame: &Frame,
        heard: Heard,
        mut take: impl FnMut(&[u8]),
    ) {
        // The access point repeats for everyone what this computer sends to everyone.
        if frame.third == self.own || ![State::Waiting, State::Connected].contains(&self.state) {
            return;
        }
        let is_open = matches!(self.target.as_ref().map(|one| &one.way), Some(Way::Open));
        let is_connected = self.state == State::Connected;
        let events = &mut self.events;
        frame::to_ethernet(data, |ethernet| {
            if ethernet[12..14] == KEY_MESSAGE {
                events.push_back(Event::KeyMessage(ethernet[14..].into()));
            } else if is_connected && (is_open || heard.was_protected) {
                take(ethernet);
            }
        });
    }
}

/// The speeds of this computer: those of 802.11b, in 2.4 GHz, and those of 802.11a and g.
pub fn rates(band: Band) -> &'static [u8] {
    const ALL: [u8; 12] = [2, 4, 11, 22, 12, 18, 24, 36, 48, 72, 96, 108];
    match band {
        Band::Two => &ALL,
        Band::Five | Band::Six => &ALL[4..],
    }
}

/// Those that the network also has, with the mark of those that are needed to be in it.
fn common_rates(network: &Network) -> Vec<u8> {
    let all = element::read(&network.elements)
        .filter(|one| [piece::RATES, piece::MORE_RATES].contains(&one.kind));
    let own = rates(network.channel.band);
    all.flat_map(|one| one.body.iter().copied())
        .filter(|rate| own.contains(&(rate & 0x7F)))
        .collect()
}
