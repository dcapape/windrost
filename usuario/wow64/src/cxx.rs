//! C++ exceptions of 32-bit programs, with the tables that the compiler of Microsoft leaves in the image. They
//! are in the format that LLVM also writes (`WinEHStatePass`), and all the addresses in them are whole.

pub mod types;

use crate::gateway::{self, Call, call_32, call_piece, place, resume};
use crate::seh::{self, CONTINUE_SEARCH, Record, Registers, of};
use crate::{bytes, low, read, write};
use alloc::collections::BTreeMap;
use comun::nt::ExceptionRecord;
use comun::user::Lock;
use core::arch::global_asm;

/// Code of a C++ exception: "msc".
const THROWN: u32 = 0xE06D_7363;
const MAGIC: u32 = 0x1993_0520;

// Calls a method: ECX has the object, and it takes its arguments off the stack.
global_asm!(
    ".code32",
    ".globl wow64_method",
    "wow64_method:",
    "push ebp",
    "mov ebp, esp",
    "mov ecx, [ebp + 12]",
    "cmp dword ptr [ebp + 16], 1",
    "jb 3f",
    "je 2f",
    "push dword ptr [ebp + 24]",
    "2:",
    "push dword ptr [ebp + 20]",
    "3:",
    "call dword ptr [ebp + 8]",
    "mov esp, ebp",
    "pop ebp",
    "ret",
    ".code64",
);

unsafe extern "C" {
    fn wow64_method();
}

unsafe fn method(function: u32, object: u32, arguments: &[u32]) {
    let argument = |index: usize| arguments.get(index).copied().unwrap_or(0);
    let all = [
        function,
        object,
        arguments.len() as u32,
        argument(0),
        argument(1),
    ];
    unsafe { call_32(low(wow64_method as *const () as u64), &all) };
}

/// The gateway of `__CxxFrameHandler3`, which receives the tables of the function in EAX. The others lose
/// it, so this one keeps it before in EDX.
pub fn gateway(name: &'static str) -> u32 {
    let usual = gateway::to_own(0, name, frame_handler, 0);
    // mov edx, eax; mov eax, usual; jmp eax
    let mut code = [0x8B, 0xD0, 0xB8, 0, 0, 0, 0, 0xFF, 0xE0];
    code[3..7].copy_from_slice(&usual.to_le_bytes());
    gateway::piece(&code)
}

/// What each thread is handling, for `throw;`.
static CURRENT: Lock<BTreeMap<u32, [u32; 2]>> = Lock::new(BTreeMap::new());

/// `_CxxThrowException(object, information)`.
pub unsafe fn throw(call: &mut Call) -> u64 {
    let mut thrown = [call.argument(0), call.argument(1)];
    if thrown == [0, 0] {
        let current = CURRENT.lock().get(&crate::thread::id()).copied();
        match current {
            Some(current) => thrown = current,
            // There is nothing to throw again: it is `terminate`.
            None => unsafe { crate::RtlExitUserProcess(3) },
        }
    }
    let mut record = Record {
        code: THROWN,
        flags: ExceptionRecord::NONCONTINUABLE,
        count: 3,
        ..Record::default()
    };
    record.parameters[..3].copy_from_slice(&[MAGIC, thrown[0], thrown[1]]);
    unsafe { seh::raise_here(record, call) }
}

type FunctionTypes = &'static [&'static str];

/// Throws an object that is written here, of these types: its own and its bases.
unsafe fn throw_object(
    call: &mut Call,
    object: u32,
    size: u32,
    types: FunctionTypes,
    table: u32,
) -> ! {
    let mut list = alloc::vec![types.len() as u32];
    for name in types {
        let mut kind = alloc::vec![table, 0];
        let text: alloc::vec::Vec<u8> = name.bytes().chain([0; 4]).collect();
        let words = text.chunks_exact(4);
        kind.extend(words.map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]])));
        let kind = low(kind.leak().as_ptr() as u64);
        list.push(crate::thread::forever(Conversion {
            flags: 0,
            kind,
            offset: 0,
            table: -1,
            in_table: 0,
            size,
            copy: 0,
        }));
    }
    let list = low(list.leak().as_ptr() as u64);
    // `ThrowInfo`: without a destructor, since the object stays.
    let information = crate::thread::forever([0, 0, 0, list]);
    let mut record = Record {
        code: THROWN,
        flags: ExceptionRecord::NONCONTINUABLE,
        count: 3,
        ..Record::default()
    };
    record.parameters[..3].copy_from_slice(&[MAGIC, object, information]);
    unsafe { seh::raise_here(record, call) }
}

/// `FuncInfo`, the tables of a function.
#[derive(Clone, Copy)]
#[repr(C)]
struct Tables {
    magic: u32,
    states: u32,
    /// For each state, the one that goes before and what has to be done on the way.
    unwinds: u32,
    tries: u32,
    try_list: u32,
}

/// `TryBlockMapEntry`.
#[derive(Clone, Copy)]
#[repr(C)]
struct Try {
    first: i32,
    last: i32,
    last_catch: i32,
    catches: u32,
    list: u32,
}

/// `HandlerType`.
#[derive(Clone, Copy)]
#[repr(C)]
struct Catch {
    flags: u32,
    /// `TypeDescriptor`, or zero for `catch (...)`.
    kind: u32,
    /// Where the object goes, from EBP.
    object: i32,
    code: u32,
}

/// `CatchableType`.
#[derive(Clone, Copy)]
#[repr(C)]
struct Conversion {
    flags: u32,
    kind: u32,
    /// Where the base class is.
    offset: i32,
    table: i32,
    in_table: i32,
    size: u32,
    copy: u32,
}

const BY_REFERENCE: u32 = 8;
const IS_SIMPLE: u32 = 1;
const HAS_VIRTUAL_BASE: u32 = 4;

// Positions from what the function puts on the list: before it, its ESP; after it, its state and its EBP.
const STATE: u32 = 8;
const EBP: u32 = 12;
const ESP: u32 = 4;

/// The name of a type goes after its table of functions and an empty place.
unsafe fn same_type(one: u32, other: u32) -> bool {
    one == other || unsafe { bytes(one + 8) == bytes(other + 8) }
}

/// How what was thrown becomes what a `catch` expects.
unsafe fn conversion(information: u32, catch: &Catch) -> Option<Conversion> {
    unsafe {
        let list = read::<u32>(information + 12);
        let all = (0..read::<u32>(list)).map(|index| read::<u32>(list + 4 + index * 4));
        let mut all = all.map(|at| read::<Conversion>(at));
        all.find(|one| same_type(one.kind, catch.kind))
    }
}

/// Leaves the object in its place, in the function that catches it.
unsafe fn give_object(object: u32, conversion: &Conversion, catch: &Catch, ebp: u32) {
    if catch.object == 0 {
        return;
    }
    let to = ebp.wrapping_add_signed(catch.object);
    let base = |object: u32| {
        let mut at = object.wrapping_add_signed(conversion.offset);
        if conversion.table >= 0 {
            let table = object.wrapping_add_signed(conversion.table);
            at = table;
            // SAFETY: the compiler says where the table of its virtual bases is.
            unsafe {
                let offsets = read::<u32>(table);
                let offset = read::<i32>(offsets.wrapping_add_signed(conversion.in_table));
                at = at.wrapping_add_signed(offset + conversion.offset);
            }
        }
        at
    };
    unsafe {
        if catch.flags & BY_REFERENCE != 0 {
            write(to, base(object));
        } else if conversion.flags & IS_SIMPLE != 0 {
            let (from, size) = (object as u64 as *const u8, conversion.size as usize);
            (to as u64 as *mut u8).copy_from(from, size);
            // A pointer to a class that has it among its bases.
            if size == 4 && read::<u32>(to) != 0 {
                write(to, base(read(to)));
            }
        } else if conversion.copy == 0 {
            let from = base(object) as u64 as *const u8;
            (to as u64 as *mut u8).copy_from(from, conversion.size as usize);
        } else if conversion.flags & HAS_VIRTUAL_BASE != 0 {
            method(conversion.copy, to, &[base(object), 1]);
        } else {
            method(conversion.copy, to, &[base(object)]);
        }
    }
}

/// Destroys what the function has, until it is in that state.
unsafe fn unwind_to(frame: u32, tables: &Tables, target: i32) {
    unsafe {
        loop {
            let state = read::<i32>(frame + STATE);
            if state <= target || state < 0 || state as u32 >= tables.states {
                return;
            }
            let [before, code] = read::<[u32; 2]>(tables.unwinds + state as u32 * 8);
            write(frame + STATE, before);
            if code != 0 {
                call_piece(code, frame + EBP);
            }
        }
    }
}

/// Destroys what was thrown, which was in the stack of whoever threw it.
unsafe fn destroy(thrown: [u32; 2]) {
    let [object, information] = thrown;
    if object != 0 && information != 0 {
        unsafe {
            let code = read::<u32>(information + 4);
            if code != 0 {
                method(code, object, &[]);
            }
        }
    }
}

/// `__CxxFrameHandler3(record, frame, context, other)`, with the tables in EDX.
pub unsafe fn frame_handler(call: &mut Call) -> u64 {
    const UNWINDING: u32 = ExceptionRecord::UNWINDING | ExceptionRecord::EXIT_UNWIND;
    unsafe {
        let (record_at, frame) = (call.argument(0), call.argument(1));
        let tables: Tables = read(call.frame.edx);
        let record: Record = read(record_at);
        if tables.magic & 0x1FFF_FFFF < MAGIC {
            return CONTINUE_SEARCH as u64;
        }
        if record.flags & UNWINDING != 0 {
            unwind_to(frame, &tables, -1);
            return CONTINUE_SEARCH as u64;
        }
        let state = read::<i32>(frame + STATE);
        let is_ours = record.code == THROWN && record.count >= 3;
        let [_, object, information] = [0, 1, 2].map(|index| record.parameters[index]);
        for index in 0..tables.tries {
            let one: Try = read(tables.try_list + index * size_of::<Try>() as u32);
            if !(one.first..=one.last).contains(&state) {
                continue;
            }
            for index in 0..one.catches {
                let catch: Catch = read(one.list + index * size_of::<Catch>() as u32);
                let takes_all = catch.kind == 0 || read::<u8>(catch.kind + 8) == 0;
                let found = match is_ours {
                    true if !takes_all => conversion(information, &catch),
                    _ => None,
                };
                // Only those of C++ are caught, as the compiler asks by default.
                if !is_ours || !takes_all && found.is_none() {
                    continue;
                }
                let ebp = frame + EBP;
                if let Some(conversion) = &found {
                    give_object(object, conversion, &catch, ebp);
                }
                let registers: Registers = read(call.argument(2));
                seh::unwind(frame, Some(record_at), &registers);
                unwind_to(frame, &tables, one.first);
                // The states of the `catch` itself are right after those of its `try`.
                write(frame + STATE, one.last + 1);
                let thrown = [object, information];
                let me = crate::thread::id();
                let before = CURRENT.lock().insert(me, thrown);
                let esp = read(frame - ESP);
                let next = call_piece(catch.code, ebp);
                match before {
                    Some(before) => CURRENT.lock().insert(me, before),
                    None => CURRENT.lock().remove(&me),
                };
                if before != Some(thrown) {
                    destroy(thrown);
                }
                write(frame + STATE, state_outside(&tables, &one));
                write(frame - ESP, esp);
                resume(&place(next, esp, ebp), 0);
            }
        }
        let _ = of(&record);
        CONTINUE_SEARCH as u64
    }
}

/// The state around a `try`.
unsafe fn state_outside(tables: &Tables, one: &Try) -> i32 {
    unsafe { read(tables.unwinds + one.first as u32 * 8) }
}
