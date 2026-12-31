//! A made-up access point, for the tests. It is of a single guest, and does not encrypt: it says what
//! would go encrypted.

use crate::crypto::password_key;
use crate::handshake::Shared;
use crate::network::Network;
use crate::sae::{self, PasswordPoint, Sae};
use crate::{Mac, Method};
use alloc::vec::Vec;
use wifi::element::{self, kind as piece};
use wifi::frame::{self, Frame, flag, kind};

const OWNER: [u8; 3] = [0x00, 0x0F, 0xAC];
const KEY_MESSAGE: [u8; 2] = [0x88, 0x8E];

/// With what its frames for everyone are signed when they go with TKIP: first its own part, and then
/// that of the computers.
pub const OLD_SIGNING: [u8; 16] = [7, 7, 7, 7, 7, 7, 7, 7, 8, 8, 8, 8, 8, 8, 8, 8];

/// A frame, and whether it goes encrypted.
pub type Sent = (Vec<u8>, bool);

pub struct AccessPoint<R> {
    pub mac: Mac,
    pub name: Vec<u8>,
    pub number: u8,
    /// Open, without one.
    pub method: Option<Method>,
    pub is_direct: bool,
    /// What is for everyone goes with TKIP, so that the old devices understand it.
    pub has_old_group: bool,
    pub password: Vec<u8>,
    /// Asks for the first message of WPA3 again, with this.
    pub token: Vec<u8>,
    /// Says something else when it gives the keys, as if someone had changed what it announces.
    pub lies: bool,
    pub random: R,
    /// The Ethernet frames that have arrived.
    pub arrived: Vec<Vec<u8>>,
    pub keys: Option<Network>,
    proof: Option<Sae>,
    main: Option<[u8; 32]>,
}

impl<R: FnMut(&mut [u8; 32]) -> bool> AccessPoint<R> {
    pub fn new(mac: Mac, name: &[u8], method: Option<Method>, password: &[u8], random: R) -> Self {
        Self {
            mac,
            name: name.into(),
            number: 6,
            method,
            is_direct: false,
            has_old_group: false,
            password: password.into(),
            token: Vec::new(),
            lies: false,
            random,
            arrived: Vec::new(),
            keys: None,
            proof: None,
            main: None,
        }
    }

    fn security(&self) -> Vec<u8> {
        let mut elements = Vec::new();
        let Some(method) = self.method else {
            return elements;
        };
        let mut body = Vec::from([1, 0]);
        let ways: [&[u8]; 2] = match self.has_old_group {
            true => [&[2], &[4, 2]],
            false => [&[4], &[4]],
        };
        for (at, numbers) in [ways[0], ways[1], &[method as u8]].into_iter().enumerate() {
            if at > 0 {
                body.extend([numbers.len() as u8, 0]);
            }
            for number in numbers {
                body.extend(OWNER);
                body.push(*number);
            }
        }
        if method == Method::Sae {
            // It protects the orders, and does not let in whoever does not.
            body.extend([0xC0, 0, 0, 0]);
            body.extend(OWNER);
            body.push(6);
        } else {
            body.extend([0, 0]);
        }
        element::write(&mut elements, piece::SECURITY, &body);
        if self.is_direct {
            element::write(&mut elements, piece::MORE_SECURITY, &[0x20]);
        }
        elements
    }

    fn elements(&self) -> Vec<u8> {
        let mut elements = Vec::new();
        element::write(&mut elements, piece::NAME, &self.name);
        element::write_rates(
            &mut elements,
            &[0x82, 0x84, 0x8B, 0x96, 12, 18, 24, 36, 48, 72],
        );
        element::write(&mut elements, piece::CHANNEL, &[self.number]);
        elements.extend(self.security());
        elements
    }

    pub fn beacon(&self) -> Vec<u8> {
        let abilities = if self.method.is_some() { 0x11 } else { 0x01 };
        let mut body = Vec::from([0; 8]);
        body.extend([100, 0, abilities, 4]);
        body.extend(self.elements());
        frame::management(kind::BEACON, wifi::EVERYONE, self.mac, self.mac, &body)
    }

    fn answer(&self, kind: u8, guest: Mac, numbers: [u16; 3], more: &[u8]) -> Sent {
        let mut body: Vec<u8> = numbers.into_iter().flat_map(u16::to_le_bytes).collect();
        body.extend(more);
        let frame = frame::management(kind, guest, self.mac, self.mac, &body);
        (frame, false)
    }

    /// Sends the guest an Ethernet frame.
    pub fn send(&self, ethernet: &[u8]) -> Sent {
        let mut frame = Vec::from([kind::DATA, flag::FROM, 0, 0]);
        frame.extend(&ethernet[..6]);
        frame.extend(self.mac);
        frame.extend(&ethernet[6..12]);
        frame.extend([0, 0, 0xAA, 0xAA, 3, 0, 0, 0]);
        frame.extend(&ethernet[12..]);
        (frame, self.keys.as_ref().is_some_and(|keys| keys.is_done))
    }

    fn send_keys(&self, guest: Mac, message: &[u8]) -> Sent {
        self.send(&[&guest[..], &self.mac, &KEY_MESSAGE, message].concat())
    }

    /// Changes the key that everyone shares, for another one of the same kind.
    pub fn change(&mut self, group: Shared) -> Option<Sent> {
        let signing = self.has_old_group.then_some(OLD_SIGNING);
        let group = Shared { signing, ..group };
        let keys = self.keys.as_mut()?;
        let (guest, message) = (keys.guest, keys.change(group)?);
        Some(self.send_keys(guest, &message))
    }

    pub fn put_out(&self, guest: Mac, reason: u16, is_protected: bool) -> Sent {
        let body = reason.to_le_bytes();
        let frame = frame::management(kind::PUT_OUT, guest, self.mac, self.mac, &body);
        (frame, is_protected)
    }

    pub fn receive(&mut self, data: &[u8]) -> Vec<Sent> {
        let Some(frame) = Frame::read(data).filter(|frame| frame.to == self.mac) else {
            return Vec::new();
        };
        let guest = frame.from;
        match frame.kind {
            kind::PROVE => self.prove(guest, frame.body),
            kind::ASK_IN => self.let_in(guest, frame.body),
            kind::DATA | kind::PRIORITY_DATA => self.data(guest, &frame),
            _ => Vec::new(),
        }
    }

    fn prove(&mut self, guest: Mac, body: &[u8]) -> Vec<Sent> {
        const SAE: u16 = 3;
        const TOKEN: u16 = 76;
        const DIRECT: u16 = 126;
        let number = |at: usize| u16::from_le_bytes([body[at], body[at + 1]]);
        let (way, step, status) = (number(0), number(2), number(4));
        let rest = &body[6..];
        let answer = |numbers, more: &[u8]| self.answer(kind::PROVE, guest, numbers, more);
        if (way == SAE) != (self.method == Some(Method::Sae)) {
            const NOT_THAT_WAY: u16 = 13;
            return [answer([way, step + 1, NOT_THAT_WAY], &[])].into();
        }
        if way != SAE {
            let answer = answer([0, 2, 0], &[]);
            self.main = Some(password_key(&self.password, &self.name));
            return [answer].into();
        }
        if step == 1 {
            if status != if self.is_direct { DIRECT } else { 0 } {
                return [answer([SAE, 1, 1], &[])].into();
            }
            let has_token = rest
                .windows(self.token.len().max(1))
                .any(|one| one == self.token);
            if !self.token.is_empty() && !has_token {
                let mut more = Vec::from(&rest[..2]);
                if self.is_direct {
                    more.extend([255, self.token.len() as u8 + 1, 93]);
                }
                more.extend(&self.token);
                return [answer([SAE, 1, TOKEN], &more)].into();
            }
            // Without its token, that in one of the ways goes in the middle.
            let mut commit = Vec::from(rest);
            if !self.token.is_empty() && !self.is_direct {
                commit.drain(2..2 + self.token.len());
            }
            let way = match self.is_direct {
                true => sae::Way::Direct,
                false => sae::Way::Loop,
            };
            let point = PasswordPoint::new(&self.password, b"", &self.name);
            let macs = [self.mac, guest];
            let proof = Sae::new(way, &self.password, &point, macs, &mut self.random);
            let Some(mut proof) = proof else {
                return Vec::new();
            };
            if proof.receive_commit(&commit).is_err() {
                return Vec::new();
            }
            let commit = proof.commit(&[]);
            self.proof = Some(proof);
            return [self.answer(kind::PROVE, guest, [SAE, 1, status], &commit)].into();
        }
        let Some(proof) = &mut self.proof else {
            return Vec::new();
        };
        let Ok(keys) = proof.receive_confirm(rest) else {
            const WRONG: u16 = 15;
            return [self.answer(kind::PROVE, guest, [SAE, 2, WRONG], &[])].into();
        };
        self.main = Some(keys.main);
        let confirm = proof.confirm().unwrap_or_default();
        [self.answer(kind::PROVE, guest, [SAE, 2, 0], &confirm)].into()
    }

    fn let_in(&mut self, guest: Mac, body: &[u8]) -> Vec<Sent> {
        const NOT_THAT: u16 = 40;
        let asked = element::find(&body[4..], piece::SECURITY);
        let name = element::find(&body[4..], piece::NAME);
        let is_right = asked.is_some() == self.method.is_some()
            && name.is_some_and(|name| name.body == self.name);
        if !is_right {
            return [self.answer(kind::ANSWER_IN, guest, [0x11, NOT_THAT, 0], &[])].into();
        }
        let numbers = [0x11, 0, 0xC001];
        let mut sent = Vec::from([self.answer(kind::ANSWER_IN, guest, numbers, &self.elements())]);
        let (Some(method), Some(main)) = (self.method, self.main) else {
            return sent;
        };
        let mut nonce = [0; 32];
        (self.random)(&mut nonce);
        let shared = |number, fill| Shared {
            number,
            key: [fill; 16],
            signing: None,
            sequence: [fill, 0, 0, 0, 0, 0],
        };
        let mut announced = self.security();
        if self.lies {
            announced[2] ^= 2;
        }
        let mut group = shared(1, 0x11);
        group.signing = self.has_old_group.then_some(OLD_SIGNING);
        let mut keys = Network {
            method,
            main,
            own: self.mac,
            guest,
            nonce,
            announced,
            group,
            management: (method == Method::Sae).then(|| shared(4, 0x44)),
            counter: 0,
            asked: None,
            keys: None,
            is_done: false,
        };
        let first = keys.first();
        self.keys = Some(keys);
        sent.push(self.send_keys(guest, &first));
        sent
    }

    fn data(&mut self, guest: Mac, frame: &Frame) -> Vec<Sent> {
        let Some(rest) = frame.body.strip_prefix(&[0xAA, 0xAA, 3, 0, 0, 0]) else {
            return Vec::new();
        };
        let Some(message) = rest.strip_prefix(&KEY_MESSAGE) else {
            self.arrived.push([&frame.third, &guest, rest].concat());
            return Vec::new();
        };
        let Some(keys) = &mut self.keys else {
            return Vec::new();
        };
        if !keys.receive(message) || keys.is_done {
            return Vec::new();
        }
        let third = keys.third().unwrap_or_default();
        [self.send_keys(guest, &third)].into()
    }
}
