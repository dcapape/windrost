//! Compound documents (`IStorage`): a file with folders and files inside. While it is open,
//! everything is in memory; on saving, it is written whole.

use crate::block::Statistics;
use crate::compound::{self, About, Entry, NAME_ROOM};
use crate::object::{Object, Table, add_reference, guid, interface, method, query, release};
use crate::{CoTaskMemAlloc, E_INVALIDARG, Guid, S_FALSE, S_OK};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::Ordering::Relaxed;

const STORAGE: u128 = interface(0xB);
const STREAM: u128 = interface(0xC);
const ENUMERATOR: u128 = interface(0xD);
const SEQUENTIAL: u128 = 0x0C733A30_2A1C_11CE_ADE5_00AA0044773D;

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;

const fn failure(code: u32) -> i32 {
    (0x8003_0000 | code) as i32
}
const INVALID_FUNCTION: i32 = failure(0x01);
const NOT_FOUND: i32 = failure(0x02);
const DENIED: i32 = failure(0x05);
const BAD_POINTER: i32 = failure(0x09);
const ALREADY_EXISTS: i32 = failure(0x50);
const FULL: i32 = failure(0x70);
const BAD_HEADER: i32 = failure(0xFB);
const BAD_NAME: i32 = failure(0xFC);
const BAD_FLAG: i32 = failure(0xFF);
const REVERTED: i32 = failure(0x102);

/// How it is opened (`STGM_*`).
mod mode {
    pub const ACCESS: u32 = 3;
    pub const READ: u32 = 0;
    pub const WRITE: u32 = 1;
    pub const SHARE: u32 = 0x70;
    pub const EXCLUSIVE: u32 = 0x10;
    pub const DENY_WRITE: u32 = 0x20;
    pub const DENY_READ: u32 = 0x30;
    pub const CREATE: u32 = 0x1000;
    pub const TRANSACTED: u32 = 0x1_0000;
    pub const DELETE_AFTER: u32 = 0x0400_0000;
}

const KIND_STORAGE: u32 = 1;
const KIND_STREAM: u32 = 2;

type Done<T = ()> = Result<T, i32>;

fn status(result: Done) -> i32 {
    result.err().unwrap_or(S_OK)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: u64,
        how: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut u64) -> i32;
    fn GetLastError() -> u32;
    fn GetSystemTimeAsFileTime(time: *mut u64);
    fn ReadFile(file: u64, target: *mut u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
    fn SetEndOfFile(file: u64) -> i32;
    fn SetFilePointerEx(file: u64, distance: i64, new: *mut u64, from: u32) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
}

pub fn now() -> u64 {
    let mut time = 0;
    // SAFETY: the pointer is valid.
    unsafe { GetSystemTimeAsFileTime(&mut time) };
    time
}

/// The last failure of `kernel32`, as these functions report it.
fn last_failure() -> i32 {
    // SAFETY: it only reads a number.
    match unsafe { GetLastError() } {
        code @ 1..=0xFF => failure(code),
        code => (0x8007_0000 | code) as i32,
    }
}

// --- Where it is saved ---

enum Place {
    File(u64),
    /// An `ILockBytes` of the program.
    Bytes(u64),
    /// Without a name: it is lost on closing it.
    Nowhere,
}

struct Backing {
    place: Place,
    /// The last thing that was written, so as not to repeat it if nothing changes.
    written: Lock<Vec<u8>>,
}

impl Drop for Backing {
    fn drop(&mut self) {
        // SAFETY: they are from here.
        match self.place {
            Place::File(file) => _ = unsafe { CloseHandle(file) },
            Place::Bytes(bytes) => unsafe { release(bytes) },
            Place::Nowhere => {}
        }
    }
}

impl Backing {
    fn read(&self) -> Done<Vec<u8>> {
        type ReadAt = unsafe extern "system" fn(u64, u64, *mut u8, u32, *mut u32) -> i32;
        type Stat = unsafe extern "system" fn(u64, *mut Statistics, u32) -> i32;
        /// The largest that fits in a read chunk, and in a document.
        const PIECE: usize = 1 << 24;
        const LARGEST: u64 = 1 << 31;
        const NO_NAME: u32 = 1;
        // SAFETY: the pointers are valid, and it is told how much fits.
        unsafe {
            let size = match self.place {
                Place::File(file) => {
                    let mut size = 0;
                    if GetFileSizeEx(file, &mut size) == 0 {
                        return Err(last_failure());
                    }
                    size
                }
                Place::Bytes(bytes) => {
                    let mut about = Statistics::EMPTY;
                    match method::<Stat>(bytes, 9)(bytes, &mut about, NO_NAME) {
                        S_OK => about.size,
                        status => return Err(status),
                    }
                }
                Place::Nowhere => 0,
            };
            if size > LARGEST {
                return Err(E_OUTOFMEMORY);
            }
            let mut data = alloc::vec![0; size as usize];
            let mut at = 0;
            while at < data.len() {
                let target = data.as_mut_ptr().add(at);
                let count = (data.len() - at).min(PIECE) as u32;
                let mut done = 0;
                match self.place {
                    Place::File(file) => {
                        if ReadFile(file, target, count, &mut done, 0) == 0 {
                            return Err(last_failure());
                        }
                    }
                    Place::Bytes(bytes) => {
                        let read = method::<ReadAt>(bytes, 3);
                        let status = read(bytes, at as u64, target, count, &mut done);
                        if status < 0 {
                            return Err(status);
                        }
                    }
                    Place::Nowhere => {}
                }
                if done == 0 {
                    data.truncate(at);
                    break;
                }
                at += done as usize;
            }
            Ok(data)
        }
    }

    fn write(&self, root: &Entry) -> Done {
        type WriteAt = unsafe extern "system" fn(u64, u64, *const u8, u32, *mut u32) -> i32;
        type Simple = unsafe extern "system" fn(u64) -> i32;
        type SetSize = unsafe extern "system" fn(u64, u64) -> i32;
        let data = compound::write(root);
        let mut written = self.written.lock();
        if *written == data {
            return Ok(());
        }
        let mut done = 0;
        // SAFETY: the pointers are valid, and it is told how much there is.
        unsafe {
            match self.place {
                Place::File(file) => {
                    let is_done = SetFilePointerEx(file, 0, ptr::null_mut(), 0) != 0
                        && WriteFile(file, data.as_ptr(), data.len() as u32, &mut done, 0) != 0
                        && SetEndOfFile(file) != 0;
                    if !is_done {
                        return Err(last_failure());
                    }
                }
                Place::Bytes(bytes) => {
                    let size = method::<SetSize>(bytes, 6)(bytes, data.len() as u64);
                    if size < 0 {
                        return Err(size);
                    }
                    let write = method::<WriteAt>(bytes, 4);
                    let count = data.len() as u32;
                    let status = write(bytes, 0, data.as_ptr(), count, &mut done);
                    if status < 0 {
                        return Err(status);
                    }
                    method::<Simple>(bytes, 5)(bytes);
                }
                Place::Nowhere => done = data.len() as u32,
            }
        }
        if (done as usize) < data.len() {
            return Err(FULL);
        }
        *written = data;
        Ok(())
    }
}

// --- `IStorage` ---

struct Storage {
    entry: Arc<Entry>,
    /// With transactions, the work is done on a copy, and this is where it goes on committing it.
    origin: Option<Arc<Entry>>,
    /// Only the main folder has it.
    backing: Option<Backing>,
    mode: u32,
}

impl Drop for Storage {
    fn drop(&mut self) {
        self.target().is_open.store(false, Relaxed);
        // Without transactions, what is changed is saved even if nobody commits it.
        if let (Some(backing), None) = (&self.backing, &self.origin)
            && self.can_write()
        {
            let _ = backing.write(&self.entry);
        }
    }
}

impl Storage {
    fn can_write(&self) -> bool {
        self.mode & mode::ACCESS != mode::READ
    }

    /// The document's folder, and not the copy.
    fn target(&self) -> &Entry {
        self.origin.as_ref().unwrap_or(&self.entry)
    }

    fn usable(&self) -> Done {
        match self.target().is_gone.load(Relaxed) {
            true => Err(REVERTED),
            false => Ok(()),
        }
    }

    fn writable(&self) -> Done {
        self.usable()?;
        match self.can_write() {
            true => Ok(()),
            false => Err(DENIED),
        }
    }

    fn commit(&self) -> Done {
        self.usable()?;
        if let Some(origin) = &self.origin {
            if !self.can_write() {
                return Err(DENIED);
            }
            origin.assign(&self.entry);
        }
        match &self.backing {
            Some(backing) if self.can_write() => backing.write(self.target()),
            _ => Ok(()),
        }
    }
}

type This = Object<Storage>;

static STORAGE_TABLE: Table<18> = Table([
    storage_query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    create_stream as *const (),
    open_stream as *const (),
    create_storage as *const (),
    open_storage as *const (),
    copy_to as *const (),
    move_element as *const (),
    commit as *const (),
    revert as *const (),
    enumerate as *const (),
    destroy_element as *const (),
    rename_element as *const (),
    set_times as *const (),
    set_class as *const (),
    set_state as *const (),
    storage_stat as *const (),
]);

fn new_storage(entry: Arc<Entry>, backing: Option<Backing>, mode: u32) -> u64 {
    entry.is_open.store(true, Relaxed);
    let (entry, origin) = match mode & mode::TRANSACTED {
        0 => (entry, None),
        _ => (Arc::new(entry.copy()), Some(entry)),
    };
    let storage = Storage {
        entry,
        origin,
        backing,
        mode,
    };
    Object::create(&STORAGE_TABLE, storage)
}

unsafe fn at<'a>(this: u64) -> &'a Storage {
    unsafe { &This::at(this).data }
}

/// Gives an object, or a zero and the failure.
unsafe fn give(target: *mut u64, object: Done<u64>) -> i32 {
    if target.is_null() {
        if let Ok(object) = object {
            unsafe { release(object) };
        }
        return BAD_POINTER;
    }
    unsafe { *target = *object.as_ref().unwrap_or(&0) };
    object.err().unwrap_or(S_OK)
}

/// The name of something inside. It cannot contain the signs used in paths.
unsafe fn read_name(name: *const u16) -> Done<Vec<u16>> {
    if name.is_null() {
        return Err(BAD_NAME);
    }
    // SAFETY: it ends in a null.
    let name = unsafe {
        let length = (0..NAME_ROOM).take_while(|&at| *name.add(at) != 0).count();
        core::slice::from_raw_parts(name, length)
    };
    let is_forbidden = |&unit: &u16| b"\\/:!".iter().any(|&sign| sign as u16 == unit);
    match name.is_empty() || name.len() == NAME_ROOM || name.iter().any(is_forbidden) {
        true => Err(BAD_NAME),
        false => Ok(name.to_vec()),
    }
}

/// What is inside can only be opened exclusively.
fn check_mode(own: &Storage, mode: u32) -> Done {
    if mode & mode::SHARE != mode::EXCLUSIVE {
        return Err(BAD_FLAG);
    }
    match mode & mode::ACCESS {
        mode::READ => Ok(()),
        1 | 2 if own.can_write() => Ok(()),
        1 | 2 => Err(DENIED),
        _ => Err(BAD_FLAG),
    }
}

fn wrap(entry: Arc<Entry>, mode: u32) -> u64 {
    match entry.is_storage {
        true => new_storage(entry, None, mode),
        false => new_stream(entry, mode),
    }
}

unsafe fn create_child(this: u64, name: *const u16, mode: u32, is_storage: bool) -> Done<u64> {
    let own = unsafe { at(this) };
    let name = unsafe { read_name(name) }?;
    own.writable()?;
    check_mode(own, mode)?;
    if let Some(old) = own.entry.find(&name) {
        if mode & mode::CREATE == 0 {
            return Err(ALREADY_EXISTS);
        }
        remove(&own.entry, &old);
    }
    let time = now();
    let about = About {
        name,
        times: [time; 2],
        ..About::default()
    };
    let entry = Arc::new(Entry::new(is_storage, about, Vec::new()));
    own.entry.children.lock().push(entry.clone());
    Ok(wrap(entry, mode))
}

unsafe fn open_child(this: u64, name: *const u16, mode: u32, is_storage: bool) -> Done<u64> {
    let own = unsafe { at(this) };
    let name = unsafe { read_name(name) }?;
    own.usable()?;
    check_mode(own, mode)?;
    let entry = own.entry.find(&name).ok_or(NOT_FOUND)?;
    if entry.is_storage != is_storage {
        return Err(NOT_FOUND);
    }
    if entry.is_open.load(Relaxed) {
        return Err(DENIED);
    }
    Ok(wrap(entry, mode))
}

/// Removes something from a folder. It is no longer of use to whoever had it open.
fn remove(folder: &Entry, gone: &Arc<Entry>) {
    fn mark(entry: &Entry) {
        entry.is_gone.store(true, Relaxed);
        entry.children.lock().iter().for_each(|child| mark(child));
    }
    mark(gone);
    let mut children = folder.children.lock();
    children.retain(|child| !Arc::ptr_eq(child, gone));
}

unsafe extern "system" fn storage_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        // The document's properties are given by another object.
        if !target.is_null() && guid(id) == crate::propset::SET_STORAGE {
            *target = crate::propset::sets_of(this);
            return S_OK;
        }
        query(this, id, target, &[STORAGE])
    }
}

unsafe extern "system" fn create_stream(
    this: u64,
    name: *const u16,
    mode: u32,
    _: u32,
    _: u32,
    target: *mut u64,
) -> i32 {
    unsafe { give(target, create_child(this, name, mode, false)) }
}

unsafe extern "system" fn open_stream(
    this: u64,
    name: *const u16,
    _: u64,
    mode: u32,
    _: u32,
    target: *mut u64,
) -> i32 {
    unsafe { give(target, open_child(this, name, mode, false)) }
}

unsafe extern "system" fn create_storage(
    this: u64,
    name: *const u16,
    mode: u32,
    _: u32,
    _: u32,
    target: *mut u64,
) -> i32 {
    unsafe { give(target, create_child(this, name, mode, true)) }
}

unsafe extern "system" fn open_storage(
    this: u64,
    name: *const u16,
    _priority: u64,
    mode: u32,
    _exclude: u64,
    _: u32,
    target: *mut u64,
) -> i32 {
    unsafe { give(target, open_child(this, name, mode, true)) }
}

type Create = unsafe extern "system" fn(u64, *const u16, u32, u32, u32, *mut u64) -> i32;
type Write = unsafe extern "system" fn(u64, *const u8, u32, *mut u32) -> i32;
const CREATE_STREAM: usize = 3;
const CREATE_STORAGE: usize = 5;
/// For what is done in the other folder when copying.
const FOR_COPY: u32 = mode::CREATE | mode::WRITE | mode::EXCLUSIVE;

/// Copies something into another folder, which may belong to another program.
unsafe fn copy_entry(entry: &Entry, target: u64, name: &[u16]) -> Done {
    let name: Vec<u16> = name.iter().copied().chain([0]).collect();
    let slot = match entry.is_storage {
        true => CREATE_STORAGE,
        false => CREATE_STREAM,
    };
    unsafe {
        let mut made = 0;
        let create = method::<Create>(target, slot);
        match create(target, name.as_ptr(), FOR_COPY, 0, 0, &mut made) {
            S_OK => {}
            status => return Err(status),
        }
        let result = match entry.is_storage {
            true => copy_about(entry, made).and_then(|()| copy_children(entry, made, &|_, _| true)),
            false => {
                let data = entry.data.lock().clone();
                let mut done = 0;
                let write = method::<Write>(made, 4);
                match write(made, data.as_ptr(), data.len() as u32, &mut done) {
                    S_OK => Ok(()),
                    status => Err(status),
                }
            }
        };
        release(made);
        result
    }
}

unsafe fn copy_about(entry: &Entry, target: u64) -> Done {
    type SetClass = unsafe extern "system" fn(u64, *const [u8; 16]) -> i32;
    type SetState = unsafe extern "system" fn(u64, u32, u32) -> i32;
    let about = entry.about.lock().clone();
    unsafe {
        let status = method::<SetClass>(target, 15)(target, &about.class);
        if status < 0 {
            return Err(status);
        }
        method::<SetState>(target, 16)(target, about.state, u32::MAX);
    }
    Ok(())
}

unsafe fn copy_children(
    entry: &Entry,
    target: u64,
    is_wanted: &dyn Fn(&Entry, &[u16]) -> bool,
) -> Done {
    let children = entry.children.lock().clone();
    for child in children {
        let name = child.about.lock().name.clone();
        if is_wanted(&child, &name) {
            unsafe { copy_entry(&child, target, &name) }?;
        }
    }
    Ok(())
}

unsafe extern "system" fn copy_to(
    this: u64,
    count: u32,
    interfaces: *const Guid,
    names: *const *const u16,
    target: u64,
) -> i32 {
    if target == 0 {
        return BAD_POINTER;
    }
    let (mut no_storages, mut no_streams) = (false, false);
    let mut excluded = Vec::new();
    unsafe {
        for at in 0..count as usize {
            match guid(interfaces.add(at).cast()) {
                STORAGE => no_storages = true,
                STREAM => no_streams = true,
                _ => {}
            }
        }
        // A list of names that ends in a null.
        if !names.is_null() {
            let list = (0..).map(|at| *names.add(at));
            for name in list.take_while(|name| !name.is_null()) {
                excluded.extend(read_name(name));
            }
        }
        let own = at(this);
        let is_wanted = |entry: &Entry, name: &[u16]| {
            let is_out = if entry.is_storage {
                no_storages
            } else {
                no_streams
            };
            !is_out && !excluded.iter().any(|other| compound::same(other, name))
        };
        let copy = || {
            own.usable()?;
            copy_about(&own.entry, target)?;
            copy_children(&own.entry, target, &is_wanted)
        };
        status(copy())
    }
}

unsafe extern "system" fn move_element(
    this: u64,
    name: *const u16,
    target: u64,
    new_name: *const u16,
    flags: u32,
) -> i32 {
    const COPY: u32 = 1;
    if target == 0 {
        return BAD_POINTER;
    }
    let action = || unsafe {
        let own = at(this);
        let name = read_name(name)?;
        let new_name = match new_name.is_null() {
            true => name.clone(),
            false => read_name(new_name)?,
        };
        if flags & COPY == 0 {
            own.writable()?;
        }
        let entry = own.entry.find(&name).ok_or(NOT_FOUND)?;
        if entry.is_open.load(Relaxed) {
            return Err(DENIED);
        }
        copy_entry(&entry, target, &new_name)?;
        if flags & COPY == 0 {
            remove(&own.entry, &entry);
        }
        Ok(())
    };
    status(action())
}

unsafe extern "system" fn commit(this: u64, _flags: u32) -> i32 {
    status(unsafe { at(this) }.commit())
}

/// Goes back to the last thing committed. Without transactions there is nothing to go back to.
unsafe extern "system" fn revert(this: u64) -> i32 {
    let own = unsafe { at(this) };
    if let Some(origin) = &own.origin {
        fn mark(entry: &Entry) {
            entry.is_gone.store(true, Relaxed);
            entry.children.lock().iter().for_each(|child| mark(child));
        }
        let children = own.entry.children.lock().clone();
        children.iter().for_each(|child| mark(child));
        own.entry.assign(origin);
    }
    status(own.usable())
}

unsafe extern "system" fn destroy_element(this: u64, name: *const u16) -> i32 {
    let action = || {
        let own = unsafe { at(this) };
        let name = unsafe { read_name(name) }?;
        own.writable()?;
        let entry = own.entry.find(&name).ok_or(NOT_FOUND)?;
        remove(&own.entry, &entry);
        Ok(())
    };
    status(action())
}

unsafe extern "system" fn rename_element(this: u64, old: *const u16, new: *const u16) -> i32 {
    let action = || {
        let own = unsafe { at(this) };
        let (old, new) = unsafe { (read_name(old)?, read_name(new)?) };
        own.writable()?;
        let entry = own.entry.find(&old);
        // The first thing Windows looks at is whether the new one is taken.
        if let Some(other) = own.entry.find(&new)
            && !entry
                .as_ref()
                .is_some_and(|entry| Arc::ptr_eq(&other, entry))
        {
            return Err(DENIED);
        }
        let entry = entry.ok_or(NOT_FOUND)?;
        entry.about.lock().name = new;
        Ok(())
    };
    status(action())
}

/// The read one is not stored. Without a name, they are those of the folder itself.
unsafe extern "system" fn set_times(
    this: u64,
    name: *const u16,
    created: *const u64,
    _read: *const u64,
    changed: *const u64,
) -> i32 {
    let action = || {
        let own = unsafe { at(this) };
        own.writable()?;
        let entry = match name.is_null() {
            true => own.entry.clone(),
            false => {
                let name = unsafe { read_name(name) }?;
                own.entry.find(&name).ok_or(NOT_FOUND)?
            }
        };
        let mut about = entry.about.lock();
        for (kept, given) in about.times.iter_mut().zip([created, changed]) {
            if !given.is_null() {
                // SAFETY: it is a `FILETIME`.
                *kept = unsafe { given.read_unaligned() };
            }
        }
        Ok(())
    };
    status(action())
}

unsafe extern "system" fn set_class(this: u64, class: *const [u8; 16]) -> i32 {
    let own = unsafe { at(this) };
    if class.is_null() {
        return BAD_POINTER;
    }
    if let Err(status) = own.writable() {
        return status;
    }
    own.entry.about.lock().class = unsafe { *class };
    S_OK
}

unsafe extern "system" fn set_state(this: u64, bits: u32, mask: u32) -> i32 {
    let own = unsafe { at(this) };
    if let Err(status) = own.writable() {
        return status;
    }
    let mut about = own.entry.about.lock();
    about.state = about.state & !mask | bits & mask;
    S_OK
}

/// What is known about something inside. The name is freed by whoever requests it.
unsafe fn describe(entry: &Entry, target: *mut Statistics, mode: u32, with_name: bool) -> i32 {
    if target.is_null() {
        return BAD_POINTER;
    }
    let about = entry.about.lock().clone();
    let mut name = ptr::null_mut();
    if with_name {
        let units: Vec<u16> = about.name.iter().copied().chain([0]).collect();
        name = CoTaskMemAlloc(units.len() * 2).cast::<u16>();
        if name.is_null() {
            return E_OUTOFMEMORY;
        }
        // SAFETY: exactly that has just been allocated.
        unsafe { name.copy_from(units.as_ptr(), units.len()) };
    }
    let [created, changed] = match entry.is_storage {
        true => about.times,
        false => [0; 2],
    };
    unsafe {
        *target = Statistics {
            name,
            kind: if entry.is_storage {
                KIND_STORAGE
            } else {
                KIND_STREAM
            },
            size: entry.data.lock().len() as u64,
            times: [changed, created, 0],
            mode,
            class: about.class,
            state: about.state,
            ..Statistics::EMPTY
        };
    }
    S_OK
}

const NO_NAME: u32 = 1;

unsafe extern "system" fn storage_stat(this: u64, target: *mut Statistics, flags: u32) -> i32 {
    let own = unsafe { at(this) };
    if let Err(status) = own.usable() {
        return status;
    }
    unsafe { describe(&own.entry, target, own.mode, flags & NO_NAME == 0) }
}

// --- What there is in a folder ---

struct List {
    entries: Vec<Arc<Entry>>,
    at: Lock<usize>,
}

type Listed = Object<List>;

static LIST_TABLE: Table<7> = Table([
    list_query as *const (),
    Listed::add_reference as *const (),
    Listed::release as *const (),
    list_next as *const (),
    list_skip as *const (),
    list_reset as *const (),
    list_copy as *const (),
]);

unsafe extern "system" fn enumerate(this: u64, _: u32, _: u64, _: u32, target: *mut u64) -> i32 {
    let own = unsafe { at(this) };
    let list = own.usable().map(|()| {
        let list = List {
            entries: own.entry.children.lock().clone(),
            at: Lock::new(0),
        };
        Object::create(&LIST_TABLE, list)
    });
    unsafe { give(target, list) }
}

unsafe extern "system" fn list_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[ENUMERATOR]) }
}

unsafe extern "system" fn list_next(
    this: u64,
    count: u32,
    target: *mut Statistics,
    done: *mut u32,
) -> i32 {
    if target.is_null() {
        return BAD_POINTER;
    }
    let list = unsafe { &Listed::at(this).data };
    let mut at = list.at.lock();
    let mut given = 0;
    while given < count
        && let Some(entry) = list.entries.get(*at)
    {
        let status = unsafe { describe(entry, target.add(given as usize), 0, true) };
        if status != S_OK {
            return status;
        }
        *at += 1;
        given += 1;
    }
    if !done.is_null() {
        unsafe { *done = given };
    }
    if given == count { S_OK } else { S_FALSE }
}

unsafe extern "system" fn list_skip(this: u64, count: u32) -> i32 {
    let list = unsafe { &Listed::at(this).data };
    let mut at = list.at.lock();
    let wanted = *at + count as usize;
    *at = wanted.min(list.entries.len());
    if *at == wanted { S_OK } else { S_FALSE }
}

unsafe extern "system" fn list_reset(this: u64) -> i32 {
    *unsafe { &Listed::at(this).data }.at.lock() = 0;
    S_OK
}

unsafe extern "system" fn list_copy(this: u64, target: *mut u64) -> i32 {
    let list = unsafe { &Listed::at(this).data };
    let twin = List {
        entries: list.entries.clone(),
        at: Lock::new(*list.at.lock()),
    };
    unsafe { give(target, Ok(Object::create(&LIST_TABLE, twin))) }
}

// --- The inner files ---

/// While one remains, nobody else can open it.
struct Opened(Arc<Entry>);

impl Drop for Opened {
    fn drop(&mut self) {
        self.0.is_open.store(false, Relaxed);
    }
}

struct Stream {
    /// The duplicates share it.
    opened: Arc<Opened>,
    at: Lock<u64>,
    mode: u32,
}

impl Stream {
    fn entry(&self) -> Done<&Entry> {
        let entry = &self.opened.0;
        match entry.is_gone.load(Relaxed) {
            true => Err(REVERTED),
            false => Ok(entry),
        }
    }

    fn writable(&self) -> Done<&Entry> {
        let entry = self.entry()?;
        match self.mode & mode::ACCESS {
            mode::READ => Err(DENIED),
            _ => Ok(entry),
        }
    }

    fn take(&self, size: u64) -> Done<Vec<u8>> {
        let data = self.entry()?.data.lock();
        let mut at = self.at.lock();
        let start = (*at).min(data.len() as u64) as usize;
        let count = (data.len() - start).min(usize::try_from(size).unwrap_or(usize::MAX));
        *at += count as u64;
        Ok(data[start..start + count].to_vec())
    }
}

type Flow = Object<Stream>;

static STREAM_TABLE: Table<14> = Table([
    stream_query as *const (),
    Flow::add_reference as *const (),
    Flow::release as *const (),
    stream_read as *const (),
    stream_write as *const (),
    stream_seek as *const (),
    stream_set_size as *const (),
    stream_copy as *const (),
    stream_commit as *const (),
    stream_revert as *const (),
    stream_lock as *const (),
    stream_lock as *const (),
    stream_stat as *const (),
    stream_twin as *const (),
]);

fn new_stream(entry: Arc<Entry>, mode: u32) -> u64 {
    entry.is_open.store(true, Relaxed);
    let stream = Stream {
        opened: Arc::new(Opened(entry)),
        at: Lock::new(0),
        mode,
    };
    Object::create(&STREAM_TABLE, stream)
}

unsafe fn flow<'a>(this: u64) -> &'a Stream {
    unsafe { &Flow::at(this).data }
}

unsafe fn tell<T>(target: *mut T, value: T) {
    if !target.is_null() {
        unsafe { target.write_unaligned(value) };
    }
}

unsafe extern "system" fn stream_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[SEQUENTIAL, STREAM]) }
}

unsafe extern "system" fn stream_read(
    this: u64,
    target: *mut u8,
    size: u32,
    done: *mut u32,
) -> i32 {
    if target.is_null() {
        return BAD_POINTER;
    }
    unsafe {
        let part = match flow(this).take(size as u64) {
            Ok(part) => part,
            Err(status) => return status,
        };
        target.copy_from(part.as_ptr(), part.len());
        tell(done, part.len() as u32);
    }
    S_OK
}

/// What fits in a document with sectors of 512 bytes.
const LARGEST: u64 = 0x7FFF_0000;

unsafe extern "system" fn stream_write(
    this: u64,
    source: *const u8,
    size: u32,
    done: *mut u32,
) -> i32 {
    if source.is_null() && size != 0 {
        return BAD_POINTER;
    }
    unsafe {
        tell(done, 0);
        let stream = flow(this);
        let entry = match stream.writable() {
            Ok(entry) => entry,
            Err(status) => return status,
        };
        if size == 0 {
            return S_OK;
        }
        let mut data = entry.data.lock();
        let mut at = stream.at.lock();
        let end = match at.checked_add(size as u64) {
            Some(end @ ..=LARGEST) => end as usize,
            _ => return FULL,
        };
        if data.len() < end {
            data.resize(end, 0);
        }
        let source = core::slice::from_raw_parts(source, size as usize);
        data[*at as usize..end].copy_from_slice(source);
        *at = end as u64;
        tell(done, size);
    }
    S_OK
}

unsafe extern "system" fn stream_seek(this: u64, distance: i64, from: u32, new: *mut u64) -> i32 {
    let stream = unsafe { flow(this) };
    let length = match stream.entry() {
        Ok(entry) => entry.data.lock().len() as u64,
        Err(status) => return status,
    };
    let mut at = stream.at.lock();
    let start = match from {
        0 => 0,
        1 => *at,
        2 => length,
        _ => return INVALID_FUNCTION,
    };
    let Some(wanted) = start.checked_add_signed(distance) else {
        return INVALID_FUNCTION;
    };
    *at = wanted;
    unsafe { tell(new, wanted) };
    S_OK
}

unsafe extern "system" fn stream_set_size(this: u64, size: u64) -> i32 {
    match unsafe { flow(this) }.writable() {
        Ok(_) if size > LARGEST => FULL,
        Ok(entry) => {
            entry.data.lock().resize(size as usize, 0);
            S_OK
        }
        Err(status) => status,
    }
}

unsafe extern "system" fn stream_copy(
    this: u64,
    target: u64,
    size: u64,
    taken: *mut u64,
    given: *mut u64,
) -> i32 {
    if target == 0 {
        return BAD_POINTER;
    }
    unsafe {
        let part = match flow(this).take(size) {
            Ok(part) => part,
            Err(status) => return status,
        };
        let mut done = 0;
        let write = method::<Write>(target, 4);
        let status = write(target, part.as_ptr(), part.len() as u32, &mut done);
        tell(taken, part.len() as u64);
        tell(given, done as u64);
        status
    }
}

/// It is saved with its folder.
unsafe extern "system" fn stream_commit(this: u64, _: u32) -> i32 {
    unsafe { flow(this) }.entry().err().unwrap_or(S_OK)
}

extern "system" fn stream_revert(_: u64) -> i32 {
    S_OK
}

extern "system" fn stream_lock(_: u64, _: u64, _: u64, _: u32) -> i32 {
    INVALID_FUNCTION
}

unsafe extern "system" fn stream_stat(this: u64, target: *mut Statistics, flags: u32) -> i32 {
    let stream = unsafe { flow(this) };
    match stream.entry() {
        Ok(entry) => unsafe { describe(entry, target, stream.mode, flags & NO_NAME == 0) },
        Err(status) => status,
    }
}

unsafe extern "system" fn stream_twin(this: u64, target: *mut u64) -> i32 {
    let stream = unsafe { flow(this) };
    let twin = stream.entry().map(|_| {
        let twin = Stream {
            opened: stream.opened.clone(),
            at: Lock::new(*stream.at.lock()),
            mode: stream.mode,
        };
        Object::create(&STREAM_TABLE, twin)
    });
    unsafe { give(target, twin) }
}

// --- Making and opening them ---

const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;

unsafe fn open_file(name: *const u16, mode: u32, how: u32) -> Done<Place> {
    const READ: u32 = 0x8000_0000;
    const WRITE: u32 = 0x4000_0000;
    const DELETE: u32 = 0x1_0000;
    const DELETE_ON_CLOSE: u32 = 0x0400_0000;
    // To change it, it must have been read first.
    let mut access = match mode & mode::ACCESS {
        mode::READ => READ,
        1 | 2 => READ | WRITE,
        _ => return Err(BAD_FLAG),
    };
    let sharing = match mode & mode::SHARE {
        mode::EXCLUSIVE => 0,
        mode::DENY_WRITE => 1,
        mode::DENY_READ => 2,
        _ => 7,
    };
    let mut flags = 0;
    if mode & mode::DELETE_AFTER != 0 {
        flags |= DELETE_ON_CLOSE;
        access |= DELETE;
    }
    // SAFETY: the text ends in a null.
    match unsafe { CreateFileW(name, access, sharing, 0, how, flags, 0) } {
        u64::MAX => Err(last_failure()),
        file => Ok(Place::File(file)),
    }
}

/// A new, empty document, which is already written.
fn create(place: Place, mode: u32) -> Done<u64> {
    let time = now();
    let about = About {
        name: "Root Entry".encode_utf16().collect(),
        times: [time; 2],
        ..About::default()
    };
    let backing = Backing {
        place,
        written: Lock::new(Vec::new()),
    };
    let entry = Entry::new(true, about, Vec::new());
    backing.write(&entry)?;
    Ok(new_storage(Arc::new(entry), Some(backing), mode))
}

fn open(place: Place, mode: u32) -> Done<u64> {
    let backing = Backing {
        place,
        written: Lock::new(Vec::new()),
    };
    let data = backing.read()?;
    if !data.starts_with(&compound::SIGNATURE) {
        // It is what Windows answers when the file is of another kind.
        return Err(ALREADY_EXISTS);
    }
    let entry = compound::read(&data).ok_or(BAD_HEADER)?;
    // If nobody changes anything, the file is not touched.
    *backing.written.lock() = compound::write(&entry);
    Ok(new_storage(Arc::new(entry), Some(backing), mode))
}

unsafe fn create_named(name: *const u16, mode: u32) -> Done<u64> {
    if mode & mode::ACCESS == mode::READ {
        return Err(BAD_FLAG);
    }
    let how = match mode & mode::CREATE {
        0 => CREATE_NEW,
        _ => CREATE_ALWAYS,
    };
    let place = match name.is_null() {
        true => Place::Nowhere,
        false => unsafe { open_file(name, mode, how) }?,
    };
    create(place, mode)
}

unsafe fn open_named(name: *const u16, mode: u32) -> Done<u64> {
    if name.is_null() {
        return Err(BAD_NAME);
    }
    open(unsafe { open_file(name, mode, OPEN_EXISTING) }?, mode)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgCreateDocfile(
    name: *const u16,
    mode: u32,
    _reserved: u32,
    target: *mut u64,
) -> i32 {
    unsafe { give(target, create_named(name, mode)) }
}

/// The forms that can be requested: the usual one, any, and that of documents.
fn is_known(format: u32) -> bool {
    matches!(format, 0 | 4 | 5)
}

/// As a folder (`IStorage`) or as property sets. Says whether it is the latter.
unsafe fn is_wanted(format: u32, id: *const Guid) -> Done<bool> {
    if !is_known(format) || id.is_null() {
        return Err(E_INVALIDARG);
    }
    match unsafe { guid(id.cast()) } {
        STORAGE => Ok(false),
        crate::propset::SET_STORAGE => Ok(true),
        _ => Err(E_NOINTERFACE),
    }
}

/// The sets take ownership of the storage.
unsafe fn as_wanted(storage: u64, are_sets: bool) -> u64 {
    if !are_sets {
        return storage;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let sets = crate::propset::sets_of(storage);
        release(storage);
        sets
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgCreateStorageEx(
    name: *const u16,
    mode: u32,
    format: u32,
    _attributes: u32,
    _options: u64,
    _descriptor: u64,
    id: *const Guid,
    target: *mut u64,
) -> i32 {
    unsafe {
        let made = is_wanted(format, id)
            .and_then(|are_sets| Ok(as_wanted(create_named(name, mode)?, are_sets)));
        give(target, made)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgOpenStorage(
    name: *const u16,
    _priority: u64,
    mode: u32,
    _exclude: u64,
    _reserved: u32,
    target: *mut u64,
) -> i32 {
    unsafe { give(target, open_named(name, mode)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgOpenStorageEx(
    name: *const u16,
    mode: u32,
    format: u32,
    _attributes: u32,
    _options: u64,
    _reserved: u64,
    id: *const Guid,
    target: *mut u64,
) -> i32 {
    unsafe {
        let opened = is_wanted(format, id)
            .and_then(|are_sets| Ok(as_wanted(open_named(name, mode)?, are_sets)));
        give(target, opened)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgCreateDocfileOnILockBytes(
    bytes: u64,
    mode: u32,
    _reserved: u32,
    target: *mut u64,
) -> i32 {
    if bytes == 0 {
        return BAD_POINTER;
    }
    unsafe {
        add_reference(bytes);
        give(target, create(Place::Bytes(bytes), mode))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgOpenStorageOnILockBytes(
    bytes: u64,
    _priority: u64,
    mode: u32,
    _exclude: u64,
    _reserved: u32,
    target: *mut u64,
) -> i32 {
    if bytes == 0 {
        return BAD_POINTER;
    }
    unsafe {
        add_reference(bytes);
        give(target, open(Place::Bytes(bytes), mode))
    }
}

/// Changes the dates of a document without fully opening it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgSetTimes(
    name: *const u16,
    created: *const u64,
    read: *const u64,
    changed: *const u64,
) -> i32 {
    let mut storage = 0;
    unsafe {
        let mode = 2 | mode::EXCLUSIVE;
        let status = StgOpenStorage(name, 0, mode, 0, 0, &mut storage);
        if status != S_OK {
            return status;
        }
        let status = set_times(storage, ptr::null(), created, read, changed);
        release(storage);
        status
    }
}
