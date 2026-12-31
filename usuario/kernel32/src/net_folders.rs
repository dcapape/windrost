//! The shared folders of `netapi32`: those of this computer and those that it uses of others.
//! `lanman.exe` does the work, in its two services; `shares.rs` has the ones of `mpr`.

use crate::error;
use crate::memory::LocalAlloc;
use crate::service::{self, Parts, Reader, Result};
use crate::services::is_this;
use crate::text::wide;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::WINDOWS_VERSION;
use comun::redirector::{SERVER_PIPE, WORKSTATION_PIPE, server, workstation};
use core::{ptr, slice};

const INVALID_LEVEL: u32 = 124;
const NO_NETWORK: u32 = 1222;
const NOT_CONNECTED: u32 = 2250;
const SHARE_NOT_FOUND: u32 = 2310;
const SERVER_NOT_STARTED: u32 = 2114;

/// Asks a service. Asking about it wakes up whoever opens the services, if nobody had yet: then
/// it is waited for a while.
fn ask(pipe: &str, name: &str, stopped: u32, what: u64, parts: Parts) -> Result<Vec<u8>> {
    const FEW: u32 = 5;
    const SOME: u32 = 100;
    const TIMES: u32 = 20;
    let request = Parts::default().number(what);
    let request = Parts([request.0, parts.0].concat());
    let try_it = |tries| service::ask_soon(pipe, tries, Parts(request.0.clone()));
    let mut answer = try_it(FEW);
    for _ in 0..TIMES {
        if !matches!(answer, Err(error::TIMEOUT)) {
            return answer;
        }
        if crate::services::is_stopped(name) {
            break;
        }
        answer = try_it(SOME);
    }
    answer.map_err(|error| match error {
        error::TIMEOUT => stopped,
        error => error,
    })
}

pub fn ask_workstation(what: u64, parts: Parts) -> Result<Vec<u8>> {
    ask(
        WORKSTATION_PIPE,
        "LanmanWorkstation",
        NO_NETWORK,
        what,
        parts,
    )
}

/// Whether the user has a password for the others: Windows has no function for it.
#[unsafe(no_mangle)]
pub extern "system" fn MiosHasNetworkPassword(has_one: *mut u32) -> u32 {
    let user = own_or(&[]);
    let answer = ask_server(server::HAS_PASSWORD, Parts::default().text(&user));
    code(answer.and_then(|answer| {
        let number = Reader(&answer).number()? as u32;
        // SAFETY: the caller guarantees it.
        unsafe { *has_one = number };
        Ok(())
    }))
}

fn ask_server(what: u64, parts: Parts) -> Result<Vec<u8>> {
    ask(SERVER_PIPE, "LanmanServer", SERVER_NOT_STARTED, what, parts)
}

/// Something that is connected.
pub struct Use {
    /// `Z:`, or nothing.
    pub local: Vec<u16>,
    pub remote: Vec<u16>,
    pub user: Vec<u16>,
    pub state: u32,
    pub is_remembered: bool,
    pub times: u32,
}

pub fn uses() -> Result<Vec<Use>> {
    let answer = ask_workstation(workstation::LIST, Parts::default())?;
    let (mut reader, mut all) = (Reader(&answer), Vec::new());
    while !reader.0.is_empty() {
        all.push(Use {
            local: reader.text()?,
            remote: reader.text()?,
            user: reader.text()?,
            state: reader.number()? as u32,
            is_remembered: reader.number()? != 0,
            times: reader.number()? as u32,
        });
    }
    Ok(all)
}

pub fn same(one: &[u16], other: &[u16]) -> bool {
    String::from_utf16_lossy(one).to_lowercase() == String::from_utf16_lossy(other).to_lowercase()
}

/// Connects something. Without a user, with the one that there already is for that computer.
pub fn connect(
    local: &[u16],
    remote: &[u16],
    account: Option<(&[u16], &[u16])>,
    options: u32,
) -> Result<Vec<u16>> {
    let request = Parts::default().text(local).text(remote);
    let request = match account {
        Some((user, password)) => request.number(1).text(user).text(password),
        None => request.number(0),
    };
    let answer = ask_workstation(workstation::ADD, request.number(options.into()))?;
    Reader(&answer).text()
}

pub fn disconnect(name: &[u16], force: bool, forgets: bool) -> Result {
    let request = Parts::default().text(name);
    let request = request.number(force.into()).number(forgets.into());
    ask_workstation(workstation::CANCEL, request).map(drop)
}

/// What another computer shares: name, kind and comment.
pub fn shares_of(computer: &[u16]) -> Result<Vec<(Vec<u16>, u32, Vec<u16>)>> {
    let start = computer.iter().take_while(|&&unit| unit == b'\\' as u16);
    let name = &computer[start.count()..];
    let answer = ask_workstation(workstation::SHARES, Parts::default().text(name))?;
    let (mut reader, mut all) = (Reader(&answer), Vec::new());
    while !reader.0.is_empty() {
        all.push((reader.text()?, reader.number()? as u32, reader.text()?));
    }
    Ok(all)
}

// --- Structures with texts after them ---

/// One or more structures, one after another, and what their pointers point to.
#[derive(Default)]
pub struct Table {
    fixed: Vec<u8>,
    rest: Vec<u8>,
    /// Where each pointer is, and what it points to inside the rest.
    pointers: Vec<(usize, usize)>,
}

impl Table {
    pub fn number(&mut self, number: u32) {
        self.fixed.extend(number.to_le_bytes());
    }

    fn align(&mut self) {
        self.fixed.resize(self.fixed.len().next_multiple_of(8), 0);
    }

    /// The pointers are aligned to their size, as in C.
    pub fn text(&mut self, text: Option<&[u16]>, is_ansi: bool) {
        let Some(text) = text else {
            return self.data(&[]);
        };
        let data: Vec<u8> = match is_ansi {
            true => crate::services::to_ansi(text)
                .into_iter()
                .chain([0])
                .collect(),
            false => text
                .iter()
                .chain(&[0])
                .flat_map(|unit| unit.to_le_bytes())
                .collect(),
        };
        self.data(&data);
    }

    /// Nothing is a null pointer.
    pub fn data(&mut self, data: &[u8]) {
        self.align();
        if !data.is_empty() {
            self.rest.resize(self.rest.len().next_multiple_of(4), 0);
            self.pointers.push((self.fixed.len(), self.rest.len()));
            self.rest.extend(data);
        }
        self.fixed.extend([0; 8]);
    }

    /// The end of one of them.
    pub fn end(&mut self) {
        self.align();
    }

    pub fn size(&self) -> usize {
        self.fixed.len() + self.rest.len()
    }

    /// # Safety
    ///
    /// There has to be room for all of its size.
    pub unsafe fn write(mut self, target: *mut u8) {
        for (at, to) in self.pointers {
            let address = target as u64 + (self.fixed.len() + to) as u64;
            self.fixed[at..at + 8].copy_from_slice(&address.to_le_bytes());
        }
        // SAFETY: the caller guarantees it.
        unsafe {
            target.copy_from_nonoverlapping(self.fixed.as_ptr(), self.fixed.len());
            let rest = target.add(self.fixed.len());
            rest.copy_from_nonoverlapping(self.rest.as_ptr(), self.rest.len());
        }
    }

    /// In a block that is freed with `NetApiBufferFree`.
    unsafe fn give(self, target: *mut *mut u8) -> Result {
        let block = LocalAlloc(0, self.size().max(1));
        if block.is_null() {
            return Err(error::NOT_ENOUGH_MEMORY);
        }
        // SAFETY: the block is of that size, and the caller guarantees the target.
        unsafe {
            self.write(block);
            *target = block;
        }
        Ok(())
    }
}

fn code(result: Result) -> u32 {
    result.err().unwrap_or(0)
}

/// A field of a structure that the program gives.
unsafe fn field<T: Copy>(block: *const u8, at: usize) -> T {
    // SAFETY: the caller guarantees it.
    unsafe { block.add(at).cast::<T>().read_unaligned() }
}

unsafe fn text_field<'a>(block: *const u8, at: usize) -> &'a [u16] {
    let text: *const u16 = unsafe { field(block, at) };
    match text.is_null() {
        true => &[],
        // SAFETY: the caller guarantees it.
        false => unsafe { wide(text) },
    }
}

unsafe fn optional_text<'a>(text: *const u16) -> &'a [u16] {
    match text.is_null() {
        true => &[],
        // SAFETY: the caller guarantees it.
        false => unsafe { wide(text) },
    }
}

/// Several, with how many there are.
unsafe fn give_all(
    table: Table,
    count: usize,
    target: *mut *mut u8,
    counts: [*mut u32; 2],
    resume: *mut u32,
) -> Result {
    // SAFETY: the caller guarantees it.
    unsafe {
        table.give(target)?;
        for one in counts.into_iter().filter(|one| !one.is_null()) {
            *one = count as u32;
        }
        if !resume.is_null() {
            *resume = 0;
        }
    }
    Ok(())
}

// --- What is used of others ---

const DISK: u32 = 0;
const PIPES: u32 = 3;
const ANY: u32 = u32::MAX;

fn is_pipes(remote: &[u16]) -> bool {
    let end = remote.len().saturating_sub(5);
    same(&remote[end..], &[92, 73, 80, 67, 36])
}

/// `USE_INFO_0`, `USE_INFO_1` and `USE_INFO_2`.
fn put_use(table: &mut Table, level: u32, one: &Use) {
    let split = one.user.iter().position(|&unit| unit == b'\\' as u16);
    let (domain, user) = match split {
        Some(at) => (&one.user[..at], &one.user[at + 1..]),
        None => (&[][..], &one.user[..]),
    };
    table.text(Some(&one.local), false);
    table.text(Some(&one.remote), false);
    if level > 0 {
        table.data(&[]);
        table.number(one.state);
        table.number(if is_pipes(&one.remote) { PIPES } else { DISK });
        table.number(one.times);
        table.number(one.times);
    }
    if level > 1 {
        table.text(Some(user), false);
        table.text(Some(domain), false);
    }
    table.end();
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUseEnum(
    _server: *const u16,
    level: u32,
    target: *mut *mut u8,
    _preferred: u32,
    read: *mut u32,
    total: *mut u32,
    resume: *mut u32,
) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    if level > 2 {
        return INVALID_LEVEL;
    }
    code(uses().and_then(|all| {
        let mut table = Table::default();
        all.iter().for_each(|one| put_use(&mut table, level, one));
        // SAFETY: the caller guarantees it.
        unsafe { give_all(table, all.len(), target, [read, total], resume) }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUseGetInfo(
    _server: *const u16,
    name: *const u16,
    level: u32,
    target: *mut *mut u8,
) -> u32 {
    if target.is_null() || name.is_null() {
        return error::INVALID_PARAMETER;
    }
    if level > 2 {
        return INVALID_LEVEL;
    }
    // SAFETY: the caller guarantees it.
    let name = unsafe { wide(name) };
    code(uses().and_then(|all| {
        let is_it = |one: &&Use| same(&one.local, name) || same(&one.remote, name);
        let one = all.iter().find(is_it).ok_or(NOT_CONNECTED)?;
        let mut table = Table::default();
        put_use(&mut table, level, one);
        // SAFETY: the same.
        unsafe { table.give(target) }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUseAdd(
    _server: *const u16,
    level: u32,
    block: *const u8,
    wrong: *mut u32,
) -> u32 {
    const BAD_KIND: u32 = 66;
    if block.is_null() {
        return error::INVALID_PARAMETER;
    }
    if !matches!(level, 1 | 2) {
        return INVALID_LEVEL;
    }
    // SAFETY: the caller guarantees that it is a `USE_INFO` of that level.
    unsafe {
        if !wrong.is_null() {
            *wrong = 0;
        }
        let kind: u32 = field(block, 28);
        if ![DISK, PIPES, ANY].contains(&kind) {
            return BAD_KIND;
        }
        let (local, remote) = (text_field(block, 0), text_field(block, 8));
        let password: *const u16 = field(block, 16);
        let mut user = Vec::new();
        if level == 2 {
            let (name, domain) = (text_field(block, 40), text_field(block, 48));
            if !name.is_empty() && !domain.is_empty() {
                user.extend(domain);
                user.push(b'\\' as u16);
            }
            user.extend(name);
        }
        let account = match user.is_empty() && password.is_null() {
            true => None,
            false => Some((own_or(&user), optional_text(password))),
        };
        let account = account
            .as_ref()
            .map(|(user, password)| (&user[..], *password));
        code(connect(local, remote, account, 0).map(drop))
    }
}

/// Without a name, that of whoever started the program.
pub fn own_or(user: &[u16]) -> Vec<u16> {
    match user.is_empty() {
        true => crate::other::USER.encode_utf16().collect(),
        false => user.to_vec(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUseDel(_server: *const u16, name: *const u16, force: u32) -> u32 {
    if name.is_null() || force > 2 {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    code(disconnect(unsafe { wide(name) }, force > 0, false))
}

// --- What this computer shares ---

/// One of them, as `SHARE_INFO_502` says it.
#[derive(Default)]
struct Share {
    name: Vec<u16>,
    kind: u32,
    comment: Vec<u16>,
    path: Vec<u16>,
    security: Vec<u8>,
}

fn own_shares() -> Result<Vec<Share>> {
    let answer = ask_server(server::LIST, Parts::default())?;
    let (mut reader, mut all) = (Reader(&answer), Vec::new());
    while !reader.0.is_empty() {
        all.push(Share {
            name: reader.text()?,
            path: reader.text()?,
            comment: reader.text()?,
            security: reader.take()?.to_vec(),
            kind: DISK,
        });
    }
    Ok(all)
}

fn put_share(table: &mut Table, level: u32, one: &Share) -> Result {
    const NO_LIMIT: u32 = u32::MAX;
    match level {
        0..=2 | 502 => {}
        1005 => {
            table.number(0);
            return Ok(());
        }
        _ => return Err(INVALID_LEVEL),
    }
    table.text(Some(&one.name), false);
    if level > 0 {
        table.number(one.kind);
        table.text(Some(&one.comment), false);
    }
    if level > 1 {
        table.number(0);
        table.number(NO_LIMIT);
        // It is not known how many are using it.
        table.number(0);
        table.text(Some(&one.path), false);
        table.text(None, false);
    }
    if level == 502 {
        table.number(0);
        table.data(&one.security);
    }
    table.end();
    Ok(())
}

/// Those of a computer: of another one, only what it says of them.
unsafe fn shares_at(computer: *const u16, level: u32) -> Result<Vec<Share>> {
    // SAFETY: the caller guarantees it.
    let computer = unsafe { optional_text(computer) };
    if is_this(computer) {
        return own_shares();
    }
    if level > 1 {
        return Err(error::NOT_SUPPORTED);
    }
    let all = shares_of(computer)?.into_iter();
    let all = all.map(|(name, kind, comment)| Share {
        name,
        kind,
        comment,
        ..Share::default()
    });
    Ok(all.collect())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetShareEnum(
    computer: *const u16,
    level: u32,
    target: *mut *mut u8,
    _preferred: u32,
    read: *mut u32,
    total: *mut u32,
    resume: *mut u32,
) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = ptr::null_mut();
        for one in [read, total] {
            if !one.is_null() {
                *one = 0;
            }
        }
        code(shares_at(computer, level).and_then(|all| {
            let mut table = Table::default();
            for one in &all {
                put_share(&mut table, level, one)?;
            }
            give_all(table, all.len(), target, [read, total], resume)
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetShareGetInfo(
    computer: *const u16,
    name: *const u16,
    level: u32,
    target: *mut *mut u8,
) -> u32 {
    if target.is_null() || name.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let name = wide(name);
        code(shares_at(computer, level).and_then(|all| {
            let one = all.iter().find(|one| same(&one.name, name));
            let mut table = Table::default();
            put_share(&mut table, level, one.ok_or(SHARE_NOT_FOUND)?)?;
            table.give(target)
        }))
    }
}

/// The descriptor of a program, or nothing for the usual one.
unsafe fn security_field(block: *const u8, at: usize) -> Result<Vec<u8>> {
    let descriptor: *const u8 = unsafe { field(block, at) };
    if descriptor.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: the caller guarantees that it is a descriptor. Without pointers it takes less.
    unsafe {
        let size = crate::acl::GetSecurityDescriptorLength(descriptor) as usize;
        if field::<u16>(descriptor, 2) & 0x8000 != 0 {
            return Ok(slice::from_raw_parts(descriptor, size).to_vec());
        }
        let (mut whole, mut room) = (alloc::vec![0; size], size as u32);
        match crate::entries::MakeSelfRelativeSD(descriptor, whole.as_mut_ptr(), &mut room) {
            0 => Err(crate::GetLastError()),
            _ => Ok(whole),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetShareAdd(
    computer: *const u16,
    level: u32,
    block: *const u8,
    wrong: *mut u32,
) -> u32 {
    const KIND: u32 = 0xFFFF;
    const NO_LIMIT: u32 = u32::MAX;
    if block.is_null() {
        return error::INVALID_PARAMETER;
    }
    if !matches!(level, 2 | 502) {
        return INVALID_LEVEL;
    }
    // SAFETY: the caller guarantees that it is a `SHARE_INFO` of that level.
    unsafe {
        if !is_this(optional_text(computer)) {
            return error::NOT_SUPPORTED;
        }
        if !wrong.is_null() {
            *wrong = 0;
        }
        // Printers and programs cannot be shared, nor is it counted how many come in.
        if field::<u32>(block, 8) & KIND != DISK || field::<u32>(block, 28) != NO_LIMIT {
            return error::NOT_SUPPORTED;
        }
        let security = match level {
            502 => security_field(block, 64),
            _ => Ok(Vec::new()),
        };
        code(security.and_then(|security| {
            let request = Parts::default()
                .text(text_field(block, 0))
                .text(text_field(block, 40))
                .text(text_field(block, 16))
                .put(&security);
            ask_server(server::ADD, request).map(drop)
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetShareSetInfo(
    computer: *const u16,
    name: *const u16,
    level: u32,
    block: *const u8,
    wrong: *mut u32,
) -> u32 {
    if block.is_null() || name.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees that it is a `SHARE_INFO` of that level.
    unsafe {
        if !is_this(optional_text(computer)) {
            return error::NOT_SUPPORTED;
        }
        if !wrong.is_null() {
            *wrong = 0;
        }
        let (comment, security) = match level {
            1 | 2 => (Some(text_field(block, 16)), Ok(Vec::new())),
            502 => (Some(text_field(block, 16)), security_field(block, 64)),
            1004 => (Some(text_field(block, 0)), Ok(Vec::new())),
            1501 => (None, security_field(block, 8)),
            _ => return INVALID_LEVEL,
        };
        code(security.and_then(|security| {
            let request = Parts::default().text(wide(name));
            let request = match comment {
                Some(comment) => request.number(1).text(comment),
                None => request.number(0),
            };
            ask_server(server::CHANGE, request.put(&security)).map(drop)
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetShareDel(
    computer: *const u16,
    name: *const u16,
    _reserved: u32,
) -> u32 {
    if name.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if !is_this(optional_text(computer)) {
            return error::NOT_SUPPORTED;
        }
        let request = Parts::default().text(wide(name));
        code(ask_server(server::REMOVE, request).map(drop))
    }
}

/// Whether some folder of a drive is shared.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetShareCheck(
    computer: *const u16,
    device: *const u16,
    kind: *mut u32,
) -> u32 {
    const NOT_SHARED: u32 = 2311;
    if device.is_null() || kind.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if !is_this(optional_text(computer)) {
            return error::NOT_SUPPORTED;
        }
        let device = wide(device);
        code(own_shares().and_then(|all| {
            let starts = |one: &Share| one.path.get(..2).is_some_and(|drive| same(drive, device));
            *kind = all.iter().find(|one| starts(one)).ok_or(NOT_SHARED)?.kind;
            Ok(())
        }))
    }
}

/// Only the password, which is the one with which the others come in.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetUserSetInfo(
    computer: *const u16,
    name: *const u16,
    level: u32,
    block: *const u8,
    wrong: *mut u32,
) -> u32 {
    const PASSWORD: u32 = 1003;
    const USER_NOT_FOUND: u32 = 2221;
    if name.is_null() || block.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if !is_this(optional_text(computer)) || level != PASSWORD {
            return error::NOT_SUPPORTED;
        }
        if !wrong.is_null() {
            *wrong = 0;
        }
        let name = wide(name);
        if !same(name, &own_or(&[])) {
            return USER_NOT_FOUND;
        }
        let request = Parts::default().text(name).text(text_field(block, 0));
        code(ask_server(server::SET_PASSWORD, request).map(drop))
    }
}

/// `SERVER_INFO_100` and `SERVER_INFO_101`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NetServerGetInfo(
    computer: *const u16,
    level: u32,
    target: *mut *mut u8,
) -> u32 {
    const NT: u32 = 500;
    /// A workstation and server of files with Windows NT.
    const KIND: u32 = 0x1003;
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    if !matches!(level, 100 | 101) {
        return INVALID_LEVEL;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if !is_this(optional_text(computer)) {
            return error::NOT_SUPPORTED;
        }
        let name: Vec<u16> = crate::system::COMPUTER.encode_utf16().collect();
        let mut table = Table::default();
        table.number(NT);
        table.text(Some(&name), false);
        if level == 101 {
            table.number(WINDOWS_VERSION[0]);
            table.number(WINDOWS_VERSION[1]);
            table.number(KIND);
            table.text(Some(&[]), false);
        }
        table.end();
        code(table.give(target))
    }
}

/// The computers of the network. It was the first version of SMB that knew them, and Windows no
/// longer has it either: it answers this same thing.
#[unsafe(no_mangle)]
pub extern "system" fn NetServerEnum() -> u32 {
    const NO_BROWSER_SERVERS: u32 = 6118;
    NO_BROWSER_SERVERS
}
