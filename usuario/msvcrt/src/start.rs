//! Principio y fin de un programa en C.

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

/// Lo pone a cierto el arranque de los programas de `ucrtbase`.
static MODERN: AtomicBool = AtomicBool::new(false);

pub fn is_modern() -> bool {
    MODERN.load(Ordering::Relaxed)
}

/// Variables que comparte la biblioteca con el programa, y las funciones que dan su
/// dirección.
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
        // SAFETY: el búfer que da `read_text` tiene el tamaño que dice.
        unsafe { GetModuleFileNameW(0, buffer, size) }
    });
    // SAFETY: aún no hay más hilos.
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
    // SAFETY: es un entero.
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

/// Un argumento, y si tiene comodines que no iban entre comillas.
type Argument = (Vec<u16>, bool);

/// Separa la línea de órdenes con las reglas de la documentación de Microsoft.
fn split_line(line: &[u16]) -> Vec<Argument> {
    let is_space = |c: u16| c == b' ' as u16 || c == b'\t' as u16;
    let mut result = Vec::new();
    // El nombre del programa solo entiende de comillas.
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
                // Dos comillas seguidas dentro de otras son una de verdad.
                text.push(QUOTE);
                at += 1;
            } else {
                quoted = !quoted;
            }
        }
        result.push((text, pattern));
    }
}

/// Cambia un argumento con comodines por los archivos que haya, en orden.
fn expand((text, pattern): Argument, result: &mut Vec<Vec<u16>>) {
    if !pattern {
        result.push(text);
        return;
    }
    let is_separator = |&c: &u16| c == BACKSLASH || c == b'/' as u16 || c == b':' as u16;
    let folder = text.iter().rposition(is_separator).map_or(0, |at| at + 1);
    let mut found = Vec::new();
    let search_text = [&text[..], &[0]].concat();
    // SAFETY: la ruta acaba en nulo y `data` es una estructura de enteros.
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
    // SAFETY: la línea de órdenes acaba en nulo, y las variables las fija el arranque
    // del programa, cuando aún solo hay un hilo.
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

/// La línea de órdenes sin el nombre del programa.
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
    // SAFETY: es la línea de órdenes, que acaba en nulo.
    unsafe { arguments_of(*_acmdln.get()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_wide_winmain_command_line() -> *const u16 {
    // SAFETY: igual que arriba.
    unsafe { arguments_of(*_wcmdln.get()) }
}

/// Tipo de programa: decide si los errores van a la consola o a una ventana.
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

/// Llama a las funciones apuntadas, empezando por la última. Alguna puede apuntar
/// otras.
fn run(list: &Lock<Vec<Function>>) {
    loop {
        let next = list.lock().pop();
        let Some(function) = next else {
            return;
        };
        // SAFETY: la apuntó el programa para esto.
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

/// Tabla de funciones de salida de cada DLL o programa: principio, final y límite.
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

/// La versión antigua de lo mismo.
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
    // SAFETY: no tiene requisitos.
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

/// El proceso termina sin haber pasado por `exit`. Los demás hilos ya no existen y
/// pueden haberse quedado con algún cerrojo, pero `ntdll` lo tiene en cuenta.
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
