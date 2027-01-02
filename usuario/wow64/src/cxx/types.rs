//! What is known about the types while the program runs: `dynamic_cast`, `typeid`, and the classes
//! `type_info` and `exception` of `msvcrt.dll`. Their methods receive the object in ECX.

use super::{FunctionTypes, same_type, throw_object};
use crate::gateway::{self, Call, Own};
use crate::{bytes, call, function, low, read, thread, write};
use comun::user::Lock;

const LIBRARY: &str = "msvcrt.dll";

/// Name, function and how many places it takes off the stack.
pub const ALL: &[(&str, Own, usize)] = &[
    ("__RTDynamicCast", dynamic_cast, 0),
    ("__RTtypeid", type_id, 0),
    ("__RTCastToVoid", cast_to_void, 0),
    ("__std_type_info_compare", compare, 0),
    ("__std_type_info_hash", hash, 0),
    ("__std_type_info_name", data_name, 0),
    ("__std_type_info_destroy_list", nothing, 0),
    ("?name@type_info@@QBEPBDXZ", name, 0),
    ("?raw_name@type_info@@QBEPBDXZ", raw_name, 0),
    ("??8type_info@@QBEHABV0@@Z", equal, 1),
    ("??8type_info@@QBE_NABV0@@Z", equal, 1),
    ("??9type_info@@QBEHABV0@@Z", different, 1),
    ("??9type_info@@QBE_NABV0@@Z", different, 1),
    ("?before@type_info@@QBEHABV1@@Z", before, 1),
    ("?before@type_info@@QBE_NABV1@@Z", before, 1),
    ("??1type_info@@UAE@XZ", nothing, 0),
    ("??0exception@@QAE@XZ", new_exception, 0),
    ("??0exception@@QAE@ABQBD@Z", new_exception, 1),
    ("??0exception@@QAE@ABQBDH@Z", new_exception, 2),
    ("??0exception@@QAE@ABV0@@Z", copy_exception, 1),
    ("??4exception@@QAEAAV0@ABV0@@Z", copy_exception, 1),
    ("??1exception@@UAE@XZ", delete_text, 0),
    ("?what@exception@@UBEPBDXZ", what, 0),
];

/// The tables of functions of both classes, which are data.
pub fn table(name: &str) -> Option<u32> {
    match name {
        "??_7type_info@@6B@" => Some(type_table()),
        "??_7exception@@6B@" => Some(exception_table()),
        _ => None,
    }
}

fn exception_table() -> u32 {
    static TABLE: Lock<u32> = Lock::new(0);
    let mut table = TABLE.lock();
    if *table == 0 {
        let delete = gateway::to_own(0, "??_Gexception@@UAEPAXI@Z", delete_exception, 1);
        let what = gateway::to_own(0, "?what@exception@@UBEPBDXZ", what, 0);
        *table = thread::forever([delete, what]);
    }
    *table
}

fn type_table() -> u32 {
    static TABLE: Lock<u32> = Lock::new(0);
    let mut table = TABLE.lock();
    if *table == 0 {
        let delete = gateway::to_own(0, "??_Gtype_info@@UAEPAXI@Z", nothing, 1);
        *table = thread::forever([delete]);
    }
    *table
}

unsafe fn nothing(call: &mut Call) -> u64 {
    call.frame.ecx as u64
}

// --- `type_info`: a table of functions, the clear name once it is known, and the one of the compiler ---

const CLEAR_NAME: u32 = 4;
const RAW_NAME: u32 = 8;

unsafe fn compare_names(one: u32, other: u32) -> i32 {
    // The first character, a dot, is always the same.
    match unsafe { bytes(one).cmp(bytes(other)) } {
        core::cmp::Ordering::Less => -1,
        core::cmp::Ordering::Equal => 0,
        core::cmp::Ordering::Greater => 1,
    }
}

unsafe fn equal(call: &mut Call) -> u64 {
    unsafe { same_type(call.frame.ecx, call.argument(0)) as u64 }
}

unsafe fn different(call: &mut Call) -> u64 {
    unsafe { !same_type(call.frame.ecx, call.argument(0)) as u64 }
}

unsafe fn before(call: &mut Call) -> u64 {
    let (one, other) = (call.frame.ecx + RAW_NAME, call.argument(0) + RAW_NAME);
    unsafe { (compare_names(one, other) < 0) as u64 }
}

unsafe fn raw_name(call: &mut Call) -> u64 {
    (call.frame.ecx + RAW_NAME) as u64
}

unsafe fn name(call: &mut Call) -> u64 {
    unsafe { clear_name(call.frame.ecx + CLEAR_NAME) as u64 }
}

/// What the program has after the table of functions: the clear name and the other one.
unsafe fn clear_name(data: u32) -> u32 {
    /// Without the kind of class or how it is called: only the type.
    const ONLY_TYPE: u64 = 0x2800;
    unsafe {
        if read::<u32>(data) == 0 {
            let raw = (data + 4) as u64 + 1;
            let memory = ["malloc", "free"].map(|name| function(LIBRARY, name));
            let arguments = [0, raw, 0, memory[0], memory[1], ONLY_TYPE];
            write(
                data,
                call(function(LIBRARY, "__unDName"), &arguments) as u32,
            );
        }
        read(data)
    }
}

unsafe fn data_name(call: &mut Call) -> u64 {
    unsafe { clear_name(call.argument(0)) as u64 }
}

unsafe fn compare(call: &mut Call) -> u64 {
    let (one, other) = (call.argument(0), call.argument(1));
    match one == other {
        true => 0,
        false => unsafe { compare_names(one + 4, other + 4) as u32 as u64 },
    }
}

/// FNV-1a, in 32 bits.
unsafe fn hash(call: &mut Call) -> u64 {
    let name = unsafe { bytes(call.argument(0) + 5) };
    let add = |sum: u32, &byte: &u8| (sum ^ byte as u32).wrapping_mul(16_777_619);
    name.iter().fold(2_166_136_261, add) as u64
}

// --- `dynamic_cast` and `typeid` ---

/// `_RTTICompleteObjectLocator`, whose address goes before the table of functions.
#[derive(Clone, Copy)]
#[repr(C)]
struct Locator {
    signature: u32,
    /// Where this table is inside the whole object.
    offset: u32,
    construction: u32,
    kind: u32,
    /// Its bases.
    hierarchy: u32,
}

/// `_RTTIBaseClassDescriptor`.
#[derive(Clone, Copy)]
#[repr(C)]
struct Base {
    kind: u32,
    /// How many of those that follow are bases of this one.
    contained: u32,
    offset: i32,
    /// Where the table of virtual bases is, or -1.
    table: i32,
    in_table: i32,
    flags: u32,
}

const NOT_VISIBLE: u32 = 1;
const AMBIGUOUS: u32 = 2;

/// The whole object from one of its tables of functions.
unsafe fn whole(object: u32) -> (u32, Locator) {
    unsafe {
        let locator: Locator = read(read(read::<u32>(object) - 4));
        let mut start = object - locator.offset;
        if locator.construction != 0 {
            start -= read::<u32>(object - locator.construction);
        }
        (start, locator)
    }
}

unsafe fn base_at(start: u32, base: &Base) -> u32 {
    let mut at = start.wrapping_add_signed(base.offset);
    if base.table >= 0 {
        let table = start.wrapping_add_signed(base.table);
        // SAFETY: the compiler says that there is one there.
        let offset: i32 = unsafe { read(read::<u32>(table).wrapping_add_signed(base.in_table)) };
        at = table.wrapping_add_signed(offset + base.offset);
    }
    at
}

/// `__RTDynamicCast(object, offset, from, to, is_reference)`.
unsafe fn dynamic_cast(call: &mut Call) -> u64 {
    let (object, offset) = (call.argument(0), call.argument(1));
    let (from, to) = (call.argument(2), call.argument(3));
    if object == 0 {
        return 0;
    }
    let found = unsafe {
        let (start, locator) = whole(object);
        let source = object - offset;
        let count = read::<u32>(locator.hierarchy + 8);
        let list = read::<u32>(locator.hierarchy + 12);
        let base = |index: u32| read::<Base>(read(list + index * 4));
        let is_visible = |base: &Base| base.flags & NOT_VISIBLE == 0;
        let targets = || (0..count).filter(|&index| same_type(base(index).kind, to));
        // One that has the one that is known inside.
        let holds = |index: u32| {
            let target = base(index);
            let inside = (index + 1..=index + target.contained).filter(|&inner| inner < count);
            let mut inside = inside.map(base);
            inside.any(|inner| {
                is_visible(&inner)
                    && same_type(inner.kind, from)
                    && base_at(start, &inner) == source
            })
        };
        let above = targets().find(|&index| holds(index));
        // And if not, one that is next to it, if there is no doubt which one it is.
        let beside = || {
            let mut all = targets().map(base);
            all.find(|one| one.flags & (NOT_VISIBLE | AMBIGUOUS) == 0)
        };
        let found = above.map(base).or_else(beside);
        found.map(|base| base_at(start, &base))
    };
    match found {
        Some(at) => at as u64,
        None if call.argument(4) != 0 => unsafe { throw_known(call, "Bad dynamic_cast!", CAST) },
        None => 0,
    }
}

unsafe fn type_id(call: &mut Call) -> u64 {
    match call.argument(0) {
        0 => unsafe { throw_known(call, "Attempted a typeid of nullptr pointer!", TYPE_ID) },
        object => unsafe { whole(object).1.kind as u64 },
    }
}

unsafe fn cast_to_void(call: &mut Call) -> u64 {
    match call.argument(0) {
        0 => 0,
        object => unsafe { whole(object).0 as u64 },
    }
}

// --- `exception`: a table of functions, its text, and whether the text is its own ---

unsafe fn set_text(at: u32, text: u32, is_own: bool) {
    unsafe {
        let text = match text != 0 && is_own {
            true => call(function(LIBRARY, "_strdup"), &[text as u64]) as u32,
            false => text,
        };
        write(at, [exception_table(), text, is_own as u32]);
    }
}

unsafe fn new_exception(call: &mut Call) -> u64 {
    let at = call.frame.ecx;
    unsafe {
        match call.name {
            "??0exception@@QAE@XZ" => set_text(at, 0, false),
            "??0exception@@QAE@ABQBDH@Z" => set_text(at, read(call.argument(0)), false),
            _ => set_text(at, read(call.argument(0)), true),
        }
    }
    at as u64
}

unsafe fn copy_exception(call: &mut Call) -> u64 {
    let (at, from) = (call.frame.ecx, call.argument(0));
    unsafe { set_text(at, read(from + 4), read::<u8>(from + 8) != 0) };
    at as u64
}

unsafe fn delete_text(call_: &mut Call) -> u64 {
    let at = call_.frame.ecx;
    unsafe {
        if read::<u8>(at + 8) != 0 {
            call(function(LIBRARY, "free"), &[read::<u32>(at + 4) as u64]);
        }
        write(at + 4, [0u32; 2]);
    }
    at as u64
}

/// With a one, also its memory.
unsafe fn delete_exception(call_: &mut Call) -> u64 {
    let at = unsafe { delete_text(call_) };
    if call_.argument(0) & 1 != 0 {
        unsafe { call(function(LIBRARY, "free"), &[at]) };
    }
    at
}

unsafe fn what(call: &mut Call) -> u64 {
    match unsafe { read::<u32>(call.frame.ecx + 4) } {
        0 => c"Unknown exception".as_ptr() as u64,
        text => text as u64,
    }
}

const CAST: &[&str] = &[".?AVbad_cast@std@@", ".?AVexception@std@@"];
const TYPE_ID: &[&str] = &[".?AVbad_typeid@std@@", ".?AVexception@std@@"];

/// Throws one of the exceptions of the language itself.
unsafe fn throw_known(call: &mut Call, text: &str, types: FunctionTypes) -> ! {
    let text = alloc::format!("{text}\0").leak().as_ptr() as u64;
    let object = thread::forever([exception_table(), low(text), 0]);
    unsafe { throw_object(call, object, 12, types, type_table()) }
}
