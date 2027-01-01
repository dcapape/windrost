//! Whoever has the password while this computer comes into a network, and stays in it: it takes what
//! `wifi` says that has happened, and answers what has to be done.

use crate::crypto::password_key;
use crate::handshake::{self, Agreed, Handshake, Install};
use crate::sae::{self, PasswordPoint, Sae};
use crate::{Mac, Method};
use alloc::vec::Vec;
use wifi::security::{self, Kind, Skills};
use wifi::station::{Event, Key, KeyKind, Network, Reason, Way};

/// The answers to the first message of WPA3 (9.4.1.9).
mod status {
    pub const FINE: u16 = 0;
    /// The network is busy: it has to be told again with what it says.
    pub const TOKEN: u16 = 76;
    /// It goes well, and in the direct way.
    pub const DIRECT: u16 = 126;
}

/// What `wifi` has to do, in this order.
#[derive(Clone, PartialEq, Debug)]
pub enum Order {
    Prove {
        step: u16,
        status: u16,
        body: Vec<u8>,
    },
    Proved,
    SendKeyMessage(Vec<u8>),
    Install(Key),
    Open,
    GiveUp(Reason),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Failure {
    /// It does not have the size that they have to have.
    Password,
    /// The network is not one with a password, or its way is not known.
    Kind,
    /// There are no random numbers.
    Random,
}

pub struct Guest<R> {
    method: Method,
    network: Network,
    own: Mac,
    asked: Vec<u8>,
    random: R,
    proof: Option<Sae>,
    has_confirmed: bool,
    tokens: u8,
    /// The main key. In WPA3 it does not exist until the end of the first part.
    main: Option<[u8; 32]>,
    handshake: Option<Handshake>,
}

/// The main key of WPA2: from the password, or the password itself if it is already one.
fn main_key(password: &[u8], name: &[u8]) -> Option<[u8; 32]> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    match password.len() {
        8..=63 => Some(password_key(password, name)),
        64 => {
            let mut key = [0; 32];
            for (byte, pair) in key.iter_mut().zip(password.as_chunks::<2>().0) {
                *byte = (digit(pair[0])? << 4 | digit(pair[1])?) as u8;
            }
            Some(key)
        }
        _ => None,
    }
}

impl<R: FnMut(&mut [u8; 32]) -> bool> Guest<R> {
    /// For that network, with `random` giving bytes that nobody can guess. What it returns is how
    /// `wifi` has to come in, and what has to be done right after asking it to.
    pub fn new(
        password: &[u8],
        network: Network,
        own: Mac,
        random: R,
    ) -> Result<(Self, Way, Vec<Order>), Failure> {
        Self::with_skills(password, network, own, Skills::ALL, random)
    }

    /// The same, with a card that may not be able to do everything.
    pub fn with_skills(
        password: &[u8],
        network: Network,
        own: Mac,
        skills: Skills,
        mut random: R,
    ) -> Result<(Self, Way, Vec<Order>), Failure> {
        let Kind::Password(method) = network.kind else {
            return Err(Failure::Kind);
        };
        let has_proof = method == Method::Sae;
        let (mut main, mut proof) = (None, None);
        let mut orders = Vec::new();
        if has_proof {
            if password.is_empty() {
                return Err(Failure::Password);
            }
            let (way, status) = match security::is_direct(&network.elements) {
                true => (sae::Way::Direct, status::DIRECT),
                false => (sae::Way::Loop, status::FINE),
            };
            let point = PasswordPoint::new(password, b"", &network.name);
            let macs = [own, network.mac];
            let new = Sae::new(way, password, &point, macs, &mut random);
            let new = new.ok_or(Failure::Random)?;
            let body = new.commit(&[]);
            orders.push(Order::Prove {
                step: 1,
                status,
                body,
            });
            proof = Some(new);
        } else {
            main = Some(main_key(password, &network.name).ok_or(Failure::Password)?);
        }
        let asked = security::ask(method, &network.elements, skills);
        let way = Way::Protected {
            asked: asked.clone(),
            has_proof,
        };
        let guest = Self {
            method,
            network,
            own,
            asked,
            random,
            proof,
            has_confirmed: false,
            tokens: 0,
            main,
            handshake: None,
        };
        Ok((guest, way, orders))
    }

    pub fn receive(&mut self, event: &Event) -> Vec<Order> {
        let result = match event {
            Event::Proof { step, status, body } => self.proof(*step, *status, body),
            Event::Entered => self.entered(),
            Event::KeyMessage(message) => self.key_message(message),
            Event::Scanned | Event::Connected | Event::Left(_) => Ok(Vec::new()),
        };
        result.unwrap_or_else(|reason| [Order::GiveUp(reason)].into())
    }

    fn proof(&mut self, step: u16, status: u16, body: &[u8]) -> Result<Vec<Order>, Reason> {
        const MOST_TOKENS: u8 = 3;
        let Some(proof) = &mut self.proof else {
            return Ok(Vec::new());
        };
        let expected = match proof.way {
            sae::Way::Direct => status::DIRECT,
            sae::Way::Loop => status::FINE,
        };
        match (step, status) {
            (1, _) if self.has_confirmed => Ok(Vec::new()),
            (1, status::TOKEN) if self.tokens < MOST_TOKENS => {
                self.tokens += 1;
                // After the number of the curve.
                let token = body.get(2..).unwrap_or_default();
                let token = match (proof.way, token) {
                    (sae::Way::Direct, [255, size, 93, rest @ ..]) => {
                        let size = usize::from(*size).saturating_sub(1);
                        rest.get(..size).unwrap_or_default()
                    }
                    _ => token,
                };
                let order = Order::Prove {
                    step: 1,
                    status: expected,
                    body: proof.commit(token),
                };
                Ok([order].into())
            }
            (1, status) if status == expected => {
                let refused = |_| Reason::Refused(status);
                proof.receive_commit(body).map_err(refused)?;
                let body = proof.confirm().ok_or(Reason::Refused(status))?;
                self.has_confirmed = true;
                let order = Order::Prove {
                    step: 2,
                    status: status::FINE,
                    body,
                };
                Ok([order].into())
            }
            (2, status::FINE) if self.has_confirmed => {
                let keys = proof.receive_confirm(body);
                self.main = Some(keys.map_err(|_| Reason::WrongPassword)?.main);
                Ok([Order::Proved].into())
            }
            (2, status::FINE) => Ok(Vec::new()),
            // It says no to the proof itself.
            (2, _) => Err(Reason::WrongPassword),
            _ => Err(Reason::Refused(status)),
        }
    }

    fn entered(&mut self) -> Result<Vec<Order>, Reason> {
        let mut nonce = [0; 32];
        let (Some(main), true) = (self.main, (self.random)(&mut nonce)) else {
            return Err(Reason::WithoutKeys);
        };
        let agreed = Agreed {
            method: self.method,
            main,
            own: self.own,
            network: self.network.mac,
            asked: self.asked.clone(),
            announced: self.network.security().unwrap_or_default().into(),
            announced_more: self.network.more_security().map(Into::into),
        };
        self.handshake = Some(Handshake::new(agreed, nonce));
        Ok(Vec::new())
    }

    fn key_message(&mut self, message: &[u8]) -> Result<Vec<Order>, Reason> {
        let Some(handshake) = &mut self.handshake else {
            return Ok(Vec::new());
        };
        let outcome = handshake
            .receive(message)
            .map_err(|failure| match failure {
                handshake::Failure::Changed => Reason::Changed,
                handshake::Failure::Kind => Reason::WithoutKeys,
            })?;
        let mut orders = Vec::new();
        // The answer goes with the keys from before.
        orders.extend(outcome.answer.map(Order::SendKeyMessage));
        orders.extend(outcome.install.into_iter().map(key).map(Order::Install));
        if outcome.is_ready {
            orders.push(Order::Open);
        }
        Ok(orders)
    }
}

fn key(install: Install) -> Key {
    let (kind, shared) = match install {
        Install::Pairwise(key) => {
            return Key {
                kind: KeyKind::Pairwise,
                number: 0,
                key,
                signing: None,
                sequence: [0; 6],
            };
        }
        Install::Group(shared) => (KeyKind::Group, shared),
        Install::Management(shared) => (KeyKind::Management, shared),
    };
    Key {
        kind,
        number: shared.number,
        key: shared.key,
        signing: shared.signing,
        sequence: shared.sequence,
    }
}
