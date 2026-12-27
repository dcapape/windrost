//! Ratón y teclado.

use crate::message::send;
use crate::native::*;
use crate::window::{root, with};
use crate::{Bool, FALSE, TRUE, class, frame, notice, text};
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

const DOUBLE_CLICK_MS: u32 = 500;
/// Cuánto se puede mover el ratón entre los dos clics.
const DOUBLE_CLICK_DISTANCE: i32 = 2;

struct Click {
    window: u64,
    message: u32,
    time: u32,
    x: i32,
    y: i32,
}

static LAST_CLICK: Lock<Option<Click>> = Lock::new(None);

/// Lo que ha puesto un hilo con `SetKeyboardState`.
struct Chosen {
    thread: u32,
    keys: [u8; 256],
    /// Cómo estaban de verdad: en cuanto una cambia, deja de valer lo puesto.
    before: [u8; 256],
}

static CHOSEN: Lock<Vec<Chosen>> = Lock::new(Vec::new());

/// Las teclas según el núcleo: ahora mismo, o hasta el último mensaje.
fn real_keys(now: bool) -> [u8; 256] {
    let mut keys = [0; 256];
    let _ = request(operation::KEYS, 0, [address(&mut keys), now as u64, 0, 0]);
    keys
}

fn keys(now: bool) -> [u8; 256] {
    let mut keys = real_keys(now);
    if now {
        return keys;
    }
    let thread = thread_id();
    let mut all = CHOSEN.lock();
    if let Some(chosen) = all.iter_mut().find(|chosen| chosen.thread == thread) {
        for (at, key) in keys.iter_mut().enumerate() {
            if *key == chosen.before[at] {
                *key = chosen.keys[at];
            } else {
                (chosen.before[at], chosen.keys[at]) = (*key, *key);
            }
        }
    }
    keys
}

/// Botones y teclas pulsados, como van en los mensajes del ratón.
fn pressed() -> u64 {
    let keys = keys(false);
    let bits = [(0x01, 1), (0x02, 2), (0x10, 4), (0x11, 8), (0x04, 0x10)];
    let down = bits.iter().filter(|(key, _)| keys[*key] & 0x80 != 0);
    down.map(|(_, bit)| bit).sum()
}

fn is_button_down(message: u32) -> bool {
    matches!(message, wm::LEFT_DOWN | wm::RIGHT_DOWN | wm::MIDDLE_DOWN)
}

/// ¿Es el segundo clic de uno doble?
fn is_double(message: &Message) -> bool {
    let mut last = LAST_CLICK.lock();
    let near = |a: i32, b: i32| (a - b).abs() <= DOUBLE_CLICK_DISTANCE;
    let double = last.as_ref().is_some_and(|last| {
        (last.window, last.message) == (message.window, message.message)
            && message.time.wrapping_sub(last.time) <= DOUBLE_CLICK_MS
            && near(last.x, message.x)
            && near(last.y, message.y)
    });
    // Tras uno doble se vuelve a empezar.
    *last = (!double).then_some(Click {
        window: message.window,
        message: message.message,
        time: message.time,
        x: message.x,
        y: message.y,
    });
    double
}

/// Averigua sobre qué parte de una ventana está el ratón y completa el mensaje.
/// Devuelve `None` si el programa no lo debe ver. Con `keep` no cambia nada.
pub fn locate(message: Message, keep: bool) -> Option<Message> {
    let mut message = message;
    let at = message.lparam;
    let (x, y) = (low(at), high(at));
    (message.x, message.y) = (x, y);
    let captured = state().capture != 0;
    if message.message == wm::WHEEL {
        message.wparam |= pressed();
        return Some(message);
    }
    let mut zone = hit::CLIENT;
    if !captured {
        loop {
            let window = info(message.window)?;
            if window.style & style::DISABLED != 0 {
                if !keep && is_button_down(message.message) {
                    notice::blocked(message.window);
                }
                return None;
            }
            zone = send(message.window, wm::NC_HIT_TEST, 0, at) as i32;
            if zone != hit::TRANSPARENT {
                break;
            }
            // Deja pasar: es para la que tiene debajo.
            message.window = window.parent;
        }
        if !keep {
            let parameter = pack(zone, message.message as i32);
            if is_button_down(message.message) && !activate_by_click(message.window, parameter) {
                return None;
            }
            send(message.window, wm::SET_CURSOR, message.window, parameter);
            frame::hover(message.window, zone, x, y);
        }
    }
    if is_button_down(message.message) && !keep {
        let double = is_double(&message);
        let wanted =
            with(message.window, |window| window.class.style)? & class::style::DOUBLE_CLICKS;
        if double && (wanted != 0 || zone != hit::CLIENT) {
            message.message += 2;
        }
    }
    if zone == hit::CLIENT {
        let client = info(message.window)?.client;
        message.wparam = pressed();
        message.lparam = pack(x - client.left, y - client.top);
    } else {
        message.message -= wm::MOUSE_MOVE - wm::NC_MOUSE_MOVE;
        message.wparam = zone as u32 as u64;
    }
    Some(message)
}

/// Un clic activa la ventana. Devuelve si el programa debe recibirlo.
fn activate_by_click(window: u64, parameter: u64) -> bool {
    const ACTIVATE_AND_EAT: u64 = 2;
    const NO_ACTIVATE: u64 = 3;
    const NO_ACTIVATE_AND_EAT: u64 = 4;
    let top = root(window);
    if state().active == top {
        return true;
    }
    match send(window, wm::MOUSE_ACTIVATE, top, parameter) {
        NO_ACTIVATE => true,
        NO_ACTIVATE_AND_EAT => false,
        answer => {
            let unwanted = style::EX_NO_ACTIVATE;
            if info(top).is_some_and(|info| info.ex_style & unwanted == 0) {
                notice::activate(top, true);
            }
            answer != ACTIVATE_AND_EAT
        }
    }
}

fn key_state(keys: &[u8; 256], key: i32) -> i16 {
    let state = keys[key as usize & 0xFF];
    let down = if state & 0x80 != 0 { i16::MIN } else { 0 };
    down | (state & 1) as i16
}

#[unsafe(no_mangle)]
pub extern "system" fn GetKeyState(key: i32) -> i16 {
    key_state(&keys(false), key)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetAsyncKeyState(key: i32) -> i16 {
    key_state(&keys(true), key) & i16::MIN
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyboardState(target: *mut [u8; 256]) -> Bool {
    unsafe { *target = keys(false) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetKeyboardState(keys: *const [u8; 256]) -> Bool {
    let (keys, before) = (unsafe { *keys }, real_keys(false));
    let thread = thread_id();
    let mut all = CHOSEN.lock();
    all.retain(|chosen| chosen.thread != thread);
    if keys != before {
        all.push(Chosen {
            thread,
            keys,
            before,
        });
    }
    TRUE
}

/// Teclas por su posición en un teclado de PC, del código 1 en adelante.
const KEYS: [u8; 0x58] = [
    0x1B, b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'8', b'9', b'0', 0xDB, 0xDD, 0x08, 0x09, b'Q',
    b'W', b'E', b'R', b'T', b'Y', b'U', b'I', b'O', b'P', 0xBA, 0xBB, 0x0D, 0x11, b'A', b'S', b'D',
    b'F', b'G', b'H', b'J', b'K', b'L', 0xC0, 0xDE, 0xDC, 0x10, 0xBF, b'Z', b'X', b'C', b'V', b'B',
    b'N', b'M', 0xBC, 0xBE, 0xBD, 0x10, 0x6A, 0x12, 0x20, 0x14, 0x70, 0x71, 0x72, 0x73, 0x74, 0x75,
    0x76, 0x77, 0x78, 0x79, 0x90, 0x91, 0x24, 0x26, 0x21, 0x6D, 0x25, 0x0C, 0x27, 0x6B, 0x23, 0x28,
    0x22, 0x2D, 0x2E, 0, 0, 0xE2, 0x7A, 0x7B,
];

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyW(code: u32, kind: u32) -> u32 {
    const KEY_TO_SCAN: u32 = 0;
    const SCAN_TO_KEY: u32 = 1;
    const KEY_TO_CHARACTER: u32 = 2;
    const SCAN_TO_SIDE: u32 = 3;
    const KEY_TO_SCAN_EXTENDED: u32 = 4;
    match kind {
        KEY_TO_SCAN | KEY_TO_SCAN_EXTENDED => {
            let key = match code {
                0xA0 => 0x10,
                0xA1 => return 0x36,
                0xA2 | 0xA3 => 0x11,
                0xA4 | 0xA5 => 0x12,
                code => code,
            };
            let at = KEYS
                .iter()
                .position(|&other| key != 0 && other as u32 == key);
            at.map_or(0, |at| at as u32 + 1)
        }
        SCAN_TO_KEY | SCAN_TO_SIDE => {
            let key = (code & 0xFF).checked_sub(1);
            let key = key
                .and_then(|at| KEYS.get(at as usize))
                .map_or(0, |&k| k as u32);
            match (kind, key) {
                (SCAN_TO_SIDE, 0x10) => 0xA0 + (code == 0x36) as u32,
                (SCAN_TO_SIDE, 0x11) => 0xA2 + (code >> 8 != 0) as u32,
                (SCAN_TO_SIDE, 0x12) => 0xA4 + (code >> 8 != 0) as u32,
                _ => key,
            }
        }
        KEY_TO_CHARACTER => match code {
            0x08 | 0x09 | 0x0D | 0x1B | 0x20 | 0x30..=0x39 | 0x41..=0x5A => code,
            0x60..=0x69 => code - 0x60 + b'0' as u32,
            0x6A => b'*' as u32,
            0x6B | 0xBB => b'+' as u32,
            0x6D | 0xBD => b'-' as u32,
            0x6F => b'/' as u32,
            0xBC => b',' as u32,
            0xBE => b'.' as u32,
            0xC0 => 'Ñ' as u32,
            _ => 0,
        },
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyA(code: u32, kind: u32) -> u32 {
    MapVirtualKeyW(code, kind)
}

#[unsafe(no_mangle)]
pub extern "system" fn MapVirtualKeyExW(code: u32, kind: u32, _: u64) -> u32 {
    MapVirtualKeyW(code, kind)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyNameTextW(lparam: i32, target: *mut u16, size: i32) -> i32 {
    let scan = lparam as u32 >> 16 & 0xFF;
    let extended = lparam as u32 >> 24 & 1 != 0;
    let name = match (scan, extended) {
        (0x01, _) => "ESC",
        (0x0E, _) => "RETROCESO",
        (0x0F, _) => "TABULACION",
        (0x1C, _) => "ENTRAR",
        (0x1D, false) => "CTRL",
        (0x1D, true) => "CTRL DERECHA",
        (0x2A, _) => "MAYÚSCULAS",
        (0x36, _) => "MAYÚSCULAS DERECHA",
        (0x38, false) => "ALT",
        (0x38, true) => "ALT GR",
        (0x39, _) => "BARRA ESPACIADORA",
        (0x3A, _) => "BLOQ MAYÚS",
        (0x47, true) => "INICIO",
        (0x48, true) => "FLECHA ARRIBA",
        (0x49, true) => "RE PÁG",
        (0x4B, true) => "FLECHA IZQUIERDA",
        (0x4D, true) => "FLECHA DERECHA",
        (0x4F, true) => "FIN",
        (0x50, true) => "FLECHA ABAJO",
        (0x51, true) => "AV PÁG",
        (0x52, true) => "INSERTAR",
        (0x53, true) => "SUPR",
        _ => "",
    };
    let mut units: alloc::vec::Vec<u16> = name.encode_utf16().collect();
    if units.is_empty() {
        let key = MapVirtualKeyW(scan, 1);
        match key {
            0x70..=0x7B => units.extend(alloc::format!("F{}", key - 0x6F).encode_utf16()),
            _ => units.extend(Some(MapVirtualKeyW(key, 2) as u16).filter(|&unit| unit != 0)),
        }
    }
    unsafe { text::give(&units, target, size) }
}

#[unsafe(no_mangle)]
pub extern "system" fn VkKeyScanW(unit: u16) -> i16 {
    const SHIFT: i16 = 0x100;
    match unit {
        0x61..=0x7A => unit as i16 - 0x20,
        0x41..=0x5A => unit as i16 | SHIFT,
        0x08 | 0x09 | 0x0D | 0x1B | 0x20 | 0x30..=0x39 => unit as i16,
        _ => -1,
    }
}

/// Carácter de una tecla sin acentos pendientes. Las normales llegan ya
/// traducidas con `TranslateMessage`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToUnicode(
    key: u32,
    _: u32,
    state: *const [u8; 256],
    target: *mut u16,
    size: i32,
    _: u32,
) -> i32 {
    let mut unit = MapVirtualKeyW(key, 2);
    if unit == 0 || size < 1 {
        return 0;
    }
    if let Some(state) = unsafe { state.as_ref() } {
        let upper = (state[0x10] & 0x80 != 0) != (state[0x14] & 1 != 0);
        if (0x41..=0x5A).contains(&unit) && !upper {
            unit += 0x20;
        }
        if state[0x11] & 0x80 != 0 && (0x41..=0x7A).contains(&unit) {
            unit &= 0x1F;
        }
    }
    unsafe { *target = unit as u16 };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToUnicodeEx(
    key: u32,
    scan: u32,
    state: *const [u8; 256],
    target: *mut u16,
    size: i32,
    flags: u32,
    _: u64,
) -> i32 {
    unsafe { ToUnicode(key, scan, state, target, size, flags) }
}

/// Español de España, con el teclado español.
#[unsafe(no_mangle)]
pub extern "system" fn GetKeyboardLayout(_: u32) -> u64 {
    0x0C0A_0C0A
}

#[unsafe(no_mangle)]
pub extern "system" fn GetKeyboardType(kind: i32) -> i32 {
    match kind {
        0 => 4,
        2 => 12,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCursorPos(point: *mut Point) -> Bool {
    let state = state();
    unsafe {
        *point = Point {
            x: state.x,
            y: state.y,
        }
    };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCursorPos(x: i32, y: i32) -> Bool {
    let asked = [x as u32 as u64, y as u32 as u64, 0, 0];
    request(operation::MOVE_CURSOR, 0, asked).is_ok() as Bool
}

/// No se limita por dónde va el puntero.
#[unsafe(no_mangle)]
pub extern "system" fn ClipCursor(area: u64) -> Bool {
    (area == 0) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClipCursor(area: *mut Rect) -> Bool {
    unsafe { *area = crate::window::screen() };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDoubleClickTime() -> u32 {
    DOUBLE_CLICK_MS
}

#[unsafe(no_mangle)]
pub extern "system" fn SwapMouseButton(_: Bool) -> Bool {
    FALSE
}

#[repr(C)]
pub struct Track {
    size: u32,
    flags: u32,
    window: u64,
    hover_time: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TrackMouseEvent(track: *mut Track) -> Bool {
    const LEAVE: u32 = 2;
    const CANCEL: u32 = 0x8000_0000;
    let track = unsafe { &*track };
    if track.flags & LEAVE == 0 {
        return TRUE;
    }
    let on = track.flags & CANCEL == 0;
    watch_leave(track.window, on) as Bool
}

/// Pide o deja de pedir `WM_MOUSELEAVE` para una ventana.
pub fn watch_leave(window: u64, on: bool) -> bool {
    with(window, |window| window.tracking = on);
    request(operation::TRACK, window, [on as u64, 0, 0, 0]).is_ok()
}

#[unsafe(no_mangle)]
pub extern "system" fn SetTimer(window: u64, id: u64, ms: u32, function: u64) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0x7000);
    const MINIMUM: u32 = 10;
    const MAXIMUM: u32 = 0x7FFF_FFFF;
    // Sin ventana, el número lo pone el sistema.
    let id = match window {
        0 if id == 0 => NEXT.fetch_add(1, Relaxed),
        _ => id,
    };
    let ms = ms.clamp(MINIMUM, MAXIMUM);
    match request(operation::SET_TIMER, window, [id, ms as u64, function, 0]) {
        Ok(()) => id.max(1),
        Err(_) => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCoalescableTimer(
    window: u64,
    id: u64,
    ms: u32,
    function: u64,
    _: u32,
) -> u64 {
    SetTimer(window, id, ms, function)
}

#[unsafe(no_mangle)]
pub extern "system" fn KillTimer(window: u64, id: u64) -> Bool {
    request(operation::KILL_TIMER, window, [id, 0, 0, 0]).is_ok() as Bool
}

#[repr(C)]
pub struct LastInput {
    size: u32,
    time: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLastInputInfo(target: *mut LastInput) -> Bool {
    unsafe { (*target).time = crate::message::GetMessageTime() as u32 };
    TRUE
}

/// Teclas del sistema: no hay forma de registrarlas.
#[unsafe(no_mangle)]
pub extern "system" fn RegisterHotKey(_: u64, _: i32, _: u32, _: u32) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterHotKey(_: u64, _: i32) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterRawInputDevices(_: u64, _: u32, _: u32) -> Bool {
    set_error(error::INVALID_PARAMETER);
    FALSE
}

/// Veces que se ha pedido ver el puntero menos las que se ha pedido esconderlo.
static SHOWN: AtomicU32 = AtomicU32::new(0);
static CURRENT: AtomicU64 = AtomicU64::new(crate::icon::cursor(cursor::ARROW));

fn show_shape() {
    let shape = match (SHOWN.load(Relaxed) as i32) < 0 {
        true => cursor::NONE,
        false => crate::icon::shape(CURRENT.load(Relaxed)),
    };
    let _ = request(operation::SET_CURSOR, 0, [shape as u64, 0, 0, 0]);
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCursor(cursor: u64) -> u64 {
    let old = CURRENT.swap(cursor, Relaxed);
    show_shape();
    old
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCursor() -> u64 {
    CURRENT.load(Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn ShowCursor(show: Bool) -> i32 {
    let change = if show != 0 { 1 } else { u32::MAX };
    let count = SHOWN.fetch_add(change, Relaxed).wrapping_add(change);
    show_shape();
    count as i32
}

/// Como `ToUnicode`, en la página de códigos del sistema, que es UTF-8: una letra
/// acentuada son dos caracteres, y más no caben.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ToAscii(
    key: u32,
    scan: u32,
    state: *const [u8; 256],
    target: *mut u16,
    flags: u32,
) -> i32 {
    const RELEASED: u32 = 0x8000;
    let mut unit = 0;
    if scan & RELEASED != 0 || unsafe { ToUnicode(key, scan, state, &mut unit, 1, flags) } != 1 {
        return 0;
    }
    let mut bytes = [0; 4];
    let c = char::from_u32(unit as u32).unwrap_or_default();
    match *c.encode_utf8(&mut bytes).as_bytes() {
        [byte] => {
            unsafe { *target = byte as u16 };
            1
        }
        [first, second] => {
            unsafe { *target = u16::from_le_bytes([first, second]) };
            2
        }
        _ => 0,
    }
}

/// Hace como si se hubiera movido o pulsado el ratón. No lleva la cuenta de `_extra`.
#[unsafe(no_mangle)]
pub extern "system" fn mouse_event(flags: u32, x: i32, y: i32, data: i32, _extra: u64) {
    let place = [x as u32 as u64, y as u32 as u64];
    let asked = [flags as u64, place[0], place[1], data as u32 as u64];
    let _ = request(operation::MOUSE, 0, asked);
}
