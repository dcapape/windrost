//! Contextos de dibujo.

use crate::objects::{self, DEFAULT_BITMAP, Object, stock_handle, table};
use crate::region::Region;
use crate::{Bool, FALSE, INVALID_HANDLE, NtUserWindowControl, Point, TRUE, fail, swap};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::window::{Present, Rect, operation};

/// Lo que guarda `SaveDC`. Los colores son píxeles.
#[derive(Clone)]
pub struct State {
    pub brush: u64,
    pub pen: u64,
    pub font: u64,
    /// Lo que deja dibujar el programa, sin contar el origen de coordenadas.
    pub clip: Option<Region>,
    pub text_color: u32,
    pub back_color: u32,
    pub brush_color: u32,
    pub pen_color: u32,
    pub transparent: bool,
    pub align: u32,
    pub rop: i32,
    pub fill_winding: bool,
    pub stretch: i32,
    pub viewport: Point,
    pub window: Point,
    pub brush_origin: Point,
    pub position: Point,
    pub extra: i32,
}

pub struct Context {
    /// La ventana, o cero si es de memoria.
    pub window: u64,
    screen: bool,
    pub bitmap: u64,
    /// Parte del mapa de bits en la que se dibuja.
    pub area: Rect,
    /// Lo que deja dibujar el sistema, dentro de `area` y respecto a ella.
    limit: Option<Rect>,
    pub state: State,
    saved: Vec<State>,
    /// Lo dibujado que la ventana aún no tiene, en el mapa de bits.
    changed: Rect,
    /// Pasar a la ventana cada imagen en cuanto se copia.
    immediate: bool,
}

impl Context {
    fn new() -> Self {
        Self {
            window: 0,
            screen: false,
            bitmap: DEFAULT_BITMAP,
            area: Rect::new(0, 0, 1, 1),
            limit: None,
            state: State {
                brush: stock_handle(0),
                pen: stock_handle(7),
                font: stock_handle(13),
                clip: None,
                text_color: 0,
                back_color: 0xFF_FFFF,
                brush_color: 0xFF_FFFF,
                pen_color: 0,
                transparent: false,
                align: 0,
                rop: 13,
                fill_winding: false,
                stretch: 1,
                viewport: Point::default(),
                window: Point::default(),
                brush_origin: Point::default(),
                position: Point::default(),
                extra: 0,
            },
            saved: Vec::new(),
            changed: Rect::default(),
            immediate: false,
        }
    }

    pub fn is_memory(&self) -> bool {
        self.window == 0 && !self.screen
    }

    /// De las coordenadas del programa a las del contexto.
    pub fn offset(&self) -> (i32, i32) {
        let (viewport, window) = (self.state.viewport, self.state.window);
        (viewport.x - window.x, viewport.y - window.y)
    }

    /// De las coordenadas del programa a las del mapa de bits.
    pub fn origin(&self) -> (i32, i32) {
        let (x, y) = self.offset();
        (x + self.area.left, y + self.area.top)
    }

    /// Dónde se puede dibujar, en el mapa de bits.
    pub fn visible(&self) -> Vec<Rect> {
        let mut whole = self.area;
        if let Some(limit) = &self.limit {
            whole = whole.intersect(&limit.offset(self.area.left, self.area.top));
        }
        let parts = match &self.state.clip {
            None => return Region::rectangle(whole).0,
            Some(clip) => clip.offset(self.area.left, self.area.top),
        };
        let parts = parts.0.iter().map(|part| part.intersect(&whole));
        parts.filter(|part| !part.is_empty()).collect()
    }

    pub fn select_clip(&mut self, clip: Option<Region>) -> i32 {
        let complexity = clip.as_ref().map_or(2, Region::complexity);
        self.state.clip = clip;
        complexity
    }

    pub fn mark(&mut self, area: &Rect) {
        if self.window != 0 {
            self.changed = self.changed.union(area);
        }
    }
}

/// Pasa al núcleo lo dibujado en un contexto.
fn present(context: u64) {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return;
    };
    let (window, bitmap) = (context.window, context.bitmap);
    let changed = core::mem::take(&mut context.changed);
    if window != 0 && !changed.is_empty() {
        send(&table, window, bitmap, changed);
    }
}

fn send(table: &objects::Table, window: u64, bitmap: u64, changed: Rect) {
    if let Some(bitmap) = table.bitmap(bitmap) {
        let request = Present {
            pixels: bitmap.pixels().cast(),
            width: bitmap.width as u32,
            height: bitmap.height as u32,
            changed,
        };
        let request = &raw const request as u64;
        // SAFETY: el mapa de bits existe mientras se tenga la tabla.
        unsafe { NtUserWindowControl(operation::PRESENT, window, request, 0, 0, 0) };
    }
}

/// Tras copiar una imagen: los juegos no avisan de otra forma de que han acabado.
pub fn image_copied(context: u64) {
    let immediate = table().context(context).is_some_and(|c| c.immediate);
    if immediate {
        present(context);
    }
}

// Propias de mi-os, para `user32`.

/// Contexto que dibuja en `area` del mapa de bits de una ventana.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosCreateWindowDC(
    window: u64,
    bitmap: u64,
    area: *const Rect,
    limit: *const Rect,
    immediate: Bool,
) -> u64 {
    let mut context = Context::new();
    context.window = window;
    context.bitmap = bitmap;
    context.area = unsafe { *area };
    context.limit = unsafe { limit.as_ref() }.copied();
    context.immediate = immediate != 0;
    table().add(Object::Context(Box::new(context)))
}

/// Cambia el mapa de bits, porque la ventana ha cambiado de tamaño.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosUpdateWindowDC(context: u64, bitmap: u64, area: *const Rect) {
    if let Some(context) = table().context(context) {
        context.bitmap = bitmap;
        context.area = unsafe { *area };
        context.changed = Rect::default();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn MiosPresent(context: u64) {
    present(context);
}

/// Contexto de toda la pantalla: sirve para preguntar, no para dibujar.
#[unsafe(no_mangle)]
pub extern "system" fn MiosCreateScreenDC(width: i32, height: i32) -> u64 {
    let mut context = Context::new();
    context.screen = true;
    context.bitmap = 0;
    context.area = Rect::new(0, 0, width, height);
    table().add(Object::Context(Box::new(context)))
}

#[unsafe(no_mangle)]
pub extern "system" fn MiosWindowOf(context: u64) -> u64 {
    table().context(context).map_or(0, |context| context.window)
}

#[unsafe(no_mangle)]
pub extern "system" fn GdiFlush() -> Bool {
    let mut table = table();
    let changed = |context: &mut Context| {
        let changed = core::mem::take(&mut context.changed);
        (context.window != 0 && !changed.is_empty()).then_some((
            context.window,
            context.bitmap,
            changed,
        ))
    };
    let pending: Vec<_> = table.contexts().filter_map(changed).collect();
    for (window, bitmap, changed) in pending {
        send(&table, window, bitmap, changed);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GdiSetBatchLimit(_: u32) -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GdiGetBatchLimit() -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateCompatibleDC(_: u64) -> u64 {
    table().add(Object::Context(Box::new(Context::new())))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDCW(_: u64, _: u64, _: u64, _: u64) -> u64 {
    let mut state = comun::window::InputState::default();
    let target = &raw mut state as u64;
    unsafe { NtUserWindowControl(operation::STATE, 0, target, 0, 0, 0) };
    MiosCreateScreenDC(state.width as i32, state.height as i32)
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteDC(context: u64) -> Bool {
    present(context);
    match objects::remove_context(context) {
        true => TRUE,
        false => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SaveDC(context: u64) -> i32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return 0;
    };
    context.saved.push(context.state.clone());
    context.saved.len() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn RestoreDC(context: u64, saved: i32) -> Bool {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return FALSE;
    };
    let count = context.saved.len() as i32;
    // Los negativos cuentan desde el último guardado.
    let index = if saved < 0 { count + saved } else { saved - 1 };
    if saved == 0 || !(0..count).contains(&index) {
        return FALSE;
    }
    context.state = context.saved[index as usize].clone();
    context.saved.truncate(index as usize);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDeviceCaps(context: u64, index: i32) -> i32 {
    const DPI: i32 = 96;
    let mut table = table();
    let Some(context) = table.context(context) else {
        return 0;
    };
    let mut state = comun::window::InputState::default();
    if context.screen {
        (state.width, state.height) = (context.area.right as u32, context.area.bottom as u32);
    } else {
        let target = &raw mut state as u64;
        // SAFETY: el destino es válido durante la llamada.
        unsafe { NtUserWindowControl(operation::STATE, 0, target, 0, 0, 0) };
    }
    let (width, height) = (state.width as i32, state.height as i32);
    match index {
        2 => 1,                       // TECHNOLOGY: pantalla
        4 => width * 254 / DPI / 10,  // HORZSIZE
        6 => height * 254 / DPI / 10, // VERTSIZE
        8 | 118 => width,             // HORZRES, DESKTOPHORZRES
        10 | 117 => height,           // VERTRES, DESKTOPVERTRES
        12 => 32,                     // BITSPIXEL
        14 => 1,                      // PLANES
        24 => -1,                     // NUMCOLORS
        38 => 0x7E99,                 // RASTERCAPS
        40 | 42 => 36,                // ASPECTX, ASPECTY
        44 => 51,                     // ASPECTXY
        88 | 90 => DPI,               // LOGPIXELSX, LOGPIXELSY
        116 => 60,                    // VREFRESH
        120 => 0xFF,                  // SHADEBLENDCAPS
        _ => 0,
    }
}

/// Funciones que cambian un dato del contexto y devuelven el anterior.
macro_rules! settings {
    ($($set:ident, $get:ident, $error:expr, $kind:ty: |$state:ident, $new:ident| $current:expr => $change:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $set(context: u64, $new: $kind) -> $kind {
            let mut table = table();
            let Some(context) = table.context(context) else {
                return $error;
            };
            let $state = &mut context.state;
            let old = $current;
            $change;
            old
        }

        #[unsafe(no_mangle)]
        pub extern "system" fn $get(context: u64) -> $kind {
            let mut table = table();
            let Some(context) = table.context(context) else {
                return $error;
            };
            let $state = &mut context.state;
            $current
        }
    )* };
}

const INVALID_COLOR: u32 = 0xFFFF_FFFF;

settings! {
    SetBkMode, GetBkMode, 0, i32: |state, new| 2 - state.transparent as i32
        => state.transparent = new == 1;
    SetBkColor, GetBkColor, INVALID_COLOR, u32: |state, new| swap(state.back_color)
        => state.back_color = swap(new);
    SetTextColor, GetTextColor, INVALID_COLOR, u32: |state, new| swap(state.text_color)
        => state.text_color = swap(new);
    SetDCBrushColor, GetDCBrushColor, INVALID_COLOR, u32: |state, new| swap(state.brush_color)
        => state.brush_color = swap(new);
    SetDCPenColor, GetDCPenColor, INVALID_COLOR, u32: |state, new| swap(state.pen_color)
        => state.pen_color = swap(new);
    SetTextAlign, GetTextAlign, INVALID_COLOR, u32: |state, new| state.align
        => state.align = new;
    SetROP2, GetROP2, 0, i32: |state, new| state.rop
        => if (1..=16).contains(&new) { state.rop = new };
    SetPolyFillMode, GetPolyFillMode, 0, i32: |state, new| 1 + state.fill_winding as i32
        => state.fill_winding = new == 2;
    SetStretchBltMode, GetStretchBltMode, 0, i32: |state, new| state.stretch
        => state.stretch = new;
    SetTextCharacterExtra, GetTextCharacterExtra, i32::MIN, i32: |state, new| state.extra
        => state.extra = new;
}

/// Funciones que mueven un punto del contexto y dan el anterior.
macro_rules! points {
    ($($set:ident, $get:ident, $offset:ident: $field:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $set(context: u64, x: i32, y: i32, old: *mut Point) -> Bool {
            unsafe { move_point(context, |state| &mut state.$field, |_| Point { x, y }, old) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $get(context: u64, point: *mut Point) -> Bool {
            unsafe { move_point(context, |state| &mut state.$field, |old| old, point) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $offset(context: u64, x: i32, y: i32, old: *mut Point) -> Bool {
            let moved = |old: Point| Point { x: old.x + x, y: old.y + y };
            unsafe { move_point(context, |state| &mut state.$field, moved, old) }
        }
    )* };
}

unsafe fn move_point(
    context: u64,
    field: impl Fn(&mut State) -> &mut Point,
    change: impl Fn(Point) -> Point,
    old: *mut Point,
) -> Bool {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let point = field(&mut context.state);
    if !old.is_null() {
        unsafe { *old = *point };
    }
    *point = change(*point);
    TRUE
}

points! {
    SetViewportOrgEx, GetViewportOrgEx, OffsetViewportOrgEx: viewport;
    SetWindowOrgEx, GetWindowOrgEx, OffsetWindowOrgEx: window;
    SetBrushOrgEx, GetBrushOrgEx, MiosOffsetBrushOrgEx: brush_origin;
    MoveToEx, GetCurrentPositionEx, MiosOffsetPositionEx: position;
}

const MM_TEXT: i32 = 1;

/// Solo se dibuja en píxeles.
#[unsafe(no_mangle)]
pub extern "system" fn SetMapMode(_: u64, mode: i32) -> i32 {
    if mode == MM_TEXT { MM_TEXT } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMapMode(_: u64) -> i32 {
    MM_TEXT
}

#[unsafe(no_mangle)]
pub extern "system" fn SetGraphicsMode(_: u64, mode: i32) -> i32 {
    const COMPATIBLE: i32 = 1;
    if mode == COMPATIBLE { COMPATIBLE } else { 0 }
}

/// Girar o escalar lo que se dibuja pide el modo avanzado.
#[unsafe(no_mangle)]
pub extern "system" fn SetWorldTransform(_: u64, _: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SetLayout(_: u64, _: u32) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetLayout(_: u64) -> u32 {
    0
}

/// Convierte puntos entre las coordenadas del programa y las del contexto.
unsafe fn convert(context: u64, points: *mut Point, count: i32, sign: i32) -> Bool {
    let Some((x, y)) = table().context(context).map(|context| context.offset()) else {
        return fail(INVALID_HANDLE);
    };
    for index in 0..count.max(0) as usize {
        let point = unsafe { &mut *points.add(index) };
        (point.x, point.y) = (point.x + x * sign, point.y + y * sign);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LPtoDP(context: u64, points: *mut Point, count: i32) -> Bool {
    unsafe { convert(context, points, count, 1) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DPtoLP(context: u64, points: *mut Point, count: i32) -> Bool {
    unsafe { convert(context, points, count, -1) }
}
