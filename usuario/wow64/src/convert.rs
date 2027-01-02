//! Takes arguments and structures from one kind of code to the other.

use crate::com::{self, Hold, Lent};
use crate::gateway::{original, trampoline};
use crate::signatures::{Code, Layout, Signature, Step};
use crate::{low, read, write};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicUsize, Ordering};

/// Below there are no addresses: they are numbers, like the identifier of a resource.
const LOWEST: u64 = 0x1_0000;
const MOST: usize = 32;

pub fn is_address(value: u32) -> bool {
    value as u64 >= LOWEST && value <= i32::MAX as u32
}

/// Memory of 64-bit code, aligned.
fn room(size: usize) -> Box<[u64]> {
    alloc::vec![0; size.div_ceil(8).max(1)].into()
}

/// What has to last as long as a call, and what is done when it ends.
pub struct Call {
    /// Who keeps the objects that there are inside.
    hold: Hold,
    /// It follows what is inside other things: not in what a function is going to fill, which still has
    /// anything.
    is_deep: bool,
    lent: Vec<Lent>,
    rooms: Vec<Box<[u64]>>,
    /// What a `VARIANT` points to and the function may change: where it is and its copy.
    inside: Vec<(Inside, u32, u64)>,
}

#[derive(Clone, Copy)]
enum Inside {
    Variant,
    Object(&'static str),
    Array,
}

impl Call {
    pub fn new(hold: Hold, is_deep: bool) -> Self {
        Self {
            hold,
            is_deep,
            lent: Vec::new(),
            rooms: Vec::new(),
            inside: Vec::new(),
        }
    }

    fn room(&mut self, size: usize) -> u64 {
        self.rooms.push(room(size));
        self.rooms.last().map_or(0, |room| room.as_ptr() as u64)
    }

    fn to_64(&mut self, object: u32, name: &str) -> u64 {
        com::to_64(object, name, self.hold, &mut self.lent)
    }

    fn to_32(&mut self, object: u64, name: &str) -> u32 {
        com::to_32(object, name, self.hold, &mut self.lent)
    }

    /// The function has ended, and the program sees what it has changed.
    unsafe fn narrow_inside(&mut self) {
        let mut given = Self::new(Hold::Given, false);
        for (kind, at_32, at_64) in self.inside.drain(..) {
            unsafe {
                match kind {
                    Inside::Variant => narrow_variant(at_64, at_32, &mut given),
                    Inside::Object(name) => write(at_32, given.to_32(get(at_64), name)),
                    Inside::Array => write(at_32, array_32(get(at_64))),
                }
            }
        }
    }

    unsafe fn widen_inside(&mut self) {
        let mut given = Self::new(Hold::Given, false);
        for (kind, at_32, at_64) in self.inside.drain(..) {
            unsafe {
                match kind {
                    Inside::Variant => widen_variant(at_32, at_64, &mut given),
                    Inside::Object(name) => put(at_64, given.to_64(read(at_32), name)),
                    Inside::Array => put(at_64, shadowed(read(at_32))),
                }
            }
        }
    }
}

pub unsafe fn widen(layout: &Layout, from: u32, to: u64) {
    unsafe { widen_with(layout, from, to, &mut Call::new(Hold::Given, false)) };
}

pub unsafe fn narrow(layout: &Layout, from: u64, to: u32) {
    unsafe { narrow_with(layout, from, to, &mut Call::new(Hold::Given, false)) };
}

/// Up to where a structure of the program goes.
unsafe fn limit(layout: &Layout, at: u32) -> usize {
    if !layout.is_sized {
        return layout.size_32;
    }
    let size = unsafe { read::<u32>(at) } as usize;
    match layout.has_extra && size != layout.size_32 {
        // Windows does not look at it otherwise, and some programs put nothing there.
        true => layout.size_32 - 4,
        false => size,
    }
}

/// Takes a structure to its 64-bit layout. If it starts with its own size and it is that of an older
/// Windows, with fewer fields, so is the other one.
pub unsafe fn widen_with(layout: &Layout, from: u32, to: u64, call: &mut Call) {
    unsafe {
        let limit = limit(layout, from);
        let mut end = 0;
        for &(at_32, at_64, step) in &layout.steps {
            let (size, size_64) = match step {
                Step::Bytes(size) => (size.min(limit.saturating_sub(at_32)), size),
                Step::Variant | Step::Parameters => (16, 24),
                Step::Medium => (12, 24),
                _ => (4, 8),
            };
            if size == 0 || at_32 + size > limit {
                break;
            }
            end = at_64 + size_64;
            let (from, to) = (from + at_32 as u32, to + at_64 as u64);
            match step {
                Step::Bytes(_) => copy(from as u64, to, size),
                Step::Signed => put(to, read::<i32>(from) as u64),
                Step::Unsigned => put(to, read::<u32>(from) as u64),
                Step::Callback(name) => put(to, trampoline(read(from), name)),
                Step::Security => put(to, security(read(from))),
                Step::Name => put(to, name(read(from))),
                Step::Overlapped => put(to, overlapped(read(from), false)),
                Step::Variant => widen_variant(from, to, call),
                Step::Interface(name) => put(to, call.to_64(read(from), name)),
                Step::Parameters => widen_parameters(from, to, call),
                Step::Medium => {
                    put(to, read::<u32>(from) as u64);
                    let inside = read::<u32>(from + 4);
                    let inside = match medium(read(from)) {
                        Some(name) => call.to_64(inside, name),
                        None => inside as i32 as u64,
                    };
                    put(to + 8, inside);
                    put(to + 16, call.to_64(read(from + 8), "IUnknown"));
                }
            }
        }
        if layout.is_sized {
            let size = match limit == layout.size_32 {
                true => layout.size_64,
                // One that is not known goes as it is, to be refused.
                false if limit < 8 || limit > layout.size_32 => limit,
                false => end.next_multiple_of(8),
            };
            (to as *mut u32).write_unaligned(size as u32);
        }
    }
}

/// The opposite. The size at the start stays as it was.
pub unsafe fn narrow_with(layout: &Layout, from: u64, to: u32, call: &mut Call) {
    unsafe {
        let limit = limit(layout, to);
        let before = match layout.has_extra {
            true => limit as u32,
            false => read::<u32>(to),
        };
        for &(at_32, at_64, step) in &layout.steps {
            let size = match step {
                Step::Bytes(size) => size.min(limit.saturating_sub(at_32)),
                Step::Variant | Step::Parameters => 16,
                Step::Medium => 12,
                _ => 4,
            };
            if size == 0 || at_32 + size > limit {
                break;
            }
            let (from, to) = (from + at_64 as u64, to + at_32 as u32);
            match step {
                Step::Bytes(_) => copy(from, to as u64, size),
                Step::Signed | Step::Unsigned => write(to, get(from) as u32),
                Step::Callback(name) => write(to, original(get(from), name)),
                // It is only read.
                Step::Security | Step::Name => {}
                Step::Overlapped => write(to, overlapped_back(get(from))),
                Step::Variant => narrow_variant(from, to, call),
                Step::Interface(name) => write(to, call.to_32(get(from), name)),
                Step::Parameters => narrow_parameters(from, to, call),
                Step::Medium => {
                    let kind = get(from) as u32;
                    let inside = match medium(kind) {
                        Some(name) => call.to_32(get(from + 8), name),
                        None => get(from + 8) as u32,
                    };
                    let owner = call.to_32(get(from + 16), "IUnknown");
                    write(to, [kind, inside, owner]);
                }
            }
        }
        if layout.is_sized {
            write(to, before);
        }
    }
}

unsafe fn copy(from: u64, to: u64, size: usize) {
    unsafe { core::ptr::copy(from as *const u8, to as *mut u8, size) };
}

unsafe fn put(to: u64, value: u64) {
    unsafe { (to as *mut u64).write_unaligned(value) };
}

unsafe fn get(from: u64) -> u64 {
    unsafe { (from as *const u64).read_unaligned() }
}

/// What the union of a `STGMEDIUM` has, if it is an object.
fn medium(kind: u32) -> Option<&'static str> {
    const STREAM: u32 = 4;
    const STORAGE: u32 = 8;
    match kind {
        STREAM => Some("IStream"),
        STORAGE => Some("IStorage"),
        _ => None,
    }
}

const BY_REFERENCE: u16 = 0x4000;
const ARRAY: u16 = 0x2000;
const VECTOR: u16 = 0x1000;
const VARIANT: u16 = 12;
const BLOB: u16 = 65;

/// The interface of what a `VARIANT` or a `PROPVARIANT` of that kind has.
fn object_of(kind: u16) -> Option<&'static str> {
    match kind {
        9 => Some("IDispatch"),
        13 => Some("IUnknown"),
        66 | 68 => Some("IStream"),
        67 | 69 => Some("IStorage"),
        _ => None,
    }
}

/// What is inside an address of a `VARIANT`, if it is not the same in both.
fn inside_of(kind: u16) -> Option<Inside> {
    let inner = kind & !BY_REFERENCE;
    match object_of(inner) {
        Some(name) => Some(Inside::Object(name)),
        None if inner == VARIANT => Some(Inside::Variant),
        None if inner & ARRAY != 0 => Some(Inside::Array),
        None => None,
    }
}

/// A `VARIANT` or a `PROPVARIANT`. Almost everything that they have is in the same place in both.
unsafe fn widen_variant(from: u32, to: u64, call: &mut Call) {
    const ADDRESSES: [u16; 5] = [8, 30, 31, 71, 72];
    unsafe {
        copy(from as u64, to, 16);
        put(to + 16, 0);
        let (kind, value) = (read::<u16>(from), read::<u32>(from + 8));
        let new = if kind & BY_REFERENCE != 0 {
            match inside_of(kind).filter(|_| call.is_deep && is_address(value)) {
                Some(inside) => {
                    let new = call.room(24);
                    match inside {
                        Inside::Variant => widen_variant(value, new, call),
                        Inside::Object(name) => put(new, call.to_64(read(value), name)),
                        Inside::Array => put(new, shadowed(read(value))),
                    }
                    call.inside.push((inside, value, new));
                    new
                }
                None => value as u64,
            }
        } else if kind & ARRAY != 0 {
            shadowed(value)
        } else if kind & VECTOR != 0 || kind == BLOB {
            put(to + 16, read::<u32>(from + 12) as u64);
            value as u64
        } else if let Some(name) = object_of(kind) {
            call.to_64(value, name)
        } else if ADDRESSES.contains(&kind) {
            value as u64
        } else {
            return;
        };
        put(to + 8, new);
    }
}

unsafe fn narrow_variant(from: u64, to: u32, call: &mut Call) {
    unsafe {
        copy(from, to as u64, 16);
        let kind = (from as *const u16).read_unaligned();
        let value = get(from + 8);
        let new = if kind & BY_REFERENCE != 0 {
            match inside_of(kind).filter(|_| call.is_deep && value >= LOWEST) {
                Some(inside) => {
                    let new = low(call.room(16));
                    match inside {
                        Inside::Variant => narrow_variant(value, new, call),
                        Inside::Object(name) => write(new, call.to_32(get(value), name)),
                        Inside::Array => write(new, array_32(get(value))),
                    }
                    call.inside.push((inside, new, value));
                    new
                }
                None => return,
            }
        } else if kind & ARRAY != 0 {
            array_32(value)
        } else if kind & VECTOR != 0 || kind == BLOB {
            write(to + 12, get(from + 16) as u32);
            return;
        } else if let Some(name) = object_of(kind) {
            call.to_32(value, name)
        } else {
            return;
        };
        write(to + 8, new);
    }
}

/// `DISPPARAMS`: a list of `VARIANT`, one of numbers and how many there are of each.
unsafe fn widen_parameters(from: u32, to: u64, call: &mut Call) {
    unsafe {
        let [list, names, count, named] = read::<[u32; 4]>(from);
        let mut own = list as u64;
        if is_address(list) && count > 0 {
            own = call.room(count as usize * 24);
            for index in 0..count {
                widen_variant(list + index * 16, own + index as u64 * 24, call);
            }
        }
        put(to, own);
        put(to + 8, names as u64);
        put(to + 16, count as u64 | (named as u64) << 32);
    }
}

unsafe fn narrow_parameters(from: u64, to: u32, call: &mut Call) {
    unsafe {
        let [list, names, counts] = (from as *const [u64; 3]).read_unaligned();
        let count = counts as u32;
        let mut own = list as u32;
        if list >= LOWEST && count > 0 {
            own = low(call.room(count as usize * 16));
            for index in 0..count {
                narrow_variant(list + index as u64 * 24, own + index * 16, call);
            }
        }
        write(to, [own, names as u32, count, (counts >> 32) as u32]);
    }
}

/// The structures that Windows creates and that the program only looks at: by where each one is, its copy,
/// and the other way around.
struct Shadows {
    copies: BTreeMap<(u64, usize), u32>,
    originals: BTreeMap<u32, u64>,
}

static SHADOWS: Lock<Shadows> = Lock::new(Shadows {
    copies: BTreeMap::new(),
    originals: BTreeMap::new(),
});

/// The copy that the program sees, as the original one is now.
pub unsafe fn shadow(layout: &'static Layout, real: u64) -> u32 {
    /// Some have a list at the end.
    const MORE: usize = 64;
    if real < LOWEST {
        return real as u32;
    }
    let mut shadows = SHADOWS.lock();
    let shadows = &mut *shadows;
    let key = (real, layout as *const Layout as usize);
    let at = *shadows.copies.entry(key).or_insert_with(|| {
        let new = low(Box::leak(room(layout.size_32 + MORE)).as_ptr() as u64);
        shadows.originals.insert(new, real);
        new
    });
    unsafe {
        if layout.is_sized {
            write(at, layout.size_32 as u32);
        }
        narrow(layout, real, at);
    }
    at
}

/// The original one.
pub fn shadowed(at: u32) -> u64 {
    let known = SHADOWS.lock().originals.get(&at).copied();
    known.unwrap_or(at as i32 as u64)
}

/// `SAFEARRAY`.
unsafe fn array_32(real: u64) -> u32 {
    match crate::signatures::layout("SAFEARRAY") {
        Some(layout) => unsafe { shadow(layout, real) },
        None => real as u32,
    }
}

const SELF_RELATIVE: u16 = 0x8000;

/// The five fields of a security descriptor whose parts are apart. Those that go in one piece are the
/// same in both.
unsafe fn widen_security(from: u32) -> Option<[u64; 5]> {
    unsafe {
        if !is_address(from) || read::<u16>(from + 2) & SELF_RELATIVE != 0 {
            return None;
        }
        let part = |index: u32| read::<u32>(from + 4 + index * 4) as u64;
        let start = read::<u32>(from) as u64;
        Some([start, part(0), part(1), part(2), part(3)])
    }
}

/// For one inside another structure: there is no telling until when it is used. They are almost always
/// the same few ones.
unsafe fn security(from: u32) -> u64 {
    static KNOWN: Lock<BTreeMap<[u64; 5], u64>> = Lock::new(BTreeMap::new());
    match unsafe { widen_security(from) } {
        Some(parts) => *KNOWN
            .lock()
            .entry(parts)
            .or_insert_with(|| Box::leak(Box::new(parts)).as_ptr() as u64),
        None => from as u64,
    }
}

/// The same with a `UNICODE_STRING`.
unsafe fn name(from: u32) -> u64 {
    static KNOWN: Lock<BTreeMap<[u32; 2], u64>> = Lock::new(BTreeMap::new());
    if !is_address(from) {
        return from as u64;
    }
    let parts: [u32; 2] = unsafe { read(from) };
    let own = || Box::leak(Box::new(parts.map(u64::from))).as_ptr() as u64;
    *KNOWN.lock().entry(parts).or_insert_with(own)
}

/// The 64-bit `OVERLAPPED` of each one of the program, or `IO_STATUS_BLOCK`, which is its start. It lasts as
/// long as the operation, which nobody says when it ends: it stays for the next one in the same place.
static OVERLAPPED: Lock<BTreeMap<u32, u64>> = Lock::new(BTreeMap::new());

/// Operations whose result the program does not have yet, and how many there are.
static STARTED: Lock<Vec<(u32, u64)>> = Lock::new(Vec::new());
static COUNT: AtomicUsize = AtomicUsize::new(0);

/// `is_new` if an operation starts with it.
pub unsafe fn overlapped(at: u32, is_new: bool) -> u64 {
    if !is_address(at) {
        return at as u64;
    }
    let own = *OVERLAPPED
        .lock()
        .entry(at)
        .or_insert_with(|| Box::leak(Box::new([0u64; 4])).as_ptr() as u64);
    if is_new {
        unsafe {
            put(own, 0);
            put(own + 8, 0);
            copy(at as u64 + 8, own + 16, 8);
            put(own + 24, read::<i32>(at + 16) as u64);
        }
        let mut started = STARTED.lock();
        if !started.contains(&(at, own)) {
            started.push((at, own));
        }
        COUNT.store(started.len(), Ordering::Release);
    }
    own
}

/// The one of the program.
pub fn overlapped_back(own: u64) -> u32 {
    let known = OVERLAPPED.lock();
    let found = known.iter().find(|one| *one.1 == own);
    found.map_or(own as u32, |one| *one.0)
}

/// Gives the program the results that there are. It is done whenever it returns from a function: until then
/// it cannot know that an operation has ended, so what it started it with is still there.
pub fn show_results() {
    const PENDING: u32 = 0x103;
    if COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut started = STARTED.lock();
    started.retain(|&(at, own)| {
        // SAFETY: both are still valid, and the kernel writes the status last.
        unsafe {
            let status = (own as *const u32).read_volatile();
            write(at + 4, ((own + 8) as *const u32).read_volatile());
            write(at, status);
            status == PENDING
        }
    });
    COUNT.store(started.len(), Ordering::Release);
}

enum After {
    Structure(&'static Layout, u32, Box<[u64]>),
    Word(u32, Box<u64>),
    Security(u32, Box<[u64; 5]>),
    /// An object that the function gives, and which interface it is.
    Object(u32, Box<u64>, Option<&'static str>),
    Objects(u32, Box<[u64]>, &'static str),
    List(&'static Layout, u32, Box<[u64]>),
    Shadow(&'static Layout, u32, Box<u64>),
    /// It is only kept until the function ends.
    Nothing(#[allow(dead_code)] Box<[u64]>),
}

/// The values of an `Arguments`: almost all functions have few.
pub struct Values {
    all: [u64; MOST],
    count: usize,
}

impl Values {
    fn push(&mut self, value: u64) {
        if self.count < MOST {
            self.all[self.count] = value;
            self.count += 1;
        }
    }

    pub fn as_ptr(&self) -> *const u64 {
        self.all.as_ptr()
    }

    pub fn len(&self) -> usize {
        self.count
    }
}

/// The arguments of a 64-bit function, from those that 32-bit code gives.
pub struct Arguments {
    pub values: Values,
    /// How many places of the stack they took up.
    pub places: usize,
    /// What to answer without calling it, because 32-bit code cannot use it.
    pub refusal: Option<u32>,
    after: Vec<After>,
    /// What is inside the structures that are only read, and inside those that are filled.
    read: Call,
    filled: Call,
}

impl Arguments {
    pub unsafe fn new(signature: &Signature, at: u32, name: &str) -> Self {
        let mut this = Self {
            values: Values {
                all: [0; MOST],
                count: 0,
            },
            places: 0,
            refusal: None,
            after: Vec::new(),
            read: Call::new(Hold::Lent, true),
            filled: Call::new(Hold::Lent, false),
        };
        let place = |index: usize| at + index as u32 * 4;
        for &code in &signature.parameters {
            unsafe { this.add(code, place(this.places), name) };
        }
        // How many there are in a list comes before or after it.
        for (index, &code) in signature.parameters.iter().enumerate() {
            let how_many = |count: usize| this.values.all[count] as u32 as usize;
            match code {
                Code::List { count, layout } => {
                    let count = how_many(count);
                    unsafe { this.list(index, count, layout) };
                }
                Code::Interfaces(count, name) => {
                    let (count, from) = (how_many(count), this.values.all[index] as u32);
                    if is_address(from) && count <= 0x1_0000 {
                        let to = this.read.room(count * 8);
                        for index in 0..count {
                            let object = unsafe { read(from + index as u32 * 4) };
                            let new = this.read.to_64(object, name);
                            unsafe { put(to + index as u64 * 8, new) };
                        }
                        this.values.all[index] = to;
                    }
                }
                _ => {}
            }
        }
        this
    }

    unsafe fn add(&mut self, code: Code, at: u32, name: &str) {
        unsafe {
            let value = read::<u32>(at);
            let signed = value as i32 as u64;
            self.places += 1;
            let new = match code {
                Code::Nothing => return,
                Code::Unsigned | Code::Float => value as u64,
                Code::Signed | Code::List { .. } => signed,
                Code::Long | Code::Double => {
                    self.places += 1;
                    read::<u64>(at)
                }
                Code::Whole(size) => {
                    self.places += size.div_ceil(4) - 1;
                    match size {
                        1 | 2 | 4 => value as u64,
                        8 => read::<u64>(at),
                        _ => self.keep(at, size),
                    }
                }
                Code::Structure { layout, writes } if is_address(value) => {
                    let new = room(layout.size_64);
                    let to = new.as_ptr() as u64;
                    let call = match writes {
                        true => &mut self.filled,
                        false => &mut self.read,
                    };
                    widen_with(layout, value, to, call);
                    self.after.push(match writes {
                        true => After::Structure(layout, value, new),
                        false => After::Nothing(new),
                    });
                    to
                }
                Code::Word { signed, writes } if is_address(value) => {
                    let inside = match signed {
                        true => read::<i32>(value) as u64,
                        false => read::<u32>(value) as u64,
                    };
                    let new = Box::new(inside);
                    let to = &raw const *new as u64;
                    self.after.push(match writes {
                        true => After::Word(value, new),
                        false => After::Nothing(alloc::vec![inside].into()),
                    });
                    match self.after.last() {
                        Some(After::Nothing(new)) => new.as_ptr() as u64,
                        _ => to,
                    }
                }
                Code::Structure { .. } | Code::Word { .. } => signed,
                Code::Callback(name) => trampoline(value, name),
                Code::Overlapped => {
                    let asks = [
                        "GetOverlappedResult",
                        "WSAGetOverlappedResult",
                        "CancelIoEx",
                        "PostQueuedCompletionStatus",
                    ];
                    let is_new = !asks.iter().any(|one| name.starts_with(one));
                    overlapped(value, is_new)
                }
                Code::Security => {
                    // These write a whole one, in one piece.
                    let fills = [
                        "GetFile",
                        "GetKernel",
                        "GetUser",
                        "GetPrivate",
                        "RegGet",
                        "Query",
                    ];
                    let fills = fills.iter().any(|one| name.starts_with(one))
                        || name == "MakeSelfRelativeSD" && self.values.len() > 0;
                    match widen_security(value) {
                        Some(parts) if !fills => {
                            let new = Box::new(parts);
                            let to = new.as_ptr() as u64;
                            self.after.push(After::Security(value, new));
                            to
                        }
                        _ => signed,
                    }
                }
                Code::Size(layout) => match value as usize == layout.size_32 {
                    true => layout.size_64 as u64,
                    false => value as u64,
                },
                Code::Interfaces(..) => signed,
                Code::Images => com::behind(value).unwrap_or(signed),
                Code::This => com::real(value),
                Code::Interface(name) => self.read.to_64(value, name),
                Code::InterfaceOut(_)
                | Code::AnyOut(_)
                | Code::InterfacesOut(..)
                | Code::ListOut(..)
                | Code::ShadowWord(_)
                    if !is_address(value) =>
                {
                    signed
                }
                Code::InterfaceOut(name) => self.object(value, Some(name)),
                Code::AnyOut(which) => {
                    let id = self.values.all[which];
                    let known = com::name_of(id);
                    if known.is_none() && id != 0 {
                        com::report_unknown(id, name);
                    }
                    let name = known;
                    self.object(value, name)
                }
                Code::InterfacesOut(count, name) => {
                    let new = room(self.values.all[count] as u32 as usize * 8);
                    let to = new.as_ptr() as u64;
                    self.after.push(After::Objects(value, new, name));
                    to
                }
                Code::ListOut(count, layout) => {
                    let count = self.values.all[count] as u32 as usize;
                    let new = room(count * layout.size_64);
                    let to = new.as_ptr() as u64;
                    self.after.push(After::List(layout, value, new));
                    to
                }
                Code::Variant => {
                    self.places += 3;
                    let to = self.read.room(24);
                    widen_variant(at, to, &mut self.read);
                    to
                }
                Code::Shadow(_) => shadowed(value),
                Code::ShadowWord(layout) => {
                    let new = Box::new(shadowed(read(value)));
                    let to = &raw const *new as u64;
                    self.after.push(After::Shadow(layout, value, new));
                    to
                }
                Code::File => crate::crt::file(value),
            };
            self.values.push(new);
        }
    }

    /// Room for an object that the function gives.
    unsafe fn object(&mut self, at: u32, name: Option<&'static str>) -> u64 {
        let new = Box::new(0);
        let to = &raw const *new as u64;
        unsafe { write(at, 0u32) };
        self.after.push(After::Object(at, new, name));
        to
    }

    unsafe fn keep(&mut self, from: u32, size: usize) -> u64 {
        let new = room(size);
        let to = new.as_ptr() as u64;
        unsafe { copy(from as u64, to, size) };
        self.after.push(After::Nothing(new));
        to
    }

    unsafe fn list(&mut self, index: usize, count: usize, layout: Option<&'static Layout>) {
        let from = self.values.all[index] as u32;
        if !is_address(from) || count == 0 || count > 0x1_0000 {
            return;
        }
        let size = layout.map_or(8, |layout| layout.size_64);
        let new = room(size * count);
        let to = new.as_ptr() as u64;
        for index in 0..count {
            let to = to + (index * size) as u64;
            unsafe {
                match layout {
                    Some(layout) => {
                        let from = from + (index * layout.size_32) as u32;
                        widen_with(layout, from, to, &mut self.read);
                    }
                    None => put(to, read::<i32>(from + index as u32 * 4) as u64),
                }
            }
        }
        self.values.all[index] = to;
        self.after.push(After::Nothing(new));
    }

    /// Gives the program what the function has written.
    pub unsafe fn finish(&mut self, result: u64, gives_hresult: bool) {
        let has_failed = gives_hresult && (result as i32) < 0;
        let mut given = Call::new(Hold::Given, false);
        unsafe {
            self.read.narrow_inside();
        }
        for after in self.after.drain(..) {
            unsafe {
                match after {
                    After::Object(at, new, Some(name)) => {
                        let object = get(&raw const *new as u64);
                        if !has_failed {
                            write(at, given.to_32(object, name));
                        }
                    }
                    After::Object(_, new, None) => {
                        let object = get(&raw const *new as u64);
                        if !has_failed && object != 0 {
                            com::forget(object);
                        }
                    }
                    After::Objects(at, new, name) if !has_failed => {
                        for (at, index) in (at..).step_by(4).zip(0..new.len()) {
                            let object = get(new.as_ptr().add(index) as u64);
                            write(at, given.to_32(object, name));
                        }
                    }
                    After::List(layout, at, new) if !has_failed => {
                        for index in 0..new.len() * 8 / layout.size_64 {
                            let from = new.as_ptr() as u64 + (index * layout.size_64) as u64;
                            let to = at + (index * layout.size_32) as u32;
                            narrow_with(layout, from, to, &mut given);
                        }
                    }
                    After::Objects(..) | After::List(..) => {}
                    After::Shadow(layout, at, new) => {
                        write(at, shadow(layout, get(&raw const *new as u64)));
                    }
                    After::Structure(layout, at, new) => {
                        narrow_with(layout, new.as_ptr() as u64, at, &mut given);
                    }
                    After::Word(at, new) => write(at, *new as u32),
                    After::Security(at, new) => {
                        // Only if it has changed: many are constants.
                        if widen_security(at).is_some_and(|before| before != *new) {
                            write(at, new[0] as u32);
                            for (at, part) in (at + 4..).step_by(4).zip(&new[1..]) {
                                write(at, *part as u32);
                            }
                        }
                    }
                    After::Nothing(_) => {}
                }
            }
        }
    }
}

/// The arguments of a 32-bit function, from those that 64-bit code gives.
pub struct Places {
    pub places: Vec<u32>,
    after: Vec<(u64, After32)>,
    read: Call,
    filled: Call,
}

enum After32 {
    Structure(&'static Layout, Box<[u64]>),
    Word(Box<u64>, bool),
    Object(Box<u64>, Option<&'static str>),
    Objects(Box<[u64]>, u32, &'static str),
    List(&'static Layout, u32, Box<[u64]>),
    Shadow(Box<u64>),
    Nothing(#[allow(dead_code)] Box<[u64]>),
}

/// `floats` are the first four registers of `double`.
pub unsafe fn arguments_32(
    signature: &Signature,
    values: *const u64,
    floats: *const u64,
) -> Places {
    let mut this = Places {
        places: Vec::with_capacity(8),
        after: Vec::new(),
        read: Call::new(Hold::Lent, true),
        filled: Call::new(Hold::Lent, false),
    };
    for (index, &code) in signature.parameters.iter().enumerate() {
        unsafe {
            let value = *values.add(index);
            let float = match index {
                0..4 => *floats.add(index),
                _ => value,
            };
            this.add(code, value, float, values);
        }
    }
    this
}

impl Places {
    unsafe fn add(&mut self, code: Code, value: u64, float: u64, values: *const u64) {
        let mut long = |value: u64| {
            self.places.extend([value as u32, (value >> 32) as u32]);
        };
        unsafe {
            let new = match code {
                Code::Nothing => return,
                Code::Long => return long(value),
                Code::Double => return long(float),
                Code::Whole(8) => return long(value),
                Code::Float => float as u32,
                Code::Whole(size) if size > 8 => {
                    let words = (value as *const u32, size / 4);
                    let words = core::slice::from_raw_parts(words.0, words.1);
                    return self.places.extend_from_slice(words);
                }
                Code::Structure { layout, writes } if value >= LOWEST => {
                    let new = room(layout.size_32);
                    let to = low(new.as_ptr() as u64);
                    write(to, layout.size_32 as u32);
                    let call = match writes {
                        true => &mut self.filled,
                        false => &mut self.read,
                    };
                    narrow_with(layout, value, to, call);
                    self.after.push(match writes {
                        true => (value, After32::Structure(layout, new)),
                        false => (0, After32::Nothing(new)),
                    });
                    to
                }
                Code::Word { signed, writes } if value >= LOWEST => {
                    let new = Box::new(get(value));
                    let to = low(&raw const *new as u64);
                    self.after
                        .push((if writes { value } else { 0 }, After32::Word(new, signed)));
                    to
                }
                Code::Callback(name) => original(value, name),
                Code::Overlapped => overlapped_back(value),
                Code::This => com::object(value),
                Code::Interface(name) => self.read.to_32(value, name),
                Code::Shadow(layout) => shadow(layout, value),
                Code::Variant => {
                    let at = low(self.read.room(16));
                    narrow_variant(value, at, &mut self.read);
                    return self.places.extend(read::<[u32; 4]>(at));
                }
                Code::InterfaceOut(_) | Code::AnyOut(_) | Code::ShadowWord(_)
                    if value >= LOWEST =>
                {
                    let after = match code {
                        Code::InterfaceOut(name) => After32::Object(Box::new(0), Some(name)),
                        Code::AnyOut(which) => {
                            After32::Object(Box::new(0), com::name_of(*values.add(which)))
                        }
                        _ => After32::Shadow(Box::new(0)),
                    };
                    put(value, 0);
                    self.after.push((value, after));
                    match self.after.last() {
                        Some((_, After32::Object(new, _) | After32::Shadow(new))) => {
                            low(&raw const **new as u64)
                        }
                        _ => 0,
                    }
                }
                Code::InterfacesOut(count, name) if value >= LOWEST => {
                    let count = *values.add(count) as u32;
                    let new = room(count as usize * 4);
                    let to = low(new.as_ptr() as u64);
                    self.after.push((value, After32::Objects(new, count, name)));
                    to
                }
                Code::ListOut(count, layout) if value >= LOWEST => {
                    let count = *values.add(count) as u32;
                    let new = room(count as usize * layout.size_32);
                    let to = low(new.as_ptr() as u64);
                    self.after.push((value, After32::List(layout, count, new)));
                    to
                }
                Code::Interfaces(count, name) if value >= LOWEST => {
                    let count = *values.add(count) as u32;
                    let to = low(self.read.room(count as usize * 4));
                    for index in 0..count {
                        let object = self.read.to_32(get(value + index as u64 * 8), name);
                        write(to + index * 4, object);
                    }
                    to
                }
                Code::List { count, layout } if value >= LOWEST => {
                    let count = *values.add(count) as u32;
                    let size = layout.map_or(4, |layout| layout.size_32) as u32;
                    let to = low(self.read.room((count * size) as usize));
                    for index in 0..count {
                        let to = to + index * size;
                        match layout {
                            Some(layout) => {
                                let from = value + index as u64 * layout.size_64 as u64;
                                write(to, size);
                                narrow_with(layout, from, to, &mut self.read);
                            }
                            None => write(to, get(value + index as u64 * 8) as u32),
                        }
                    }
                    to
                }
                _ => value as u32,
            };
            self.places.push(new);
        }
    }

    pub unsafe fn finish(&mut self, result: u64, gives_hresult: bool) {
        let has_failed = gives_hresult && (result as i32) < 0;
        let mut given = Call::new(Hold::Given, false);
        unsafe { self.read.widen_inside() };
        for (at, after) in self.after.drain(..) {
            unsafe {
                match after {
                    _ if at == 0 => {}
                    After32::Structure(layout, new) => {
                        widen_with(layout, low(new.as_ptr() as u64), at, &mut given);
                    }
                    After32::Object(new, Some(name)) if !has_failed => {
                        let object = get(&raw const *new as u64) as u32;
                        put(at, given.to_64(object, name));
                    }
                    After32::Objects(new, count, name) if !has_failed => {
                        let from = low(new.as_ptr() as u64);
                        for index in 0..count {
                            let object = given.to_64(read(from + index * 4), name);
                            put(at + index as u64 * 8, object);
                        }
                    }
                    After32::List(layout, count, new) if !has_failed => {
                        let from = low(new.as_ptr() as u64);
                        for index in 0..count {
                            let from = from + index * layout.size_32 as u32;
                            let to = at + index as u64 * layout.size_64 as u64;
                            widen_with(layout, from, to, &mut given);
                        }
                    }
                    After32::Object(..) | After32::Objects(..) | After32::List(..) => {}
                    After32::Shadow(new) => put(at, shadowed(get(&raw const *new as u64) as u32)),
                    After32::Word(new, true) => put(at, *new as u32 as i32 as u64),
                    After32::Word(new, false) => put(at, *new as u32 as u64),
                    After32::Nothing(_) => {}
                }
            }
        }
    }
}
