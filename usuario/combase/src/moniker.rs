//! Objects with a name: the names (`IMoniker`), the list of those that are running
//! (`IRunningObjectTable`) and what is kept track of while looking for one (`IBindCtx`).
//!
//! There are names of files, items and classes; those made of others are in `composite`. Each
//! program has its own list: the objects of others are not seen.

use crate::object::{Object, Table, add_reference, guid, interface, method, query, release};
use crate::{CoTaskMemAlloc, E_INVALIDARG, Guid, S_FALSE, S_OK};
use alloc::vec::Vec;
use comun::user::Lock;
use core::slice;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const MK_E_UNAVAILABLE: i32 = 0x8004_01E3_u32 as i32;
const MK_S_REDUCED_TO_SELF: i32 = 0x0004_01E2;
const MK_S_MONIKERALREADYREGISTERED: i32 = 0x0004_01E7;

const PERSIST: u128 = interface(0x10C);
const PERSIST_STREAM: u128 = interface(0x109);
const MONIKER: u128 = interface(0xF);
pub const INTERFACES: [u128; 3] = [PERSIST, PERSIST_STREAM, MONIKER];
const ENUMERATOR: u128 = interface(0x102);
const RUNNING: u128 = interface(0x10);
const CONTEXT: u128 = interface(0xE);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTimeAsFileTime(time: *mut u64);
    fn lstrlenW(text: *const u16) -> i32;
}

pub unsafe fn text(source: *const u16) -> Vec<u16> {
    match source.is_null() {
        true => Vec::new(),
        false => unsafe { slice::from_raw_parts(source, lstrlenW(source) as usize) }.to_vec(),
    }
}

/// A list of objects, each with its reference.
pub struct List(pub Vec<u64>);

impl List {
    pub unsafe fn copy(objects: &[u64]) -> Self {
        for object in objects {
            unsafe { add_reference(*object) };
        }
        Self(objects.to_vec())
    }
}

impl Drop for List {
    fn drop(&mut self) {
        for object in &self.0 {
            // SAFETY: it is the reference that was taken.
            unsafe { release(*object) };
        }
    }
}

// --- `IMoniker` ---

#[derive(Clone, Copy)]
pub enum Kind {
    File,
    Item,
    Class(Guid),
    /// The one that cancels the one in front of it.
    Anti,
}

impl Kind {
    fn class(self) -> u128 {
        match self {
            Self::File => interface(0x303),
            Self::Item => interface(0x304),
            Self::Class(_) => interface(0x31A),
            Self::Anti => interface(0x305),
        }
    }
}

pub struct Name {
    kind: Kind,
    /// Whole, with the sign that separates it from what comes before.
    text: Vec<u16>,
}

impl Name {
    pub fn create(kind: Kind, text: Vec<u16>) -> u64 {
        Object::create(&NAME_TABLE, Self { kind, text })
    }
}

type This = Object<Name>;

/// Whether it is one of those here that cancel the one in front.
pub unsafe fn is_anti(name: u64) -> bool {
    // SAFETY: the caller guarantees it.
    unsafe { matches!(This::at(name).data.kind, Kind::Anti) }
}

static NAME_TABLE: Table<23> = Table([
    name_query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    name_class as *const (),
    name_is_dirty as *const (),
    not_done as *const (), // leerlo
    not_done as *const (), // guardarlo
    not_done as *const (), // what it would take
    name_bind as *const (),
    name_storage as *const (),
    name_reduce as *const (),
    crate::composite::compose as *const (),
    name_parts as *const (),
    name_is_equal as *const (),
    name_hash as *const (),
    name_is_running as *const (),
    name_changed as *const (),
    crate::relative::inverse as *const (),
    crate::relative::common as *const (),
    crate::relative::relative as *const (),
    name_show as *const (),
    not_done as *const (), // read it from a text
    name_is_system as *const (),
]);

/// The caller cleans up the stack, so it works for any number of arguments.
pub extern "system" fn not_done(_: u64) -> i32 {
    E_NOTIMPL
}

unsafe fn create(kind: Kind, text: Vec<u16>, target: *mut u64) -> i32 {
    unsafe { *target = Name::create(kind, text) };
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileMoniker(path: *const u16, target: *mut u64) -> i32 {
    if path.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { create(Kind::File, text(path), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateItemMoniker(
    mark: *const u16,
    item: *const u16,
    target: *mut u64,
) -> i32 {
    if item.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { create(Kind::Item, [text(mark), text(item)].concat(), target) }
}

unsafe extern "system" fn name_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &INTERFACES) }
}

unsafe extern "system" fn name_class(this: u64, target: *mut Guid) -> i32 {
    unsafe { *target = This::at(this).data.kind.class().into() };
    S_OK
}

extern "system" fn name_is_dirty(_: u64) -> i32 {
    S_FALSE
}

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;

/// Only what is already running, or the factory of a class, is found.
unsafe extern "system" fn name_bind(
    this: u64,
    _context: u64,
    _left: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if let Kind::Class(class) = &This::at(this).data.kind {
            return crate::others::factory(class, id, target);
        }
        let mut object = 0;
        if running_find(TABLE_OBJECT as u64, this, &mut object) != S_OK {
            return MK_E_UNAVAILABLE;
        }
        let status = method::<Query>(object, 0)(object, id, target);
        release(object);
        status
    }
}

unsafe extern "system" fn name_storage(
    _: u64,
    _: u64,
    _: u64,
    _: *const u8,
    target: *mut u64,
) -> i32 {
    const MK_E_NOSTORAGE: i32 = 0x8004_01ED_u32 as i32;
    unsafe { *target = 0 };
    MK_E_NOSTORAGE
}

/// It cannot be said in a shorter way.
unsafe extern "system" fn name_reduce(
    this: u64,
    _context: u64,
    _how: u32,
    _left: *mut u64,
    target: *mut u64,
) -> i32 {
    unsafe {
        add_reference(this);
        *target = this;
    }
    MK_S_REDUCED_TO_SELF
}

/// It is not made of others.
unsafe extern "system" fn name_parts(_: u64, _forward: i32, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    S_OK
}

fn upper(text: &[u16]) -> impl Iterator<Item = char> {
    let letters = char::decode_utf16(text.iter().copied());
    letters.flat_map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER).to_uppercase())
}

/// Equal if they are of the same class and have the same name. It also works with the program's.
unsafe extern "system" fn name_is_equal(this: u64, other: u64) -> i32 {
    type Class = unsafe extern "system" fn(u64, *mut Guid) -> i32;
    type Show = unsafe extern "system" fn(u64, u64, u64, *mut *mut u16) -> i32;
    if other == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let own = &This::at(this).data;
        let mut class = Guid::from(0);
        let status = method::<Class>(other, 3)(other, &mut class);
        if status != S_OK || guid((&raw const class).cast()) != own.kind.class() {
            return S_FALSE;
        }
        let mut shown = core::ptr::null_mut();
        if method::<Show>(other, 20)(other, 0, 0, &mut shown) != S_OK {
            return S_FALSE;
        }
        let same = upper(&text(shown)).eq(upper(&own.text));
        crate::CoTaskMemFree(shown.cast());
        if same { S_OK } else { S_FALSE }
    }
}

unsafe extern "system" fn name_hash(this: u64, target: *mut u32) -> i32 {
    let name = unsafe { &This::at(this).data };
    let mix = |hash: u32, c: char| hash.wrapping_mul(31).wrapping_add(c as u32);
    unsafe { *target = upper(&name.text).fold(0, mix) };
    S_OK
}

unsafe extern "system" fn name_is_running(this: u64, _context: u64, _left: u64, _new: u64) -> i32 {
    unsafe { running_is(TABLE_OBJECT as u64, this) }
}

unsafe extern "system" fn name_changed(
    this: u64,
    _context: u64,
    _left: u64,
    target: *mut u64,
) -> i32 {
    unsafe { running_changed(TABLE_OBJECT as u64, this, target) }
}

unsafe extern "system" fn name_show(
    this: u64,
    _context: u64,
    _left: u64,
    target: *mut *mut u16,
) -> i32 {
    unsafe {
        let name = &This::at(this).data.text;
        let copy = CoTaskMemAlloc((name.len() + 1) * 2).cast::<u16>();
        *target = copy;
        if copy.is_null() {
            return E_OUTOFMEMORY;
        }
        copy.copy_from_nonoverlapping(name.as_ptr(), name.len());
        copy.add(name.len()).write(0);
    }
    S_OK
}

/// `MKSYS`: which of the Windows types it is.
unsafe extern "system" fn name_is_system(this: u64, target: *mut u32) -> i32 {
    unsafe {
        *target = match This::at(this).data.kind {
            Kind::File => 2,
            Kind::Item => 4,
            Kind::Class(_) => 7,
            Kind::Anti => 3,
        };
    }
    S_OK
}

// --- `IEnumMoniker` ---

struct Walk {
    names: List,
    at: Lock<usize>,
}

/// An enumeration of those names.
pub fn walk(names: List) -> u64 {
    let walk = Walk {
        names,
        at: Lock::new(0),
    };
    Object::create(&WALK_TABLE, walk)
}

static WALK_TABLE: Table<7> = Table([
    walk_query as *const (),
    Object::<Walk>::add_reference as *const (),
    Object::<Walk>::release as *const (),
    walk_next as *const (),
    walk_skip as *const (),
    walk_reset as *const (),
    walk_clone as *const (),
]);

unsafe extern "system" fn walk_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[ENUMERATOR]) }
}

unsafe extern "system" fn walk_next(
    this: u64,
    count: u32,
    target: *mut u64,
    done: *mut u32,
) -> i32 {
    unsafe {
        let walk = &Object::<Walk>::at(this).data;
        let mut at = walk.at.lock();
        let left = &walk.names.0[*at..];
        let given = left.len().min(count as usize);
        for (index, name) in left[..given].iter().enumerate() {
            add_reference(*name);
            *target.add(index) = *name;
        }
        *at += given;
        if !done.is_null() {
            *done = given as u32;
        }
        if given == count as usize {
            S_OK
        } else {
            S_FALSE
        }
    }
}

unsafe extern "system" fn walk_skip(this: u64, count: u32) -> i32 {
    let walk = unsafe { &Object::<Walk>::at(this).data };
    let mut at = walk.at.lock();
    let given = (walk.names.0.len() - *at).min(count as usize);
    *at += given;
    if given == count as usize {
        S_OK
    } else {
        S_FALSE
    }
}

unsafe extern "system" fn walk_reset(this: u64) -> i32 {
    *unsafe { Object::<Walk>::at(this) }.data.at.lock() = 0;
    S_OK
}

unsafe extern "system" fn walk_clone(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let walk = &Object::<Walk>::at(this).data;
        let twin = Walk {
            names: List::copy(&walk.names.0),
            at: Lock::new(*walk.at.lock()),
        };
        *target = Object::create(&WALK_TABLE, twin);
    }
    S_OK
}

// --- `IRunningObjectTable` ---

#[derive(Clone, Copy)]
struct Running {
    cookie: u32,
    object: u64,
    name: u64,
    /// Whether the list keeps it alive. If not, it has to remove itself before being deleted.
    kept: bool,
    changed: u64,
}

static LIST: Lock<Vec<Running>> = Lock::new(Vec::new());

static RUNNING_TABLE: Table<10> = Table([
    running_query as *const (),
    always as *const (),
    always as *const (),
    running_add as *const (),
    running_remove as *const (),
    running_is as *const (),
    running_find as *const (),
    running_touch as *const (),
    running_changed as *const (),
    running_walk as *const (),
]);

/// The only object of this type, which lasts forever.
static TABLE: &Table<10> = &RUNNING_TABLE;
const TABLE_OBJECT: *const &Table<10> = &raw const TABLE;

extern "system" fn always(_: u64) -> u32 {
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRunningObjectTable(_reserved: u32, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = TABLE_OBJECT as u64 };
    S_OK
}

unsafe extern "system" fn running_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RUNNING]) }
}

/// The one that has that name. It is compared without the lock, because it may be the program's.
unsafe fn find(name: u64) -> Option<Running> {
    type IsEqual = unsafe extern "system" fn(u64, u64) -> i32;
    unsafe {
        let (entries, names) = {
            let entries = LIST.lock().clone();
            let names: Vec<u64> = entries.iter().map(|entry| entry.name).collect();
            (entries, List::copy(&names))
        };
        let is = |other: &u64| method::<IsEqual>(*other, 13)(*other, name) == S_OK;
        let at = names.0.iter().position(is)?;
        Some(entries[at])
    }
}

unsafe extern "system" fn running_add(
    _: u64,
    flags: u32,
    object: u64,
    name: u64,
    cookie: *mut u32,
) -> i32 {
    const KEEPS_ALIVE: u32 = 1;
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if object == 0 || name == 0 || cookie.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let was_there = find(name).is_some();
        let kept = flags & KEEPS_ALIVE != 0;
        if kept {
            add_reference(object);
        }
        add_reference(name);
        let mut changed = 0;
        GetSystemTimeAsFileTime(&mut changed);
        let number = NEXT.fetch_add(1, Relaxed);
        LIST.lock().push(Running {
            cookie: number,
            object,
            name,
            kept,
            changed,
        });
        *cookie = number;
        match was_there {
            true => MK_S_MONIKERALREADYREGISTERED,
            false => S_OK,
        }
    }
}

unsafe extern "system" fn running_remove(_: u64, cookie: u32) -> i32 {
    let mut list = LIST.lock();
    let Some(at) = list.iter().position(|entry| entry.cookie == cookie) else {
        return E_INVALIDARG;
    };
    let entry = list.remove(at);
    drop(list);
    unsafe {
        release(entry.name);
        if entry.kept {
            release(entry.object);
        }
    }
    S_OK
}

unsafe extern "system" fn running_is(_: u64, name: u64) -> i32 {
    match unsafe { find(name) } {
        Some(_) => S_OK,
        None => S_FALSE,
    }
}

unsafe extern "system" fn running_find(_: u64, name: u64, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let Some(entry) = find(name) else {
            return MK_E_UNAVAILABLE;
        };
        add_reference(entry.object);
        *target = entry.object;
    }
    S_OK
}

unsafe extern "system" fn running_touch(_: u64, cookie: u32, time: *const u64) -> i32 {
    let mut list = LIST.lock();
    match list.iter_mut().find(|entry| entry.cookie == cookie) {
        Some(entry) => {
            entry.changed = unsafe { time.read_unaligned() };
            S_OK
        }
        None => E_INVALIDARG,
    }
}

unsafe extern "system" fn running_changed(_: u64, name: u64, target: *mut u64) -> i32 {
    match unsafe { find(name) } {
        Some(entry) => {
            unsafe { target.write_unaligned(entry.changed) };
            S_OK
        }
        None => MK_E_UNAVAILABLE,
    }
}

unsafe extern "system" fn running_walk(_: u64, target: *mut u64) -> i32 {
    let names = {
        let list = LIST.lock();
        let names: Vec<u64> = list.iter().map(|entry| entry.name).collect();
        unsafe { List::copy(&names) }
    };
    unsafe { *target = walk(names) };
    S_OK
}

// --- `IBindCtx` ---

/// `BIND_OPTS3`. A program may know only the beginning.
const OPTIONS: usize = 48;

struct Context {
    options: Lock<[u32; OPTIONS / 4]>,
    /// Those that must be kept alive while it lasts.
    bound: Lock<Vec<u64>>,
    /// Those that have been left under a name.
    named: Lock<Vec<(Vec<u16>, u64)>>,
}

impl Drop for Context {
    fn drop(&mut self) {
        let named = core::mem::take(&mut *self.named.lock());
        drop(List(named.into_iter().map(|entry| entry.1).collect()));
        drop(List(core::mem::take(&mut *self.bound.lock())));
    }
}

type Binding = Object<Context>;

static CONTEXT_TABLE: Table<13> = Table([
    context_query as *const (),
    Binding::add_reference as *const (),
    Binding::release as *const (),
    context_keep as *const (),
    context_forget as *const (),
    context_forget_all as *const (),
    context_set_options as *const (),
    context_get_options as *const (),
    context_running as *const (),
    context_set as *const (),
    context_get as *const (),
    not_done as *const (), // the list of names
    context_unset as *const (),
]);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateBindCtx(_reserved: u32, target: *mut u64) -> i32 {
    /// Read and write, and an object from anywhere.
    const MODE: u32 = 2;
    const ANYWHERE: u32 = 0x15;
    if target.is_null() {
        return E_INVALIDARG;
    }
    let mut options = [0; OPTIONS / 4];
    (options[0], options[2], options[5]) = (OPTIONS as u32, MODE, ANYWHERE);
    let context = Context {
        options: Lock::new(options),
        bound: Lock::new(Vec::new()),
        named: Lock::new(Vec::new()),
    };
    unsafe { *target = Object::create(&CONTEXT_TABLE, context) };
    S_OK
}

unsafe extern "system" fn context_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[CONTEXT]) }
}

unsafe extern "system" fn context_keep(this: u64, object: u64) -> i32 {
    if object != 0 {
        unsafe {
            add_reference(object);
            Binding::at(this).data.bound.lock().push(object);
        }
    }
    S_OK
}

unsafe extern "system" fn context_forget(this: u64, object: u64) -> i32 {
    const MK_E_NOTBOUND: i32 = 0x8004_01E9_u32 as i32;
    let mut bound = unsafe { &Binding::at(this).data }.bound.lock();
    let Some(at) = bound.iter().position(|kept| *kept == object) else {
        return MK_E_NOTBOUND;
    };
    bound.remove(at);
    drop(bound);
    unsafe { release(object) };
    S_OK
}

unsafe extern "system" fn context_forget_all(this: u64) -> i32 {
    let bound = core::mem::take(&mut *unsafe { &Binding::at(this).data }.bound.lock());
    drop(List(bound));
    S_OK
}

unsafe extern "system" fn context_set_options(this: u64, source: *const u32) -> i32 {
    unsafe {
        if source.is_null() || !(4..=OPTIONS as u32).contains(&*source) {
            return E_INVALIDARG;
        }
        let mut options = Binding::at(this).data.options.lock();
        let target = options.as_mut_ptr().cast::<u8>();
        target.copy_from_nonoverlapping(source.cast(), *source as usize);
    }
    S_OK
}

unsafe extern "system" fn context_get_options(this: u64, target: *mut u32) -> i32 {
    unsafe {
        if target.is_null() || *target < 4 {
            return E_INVALIDARG;
        }
        let options = Binding::at(this).data.options.lock();
        let size = (*target as usize).min(OPTIONS);
        let source = options.as_ptr().cast::<u8>();
        // Except the size, which is still the one it stated.
        let rest = target.cast::<u8>().add(4);
        rest.copy_from_nonoverlapping(source.add(4), size - 4);
    }
    S_OK
}

unsafe extern "system" fn context_running(_: u64, target: *mut u64) -> i32 {
    unsafe { GetRunningObjectTable(0, target) }
}

pub fn same(left: &[u16], right: &[u16]) -> bool {
    upper(left).eq(upper(right))
}

unsafe extern "system" fn context_set(this: u64, name: *const u16, object: u64) -> i32 {
    if name.is_null() || object == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let name = text(name);
        add_reference(object);
        let mut named = Binding::at(this).data.named.lock();
        let old = named.iter_mut().find(|entry| same(&entry.0, &name));
        let before = match old {
            Some(entry) => core::mem::replace(&mut entry.1, object),
            None => {
                named.push((name, object));
                0
            }
        };
        drop(named);
        release(before);
    }
    S_OK
}

unsafe extern "system" fn context_get(this: u64, name: *const u16, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let name = text(name);
        let named = Binding::at(this).data.named.lock();
        let found = named.iter().find(|entry| same(&entry.0, &name));
        let object = found.map_or(0, |entry| entry.1);
        *target = object;
        if object == 0 {
            return E_FAIL;
        }
        add_reference(object);
    }
    S_OK
}

unsafe extern "system" fn context_unset(this: u64, name: *const u16) -> i32 {
    unsafe {
        let name = text(name);
        let mut named = Binding::at(this).data.named.lock();
        let Some(at) = named.iter().position(|entry| same(&entry.0, &name)) else {
            return E_FAIL;
        };
        let (_, object) = named.remove(at);
        drop(named);
        release(object);
    }
    S_OK
}
