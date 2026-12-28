//! Threads, signals and other programs.

use crate::errno::{self, EINVAL, ENOENT};
use crate::strings::{bytes, slice, wide};
use crate::sys::*;
use crate::{Global, streams};
use alloc::vec::Vec;
use comun::nt::ExceptionRecord;
use comun::user::Lock;
use core::arch::global_asm;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

// It depends on who calls it: the export table forwards to the one in `ntdll`.
global_asm!(
    ".section .drectve,\"yn\"",
    ".ascii \" -export:__C_specific_handler=ntdll.__C_specific_handler\"",
    ".text",
);

static START: AtomicU64 = AtomicU64::new(0);

pub fn init() {
    let mut now = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    START.store(now as u64, Ordering::Relaxed);
}

pub fn start_time() -> i64 {
    START.load(Ordering::Relaxed) as i64
}

// --- Hilos ---

/// Function and argument of a new thread.
struct Start {
    function: u64,
    argument: u64,
}

extern "system" fn thread_start(start: u64) -> u32 {
    // SAFETY: `_beginthreadex` created it for this thread.
    let start = unsafe { alloc::boxed::Box::from_raw(start as *mut Start) };
    // SAFETY: it is the function the program gave.
    let function: extern "system" fn(u64) -> u32 = unsafe { core::mem::transmute(start.function) };
    function(start.argument)
}

extern "system" fn plain_thread_start(start: u64) -> u32 {
    thread_start(start);
    0
}

fn begin(
    security: u64,
    stack: u32,
    entry: extern "system" fn(u64) -> u32,
    start: Start,
    flags: u32,
    id: *mut u32,
) -> u64 {
    let start = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(start));
    // SAFETY: the block belongs to the new thread.
    let thread = unsafe { CreateThread(security, stack as usize, entry, start as u64, flags, id) };
    if thread == 0 {
        // SAFETY: the thread never came to exist.
        drop(unsafe { alloc::boxed::Box::from_raw(start) });
        errno::from_last();
    }
    thread
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _beginthreadex(
    security: u64,
    stack: u32,
    function: u64,
    argument: u64,
    flags: u32,
    id: *mut u32,
) -> u64 {
    if function == 0 {
        errno::set(EINVAL);
        return 0;
    }
    let mut ignored = 0;
    let id = if id.is_null() { &mut ignored } else { id };
    let start = Start { function, argument };
    begin(security, stack, thread_start, start, flags, id)
}

/// The handle it returns closes by itself when the thread ends.
#[unsafe(no_mangle)]
pub extern "C" fn _beginthread(function: u64, stack: u32, argument: u64) -> u64 {
    const SUSPENDED: u32 = 4;
    let mut id = 0;
    let start = Start { function, argument };
    let thread = begin(0, stack, plain_thread_start, start, SUSPENDED, &mut id);
    if thread == 0 {
        return u64::MAX;
    }
    // SAFETY: it is the newly created thread.
    unsafe { ResumeThread(thread) };
    thread
}

#[unsafe(no_mangle)]
pub extern "C" fn _endthreadex(code: u32) -> ! {
    // SAFETY: it has no requirements.
    unsafe { ExitThread(code) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _endthread() -> ! {
    _endthreadex(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn _getpid() -> i32 {
    // SAFETY: it has no requirements.
    unsafe { GetCurrentProcessId() as i32 }
}

#[unsafe(no_mangle)]
pub extern "C" fn _sleep(ms: u32) {
    // SAFETY: it has no requirements.
    unsafe { Sleep(ms) };
}

#[unsafe(no_mangle)]
pub extern "C" fn _beep(_frequency: u32, ms: u32) {
    _sleep(ms);
}

// --- Signals ---

const SIGINT: i32 = 2;
const SIGILL: i32 = 4;
const SIGFPE: i32 = 8;
const SIGSEGV: i32 = 11;
const SIGTERM: i32 = 15;
const SIGBREAK: i32 = 21;
const SIGABRT: i32 = 22;
const SIG_DFL: u64 = 0;
const SIG_IGN: u64 = 1;
const SIG_ERR: u64 = u64::MAX;

static HANDLERS: Lock<[u64; 23]> = Lock::new([SIG_DFL; 23]);

fn signal_index(signal: i32) -> Option<usize> {
    let signal = if signal == 6 { SIGABRT } else { signal };
    matches!(
        signal,
        SIGINT | SIGILL | SIGFPE | SIGSEGV | SIGTERM | SIGBREAK | SIGABRT
    )
    .then_some(signal as usize)
}

#[unsafe(no_mangle)]
pub extern "C" fn signal(signal: i32, handler: u64) -> u64 {
    let Some(index) = signal_index(signal) else {
        errno::set(EINVAL);
        return SIG_ERR;
    };
    if matches!(signal, SIGINT | SIGBREAK) {
        static WATCHING: AtomicBool = AtomicBool::new(false);
        if !WATCHING.swap(true, Ordering::Relaxed) {
            // SAFETY: the function is valid as long as the process lasts.
            unsafe { SetConsoleCtrlHandler(interrupted, 1) };
        }
    }
    core::mem::replace(&mut HANDLERS.lock()[index], handler)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
}

/// Converts console notifications into signals. It arrives in a thread of its own.
extern "system" fn interrupted(event: u32) -> i32 {
    match event {
        0 => deliver(SIGINT) as i32,
        1 => deliver(SIGBREAK) as i32,
        _ => 0,
    }
}

/// Calls the program if it wants to know. Returns whether it has handled it.
fn deliver(signal: i32) -> bool {
    let Some(index) = signal_index(signal) else {
        return false;
    };
    // Each notification removes its handler, which sets itself again if it wants.
    let mut handlers = HANDLERS.lock();
    let handler = handlers[index];
    if handler == SIG_IGN {
        return true;
    }
    handlers[index] = SIG_DFL;
    drop(handlers);
    if handler == SIG_DFL {
        return false;
    }
    // SAFETY: it is the function the program gave.
    let handler: extern "C" fn(i32, i32) = unsafe { core::mem::transmute(handler) };
    handler(signal, 0);
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn raise(signal: i32) -> i32 {
    if signal_index(signal).is_none() {
        errno::set(EINVAL);
        return -1;
    }
    if !deliver(signal) {
        crate::start::_exit(3);
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn abort() -> ! {
    if !deliver(SIGABRT) && !crate::convert::modern() {
        let text = b"\nThis application has requested the Runtime to terminate it in an unusual way.\nPlease contact the application's support team for more information.\n";
        streams::write_error(text);
    }
    crate::start::_exit(3)
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_abort_behavior(_flags: u32, _mask: u32) -> u32 {
    0
}

/// `EXCEPTION_POINTERS`.
#[repr(C)]
pub struct Pointers {
    record: *const ExceptionRecord,
    context: u64,
}

/// Converts an exception into its signal. It is the filter of the programs' startup code.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _XcptFilter(code: u32, pointers: *const Pointers) -> i32 {
    const CONTINUE_EXECUTION: i32 = -1;
    const CONTINUE_SEARCH: i32 = 0;
    let signal = match code {
        0xC000_0005 => SIGSEGV,
        0xC000_001D | 0xC000_0096 => SIGILL,
        0xC000_008D..=0xC000_0093 => SIGFPE,
        _ => return CONTINUE_SEARCH,
    };
    let old = PENDING.swap(pointers as u64, Ordering::Relaxed);
    let handled = deliver(signal);
    PENDING.store(old, Ordering::Relaxed);
    if handled {
        CONTINUE_EXECUTION
    } else {
        CONTINUE_SEARCH
    }
}

static PENDING: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn __pxcptinfoptrs() -> *mut u64 {
    PENDING.as_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _seh_filter_exe(code: u32, pointers: *const Pointers) -> i32 {
    unsafe { _XcptFilter(code, pointers) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _seh_filter_dll(code: u32, pointers: *const Pointers) -> i32 {
    unsafe { _XcptFilter(code, pointers) }
}

// --- Program errors ---

fn assertion(text: &[u8], file: &[u8], line: u32) -> ! {
    let line = alloc::format!("{line}");
    let message = [
        b"Assertion failed: ",
        text,
        b", file ",
        file,
        b", line ",
        line.as_bytes(),
        b"\n",
    ]
    .concat();
    streams::write_error(&message);
    abort()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _assert(text: *const u8, file: *const u8, line: u32) -> ! {
    unsafe { assertion(bytes(text), bytes(file), line) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wassert(text: *const u16, file: *const u16, line: u32) -> ! {
    unsafe { assertion(&narrow(wide(text)), &narrow(wide(file)), line) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _purecall() -> i32 {
    streams::write_error(b"\nruntime error R6025\n- pure virtual function call\n");
    abort()
}

static INVALID_HANDLER: Global<u64> = Global::new(0);
static PURE_HANDLER: Global<u64> = Global::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn _set_invalid_parameter_handler(handler: u64) -> u64 {
    // SAFETY: it is an integer.
    unsafe { core::mem::replace(&mut *INVALID_HANDLER.get(), handler) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_invalid_parameter_handler() -> u64 {
    // SAFETY: it is an integer.
    unsafe { *INVALID_HANDLER.get() }
}

#[unsafe(no_mangle)]
pub extern "C" fn _set_purecall_handler(handler: u64) -> u64 {
    // SAFETY: it is an integer.
    unsafe { core::mem::replace(&mut *PURE_HANDLER.get(), handler) }
}

const STATUS_INVALID_CRUNTIME_PARAMETER: u32 = 0xC000_0417;

#[unsafe(no_mangle)]
pub extern "C" fn _invalid_parameter(
    expression: u64,
    function: u64,
    file: u64,
    line: u32,
    reserved: u64,
) {
    let handler = _get_invalid_parameter_handler();
    if handler == 0 {
        // SAFETY: it has no requirements.
        unsafe { ExitProcess(STATUS_INVALID_CRUNTIME_PARAMETER) };
    }
    // SAFETY: it is the function the program gave.
    let handler: extern "C" fn(u64, u64, u64, u32, u64) = unsafe { core::mem::transmute(handler) };
    handler(expression, function, file, line, reserved);
}

#[unsafe(no_mangle)]
pub extern "C" fn _invalid_parameter_noinfo() {
    _invalid_parameter(0, 0, 0, 0, 0);
}

/// Ends the program without notifying anyone.
#[unsafe(no_mangle)]
pub extern "C" fn _invoke_watson(
    _expression: u64,
    _function: u64,
    _file: u64,
    _line: u32,
    _reserved: u64,
) -> ! {
    // SAFETY: it has no requirements.
    unsafe { ExitProcess(STATUS_INVALID_CRUNTIME_PARAMETER) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _invalid_parameter_noinfo_noreturn() -> ! {
    _invalid_parameter(0, 0, 0, 0, 0);
    abort()
}

// --- Otros programas ---

const P_WAIT: i32 = 0;
const P_OVERLAY: i32 = 2;
const P_DETACH: i32 = 4;

/// The arguments are joined with spaces, without quotes: that is how Windows does it.
fn join(arguments: &[Vec<u16>]) -> Vec<u16> {
    let mut line = arguments.join(&(b' ' as u16));
    line.push(0);
    line
}

/// Paths in which to look for a program: as is or in the folders of `PATH`, and with the usual
/// extensions if it has none.
fn candidates(name: &[u16], search: bool) -> Vec<Vec<u16>> {
    let is_separator = |&c: &u16| c == b'\\' as u16 || c == b'/' as u16 || c == b':' as u16;
    let start = name.iter().rposition(is_separator).map_or(0, |at| at + 1);
    let mut folders = alloc::vec![Vec::new()];
    if search && start == 0 {
        let path: Vec<u16> = "PATH".encode_utf16().collect();
        let path = crate::environment::variable(&path).unwrap_or_default();
        let places = path.split(|&c| c == b';' as u16).filter(|p| !p.is_empty());
        folders.extend(places.map(|place| [place, &[b'\\' as u16]].concat()));
    }
    let extensions: &[&str] = if name[start..].contains(&(b'.' as u16)) {
        &[""]
    } else {
        &[".com", ".exe", ".bat", ".cmd"]
    };
    let mut result = Vec::new();
    for folder in &folders {
        for extension in extensions {
            let mut file = [&folder[..], name].concat();
            file.extend(extension.encode_utf16());
            file.push(0);
            result.push(file);
        }
    }
    result
}

/// Creates a process with the current input and output, or with the ones given.
fn create(
    program: Option<&[u16]>,
    line: &mut [u16],
    environment: Option<&[u16]>,
    standard: Option<[u64; 3]>,
) -> Option<u64> {
    const USE_STANDARD: u32 = 0x100;
    const UNICODE_ENVIRONMENT: u32 = 0x400;
    streams::flush_all();
    let startup = StartupInfo {
        size: size_of::<StartupInfo>() as u32,
        flags: if standard.is_some() { USE_STANDARD } else { 0 },
        standard: standard.unwrap_or_default(),
        ..StartupInfo::default()
    };
    let mut information = ProcessInformation::default();
    // SAFETY: the texts end in a null and the pointers are valid in the call.
    unsafe {
        let done = CreateProcessW(
            program.map_or(ptr::null(), <[u16]>::as_ptr),
            line.as_mut_ptr(),
            0,
            0,
            1,
            UNICODE_ENVIRONMENT,
            environment.map_or(ptr::null(), <[u16]>::as_ptr),
            ptr::null(),
            &startup,
            &mut information,
        );
        if done == 0 {
            errno::from_last();
            return None;
        }
        CloseHandle(information.thread);
    }
    Some(information.process)
}

/// Waits for a process to end and returns its exit code.
fn wait(process: u64) -> i32 {
    let mut code = 0;
    // SAFETY: it is a process created here, and it is not used any more.
    unsafe {
        WaitForSingleObject(process, INFINITE);
        GetExitCodeProcess(process, &mut code);
        CloseHandle(process);
    }
    code as i32
}

fn spawn(
    mode: i32,
    name: &[u16],
    arguments: &[Vec<u16>],
    environment: Option<Vec<u16>>,
    search: bool,
) -> i64 {
    // SAFETY: the paths end in a null.
    let exists = |file: &Vec<u16>| unsafe { GetFileAttributesW(file.as_ptr()) } & 0x10 == 0;
    let Some(program) = candidates(name, search).into_iter().find(exists) else {
        errno::set(ENOENT);
        return -1;
    };
    let mut line = join(arguments);
    let Some(process) = create(Some(&program), &mut line, environment.as_deref(), None) else {
        return -1;
    };
    match mode {
        P_WAIT => wait(process) as i64,
        // Windows cannot replace one process with another: this one ends now.
        P_OVERLAY => crate::start::_exit(0),
        P_DETACH => {
            // SAFETY: it is a process created here.
            unsafe { CloseHandle(process) };
            0
        }
        _ => process as i64,
    }
}

/// List of pointers to text that ends in a null pointer.
unsafe fn list<T: Text>(mut at: *const *const T) -> Vec<Vec<u16>> {
    let mut result = Vec::new();
    unsafe {
        while !at.is_null() && !(*at).is_null() {
            result.push(T::to_wide(slice(*at)));
            at = at.add(1);
        }
    }
    result
}

unsafe fn environment_block<T: Text>(at: *const *const T) -> Option<Vec<u16>> {
    if at.is_null() {
        return None;
    }
    let mut block = Vec::new();
    for variable in unsafe { list(at) } {
        block.extend(variable);
        block.push(0);
    }
    block.resize(block.len() + 1 + block.is_empty() as usize, 0);
    Some(block)
}

/// The variants with the argument list in a table and in the call itself.
macro_rules! family {
    ($unit:ty, $run:ident $run_list:ident
     $spawnv:ident $spawnvp:ident $spawnve:ident $spawnvpe:ident
     $spawnl:ident $spawnlp:ident $spawnle:ident $spawnlpe:ident
     $execv:ident $execvp:ident $execve:ident $execvpe:ident
     $execl:ident $execlp:ident $execle:ident $execlpe:ident $system:ident $popen:ident) => {
        unsafe fn $run(
            mode: i32,
            name: *const $unit,
            arguments: *const *const $unit,
            environment: *const *const $unit,
            search: bool,
        ) -> i64 {
            unsafe {
                let name = <$unit>::to_wide(slice(name));
                let block = environment_block(environment);
                spawn(mode, &name, &list(arguments), block, search)
            }
        }

        /// The arguments of the call are consecutive in memory, as in a table.
        unsafe fn $run_list(
            mode: i32,
            name: *const $unit,
            first: *const $unit,
            rest: *const *const $unit,
            has_environment: bool,
            search: bool,
        ) -> i64 {
            unsafe {
                let mut arguments = Vec::new();
                let mut count = 0;
                if !first.is_null() {
                    arguments = list(rest);
                    count = arguments.len() + 1;
                    arguments.insert(0, <$unit>::to_wide(slice(first)));
                }
                let environment = if has_environment {
                    environment_block(*rest.add(count).cast::<*const *const $unit>())
                } else {
                    None
                };
                spawn(mode, &<$unit>::to_wide(slice(name)), &arguments, environment, search)
            }
        }

        family!(@table $unit, $run, $spawnv $execv, false);
        family!(@table $unit, $run, $spawnvp $execvp, true);
        family!(@table_with $unit, $run, $spawnve $execve, false);
        family!(@table_with $unit, $run, $spawnvpe $execvpe, true);
        family!(@list $unit, $run_list, $spawnl $execl, false, false);
        family!(@list $unit, $run_list, $spawnlp $execlp, false, true);
        family!(@list $unit, $run_list, $spawnle $execle, true, false);
        family!(@list $unit, $run_list, $spawnlpe $execlpe, true, true);

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $system(command: *const $unit) -> i32 {
            if command.is_null() {
                return 1;
            }
            let mut line = shell_line(&<$unit>::to_wide(unsafe { slice(command) }));
            create(None, &mut line, None, None).map_or(-1, wait)
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $popen(
            command: *const $unit,
            mode: *const $unit,
        ) -> *mut streams::File {
            unsafe {
                let mode = <$unit>::to_wide(slice(mode));
                popen(&<$unit>::to_wide(slice(command)), &mode)
            }
        }
    };
    (@table $unit:ty, $run:ident, $spawn:ident $exec:ident, $search:expr) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $spawn(
            mode: i32,
            name: *const $unit,
            arguments: *const *const $unit,
        ) -> i64 {
            unsafe { $run(mode, name, arguments, ptr::null(), $search) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $exec(name: *const $unit, arguments: *const *const $unit) -> i64 {
            unsafe { $run(P_OVERLAY, name, arguments, ptr::null(), $search) }
        }
    };
    (@table_with $unit:ty, $run:ident, $spawn:ident $exec:ident, $search:expr) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $spawn(
            mode: i32,
            name: *const $unit,
            arguments: *const *const $unit,
            environment: *const *const $unit,
        ) -> i64 {
            unsafe { $run(mode, name, arguments, environment, $search) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $exec(
            name: *const $unit,
            arguments: *const *const $unit,
            environment: *const *const $unit,
        ) -> i64 {
            unsafe { $run(P_OVERLAY, name, arguments, environment, $search) }
        }
    };
    (@list $unit:ty, $run:ident, $spawn:ident $exec:ident, $environment:expr, $search:expr) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $spawn(
            mode: i32,
            name: *const $unit,
            first: *const $unit,
            args: ...
        ) -> i64 {
            unsafe {
                let rest: *const *const $unit = core::mem::transmute(args);
                $run(mode, name, first, rest, $environment, $search)
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $exec(name: *const $unit, first: *const $unit, args: ...) -> i64 {
            unsafe {
                let rest: *const *const $unit = core::mem::transmute(args);
                $run(P_OVERLAY, name, first, rest, $environment, $search)
            }
        }
    };
}

family!(u8, run run_list
    _spawnv _spawnvp _spawnve _spawnvpe _spawnl _spawnlp _spawnle _spawnlpe
    _execv _execvp _execve _execvpe _execl _execlp _execle _execlpe system _popen);
family!(u16, run_wide run_list_wide
    _wspawnv _wspawnvp _wspawnve _wspawnvpe _wspawnl _wspawnlp _wspawnle _wspawnlpe
    _wexecv _wexecvp _wexecve _wexecvpe _wexecl _wexeclp _wexecle _wexeclpe _wsystem _wpopen);

/// `%COMSPEC% /c orden`.
fn shell_line(command: &[u16]) -> Vec<u16> {
    let name: Vec<u16> = "COMSPEC".encode_utf16().collect();
    let shell = crate::environment::variable(&name);
    let mut line = shell.unwrap_or_else(|| "cmd.exe".encode_utf16().collect());
    line.extend(" /c ".encode_utf16());
    line.extend_from_slice(command);
    line.push(0);
    line
}

fn popen(command: &[u16], mode: &[u16]) -> *mut streams::File {
    let reads = mode.first() == Some(&(b'r' as u16));
    let kind = if mode.contains(&(b'b' as u16)) {
        crate::files::O_BINARY
    } else {
        crate::files::O_TEXT
    };
    const NOT_INHERITED: i32 = 0x80;
    let mut files = [0; 2];
    // SAFETY: the table has room for the two numbers.
    if unsafe { crate::files::_pipe(files.as_mut_ptr(), 4096, kind | NOT_INHERITED) } < 0 {
        return ptr::null_mut();
    }
    let (ours, theirs) = if reads {
        (files[0], files[1])
    } else {
        (files[1], files[0])
    };
    // `_dup` gives a duplicate that the process does inherit.
    let inherited = crate::files::_dup(theirs);
    crate::files::_close(theirs);
    let mut standard = [0, 1, 2].map(crate::files::_get_osfhandle);
    standard[reads as usize] = crate::files::_get_osfhandle(inherited);
    let process = create(None, &mut shell_line(command), None, Some(standard));
    crate::files::_close(inherited);
    match process {
        Some(process) => streams::with_process(ours, reads, process),
        None => {
            crate::files::_close(ours);
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _pclose(file: *mut streams::File) -> i32 {
    unsafe { streams::close_process(file) }.map_or(-1, wait)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _cwait(status: *mut i32, process: i64, _action: i32) -> i64 {
    let code = wait(process as u64);
    if !status.is_null() {
        unsafe { *status = code };
    }
    process
}
