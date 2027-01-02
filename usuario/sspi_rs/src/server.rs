//! Letting in with NTLM whoever has an account in this computer, when the program does not say any
//! user of its own. `sspi-rs` wants the password for that; here only `lsass.exe` knows who it is,
//! and it gives back the key of the conversation and the credentials of whoever comes in
//! (MS-NLMP). Inside `Negotiate`, the same messages go in their own envelope (RFC 4178).

use crate::buffers::{self, Buffers};
use crate::identity::computer;
use crate::{Protocol, error};
use hmac::{Hmac, KeyInit, Mac};
use md5::{Digest, Md5};
use sspi::{ErrorKind, Result};
use std::time::{SystemTime, UNIX_EPOCH};

type Key = [u8; 16];
type Handle = u64;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: Handle) -> i32;
}

// The libraries that programs are linked with do not know it.
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    /// Ours: asks `lsass.exe`. Gives a Win32 error.
    fn MiosNetworkSignIn(
        name: *const u16,
        domain: *const u16,
        challenge: *const [u8; 8],
        response: *const u8,
        size: usize,
        package: *const u16,
        token: *mut Handle,
        key: *mut Key,
    ) -> u32;
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(algorithm: usize, target: *mut u8, size: u32, flags: u32) -> i32;
}

/// The options of the conversation (`NTLMSSP_NEGOTIATE_*`).
mod option {
    pub const UNICODE: u32 = 1;
    pub const TARGET: u32 = 4;
    pub const SIGN: u32 = 0x10;
    pub const SEAL: u32 = 0x20;
    pub const NTLM: u32 = 0x200;
    pub const ALWAYS_SIGN: u32 = 0x8000;
    pub const IS_SERVER: u32 = 0x2_0000;
    /// The signatures and the seals of now.
    pub const EXTENDED: u32 = 0x8_0000;
    pub const TARGET_INFO: u32 = 0x80_0000;
    pub const VERSION: u32 = 0x200_0000;
    pub const KEY_128: u32 = 0x2000_0000;
    pub const KEY_EXCHANGE: u32 = 0x4000_0000;
    pub const KEY_56: u32 = 0x8000_0000;
    /// Those that can be given if the other side wants them.
    pub const KNOWN: u32 =
        TARGET | SIGN | SEAL | ALWAYS_SIGN | EXTENDED | VERSION | KEY_128 | KEY_EXCHANGE | KEY_56;
}

const MARK: &[u8; 8] = b"NTLMSSP\0";

fn wrong(what: &str) -> sspi::Error {
    error(ErrorKind::InvalidToken, what)
}

fn altered() -> sspi::Error {
    error(ErrorKind::MessageAltered, "wrong signature")
}

fn mac(key: &[u8], parts: &[&[u8]]) -> Hmac<Md5> {
    let mut mac = Hmac::<Md5>::new_from_slice(key).expect("any length is good");
    parts.iter().for_each(|part| mac.update(part));
    mac
}

fn hash(parts: &[&[u8]]) -> Key {
    let mut all = Md5::new();
    parts.iter().for_each(|part| all.update(part));
    all.finalize().into()
}

fn number(data: &[u8], at: usize) -> Result<u32> {
    let bytes = data.get(at..at + 4).and_then(|four| four.try_into().ok());
    bytes.map(u32::from_le_bytes).ok_or_else(|| wrong("cut"))
}

/// A part of a message, from its length and its place.
fn field(data: &[u8], at: usize) -> Result<&[u8]> {
    let size = (number(data, at)? & 0xFFFF) as usize;
    let place = number(data, at + 4)? as usize;
    let end = place.checked_add(size).ok_or_else(|| wrong("cut"))?;
    data.get(place..end).ok_or_else(|| wrong("cut"))
}

fn text(data: &[u8]) -> String {
    let units = data.as_chunks().0.iter();
    String::from_utf16_lossy(
        &units
            .map(|pair| u16::from_le_bytes(*pair))
            .collect::<Vec<_>>(),
    )
}

fn bytes(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The cipher of NTLM, which goes on from where it was with each message.
#[derive(Clone)]
struct Rc4 {
    state: [u8; 256],
    at: u8,
    other: u8,
}

impl Rc4 {
    fn new(key: &[u8]) -> Self {
        let mut state = std::array::from_fn(|at| at as u8);
        let mut other = 0_u8;
        for at in 0..state.len() {
            other = other
                .wrapping_add(state[at])
                .wrapping_add(key[at % key.len()]);
            state.swap(at, other.into());
        }
        Self {
            state,
            at: 0,
            other: 0,
        }
    }

    fn apply(&mut self, data: &mut [u8]) {
        for byte in data {
            self.at = self.at.wrapping_add(1);
            self.other = self.other.wrapping_add(self.state[usize::from(self.at)]);
            self.state.swap(self.at.into(), self.other.into());
            let sum =
                self.state[usize::from(self.at)].wrapping_add(self.state[usize::from(self.other)]);
            *byte ^= self.state[usize::from(sum)];
        }
    }
}

/// One side of the conversation.
struct Side {
    signs: Key,
    seals: Rc4,
    count: u32,
}

impl Side {
    fn new(key: &Key, flags: u32, way: &str) -> Self {
        let derive = |from: &[u8], what: &str| {
            let magic = format!("session key to {way} {what} key magic constant\0");
            hash(&[from, magic.as_bytes()])
        };
        let strong = match () {
            () if flags & option::KEY_128 != 0 => 16,
            () if flags & option::KEY_56 != 0 => 7,
            () => 5,
        };
        let seals = derive(&key[..strong], "sealing");
        Self {
            signs: derive(key, "signing"),
            seals: Rc4::new(&seals),
            count: 0,
        }
    }

    /// The signature of what comes next, without moving on.
    fn sign(&mut self, data: &[u8], exchanges: bool) -> [u8; 16] {
        let count = self.count.to_le_bytes();
        let whole = mac(&self.signs, &[&count, data]).finalize().into_bytes();
        let mut signature = [0; 16];
        signature[0] = 1;
        signature[4..12].copy_from_slice(&whole[..8]);
        if exchanges {
            self.seals.apply(&mut signature[4..12]);
        }
        signature[12..].copy_from_slice(&count);
        self.count = self.count.wrapping_add(1);
        signature
    }

    fn check(&mut self, data: &[u8], signature: &[u8], exchanges: bool) -> Result<()> {
        let own = self.sign(data, exchanges);
        let is_same = signature.len() == own.len()
            && own.iter().zip(signature).fold(0, |all, (a, b)| all | a ^ b) == 0;
        is_same.then_some(()).ok_or_else(altered)
    }

    /// That of the list of the envelope, which does not use up the seals.
    fn apart<T>(&mut self, act: impl FnOnce(&mut Self) -> T) -> T {
        let seals = self.seals.clone();
        let result = act(self);
        self.seals = seals;
        result
    }
}

/// Once it is known who it is.
struct Known {
    name: String,
    token: Handle,
    key: Key,
    flags: u32,
    theirs: Side,
    ours: Side,
}

impl Drop for Known {
    fn drop(&mut self) {
        // SAFETY: it is its own.
        unsafe { CloseHandle(self.token) };
    }
}

#[derive(Default)]
enum State {
    #[default]
    Start,
    /// What it asked for and what it was answered.
    Asked {
        first: Vec<u8>,
        answer: Vec<u8>,
        challenge: [u8; 8],
    },
    Known(Box<Known>),
}

pub struct Server {
    is_negotiate: bool,
    state: State,
    /// Whether what comes goes in an envelope, and the protocols that it said.
    envelope: Option<Envelope>,
    /// Whether the other side has to say which channel it is in, if the program does.
    needs_bindings: bool,
}

struct Envelope {
    list: Vec<u8>,
    /// NTLM was not the first one that it wanted: then both have to sign the list.
    needs_signature: bool,
}

/// The names and the time of this computer (`AV_PAIR`).
fn target_info() -> Vec<u8> {
    const UNTIL_1970: u64 = 11_644_473_600;
    let name = bytes(&computer());
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = since.map_or(0, |since| {
        (since.as_secs() + UNTIL_1970) * 10_000_000 + u64::from(since.subsec_nanos()) / 100
    });
    let parts: [(u16, &[u8]); 6] = [
        (2, &name),
        (1, &name),
        (4, &name),
        (3, &name),
        (7, &now.to_le_bytes()),
        (0, &[]),
    ];
    let one = |(kind, value): (u16, &[u8])| {
        [
            &kind.to_le_bytes(),
            &(value.len() as u16).to_le_bytes(),
            value,
        ]
        .concat()
    };
    parts.into_iter().flat_map(one).collect()
}

fn answer_to(first: &[u8], challenge: &[u8; 8]) -> Result<Vec<u8>> {
    const HEADER: u32 = 56;
    /// 10.0.26100, and the version of the protocol.
    const VERSION: [u8; 8] = [10, 0, 0xF4, 0x65, 0, 0, 0, 15];
    let wanted = number(first, 12)?;
    if wanted & option::UNICODE == 0 || wanted & option::EXTENDED == 0 {
        // Without those, the signatures could be made up.
        return Err(error(ErrorKind::UnsupportedFunction, "too old"));
    }
    let given = option::UNICODE | option::NTLM | option::IS_SERVER | option::TARGET_INFO;
    let flags = wanted & option::KNOWN | given | option::TARGET;
    let (name, info) = (bytes(&computer()), target_info());
    let place = |size: usize, at: u32| {
        let size = (size as u16).to_le_bytes();
        [size, size].concat().into_iter().chain(at.to_le_bytes())
    };
    let mut all = MARK.to_vec();
    all.extend(2_u32.to_le_bytes());
    all.extend(place(name.len(), HEADER));
    all.extend(flags.to_le_bytes());
    all.extend(challenge);
    all.extend([0; 8]);
    all.extend(place(info.len(), HEADER + name.len() as u32));
    all.extend(VERSION);
    all.extend(name);
    all.extend(info);
    Ok(all)
}

/// What the other side added to its answer of that kind, which its proof covers.
fn added(response: &[u8], wanted: u16) -> Option<&[u8]> {
    let mut rest = response.get(44..)?;
    loop {
        let (head, more) = rest.split_first_chunk::<4>()?;
        let kind = u16::from_le_bytes([head[0], head[1]]);
        let size = usize::from(u16::from_le_bytes([head[2], head[3]]));
        let value = more.get(..size)?;
        match kind {
            0 => return None,
            kind if kind == wanted => return Some(value),
            _ => rest = &more[size..],
        }
    }
}

/// What ties it to the secure channel that it goes in (`SEC_CHANNEL_BINDINGS`).
fn bindings(given: &[u8]) -> Result<Key> {
    let part = |at: usize| -> Result<&[u8]> {
        let (size, place) = (number(given, at)? as usize, number(given, at + 4)? as usize);
        let end = place.checked_add(size).ok_or_else(|| wrong("cut"))?;
        given.get(place..end).ok_or_else(|| wrong("cut"))
    };
    let size = |part: &[u8]| (part.len() as u32).to_le_bytes();
    let (from, to, data) = (part(4)?, part(16)?, part(24)?);
    Ok(hash(&[
        &number(given, 0)?.to_le_bytes(),
        &size(from),
        from,
        &number(given, 12)?.to_le_bytes(),
        &size(to),
        to,
        &size(data),
        data,
    ]))
}

impl Server {
    pub fn new(protocol: Protocol) -> Self {
        Self {
            is_negotiate: protocol == Protocol::Negotiate,
            state: State::Start,
            envelope: None,
            needs_bindings: true,
        }
    }

    /// Reads a message and writes the next one. Gives whether it is over.
    pub unsafe fn step(
        &mut self,
        input: *mut Buffers,
        output: *mut Buffers,
        wanted: u32,
    ) -> Result<bool> {
        const ALLOCATE: u32 = 0x100;
        const ALLOW_MISSING_BINDINGS: u32 = 0x1000_0000;
        self.needs_bindings = wanted & ALLOW_MISSING_BINDINGS == 0;
        // SAFETY: the caller guarantees it.
        let (token, channel) = unsafe {
            (
                buffers::one(input, buffers::TOKEN).unwrap_or_default(),
                buffers::one(input, buffers::CHANNEL).filter(|given| !given.is_empty()),
            )
        };
        let (answer, is_over) = match token.starts_with(MARK) || !self.is_negotiate {
            true => self.read(&token, channel)?,
            false => self.unwrap(&token, channel)?,
        };
        // SAFETY: the caller guarantees it.
        unsafe { buffers::send(output, &answer, wanted & ALLOCATE != 0)? };
        Ok(is_over)
    }

    fn read(&mut self, message: &[u8], channel: Option<&[u8]>) -> Result<(Vec<u8>, bool)> {
        if !message.starts_with(MARK) {
            return Err(wrong("not NTLM"));
        }
        // Whatever comes is only good once: with a wrong one, it has to start again.
        match (number(message, 8)?, std::mem::take(&mut self.state)) {
            (1, State::Start) => {
                let mut challenge = [0; 8];
                // SAFETY: the size is that of the block.
                let status = unsafe { BCryptGenRandom(0, challenge.as_mut_ptr(), 8, 2) };
                if status != 0 {
                    return Err(error(ErrorKind::InternalError, "no random numbers"));
                }
                let answer = answer_to(message, &challenge)?;
                self.state = State::Asked {
                    first: message.to_vec(),
                    answer: answer.clone(),
                    challenge,
                };
                Ok((answer, false))
            }
            (
                3,
                State::Asked {
                    first,
                    answer,
                    challenge,
                },
            ) => {
                let package = if self.is_negotiate {
                    "Negotiate"
                } else {
                    "NTLM"
                };
                let known = identify(message, [&first, &answer], &challenge, package)?;
                self.check_channel(field(message, 20)?, channel)?;
                self.state = State::Known(Box::new(known));
                Ok((Vec::new(), true))
            }
            _ => Err(error(ErrorKind::OutOfSequence, "not that message now")),
        }
    }

    /// Otherwise whoever is in the middle could be passing on the messages of another one.
    fn check_channel(&self, response: &[u8], channel: Option<&[u8]>) -> Result<()> {
        const WITH_BINDINGS: u16 = 10;
        let Some(channel) = channel else {
            return Ok(());
        };
        let said = added(response, WITH_BINDINGS).filter(|said| said.iter().any(|one| *one != 0));
        match said {
            None if !self.needs_bindings => Ok(()),
            Some(said) if said == bindings(channel)? => Ok(()),
            _ => Err(error(ErrorKind::BadBindings, "another channel")),
        }
    }

    /// The same, in its envelope.
    fn unwrap(&mut self, token: &[u8], channel: Option<&[u8]>) -> Result<(Vec<u8>, bool)> {
        const DONE: u8 = 0;
        const GO_ON: u8 = 1;
        const SIGN_IT: u8 = 3;
        if let State::Known(_) = self.state {
            return Err(error(ErrorKind::OutOfSequence, "already known"));
        }
        if self.envelope.is_none() {
            let first = der::first(token).ok_or_else(|| wrong("not an envelope"))?;
            let at = first.kinds.iter().position(|kind| *kind == der::NTLM);
            let at = at.ok_or_else(|| wrong("no protocol in common"))?;
            self.envelope = Some(Envelope {
                list: first.list.to_vec(),
                needs_signature: at != 0,
            });
            // What it has guessed is only for the one that it wanted most.
            let inner = first.token.filter(|_| at == 0);
            let (answer, state) = match inner {
                Some(inner) => (Some(self.read(inner, channel)?.0), GO_ON),
                None if at == 0 => (None, GO_ON),
                None => (None, SIGN_IT),
            };
            return Ok((der::answer(state, true, answer.as_deref(), None), false));
        }
        let next = der::next(token).ok_or_else(|| wrong("not an envelope"))?;
        let inner = next.token.ok_or_else(|| wrong("nothing inside"))?;
        let (answer, is_over) = self.read(inner, channel)?;
        if !is_over {
            return Ok((der::answer(GO_ON, false, Some(&answer), None), false));
        }
        let own = self.envelope.as_ref();
        let own = own.ok_or_else(|| wrong("no envelope"))?;
        let State::Known(known) = &mut self.state else {
            return Err(error(ErrorKind::InternalError, "nobody"));
        };
        let exchanges = known.flags & option::KEY_EXCHANGE != 0;
        let signature = match next.signature {
            Some(signature) => {
                let check = |side: &mut Side| side.check(&own.list, signature, exchanges);
                let checked = known.theirs.apart(check);
                let sign = |side: &mut Side| side.sign(&own.list, exchanges);
                checked.map(|()| Some(known.ours.apart(sign)))
            }
            // Somebody could have taken the better ones out of the list.
            None if own.needs_signature => Err(altered()),
            None => Ok(None),
        };
        let signature = signature.inspect_err(|_| self.state = State::Start)?;
        let signature = signature.as_ref().map(|one| &one[..]);
        Ok((der::answer(DONE, false, None, signature), true))
    }

    fn known(&mut self) -> Result<&mut Known> {
        match &mut self.state {
            State::Known(known) => Ok(known),
            _ => Err(error(ErrorKind::OutOfSequence, "not signed in yet")),
        }
    }

    /// `DOMAIN\user`: that of this computer, whatever it has written.
    pub fn name(&mut self) -> Result<String> {
        Ok(format!("{}\\{}", computer(), self.known()?.name))
    }

    pub fn key(&mut self) -> Result<Vec<u8>> {
        Ok(self.known()?.key.to_vec())
    }

    pub fn token(&mut self) -> Result<Handle> {
        Ok(self.known()?.token)
    }

    /// Signs a message and, with `seals`, makes it secret.
    pub unsafe fn protect(&mut self, message: *mut Buffers, seals: bool) -> Result<()> {
        let known = self.known()?;
        // SAFETY: the caller guarantees it.
        unsafe {
            let parts = buffers::parts(message)?;
            let plain = parts.data.iter().flat_map(|(part, _)| part.iter()).copied();
            let plain: Vec<u8> = plain.collect();
            let target = parts.token.ok_or_else(|| wrong("no room for it"))?;
            if target.len() < 16 {
                return Err(error(
                    ErrorKind::BufferTooSmall,
                    "the signature does not fit",
                ));
            }
            // The data go first in the stream, and then the signature, which is of what there was.
            if seals {
                for (part, _) in parts.data.into_iter().filter(|part| part.1) {
                    known.ours.seals.apply(part);
                }
            }
            let exchanges = known.flags & option::KEY_EXCHANGE != 0;
            target[..16].copy_from_slice(&known.ours.sign(&plain, exchanges));
            buffers::set_token_size(message, 16);
        }
        Ok(())
    }

    /// The other way round.
    pub unsafe fn accept(&mut self, message: *mut Buffers, is_sealed: bool) -> Result<()> {
        let known = self.known()?;
        // SAFETY: the caller guarantees it.
        unsafe {
            let mut parts = buffers::parts(message)?;
            let signature = parts.token.ok_or_else(|| wrong("no signature"))?;
            if is_sealed {
                for (part, _) in parts.data.iter_mut().filter(|part| part.1) {
                    known.theirs.seals.apply(part);
                }
            }
            let plain: Vec<u8> = parts
                .data
                .iter()
                .flat_map(|(part, _)| part.iter())
                .copied()
                .collect();
            let exchanges = known.flags & option::KEY_EXCHANGE != 0;
            known.theirs.check(&plain, signature, exchanges)
        }
    }
}

/// Asks `lsass.exe` who it is, and checks that nobody has touched the messages.
fn identify(last: &[u8], before: [&[u8]; 2], challenge: &[u8; 8], package: &str) -> Result<Known> {
    const IS_SIGNED: u32 = 2;
    const SIGNATURE: std::ops::Range<usize> = 72..88;
    const WITH_FLAGS: u16 = 6;
    let response = field(last, 20)?;
    let (domain, name) = (text(field(last, 28)?), text(field(last, 36)?));
    let flags = number(last, 60)?;
    // It cannot choose what it was not offered, nor do without what makes the signatures good.
    let flags = flags & number(before[1], 20)?;
    if flags & option::EXTENDED == 0 {
        return Err(error(ErrorKind::UnsupportedFunction, "too old"));
    }
    if name.contains('\0') || domain.contains('\0') {
        return Err(wrong("wrong name"));
    }
    let (mut token, mut key) = (0, Key::default());
    let (wide_name, wide_domain, package) = (wide(&name), wide(&domain), wide(package));
    // SAFETY: the texts end in a null, and everything lasts until the end.
    let code = unsafe {
        MiosNetworkSignIn(
            wide_name.as_ptr(),
            wide_domain.as_ptr(),
            challenge,
            response.as_ptr(),
            response.len(),
            package.as_ptr(),
            &mut token,
            &mut key,
        )
    };
    if code != 0 {
        return Err(error(ErrorKind::LogonDenied, "lsass does not let it in"));
    }
    if flags & option::KEY_EXCHANGE != 0 {
        let sent: Key = field(last, 52)?
            .try_into()
            .map_err(|_| wrong("wrong key"))?;
        let mut cipher = Rc4::new(&key);
        key = sent;
        cipher.apply(&mut key);
    }
    let known = Known {
        name,
        token,
        key,
        flags,
        theirs: Side::new(&key, flags, "client-to-server"),
        ours: Side::new(&key, flags, "server-to-client"),
    };
    let notes = added(response, WITH_FLAGS).map_or(Ok(0), |value| number(value, 0))?;
    if notes & IS_SIGNED != 0 {
        let signature = last.get(SIGNATURE).ok_or_else(|| wrong("cut"))?;
        let mut clean = last.to_vec();
        clean[SIGNATURE].fill(0);
        let whole = mac(&known.key, &[before[0], before[1], &clean]);
        whole.verify_slice(signature).map_err(|_| altered())?;
    }
    Ok(known)
}

/// The envelope of `Negotiate`, only as far as it is needed.
mod der {
    /// 1.3.6.1.4.1.311.2.2.10
    pub const NTLM: &[u8] = &[0x2B, 6, 1, 4, 1, 0x82, 0x37, 2, 2, 0x0A];
    /// 1.3.6.1.5.5.2
    const SPNEGO: &[u8] = &[0x2B, 6, 1, 5, 5, 2];

    const SEQUENCE: u8 = 0x30;
    const NAME: u8 = 6;
    const BYTES: u8 = 4;

    /// What is next: its kind, its content, the whole of it and the rest.
    fn take(data: &[u8]) -> Option<(u8, &[u8], &[u8], &[u8])> {
        let (&kind, rest) = data.split_first()?;
        let (&short, rest) = rest.split_first()?;
        let (size, rest) = match short {
            ..0x80 => (short as usize, rest),
            0x81..=0x83 => {
                let (bytes, rest) = rest.split_at_checked(short as usize - 0x80)?;
                let size = bytes
                    .iter()
                    .fold(0, |size, &byte| size << 8 | byte as usize);
                (size, rest)
            }
            _ => return None,
        };
        let (content, after) = rest.split_at_checked(size)?;
        Some((kind, content, &data[..data.len() - after.len()], after))
    }

    fn inside(data: &[u8], wanted: u8) -> Option<&[u8]> {
        let (kind, content, ..) = take(data)?;
        (kind == wanted).then_some(content)
    }

    /// The optional part with that number.
    fn part(mut data: &[u8], number: u8) -> Option<&[u8]> {
        while let Some((kind, content, _, rest)) = take(data) {
            if kind == 0xA0 | number {
                return Some(content);
            }
            data = rest;
        }
        None
    }

    pub struct First<'a> {
        /// As it came, which is what is signed.
        pub list: &'a [u8],
        pub kinds: Vec<&'a [u8]>,
        pub token: Option<&'a [u8]>,
    }

    /// `NegTokenInit`.
    pub fn first(data: &[u8]) -> Option<First<'_>> {
        let whole = inside(data, 0x60)?;
        let (kind, name, _, rest) = take(whole)?;
        if kind != NAME || name != SPNEGO {
            return None;
        }
        let all = inside(inside(rest, 0xA0)?, SEQUENCE)?;
        let (kind, mut names, list, _) = take(part(all, 0)?)?;
        if kind != SEQUENCE {
            return None;
        }
        let mut kinds = Vec::new();
        while let Some((kind, name, _, rest)) = take(names) {
            if kind != NAME {
                return None;
            }
            kinds.push(name);
            names = rest;
        }
        Some(First {
            list,
            kinds,
            token: part(all, 2).and_then(|token| inside(token, BYTES)),
        })
    }

    pub struct Next<'a> {
        pub token: Option<&'a [u8]>,
        pub signature: Option<&'a [u8]>,
    }

    /// `NegTokenResp`.
    pub fn next(data: &[u8]) -> Option<Next<'_>> {
        let all = inside(inside(data, 0xA1)?, SEQUENCE)?;
        let bytes = |number| part(all, number).and_then(|one| inside(one, BYTES));
        Some(Next {
            token: bytes(2),
            signature: bytes(3),
        })
    }

    fn put(kind: u8, content: &[u8]) -> Vec<u8> {
        let size = content.len();
        let mut all = vec![kind];
        match size {
            ..0x80 => all.push(size as u8),
            ..0x100 => all.extend([0x81, size as u8]),
            _ => all.extend([0x82, (size >> 8) as u8, size as u8]),
        }
        all.extend(content);
        all
    }

    /// `NegTokenResp`, of ours.
    pub fn answer(
        state: u8,
        says_which: bool,
        token: Option<&[u8]>,
        signature: Option<&[u8]>,
    ) -> Vec<u8> {
        const STATE: u8 = 0x0A;
        let mut all = put(0xA0, &put(STATE, &[state]));
        if says_which {
            all.extend(put(0xA1, &put(NAME, NTLM)));
        }
        for (number, one) in [(0xA2, token), (0xA3, signature)] {
            if let Some(one) = one {
                all.extend(put(number, &put(BYTES, one)));
            }
        }
        put(0xA1, &put(SEQUENCE, &all))
    }
}
