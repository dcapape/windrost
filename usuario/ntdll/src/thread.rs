//! Hilos: su memoria local (TLS y FLS), su principio y su final.

use crate::loader::{self, THREAD_ATTACH, THREAD_DETACH};
use crate::sync::Lock;
use crate::syscalls::{NtTerminateProcess, NtTerminateThread};
use crate::{sync, teb};
use alloc::vec::Vec;
use comun::nt::{CURRENT_PROCESS, CURRENT_THREAD, Status, Teb};
use core::ptr;

/// Módulos con TLS que caben en la tabla de cada hilo.
const MAX_MODULES: usize = 128;
const TLS_SLOTS: usize = 64;
const TLS_EXTRA: usize = 1024;
const FLS_SLOTS: usize = 128;
const NO_INDEX: u32 = u32::MAX;

/// Lo que hay que copiar en cada hilo para un módulo con TLS.
struct Template {
    start: *const u8,
    initialized: usize,
    zeroed: usize,
    align: usize,
}

type FlsCallback = unsafe extern "system" fn(u64);

struct State {
    /// Bloques de entorno de los hilos vivos.
    threads: Vec<*mut Teb>,
    templates: Vec<Template>,
    tls_used: [bool; TLS_SLOTS + TLS_EXTRA],
    fls: [Option<Option<FlsCallback>>; FLS_SLOTS],
    /// Tablas de FLS que existen: las de los hilos y las de las fibras paradas.
    fls_tables: Vec<*mut u64>,
}

static STATE: Lock<State> = Lock::new(State {
    threads: Vec::new(),
    templates: Vec::new(),
    tls_used: [false; TLS_SLOTS + TLS_EXTRA],
    fls: [None; FLS_SLOTS],
    fls_tables: Vec::new(),
});

/// Bloque de un módulo para un hilo. Delante lleva la dirección que hay que liberar.
unsafe fn new_block(template: &Template) -> *mut u8 {
    let size = template.initialized + template.zeroed;
    let memory = crate::heap::allocate(size + template.align + 8);
    assert!(!memory.is_null(), "sin memoria para el TLS");
    unsafe {
        let block =
            memory.add((memory as usize + 8).next_multiple_of(template.align) - memory as usize);
        block.sub(8).cast::<*mut u8>().write_unaligned(memory);
        block.copy_from_nonoverlapping(template.start, template.initialized);
        block
            .add(template.initialized)
            .write_bytes(0, template.zeroed);
        block
    }
}

/// Da un índice a un módulo con TLS y prepara su bloque en todos los hilos.
pub unsafe fn add_template(
    start: *const u8,
    initialized: usize,
    zeroed: usize,
    align: usize,
) -> u32 {
    let mut state = STATE.lock();
    let index = state.templates.len();
    assert!(index < MAX_MODULES, "demasiados módulos con TLS");
    let template = Template {
        start,
        initialized,
        zeroed,
        align: align.max(16),
    };
    for &thread in &state.threads {
        unsafe { *((*thread).tls_pointer as *mut *mut u8).add(index) = new_block(&template) };
    }
    state.templates.push(template);
    index as u32
}

/// Prepara la memoria local del hilo actual.
pub fn attach() {
    let mut state = STATE.lock();
    let mut table: Vec<*mut u8> = alloc::vec![ptr::null_mut(); MAX_MODULES];
    for (entry, template) in table.iter_mut().zip(&state.templates) {
        *entry = unsafe { new_block(template) };
    }
    // SAFETY: es el bloque de entorno de este hilo.
    unsafe { (*teb()).tls_pointer = table.leak().as_mut_ptr() as u64 };
    state.threads.push(teb());
}

/// Libera la memoria local del hilo actual.
fn detach() {
    // SAFETY: la tabla es de este hilo, que ya no la usa.
    unsafe {
        free_fls(
            field(teb(), Teb::FLS_SLOTS)
                .cast::<*mut u64>()
                .replace(ptr::null_mut()),
        )
    };
    let mut state = STATE.lock();
    let current = teb();
    state.threads.retain(|&thread| thread != current);
    // SAFETY: todo salió de `attach` y de `TlsSetValue`, y nadie más lo usa.
    unsafe {
        let table = (*current).tls_pointer as *mut *mut u8;
        for index in 0..state.templates.len() {
            let block = *table.add(index);
            crate::heap::free(block.sub(8).cast::<*mut u8>().read_unaligned());
        }
        (*current).tls_pointer = 0;
        drop(Vec::from_raw_parts(table, MAX_MODULES, MAX_MODULES));
        let table = field(current, Teb::TLS_EXPANSION).cast::<*mut u64>();
        if !(*table).is_null() {
            drop(Vec::from_raw_parts(*table, TLS_EXTRA, TLS_EXTRA));
            *table = ptr::null_mut();
        }
    }
}

fn field(teb: *mut Teb, offset: usize) -> *mut u64 {
    teb.cast::<u8>().wrapping_add(offset).cast()
}

/// Tabla adicional de TLS, que se crea la primera vez que se usa.
unsafe fn tls_table(teb: *mut Teb, create: bool) -> *mut u64 {
    let pointer = field(teb, Teb::TLS_EXPANSION).cast::<*mut u64>();
    unsafe {
        if (*pointer).is_null() && create {
            *pointer = alloc::vec![0u64; TLS_EXTRA].leak().as_mut_ptr();
        }
        *pointer
    }
}

/// Ranura de TLS de un hilo, si existe.
unsafe fn tls_slot(teb: *mut Teb, index: usize, create: bool) -> Option<*mut u64> {
    if index < TLS_SLOTS {
        return Some(field(teb, Teb::TLS_SLOTS).wrapping_add(index));
    }
    let extra = index - TLS_SLOTS;
    if extra >= TLS_EXTRA {
        return None;
    }
    let table = unsafe { tls_table(teb, create) };
    (!table.is_null()).then(|| table.wrapping_add(extra))
}

/// Devuelve `u32::MAX` si no quedan ranuras.
#[unsafe(no_mangle)]
pub extern "system" fn RtlTlsAlloc() -> u32 {
    let mut state = STATE.lock();
    let Some(index) = state.tls_used.iter().position(|used| !used) else {
        return NO_INDEX;
    };
    state.tls_used[index] = true;
    index as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlTlsFree(index: u32) -> u8 {
    let mut state = STATE.lock();
    let Some(true) = state.tls_used.get(index as usize) else {
        return 0;
    };
    state.tls_used[index as usize] = false;
    for &thread in &state.threads {
        // La próxima vez que se use la ranura debe valer cero en todos los hilos.
        // SAFETY: los hilos de la lista siguen vivos.
        unsafe {
            if let Some(slot) = tls_slot(thread, index as usize, false) {
                *slot = 0;
            }
        }
    }
    1
}

/// `None` si el índice no puede existir.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTlsSetValue(index: u32, value: u64) -> u8 {
    match unsafe { tls_slot(teb(), index as usize, true) } {
        Some(slot) => {
            unsafe { *slot = value };
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlTlsGetValue(index: u32, value: *mut u64) -> u8 {
    let slot = unsafe { tls_slot(teb(), index as usize, false) };
    unsafe { *value = slot.map_or(0, |slot| *slot) };
    ((index as usize) < TLS_SLOTS + TLS_EXTRA) as u8
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlFlsAlloc(callback: Option<FlsCallback>, index: *mut u32) -> Status {
    let mut state = STATE.lock();
    // La ranura cero no se usa: hay programas que la toman por un error.
    let Some(free) = (1..FLS_SLOTS).find(|&i| state.fls[i].is_none()) else {
        return Status::NO_MEMORY;
    };
    state.fls[free] = Some(callback);
    // SAFETY: lo garantiza quien llama.
    unsafe { *index = free as u32 };
    Status::SUCCESS
}

/// Ranura de FLS de la fibra actual o, si el hilo no las usa, del hilo.
unsafe fn fls_slot(index: usize, create: bool) -> Option<*mut u64> {
    if index >= FLS_SLOTS {
        return None;
    }
    let pointer = field(teb(), Teb::FLS_SLOTS).cast::<*mut u64>();
    unsafe {
        if (*pointer).is_null() && create {
            *pointer = alloc::vec![0u64; FLS_SLOTS].leak().as_mut_ptr();
            STATE.lock().fls_tables.push(*pointer);
        }
        (!(*pointer).is_null()).then(|| (*pointer).wrapping_add(index))
    }
}

/// Libera una tabla de FLS, o nada si es nula.
unsafe fn free_fls(table: *mut u64) {
    if table.is_null() {
        return;
    }
    STATE.lock().fls_tables.retain(|&other| other != table);
    // SAFETY: salió de `fls_slot` y quien llama ya no la usa.
    drop(unsafe { Vec::from_raw_parts(table, FLS_SLOTS, FLS_SLOTS) });
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFlsFree(index: u32) -> Status {
    let (callback, values) = {
        let mut state = STATE.lock();
        let Some(slot) = state.fls.get_mut(index as usize) else {
            return Status::INVALID_PARAMETER;
        };
        let Some(callback) = slot.take() else {
            return Status::INVALID_PARAMETER;
        };
        let mut values = Vec::new();
        for &table in &state.fls_tables {
            // SAFETY: las tablas de la lista siguen vivas.
            values.push(unsafe { core::mem::take(&mut *table.add(index as usize)) });
        }
        (callback, values)
    };
    if let Some(callback) = callback {
        for value in values.into_iter().filter(|&value| value != 0) {
            unsafe { callback(value) };
        }
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFlsSetValue(index: u32, value: u64) -> Status {
    match unsafe { fls_slot(index as usize, true) } {
        Some(slot) if index != 0 => {
            unsafe { *slot = value };
            Status::SUCCESS
        }
        _ => Status::INVALID_PARAMETER,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFlsGetValue(index: u32, value: *mut u64) -> Status {
    let slot = unsafe { fls_slot(index as usize, false) };
    unsafe { *value = slot.map_or(0, |slot| *slot) };
    if index == 0 || index as usize >= FLS_SLOTS {
        return Status::INVALID_PARAMETER;
    }
    Status::SUCCESS
}

/// Avisa a quien guardó algo en una tabla de FLS, y la vacía.
unsafe fn run_fls_callbacks(table: *mut u64) {
    if table.is_null() {
        return;
    }
    for index in 1..FLS_SLOTS {
        let callback = STATE.lock().fls[index].flatten();
        // SAFETY: la tabla la garantiza quien llama.
        unsafe {
            let value = core::mem::take(&mut *table.add(index));
            if value != 0
                && let Some(callback) = callback
            {
                callback(value);
            }
        }
    }
}

/// La tabla de FLS en uso, que puede no existir.
fn current_fls() -> *mut u64 {
    // SAFETY: es el bloque de entorno de este hilo.
    unsafe { *field(teb(), Teb::FLS_SLOTS).cast::<*mut u64>() }
}

/// Para quien borra una fibra: con 1 avisa a los dueños de lo que guarda su tabla, y con
/// 2 la libera.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlProcessFlsData(table: *mut u64, flags: u32) {
    unsafe {
        if flags & 1 != 0 {
            run_fls_callbacks(table);
        }
        if flags & 2 != 0 {
            free_fls(table);
        }
    }
}

/// Aquí empieza cualquier hilo que no sea el primero.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUserThreadStart(
    start: extern "system" fn(u64) -> u32,
    argument: u64,
) -> ! {
    attach();
    loader::notify(THREAD_ATTACH);
    let status = start(argument);
    unsafe { RtlExitUserThread(status) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlExitUserThread(status: u32) -> ! {
    if STATE.lock().threads.len() == 1 {
        unsafe { RtlExitUserProcess(status) };
    }
    unsafe { run_fls_callbacks(current_fls()) };
    loader::notify(THREAD_DETACH);
    detach();
    unsafe { NtTerminateThread(CURRENT_THREAD, status) };
    unreachable!()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlExitUserProcess(status: u32) -> ! {
    // Primero acaban los demás hilos: las DLL se despiden sin nadie más.
    unsafe { NtTerminateProcess(0, status) };
    sync::shut_down();
    // Su memoria ya no está, y al despedirse muchas DLL sueltan sus ranuras de TLS.
    let current = teb();
    STATE.lock().threads.retain(|&thread| thread == current);
    unsafe { run_fls_callbacks(current_fls()) };
    loader::shut_down();
    unsafe { NtTerminateProcess(CURRENT_PROCESS, status) };
    unreachable!()
}
