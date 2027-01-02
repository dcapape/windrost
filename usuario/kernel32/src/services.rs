//! The services of `advapi32`: this is the side of the programs. `services.exe`, which the kernel
//! opens above all the others, has the list, opens the program of each service and gives it its
//! orders (see `usuario/services`). Collecting events from other programs (ETW) is also here, and
//! windrost does not have it.

use crate::entries::Whole;
use crate::file::Handle;
use crate::national::upper;
use crate::security::{level, level_of_process};
use crate::service::{self, Client, Parts, Reader, Result};
use crate::text::{pointer, to_wide, wide};
use crate::thread::CreateThread;
use crate::{Bool, TRUE, error, fail};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::access;
use comun::keeper;
use comun::nt::{SESSION, integrity};
use comun::service::{self as wire, operation, order, right};
use comun::user::Lock;
use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

const INVALID_LEVEL: u32 = 124;
const NOT_A_SERVICE: u32 = 1063;
const EXCEPTION_IN_SERVICE: u32 = 1064;
const SERVICE_NOT_IN_PROGRAM: u32 = 1083;
const CALL_NOT_IMPLEMENTED: u32 = 120;

pub fn ask(what: u64, parts: Parts) -> Result<Vec<u8>> {
    let request = Parts::default().number(what);
    service::ask(keeper::MANAGER, Parts([request.0, parts.0].concat()))
}

fn answer(result: Result) -> Bool {
    match result {
        Ok(()) => TRUE,
        Err(error) => fail(error),
    }
}

// --- Handles ---

/// Something that has been opened: the manager itself if it has no name.
#[derive(Clone)]
struct Open {
    handle: u64,
    name: Vec<u16>,
    access: u32,
}

static OPEN: Lock<Vec<Open>> = Lock::new(Vec::new());

fn keep(name: Vec<u16>, access: u32) -> u64 {
    // They look like those of the system, and are not mistaken for any of them.
    static NEXT: AtomicU64 = AtomicU64::new(0x5C00_0000);
    let handle = NEXT.fetch_add(16, SeqCst);
    OPEN.lock().push(Open {
        handle,
        name,
        access,
    });
    handle
}

fn find(handle: u64, needed: u32) -> Result<Open> {
    let open = OPEN.lock();
    let found = open.iter().find(|open| open.handle == handle).cloned();
    drop(open);
    let found = found.ok_or(error::INVALID_HANDLE)?;
    match found.access & needed == needed {
        true => Ok(found),
        false => Err(error::ACCESS_DENIED),
    }
}

fn manager(handle: u64, needed: u32) -> Result<Open> {
    let found = find(handle, needed)?;
    match found.name.is_empty() {
        true => Ok(found),
        false => Err(error::INVALID_HANDLE),
    }
}

/// Its name, if it can be used for that.
fn opened(handle: u64, needed: u32) -> Result<Vec<u16>> {
    let found = find(handle, needed)?;
    match found.name.is_empty() {
        true => Err(error::INVALID_HANDLE),
        false => Ok(found.name),
    }
}

/// The rights that are given when some are asked for, of the most that there can be.
fn grant(wanted: u32, generic: [u32; 4], most: u32) -> Result<u32> {
    const MAXIMUM_ALLOWED: u32 = 0x200_0000;
    let granted = right::map(wanted & !MAXIMUM_ALLOWED, generic);
    if granted & !most != 0 {
        return Err(error::ACCESS_DENIED);
    }
    match wanted & MAXIMUM_ALLOWED {
        0 => Ok(granted),
        _ => Ok(granted | most),
    }
}

fn open_manager(database: &[u16], access: u32) -> Result<u64> {
    const DATABASE_DOES_NOT_EXIST: u32 = 1065;
    let active: Vec<u16> = "servicesactive".encode_utf16().collect();
    let name = database.iter().map(|&unit| match unit {
        65..=90 => unit + 32,
        unit => unit,
    });
    if !database.is_empty() && !name.eq(active) {
        return Err(DATABASE_DOES_NOT_EXIST);
    }
    // Those that are not administrators can only look.
    let most = match level() >= integrity::HIGH {
        true => right::MANAGER[3],
        false => right::MANAGER_LOWER,
    };
    let access = grant(access, right::MANAGER, most)?;
    // Connecting is always given.
    Ok(keep(Vec::new(), access | right::CONNECT))
}

fn opened_or_zero(result: Result<u64>) -> u64 {
    result.unwrap_or_else(|error| fail(error) as u64)
}

/// With or without the two slashes in front.
pub fn is_this(machine: &[u16]) -> bool {
    let name = String::from_utf16_lossy(machine);
    let name = name.trim_start_matches('\\');
    let own = [crate::system::COMPUTER, "localhost", "127.0.0.1", ".", ""];
    own.iter().any(|own| name.eq_ignore_ascii_case(own))
}

/// Another computer is not reached; this one can be called by its name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenSCManagerW(
    machine: *const u16,
    database: *const u16,
    access: u32,
) -> u64 {
    const SERVER_UNAVAILABLE: u32 = 1722;
    let (machine, database) = unsafe { (wide(machine), wide(database)) };
    if !is_this(machine) {
        return fail(SERVER_UNAVAILABLE) as u64;
    }
    opened_or_zero(open_manager(database, access))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenSCManagerA(
    machine: *const u8,
    database: *const u8,
    access: u32,
) -> u64 {
    unsafe {
        let (machine, database) = (to_wide(machine), to_wide(database));
        OpenSCManagerW(pointer(&machine), pointer(&database), access)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseServiceHandle(handle: u64) -> Bool {
    let mut open = OPEN.lock();
    match open.iter().position(|open| open.handle == handle) {
        Some(at) => {
            open.swap_remove(at);
            TRUE
        }
        None => fail(error::INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenServiceW(from: u64, name: *const u16, access: u32) -> u64 {
    let name = unsafe { wide(name) };
    opened_or_zero((|| {
        manager(from, right::CONNECT)?;
        if name.is_empty() {
            return Err(error::INVALID_NAME);
        }
        let found = ask(operation::OPEN, Parts::default().text(name))?;
        // Each service says who can do what with it.
        let mut found = Reader(&found);
        let (name, most) = (found.text()?, found.number()? as u32);
        Ok(keep(name, grant(access, right::SERVICE, most)?))
    })())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenServiceA(from: u64, name: *const u8, access: u32) -> u64 {
    let name = unsafe { to_wide(name) };
    unsafe { OpenServiceW(from, pointer(&name), access) }
}

// --- What there is to write in the memory of the program ---

/// A structure followed by the texts that it points to.
struct Block {
    fixed: Vec<u8>,
    /// Where each pointer goes, and what it points to. As they come: with their nulls.
    texts: Vec<(usize, Vec<u8>)>,
}

impl Block {
    fn new(size: usize) -> Self {
        Self {
            fixed: alloc::vec![0; size],
            texts: Vec::new(),
        }
    }

    fn number(&mut self, at: usize, number: u32) {
        self.fixed[at..at + 4].copy_from_slice(&number.to_le_bytes());
    }

    /// A text, which may be a list: a null is added at the end.
    fn text(&mut self, at: usize, text: &[u16], is_ansi: bool) {
        let bytes = match is_ansi {
            true => {
                let mut bytes = to_ansi(text);
                bytes.push(0);
                bytes
            }
            false => {
                let units = text.iter().copied().chain([0]);
                units.flat_map(u16::to_le_bytes).collect()
            }
        };
        self.texts.push((at, bytes));
    }

    fn data(&mut self, at: usize, data: Vec<u8>) {
        self.texts.push((at, data));
    }

    fn size(&self) -> usize {
        let texts = self
            .texts
            .iter()
            .map(|text| text.1.len().next_multiple_of(4));
        self.fixed.len() + texts.sum::<usize>()
    }

    /// Writes it whole at an address, if it fits.
    unsafe fn write(mut self, target: *mut u8, size: usize) -> bool {
        if target.is_null() || size < self.size() {
            return false;
        }
        let mut at = self.fixed.len();
        for (place, text) in &self.texts {
            let address = target as u64 + at as u64;
            self.fixed[*place..place + 8].copy_from_slice(&address.to_le_bytes());
            unsafe { ptr::copy_nonoverlapping(text.as_ptr(), target.add(at), text.len()) };
            at += text.len().next_multiple_of(4);
        }
        unsafe { ptr::copy_nonoverlapping(self.fixed.as_ptr(), target, self.fixed.len()) };
        true
    }

    unsafe fn give(self, target: *mut u8, size: u32, needed: *mut u32) -> Result {
        let whole = self.size();
        if !needed.is_null() {
            unsafe { needed.write(whole as u32) };
        }
        match unsafe { self.write(target, size as usize) } {
            true => Ok(()),
            false => Err(error::INSUFFICIENT_BUFFER),
        }
    }
}

/// The list of services, or as many as fit.
///
/// # Safety
/// The pointers are those of the program.
unsafe fn give_list(
    list: &[u8],
    has_process: bool,
    is_ansi: bool,
    [target, size]: [u64; 2],
    needed: *mut u32,
    count: *mut u32,
    resume: *mut u32,
) -> Result {
    let entry = if has_process { 56 } else { 48 };
    let mut list = Reader(list);
    let total = list.number()? as usize;
    let start = match unsafe { resume.as_ref() } {
        Some(&start) => start as usize,
        None => 0,
    };
    // Those that fit, with their texts at the end of the room.
    let (target, size) = (target as *mut u8, size as usize);
    let (mut used, mut texts, mut missing, mut done) = (0, size, 0, 0);
    let mut is_full = target.is_null();
    for at in 0..total {
        let [name, display] = [list.text()?, list.text()?];
        let status = list.take()?;
        if at < start {
            continue;
        }
        let mut block = Block::new(entry);
        block.text(0, &name, is_ansi);
        block.text(8, &display, is_ansi);
        let length = if has_process { 36 } else { 28 };
        block.fixed[16..16 + length].copy_from_slice(status.get(..length).unwrap_or(&[0; 36]));
        let whole = block.size();
        if is_full || used + whole > texts {
            is_full = true;
            missing += whole;
            continue;
        }
        for (place, text) in &block.texts {
            texts -= text.len().next_multiple_of(4);
            let address = target as u64 + texts as u64;
            block.fixed[*place..place + 8].copy_from_slice(&address.to_le_bytes());
            unsafe { ptr::copy_nonoverlapping(text.as_ptr(), target.add(texts), text.len()) };
        }
        unsafe { ptr::copy_nonoverlapping(block.fixed.as_ptr(), target.add(used), entry) };
        used += entry;
        done += 1;
    }
    unsafe {
        needed.write(missing as u32);
        count.write(done);
        if let Some(resume) = resume.as_mut() {
            *resume = if missing > 0 { start as u32 + done } else { 0 };
        }
    }
    match missing {
        0 => Ok(()),
        _ => Err(error::MORE_DATA),
    }
}

/// `EnumServicesStatus` and `EnumDependentServices`, in all their forms.
macro_rules! lists {
    ($($name:ident($ansi:expr);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            from: u64,
            kind: u32,
            state: u32,
            target: u64,
            size: u32,
            needed: *mut u32,
            count: *mut u32,
            resume: *mut u32,
        ) -> Bool {
            answer((|| {
                manager(from, right::ENUMERATE)?;
                let parts = Parts::default().number(kind as u64).number(state as u64);
                let list = ask(operation::LIST, parts)?;
                let room = [target, size as u64];
                unsafe { give_list(&list, false, $ansi, room, needed, count, resume) }
            })())
        }
    )* };
}

lists! {
    EnumServicesStatusW(false);
    EnumServicesStatusA(true);
}

macro_rules! extended_lists {
    ($($name:ident($ansi:expr);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            from: u64,
            information: u32,
            kind: u32,
            state: u32,
            target: u64,
            size: u32,
            needed: *mut u32,
            count: *mut u32,
            resume: *mut u32,
            group: *const u16,
        ) -> Bool {
            answer((|| {
                manager(from, right::ENUMERATE)?;
                if information != 0 {
                    return Err(INVALID_LEVEL);
                }
                // An empty name asks for those of no group.
                let parts = Parts::default().number(kind as u64).number(state as u64);
                let parts = match group.is_null() {
                    true => parts,
                    false if $ansi => {
                        parts.text(until_null(&unsafe { to_wide(group.cast()) }))
                    }
                    false => parts.text(unsafe { wide(group) }),
                };
                let list = ask(operation::LIST, parts)?;
                let room = [target, size as u64];
                unsafe { give_list(&list, true, $ansi, room, needed, count, resume) }
            })())
        }
    )* };
}

extended_lists! {
    EnumServicesStatusExW(false);
    EnumServicesStatusExA(true);
}

macro_rules! dependents {
    ($($name:ident($ansi:expr);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            service: u64,
            state: u32,
            target: u64,
            size: u32,
            needed: *mut u32,
            count: *mut u32,
        ) -> Bool {
            answer((|| {
                let name = opened(service, right::ENUMERATE_DEPENDENTS)?;
                let parts = Parts::default().text(&name).number(state as u64);
                let list = ask(operation::DEPENDENTS, parts)?;
                let room = [target, size as u64];
                unsafe {
                    give_list(&list, false, $ansi, room, needed, count, ptr::null_mut())
                }
            })())
        }
    )* };
}

dependents! {
    EnumDependentServicesW(false);
    EnumDependentServicesA(true);
}

/// As the functions that end in `A` give it, without the null.
pub fn to_ansi(text: &[u16]) -> Vec<u8> {
    String::from_utf16_lossy(text).into_bytes()
}

fn until_null(text: &[u16]) -> &[u16] {
    text.split(|&unit| unit == 0).next().unwrap_or_default()
}

/// The other name of a service: `size` counts characters.
unsafe fn give_name(
    what: u64,
    from: u64,
    name: &[u16],
    is_ansi: bool,
    target: *mut c_void,
    size: *mut u32,
) -> Bool {
    answer((|| {
        manager(from, right::CONNECT)?;
        let found = ask(what, Parts::default().text(name))?;
        let found = Reader(&found).text()?;
        let ansi = to_ansi(&found);
        let length = if is_ansi { ansi.len() } else { found.len() };
        let room = unsafe { size.replace(length as u32) } as usize;
        if room <= length || target.is_null() {
            return Err(error::INSUFFICIENT_BUFFER);
        }
        unsafe {
            if is_ansi {
                ptr::copy_nonoverlapping(ansi.as_ptr(), target.cast(), length);
                target.cast::<u8>().add(length).write(0);
            } else {
                ptr::copy_nonoverlapping(found.as_ptr(), target.cast(), length);
                target.cast::<u16>().add(length).write(0);
            }
        }
        Ok(())
    })())
}

macro_rules! names {
    ($($wide:ident $ansi:ident $what:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wide(
            from: u64,
            name: *const u16,
            target: *mut c_void,
            size: *mut u32,
        ) -> Bool {
            unsafe { give_name(operation::$what, from, wide(name), false, target, size) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ansi(
            from: u64,
            name: *const u8,
            target: *mut c_void,
            size: *mut u32,
        ) -> Bool {
            unsafe {
                let name = to_wide(name);
                give_name(operation::$what, from, until_null(&name), true, target, size)
            }
        }
    )* };
}

names! {
    GetServiceDisplayNameW GetServiceDisplayNameA DISPLAY_NAME;
    GetServiceKeyNameW GetServiceKeyNameA KEY_NAME;
}

// --- How a service is ---

/// The texts of a program, which may be ANSI, and lists that end in two nulls.
#[derive(Clone, Copy)]
struct Texts {
    is_ansi: bool,
}

impl Texts {
    /// `None` if there is no pointer.
    unsafe fn one(self, text: *const u16) -> Option<Vec<u16>> {
        match (text.is_null(), self.is_ansi) {
            (true, _) => None,
            (_, true) => Some(until_null(&unsafe { to_wide(text.cast()) }).to_vec()),
            (_, false) => Some(unsafe { wide(text) }.to_vec()),
        }
    }

    /// Each one with its null.
    unsafe fn list(self, mut list: *const u16) -> Option<Vec<u16>> {
        if list.is_null() {
            return None;
        }
        let mut all = Vec::new();
        loop {
            let text = unsafe { self.one(list) }.filter(|text| !text.is_empty());
            let Some(text) = text else {
                return Some(all);
            };
            list = match self.is_ansi {
                // Other encodings may take a different number of bytes.
                true => unsafe {
                    let bytes: *const u8 = list.cast();
                    let length = (0..).take_while(|&at| *bytes.add(at) != 0).count();
                    bytes.add(length + 1).cast()
                },
                false => unsafe { list.add(text.len() + 1) },
            };
            all.extend(text);
            all.push(0);
        }
    }
}

/// Texts that may be missing: a one or a zero in front of each one.
fn optional(parts: Parts, text: Option<Vec<u16>>) -> Parts {
    match text {
        Some(text) => parts.number(1).text(&text),
        None => parts.number(0),
    }
}

/// The arguments that `CreateService` and `ChangeServiceConfig` share.
struct Settings {
    display: *const u16,
    kind: u32,
    start: u32,
    severity: u32,
    path: *const u16,
    group: *const u16,
    dependencies: *const u16,
    account: *const u16,
}

impl Settings {
    unsafe fn parts(&self, texts: Texts, name: &[u16]) -> Parts {
        let parts = Parts::default()
            .text(name)
            .number(self.kind as u64)
            .number(self.start as u64)
            .number(self.severity as u64);
        unsafe {
            let parts = optional(parts, texts.one(self.display));
            let parts = optional(parts, texts.one(self.path));
            let parts = optional(parts, texts.one(self.group));
            let parts = optional(parts, texts.list(self.dependencies));
            optional(parts, texts.one(self.account))
        }
    }
}

macro_rules! changes {
    ($($create:ident $change:ident($ansi:expr);)*) => { $(
        /// The password of the account is not needed: services run as the system or as `usuario`.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $create(
            from: u64,
            name: *const u16,
            display: *const u16,
            access: u32,
            kind: u32,
            start: u32,
            severity: u32,
            path: *const u16,
            group: *const u16,
            tag: *mut u32,
            dependencies: *const u16,
            account: *const u16,
            _password: *const u16,
        ) -> u64 {
            let texts = Texts { is_ansi: $ansi };
            let settings = Settings {
                display, kind, start, severity, path, group, dependencies, account,
            };
            opened_or_zero((|| {
                manager(from, right::CREATE)?;
                let access = grant(access, right::SERVICE, right::SERVICE[3])?;
                let name = unsafe { texts.one(name) }.ok_or(error::INVALID_NAME)?;
                ask(operation::CREATE, unsafe { settings.parts(texts, &name) })?;
                if let Some(tag) = unsafe { tag.as_mut() } {
                    *tag = 0;
                }
                Ok(keep(name, access))
            })())
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $change(
            service: u64,
            kind: u32,
            start: u32,
            severity: u32,
            path: *const u16,
            group: *const u16,
            tag: *mut u32,
            dependencies: *const u16,
            account: *const u16,
            _password: *const u16,
            display: *const u16,
        ) -> Bool {
            let texts = Texts { is_ansi: $ansi };
            let settings = Settings {
                display, kind, start, severity, path, group, dependencies, account,
            };
            answer((|| {
                let name = opened(service, right::CHANGE_CONFIG)?;
                ask(operation::CHANGE, unsafe { settings.parts(texts, &name) })?;
                if let Some(tag) = unsafe { tag.as_mut() } {
                    *tag = 0;
                }
                Ok(())
            })())
        }
    )* };
}

changes! {
    CreateServiceW ChangeServiceConfigW(false);
    CreateServiceA ChangeServiceConfigA(true);
}

macro_rules! configurations {
    ($($name:ident($ansi:expr);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            service: u64,
            target: *mut u8,
            size: u32,
            needed: *mut u32,
        ) -> Bool {
            /// `QUERY_SERVICE_CONFIGW`: where each one of its texts goes.
            const SIZE: usize = 64;
            const TEXTS: [usize; 5] = [16, 24, 40, 48, 56];
            answer((|| {
                let name = opened(service, right::QUERY_CONFIG)?;
                let found = ask(operation::CONFIGURATION, Parts::default().text(&name))?;
                let mut found = Reader(&found);
                let mut block = Block::new(SIZE);
                for at in [0, 4, 8] {
                    block.number(at, found.number()? as u32);
                }
                for at in TEXTS {
                    block.text(at, &found.text()?, $ansi);
                }
                unsafe { block.give(target, size, needed) }
            })())
        }
    )* };
}

configurations! {
    QueryServiceConfigW(false);
    QueryServiceConfigA(true);
}

/// `SERVICE_FAILURE_ACTIONS`.
#[repr(C)]
struct Failures {
    reset: u32,
    message: *const u16,
    command: *const u16,
    count: u32,
    actions: *const [u32; 2],
}

unsafe fn change_more(service: u64, what: u32, data: *const c_void, texts: Texts) -> Result {
    let name = opened(service, right::CHANGE_CONFIG)?;
    if data.is_null() {
        // Nothing to change.
        return Ok(());
    }
    let parts = Parts::default().text(&name).number(what as u64);
    let parts = unsafe {
        match what {
            wire::DESCRIPTION => {
                // Without a text it stays as it is.
                let Some(text) = texts.one(data.cast::<*const u16>().read_unaligned()) else {
                    return Ok(());
                };
                parts.text(&text)
            }
            wire::FAILURE_ACTIONS => {
                let new = data.cast::<Failures>().read_unaligned();
                let parts = parts.number(new.reset as u64);
                let parts = optional(parts, texts.one(new.message));
                let parts = optional(parts, texts.one(new.command));
                match new.actions.is_null() {
                    // Without a list they stay as they are.
                    true => parts.number(0),
                    false => {
                        let actions = (0..new.count.min(wire::MOST_ACTIONS) as usize)
                            .flat_map(|at| new.actions.add(at).read_unaligned())
                            .flat_map(u32::to_le_bytes);
                        let actions: Vec<u8> = actions.collect();
                        parts.number(1).put(&actions)
                    }
                }
            }
            wire::PRIVILEGES => parts.text(
                &texts
                    .list(data.cast::<*const u16>().read_unaligned())
                    .unwrap_or_default(),
            ),
            wire::DELAYED | wire::FAILURE_FLAG | wire::OWN_SID | wire::LAST_TIMEOUT => {
                parts.number(data.cast::<u32>().read_unaligned() as u64)
            }
            // Starting when something happens, and others.
            _ => return Err(error::NOT_SUPPORTED),
        }
    };
    ask(operation::CHANGE_MORE, parts).map(drop)
}

unsafe fn query_more(
    service: u64,
    what: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    is_ansi: bool,
) -> Result {
    let name = opened(service, right::QUERY_CONFIG)?;
    if !(wire::DESCRIPTION..=wire::LAST_TIMEOUT).contains(&what) {
        return Err(error::NOT_SUPPORTED);
    }
    let parts = Parts::default().text(&name).number(what as u64);
    let found = ask(operation::MORE, parts)?;
    let mut found = Reader(&found);
    let block = match what {
        wire::DESCRIPTION | wire::PRIVILEGES => {
            let mut block = Block::new(8);
            let text = found.text()?;
            if !text.is_empty() {
                block.text(0, &text, is_ansi);
            }
            block
        }
        wire::FAILURE_ACTIONS => {
            let mut block = Block::new(size_of::<Failures>());
            block.number(0, found.number()? as u32);
            for at in [8, 16] {
                let text = found.text()?;
                if !text.is_empty() {
                    block.text(at, &text, is_ansi);
                }
            }
            let actions = found.take()?.to_vec();
            block.number(24, actions.len() as u32 / 8);
            if !actions.is_empty() {
                block.data(32, actions);
            }
            block
        }
        _ => {
            let mut block = Block::new(4);
            block.number(0, found.number()? as u32);
            block
        }
    };
    unsafe { block.give(target, size, needed) }
}

macro_rules! more {
    ($($change:ident $query:ident($ansi:expr);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $change(
            service: u64,
            what: u32,
            data: *const c_void,
        ) -> Bool {
            answer(unsafe { change_more(service, what, data, Texts { is_ansi: $ansi }) })
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $query(
            service: u64,
            what: u32,
            target: *mut u8,
            size: u32,
            needed: *mut u32,
        ) -> Bool {
            answer(unsafe { query_more(service, what, target, size, needed, $ansi) })
        }
    )* };
}

more! {
    ChangeServiceConfig2W QueryServiceConfig2W(false);
    ChangeServiceConfig2A QueryServiceConfig2A(true);
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteService(service: u64) -> Bool {
    answer((|| {
        let name = opened(service, right::DELETE)?;
        ask(operation::DELETE, Parts::default().text(&name)).map(drop)
    })())
}

/// Audit lists are not kept: nobody would look at them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetServiceObjectSecurity(
    service: u64,
    given: u32,
    descriptor: *const u8,
) -> Bool {
    answer((|| {
        let needed = [
            (access::OWNER_PART | access::GROUP_PART, right::WRITE_OWNER),
            (access::LIST_PART, right::WRITE_DAC),
        ];
        let needed = needed.iter().filter(|(part, _)| given & part != 0);
        let name = opened(service, needed.fold(0, |all, (_, right)| all | right))?;
        // SAFETY: the caller guarantees the descriptor.
        let new = unsafe { Whole::read(descriptor) }.ok_or(error::INVALID_PARAMETER)?;
        let parts = Parts::default().text(&name).number(given as u64);
        ask(operation::SET_SECURITY, parts.put(&new.bytes())).map(drop)
    })())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryServiceObjectSecurity(
    service: u64,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    answer((|| {
        let name = opened(service, right::READ_CONTROL)?;
        let found = ask(operation::SECURITY, Parts::default().text(&name))?;
        // SAFETY: `services.exe` gives a whole one.
        let whole = unsafe { Whole::read(Reader(&found).take()?.as_ptr()) };
        let data = whole.ok_or(error::INVALID_PARAMETER)?.keep(wanted).bytes();
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            if let Some(needed) = needed.as_mut() {
                *needed = data.len() as u32;
            }
            if target.is_null() || (size as usize) < data.len() {
                return Err(error::INSUFFICIENT_BUFFER);
            }
            target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        }
        Ok(())
    })())
}

// --- Starting and stopping ---

unsafe fn start(service: u64, count: u32, arguments: *const *const u16, texts: Texts) -> Result {
    let name = opened(service, right::START)?;
    let count = if arguments.is_null() { 0 } else { count };
    let mut parts = Parts::default().text(&name).number(count as u64);
    for at in 0..count as usize {
        let argument = unsafe { texts.one(arguments.add(at).read()) };
        parts = parts.text(&argument.ok_or(error::INVALID_ADDRESS)?);
    }
    ask(operation::START, parts).map(drop)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StartServiceW(
    service: u64,
    count: u32,
    arguments: *const *const u16,
) -> Bool {
    answer(unsafe { start(service, count, arguments, Texts { is_ansi: false }) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StartServiceA(
    service: u64,
    count: u32,
    arguments: *const *const u16,
) -> Bool {
    answer(unsafe { start(service, count, arguments, Texts { is_ansi: true }) })
}

/// `SERVICE_STATUS`, which is the beginning of `SERVICE_STATUS_PROCESS`.
const STATUS: usize = 28;
const STATUS_AND_PROCESS: usize = 36;

fn status(name: &[u16]) -> Result<[u8; STATUS_AND_PROCESS]> {
    let found = ask(operation::STATUS, Parts::default().text(name))?;
    let found = Reader(&found).take()?.try_into();
    found.map_err(|_| error::INVALID_PARAMETER)
}

/// Whether a service has ended or cannot be there, and it is no use waiting for it.
pub fn is_stopped(name: &str) -> bool {
    const STOPPED: u32 = 1;
    /// `ERROR_SERVICE_NEVER_STARTED`: it is still its turn when turning on.
    const NEVER_STARTED: u32 = 1077;
    let name: Vec<u16> = name.encode_utf16().collect();
    let Ok(status) = status(&name) else {
        return true;
    };
    let number = |at: usize| {
        let bytes = status
            .get(4 * at..4 * at + 4)
            .and_then(|bytes| bytes.try_into().ok());
        bytes.map_or(0, u32::from_le_bytes)
    };
    number(1) == STOPPED && number(3) != NEVER_STARTED
}

unsafe fn control(service: u64, code: u32, target: *mut u8) -> Result {
    let needed = right::of_order(code).ok_or(error::INVALID_PARAMETER)?;
    let name = opened(service, needed)?;
    let parts = Parts::default().text(&name).number(code as u64);
    let result = ask(operation::CONTROL, parts).map(drop);
    // When it does not accept it, how it is is also said.
    if let (Ok(status), false) = (status(&name), target.is_null()) {
        unsafe { ptr::copy_nonoverlapping(status.as_ptr(), target, STATUS) };
    }
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ControlService(service: u64, code: u32, target: *mut u8) -> Bool {
    answer(unsafe { control(service, code, target) })
}

/// `SERVICE_CONTROL_STATUS_REASON_PARAMS`: the reason, a comment and the status. The first two are
/// for the event log, which there is none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ControlServiceExW(
    service: u64,
    code: u32,
    information: u32,
    parameters: *mut u8,
) -> Bool {
    if information != 1 || parameters.is_null() {
        return fail(INVALID_LEVEL);
    }
    let mut now = [0; STATUS_AND_PROCESS];
    let result = unsafe { control(service, code, now.as_mut_ptr()) };
    if let (Ok(name), Ok(())) = (opened(service, 0), &result) {
        now = status(&name).unwrap_or(now);
    }
    unsafe { ptr::copy_nonoverlapping(now.as_ptr(), parameters.add(16), now.len()) };
    answer(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ControlServiceExA(
    service: u64,
    code: u32,
    information: u32,
    parameters: *mut u8,
) -> Bool {
    unsafe { ControlServiceExW(service, code, information, parameters) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryServiceStatus(service: u64, target: *mut u8) -> Bool {
    answer((|| {
        let status = status(&opened(service, right::QUERY_STATUS)?)?;
        unsafe { ptr::copy_nonoverlapping(status.as_ptr(), target, STATUS) };
        Ok(())
    })())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryServiceStatusEx(
    service: u64,
    information: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    answer((|| {
        if information != 0 {
            return Err(INVALID_LEVEL);
        }
        let status = status(&opened(service, right::QUERY_STATUS)?)?;
        let mut block = Block::new(STATUS_AND_PROCESS);
        block.fixed.copy_from_slice(&status);
        unsafe { block.give(target, size, needed) }
    })())
}

/// `SERVICE_NOTIFY`: until something changes in it, and then its function is called from the thread
/// that has asked, once it waits. Here it would need a thread for each one, and nobody has asked for it.
#[unsafe(no_mangle)]
pub extern "system" fn NotifyServiceStatusChangeW(_: u64, _: u32, _: u64) -> u32 {
    error::NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn NotifyServiceStatusChangeA(_: u64, _: u32, _: u64) -> u32 {
    error::NOT_SUPPORTED
}

/// As in Windows since Vista, it locks nothing.
#[unsafe(no_mangle)]
pub extern "system" fn LockServiceDatabase(from: u64) -> u64 {
    opened_or_zero(manager(from, right::LOCK).map(|open| open.handle))
}

#[unsafe(no_mangle)]
pub extern "system" fn UnlockServiceDatabase(_lock: u64) -> Bool {
    TRUE
}

// --- Being a service ---

/// `SERVICE_TABLE_ENTRYW`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TableEntry {
    name: *const u16,
    main: *const c_void,
}

/// The function that attends to the orders of a service, by its name.
struct Handler {
    name: Vec<u16>,
    function: u64,
    context: u64,
    is_extended: bool,
}

static HANDLERS: Lock<Vec<Handler>> = Lock::new(Vec::new());
/// If the program only has one service, its name: the program may call it something else.
static ONLY: Lock<Option<Vec<u16>>> = Lock::new(None);

fn is_same(one: &[u16], other: &[u16]) -> bool {
    one.iter()
        .map(|&c| upper(c))
        .eq(other.iter().map(|&c| upper(c)))
}

struct Main {
    function: *const c_void,
    /// The name and what `StartService` has given, each one with its null.
    arguments: Vec<Vec<u8>>,
}

unsafe extern "system" fn run_main(main: *mut Main) -> u32 {
    type Function = unsafe extern "system" fn(u32, *const *const u8);
    // SAFETY: the dispatcher has left it for this thread. Its arguments are never freed: the
    // service may keep them.
    unsafe {
        let main = Box::leak(Box::from_raw(main));
        let texts = main.arguments.iter().map(|text| text.as_ptr());
        let list: Vec<*const u8> = texts.chain([ptr::null()]).collect();
        let list = list.leak();
        let function: Function = core::mem::transmute(main.function);
        function(main.arguments.len() as u32, list.as_ptr());
    }
    0
}

unsafe fn open_main(function: *const c_void, texts: &[Vec<u16>], is_ansi: bool) -> bool {
    let arguments = texts.iter().map(|text| {
        let mut block = Block::new(0);
        block.text(0, text, is_ansi);
        block.texts.pop().map_or_else(Vec::new, |text| text.1)
    });
    let main = Box::into_raw(Box::new(Main {
        function,
        arguments: arguments.collect(),
    }));
    // SAFETY: the thread keeps it.
    unsafe {
        let start = run_main as *const () as u64;
        match CreateThread(ptr::null(), 0, start, main as u64, 0, ptr::null_mut()) {
            0 => {
                drop(Box::from_raw(main));
                false
            }
            thread => {
                drop(Handle(thread));
                true
            }
        }
    }
}

/// Calls the function of a service, and returns what it says.
fn call_handler(name: &[u16], code: u32, event: u32) -> u32 {
    /// `WTSSESSION_NOTIFICATION`: its size and the session.
    static NOTICE: [u32; 2] = [8, SESSION];
    let data = match code {
        wire::SESSION_CHANGE => &raw const NOTICE as u64,
        _ => 0,
    };
    let handlers = HANDLERS.lock();
    let found = handlers.iter().find(|handler| is_same(&handler.name, name));
    let found = found.map(|one| (one.function, one.context, one.is_extended));
    drop(handlers);
    match found {
        // SAFETY: it is the function that the program has given for this.
        Some((function, context, true)) => unsafe {
            type Extended = unsafe extern "system" fn(u32, u32, u64, u64) -> u32;
            core::mem::transmute::<u64, Extended>(function)(code, event, data, context)
        },
        // SAFETY: the same.
        Some((function, _, false)) => unsafe {
            type Simple = unsafe extern "system" fn(u32);
            core::mem::transmute::<u64, Simple>(function)(code);
            0
        },
        None => CALL_NOT_IMPLEMENTED,
    }
}

fn report(name: &[u16], status: [u32; 7]) -> Result {
    let bytes: Vec<u8> = status.iter().flat_map(|one| one.to_le_bytes()).collect();
    ask(operation::REPORT, Parts::default().text(name).put(&bytes)).map(drop)
}

/// Attends to `services.exe` until all of the services of the program have stopped.
unsafe fn dispatch(table: *const TableEntry, is_ansi: bool) -> Result {
    let texts = Texts { is_ansi };
    let mut services = Vec::new();
    for at in 0.. {
        let entry = unsafe { table.add(at).read() };
        let name = unsafe { texts.one(entry.name) };
        let Some(name) = name.filter(|_| !entry.main.is_null()) else {
            break;
        };
        services.push((name, entry.main));
    }
    if services.is_empty() {
        return Err(error::INVALID_PARAMETER);
    }
    let mut done = Parts::default().number(0).number(0);
    loop {
        let found = ask(operation::NEXT, done).map_err(|error| match error {
            // It is not one of those that it has opened.
            error::ACCESS_DENIED => NOT_A_SERVICE,
            error => error,
        })?;
        let mut found = Reader(&found);
        let (kind, ticket) = (found.number()?, found.number()?);
        if kind == order::END {
            return Ok(());
        }
        let name = found.text()?;
        let result = match kind {
            order::START => {
                let is_only = found.number()? != 0;
                let count = found.number()?;
                let mut arguments = alloc::vec![name.clone()];
                for _ in 0..count {
                    arguments.push(found.text()?);
                }
                let entry = match is_only {
                    true => {
                        *ONLY.lock() = Some(name.clone());
                        services.first()
                    }
                    false => services.iter().find(|one| is_same(&one.0, &name)),
                };
                match entry {
                    None => SERVICE_NOT_IN_PROGRAM,
                    Some(entry) => match unsafe { open_main(entry.1, &arguments, is_ansi) } {
                        true => 0,
                        false => EXCEPTION_IN_SERVICE,
                    },
                }
            }
            _ => {
                let code = found.number()? as u32;
                call_handler(&name, code, found.number()? as u32)
            }
        };
        done = Parts::default().number(ticket).number(result as u64);
    }
}

/// It does not return until they stop. It fails if the program has been opened in any other way.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StartServiceCtrlDispatcherW(table: *const TableEntry) -> Bool {
    answer(unsafe { dispatch(table, false) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StartServiceCtrlDispatcherA(table: *const TableEntry) -> Bool {
    answer(unsafe { dispatch(table, true) })
}

/// Returns what the service says how it is with, which is not closed.
fn register(name: &[u16], function: u64, context: u64, is_extended: bool) -> u64 {
    const SERVICE_DOES_NOT_EXIST: u32 = 1060;
    if function == 0 {
        return fail(error::INVALID_PARAMETER) as u64;
    }
    let name = ONLY.lock().clone().unwrap_or_else(|| name.to_vec());
    if name.is_empty() {
        return fail(SERVICE_DOES_NOT_EXIST) as u64;
    }
    let mut handlers = HANDLERS.lock();
    handlers.retain(|handler| !is_same(&handler.name, &name));
    handlers.push(Handler {
        name: name.clone(),
        function,
        context,
        is_extended,
    });
    drop(handlers);
    keep(name, right::REPORT)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterServiceCtrlHandlerExW(
    name: *const u16,
    function: u64,
    context: u64,
) -> u64 {
    register(unsafe { wide(name) }, function, context, true)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterServiceCtrlHandlerW(name: *const u16, function: u64) -> u64 {
    register(unsafe { wide(name) }, function, 0, false)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterServiceCtrlHandlerExA(
    name: *const u8,
    function: u64,
    context: u64,
) -> u64 {
    let name = unsafe { to_wide(name) };
    register(until_null(&name), function, context, true)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterServiceCtrlHandlerA(name: *const u8, function: u64) -> u64 {
    let name = unsafe { to_wide(name) };
    register(until_null(&name), function, 0, false)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetServiceStatus(handle: u64, status: *const [u32; 7]) -> Bool {
    answer((|| {
        let name = opened(handle, right::REPORT)?;
        report(&name, unsafe { status.read_unaligned() })
    })())
}

// --- The other side ---

/// What `services.exe` does with each request: the handle of the program that asks, its level and
/// its path, the request, and where to give the answer. It returns an error.
type Serve = unsafe extern "system" fn(
    process: u64,
    level: u32,
    path: *const u16,
    request: *const u8,
    size: usize,
    give: unsafe extern "system" fn(*mut Vec<u8>, *const u8, usize),
    target: *mut Vec<u8>,
) -> u32;

static SERVE: Lock<Option<Serve>> = Lock::new(None);
static SERVE_NAMES: Lock<Option<Serve>> = Lock::new(None);

unsafe extern "system" fn give(target: *mut Vec<u8>, data: *const u8, size: usize) {
    // SAFETY: it is what `serve` gives.
    unsafe { (*target).extend(core::slice::from_raw_parts(data, size)) };
}

fn serve(client: &Client, request: &mut Reader) -> Result<Parts> {
    let serve = *SERVE.lock();
    pass(serve, client, request)
}

fn serve_names(client: &Client, request: &mut Reader) -> Result<Parts> {
    let serve = *SERVE_NAMES.lock();
    pass(serve, client, request)
}

fn pass(serve: Option<Serve>, client: &Client, request: &mut Reader) -> Result<Parts> {
    let serve = serve.ok_or(error::NOT_SUPPORTED)?;
    let level = level_of_process(client.process.0)?;
    let path: Vec<u16> = client.path.iter().copied().chain([0]).collect();
    let mut answer = Vec::new();
    let (data, size) = (request.0.as_ptr(), request.0.len());
    // SAFETY: everything lasts until the end of the call.
    match unsafe {
        let process = client.process.0;
        serve(process, level, path.as_ptr(), data, size, give, &mut answer)
    } {
        0 => Ok(Parts(answer)),
        error => Err(error),
    }
}

/// It only returns if it is not the one that the kernel has opened.
#[unsafe(no_mangle)]
pub extern "system" fn MiosServeServices(serve: Serve) {
    crate::registry::note_nothing();
    *SERVE.lock() = Some(serve);
    service::serve(keeper::MANAGER, self::serve);
}

/// The same for what confined programs ask the DNS servers.
#[unsafe(no_mangle)]
pub extern "system" fn MiosServeNames(serve: Serve) {
    *SERVE_NAMES.lock() = Some(serve);
    service::serve(keeper::NAMES, serve_names);
}

/// The same for the pipe that is said, which has to be one that only the system can create.
///
/// # Safety
///
/// The name has to end in a null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosServePipe(name: *const u16, serve: Serve) {
    // SAFETY: the caller guarantees it.
    let name = alloc::string::String::from_utf16_lossy(unsafe { crate::text::wide(name) });
    *SERVE.lock() = Some(serve);
    service::serve(&name, self::serve);
}
