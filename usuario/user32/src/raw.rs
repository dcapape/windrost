//! La entrada directa: lo que hacen el ratón y el teclado, sin puntero ni letras. Se saca de
//! los mensajes corrientes que recoge el programa, y le llega como `WM_INPUT`.

use crate::message::post;
use crate::native::*;
use crate::text::{give, give_narrow};
use crate::{Bool, FALSE, TRUE};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const INPUT: u32 = 0xFF;
const MOUSE: u32 = 0;
const KEYBOARD: u32 = 1;
/// Los identificadores de los dos aparatos.
const MOUSE_DEVICE: u64 = 0x1_0041;
const KEYBOARD_DEVICE: u64 = 0x1_0043;

/// `RAWINPUTDEVICE`: qué clase de aparato se quiere, y a qué ventana avisar.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Wanted {
    page: u16,
    usage: u16,
    flags: u32,
    window: u64,
}

const DESKTOP_PAGE: u16 = 1;
const MOUSE_USAGE: u16 = 2;
const KEYBOARD_USAGE: u16 = 6;
const REMOVE: u32 = 1;
const PAGE_ONLY: u32 = 0x20;
/// Sin los mensajes de siempre.
const NO_LEGACY: u32 = 0x30;

struct Entry {
    id: u64,
    thread: u32,
    read: bool,
    data: Vec<u8>,
}

struct State {
    wanted: Vec<Wanted>,
    entries: VecDeque<Entry>,
    next: u64,
    last: Option<(i32, i32)>,
}

static STATE: Lock<State> = Lock::new(State {
    wanted: Vec::new(),
    entries: VecDeque::new(),
    next: 1,
    last: None,
});
/// Para no mirar nada en los programas que no la usan.
static USED: AtomicBool = AtomicBool::new(false);

const HEADER: usize = 24;

fn header(kind: u32, size: usize, device: u64) -> Vec<u8> {
    let mut data = Vec::with_capacity(size);
    data.extend(kind.to_le_bytes());
    data.extend((size as u32).to_le_bytes());
    data.extend(device.to_le_bytes());
    data.extend(0u64.to_le_bytes());
    data
}

/// Guarda lo que ha pasado y avisa. Devuelve si no se quieren los mensajes de siempre.
fn note(usage: u16, window: u64, make: impl FnOnce(&mut State) -> Vec<u8>) -> bool {
    /// Los que se guardan para quien tarda en leerlos.
    const MOST: usize = 1024;
    let (target, id, no_legacy) = {
        let mut state = STATE.lock();
        let fits = |wanted: &&Wanted| {
            wanted.page == DESKTOP_PAGE
                && (wanted.usage == usage || wanted.flags & NO_LEGACY == PAGE_ONLY)
        };
        let Some(wanted) = state.wanted.iter().find(fits).copied() else {
            return false;
        };
        let data = make(&mut state);
        let id = state.next;
        state.next += 2;
        if state.entries.len() == MOST {
            state.entries.pop_front();
        }
        state.entries.push_back(Entry {
            id,
            thread: thread_id(),
            read: false,
            data,
        });
        let target = if wanted.window == 0 {
            window
        } else {
            wanted.window
        };
        (target, id, wanted.flags & NO_LEGACY == NO_LEGACY)
    };
    const IN_FRONT: u64 = 0;
    post(target, INPUT, IN_FRONT, id);
    no_legacy
}

/// El programa recoge algo del ratón, todavía en coordenadas de la pantalla. Devuelve si no
/// quiere el mensaje.
pub fn mouse(message: &Message) -> bool {
    if !USED.load(Relaxed) {
        return false;
    }
    let (x, y) = (low(message.lparam), high(message.lparam));
    // Los botones, contando desde el izquierdo, y dos opciones por cada uno.
    let (buttons, data) = match message.message {
        wm::LEFT_DOWN => (0x1, 0),
        wm::LEFT_UP => (0x2, 0),
        wm::RIGHT_DOWN => (0x4, 0),
        wm::RIGHT_UP => (0x8, 0),
        wm::MIDDLE_DOWN => (0x10, 0),
        0x208 => (0x20, 0),
        wm::WHEEL => (0x400, message.wparam >> 16 & 0xFFFF),
        0x20E => (0x800, message.wparam >> 16 & 0xFFFF),
        // Los de los lados: el número va en lo de arriba.
        0x20B => ([0x40, 0x100][(message.wparam >> 17 & 1) as usize], 0),
        0x20C => ([0x80, 0x200][(message.wparam >> 17 & 1) as usize], 0),
        _ => (0, 0),
    };
    let is_wheel = buttons & 0xC00 != 0;
    note(MOUSE_USAGE, message.window, |state| {
        const SIZE: usize = HEADER + 24;
        let (old_x, old_y) = match is_wheel {
            true => (x, y),
            false => state.last.replace((x, y)).unwrap_or((x, y)),
        };
        let mut raw = header(MOUSE, SIZE, MOUSE_DEVICE);
        for word in [0, buttons | (data as u32) << 16, 0] {
            raw.extend(word.to_le_bytes());
        }
        raw.extend((x - old_x).to_le_bytes());
        raw.extend((y - old_y).to_le_bytes());
        raw.extend([0; 4]);
        raw
    })
}

/// El programa ha puesto el puntero en otro sitio: no lo ha movido el ratón.
pub fn placed(x: i32, y: i32) {
    if USED.load(Relaxed) {
        STATE.lock().last = Some((x, y));
    }
}

/// El programa recoge una tecla. Devuelve si no quiere el mensaje.
pub fn key(message: &Message) -> bool {
    let is_key = matches!(
        message.message,
        wm::KEY_DOWN | wm::KEY_UP | wm::SYSTEM_KEY_DOWN | wm::SYSTEM_KEY_UP
    );
    if !is_key || !USED.load(Relaxed) {
        return false;
    }
    const EXTENDED: u64 = 1 << 24;
    let is_up = matches!(message.message, wm::KEY_UP | wm::SYSTEM_KEY_UP);
    let is_extended = message.lparam & EXTENDED != 0;
    note(KEYBOARD_USAGE, message.window, |_| {
        const SIZE: usize = HEADER + 16;
        let mut raw = header(KEYBOARD, SIZE, KEYBOARD_DEVICE);
        let scan = (message.lparam >> 16 & 0xFF) as u16;
        let flags = is_up as u16 | (is_extended as u16) << 1;
        for half in [scan, flags, 0, message.wparam as u16] {
            raw.extend(half.to_le_bytes());
        }
        raw.extend(message.message.to_le_bytes());
        raw.extend([0; 4]);
        raw
    })
}

/// De otras clases de aparato se puede pedir, pero no hay ninguno que avise.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterRawInputDevices(
    wanted: *const Wanted,
    count: u32,
    size: u32,
) -> Bool {
    if wanted.is_null() || count == 0 || size as usize != size_of::<Wanted>() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    let mut state = STATE.lock();
    for index in 0..count as usize {
        // SAFETY: quien llama garantiza que hay `count`.
        let new = unsafe { wanted.add(index).read_unaligned() };
        if new.flags & REMOVE != 0 && new.window != 0 {
            set_error(error::INVALID_PARAMETER);
            return FALSE;
        }
        let same = |old: &Wanted| (old.page, old.usage) == (new.page, new.usage);
        state.wanted.retain(|old| !same(old));
        if new.flags & REMOVE == 0 {
            state.wanted.push(new);
        }
    }
    USED.store(!state.wanted.is_empty(), Relaxed);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRegisteredRawInputDevices(
    target: *mut Wanted,
    count: *mut u32,
    size: u32,
) -> u32 {
    if count.is_null() || size as usize != size_of::<Wanted>() {
        set_error(error::INVALID_PARAMETER);
        return u32::MAX;
    }
    let state = STATE.lock();
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let room = count.replace(state.wanted.len() as u32) as usize;
        if target.is_null() {
            return 0;
        }
        if room < state.wanted.len() {
            set_error(error::INSUFFICIENT_BUFFER);
            return u32::MAX;
        }
        for (index, wanted) in state.wanted.iter().enumerate() {
            target.add(index).write_unaligned(*wanted);
        }
    }
    state.wanted.len() as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRawInputData(
    id: u64,
    command: u32,
    target: *mut u8,
    size: *mut u32,
    header_size: u32,
) -> u32 {
    const WHOLE: u32 = 0x1000_0003;
    const ONLY_HEADER: u32 = 0x1000_0005;
    if size.is_null() || header_size as usize != HEADER {
        set_error(error::INVALID_PARAMETER);
        return u32::MAX;
    }
    let mut state = STATE.lock();
    let Some(entry) = state.entries.iter_mut().find(|entry| entry.id == id) else {
        set_error(error::INVALID_HANDLE);
        return u32::MAX;
    };
    let data = match command {
        WHOLE => &entry.data[..],
        ONLY_HEADER => &entry.data[..HEADER],
        _ => {
            set_error(error::INVALID_PARAMETER);
            return u32::MAX;
        }
    };
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if target.is_null() {
            *size = data.len() as u32;
            return 0;
        }
        if (*size as usize) < data.len() {
            set_error(error::INSUFFICIENT_BUFFER);
            return u32::MAX;
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    let count = data.len() as u32;
    entry.read = true;
    count
}

/// Todo lo que este hilo tenga sin leer, seguido. Devuelve cuántos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRawInputBuffer(
    target: *mut u8,
    size: *mut u32,
    header_size: u32,
) -> u32 {
    if size.is_null() || header_size as usize != HEADER {
        set_error(error::INVALID_PARAMETER);
        return u32::MAX;
    }
    let mut state = STATE.lock();
    let thread = thread_id();
    let mut waiting = state
        .entries
        .iter_mut()
        .filter(|entry| entry.thread == thread && !entry.read)
        .peekable();
    // SAFETY: lo garantiza quien llama.
    unsafe {
        if target.is_null() {
            *size = waiting.peek().map_or(0, |entry| entry.data.len() as u32);
            return 0;
        }
        let (mut at, mut count) = (0, 0);
        for entry in waiting {
            if at + entry.data.len() > *size as usize {
                break;
            }
            let source = entry.data.as_ptr();
            target
                .add(at)
                .copy_from_nonoverlapping(source, entry.data.len());
            at += entry.data.len().next_multiple_of(8);
            entry.read = true;
            count += 1;
        }
        count
    }
}

/// Lo que no quiere el programa, sin más.
#[unsafe(no_mangle)]
pub extern "system" fn DefRawInputProc(_inputs: u64, _count: i32, header_size: u32) -> u64 {
    match header_size as usize {
        HEADER => 0,
        _ => u64::MAX,
    }
}

/// `RAWINPUTDEVICELIST`.
#[repr(C)]
pub struct Device {
    id: u64,
    kind: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRawInputDeviceList(
    target: *mut Device,
    count: *mut u32,
    size: u32,
) -> u32 {
    const ALL: [(u64, u32); 2] = [(MOUSE_DEVICE, MOUSE), (KEYBOARD_DEVICE, KEYBOARD)];
    if count.is_null() || size as usize != size_of::<Device>() {
        set_error(error::INVALID_PARAMETER);
        return u32::MAX;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let room = count.replace(ALL.len() as u32) as usize;
        if target.is_null() {
            return 0;
        }
        if room < ALL.len() {
            set_error(error::INSUFFICIENT_BUFFER);
            return u32::MAX;
        }
        for (index, (id, kind)) in ALL.into_iter().enumerate() {
            target.add(index).write_unaligned(Device { id, kind });
        }
    }
    ALL.len() as u32
}

const DEVICE_NAME: u32 = 0x2000_0007;
const DEVICE_INFO: u32 = 0x2000_000B;

fn device_name(device: u64) -> Option<&'static str> {
    match device {
        // Los nombres que tienen en Windows los que van por PS/2.
        MOUSE_DEVICE => Some("\\\\?\\ACPI#PNP0F03#4&1&0#{378de44c-56ef-11d1-bc8c-00a0c91405dd}"),
        KEYBOARD_DEVICE => Some("\\\\?\\ACPI#PNP0303#4&1&0#{884b96c3-56ef-11d1-bc8c-00a0c91405dd}"),
        _ => None,
    }
}

unsafe fn device_info(
    device: u64,
    command: u32,
    target: *mut u8,
    size: *mut u32,
    narrow: bool,
) -> u32 {
    let (Some(name), false) = (device_name(device), size.is_null()) else {
        set_error(error::INVALID_HANDLE);
        return u32::MAX;
    };
    let is_mouse = device == MOUSE_DEVICE;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let room = *size as usize;
        match command {
            // El tamaño va en letras, con el nulo.
            DEVICE_NAME => {
                let needed = name.len() + 1;
                *size = needed as u32;
                if target.is_null() {
                    return 0;
                }
                if room < needed {
                    return u32::MAX;
                }
                let units: Vec<u16> = name.encode_utf16().collect();
                match narrow {
                    true => give_narrow(&units, target, needed as i32),
                    false => give(&units, target.cast(), needed as i32),
                };
                needed as u32
            }
            DEVICE_INFO => {
                const SIZE: usize = 32;
                *size = SIZE as u32;
                if target.is_null() {
                    return 0;
                }
                if room < SIZE {
                    return u32::MAX;
                }
                // El ratón: número, botones y cuántas veces por segundo avisa. El teclado: de
                // qué clase es, y sus teclas de función, luces y teclas.
                let info: [u32; 8] = match is_mouse {
                    true => [SIZE as u32, MOUSE, 256, 5, 100, 0, 0, 0],
                    false => [SIZE as u32, KEYBOARD, 4, 0, 1, 12, 3, 102],
                };
                target.cast::<[u32; 8]>().write_unaligned(info);
                SIZE as u32
            }
            // Lo de los aparatos que no son ni ratón ni teclado.
            _ => {
                *size = 0;
                0
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRawInputDeviceInfoW(
    device: u64,
    command: u32,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { device_info(device, command, target, size, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetRawInputDeviceInfoA(
    device: u64,
    command: u32,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    unsafe { device_info(device, command, target, size, true) }
}
