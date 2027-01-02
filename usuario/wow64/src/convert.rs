//! Takes arguments and structures from one kind of code to the other.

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

/// Takes a structure to its 64-bit layout. If it starts with its own size and it is that of an older
/// Windows, with fewer fields, so is the other one.
pub unsafe fn widen(layout: &Layout, from: u32, to: u64) {
    unsafe {
        let limit = match layout.is_sized {
            true => read::<u32>(from) as usize,
            false => layout.size_32,
        };
        let mut end = 0;
        for &(at_32, at_64, step) in &layout.steps {
            let (size, size_64) = match step {
                Step::Bytes(size) => (size.min(limit.saturating_sub(at_32)), size),
                Step::Variant => (16, 24),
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
                Step::Variant => widen_variant(from, to),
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
pub unsafe fn narrow(layout: &Layout, from: u64, to: u32) {
    unsafe {
        let limit = match layout.is_sized {
            true => read::<u32>(to) as usize,
            false => layout.size_32,
        };
        let before = read::<u32>(to);
        for &(at_32, at_64, step) in &layout.steps {
            let size = match step {
                Step::Bytes(size) => size.min(limit.saturating_sub(at_32)),
                Step::Variant => 16,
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
                Step::Variant => copy(from, to as u64, 16),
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

/// What a `VARIANT` has inside is in the same place in both, and no address is above 2 GB.
unsafe fn widen_variant(from: u32, to: u64) {
    unsafe {
        copy(from as u64, to, 16);
        put(to + 16, 0);
        const ADDRESSES: [u16; 4] = [8, 9, 13, 0x4000];
        let kind = read::<u16>(from);
        if ADDRESSES.contains(&kind) || kind & 0x6000 != 0 {
            put(to + 8, read::<u32>(from + 8) as u64);
        }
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
        };
        let place = |index: usize| at + index as u32 * 4;
        for &code in &signature.parameters {
            unsafe { this.add(signature, code, place(this.places), name) };
        }
        // How many there are in a list comes before or after it.
        for (index, &code) in signature.parameters.iter().enumerate() {
            if let Code::List { count, layout } = code {
                let count = this.values.all[count] as u32 as usize;
                unsafe { this.list(index, count, layout) };
            }
        }
        this
    }

    unsafe fn add(&mut self, signature: &Signature, code: Code, at: u32, name: &str) {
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
                    widen(layout, value, to);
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
                Code::Interface => {
                    if value != 0 {
                        self.refuse(signature, name);
                    }
                    0
                }
                Code::InterfaceOut => {
                    if is_address(value) {
                        write(value, 0u32);
                    }
                    self.refuse(signature, name);
                    0
                }
                Code::File => crate::crt::file(value),
            };
            self.values.push(new);
        }
    }

    /// There are no interfaces between both kinds of code.
    fn refuse(&mut self, signature: &Signature, name: &str) {
        const CLASS_NOT_REGISTERED: u32 = 0x8004_0154;
        const NOT_IMPLEMENTED: u32 = 0x8000_4001;
        const CALL_NOT_IMPLEMENTED: u32 = 120;
        self.refusal = Some(match name {
            // Without dropping things in, the rest of the program goes on.
            "RegisterDragDrop" => 0,
            _ if name.starts_with("CoCreateInstance") || name == "CoGetClassObject" => {
                CLASS_NOT_REGISTERED
            }
            _ if signature.gives_hresult => NOT_IMPLEMENTED,
            _ => {
                // SAFETY: it has no requirements.
                unsafe { crate::RtlSetLastWin32Error(CALL_NOT_IMPLEMENTED) };
                0
            }
        });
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
                    Some(layout) => widen(layout, from + (index * layout.size_32) as u32, to),
                    None => put(to, read::<i32>(from + index as u32 * 4) as u64),
                }
            }
        }
        self.values.all[index] = to;
        self.after.push(After::Nothing(new));
    }

    /// Gives the program what the function has written.
    pub unsafe fn finish(&mut self, _result: u64) {
        for after in self.after.drain(..) {
            unsafe {
                match after {
                    After::Structure(layout, at, new) => narrow(layout, new.as_ptr() as u64, at),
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
}

enum After32 {
    Structure(&'static Layout, Box<[u64]>),
    Word(Box<u64>, bool),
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
    };
    for (index, &code) in signature.parameters.iter().enumerate() {
        unsafe {
            let value = *values.add(index);
            let float = match index {
                0..4 => *floats.add(index),
                _ => value,
            };
            this.add(code, value, float);
        }
    }
    this
}

impl Places {
    unsafe fn add(&mut self, code: Code, value: u64, float: u64) {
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
                    narrow(layout, value, to);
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
                _ => value as u32,
            };
            self.places.push(new);
        }
    }

    pub unsafe fn finish(&mut self) {
        for (at, after) in self.after.drain(..) {
            unsafe {
                match after {
                    _ if at == 0 => {}
                    After32::Structure(layout, new) => widen(layout, low(new.as_ptr() as u64), at),
                    After32::Word(new, true) => put(at, *new as u32 as i32 as u64),
                    After32::Word(new, false) => put(at, *new as u32 as u64),
                    After32::Nothing(_) => {}
                }
            }
        }
    }
}
