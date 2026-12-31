//! x64 stack unwinding (`comun::unwind`), with the tables of the images and those that the programs
//! register for the code they generate.

use crate::loader;
use crate::sync::Lock;
use alloc::vec::Vec;
use comun::nt::{Context, RuntimeFunction, Status};
use comun::unwind::{self, search};
pub use comun::unwind::{EXCEPTION_HANDLER, TERMINATION_HANDLER};

/// Tables a program registers for the code it generates.
struct DynamicTable {
    functions: *const RuntimeFunction,
    count: usize,
    base: u64,
}

static DYNAMIC: Lock<Vec<DynamicTable>> = Lock::new(Vec::new());

/// Gives the function an address belongs to, or null.
type FindFunction = extern "system" fn(u64, u64) -> *const RuntimeFunction;

/// A piece of code whose functions are given by the program when asked.
#[derive(Clone, Copy)]
struct Asked {
    identifier: u64,
    base: u64,
    size: u32,
    find: FindFunction,
    context: u64,
}

static ASKED: Lock<Vec<Asked>> = Lock::new(Vec::new());

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLookupFunctionEntry(
    pc: u64,
    image_base: *mut u64,
    _history: u64,
) -> *const RuntimeFunction {
    if let Some((base, functions, count)) = loader::function_table(pc) {
        unsafe { *image_base = base };
        return unsafe { search(functions.cast(), count, (pc - base) as u32) };
    }
    for table in DYNAMIC.lock().iter() {
        if let Ok(offset) = u32::try_from(pc.wrapping_sub(table.base)) {
            // SAFETY: the program has registered it with that size.
            let found = unsafe { search(table.functions, table.count, offset) };
            if !found.is_null() {
                unsafe { *image_base = table.base };
                return found;
            }
        }
    }
    let holds = |asked: &&Asked| pc.wrapping_sub(asked.base) < asked.size as u64;
    let asked = ASKED.lock().iter().find(holds).copied();
    if let Some(asked) = asked {
        // Without the lock: it is the program's code.
        let found = (asked.find)(pc, asked.context);
        if !found.is_null() {
            unsafe { *image_base = asked.base };
            return found;
        }
    }
    unsafe { *image_base = 0 };
    core::ptr::null()
}

/// The identifier has its two low bits set, to tell it apart from a table.
#[unsafe(no_mangle)]
pub extern "system" fn RtlInstallFunctionTableCallback(
    identifier: u64,
    base: u64,
    size: u32,
    find: FindFunction,
    context: u64,
    _debugger_library: *const u16,
) -> u8 {
    if identifier & 3 != 3 {
        return 0;
    }
    ASKED.lock().push(Asked {
        identifier,
        base,
        size,
        find,
        context,
    });
    1
}

/// A table with room for more functions, which are counted as they come with
/// `RtlGrowFunctionTable`. The identifier is the address of the table.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlAddGrowableFunctionTable(
    target: *mut u64,
    functions: *const RuntimeFunction,
    count: u32,
    _maximum: u32,
    start: u64,
    _end: u64,
) -> Status {
    RtlAddFunctionTable(functions, count, start);
    unsafe { *target = functions as u64 };
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGrowFunctionTable(table: u64, count: u32) {
    let mut tables = DYNAMIC.lock();
    if let Some(table) = tables.iter_mut().find(|one| one.functions as u64 == table) {
        table.count = count as usize;
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDeleteGrowableFunctionTable(table: u64) {
    RtlDeleteFunctionTable(table as *const RuntimeFunction);
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlAddFunctionTable(
    functions: *const RuntimeFunction,
    count: u32,
    base: u64,
) -> u8 {
    DYNAMIC.lock().push(DynamicTable {
        functions,
        count: count as usize,
        base,
    });
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDeleteFunctionTable(functions: *const RuntimeFunction) -> u8 {
    if functions as u64 & 3 == 3 {
        let mut asked = ASKED.lock();
        let before = asked.len();
        asked.retain(|one| one.identifier != functions as u64);
        return (asked.len() < before) as u8;
    }
    let mut tables = DYNAMIC.lock();
    let before = tables.len();
    tables.retain(|table| table.functions != functions);
    (tables.len() < before) as u8
}

/// Leaves in `context` the registers the caller of the function had. Returns the function's
/// handler, if it has one of the requested type.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlVirtualUnwind(
    handler_type: u32,
    image_base: u64,
    pc: u64,
    function: *const RuntimeFunction,
    context: *mut Context,
    handler_data: *mut u64,
    establisher_frame: *mut u64,
    _pointers: u64,
) -> u64 {
    let (mut data, mut frame) = (0, 0);
    unsafe {
        let handler = unwind::virtual_unwind(
            handler_type,
            image_base,
            pc,
            function,
            &mut *context,
            &mut data,
            &mut frame,
        );
        *establisher_frame = frame;
        if handler != 0 {
            *handler_data = data;
        }
        handler
    }
}
