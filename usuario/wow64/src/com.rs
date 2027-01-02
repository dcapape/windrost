//! Interfaces (COM) between both kinds of code. An object is an address of a table of functions, so it
//! cannot be given to the other kind as it is: it gets another object, with a table whose functions convert
//! the arguments of each method, which `signatures.txt` describes.
//!
//! - A *near* object is what 32-bit code sees of one of 64 bits.
//! - A *far* object is what 64-bit code sees of one of 32 bits.
//!
//! When one of them has to go back to its own kind of code, the one that it stands for does. Whoever counts
//! the references is always the original one: here it is only counted how many of them went through, to know
//! until when the other object is needed.

use crate::convert::is_address;
use crate::gateway::{self, Call, call_32, call_64};
use crate::signatures::{self, Signature};
use crate::{low, read, write};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;

const NO_INTERFACE: u32 = 0x8000_4002;
const POINTER: u32 = 0x8000_4003;

pub struct Interface {
    /// Those of the ones that it extends too. `None` if it is not known what one takes.
    methods: Vec<Option<&'static Signature>>,
    near: Vec<u32>,
    far: Vec<u64>,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Near {
    table: u32,
    empty: u32,
    real: u64,
}

#[repr(C)]
struct Far {
    table: u64,
    object: u32,
}

struct Kept<T> {
    object: Box<T>,
    interface: &'static Interface,
    /// References that the other kind of code has. It can be less than zero for a moment: what one has given
    /// away, the other one releases.
    references: i32,
    /// Calls that are using it.
    uses: u32,
}

struct Objects {
    near: BTreeMap<u32, Kept<Near>>,
    near_of: BTreeMap<(u64, usize), u32>,
    far: BTreeMap<u64, Kept<Far>>,
    far_of: BTreeMap<(u32, usize), u64>,
    /// The last ones that are no longer needed: some programs look at them once more.
    gone: Vec<(Option<Box<Near>>, Option<Box<Far>>)>,
}

static OBJECTS: Lock<Objects> = Lock::new(Objects {
    near: BTreeMap::new(),
    near_of: BTreeMap::new(),
    far: BTreeMap::new(),
    far_of: BTreeMap::new(),
    gone: Vec::new(),
});

/// Who keeps the reference of an object that changes sides.
#[derive(Clone, Copy, PartialEq)]
pub enum Hold {
    /// Who receives it: it is what a function gives.
    Given,
    /// Who gives it: it is an argument, and it is valid during the call.
    Lent,
}

/// An object that is lent, until this is dropped.
pub enum Lent {
    Near(u32),
    Far(u64),
}

impl Drop for Lent {
    fn drop(&mut self) {
        let mut objects = OBJECTS.lock();
        match *self {
            Self::Near(at) => {
                if let Some(kept) = objects.near.get_mut(&at) {
                    kept.uses -= 1;
                }
                objects.tidy_near(at);
            }
            Self::Far(at) => {
                if let Some(kept) = objects.far.get_mut(&at) {
                    kept.uses -= 1;
                }
                objects.tidy_far(at);
            }
        }
    }
}

fn key(interface: &'static Interface) -> usize {
    interface as *const Interface as usize
}

impl Objects {
    fn tidy_near(&mut self, at: u32) {
        let Some(kept) = self.near.get(&at) else {
            return;
        };
        if kept.references > 0 || kept.uses > 0 {
            return;
        }
        self.near_of
            .remove(&(kept.object.real, key(kept.interface)));
        let gone = self.near.remove(&at).map(|kept| kept.object);
        self.throw((gone, None));
    }

    fn tidy_far(&mut self, at: u64) {
        let Some(kept) = self.far.get(&at) else {
            return;
        };
        if kept.references > 0 || kept.uses > 0 {
            return;
        }
        self.far_of
            .remove(&(kept.object.object, key(kept.interface)));
        let gone = self.far.remove(&at).map(|kept| kept.object);
        self.throw((None, gone));
    }

    fn throw(&mut self, gone: (Option<Box<Near>>, Option<Box<Far>>)) {
        const MOST: usize = 64;
        if self.gone.len() == MOST {
            self.gone.remove(0);
        }
        self.gone.push(gone);
    }

    fn count_near(&mut self, at: u32, change: i32) {
        if let Some(kept) = self.near.get_mut(&at) {
            kept.references += change;
        }
        self.tidy_near(at);
    }

    fn count_far(&mut self, at: u64, change: i32) {
        if let Some(kept) = self.far.get_mut(&at) {
            kept.references += change;
        }
        self.tidy_far(at);
    }
}

/// What 32-bit code receives for an object that 64-bit code gives.
pub fn to_32(real: u64, name: &str, hold: Hold, lent: &mut Vec<Lent>) -> u32 {
    if real == 0 {
        return 0;
    }
    {
        let mut objects = OBJECTS.lock();
        if let Some(kept) = objects.far.get(&real) {
            let object = kept.object.object;
            if hold == Hold::Given {
                // Its reference goes with it.
                objects.count_far(real, -1);
            }
            return object;
        }
    }
    let Some(interface) = find(name) else {
        return 0;
    };
    let mut objects = OBJECTS.lock();
    let objects = &mut *objects;
    let at = *objects
        .near_of
        .entry((real, key(interface)))
        .or_insert_with(|| {
            let object = Box::new(Near {
                table: low(interface.near.as_ptr() as u64),
                empty: 0,
                real,
            });
            let at = low(&raw const *object as u64);
            let kept = Kept {
                object,
                interface,
                references: 0,
                uses: 0,
            };
            objects.near.insert(at, kept);
            at
        });
    if let Some(kept) = objects.near.get_mut(&at) {
        match hold {
            Hold::Given => kept.references += 1,
            Hold::Lent => {
                kept.uses += 1;
                lent.push(Lent::Near(at));
            }
        }
    }
    at
}

/// What 64-bit code receives for an object that 32-bit code gives.
pub fn to_64(object: u32, name: &str, hold: Hold, lent: &mut Vec<Lent>) -> u64 {
    if !is_address(object) {
        return object as i32 as u64;
    }
    {
        let mut objects = OBJECTS.lock();
        if let Some(kept) = objects.near.get(&object) {
            let real = kept.object.real;
            if hold == Hold::Given {
                objects.count_near(object, -1);
            }
            return real;
        }
    }
    let Some(interface) = find(name) else {
        return 0;
    };
    let mut objects = OBJECTS.lock();
    let objects = &mut *objects;
    let at = *objects
        .far_of
        .entry((object, key(interface)))
        .or_insert_with(|| {
            let own = Box::new(Far {
                table: interface.far.as_ptr() as u64,
                object,
            });
            let at = &raw const *own as u64;
            let kept = Kept {
                object: own,
                interface,
                references: 0,
                uses: 0,
            };
            objects.far.insert(at, kept);
            at
        });
    if let Some(kept) = objects.far.get_mut(&at) {
        match hold {
            Hold::Given => kept.references += 1,
            Hold::Lent => {
                kept.uses += 1;
                lent.push(Lent::Far(at));
            }
        }
    }
    at
}

/// The object behind the one that 32-bit code calls a method of.
pub unsafe fn real(near: u32) -> u64 {
    unsafe { read::<Near>(near).real }
}

/// The same, if it is one of them.
pub fn behind(near: u32) -> Option<u64> {
    let objects = OBJECTS.lock();
    objects.near.get(&near).map(|kept| kept.object.real)
}

/// The same with the one that 64-bit code calls.
pub unsafe fn object(far: u64) -> u32 {
    unsafe { (*(far as *const Far)).object }
}

/// Address of a method of a 64-bit object.
pub unsafe fn method_64(object: u64, index: usize) -> u64 {
    unsafe { *(*(object as *const u64) as *const u64).add(index) }
}

pub unsafe fn method_32(object: u32, index: usize) -> u32 {
    unsafe { read(read::<u32>(object) + index as u32 * 4) }
}

unsafe fn ask_64(object: u64, index: usize, arguments: &[u64]) -> u32 {
    let mut float = 0.0;
    unsafe {
        let method = method_64(object, index);
        call_64(method, arguments.as_ptr(), arguments.len(), &mut float) as u32
    }
}

// --- The three methods that all of them have ---

/// `QueryInterface(this, identifier, object)`.
unsafe fn near_query(call: &mut Call) -> u64 {
    unsafe {
        let (real, id, to) = (real(call.argument(0)), call.argument(1), call.argument(2));
        if to == 0 {
            return POINTER as u64;
        }
        write(to, 0u32);
        let mut found = 0u64;
        let arguments = [real, id as u64, &raw mut found as u64];
        let result = ask_64(real, 0, &arguments);
        let found = (&raw const found).read_volatile();
        if (result as i32) < 0 || found == 0 {
            return result as u64;
        }
        match name_of(id as u64) {
            Some(name) => {
                write(to, to_32(found, name, Hold::Given, &mut Vec::new()));
                result as u64
            }
            None => {
                ask_64(found, 2, &[found]);
                NO_INTERFACE as u64
            }
        }
    }
}

unsafe fn near_add(call: &mut Call) -> u64 {
    unsafe {
        let at = call.argument(0);
        let real = real(at);
        OBJECTS.lock().count_near(at, 1);
        ask_64(real, 1, &[real]) as u64
    }
}

unsafe fn near_release(call: &mut Call) -> u64 {
    unsafe {
        let at = call.argument(0);
        let real = real(at);
        OBJECTS.lock().count_near(at, -1);
        ask_64(real, 2, &[real]) as u64
    }
}

unsafe extern "system" fn far_query(this: u64, id: u64, to: *mut u64) -> u32 {
    unsafe {
        if to.is_null() {
            return POINTER;
        }
        *to = 0;
        let object = object(this);
        let found = Box::new(0u32);
        let at = low(&raw const *found as u64);
        let arguments = [object, low(id), at];
        let result = call_32(method_32(object, 0), &arguments) as u32;
        let found = read::<u32>(at);
        if (result as i32) < 0 || found == 0 {
            return result;
        }
        match name_of(id) {
            Some(name) => {
                *to = to_64(found, name, Hold::Given, &mut Vec::new());
                result
            }
            None => {
                call_32(method_32(found, 2), &[found]);
                NO_INTERFACE
            }
        }
    }
}

unsafe extern "system" fn far_add(this: u64) -> u32 {
    unsafe {
        let object = object(this);
        OBJECTS.lock().count_far(this, 1);
        call_32(method_32(object, 1), &[object]) as u32
    }
}

unsafe extern "system" fn far_release(this: u64) -> u32 {
    unsafe {
        let object = object(this);
        OBJECTS.lock().count_far(this, -1);
        call_32(method_32(object, 2), &[object]) as u32
    }
}

// --- Which ones there are ---

/// An object of an interface that nobody here knows: the program does not receive it.
pub unsafe fn forget(object: u64) {
    unsafe { ask_64(object, 2, &[object]) };
}

pub unsafe fn report_unknown(id: u64, who: &str) {
    let id = unsafe { text_of(id) };
    crate::report(&alloc::format!(
        "wow64: {who} con una interfaz que no se conoce: {id}"
    ));
}

/// Name of the interface with that identifier.
pub unsafe fn name_of(id: u64) -> Option<&'static str> {
    if id == 0 {
        return None;
    }
    signatures::line('J', &unsafe { text_of(id) })
}

unsafe fn text_of(id: u64) -> alloc::string::String {
    let (first, second, third, rest) =
        unsafe { (id as *const (u32, u16, u16, [u8; 8])).read_unaligned() };
    let rest = u64::from_be_bytes(rest);
    alloc::format!("{first:08x}{second:04x}{third:04x}{rest:016x}")
}

pub fn find(name: &str) -> Option<&'static Interface> {
    static KNOWN: Lock<BTreeMap<&str, &'static Interface>> = Lock::new(BTreeMap::new());
    if let Some(&known) = KNOWN.lock().get(name) {
        return Some(known);
    }
    let (name, mut parts) = signatures::interface(name)?;
    let (_, base, methods) = (parts.next()?, parts.next()?, parts.next().unwrap_or(""));
    let mut new = match base {
        "-" => Interface {
            methods: alloc::vec![None; 3],
            near: alloc::vec![
                gateway::to_own(0, "QueryInterface", near_query, 3),
                gateway::to_own(0, "AddRef", near_add, 1),
                gateway::to_own(0, "Release", near_release, 1),
            ],
            far: alloc::vec![
                far_query as *const () as u64,
                far_add as *const () as u64,
                far_release as *const () as u64,
            ],
        },
        _ => {
            let base = find(base)?;
            Interface {
                methods: base.methods.clone(),
                near: base.near.clone(),
                far: base.far.clone(),
            }
        }
    };
    for text in methods.split(';').filter(|text| !text.is_empty()) {
        let index = new.methods.len();
        let signature = signatures::method(text);
        let called: &'static str = alloc::format!("{name}::{index}").leak();
        new.methods.push(signature);
        new.near.push(match signature {
            Some(signature) => gateway::to_method(index, called, signature),
            None => gateway::to_own(0, called, unknown, 1),
        });
        new.far.push(match signature {
            Some(signature) => gateway::method_trampoline(index, called, signature),
            None => unknown_far as *const () as u64,
        });
    }
    let new: &'static Interface = Box::leak(Box::new(new));
    Some(*KNOWN.lock().entry(name).or_insert(new))
}

const NOT_IMPLEMENTED: u32 = 0x8000_4001;

unsafe fn unknown(call: &mut Call) -> u64 {
    crate::report(&alloc::format!(
        "wow64: no se sabe cómo llamar a {}",
        call.name
    ));
    NOT_IMPLEMENTED as u64
}

unsafe extern "system" fn unknown_far() -> u32 {
    NOT_IMPLEMENTED
}
