//! The side of the network, for the tests: a made-up access point uses it.

use crate::crypto::wrap;
use crate::handshake::{Contents, Message, Pairwise, Shared, flag, piece, write};
use crate::{Mac, Method};
use alloc::vec::Vec;

pub struct Network {
    pub method: Method,
    pub main: [u8; 32],
    pub own: Mac,
    pub guest: Mac,
    pub nonce: [u8; 32],
    /// Its security elements, as it announces them.
    pub announced: Vec<u8>,
    pub group: Shared,
    pub management: Option<Shared>,
    pub counter: u64,
    /// What the guest asked to come in with, once it has said it signed.
    pub asked: Option<Vec<u8>>,
    pub keys: Option<Pairwise>,
    pub is_done: bool,
}

impl Network {
    pub fn first(&mut self) -> Vec<u8> {
        self.counter += 1;
        let contents = Contents {
            flags: flag::PAIRWISE | flag::ANSWER_ME,
            counter: self.counter,
            nonce: self.nonce,
            ..Contents::default()
        };
        write(self.method, None, &contents)
    }

    fn shared(&self) -> Vec<u8> {
        let mut data = Vec::new();
        let signing = self.group.signing.unwrap_or_default();
        let signing = &signing[..if self.group.signing.is_some() { 16 } else { 0 }];
        data.extend([piece::VENDOR, 22 + signing.len() as u8]);
        data.extend(piece::GROUP_KEY);
        data.extend([self.group.number, 0]);
        data.extend(self.group.key);
        data.extend(signing);
        if let Some(key) = &self.management {
            data.extend([piece::VENDOR, 28]);
            data.extend(piece::MANAGEMENT_KEY);
            data.extend([key.number, 0]);
            data.extend(key.sequence);
            data.extend(key.key);
        }
        data
    }

    fn wrapped(&mut self, flags: u16, nonce: [u8; 32], mut data: Vec<u8>) -> Option<Vec<u8>> {
        let keys = self.keys?;
        if data.len() % 8 != 0 || data.len() < 16 {
            data.push(piece::VENDOR);
            data.resize(data.len().next_multiple_of(8).max(16), 0);
        }
        let data = wrap(&keys.encrypt, &data)?;
        self.counter += 1;
        let contents = Contents {
            flags: flags | flag::ANSWER_ME | flag::SIGNED | flag::SECURE | flag::ENCRYPTED,
            counter: self.counter,
            nonce,
            sequence: self.group.sequence,
            data: &data,
        };
        Some(write(self.method, Some(&keys.sign), &contents))
    }

    /// `None` until the second one has arrived.
    pub fn third(&mut self) -> Option<Vec<u8>> {
        let data = [&self.announced[..], &self.shared()].concat();
        self.wrapped(flag::PAIRWISE | flag::INSTALL, self.nonce, data)
    }

    /// With another shared key.
    pub fn change(&mut self, group: Shared) -> Option<Vec<u8>> {
        self.group = group;
        let data = self.shared();
        self.wrapped(0, [0; 32], data)
    }

    /// Whether the message was one of those that it expects. A wrong password is seen here.
    pub fn receive(&mut self, message: &[u8]) -> bool {
        let Some(message) = Message::read(message) else {
            return false;
        };
        let is_second = !message.data.is_empty();
        let keys = match self.keys {
            Some(keys) if !is_second => keys,
            _ => {
                let nonces = [&self.nonce, message.nonce];
                Pairwise::new(self.method, &self.main, [self.own, self.guest], nonces)
            }
        };
        if message.counter != self.counter || !message.is_signed_by(self.method, &keys.sign) {
            return false;
        }
        if is_second {
            self.asked = Some(message.data.into());
            self.keys = Some(keys);
        } else {
            self.is_done = true;
        }
        true
    }
}
