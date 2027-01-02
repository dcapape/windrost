//! The keys with a name are not in the programs: the guardian (`keeper.exe`, which `guard` is the
//! inside of) keeps them, and it is asked to use them. It decides who can, and asks the user if it
//! does not know. It also knows which authorities the user has accepted.
//!
//! Each request goes in its own connection: its size and its parts, each one with its own.

use super::asymmetric::Padding;
use super::digest::Kind;
use super::saved::{self, Place};
use super::{Pair, same};
use crate::file;
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetLastError() -> u32;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn Sleep(ms: u32);
}

/// `SECURITY_STATUS`, as it is given to the program.
pub type Done<T = ()> = core::result::Result<T, i32>;

/// `NTE_INTERNAL_ERROR`: it does not answer, or not what it should.
const FAILED: i32 = 0x8009_002D_u32 as i32;

/// What it can be asked.
pub mod request {
    pub const ALL: u32 = 1;
    pub const OPEN: u32 = 2;
    pub const SAVE: u32 = 3;
    pub const DELETE: u32 = 4;
    pub const SIGN: u32 = 5;
    pub const DECRYPT: u32 = 6;
    pub const AGREE: u32 = 7;
    pub const EXPORT: u32 = 8;
    /// To trust an authority, or to stop.
    pub const TRUST: u32 = 9;
    pub const TRUSTED: u32 = 10;
}

pub fn name_of_pipe() -> Vec<u16> {
    text_with_nul(&alloc::format!(r"\\.\pipe\{}", comun::keeper::PIPE))
}

pub fn text_with_nul(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

// --- What is said ---

/// Pieces one after another, each one with its size.
#[derive(Default)]
pub struct Parts(pub Vec<u8>);

impl Parts {
    pub fn put(mut self, part: &[u8]) -> Self {
        self.0.extend((part.len() as u32).to_le_bytes());
        self.0.extend(part);
        self
    }

    pub fn number(self, number: u32) -> Self {
        self.put(&number.to_le_bytes())
    }

    pub fn place(self, place: &Place) -> Self {
        self.put(place.name.as_bytes())
            .number(place.of_machine as u32)
    }

    pub fn padding(self, padding: &Padding) -> Self {
        let (kind, hash, extra) = match padding {
            Padding::None => (0, None, Vec::new()),
            Padding::Pkcs1(hash) => (1, *hash, Vec::new()),
            Padding::Oaep(hash, label) => (2, Some(*hash), label.clone()),
            Padding::Pss(hash, salt) => (3, Some(*hash), (*salt as u32).to_le_bytes().into()),
        };
        let hash = hash.map_or(0, |hash| 1 + hash as u32);
        self.number(kind).number(hash).put(&extra)
    }

    /// The public part, as the programs import it.
    pub fn public(self, pair: &Pair) -> Option<Self> {
        let (name, blob) = ["RSAPUBLICBLOB", "ECCPUBLICBLOB"]
            .into_iter()
            .find_map(|name| Some((name, pair.export(&units(name)).ok()?)))?;
        Some(self.put(name.as_bytes()).put(&blob))
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The other way round. `None` if it is not what was expected.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self) -> Option<&'a [u8]> {
        let (size, rest) = self.0.split_first_chunk::<4>()?;
        let (part, rest) = rest.split_at_checked(u32::from_le_bytes(*size) as usize)?;
        self.0 = rest;
        Some(part)
    }

    pub fn number(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take()?.try_into().ok()?))
    }

    pub fn text(&mut self) -> Option<String> {
        String::from_utf8(self.take()?.to_vec()).ok()
    }

    pub fn place(&mut self) -> Option<Place> {
        Some(Place {
            name: self.text()?,
            of_machine: self.number()? != 0,
            user: saved::USUAL,
        })
    }

    pub fn padding(&mut self) -> Option<Padding> {
        const HASHES: [Kind; 5] = [
            Kind::Md5,
            Kind::Sha1,
            Kind::Sha256,
            Kind::Sha384,
            Kind::Sha512,
        ];
        let (kind, hash, extra) = (self.number()?, self.number()?, self.take()?);
        let hash = HASHES.into_iter().find(|&one| 1 + one as u32 == hash);
        Some(match kind {
            0 => Padding::None,
            1 => Padding::Pkcs1(hash),
            2 => Padding::Oaep(hash?, extra.to_vec()),
            3 => Padding::Pss(hash?, u32::from_le_bytes(extra.try_into().ok()?) as usize),
            _ => return None,
        })
    }

    pub fn public(&mut self) -> Option<Pair> {
        let (name, blob) = (units(&self.text()?), self.take()?);
        let pair = match same(&name, "RSAPUBLICBLOB") {
            true => Pair::import_rsa(&name, blob, true),
            false => Pair::import_curve(&name, blob, 0, blob.starts_with(b"ECK")),
        };
        pair.ok().filter(|pair| !pair.has_private())
    }
}

/// The most that is taken from the other side: whoever asks for more is not one of ours.
const LARGEST: usize = 1 << 20;

pub fn send(pipe: u64, body: &[u8]) -> Option<()> {
    let whole = [&(body.len() as u32).to_le_bytes()[..], body].concat();
    file::write_to(pipe, &whole).ok()
}

pub fn receive(pipe: u64) -> Option<Vec<u8>> {
    let read = |target: &mut [u8]| {
        let mut done = 0;
        while done < target.len() {
            let (rest, mut read) = (&mut target[done..], 0);
            let size = rest.len() as u32;
            // SAFETY: what fits is stated.
            match unsafe { ReadFile(pipe, rest.as_mut_ptr(), size, &mut read, 0) } {
                0 => return None,
                _ if read == 0 => return None,
                _ => done += read as usize,
            }
        }
        Some(())
    };
    let mut size = [0; 4];
    read(&mut size)?;
    let size = u32::from_le_bytes(size) as usize;
    if size > LARGEST {
        return None;
    }
    let mut body = alloc::vec![0; size];
    read(&mut body)?;
    Some(body)
}

/// The first time, the kernel opens it when it is looked for.
fn connect() -> Option<u64> {
    const READ_WRITE: u32 = 0xC000_0000;
    const OPEN_EXISTING: u32 = 3;
    const NOT_THERE: u32 = 2;
    const BUSY: u32 = 231;
    const WAIT: u32 = 10;
    const TRIES: u32 = 3000;
    let name = name_of_pipe();
    for _ in 0..TRIES {
        // SAFETY: the name ends in a null.
        unsafe {
            let pipe = CreateFileW(name.as_ptr(), READ_WRITE, 0, 0, OPEN_EXISTING, 0, 0);
            if pipe != u64::MAX {
                return Some(pipe);
            }
            if !matches!(GetLastError(), NOT_THERE | BUSY) {
                return None;
            }
            Sleep(WAIT);
        }
    }
    None
}

/// What it answers, without its first part, which says how it went.
fn ask(kind: u32, flags: u32, rest: Parts) -> Done<Vec<u8>> {
    let mut body = Parts::default().number(kind).number(flags).0;
    body.extend(rest.0);
    let pipe = connect().ok_or(FAILED)?;
    let answer = send(pipe, &body).and_then(|()| receive(pipe));
    // SAFETY: it is its own.
    unsafe { CloseHandle(pipe) };
    let answer = answer.ok_or(FAILED)?;
    let mut answer = Reader(&answer);
    match answer.number().ok_or(FAILED)? {
        0 => Ok(answer.0.to_vec()),
        code => Err(code as i32),
    }
}

/// And its only piece.
fn ask_one(kind: u32, flags: u32, rest: Parts) -> Done<Vec<u8>> {
    let answer = ask(kind, flags, rest)?;
    Ok(Reader(&answer).take().ok_or(FAILED)?.to_vec())
}

// --- The keys ---

/// What anyone can know of a key.
pub struct Known {
    pub name: String,
    pub algorithm: String,
    pub exports: u32,
    pub uses: u32,
    /// It asks every time.
    pub asks: bool,
    pub pair: Pair,
}

impl Known {
    fn read(parts: &mut Reader) -> Option<Self> {
        Some(Self {
            name: parts.text()?,
            algorithm: parts.text()?,
            exports: parts.number()?,
            uses: parts.number()?,
            asks: parts.number()? != 0,
            pair: parts.public()?,
        })
    }
}

/// One to be kept.
pub struct New<'a> {
    pub algorithm: &'a str,
    pub exports: u32,
    pub uses: u32,
    /// What the user is told about it.
    pub about: &'a str,
    pub asks: bool,
    pub key: &'a [u8],
}

/// For whoever is not the one that made it: it belongs to nobody.
pub const ORPHAN: u32 = 1 << 31;
pub const REPLACES: u32 = 1 << 30;

fn save_as(place: &Place, new: &New, flags: u32) -> Done {
    let parts = Parts::default()
        .place(place)
        .put(new.algorithm.as_bytes())
        .number(new.exports)
        .number(new.uses)
        .put(new.about.as_bytes())
        .number(new.asks as u32)
        .put(new.key);
    ask(request::SAVE, flags, parts).map(drop)
}

/// If there is already one with that name, it only changes with `replaces`.
pub fn save(place: &Place, new: &New, replaces: bool) -> Done {
    bring_old_ones();
    forget(place);
    save_as(place, new, if replaces { REPLACES } else { 0 })
}

pub fn open(place: &Place) -> Done<Known> {
    bring_old_ones();
    let answer = ask(request::OPEN, 0, Parts::default().place(place))?;
    Known::read(&mut Reader(&answer)).ok_or(FAILED)
}

/// In the order of their names.
pub fn all(of_machine: bool) -> Vec<Known> {
    bring_old_ones();
    let parts = Parts::default().number(of_machine as u32);
    let answer = ask(request::ALL, 0, parts).unwrap_or_default();
    let mut answer = Reader(&answer);
    core::iter::from_fn(|| Known::read(&mut answer)).collect()
}

pub fn delete(place: &Place, flags: u32) -> Done {
    forget(place);
    ask(request::DELETE, flags, Parts::default().place(place)).map(drop)
}

pub fn sign(place: &Place, hash: &[u8], padding: &Padding, flags: u32) -> Done<Vec<u8>> {
    let parts = Parts::default().place(place).padding(padding).put(hash);
    ask_one(request::SIGN, flags, parts)
}

pub fn decrypt(place: &Place, data: &[u8], padding: &Padding, flags: u32) -> Done<Vec<u8>> {
    let parts = Parts::default().place(place).padding(padding).put(data);
    ask_one(request::DECRYPT, flags, parts)
}

pub fn agree(place: &Place, other: &Pair, flags: u32) -> Done<Vec<u8>> {
    let parts = Parts::default().place(place).public(other);
    ask_one(request::AGREE, flags, parts.ok_or(FAILED)?)
}

/// Those that have already been taken out: whoever asks how much they take up and then for them is
/// not asked twice.
static TAKEN: Lock<Vec<(Place, Vec<u8>)>> = Lock::new(Vec::new());

fn forget(place: &Place) {
    TAKEN
        .lock()
        .retain(|(other, _)| other.file() != place.file());
}

/// Its private part, as in PKCS #8.
pub fn export(place: &Place, flags: u32) -> Done<Vec<u8>> {
    let mut taken = TAKEN.lock();
    if let Some((_, key)) = taken.iter().find(|(other, _)| other == place) {
        return Ok(key.clone());
    }
    let key = ask_one(request::EXPORT, flags, Parts::default().place(place))?;
    taken.push((place.clone(), key.clone()));
    Ok(key)
}

/// Before there was a guardian, each one was in a file that any program could read. They go to it,
/// and belong to nobody.
fn bring_old_ones() {
    static DONE: AtomicBool = AtomicBool::new(false);
    const EXISTS: i32 = 0x8009_000F_u32 as i32;
    if DONE.swap(true, Relaxed) {
        return;
    }
    for of_machine in [false, true] {
        for (path, old) in saved::old_ones(of_machine) {
            let Ok(key) = old.pair.to_pkcs8() else {
                continue;
            };
            let new = New {
                algorithm: &old.algorithm,
                exports: old.exports,
                uses: old.uses,
                about: "",
                asks: false,
                key: &key,
            };
            let place = Place {
                name: old.name,
                of_machine,
                user: saved::USUAL,
            };
            if matches!(save_as(&place, &new, ORPHAN), Ok(()) | Err(EXISTS)) {
                let _ = saved::remove(&path);
            }
        }
    }
}

// --- The authorities ---

/// Asks the user whether a certificate goes into the roots, or out of them.
pub fn trust(certificate: &[u8], is_new: bool) -> crate::Result {
    const CANCELLED: u32 = 0x8007_04C7;
    let parts = Parts::default().number(is_new as u32).put(certificate);
    let done = ask(request::TRUST, 0, parts);
    done.map(drop).map_err(|_| CANCELLED)
}

/// The hashes (SHA-256) of those that have been accepted. If it cannot be known, none.
pub fn trusted() -> Vec<[u8; 32]> {
    let all = ask_one(request::TRUSTED, 0, Parts::default()).unwrap_or_default();
    all.as_chunks().0.to_vec()
}
