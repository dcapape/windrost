//! `ncrypt.dll`: the keys that Windows keeps for programs, with the same algorithms as
//! `bcrypt.dll`. The ones with a name are kept by the guardian, as `keeper` says, and here there is
//! only their public part; the others last as long as the program. There is neither a TPM nor a smart card.

use super::derive::Parameters;
use super::keeper::{self, New};
use super::saved::Place;
use super::*;
use crate::layout::Layout;
use crate::memory::{LocalAlloc, LocalFree};
use crate::pfx;
use alloc::string::String;

/// `SECURITY_STATUS`.
type Code = i32;
type Done<T = ()> = core::result::Result<T, Code>;

const OK: Code = 0;
/// The errors of `winerror.h` (`NTE_*`).
pub mod error {
    pub const BAD_SIGNATURE: i32 = 0x8009_0006_u32 as i32;
    pub const BAD_KEY_STATE: i32 = 0x8009_000B_u32 as i32;
    pub const EXISTS: i32 = 0x8009_000F_u32 as i32;
    pub const NOT_FOUND: i32 = 0x8009_0011_u32 as i32;
    pub const NO_KEY_SET: i32 = 0x8009_0016_u32 as i32;
    pub const NO_PROVIDER: i32 = 0x8009_0013_u32 as i32;
    pub const PERMISSION: i32 = 0x8009_0010_u32 as i32;
    pub const BAD_DATA: i32 = 0x8009_0005_u32 as i32;
    pub const FAILED: i32 = 0x8009_0020_u32 as i32;
    pub const INVALID_HANDLE: i32 = 0x8009_0026_u32 as i32;
    pub const INVALID_PARAMETER: i32 = 0x8009_0027_u32 as i32;
    pub const BUFFER_TOO_SMALL: i32 = 0x8009_0028_u32 as i32;
    pub const NOT_SUPPORTED: i32 = 0x8009_0029_u32 as i32;
    pub const NO_MORE_ITEMS: i32 = 0x8009_002A_u32 as i32;
    pub const SILENT: i32 = 0x8009_0022_u32 as i32;
    /// `ERROR_CANCELLED`: the user has said no.
    pub const CANCELLED: i32 = 0x8007_04C7_u32 as i32;
    pub const DEVICE_NOT_READY: i32 = 0x8009_0030_u32 as i32;
}

pub fn code(status: Status) -> Code {
    match status {
        Status::SUCCESS => OK,
        Status::INVALID_HANDLE => error::INVALID_HANDLE,
        super::INVALID_PARAMETER => error::INVALID_PARAMETER,
        super::BUFFER_TOO_SMALL => error::BUFFER_TOO_SMALL,
        super::NOT_SUPPORTED => error::NOT_SUPPORTED,
        super::INVALID_SIGNATURE => error::BAD_SIGNATURE,
        super::BAD_DATA => error::BAD_DATA,
        super::NOT_FOUND => error::NOT_FOUND,
        _ => error::FAILED,
    }
}

/// Those of the files of the keys.
pub fn code_of_file(error: u32) -> Code {
    const PATH_NOT_FOUND: u32 = 3;
    const FILE_EXISTS: u32 = 80;
    const ALREADY_EXISTS: u32 = 183;
    match error {
        crate::error::FILE_NOT_FOUND | PATH_NOT_FOUND => error::NO_KEY_SET,
        FILE_EXISTS | ALREADY_EXISTS => error::EXISTS,
        crate::error::KEY_NOT_SUPPORTED => error::NOT_SUPPORTED,
        crate::error::INVALID_DATA => error::BAD_DATA,
        _ => error::FAILED,
    }
}

fn answer(result: Done) -> Code {
    result.err().unwrap_or(OK)
}

const PROVIDER: &str = "Microsoft Software Key Storage Provider";
/// The ones that Windows also has and that need a device.
const WITH_DEVICE: [&str; 2] = [
    "Microsoft Platform Crypto Provider",
    "Microsoft Smart Card Key Storage Provider",
];

/// Until it is finished, the size and the rest can be changed.
struct Stored {
    is_finished: bool,
    /// Where it is kept, if it has a name, and whether it can take the place of another.
    place: Option<(Place, bool)>,
    algorithm: Algorithm,
    name: &'static str,
    bits: u32,
    /// `NCRYPT_ALLOW_*`: whether the private part can be taken out.
    exports: u32,
    uses: u32,
    /// The user is asked every time that it is used.
    asks: bool,
    /// What the user is told about it.
    about: String,
    /// Of those that are kept, only the public part.
    pair: Option<Pair>,
}

enum Thing {
    Provider,
    Key(Stored),
    /// What two keys agreed on, which `bcrypt` keeps.
    Secret(u64),
}

/// What is behind an `NCRYPT_HANDLE`. The mark tells it apart from those of `bcrypt.dll` and from
/// those already released.
struct Handle {
    mark: u64,
    thing: Thing,
}

const MARK: u64 = u64::from_le_bytes(*b"mios-ncr");

fn hand_over(thing: Thing) -> u64 {
    Box::into_raw(Box::new(Handle { mark: MARK, thing })) as u64
}

unsafe fn find<'a>(handle: u64) -> Done<&'a mut Thing> {
    if handle == 0 || !handle.is_multiple_of(8) {
        return Err(error::INVALID_HANDLE);
    }
    // SAFETY: the caller guarantees that it is one of those given here.
    let handle = unsafe { &mut *(handle as *mut Handle) };
    match handle.mark {
        MARK => Ok(&mut handle.thing),
        _ => Err(error::INVALID_HANDLE),
    }
}

unsafe fn provider(handle: u64) -> Done {
    // SAFETY: the caller guarantees it.
    match unsafe { find(handle)? } {
        Thing::Provider => Ok(()),
        _ => Err(error::INVALID_HANDLE),
    }
}

unsafe fn key<'a>(handle: u64) -> Done<&'a mut Stored> {
    // SAFETY: the caller guarantees it.
    match unsafe { find(handle)? } {
        Thing::Key(key) => Ok(key),
        _ => Err(error::INVALID_HANDLE),
    }
}

/// One that is already finished, and what is known of it.
unsafe fn finished<'a>(handle: u64) -> Done<(&'a Stored, &'a Pair)> {
    // SAFETY: the caller guarantees it.
    let key: &Stored = unsafe { key(handle)? };
    let pair = key.pair.as_ref().filter(|_| key.is_finished);
    Ok((key, pair.ok_or(error::BAD_KEY_STATE)?))
}

unsafe fn pair<'a>(handle: u64) -> Done<&'a Pair> {
    // SAFETY: the caller guarantees it.
    unsafe { finished(handle) }.map(|(_, pair)| pair)
}

unsafe fn give_bytes(data: &[u8], target: *mut u8, room: u32, size: *mut u32) -> Done {
    if size.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe { deliver(data, target, room, size) }.map_err(code)
}

/// The algorithms that are for keys of two parts.
fn algorithms() -> impl Iterator<Item = (&'static str, Algorithm)> {
    let all = ALGORITHMS.into_iter();
    all.filter(|(name, algorithm)| match algorithm {
        Algorithm::Rsa { .. } => *name == "RSA",
        Algorithm::Curve(size) | Algorithm::Exchange(size) => *size != 0,
        _ => false,
    })
}

fn algorithm_named(name: &[u16]) -> Option<(&'static str, Algorithm)> {
    algorithms().find(|(known, _)| same(name, known))
}

// --- Providers ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptOpenStorageProvider(
    target: *mut u64,
    name: *const u16,
    _flags: u32,
) -> Code {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        let name = wide(name);
        if WITH_DEVICE.iter().any(|known| same(name, known)) {
            return error::DEVICE_NOT_READY;
        }
        if !name.is_empty() && !same(name, PROVIDER) {
            return error::NO_PROVIDER;
        }
        *target = hand_over(Thing::Provider);
    }
    OK
}

/// A single block, which is released with `NCryptFreeBuffer`.
fn block(data: &[u8]) -> *mut u8 {
    // SAFETY: the block has the size of the data.
    unsafe {
        let block = LocalAlloc(0, data.len()) as *mut u8;
        if !block.is_null() {
            block.copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        block
    }
}

/// `NCryptAlgorithmName` and `NCryptProviderName`: a text and up to three numbers.
struct Named {
    name: &'static str,
    numbers: [u32; 3],
}

/// `count` is how many of the numbers there are.
fn block_of(names: &[Named], count: usize) -> *mut u8 {
    // A null comment goes where the numbers do, if there are none.
    let size = 8 + (count * 4).next_multiple_of(8);
    let mut data = alloc::vec![0; names.len() * size];
    let mut places = Vec::new();
    for (at, named) in names.iter().enumerate() {
        places.push((at * size, data.len()));
        data.extend(text(named.name));
        let numbers = numbers(&named.numbers[..count]);
        data[at * size + 8..][..numbers.len()].copy_from_slice(&numbers);
    }
    let start = block(&data);
    if !start.is_null() {
        for (from, to) in places {
            // SAFETY: both places are inside the block.
            unsafe {
                start
                    .add(from)
                    .cast::<*mut u8>()
                    .write_unaligned(start.add(to))
            };
        }
    }
    start
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptEnumStorageProviders(
    count: *mut u32,
    target: *mut *mut u8,
    _flags: u32,
) -> Code {
    if count.is_null() || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let only = Named {
        name: PROVIDER,
        numbers: [0; 3],
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        *count = 1;
        *target = block_of(&[only], 2);
    }
    OK
}

/// `NCRYPT_*_OPERATION` of each algorithm.
fn operations(algorithm: Algorithm) -> (u32, u32) {
    const ENCRYPT: u32 = 4;
    const AGREE: u32 = 8;
    const SIGN: u32 = 16;
    // And its class, which is the number of the interface.
    match algorithm {
        Algorithm::Rsa { .. } => (3, ENCRYPT | SIGN),
        Algorithm::Exchange(_) => (4, AGREE),
        _ => (5, SIGN),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptEnumAlgorithms(
    handle: u64,
    wanted: u32,
    count: *mut u32,
    target: *mut *mut u8,
    _flags: u32,
) -> Code {
    if count.is_null() || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if let Err(error) = provider(handle) {
            return error;
        }
        let found: Vec<Named> = algorithms()
            .map(|(name, algorithm)| (name, operations(algorithm)))
            .filter(|(_, (_, operations))| wanted == 0 || operations & wanted != 0)
            .map(|(name, (class, operations))| Named {
                name,
                numbers: [class, operations, 0],
            })
            .collect();
        *count = found.len() as u32;
        *target = block_of(&found, 3);
    }
    OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptIsAlgSupported(
    handle: u64,
    name: *const u16,
    _flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    unsafe {
        match provider(handle) {
            Ok(()) if algorithm_named(wide(name)).is_some() => OK,
            Ok(()) => error::NOT_SUPPORTED,
            Err(error) => error,
        }
    }
}

/// One at a time. `place` remembers which one is next, and is released with `NCryptFreeBuffer`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptEnumKeys(
    handle: u64,
    _scope: *const u16,
    target: *mut *mut u8,
    place: *mut *mut u8,
    flags: u32,
) -> Code {
    if target.is_null() || place.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = ptr::null_mut();
        if let Err(error) = provider(handle) {
            return error;
        }
        if (*place).is_null() {
            *place = block(&0u64.to_le_bytes());
        }
        let Some(next) = (*place).cast::<u64>().as_mut() else {
            return error::FAILED;
        };
        let Some(found) = keeper::all(flags & MACHINE != 0)
            .into_iter()
            .nth(*next as usize)
        else {
            return error::NO_MORE_ITEMS;
        };
        *next += 1;
        // `NCryptKeyName`: the name, the algorithm, which of the old two and the options.
        let mut layout = Layout::default();
        let at = layout.reserve(24);
        layout.wide(at, &found.name);
        layout.wide(at + 8, &found.algorithm);
        layout.number(at + 20, flags & MACHINE);
        let size = layout.size();
        let start = LocalAlloc(0, size);
        if start.is_null() {
            return error::FAILED;
        }
        start.copy_from_nonoverlapping(layout.place(start).as_ptr(), size);
        *target = start;
    }
    OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptFreeBuffer(buffer: *mut u8) -> Code {
    // SAFETY: the caller guarantees that it is from `block`, or null.
    unsafe { LocalFree(buffer.cast()) };
    OK
}

unsafe fn free(handle: u64) -> Code {
    // SAFETY: the caller guarantees that nobody else is using it.
    unsafe {
        if let Err(error) = find(handle) {
            return error;
        }
        let mut handle = Box::from_raw(handle as *mut Handle);
        handle.mark = 0;
        if let Thing::Secret(secret) = handle.thing {
            agree::BCryptDestroySecret(secret);
        }
    }
    OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptFreeObject(handle: u64) -> Code {
    // SAFETY: the caller guarantees it.
    unsafe { free(handle) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptIsKeyHandle(handle: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { key(handle) }.is_ok() as i32
}

// --- Keys ---

/// It is of the machine and not of the user.
const MACHINE: u32 = 0x20;
const OVERWRITE: u32 = 0x80;

/// Where a key with that name goes. Without a name, nowhere.
fn place_of(name: &[u16], flags: u32) -> Option<Place> {
    (!name.is_empty()).then(|| Place {
        name: String::from_utf16_lossy(name),
        of_machine: flags & MACHINE != 0,
    })
}

/// Opens one that is kept. The program releases it with `NCryptFreeObject`.
pub fn open_saved(name: &str, of_machine: bool) -> Done<u64> {
    let place = Place {
        name: name.into(),
        of_machine,
    };
    let saved = keeper::open(&place)?;
    let mut algorithms = algorithms();
    let known = algorithms.find(|(known, _)| *known == saved.algorithm);
    let (name, algorithm) = known.ok_or(error::BAD_DATA)?;
    Ok(hand_over(Thing::Key(Stored {
        is_finished: true,
        place: Some((place, false)),
        algorithm,
        name,
        bits: bits(&saved.pair),
        exports: saved.exports,
        uses: saved.uses,
        asks: saved.asks,
        about: String::new(),
        pair: Some(saved.pair),
    })))
}

/// A new RSA key, which is kept with that name.
pub fn make_rsa(name: &str, of_machine: bool) -> Done<u64> {
    const BITS: u32 = 2048;
    let pair = Pair::new_rsa(BITS, true).map_err(code)?;
    bring(pair, Some(name), of_machine, &Terms::default())
}

/// What it is called and whether it is of the machine, if it is kept.
pub unsafe fn place(handle: u64) -> Option<(String, bool)> {
    // SAFETY: the caller guarantees it.
    let key = unsafe { key(handle) }.ok()?;
    let (place, _) = key.place.as_ref()?;
    Some((place.name.clone(), place.of_machine))
}

/// The public part of a key.
pub unsafe fn public_of(handle: u64) -> Done<Pair> {
    // SAFETY: the caller guarantees it.
    Ok(unsafe { pair(handle)? }.public())
}

/// What the functions that sign and decrypt messages use.
pub unsafe fn sign_with(handle: u64, hash: &[u8], padding: &Padding, flags: u32) -> Done<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe { finished(handle)? }.0.sign(hash, padding, flags)
}

pub unsafe fn decrypt_with(
    handle: u64,
    data: &[u8],
    padding: &Padding,
    flags: u32,
) -> Done<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe { finished(handle)? }.0.decrypt(data, padding, flags)
}

/// Whatever the key says that it is for.
pub unsafe fn agree_with(handle: u64, other: &Pair, flags: u32) -> Done<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    unsafe { finished(handle)? }.0.agree(other, flags)
}

fn bits(pair: &Pair) -> u32 {
    let name: Vec<u16> = "KeyLength".encode_utf16().collect();
    let bits = pair.property(&name).and_then(|bits| bits.try_into().ok());
    bits.map_or(0, u32::from_le_bytes)
}

fn algorithm_of(pair: &Pair) -> Option<(&'static str, Algorithm)> {
    let name: Vec<u16> = "AlgorithmName".encode_utf16().collect();
    let name = pair.property(&name)?;
    algorithms().find(|(known, _)| text(known) == name)
}

/// How a key that comes from somewhere else can be used.
#[derive(Default)]
pub struct Terms {
    pub exports: u32,
    pub asks: bool,
    pub about: String,
}

/// With `name`, it is kept.
pub fn bring(pair: Pair, name: Option<&str>, of_machine: bool, terms: &Terms) -> Done<u64> {
    let (known, algorithm) = algorithm_of(&pair).ok_or(error::NOT_SUPPORTED)?;
    let mut key = Stored {
        is_finished: false,
        place: name.map(|name| {
            let name = name.into();
            (Place { name, of_machine }, false)
        }),
        algorithm,
        name: known,
        bits: bits(&pair),
        exports: terms.exports,
        uses: ALL_USES,
        asks: terms.asks,
        about: terms.about.clone(),
        pair: Some(pair),
    };
    key.finish()?;
    Ok(hand_over(Thing::Key(key)))
}

/// Its private part, for a file with a password. Only if it can leave.
pub unsafe fn take_out(handle: u64) -> Done<Vec<u8>> {
    // SAFETY: the caller guarantees it.
    let (key, _) = unsafe { finished(handle)? };
    if key.exports & (ALLOW_EXPORT | ALLOW_PLAIN_EXPORT) == 0 {
        return Err(error::BAD_KEY_STATE);
    }
    key.private(0)
}

/// The one kept that goes with a public one, and whether it is of the machine.
pub fn find_saved(public: &Pair) -> Option<(String, bool)> {
    let mut all = [false, true].into_iter().flat_map(|machine| {
        keeper::all(machine)
            .into_iter()
            .map(move |one| (one, machine))
    });
    let (found, machine) = all.find(|(one, _)| one.pair.is_of(public))?;
    Some((found.name, machine))
}

impl Stored {
    fn pair(&self) -> Done<&Pair> {
        self.pair.as_ref().ok_or(error::BAD_KEY_STATE)
    }

    /// Where the guardian has it, if it does.
    fn kept(&self) -> Option<&Place> {
        let (place, _) = self.place.as_ref().filter(|_| self.is_finished)?;
        Some(place)
    }

    fn sign(&self, hash: &[u8], padding: &Padding, flags: u32) -> Done<Vec<u8>> {
        match self.kept() {
            Some(place) => keeper::sign(place, hash, padding, flags),
            None => self.pair()?.sign(hash, padding).map_err(code),
        }
    }

    fn decrypt(&self, data: &[u8], padding: &Padding, flags: u32) -> Done<Vec<u8>> {
        match self.kept() {
            Some(place) => keeper::decrypt(place, data, padding, flags),
            None => self.pair()?.decrypt(data, padding).map_err(code),
        }
    }

    fn agree(&self, other: &Pair, flags: u32) -> Done<Vec<u8>> {
        match self.kept() {
            Some(place) => keeper::agree(place, other, flags),
            None => self.pair()?.shared(other).map_err(code),
        }
    }

    /// The private part, as in PKCS #8. Whether it can leave has already been checked.
    fn private(&self, flags: u32) -> Done<Vec<u8>> {
        match self.kept() {
            Some(place) => keeper::export(place, flags),
            None => self.pair()?.to_pkcs8().map_err(code),
        }
    }

    /// From now on it can be used, and it is kept if it has a name.
    fn finish(&mut self) -> Done {
        if let (Some((place, replaces)), Some(pair)) = (&self.place, &self.pair) {
            let new = New {
                algorithm: self.name,
                exports: self.exports,
                uses: self.uses,
                about: &self.about,
                asks: self.asks,
                key: &pair.to_pkcs8().map_err(code)?,
            };
            keeper::save(place, &new, *replaces)?;
            self.pair = Some(pair.public());
        }
        self.is_finished = true;
        Ok(())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptOpenKey(
    handle: u64,
    target: *mut u64,
    name: *const u16,
    _kind: u32,
    flags: u32,
) -> Code {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        *target = 0;
        provider(handle).and_then(|()| {
            let place = place_of(wide(name), flags).ok_or(error::INVALID_PARAMETER)?;
            *target = open_saved(&place.name, place.of_machine)?;
            Ok(())
        })
    })
}

/// It is kept when it is finished. Without a name, it only lasts as long as the program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptCreatePersistedKey(
    handle: u64,
    target: *mut u64,
    algorithm: *const u16,
    name: *const u16,
    _kind: u32,
    flags: u32,
) -> Code {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        if let Err(error) = provider(handle) {
            return error;
        }
        let Some((known, algorithm)) = algorithm_named(wide(algorithm)) else {
            return error::NOT_SUPPORTED;
        };
        let place = place_of(wide(name), flags);
        let replaces = flags & OVERWRITE != 0;
        if !replaces
            && place
                .as_ref()
                .is_some_and(|place| keeper::open(place).is_ok())
        {
            return error::EXISTS;
        }
        let bits = match algorithm {
            Algorithm::Curve(size) | Algorithm::Exchange(size) => curve_bits(size),
            _ => 2048,
        };
        *target = hand_over(Thing::Key(Stored {
            is_finished: false,
            place: place.map(|place| (place, replaces)),
            algorithm,
            name: known,
            bits,
            exports: 0,
            uses: ALL_USES,
            asks: false,
            about: String::new(),
            pair: None,
        }));
    }
    OK
}

const ALL_USES: u32 = 0x00FF_FFFF;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptFinalizeKey(handle: u64, _flags: u32) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe { key(handle) }.and_then(|key| {
        if key.is_finished {
            return Err(error::BAD_KEY_STATE);
        }
        // One brought from elsewhere already has it.
        if key.pair.is_some() {
            return key.finish();
        }
        let made = match key.algorithm {
            Algorithm::Rsa { can_encrypt } => Pair::new_rsa(key.bits, can_encrypt),
            Algorithm::Exchange(size) => Pair::new_curve(size, 0, true),
            Algorithm::Curve(size) => Pair::new_curve(size, 0, false),
            _ => Err(super::NOT_SUPPORTED),
        };
        key.pair = Some(made.map_err(code)?);
        key.finish()
    }))
}

/// If it is kept, it is no longer there.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptDeleteKey(handle: u64, flags: u32) -> Code {
    // SAFETY: the caller guarantees it.
    unsafe {
        match key(handle) {
            Ok(key) => match key.kept().map(|place| keeper::delete(place, flags)) {
                Some(Err(error)) => error,
                _ => free(handle),
            },
            Err(error) => error,
        }
    }
}

const ALLOW_EXPORT: u32 = 1;
const ALLOW_PLAIN_EXPORT: u32 = 2;

const PKCS8: &str = "PKCS8_PRIVATEKEY";
/// `NCRYPTBUFFER_PKCS_SECRET`: the password of what comes in or goes out.
const PASSWORD: u32 = 46;

/// Texts come with their null.
fn text_of(units: &[u8]) -> String {
    let (units, _) = units.as_chunks();
    let units = units.iter().map(|&unit| u16::from_le_bytes(unit));
    let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
    String::from_utf16_lossy(&units)
}

/// Imported keys say in their first bytes whether they are for signing or for agreeing.
fn import(kind: &[u16], blob: &[u8]) -> Result<Pair> {
    if same(kind, "ECCPUBLICBLOB") || same(kind, "ECCPRIVATEBLOB") {
        let exchanges = blob.starts_with(b"ECK");
        return Pair::import_curve(kind, blob, 0, exchanges);
    }
    Pair::import_rsa(kind, blob, true)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptImportKey(
    handle: u64,
    import_key: u64,
    kind: *const u16,
    parameters: *const Parameters,
    target: *mut u64,
    blob: *const u8,
    size: u32,
    flags: u32,
) -> Code {
    /// `NCRYPTBUFFER_PKCS_KEY_NAME`: under what name to keep it.
    const NAME: u32 = 45;
    const DO_NOT_FINALIZE: u32 = 0x400;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        *target = 0;
        provider(handle).and_then(|()| {
            // Encrypted with another key.
            if import_key != 0 {
                return Err(error::NOT_SUPPORTED);
            }
            let find = |kind| parameters.as_ref()?.find(kind);
            let (kind, blob) = (wide(kind), bytes(blob, size));
            let pair = match (same(kind, PKCS8), find(PASSWORD)) {
                (true, Some(password)) => {
                    let plain = pfx::open_key(blob, &text_of(password));
                    Pair::from_pkcs8(&plain.ok_or(error::BAD_DATA)?, false)
                }
                (true, None) => Pair::from_pkcs8(blob, false),
                _ => import(kind, blob),
            };
            let pair = pair.map_err(code)?;
            let (name, algorithm) = algorithm_of(&pair).ok_or(error::NOT_SUPPORTED)?;
            let place = place_of(
                &find(NAME).map_or(Vec::new(), |name| {
                    text_of(name).encode_utf16().collect::<Vec<_>>()
                }),
                flags,
            );
            if place.is_some() && !pair.has_private() {
                return Err(error::NOT_SUPPORTED);
            }
            let mut key = Stored {
                is_finished: false,
                place: place.map(|place| (place, flags & OVERWRITE != 0)),
                algorithm,
                name,
                bits: bits(&pair),
                exports: 0,
                uses: ALL_USES,
                asks: false,
                about: String::new(),
                pair: Some(pair),
            };
            if flags & DO_NOT_FINALIZE == 0 {
                key.finish()?;
            }
            *target = hand_over(Thing::Key(key));
            Ok(())
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptExportKey(
    handle: u64,
    export_key: u64,
    kind: *const u16,
    parameters: *const Parameters,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        finished(handle).and_then(|(key, pair)| {
            let kind = wide(kind);
            let password = parameters.as_ref().and_then(|all| all.find(PASSWORD));
            if export_key != 0 {
                return Err(error::NOT_SUPPORTED);
            }
            if same(kind, PKCS8)
                && let Some(password) = password
            {
                if key.exports & (ALLOW_EXPORT | ALLOW_PLAIN_EXPORT) == 0 {
                    return Err(error::PERMISSION);
                }
                let plain = key.private(flags)?;
                // With what is safe today, whatever is asked for: it says itself what it is.
                let whole = pfx::close_key(&plain, &text_of(password));
                return give_bytes(&whole, target, room, size);
            }
            let is_private = [
                PKCS8,
                "RSAPRIVATEBLOB",
                "RSAFULLPRIVATEBLOB",
                "ECCPRIVATEBLOB",
            ]
            .iter()
            .any(|known| same(kind, known));
            if is_private && key.exports & ALLOW_PLAIN_EXPORT == 0 {
                return Err(error::PERMISSION);
            }
            let blob = match (is_private, same(kind, PKCS8)) {
                (_, true) => key.private(flags)?,
                (true, _) => {
                    let whole = Pair::from_pkcs8(&key.private(flags)?, pair.exchanges());
                    whole.and_then(|pair| pair.export(kind)).map_err(code)?
                }
                _ => pair.export(kind).map_err(code)?,
            };
            give_bytes(&blob, target, room, size)
        })
    })
}

// --- Properties ---

fn property(thing: &Thing, name: &[u16]) -> Option<Vec<u8>> {
    const IN_SOFTWARE: u32 = 2;
    let is = |known: &str| same(name, known);
    if is("Impl Type") {
        return Some(numbers(&[IN_SOFTWARE]));
    }
    match thing {
        Thing::Provider if is("Name") => Some(text(PROVIDER)),
        Thing::Provider if is("Version") => Some(numbers(&[0x1_0000])),
        Thing::Key(key) => Some(match () {
            _ if is("Algorithm Name") => text(key.name),
            _ if is("Algorithm Group") => text(match key.algorithm {
                Algorithm::Rsa { .. } => "RSA",
                Algorithm::Exchange(_) => "ECDH",
                _ => "ECDSA",
            }),
            _ if is("Length") => numbers(&[key.bits]),
            _ if is("Export Policy") => numbers(&[key.exports]),
            _ if is("Key Usage") => numbers(&[key.uses]),
            // Its texts are for the window, which has its own.
            _ if is("UI Policy") => {
                let first = numbers(&[1, key.asks as u32]);
                [&first[..], &[0; 24]].concat()
            }
            _ if is("Key Type") => {
                let of_machine = key.place.as_ref().is_some_and(|one| one.0.of_machine);
                numbers(&[if of_machine { MACHINE } else { 0 }])
            }
            _ if is("Name") => text(&key.place.as_ref()?.0.name),
            _ if is("Unique Name") => text(&key.place.as_ref()?.0.file()),
            _ if is("Block Length") => numbers(&[key.bits.div_ceil(8)]),
            _ if is("SignatureLength") => numbers(&[key.pair.as_ref()?.empty().len() as u32]),
            // For whoever does not know it yet.
            _ if is("Provider Handle") => hand_over(Thing::Provider).to_le_bytes().to_vec(),
            _ => return None,
        }),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptGetProperty(
    handle: u64,
    name: *const u16,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    _flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        find(handle).and_then(|thing| {
            let name = wide(name);
            // It gives a new handle: only if it is going to be picked up.
            if same(name, "Provider Handle") && (target.is_null() || room < 8) {
                return match thing {
                    Thing::Key(_) => give_bytes(&[0; 8], target, room, size),
                    _ => Err(error::NOT_SUPPORTED),
                };
            }
            let value = property(thing, name).ok_or(error::NOT_SUPPORTED)?;
            give_bytes(&value, target, room, size)
        })
    })
}

/// `NCRYPT_UI_POLICY`: whether the user is asked each time, and what they are told.
unsafe fn set_policy(key: &mut Stored, value: *const u8, size: u32) -> Done {
    #[repr(C)]
    struct Policy {
        version: u32,
        flags: u32,
        title: *const u16,
        name: *const u16,
        description: *const u16,
    }
    const PROTECT: u32 = 1;
    if value.is_null() || (size as usize) < size_of::<Policy>() {
        return Err(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it, and that it is aligned.
    let policy = unsafe { &*value.cast::<Policy>() };
    if key.is_finished {
        return Err(error::BAD_KEY_STATE);
    }
    // The other one also wants a password for each key.
    if policy.version != 1 || policy.flags & !PROTECT != 0 {
        return Err(error::NOT_SUPPORTED);
    }
    key.asks = policy.flags & PROTECT != 0;
    // SAFETY: the caller guarantees it.
    key.about = String::from_utf16_lossy(unsafe { wide(policy.name) });
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptSetProperty(
    handle: u64,
    name: *const u16,
    value: *const u8,
    size: u32,
    _flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        key(handle).and_then(|key| {
            let name = wide(name);
            if same(name, "UI Policy") {
                return set_policy(key, value, size);
            }
            let number = bytes(value, size).first_chunk().copied();
            let number = number.map(u32::from_le_bytes);
            let number = number.ok_or(error::INVALID_PARAMETER)?;
            let is_new = !key.is_finished;
            match () {
                _ if same(name, "Length") && key.pair.is_none() => {
                    // Curves have only one.
                    let accepts = match key.algorithm {
                        Algorithm::Rsa { .. } => {
                            (512..=16384).contains(&number) && number.is_multiple_of(64)
                        }
                        _ => number == key.bits,
                    };
                    if !accepts {
                        return Err(error::NOT_SUPPORTED);
                    }
                    key.bits = number;
                }
                // An imported one can also be made so that it comes out; one made here, before.
                _ if same(name, "Export Policy") && (is_new || number == 0) => {
                    key.exports = number & (ALLOW_EXPORT | ALLOW_PLAIN_EXPORT);
                }
                _ if same(name, "Key Usage") && is_new => key.uses = number,
                _ if same(name, "Length") || same(name, "Export Policy") => {
                    return Err(error::BAD_KEY_STATE);
                }
                _ => return Err(error::NOT_SUPPORTED),
            }
            Ok(())
        })
    })
}

// --- Using them ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptSignHash(
    handle: u64,
    padding: *const u8,
    hash: *const u8,
    hash_size: u32,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        finished(handle).and_then(|(key, pair)| {
            if target.is_null() {
                return give_bytes(&pair.empty(), target, room, size);
            }
            let padding = Padding::read(padding, flags).map_err(code)?;
            let signature = key.sign(bytes(hash, hash_size), &padding, flags)?;
            give_bytes(&signature, target, room, size)
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptVerifySignature(
    handle: u64,
    padding: *const u8,
    hash: *const u8,
    hash_size: u32,
    signature: *const u8,
    size: u32,
    flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        pair(handle).and_then(|pair| {
            let padding = Padding::read(padding, flags).map_err(code)?;
            let (hash, signature) = (bytes(hash, hash_size), bytes(signature, size));
            pair.verify(hash, signature, &padding).map_err(code)
        })
    })
}

unsafe fn crypt(
    handle: u64,
    data: &[u8],
    padding: *const u8,
    (target, room, size): (*mut u8, u32, *mut u32),
    flags: u32,
    encrypts: bool,
) -> Code {
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        finished(handle).and_then(|(key, pair)| {
            // The user is not asked only to say how much it takes up.
            if target.is_null() && (encrypts || key.kept().is_some()) {
                return give_bytes(&pair.empty(), target, room, size);
            }
            let padding = Padding::read(padding, flags).map_err(code)?;
            let result = match encrypts {
                true => pair.crypt(data, &padding, true).map_err(code)?,
                false => key.decrypt(data, &padding, flags)?,
            };
            give_bytes(&result, target, room, size)
        })
    })
}

macro_rules! crypts {
    ($($name:ident: $encrypts:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            handle: u64,
            data: *const u8,
            data_size: u32,
            padding: *const u8,
            target: *mut u8,
            room: u32,
            size: *mut u32,
            flags: u32,
        ) -> Code {
            // SAFETY: the caller guarantees it.
            unsafe {
                let output = (target, room, size);
                crypt(handle, bytes(data, data_size), padding, output, flags, $encrypts)
            }
        }
    )* };
}

crypts! {
    NCryptEncrypt: true;
    NCryptDecrypt: false;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptSecretAgreement(
    private: u64,
    public: u64,
    target: *mut u64,
    flags: u32,
) -> Code {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    answer(unsafe {
        *target = 0;
        finished(private).and_then(|(key, own)| {
            let other = pair(public)?;
            // Not those that are for signing.
            if !own.exchanges() || !other.exchanges() {
                return Err(error::NOT_SUPPORTED);
            }
            let agreed = key.agree(other, flags)?;
            *target = hand_over(Thing::Secret(give(Object::Agreed(agreed))));
            Ok(())
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NCryptDeriveKey(
    secret: u64,
    kind: *const u16,
    parameters: *const Parameters,
    target: *mut u8,
    room: u32,
    size: *mut u32,
    flags: u32,
) -> Code {
    // SAFETY: the caller guarantees it.
    unsafe {
        match find(secret) {
            Ok(Thing::Secret(secret)) => code(agree::BCryptDeriveKey(
                *secret, kind, parameters, target, room, size, flags,
            )),
            Ok(_) => error::INVALID_HANDLE,
            Err(error) => error,
        }
    }
}

/// From the keys of the older functions (`CryptAcquireContext`), or proving that one comes from a
/// TPM.
macro_rules! not_supported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Code {
            error::NOT_SUPPORTED
        }
    )* };
}

not_supported! { NCryptTranslateHandle NCryptCreateClaim NCryptVerifyClaim
NCryptNotifyChangeKey NCryptKeyDerivation }
