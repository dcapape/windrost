//! The four messages after which both sides have the keys of a connection, and the two with which the
//! network changes the one that everyone shares (12.7.6 and 12.7.7).

use crate::crypto::{cmac, expand_sha1, expand_sha256, same, sha1, unwrap};
use crate::{Mac, Method};
use alloc::vec::Vec;
use wifi::security::has_old_group;

/// The bits that say which message one is.
pub mod flag {
    pub const PAIRWISE: u16 = 1 << 3;
    pub const INSTALL: u16 = 1 << 6;
    pub const ANSWER_ME: u16 = 1 << 7;
    pub const SIGNED: u16 = 1 << 8;
    pub const SECURE: u16 = 1 << 9;
    pub const ENCRYPTED: u16 = 1 << 12;
    /// Those that say how it is signed.
    pub const VERSION: u16 = 0b111;
    /// Those that are looked at to tell them apart.
    pub const ALL: u16 = PAIRWISE | INSTALL | ANSWER_ME | SIGNED | SECURE | ENCRYPTED;
}

/// The elements and the small pieces that go inside.
pub mod piece {
    pub const VENDOR: u8 = 221;
    pub const SECURITY: u8 = 48;
    pub const MORE_SECURITY: u8 = 244;
    pub const GROUP_KEY: [u8; 4] = [0x00, 0x0F, 0xAC, 1];
    pub const MANAGEMENT_KEY: [u8; 4] = [0x00, 0x0F, 0xAC, 9];
}

const SIGNATURE: core::ops::Range<usize> = 81..97;
const START: usize = 99;

/// The three keys that come from the main one: to sign, to encrypt keys and for the data.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pairwise {
    pub sign: [u8; 16],
    pub encrypt: [u8; 16],
    pub data: [u8; 16],
}

impl Pairwise {
    /// The order of the addresses and of the numbers makes no difference.
    pub fn new(method: Method, main: &[u8; 32], macs: [Mac; 2], nonces: [&[u8; 32]; 2]) -> Self {
        let mut data = [0; 76];
        let [one, other] = macs;
        data[..6].copy_from_slice(&one.min(other));
        data[6..12].copy_from_slice(&one.max(other));
        let [one, other] = nonces;
        data[12..44].copy_from_slice(one.min(other));
        data[44..].copy_from_slice(one.max(other));
        let mut all = [0; 48];
        let expand = match method {
            Method::Password => expand_sha1,
            Method::PasswordSha256 | Method::Sae => expand_sha256,
        };
        expand(main, "Pairwise key expansion", &data, &mut all);
        let part = |at: usize| all[at..at + 16].try_into().expect("it fits");
        Self {
            sign: part(0),
            encrypt: part(16),
            data: part(32),
        }
    }
}

/// How the messages are signed with each method, as the message itself says.
pub fn version(method: Method) -> u16 {
    match method {
        Method::Password => 2,
        Method::PasswordSha256 => 3,
        Method::Sae => 0,
    }
}

fn signature(method: Method, key: &[u8; 16], message: &[u8]) -> [u8; 16] {
    match method {
        Method::Password => sha1(key, &[message])[..16].try_into().expect("it fits"),
        Method::PasswordSha256 | Method::Sae => cmac(key, message),
    }
}

/// A message, from its header on.
pub struct Message<'a> {
    pub flags: u16,
    pub counter: u64,
    pub nonce: &'a [u8; 32],
    /// From which number on the key that everyone shares is used.
    pub sequence: [u8; 6],
    pub data: &'a [u8],
    whole: &'a [u8],
}

impl<'a> Message<'a> {
    pub fn read(message: &'a [u8]) -> Option<Self> {
        const KEY: u8 = 3;
        const KIND: u8 = 2;
        let &[_, KEY, high, low, KIND, ..] = message else {
            return None;
        };
        let size = 4 + usize::from(u16::from_be_bytes([high, low]));
        // Some cards add what the frame needed to be long enough.
        let whole = message.get(..size)?;
        let length = whole.get(START - 2..START)?;
        let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
        Some(Self {
            flags: u16::from_be_bytes([whole[5], whole[6]]),
            counter: u64::from_be_bytes(whole[9..17].try_into().ok()?),
            nonce: whole[17..49].try_into().ok()?,
            sequence: whole[65..71].try_into().ok()?,
            data: whole[START..].get(..length)?,
            whole,
        })
    }

    pub fn is_signed_by(&self, method: Method, key: &[u8; 16]) -> bool {
        let mut blank = self.whole.to_vec();
        let written: [u8; 16] = self.whole[SIGNATURE].try_into().expect("it fits");
        blank[SIGNATURE].fill(0);
        same(&signature(method, key, &blank), &written)
    }
}

/// What one of these messages carries.
#[derive(Default)]
pub struct Contents<'a> {
    pub flags: u16,
    pub counter: u64,
    pub nonce: [u8; 32],
    pub sequence: [u8; 6],
    pub data: &'a [u8],
}

pub fn write(method: Method, key: Option<&[u8; 16]>, contents: &Contents) -> Vec<u8> {
    let Contents { flags, data, .. } = contents;
    let mut message = Vec::from([0; START]);
    message[..2].copy_from_slice(&[2, 3]);
    message[2..4].copy_from_slice(&((START - 4 + data.len()) as u16).to_be_bytes());
    message[4] = 2;
    message[5..7].copy_from_slice(&(flags | version(method)).to_be_bytes());
    let is_from_network = flags & (flag::PAIRWISE | flag::ANSWER_ME);
    if is_from_network == flag::PAIRWISE | flag::ANSWER_ME {
        message[7..9].copy_from_slice(&16u16.to_be_bytes());
    }
    message[9..17].copy_from_slice(&contents.counter.to_be_bytes());
    message[17..49].copy_from_slice(&contents.nonce);
    message[65..71].copy_from_slice(&contents.sequence);
    message[START - 2..].copy_from_slice(&(data.len() as u16).to_be_bytes());
    message.extend(*data);
    if let Some(key) = key {
        let signature = signature(method, key, &message);
        message[SIGNATURE].copy_from_slice(&signature);
    }
    message
}

/// A key that everyone in the network shares.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shared {
    pub number: u8,
    pub key: [u8; 16],
    /// Only in one of TKIP: with what each frame is signed.
    pub signing: Option<[u8; 16]>,
    /// What has already been used of it.
    pub sequence: [u8; 6],
}

/// What has to be given to the card, after sending the answer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Install {
    /// The one of the data between this computer and the network.
    Pairwise([u8; 16]),
    Group(Shared),
    /// The one that protects the orders that are for everyone.
    Management(Shared),
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub answer: Option<Vec<u8>>,
    pub install: Vec<Install>,
    /// The connection can be used from now on.
    pub is_ready: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Failure {
    /// What the network says now is not what it announced: someone may be in the middle.
    Changed,
    /// It uses a key of a kind that is not known.
    Kind,
}

/// What both sides have agreed on before these messages.
pub struct Agreed {
    pub method: Method,
    pub main: [u8; 32],
    pub own: Mac,
    pub network: Mac,
    /// The security element that this computer has asked to come in with.
    pub asked: Vec<u8>,
    /// Those that the network announces: the security one and, if it has it, the one with more of it.
    pub announced: Vec<u8>,
    pub announced_more: Option<Vec<u8>>,
}

/// The side of whoever comes in.
pub struct Handshake {
    agreed: Agreed,
    nonce: [u8; 32],
    /// The number of the network, and the keys that come from it. Anyone can send a first message, so
    /// those of the last one are apart until the network signs with them.
    next: Option<([u8; 32], Pairwise)>,
    current: Option<([u8; 32], Pairwise)>,
    /// The ones that the card has. They are not given to it again, even if the network repeats the
    /// message: it would start to count from zero, and what is sent could be read.
    installed: Vec<Install>,
    counter: Option<u64>,
}

impl Handshake {
    /// The `nonce` is a number that nobody can guess, and different each time.
    pub fn new(agreed: Agreed, nonce: [u8; 32]) -> Self {
        Self {
            agreed,
            nonce,
            next: None,
            current: None,
            installed: Vec::new(),
            counter: None,
        }
    }

    /// Reads a message of the network. What does not fit is ignored, because anyone can send it.
    pub fn receive(&mut self, message: &[u8]) -> Result<Outcome, Failure> {
        const FIRST: u16 = flag::PAIRWISE | flag::ANSWER_ME;
        const THIRD: u16 = flag::ALL;
        const GROUP: u16 = flag::ANSWER_ME | flag::SIGNED | flag::SECURE | flag::ENCRYPTED;
        let method = self.agreed.method;
        let Some(message) = Message::read(message) else {
            return Ok(Outcome::default());
        };
        let is_old = self.counter.is_some_and(|last| message.counter <= last);
        if is_old || message.flags & flag::VERSION != version(method) {
            return Ok(Outcome::default());
        }
        match message.flags & flag::ALL {
            // It is not signed yet: what it says is not kept until the third one.
            FIRST => Ok(self.first(&message)),
            THIRD => self.third(&message),
            GROUP => self.group(&message),
            _ => Ok(Outcome::default()),
        }
    }

    fn first(&mut self, message: &Message) -> Outcome {
        let Agreed {
            method,
            main,
            own,
            network,
            ..
        } = &self.agreed;
        let macs = [*own, *network];
        let keys = Pairwise::new(*method, main, macs, [&self.nonce, message.nonce]);
        let answer = Contents {
            flags: flag::PAIRWISE | flag::SIGNED,
            counter: message.counter,
            nonce: self.nonce,
            data: &self.agreed.asked,
            ..Contents::default()
        };
        let answer = write(*method, Some(&keys.sign), &answer);
        self.next = Some((*message.nonce, keys));
        Outcome {
            answer: Some(answer),
            ..Outcome::default()
        }
    }

    fn third(&mut self, message: &Message) -> Result<Outcome, Failure> {
        let method = self.agreed.method;
        let mut both = [self.next, self.current].into_iter().flatten();
        let Some((nonce, keys)) = both.find(|(nonce, keys)| {
            nonce == message.nonce && message.is_signed_by(method, &keys.sign)
        }) else {
            return Ok(Outcome::default());
        };
        let Some(data) = unwrap(&keys.encrypt, message.data) else {
            return Ok(Outcome::default());
        };
        let find = |wanted: u8| elements(&data).find(|(kind, _)| *kind == wanted);
        let announced = Some(&self.agreed.announced[..]);
        let more = self.agreed.announced_more.as_deref();
        if find(piece::SECURITY).map(|(_, whole)| whole) != announced
            || find(piece::MORE_SECURITY).map(|(_, whole)| whole) != more
        {
            return Err(Failure::Changed);
        }
        let mut install = Vec::from([Install::Pairwise(keys.data)]);
        install.extend(self.shared(&data, message.sequence)?);
        if install.len() == 1 {
            return Err(Failure::Kind);
        }
        self.current = Some((nonce, keys));
        Ok(self.finish(message, keys, flag::PAIRWISE, install))
    }

    fn group(&mut self, message: &Message) -> Result<Outcome, Failure> {
        let method = self.agreed.method;
        let own = self.current.map(|(_, keys)| keys);
        let Some(keys) = own.filter(|keys| message.is_signed_by(method, &keys.sign)) else {
            return Ok(Outcome::default());
        };
        let Some(data) = unwrap(&keys.encrypt, message.data) else {
            return Ok(Outcome::default());
        };
        let install = self.shared(&data, message.sequence)?;
        Ok(self.finish(message, keys, 0, install))
    }

    fn shared(&self, data: &[u8], sequence: [u8; 6]) -> Result<Vec<Install>, Failure> {
        shared(data, sequence, has_old_group(&self.agreed.announced))
    }

    fn finish(
        &mut self,
        message: &Message,
        keys: Pairwise,
        kind: u16,
        mut install: Vec<Install>,
    ) -> Outcome {
        self.counter = Some(message.counter);
        let answer = Contents {
            flags: kind | flag::SIGNED | flag::SECURE,
            counter: message.counter,
            ..Contents::default()
        };
        let is_known = |one: &Install| self.installed.iter().any(|other| one.is_same_key(other));
        install.retain(|one| !is_known(one));
        for one in &install {
            self.installed.retain(|other| !one.replaces(other));
            self.installed.push(one.clone());
        }
        Outcome {
            answer: Some(write(self.agreed.method, Some(&keys.sign), &answer)),
            install,
            is_ready: kind == flag::PAIRWISE,
        }
    }
}

impl Install {
    /// What it was counting does not matter.
    fn is_same_key(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Pairwise(one), Self::Pairwise(other)) => one == other,
            (Self::Group(one), Self::Group(other))
            | (Self::Management(one), Self::Management(other)) => {
                (one.number, one.key, one.signing) == (other.number, other.key, other.signing)
            }
            _ => false,
        }
    }

    fn replaces(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Pairwise(_), Self::Pairwise(_)) => true,
            (Self::Group(one), Self::Group(other))
            | (Self::Management(one), Self::Management(other)) => one.number == other.number,
            _ => false,
        }
    }
}

/// The elements of some data, each with its kind and whole.
pub fn elements(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    core::iter::from_fn(move || {
        let &[kind, size, ..] = data else {
            return None;
        };
        let (whole, rest) = data.split_at_checked(2 + usize::from(size))?;
        data = rest;
        Some((kind, whole))
    })
}

/// The shared keys that a message brings. That of everyone has to be of the kind that the network has
/// announced: the one of TKIP is longer.
fn shared(data: &[u8], sequence: [u8; 6], has_old_group: bool) -> Result<Vec<Install>, Failure> {
    let mut all = Vec::new();
    for (kind, whole) in elements(data) {
        let Some((name, body)) = whole[2..].split_first_chunk::<4>() else {
            continue;
        };
        if kind != piece::VENDOR {
            continue;
        }
        match *name {
            piece::GROUP_KEY => {
                let (head, key) = body.split_first_chunk::<2>().ok_or(Failure::Kind)?;
                let (key, signing) = key.split_first_chunk::<16>().ok_or(Failure::Kind)?;
                let signing = match has_old_group {
                    true => Some(signing.try_into().map_err(|_| Failure::Kind)?),
                    false if signing.is_empty() => None,
                    false => return Err(Failure::Kind),
                };
                all.push(Install::Group(Shared {
                    number: head[0] & 3,
                    key: *key,
                    signing,
                    sequence,
                }));
            }
            piece::MANAGEMENT_KEY => {
                let (head, key) = body.split_first_chunk::<8>().ok_or(Failure::Kind)?;
                all.push(Install::Management(Shared {
                    number: head[0],
                    key: key.try_into().map_err(|_| Failure::Kind)?,
                    signing: None,
                    sequence: head[2..].try_into().expect("it fits"),
                }));
            }
            _ => {}
        }
    }
    Ok(all)
}
