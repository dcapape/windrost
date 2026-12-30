//! Pairing with a low energy device (SMP), which the radio leaves to whoever uses it. We are always the
//! one that starts.

pub use crate::crypto::Side;
use crate::crypto::{self, Half};
use crate::wire::{Reader, Write};
use alloc::vec::Vec;

const REQUEST: u8 = 0x01;
const RESPONSE: u8 = 0x02;
const COMMITMENT: u8 = 0x03;
const RANDOM: u8 = 0x04;
const FAILED: u8 = 0x05;
const KEY: u8 = 0x06;
const KEY_NAME: u8 = 0x07;
const IDENTITY_KEY: u8 = 0x08;
const IDENTITY: u8 = 0x09;
/// The device asks for the connection to be secured.
pub const PLEASE: u8 = 0x0B;
const PUBLIC_KEY: u8 = 0x0C;
const CHECK: u8 = 0x0D;

const BONDING: u8 = 1;
const PROTECTED: u8 = 1 << 2;
const SECURE: u8 = 1 << 3;
/// The device gives its key and who it is.
const GIVES_KEY: u8 = 1;
const GIVES_IDENTITY: u8 = 2;

pub mod reason {
    pub const PASSKEY: u8 = 0x01;
    pub const COMMITMENT: u8 = 0x04;
    pub const NOT_SUPPORTED: u8 = 0x05;
    pub const KEY_SIZE: u8 = 0x06;
    pub const NOT_COMMAND: u8 = 0x07;
    pub const UNSPECIFIED: u8 = 0x08;
    pub const CHECK: u8 = 0x0B;
    pub const NOT_SAME: u8 = 0x0C;
}

/// A public key as it travels: both halves, from the lowest byte.
pub type PublicKey = [u8; 64];

/// What has to be asked of the user.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    /// The same number is seen in both.
    Compare(u32),
    /// The one that the device shows is typed here.
    Type,
    /// This one is typed in the device. It is not answered.
    Show(u32),
}

/// What has to be done now.
#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    Send(Vec<u8>),
    /// Ask the radio for its public key.
    MakeKey,
    /// And for what both know with that one of the device.
    ShareKey(PublicKey),
    Ask(Ask),
    /// Encrypt the connection with that key.
    Encrypt(u128),
    Done(Keys),
    Failed(u8),
}

/// What is kept to connect again.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Keys {
    pub key: u128,
    /// By which the device knows it.
    pub name: (u16, u64),
    /// The one that gives away its addresses that change.
    pub identity: Option<u128>,
    /// Its true address, if it has said it.
    pub address: Option<Side>,
    /// Someone has made sure that there is nobody in between.
    pub is_protected: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Method {
    /// Without asking anything.
    Alone,
    Compare,
    Show,
    Type,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// What is waited for.
    Response,
    PublicKey,
    Passkey,
    Commitment,
    Random,
    /// The user or the radio.
    Approval,
    Check,
    Encryption,
    Keys,
    Over,
}

pub struct Pairing {
    sides: (Side, Side),
    request: [u8; 7],
    response: [u8; 7],
    method: Method,
    is_secure: bool,
    state: State,
    random: fn() -> Option<u64>,
    /// The passkey, or zero.
    secret: u32,
    ours: u128,
    theirs: u128,
    commitment: u128,
    /// With a passkey, which of its bits.
    round: u8,
    our_key: Option<PublicKey>,
    their_key: Option<PublicKey>,
    shared: Option<Half>,
    is_approved: bool,
    keys: Keys,
}

/// The horizontal half, from the highest byte.
fn half(key: &PublicKey) -> Half {
    core::array::from_fn(|at| key[31 - at])
}

fn message(code: u8, value: u128) -> Vec<u8> {
    Vec::from([code]).put(value.to_le_bytes())
}

impl Pairing {
    /// `can_secure`: the radio knows how to make public keys.
    pub fn start(
        sides: (Side, Side),
        can_secure: bool,
        random: fn() -> Option<u64>,
    ) -> (Self, Step) {
        const KEYBOARD_AND_SCREEN: u8 = 4;
        const LONGEST_KEY: u8 = 16;
        let secure = if can_secure { SECURE } else { 0 };
        let request = [
            REQUEST,
            KEYBOARD_AND_SCREEN,
            0,
            BONDING | PROTECTED | secure,
            LONGEST_KEY,
            0,
            GIVES_KEY | GIVES_IDENTITY,
        ];
        let pairing = Self {
            sides,
            request,
            response: [0; 7],
            method: Method::Alone,
            is_secure: false,
            state: State::Response,
            random,
            secret: 0,
            ours: 0,
            theirs: 0,
            commitment: 0,
            round: 0,
            our_key: None,
            their_key: None,
            shared: None,
            is_approved: false,
            keys: Keys::default(),
        };
        (pairing, Step::Send(request.into()))
    }

    fn fail(&mut self, reason: u8) -> Vec<Step> {
        self.state = State::Over;
        Vec::from([Step::Send([FAILED, reason].into()), Step::Failed(reason)])
    }

    /// The numbers that nobody can guess only come from the processor.
    fn draw(&mut self) -> Option<u128> {
        let (high, low) = ((self.random)()?, (self.random)()?);
        self.ours = u128::from(high) << 64 | u128::from(low);
        Some(self.ours)
    }

    pub fn receive(&mut self, data: &[u8]) -> Vec<Step> {
        let mut reader = Reader(data);
        let Some(code) = reader.u8() else {
            return Vec::new();
        };
        if code == FAILED {
            self.state = State::Over;
            return [Step::Failed(reader.u8().unwrap_or(reason::UNSPECIFIED))].into();
        }
        match (self.state, code) {
            (State::Response, RESPONSE) => self.responded(data),
            (State::PublicKey, PUBLIC_KEY) => match reader.array::<64>() {
                Some(key) => self.their_key(key),
                None => self.fail(reason::UNSPECIFIED),
            },
            (State::Commitment, COMMITMENT) => {
                self.commitment = reader.u128().unwrap_or(0);
                self.state = State::Random;
                // With a passkey or with the old way it was already drawn.
                if self.is_secure && !self.has_passkey() && self.draw().is_none() {
                    return self.fail(reason::UNSPECIFIED);
                }
                [Step::Send(message(RANDOM, self.ours))].into()
            }
            (State::Random, RANDOM) => {
                self.theirs = reader.u128().unwrap_or(0);
                self.shown()
            }
            (State::Check, CHECK) => self.checked(reader.u128().unwrap_or(0)),
            (State::Keys, KEY..=IDENTITY) => self.given(code, reader),
            // Those that announce the keys that are pressed, and what comes from another time.
            (_, 0x0E | PLEASE) | (State::Over, _) => Vec::new(),
            _ => self.fail(reason::UNSPECIFIED),
        }
    }

    fn has_passkey(&self) -> bool {
        matches!(self.method, Method::Show | Method::Type)
    }

    fn responded(&mut self, data: &[u8]) -> Vec<Step> {
        let Some(&response) = data.first_chunk() else {
            return self.fail(reason::UNSPECIFIED);
        };
        self.response = response;
        let [_, ability, _, wishes, size, _, _] = response;
        // A shorter key can be guessed.
        if size < 16 {
            return self.fail(reason::KEY_SIZE);
        }
        self.is_secure = self.request[3] & wishes & SECURE != 0;
        self.method = match (ability, self.is_secure) {
            // It only shows, or it also has two buttons.
            (0, _) | (1, false) => Method::Type,
            (1 | 4, true) => Method::Compare,
            (2, _) | (4, false) => Method::Show,
            _ => Method::Alone,
        };
        self.keys.is_protected = self.method != Method::Alone;
        if self.is_secure {
            self.state = State::PublicKey;
            return [Step::MakeKey].into();
        }
        self.ask_passkey()
    }

    /// If there is a passkey, it goes before anything else.
    fn ask_passkey(&mut self) -> Vec<Step> {
        match self.method {
            Method::Type => {
                self.state = State::Passkey;
                [Step::Ask(Ask::Type)].into()
            }
            Method::Show => {
                let Some(number) = (self.random)() else {
                    return self.fail(reason::UNSPECIFIED);
                };
                self.secret = (number % 1_000_000) as u32;
                let mut steps = Vec::from([Step::Ask(Ask::Show(self.secret))]);
                steps.extend(self.commit());
                steps
            }
            _ if self.is_secure => {
                self.state = State::Commitment;
                Vec::new()
            }
            _ => self.commit(),
        }
    }

    /// Commits to a number that has not been shown yet.
    fn commit(&mut self) -> Vec<Step> {
        let Some(random) = self.draw() else {
            return self.fail(reason::UNSPECIFIED);
        };
        self.state = State::Commitment;
        let commitment = match (self.is_secure, &self.our_key, &self.their_key) {
            (true, Some(ours), Some(theirs)) => {
                crypto::commit_key(&half(ours), &half(theirs), random, self.bit())
            }
            _ => self.old_commitment(random),
        };
        [Step::Send(message(COMMITMENT, commitment))].into()
    }

    fn old_commitment(&self, random: u128) -> u128 {
        let messages = (&self.request, &self.response);
        crypto::commit(self.secret.into(), random, messages, self.sides)
    }

    /// The bit of the passkey that this round is about.
    fn bit(&self) -> u8 {
        0x80 | (self.secret >> self.round & 1) as u8
    }

    /// Those of the radio. Without one, it cannot be done.
    pub fn made_key(&mut self, key: Option<PublicKey>) -> Vec<Step> {
        let Some(key) = key.filter(|_| self.state == State::PublicKey) else {
            return self.fail(reason::UNSPECIFIED);
        };
        self.our_key = Some(key);
        [Step::Send(Vec::from([PUBLIC_KEY]).put(key))].into()
    }

    fn their_key(&mut self, key: PublicKey) -> Vec<Step> {
        // Someone who gives ours back knows nothing.
        if self.our_key.is_none_or(|ours| ours[..32] == key[..32]) {
            return self.fail(reason::UNSPECIFIED);
        }
        self.their_key = Some(key);
        let mut steps = Vec::from([Step::ShareKey(key)]);
        steps.extend(self.ask_passkey());
        steps
    }

    /// From the lowest byte, as the radio gives it.
    pub fn shared_key(&mut self, shared: Option<[u8; 32]>) -> Vec<Step> {
        let Some(mut shared) = shared else {
            return self.fail(reason::UNSPECIFIED);
        };
        shared.reverse();
        self.shared = Some(shared);
        self.prove()
    }

    /// Both have shown their number.
    fn shown(&mut self) -> Vec<Step> {
        if !self.is_secure {
            if self.old_commitment(self.theirs) != self.commitment {
                return self.fail(reason::COMMITMENT);
            }
            self.state = State::Encryption;
            let key = crypto::short_term_key(self.secret.into(), self.theirs, self.ours);
            return [Step::Encrypt(key)].into();
        }
        let (Some(ours), Some(theirs)) = (self.our_key, self.their_key) else {
            return self.fail(reason::UNSPECIFIED);
        };
        let (ours, theirs) = (half(&ours), half(&theirs));
        let bit = if self.has_passkey() { self.bit() } else { 0 };
        if crypto::commit_key(&theirs, &ours, self.theirs, bit) != self.commitment {
            return self.fail(reason::COMMITMENT);
        }
        if self.has_passkey() && self.round < 19 {
            self.round += 1;
            return self.commit();
        }
        self.state = State::Approval;
        if self.method == Method::Compare {
            let number = crypto::compare(&ours, &theirs, self.ours, self.theirs);
            return [Step::Ask(Ask::Compare(number))].into();
        }
        self.is_approved = true;
        self.prove()
    }

    /// What the user says: whether the numbers are the same, or the passkey.
    pub fn answer(&mut self, answer: Option<u32>) -> Vec<Step> {
        match (self.state, answer) {
            (State::Passkey, Some(number)) if number < 1_000_000 => {
                self.secret = number;
                self.commit()
            }
            (State::Approval, Some(_)) => {
                self.is_approved = true;
                self.prove()
            }
            (State::Over, _) => Vec::new(),
            (State::Approval, None) => self.fail(reason::NOT_SAME),
            _ => self.fail(reason::PASSKEY),
        }
    }

    fn proof(&self, is_ours: bool) -> u128 {
        let abilities = |message: &[u8; 7]| [message[3], message[2], message[1]];
        let secret = u128::from(self.secret);
        let (a, b) = self.sides;
        let key = self.derived().0;
        match is_ours {
            true => {
                let numbers = (self.ours, self.theirs, secret);
                crypto::check(key, numbers, abilities(&self.request), (a, b))
            }
            false => {
                let numbers = (self.theirs, self.ours, secret);
                crypto::check(key, numbers, abilities(&self.response), (b, a))
            }
        }
    }

    fn derived(&self) -> (u128, u128) {
        let shared = self.shared.unwrap_or_default();
        crypto::derive(&shared, (self.ours, self.theirs), self.sides)
    }

    /// Once the user and the radio have done their part, shows that it has the key.
    fn prove(&mut self) -> Vec<Step> {
        if self.state != State::Approval || !self.is_approved || self.shared.is_none() {
            return Vec::new();
        }
        self.state = State::Check;
        [Step::Send(message(CHECK, self.proof(true)))].into()
    }

    fn checked(&mut self, proof: u128) -> Vec<Step> {
        if proof != self.proof(false) {
            return self.fail(reason::CHECK);
        }
        self.state = State::Encryption;
        self.keys.key = self.derived().1;
        [Step::Encrypt(self.keys.key)].into()
    }

    /// The connection is encrypted: the device gives what it has to give.
    pub fn encrypted(&mut self) -> Vec<Step> {
        if self.state != State::Encryption {
            return Vec::new();
        }
        self.state = State::Keys;
        self.check_done()
    }

    fn expects(&self, what: u8) -> bool {
        // With public keys, the key is already there.
        let ignored = if self.is_secure { GIVES_KEY } else { 0 };
        self.request[6] & self.response[6] & !ignored & what != 0
    }

    fn given(&mut self, code: u8, mut reader: Reader) -> Vec<Step> {
        let read = match code {
            KEY => reader.u128().map(|key| self.keys.key = key),
            KEY_NAME => reader
                .u16()
                .zip(reader.u64())
                .map(|name| self.keys.name = name),
            IDENTITY_KEY => reader.u128().map(|key| self.keys.identity = Some(key)),
            _ => reader.u8().zip(reader.address()).map(|(kind, address)| {
                self.keys.address = Some((kind != 0, address));
            }),
        };
        if read.is_none() {
            return self.fail(reason::UNSPECIFIED);
        }
        // Each kind ends with its second message.
        match code {
            KEY_NAME => self.response[6] &= !GIVES_KEY,
            IDENTITY => self.response[6] &= !GIVES_IDENTITY,
            _ => {}
        }
        self.check_done()
    }

    fn check_done(&mut self) -> Vec<Step> {
        if self.expects(GIVES_KEY) || self.expects(GIVES_IDENTITY) {
            return Vec::new();
        }
        self.state = State::Over;
        // One that gives no key cannot be recognized the next time.
        match self.keys.key {
            0 => [Step::Failed(reason::UNSPECIFIED)].into(),
            _ => [Step::Done(self.keys)].into(),
        }
    }
}
