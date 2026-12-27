//! Lo que comparten los controles: dónde guardan su estado, cómo avisan a la ventana que los
//! contiene y cómo pasan los textos.

use crate::native::*;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::sort::merge_sort;

/// Un control con su estado, que se crea y se borra con la ventana.
///
/// Los avisos llaman al programa, y el programa puede mandar mensajes al mismo control o
/// destruirlo. Por eso, tras un aviso se vuelve a pedir el estado con `state`, o al menos se
/// comprueba que lo que se iba a usar sigue ahí. Si el control se destruye, su estado dura
/// hasta que acaba de atender los mensajes que tuviera a medias.
pub trait Control: Sized + 'static {
    fn new(window: u64, creation: &Creation) -> Self;

    /// Cambia el estilo antes de que la ventana exista del todo.
    fn created(_window: u64) {}

    fn message(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
}

/// El estado de un control y los mensajes que está atendiendo.
#[repr(C)]
struct Held<T> {
    /// Va lo primero: la dirección de uno es la del otro.
    state: T,
    running: u32,
    is_over: bool,
}

/// La función de ventana de un control.
pub unsafe fn dispatch<T: Control>(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const NC_CREATE: u32 = 0x81;
    unsafe {
        match message {
            NC_CREATE => {
                let state = Box::new(Held {
                    state: T::new(window, &*(lparam as *const Creation)),
                    running: 0,
                    is_over: false,
                });
                SetWindowLongPtrW(window, 0, Box::into_raw(state) as i64);
                T::created(window);
                DefWindowProcW(window, message, wparam, lparam)
            }
            wm::NC_DESTROY => {
                let state = SetWindowLongPtrW(window, 0, 0) as *mut Held<T>;
                let result = DefWindowProcW(window, message, wparam, lparam);
                if !state.is_null() {
                    (*state).is_over = true;
                    if (*state).running == 0 {
                        drop(Box::from_raw(state));
                    }
                }
                result
            }
            _ => {
                let state = GetWindowLongPtrW(window, 0) as *mut Held<T>;
                if state.is_null() {
                    return DefWindowProcW(window, message, wparam, lparam);
                }
                (*state).running += 1;
                let result = T::message(window, message, wparam, lparam);
                (*state).running -= 1;
                if (*state).is_over && (*state).running == 0 {
                    drop(Box::from_raw(state));
                }
                result
            }
        }
    }
}

/// El estado de un control. Tras llamar al programa puede haber cambiado: ver `Control`.
pub fn state<'a, T: Control>(window: u64) -> Option<&'a mut T> {
    // SAFETY: lo puso `dispatch`, que no lo libera mientras se atiende un mensaje. Una ventana
    // es de un solo hilo.
    unsafe { (GetWindowLongPtrW(window, 0) as *mut T).as_mut() }
}

// Mensajes y avisos.

pub fn send(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    // SAFETY: los punteros que lleva son de quien llama, y el mensaje se atiende antes de volver.
    unsafe { SendMessageW(window, message, wparam, lparam) }
}

/// `NMHDR`: con esto empiezan todos los avisos.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Header {
    pub window: u64,
    pub id: u64,
    pub code: i32,
}

/// Avisos comunes.
pub mod nm {
    pub const CLICK: i32 = -2;
    pub const DOUBLE_CLICK: i32 = -3;
    pub const RETURN: i32 = -4;
    pub const RIGHT_CLICK: i32 = -5;
    pub const RIGHT_DOUBLE: i32 = -6;
    pub const FOCUS: i32 = -7;
    pub const NO_FOCUS: i32 = -8;
    pub const CUSTOM_DRAW: i32 = -12;
    pub const RELEASED: i32 = -16;
    pub const LEFT_DOWN: i32 = -20;
}

pub fn id_of(window: u64) -> u64 {
    const ID: i32 = -12;
    // SAFETY: solo lee un número.
    unsafe { GetWindowLongPtrW(window, ID) as u64 }
}

pub fn parent_of(window: u64) -> u64 {
    // SAFETY: solo lee un número.
    unsafe { GetParent(window) }
}

/// Manda un aviso, que tiene que empezar por un `Header`, a una ventana.
pub fn notify_to<T>(target: u64, window: u64, code: i32, data: &mut T) -> u64 {
    // SAFETY: todas las estructuras de aviso son `repr(C)` y empiezan por la cabecera.
    let header = unsafe { &mut *(&raw mut *data).cast::<Header>() };
    *header = Header {
        window,
        id: id_of(window),
        code,
    };
    let id = header.id;
    send(target, wm::NOTIFY, id, &raw mut *data as u64)
}

pub fn notify_with<T>(window: u64, code: i32, data: &mut T) -> u64 {
    notify_to(parent_of(window), window, code, data)
}

pub fn notify(window: u64, code: i32) -> u64 {
    notify_with(window, code, &mut Header::default())
}

/// `NMMOUSE`, el de los clics de las barras.
#[repr(C)]
#[derive(Default)]
pub struct Mouse {
    pub header: Header,
    pub item: u64,
    pub data: u64,
    pub at: Point,
    pub hit: u64,
}

/// Si la ventana que contiene un control espera los textos de las funciones acabadas en `W`.
pub fn wants_wide(window: u64, parent: u64) -> bool {
    const QUERY: u64 = 3;
    const NARROW: u64 = 1;
    const WIDE: u64 = 2;
    match send(parent, wm::NOTIFY_FORMAT, window, QUERY) {
        NARROW => false,
        WIDE => true,
        // SAFETY: solo lee un dato de la ventana.
        _ => unsafe { parent == 0 || IsWindowUnicode(parent) != 0 },
    }
}

// Estilos y medidas.

pub fn style_of(window: u64) -> u32 {
    const STYLE: i32 = -16;
    // SAFETY: solo lee un número.
    unsafe { GetWindowLongPtrW(window, STYLE) as u32 }
}

pub fn set_style(window: u64, style: u32) {
    const STYLE: i32 = -16;
    // SAFETY: solo guarda un número.
    unsafe { SetWindowLongPtrW(window, STYLE, style as i64) };
}

pub fn client(window: u64) -> Rect {
    let mut area = Rect::default();
    // SAFETY: el puntero es válido.
    unsafe { GetClientRect(window, &mut area) };
    area
}

/// Sitio de una ventana en otra, o en la pantalla.
pub fn place_in(window: u64, other: u64) -> Rect {
    let mut area = Rect::default();
    // SAFETY: los punteros son válidos; un `RECT` son dos puntos.
    unsafe {
        GetWindowRect(window, &mut area);
        MapWindowPoints(0, other, (&raw mut area).cast(), 2);
    }
    area
}

pub fn to_screen(window: u64, x: i32, y: i32) -> Point {
    let mut at = Point { x, y };
    // SAFETY: el puntero es válido.
    unsafe { MapWindowPoints(window, 0, &mut at, 1) };
    at
}

pub fn from_screen(window: u64, x: i32, y: i32) -> Point {
    let mut at = Point { x, y };
    // SAFETY: el puntero es válido.
    unsafe { MapWindowPoints(0, window, &mut at, 1) };
    at
}

/// Dónde está el puntero dentro de una ventana.
pub fn pointer_in(window: u64) -> Point {
    let mut at = Point::default();
    // SAFETY: el puntero es válido.
    unsafe { GetCursorPos(&mut at) };
    from_screen(window, at.x, at.y)
}

pub fn redraw(window: u64) {
    // SAFETY: sin rectángulo, es la ventana entera.
    unsafe { InvalidateRect(window, core::ptr::null(), 1) };
}

pub fn redraw_part(window: u64, area: &Rect) {
    // SAFETY: el puntero es válido.
    unsafe { InvalidateRect(window, area, 1) };
}

pub fn is_pressed(key: i32) -> bool {
    // SAFETY: solo lee un número.
    unsafe { GetKeyState(key) < 0 }
}

pub fn has_focus(window: u64) -> bool {
    // SAFETY: solo lee un número.
    unsafe { GetFocus() == window }
}

pub fn is_enabled(window: u64) -> bool {
    style_of(window) & ws::DISABLED == 0
}

/// Pide que se avise cuando el ratón salga.
pub fn watch_leave(window: u64) {
    const LEAVE: u32 = 2;
    let mut track = Track {
        size: size_of::<Track>() as u32,
        flags: LEAVE,
        window,
        hover_time: 0,
    };
    // SAFETY: el puntero es válido.
    unsafe { TrackMouseEvent(&mut track) };
}

/// Líneas que pide la rueda, hacia arriba si son positivas.
pub fn wheel_lines(wparam: u64) -> i32 {
    const NOTCH: i32 = 120;
    const LINES: i32 = 3;
    high(wparam) * LINES / NOTCH
}

// Textos.

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Un texto que puede faltar, o venir en la forma de las funciones acabadas en `A`.
pub unsafe fn read_text(text: u64, narrow: bool) -> Vec<u16> {
    if text == 0 {
        return Vec::new();
    }
    unsafe {
        if narrow {
            let text = core::ffi::CStr::from_ptr(text as *const _);
            return String::from_utf8_lossy(text.to_bytes())
                .encode_utf16()
                .collect();
        }
        let text = text as *const u16;
        let mut length = 0;
        while *text.add(length) != 0 {
            length += 1;
        }
        core::slice::from_raw_parts(text, length).to_vec()
    }
}

/// Lo que ocupa un texto en la forma que se pide, sin su nulo.
pub fn length_in(text: &[u16], narrow: bool) -> usize {
    match narrow {
        true => String::from_utf16_lossy(text).len(),
        false => text.len(),
    }
}

/// Copia un texto con su nulo en lo que quepa. Devuelve cuánto ocupa, sin él.
pub unsafe fn give_text(text: &[u16], target: u64, room: i32, narrow: bool) -> usize {
    if target == 0 || room <= 0 {
        return 0;
    }
    let most = room as usize - 1;
    unsafe {
        if narrow {
            let text = String::from_utf16_lossy(text);
            let mut count = text.len().min(most);
            while !text.is_char_boundary(count) {
                count -= 1;
            }
            let target = target as *mut u8;
            target.copy_from_nonoverlapping(text.as_ptr(), count);
            *target.add(count) = 0;
            return count;
        }
        let count = text.len().min(most);
        let target = target as *mut u16;
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        *target.add(count) = 0;
        count
    }
}

/// El texto en la forma que se pide, con su nulo, para un aviso.
pub enum Given {
    Wide(Vec<u16>),
    Narrow(Vec<u8>),
}

impl Given {
    pub fn new(text: &[u16], narrow: bool) -> Self {
        match narrow {
            true => {
                let mut bytes = String::from_utf16_lossy(text).into_bytes();
                bytes.push(0);
                Self::Narrow(bytes)
            }
            false => Self::Wide(text.iter().copied().chain([0]).collect()),
        }
    }

    pub fn address(&self) -> u64 {
        match self {
            Self::Wide(text) => text.as_ptr() as u64,
            Self::Narrow(text) => text.as_ptr() as u64,
        }
    }
}

pub fn window_text(window: u64) -> Vec<u16> {
    // SAFETY: cabe lo que se dice.
    unsafe {
        let mut text = alloc::vec![0; GetWindowTextLengthW(window) as usize + 1];
        let count = GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32);
        text.truncate(count as usize);
        text
    }
}

pub fn set_window_text(window: u64, text: &[u16]) {
    let text: Vec<u16> = text.iter().copied().chain([0]).collect();
    // SAFETY: el texto es válido durante la llamada.
    unsafe { SetWindowTextW(window, text.as_ptr()) };
}

/// Orden alfabético, sin distinguir mayúsculas.
pub fn compare(first: &[u16], second: &[u16]) -> core::cmp::Ordering {
    const USER: u32 = 0x400;
    const IGNORE_CASE: u32 = 1;
    let (one, two) = (first.as_ptr(), second.as_ptr());
    let (one_length, two_length) = (first.len() as i32, second.len() as i32);
    // SAFETY: las longitudes son las de los textos.
    let order = unsafe { CompareStringW(USER, IGNORE_CASE, one, one_length, two, two_length) };
    order.cmp(&2)
}

/// Los índices ordenados según una función del programa.
pub fn sorted(count: usize, mut compare: impl FnMut(usize, usize) -> i32) -> Vec<usize> {
    let mut order = alloc::vec![0; count];
    merge_sort(&mut order, &mut alloc::vec![0; count], &mut compare);
    order
}

pub fn lower(text: &[u16]) -> Vec<u16> {
    char::decode_utf16(text.iter().copied())
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .encode_utf16()
        .collect()
}

/// Busca escribiendo: junta las letras que llegan seguidas.
#[derive(Default)]
pub struct Typed {
    text: Vec<u16>,
    at: u32,
}

impl Typed {
    /// Añade una letra. Dice qué buscar y si hay que empezar por el siguiente.
    pub fn add(&mut self, unit: u16) -> (Vec<u16>, bool) {
        const PAUSE_MS: u32 = 1000;
        // SAFETY: solo lee un número.
        let now = unsafe { GetTickCount() };
        if now.wrapping_sub(self.at) > PAUSE_MS {
            self.text.clear();
        }
        self.at = now;
        let is_new = self.text.is_empty();
        self.text.push(unit);
        // La misma letra repetida pasa de uno a otro.
        if self.text.len() > 1 && self.text.iter().all(|&other| other == unit) {
            return (alloc::vec![unit], true);
        }
        (self.text.clone(), is_new)
    }

    pub fn is_empty(&self) -> bool {
        const PAUSE_MS: u32 = 1000;
        // SAFETY: solo lee un número.
        self.text.is_empty() || unsafe { GetTickCount() }.wrapping_sub(self.at) > PAUSE_MS
    }
}

/// Espera con el botón pulsado. Dice si el ratón se ha movido lo bastante para arrastrar, o
/// si se ha soltado sin moverlo.
pub fn drags(window: u64, x: i32, y: i32) -> bool {
    const REMOVE: u32 = 1;
    const SLACK: i32 = 4;
    let start = to_screen(window, x, y);
    // SAFETY: los punteros son válidos durante cada llamada.
    unsafe {
        SetCapture(window);
        let mut message = Message::default();
        loop {
            if GetCapture() != window {
                return false;
            }
            if PeekMessageW(&mut message, 0, 0, 0, REMOVE) == 0 {
                WaitMessage();
                continue;
            }
            match message.message {
                wm::LEFT_UP | wm::RIGHT_UP => {
                    ReleaseCapture();
                    return false;
                }
                wm::MOUSE_MOVE => {
                    let far = (message.x - start.x).abs().max((message.y - start.y).abs());
                    if far > SLACK {
                        ReleaseCapture();
                        return true;
                    }
                }
                wm::QUIT => {
                    PostQuitMessage(message.wparam as i32);
                    ReleaseCapture();
                    return false;
                }
                wm::KEY_DOWN if message.wparam == key::ESCAPE => {
                    ReleaseCapture();
                    return false;
                }
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

/// Lo que contestan igual todos los controles comunes.
pub fn shared(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const VERSION: u64 = 6;
    match message {
        wm::SET_UNICODE | wm::GET_UNICODE => 1,
        wm::SET_VERSION | wm::GET_VERSION => VERSION,
        // SAFETY: son los datos que han llegado.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// Crea una ventana de una clase.
pub fn create(
    class: &str,
    title: &[u16],
    (ex_style, style): (u32, u32),
    area: Rect,
    parent: u64,
    id: u64,
) -> u64 {
    let class = wide(class);
    let title: Vec<u16> = title.iter().copied().chain([0]).collect();
    // SAFETY: los textos son válidos durante la llamada.
    unsafe {
        CreateWindowExW(
            ex_style,
            class.as_ptr(),
            title.as_ptr(),
            style,
            area.left,
            area.top,
            area.width(),
            area.height(),
            parent,
            id,
            GetModuleHandleW(core::ptr::null()),
            0,
        )
    }
}

/// Cambia el sitio de una ventana en la que la contiene, sin activarla.
pub fn place(window: u64, area: &Rect) {
    const KEEP: u32 = swp::NO_ORDER | swp::NO_ACTIVATE;
    let (width, height) = (area.width(), area.height());
    // SAFETY: no lleva punteros.
    unsafe { SetWindowPos(window, 0, area.left, area.top, width, height, KEEP) };
}

/// Un trozo de la ventana, si tiene uno del ratón.
pub const fn contains(area: &Rect, x: i32, y: i32) -> bool {
    x >= area.left && x < area.right && y >= area.top && y < area.bottom
}
