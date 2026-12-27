//! Lo que solo tiene el explorador de Windows. Los avisos de cambios y algunas cosas más
//! todavía no se saben hacer: fallan, y quien las pide sigue sin ellas.

use crate::class::{give, keep};
use crate::lazy::lazy;
use crate::object::{Table, UNKNOWN, add_reference, guid};
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, S_FALSE, S_OK};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::AcqRel};

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;

lazy! { c"user32.dll":
    fn PostThreadMessageW(thread: u32, message: u32, wide: u64, long: u64) -> i32;
    fn PrivateExtractIconsW(name: *const u16, index: i32, width: i32, height: i32, icons: *mut u64, ids: *mut u32, count: u32, flags: u32) -> u32;
}

/// Funciones que fallan. Delante del destino, que dejan a cero, reciben lo que se diga.
macro_rules! not_done {
    ($($name:ident($($argument:ident),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($argument: u64,)* target: *mut u64) -> i32 {
            $(let _ = $argument;)*
            if !target.is_null() {
                // SAFETY: lo garantiza quien llama.
                unsafe { *target = 0 };
            }
            E_NOTIMPL
        }
    )* };
}

not_done! {
    SHBindToObject(folder, list, context, id);
    SHGetPropertyStoreFromParsingName(name, context, flags, id);
    SHGetImageList(which, id);
    SHCreateDataObject(folder, count, lists, inner, id);
    SHCreateShellItemArrayFromDataObject(data, id);
}

#[unsafe(no_mangle)]
pub extern "system" fn SHGetDataFromIDListW(
    _folder: u64,
    _list: *const u8,
    _format: i32,
    _target: u64,
    _size: i32,
) -> i32 {
    E_NOTIMPL
}

/// Abrir el explorador en una carpeta. Lo que hay es el que tenga abierto el usuario.
#[unsafe(no_mangle)]
pub extern "system" fn SHOpenFolderAndSelectItems(
    _folder: *const u8,
    _count: u32,
    _items: u64,
    _flags: u32,
) -> i32 {
    E_NOTIMPL
}

lazy! { c"comdlg32.dll":
    fn ChooseProgram(owner: u64, file: *const u16, how: u32) -> i32;
}

/// Pregunta con qué programa se abre un archivo y espera a que se elija. Lo que se pide son
/// los números de `IOpenWithLauncher`, y 0x100 para no ofrecer usarlo siempre.
pub unsafe fn choose_program(owner: u64, file: *const u16, how: u32) -> i32 {
    unsafe { ChooseProgram(owner, file, how) }
}

/// `OPENASINFO`.
#[repr(C)]
pub struct OpenAs {
    file: *const u16,
    class: *const u16,
    flags: u32,
}

/// El cuadro de elegir con qué programa se abre algo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHOpenWithDialog(owner: u64, what: *const OpenAs) -> i32 {
    const OFFER_ALWAYS: u32 = 1;
    const OPEN: u32 = 4;
    const ONLY_DEFAULT: u32 = 4;
    const ONCE: u32 = 0x100;
    let Some(what) = (unsafe { what.as_ref() }).filter(|what| !what.file.is_null()) else {
        return E_INVALIDARG;
    };
    let how = match (what.flags & OPEN != 0, what.flags & OFFER_ALWAYS != 0) {
        (false, _) => ONLY_DEFAULT,
        (true, false) => ONCE,
        (true, true) => 0,
    };
    unsafe { choose_program(owner, what.file, how) }
}

/// `IOpenWithLauncher`, sin documentar: lo mismo que `SHOpenWithDialog`, pero ofreciendo
/// siempre usar el programa a partir de ahora. Lo piden los exploradores.
static LAUNCHER_TABLE: Table<4> = Table([
    launcher_ask as *const (),
    keep as *const (),
    keep as *const (),
    choose_program_for as *const (),
]);

static LAUNCHER: &Table<4> = &LAUNCHER_TABLE;

pub unsafe extern "system" fn launcher_query(_: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { launcher_ask(&raw const LAUNCHER as u64, id, target) }
}

unsafe extern "system" fn launcher_ask(this: u64, id: *const u8, target: *mut u64) -> i32 {
    const OPEN_WITH: u128 = 0x6A283FE2_ECFA_4599_91C4_E80957137B26;
    unsafe {
        let is_own = matches!(guid(id), UNKNOWN | OPEN_WITH);
        give(is_own.then_some(this), target)
    }
}

unsafe extern "system" fn choose_program_for(
    _: u64,
    owner: u64,
    file: *const u16,
    how: i32,
) -> i32 {
    if file.is_null() {
        return E_INVALIDARG;
    }
    unsafe { choose_program(owner, file, how as u32) }
}

/// El cuadro de dar formato a un disco.
#[unsafe(no_mangle)]
pub extern "system" fn SHFormatDrive(_owner: u64, _drive: u32, _kind: u32, _how: u32) -> u32 {
    const FAILED: u32 = u32::MAX;
    FAILED
}

comun::numbered! {
    SHRestricted: SHRestricted = 100;
    SHChangeNotifyRegister: SHChangeNotifyRegister = 2;
    SHChangeNotifyDeregister: SHChangeNotifyDeregister = 4;
    SHDefExtractIconW: SHDefExtractIconW = 6;
    SHCreateStdEnumFmtEtc: SHCreateStdEnumFmtEtc = 74;
}

/// Ninguna restricción puesta por un administrador.
extern "system" fn SHRestricted(_which: u32) -> u32 {
    0
}

// --- Avisos de cambios ---

/// Cero: no se ha podido apuntar la ventana.
extern "system" fn SHChangeNotifyRegister(
    _window: u64,
    _sources: i32,
    _events: i32,
    _message: u32,
    _count: i32,
    _entries: u64,
) -> u32 {
    0
}

extern "system" fn SHChangeNotifyDeregister(_id: u32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SHChangeNotification_Lock(
    _change: u64,
    _process: u32,
    _lists: u64,
    _event: u64,
) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SHChangeNotification_Unlock(_lock: u64) -> i32 {
    0
}

// --- Papelera: no hay, así que siempre está vacía ---

/// `SHQUERYRBINFO`.
#[repr(C)]
pub struct BinInfo {
    size: u32,
    bytes: i64,
    items: i64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHQueryRecycleBinW(_root: *const u16, info: *mut BinInfo) -> i32 {
    if info.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { ((*info).bytes, (*info).items) = (0, 0) };
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn SHUpdateRecycleBinIcon() {}

// --- Iconos ---

/// Un icono de un archivo en dos tamaños, que van juntos en `sizes`.
unsafe extern "system" fn SHDefExtractIconW(
    path: *const u16,
    index: i32,
    _flags: u32,
    large: *mut u64,
    small: *mut u64,
    sizes: u32,
) -> i32 {
    if path.is_null() {
        return E_INVALIDARG;
    }
    let mut status = S_FALSE;
    for (target, side) in [(large, sizes & 0xFFFF), (small, sizes >> 16)] {
        if target.is_null() {
            continue;
        }
        let side = if side == 0 { 32 } else { side as i32 };
        // SAFETY: lo garantiza quien llama.
        unsafe {
            *target = 0;
            let count =
                PrivateExtractIconsW(path, index, side, side, target, ptr::null_mut(), 1, 0);
            match count {
                u32::MAX => return E_FAIL,
                0 => {}
                _ => status = S_OK,
            }
        }
    }
    status
}

// --- Arrastrar ---

#[link(name = "combase")]
unsafe extern "system" {
    fn CreateFormatEnumerator(
        count: u32,
        formats: *const crate::data::Format,
        target: *mut u64,
    ) -> i32;
    fn DoDragDrop(data: u64, source: u64, allowed: u32, effect: *mut u32) -> i32;
}

unsafe extern "system" fn SHCreateStdEnumFmtEtc(
    count: u32,
    formats: *const crate::data::Format,
    target: *mut u64,
) -> i32 {
    unsafe { CreateFormatEnumerator(count, formats, target) }
}

/// El programa tiene que decir quién arrastra: no hay uno para quien no lo da.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDoDragDrop(
    _window: u64,
    data: u64,
    source: u64,
    allowed: u32,
    effect: *mut u32,
) -> i32 {
    unsafe { DoDragDrop(data, source, allowed, effect) }
}

// --- La cuenta de un hilo ---

/// Un objeto cuya cuenta de referencias es un número del programa: así sabe cuándo ya no
/// queda nadie usando el hilo y puede acabarlo.
#[repr(C)]
struct ThreadCount {
    table: *const [*const (); 3],
    count: *const AtomicU32,
    thread: u32,
}

struct CountTable([*const (); 3]);

// SAFETY: son direcciones de funciones, que no cambian.
unsafe impl Sync for CountTable {}

static COUNT_TABLE: CountTable = CountTable([
    count_query as *const (),
    count_add as *const (),
    count_release as *const (),
]);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

unsafe extern "system" fn count_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        if guid(id) != UNKNOWN {
            return E_NOINTERFACE;
        }
        count_add(this);
        *target = this;
    }
    S_OK
}

unsafe extern "system" fn count_add(this: u64) -> u32 {
    // SAFETY: es uno de estos, y el número vive mientras alguien lo tenga.
    unsafe { (*(*(this as *const ThreadCount)).count).fetch_add(1, AcqRel) + 1 }
}

unsafe extern "system" fn count_release(this: u64) -> u32 {
    const NOTHING: u32 = 0;
    // SAFETY: igual que arriba; al llegar a cero ya no lo tiene nadie más.
    unsafe {
        let ThreadCount { count, thread, .. } = *(this as *const ThreadCount);
        let left = (*count).fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            drop(Box::from_raw(this as *mut ThreadCount));
            // Despierta al hilo, por si está esperando mensajes, para que lo mire.
            PostThreadMessageW(thread, NOTHING, 0, 0);
        }
        left
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHCreateThreadRef(count: *mut u32, target: *mut u64) -> i32 {
    if count.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *count = 1;
        *target = Box::into_raw(Box::new(ThreadCount {
            table: &COUNT_TABLE.0,
            count: count.cast(),
            thread: GetCurrentThreadId(),
        })) as u64;
    }
    S_OK
}

/// El que ha puesto cada hilo. La referencia es del programa, no de aquí.
static THREADS: Lock<Vec<(u32, u64)>> = Lock::new(Vec::new());

#[unsafe(no_mangle)]
pub extern "system" fn SHSetThreadRef(object: u64) -> i32 {
    // SAFETY: no tiene requisitos.
    let this = unsafe { GetCurrentThreadId() };
    let mut threads = THREADS.lock();
    threads.retain(|&(thread, _)| thread != this);
    if object != 0 {
        threads.push((this, object));
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetThreadRef(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama, y el objeto vive mientras esté puesto.
    unsafe {
        *target = 0;
        let this = GetCurrentThreadId();
        let threads = THREADS.lock();
        let Some(&(_, object)) = threads.iter().find(|&&(thread, _)| thread == this) else {
            return E_NOINTERFACE;
        };
        add_reference(object);
        *target = object;
    }
    S_OK
}
