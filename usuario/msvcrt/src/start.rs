//! Start and end of a C program.

use crate::Global;
use crate::streams::{flush_all, write_error};
use crate::strings::{duplicate, slice, wide};
use crate::sys::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

type Function = unsafe extern "C" fn();
type Checked = unsafe extern "C" fn() -> i32;

/// Set to true by the startup code of `ucrtbase` programs.
static MODERN: AtomicBool = AtomicBool::new(false);

pub fn is_modern() -> bool {
    MODERN.load(Ordering::Relaxed)
}

/// Variables the library shares with the program, and the functions that give their address.
macro_rules! shared {
    ($($name:ident $getter:ident: $kind:ty = $value:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub static $name: Global<$kind> = Global::new($value);

        #[unsafe(no_mangle)]
        pub extern "C" fn $getter() -> *mut $kind {
            $name.get()
        }
    )* };
}

shared! {
    __argc __p___argc: i32 = 0;
    __argv __p___argv: *mut *mut u8 = ptr::null_mut();
    __wargv __p___wargv: *mut *mut u16 = ptr::null_mut();
    _acmdln __p__acmdln: *const u8 = ptr::null();
    _wcmdln __p__wcmdln: *const u16 = ptr::null();
    _pgmptr __p__pgmptr: *mut u8 = ptr::null_mut();
    _wpgmptr __p__wpgmptr: *mut u16 = ptr::null_mut();
    _fmode __p__fmode: i32 = 0;
    _commode __p__commode: i32 = 0;
    _osver __p__osver: u32 = 26100;
    _winver __p__winver: u32 = 0xA00;
    _winmajor __p__winmajor: u32 = 10;
    _winminor __p__winminor: u32 = 0;
}

pub fn init() {
    let program = read_text(|size, buffer| {
        // SAFETY: the buffer given by `read_text` has the size it says.
        unsafe { GetModuleFileNameW(0, buffer, size) }
    });
    // SAFETY: there are no other threads yet.
    unsafe {
        *_acmdln.get() = GetCommandLineA();
        *_wcmdln.get() = GetCommandLineW();
        *_pgmptr.get() = duplicate(&narrow(&program));
        *_wpgmptr.get() = duplicate(&program);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_pgmptr(target: *mut *mut u8) -> i32 {
    unsafe { *target = *_pgmptr.get() };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_wpgmptr(target: *mut *mut u16) -> i32 {
    unsafe { *target = *_wpgmptr.get() };
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_fmode(mode: i32) -> i32 {
    // SAFETY: it is an integer.
    unsafe { *_fmode.get() = mode };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_fmode(mode: *mut i32) -> i32 {
    unsafe { *mode = *_fmode.get() };
    0
}

// --- Argumentos ---

const QUOTE: u16 = b'"' as u16;
const BACKSLASH: u16 = b'\\' as u16;

/// An argument, and whether it has wildcards that were not in quotes.
type Argument = (Vec<u16>, bool);

/// Splits the command line with the rules in Microsoft's documentation.
fn split_line(line: &[u16]) -> Vec<Argument> {
    let is_space = |c: u16| c == b' ' as u16 || c == b'\t' as u16;
    let mut result = Vec::new();
    // The program name only understands quotes.
    let (mut at, mut quoted) = (0, false);
    let mut program = Vec::new();
    while at < line.len() && (quoted || !is_space(line[at])) {
        if line[at] == QUOTE {
            quoted = !quoted;
        } else {
            program.push(line[at]);
        }
        at += 1;
    }
    result.push((program, false));
    loop {
        while at < line.len() && is_space(line[at]) {
            at += 1;
        }
        if at >= line.len() {
            return result;
        }
        let (mut text, mut pattern, mut quoted) = (Vec::new(), false, false);
        while at < line.len() && (quoted || !is_space(line[at])) {
            let slashes = line[at..].iter().take_while(|&&c| c == BACKSLASH).count();
            at += slashes;
            if line.get(at) != Some(&QUOTE) {
                text.resize(text.len() + slashes, BACKSLASH);
                if slashes == 0 {
                    let c = line[at];
                    pattern |= !quoted && (c == b'*' as u16 || c == b'?' as u16);
                    text.push(c);
                    at += 1;
                }
                continue;
            }
            text.resize(text.len() + slashes / 2, BACKSLASH);
            at += 1;
            if slashes % 2 == 1 {
                text.push(QUOTE);
            } else if quoted && line.get(at) == Some(&QUOTE) {
                // Two consecutive quotes inside others are a real one.
                text.push(QUOTE);
                at += 1;
            } else {
                quoted = !quoted;
            }
        }
        result.push((text, pattern));
    }
}

/// Replaces an argument with wildcards with the files there are, in order.
fn expand((text, pattern): Argument, result: &mut Vec<Vec<u16>>) {
    if !pattern {
        result.push(text);
        return;
    }
    let is_separator = |&c: &u16| c == BACKSLASH || c == b'/' as u16 || c == b':' as u16;
    let folder = text.iter().rposition(is_separator).map_or(0, |at| at + 1);
    let mut found = Vec::new();
    let search_text = [&text[..], &[0]].concat();
    // SAFETY: the path ends in a null and `data` is a structure of integers.
    unsafe {
        let mut data: FindData = core::mem::zeroed();
        let search = FindFirstFileW(search_text.as_ptr(), &mut data);
        if search != INVALID_HANDLE {
            loop {
                let name = slice(data.name.as_ptr());
                if name != [b'.' as u16] && name != [b'.' as u16; 2] {
                    found.push([&text[..folder], name].concat());
                }
                if FindNextFileW(search, &mut data) == 0 {
                    break;
                }
            }
            FindClose(search);
        }
    }
    if found.is_empty() {
        found.push(text);
    }
    found.sort();
    result.append(&mut found);
}

fn configure(wildcards: bool) {
    // SAFETY: the command line ends in a null, and the variables are set by the program's startup
    // code, when there is still only one thread.
    unsafe {
        if !(*__argv.get()).is_null() {
            return;
        }
        let mut arguments = Vec::new();
        for (text, pattern) in split_line(wide(*_wcmdln.get())) {
            expand((text, pattern && wildcards), &mut arguments);
        }
        let narrow = arguments.iter().map(|text| duplicate(&narrow(text)));
        let wide = arguments.iter().map(|text| duplicate(text));
        let narrow: Box<[_]> = narrow.chain([ptr::null_mut()]).collect();
        let wide: Box<[_]> = wide.chain([ptr::null_mut()]).collect();
        *__argc.get() = arguments.len() as i32;
        *__argv.get() = Box::leak(narrow).as_mut_ptr();
        *__wargv.get() = Box::leak(wide).as_mut_ptr();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __getmainargs(
    count: *mut i32,
    arguments: *mut *mut *mut u8,
    environment: *mut *mut *mut u8,
    wildcards: i32,
    _new_mode: *const i32,
) -> i32 {
    configure(wildcards != 0);
    unsafe {
        *count = *__argc.get();
        *arguments = *__argv.get();
        *environment = *crate::environment::_environ.get();
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wgetmainargs(
    count: *mut i32,
    arguments: *mut *mut *mut u16,
    environment: *mut *mut *mut u16,
    wildcards: i32,
    _new_mode: *const i32,
) -> i32 {
    configure(wildcards != 0);
    unsafe {
        *count = *__argc.get();
        *arguments = *__wargv.get();
        *environment = *crate::environment::_wenviron.get();
    }
    0
}

const EXPANDED_ARGUMENTS: i32 = 2;

#[unsafe(no_mangle)]
pub extern "C" fn _configure_narrow_argv(mode: i32) -> i32 {
    MODERN.store(true, Ordering::Relaxed);
    configure(mode == EXPANDED_ARGUMENTS);
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _configure_wide_argv(mode: i32) -> i32 {
    _configure_narrow_argv(mode)
}

/// The command line without the program name.
unsafe fn arguments_of<T: crate::strings::Unit>(line: *const T) -> *const T {
    let text = unsafe { slice(line) };
    let (mut at, mut quoted) = (0, false);
    while at < text.len() && (quoted || text[at].code() > 32) {
        quoted ^= text[at].code() == QUOTE as u32;
        at += 1;
    }
    while at < text.len() && text[at].code() <= 32 {
        at += 1;
    }
    unsafe { line.add(at) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_narrow_winmain_command_line() -> *const u8 {
    // SAFETY: it is the command line, which ends in a null.
    unsafe { arguments_of(*_acmdln.get()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_wide_winmain_command_line() -> *const u16 {
    // SAFETY: same as above.
    unsafe { arguments_of(*_wcmdln.get()) }
}

/// Type of program: decides whether errors go to the console or to a window.
#[unsafe(no_mangle)]
pub extern "C" fn __set_app_type(_kind: i32) {}

#[unsafe(no_mangle)]
pub extern "C" fn _set_app_type(_kind: i32) {
    MODERN.store(true, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn _query_app_type() -> i32 {
    1
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_error_mode(_mode: i32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _initterm(mut at: *const Option<Function>, end: *const Option<Function>) {
    while at < end {
        unsafe {
            if let Some(function) = *at {
                function();
            }
            at = at.add(1);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _initterm_e(
    mut at: *const Option<Checked>,
    end: *const Option<Checked>,
) -> i32 {
    while at < end {
        unsafe {
            if let Some(function) = *at {
                let result = function();
                if result != 0 {
                    return result;
                }
            }
            at = at.add(1);
        }
    }
    0
}

// --- Final ---

static AT_EXIT: Lock<Vec<Function>> = Lock::new(Vec::new());
static AT_QUICK_EXIT: Lock<Vec<Function>> = Lock::new(Vec::new());

/// Calls the registered functions, starting with the last. One of them may register others.
fn run(list: &Lock<Vec<Function>>) {
    loop {
        let next = list.lock().pop();
        let Some(function) = next else {
            return;
        };
        // SAFETY: the program registered it for this.
        unsafe { function() };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _onexit(function: Option<Function>) -> Option<Function> {
    AT_EXIT.lock().push(function?);
    function
}

#[unsafe(no_mangle)]
pub extern "C" fn atexit(function: Option<Function>) -> i32 {
    if _onexit(function).is_some() { 0 } else { -1 }
}

#[unsafe(no_mangle)]
pub extern "C" fn _crt_atexit(function: Option<Function>) -> i32 {
    atexit(function)
}

#[unsafe(no_mangle)]
pub extern "C" fn _crt_at_quick_exit(function: Option<Function>) -> i32 {
    function.map_or(-1, |function| {
        AT_QUICK_EXIT.lock().push(function);
        0
    })
}

/// Table of exit functions of each DLL or program: start, end and limit.
#[repr(C)]
pub struct ExitTable([*mut Option<Function>; 3]);

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _initialize_onexit_table(table: *mut ExitTable) -> i32 {
    unsafe {
        let ExitTable([start, end, _]) = *table;
        if start == end {
            (*table).0 = [ptr::null_mut(); 3];
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _register_onexit_function(
    table: *mut ExitTable,
    function: Option<Function>,
) -> i32 {
    static LOCK: Lock<()> = Lock::new(());
    let _guard = LOCK.lock();
    unsafe {
        let [start, end, limit] = &mut (*table).0;
        if *end == *limit {
            let count = end.offset_from(*start) as usize;
            let capacity = (count * 2).max(32);
            let block = crate::memory::realloc((*start).cast(), capacity * 8);
            if block.is_null() {
                return -1;
            }
            *start = block.cast();
            *end = (*start).add(count);
            *limit = (*start).add(capacity);
        }
        **end = function;
        *end = (*end).add(1);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _execute_onexit_table(table: *mut ExitTable) -> i32 {
    unsafe {
        while (*table).0[1] > (*table).0[0] {
            (*table).0[1] = (*table).0[1].sub(1);
            let end = (*table).0[1];
            if let Some(function) = *end {
                function();
            }
        }
        crate::memory::free((*table).0[0].cast());
        (*table).0 = [ptr::null_mut(); 3];
    }
    0
}

/// The old version of the same.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __dllonexit(
    function: Option<Function>,
    start: *mut *mut Option<Function>,
    end: *mut *mut Option<Function>,
) -> Option<Function> {
    unsafe {
        let count = (*end).offset_from(*start) as usize;
        let block = crate::memory::realloc((*start).cast(), (count + 1) * 8);
        if block.is_null() {
            return None;
        }
        *start = block.cast();
        (*start).add(count).write(function);
        *end = (*start).add(count + 1);
    }
    function
}

#[unsafe(no_mangle)]
pub extern "C" fn _cexit() {
    run(&AT_EXIT);
    flush_all();
}

#[unsafe(no_mangle)]
pub extern "C" fn _c_exit() {}

#[unsafe(no_mangle)]
pub extern "C" fn exit(code: i32) -> ! {
    _cexit();
    _exit(code)
}

#[unsafe(no_mangle)]
pub extern "C" fn _exit(code: i32) -> ! {
    // SAFETY: it has no requirements.
    unsafe { ExitProcess(code as u32) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _Exit(code: i32) -> ! {
    _exit(code)
}

#[unsafe(no_mangle)]
pub extern "C" fn quick_exit(code: i32) -> ! {
    run(&AT_QUICK_EXIT);
    _exit(code)
}

/// The process ends without having gone through `exit`. The other threads no longer exist and may
/// have kept some lock, but `ntdll` takes that into account.
pub fn detach() {
    flush_all();
}

#[unsafe(no_mangle)]
pub extern "C" fn _register_thread_local_exe_atexit_callback(_callback: u64) {}

#[unsafe(no_mangle)]
pub extern "C" fn _amsg_exit(code: i32) {
    write_error(alloc::format!("\nruntime error R60{code:02}\n").as_bytes());
    _exit(255)
}
