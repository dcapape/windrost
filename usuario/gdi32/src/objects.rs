//! Los objetos de GDI y sus identificadores.

use crate::bitmap::Bitmap;
use crate::context::Context;
use crate::region::Region;
use crate::text::{Font, LogFont};
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, TRUE, fail, swap};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::{Guard, Lock};

pub enum Object {
    Context(Box<Context>),
    Bitmap(Bitmap),
    Brush(Arc<Brush>),
    Pen(Pen),
    Font(Font),
    Region(Region),
}

#[derive(Clone)]
pub struct Brush {
    pub kind: BrushKind,
    style: u32,
    color: u32,
    hatch: u64,
}

#[derive(Clone)]
pub enum BrushKind {
    /// Un color, ya como píxel.
    Solid(u32),
    /// El que diga el contexto (`DC_BRUSH`).
    Context,
    Null,
    /// Líneas de un color; cada fila de ocho píxeles es un byte.
    Hatch(u32, [u8; 8]),
    Pattern {
        width: i32,
        height: i32,
        pixels: Vec<u32>,
        /// De un bit: usa los colores del contexto.
        mono: bool,
    },
}

#[derive(Clone, Copy)]
pub struct Pen {
    pub style: u32,
    pub width: i32,
    /// Como píxel. No vale si es la del contexto.
    pub color: u32,
    pub of_context: bool,
}

impl Pen {
    pub const NULL: u32 = 5;
    /// El borde de las figuras va por dentro.
    pub const INSIDE: u32 = 6;
}

pub struct Table {
    slots: Vec<(u16, Option<Object>)>,
}

static TABLE: Lock<Table> = Lock::new(Table { slots: Vec::new() });

const FIRST: u64 = 0x10;

/// Objetos que ya existen siempre, en el orden de `GetStockObject`.
mod stock {
    pub const DC_BRUSH: usize = 18;
    pub const DC_PEN: usize = 19;
    /// No está en la lista de Windows: el mapa de bits de un contexto nuevo.
    pub const BITMAP: usize = 20;
    pub const COUNT: usize = 21;
}

pub fn table() -> Guard<'static, Table> {
    let mut table = TABLE.lock();
    if table.slots.is_empty() {
        table.slots = (0..stock::COUNT).map(|i| (1, stock_object(i))).collect();
    }
    table
}

fn stock_object(index: usize) -> Option<Object> {
    let solid = |level: u32| Some(Object::Brush(Arc::new(Brush::solid(level * 0x01_0101))));
    let pen = |style, color, of_context| {
        Some(Object::Pen(Pen {
            style,
            width: 0,
            color,
            of_context,
        }))
    };
    match index {
        0 => solid(0xFF),
        1 => solid(0xC0),
        2 => solid(0x80),
        3 => solid(0x40),
        4 => solid(0),
        5 => Some(Object::Brush(Arc::new(Brush {
            kind: BrushKind::Null,
            style: 1,
            color: 0,
            hatch: 0,
        }))),
        6 => pen(0, 0xFF_FFFF, false),
        7 => pen(0, 0, false),
        8 => pen(Pen::NULL, 0, false),
        10 | 11 | 16 => Some(Object::Font(Font::new(LogFont::stock(-13, "Courier New")))),
        12..=14 | 17 => Some(Object::Font(Font::new(LogFont::stock(-12, "Segoe UI")))),
        stock::DC_BRUSH => Some(Object::Brush(Arc::new(Brush {
            kind: BrushKind::Context,
            ..Brush::solid(0xFF_FFFF)
        }))),
        stock::DC_PEN => pen(0, 0, true),
        stock::BITMAP => Bitmap::new(1, 1, 1).map(Object::Bitmap),
        _ => None,
    }
}

impl Brush {
    pub fn solid(color: u32) -> Self {
        Self {
            kind: BrushKind::Solid(swap(color)),
            style: 0,
            color,
            hatch: 0,
        }
    }
}

const fn handle_of(index: usize, generation: u16) -> u64 {
    (generation as u64) << 16 | (index as u64 + FIRST)
}

pub const fn stock_handle(index: usize) -> u64 {
    handle_of(index, 1)
}

pub const DEFAULT_BITMAP: u64 = stock_handle(stock::BITMAP);

impl Table {
    pub fn add(&mut self, object: Object) -> u64 {
        const MAXIMUM: usize = 0xF000;
        let free = self.slots.iter().skip(stock::COUNT);
        let free = free.enumerate().find(|(_, slot)| slot.1.is_none());
        let index = match free {
            Some((index, _)) => index + stock::COUNT,
            None if self.slots.len() >= MAXIMUM => return 0,
            None => {
                self.slots.push((1, None));
                self.slots.len() - 1
            }
        };
        self.slots[index].1 = Some(object);
        handle_of(index, self.slots[index].0)
    }

    fn index(&self, handle: u64) -> Option<usize> {
        let index = ((handle & 0xFFFF).checked_sub(FIRST)?) as usize;
        let slot = self.slots.get(index)?;
        // Hay programas que guardan los identificadores en 32 bits.
        (slot.0 as u64 == handle >> 16 & 0xFFFF).then_some(index)
    }

    pub fn get(&self, handle: u64) -> Option<&Object> {
        self.slots[self.index(handle)?].1.as_ref()
    }

    pub fn get_mut(&mut self, handle: u64) -> Option<&mut Object> {
        let index = self.index(handle)?;
        self.slots[index].1.as_mut()
    }

    fn remove(&mut self, handle: u64) -> Option<Object> {
        let index = self.index(handle)?;
        let slot = &mut self.slots[index];
        slot.0 = (slot.0 % 0x7FFE) + 1;
        slot.1.take()
    }

    pub fn context(&mut self, handle: u64) -> Option<&mut Context> {
        match self.get_mut(handle)? {
            Object::Context(context) => Some(context),
            _ => None,
        }
    }

    pub fn contexts(&mut self) -> impl Iterator<Item = &mut Context> {
        let objects = self.slots.iter_mut().filter_map(|slot| slot.1.as_mut());
        objects.filter_map(|object| match object {
            Object::Context(context) => Some(&mut **context),
            _ => None,
        })
    }

    pub fn bitmap(&self, handle: u64) -> Option<&Bitmap> {
        match self.get(handle)? {
            Object::Bitmap(bitmap) => Some(bitmap),
            _ => None,
        }
    }

    pub fn region(&self, handle: u64) -> Option<&Region> {
        match self.get(handle)? {
            Object::Region(region) => Some(region),
            _ => None,
        }
    }

    pub fn brush(&self, handle: u64) -> Option<Arc<Brush>> {
        match self.get(handle)? {
            Object::Brush(brush) => Some(brush.clone()),
            _ => None,
        }
    }

    pub fn pen(&self, handle: u64) -> Option<Pen> {
        match self.get(handle)? {
            Object::Pen(pen) => Some(*pen),
            _ => None,
        }
    }

    pub fn font(&self, handle: u64) -> Option<&Font> {
        match self.get(handle)? {
            Object::Font(font) => Some(font),
            _ => None,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetStockObject(index: i32) -> u64 {
    let index = index as usize;
    if index >= stock::BITMAP || matches!(index, 9 | 15) {
        return 0;
    }
    drop(table());
    stock_handle(index)
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteObject(handle: u64) -> Bool {
    let mut table = table();
    let Some(index) = table.index(handle) else {
        return FALSE;
    };
    if index < stock::COUNT {
        return TRUE; // los de siempre no se borran
    }
    let in_use = table.contexts().any(|context| context.bitmap == handle);
    match table.get(handle) {
        None => FALSE,
        Some(Object::Context(_)) => {
            drop(table);
            crate::context::DeleteDC(handle)
        }
        Some(Object::Bitmap(_)) if in_use => FALSE,
        Some(_) => {
            table.remove(handle);
            TRUE
        }
    }
}

/// Quita un contexto de la tabla.
pub fn remove_context(handle: u64) -> bool {
    let mut table = table();
    table.context(handle).is_some() && table.remove(handle).is_some()
}

#[unsafe(no_mangle)]
pub extern "system" fn SelectObject(context: u64, handle: u64) -> u64 {
    const REGION_ERROR: u64 = 0xFFFF_FFFF;
    let mut table = table();
    let kind = match table.get(handle) {
        None => {
            fail(INVALID_HANDLE);
            return 0;
        }
        Some(Object::Region(region)) => {
            let region = region.clone();
            return match table.context(context) {
                Some(context) => context.select_clip(Some(region)) as u64,
                None => REGION_ERROR,
            };
        }
        Some(object) => core::mem::discriminant(object),
    };
    let is = |sample: Option<&Object>| {
        sample.is_some_and(|sample| core::mem::discriminant(sample) == kind)
    };
    let is_bitmap = is(table.get(DEFAULT_BITMAP));
    let is_brush = is(table.get(stock_handle(0)));
    let is_pen = is(table.get(stock_handle(6)));
    let is_font = is(table.get(stock_handle(13)));
    if is_bitmap && handle != DEFAULT_BITMAP {
        // Un mapa de bits solo puede estar en un contexto.
        let in_use = table.contexts().any(|context| context.bitmap == handle);
        if in_use {
            return match table.context(context) {
                Some(context) if context.bitmap == handle => handle,
                _ => 0,
            };
        }
    }
    let size = table.bitmap(handle).map(|bitmap| bitmap.bounds());
    let Some(context) = table.context(context) else {
        fail(INVALID_HANDLE);
        return 0;
    };
    let selected = if is_bitmap {
        if !context.is_memory() {
            return 0;
        }
        context.area = size.unwrap_or_default();
        &mut context.bitmap
    } else if is_brush {
        &mut context.state.brush
    } else if is_pen {
        &mut context.state.pen
    } else if is_font {
        &mut context.state.font
    } else {
        return 0;
    };
    core::mem::replace(selected, handle)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentObject(context: u64, kind: u32) -> u64 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return 0;
    };
    match kind {
        1 => context.state.pen,
        2 => context.state.brush,
        6 => context.state.font,
        7 => context.bitmap,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetObjectType(handle: u64) -> u32 {
    match table().get(handle) {
        Some(Object::Pen(_)) => 1,
        Some(Object::Brush(_)) => 2,
        Some(Object::Context(context)) if context.is_memory() => 10,
        Some(Object::Context(_)) => 3,
        Some(Object::Font(_)) => 6,
        Some(Object::Bitmap(_)) => 7,
        Some(Object::Region(_)) => 8,
        None => 0,
    }
}

/// Copia lo que quepa de una estructura y devuelve cuántos bytes.
unsafe fn give<T>(value: &T, target: *mut u8, size: i32) -> i32 {
    let whole = size_of::<T>();
    if target.is_null() {
        return whole as i32;
    }
    let count = whole.min(size.max(0) as usize);
    unsafe { core::ptr::copy_nonoverlapping((&raw const *value).cast(), target, count) };
    count as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetObjectW(handle: u64, size: i32, target: *mut u8) -> i32 {
    #[repr(C)]
    struct LogBrush {
        style: u32,
        color: u32,
        hatch: u64,
    }
    #[repr(C)]
    struct LogPen {
        style: u32,
        width: i32,
        height: i32,
        color: u32,
    }
    let table = table();
    unsafe {
        match table.get(handle) {
            Some(Object::Bitmap(bitmap)) => bitmap.describe(target, size),
            Some(Object::Brush(brush)) => {
                let log = LogBrush {
                    style: brush.style,
                    color: brush.color,
                    hatch: brush.hatch,
                };
                give(&log, target, size)
            }
            Some(Object::Pen(pen)) => {
                let log = LogPen {
                    style: pen.style,
                    width: pen.width,
                    height: 0,
                    color: swap(pen.color),
                };
                give(&log, target, size)
            }
            Some(Object::Font(font)) => give(&font.log, target, size),
            _ => {
                fail(INVALID_HANDLE);
                0
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetObjectA(handle: u64, size: i32, target: *mut u8) -> i32 {
    if let Some(font) = table().font(handle) {
        return unsafe { give(&font.log.narrow(), target, size) };
    }
    unsafe { GetObjectW(handle, size, target) }
}

fn add_brush(brush: Brush) -> u64 {
    table().add(Object::Brush(Arc::new(brush)))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateSolidBrush(color: u32) -> u64 {
    add_brush(Brush::solid(color))
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateHatchBrush(hatch: i32, color: u32) -> u64 {
    const DOWN: [u8; 8] = [1, 2, 4, 8, 16, 32, 64, 128];
    const UP: [u8; 8] = [128, 64, 32, 16, 8, 4, 2, 1];
    let rows = match hatch {
        0 => [0, 0, 0, 0xFF, 0, 0, 0, 0],
        1 => [16; 8],
        2 => DOWN,
        3 => UP,
        4 => [16, 16, 16, 0xFF, 16, 16, 16, 16],
        5 => core::array::from_fn(|row| DOWN[row] | UP[row]),
        _ => return 0,
    };
    add_brush(Brush {
        kind: BrushKind::Hatch(swap(color), rows),
        style: 2,
        color,
        hatch: hatch as u64,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn CreatePatternBrush(bitmap: u64) -> u64 {
    let brush = match table().bitmap(bitmap) {
        Some(bitmap) => Brush {
            kind: BrushKind::Pattern {
                width: bitmap.width,
                height: bitmap.height,
                pixels: bitmap.read_all(),
                mono: bitmap.is_mono(),
            },
            style: 3,
            color: 0,
            hatch: 0,
        },
        None => return 0,
    };
    add_brush(brush)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateBrushIndirect(brush: *const (u32, u32, u64)) -> u64 {
    // La estructura es `{ estilo, color, trama }`, con ese mismo tamaño.
    let words = brush.cast::<u32>();
    let (style, color, hatch) = unsafe {
        (
            words.read_unaligned(),
            words.add(1).read_unaligned(),
            words.add(2).cast::<u64>().read_unaligned(),
        )
    };
    match style {
        0 => CreateSolidBrush(color),
        1 => stock_handle(5),
        2 => CreateHatchBrush(hatch as i32, color),
        3 => CreatePatternBrush(hatch),
        _ => fail(INVALID_PARAMETER) as u64,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CreatePen(style: i32, width: i32, color: u32) -> u64 {
    table().add(Object::Pen(Pen {
        style: style as u32 & 0xF,
        width: width.max(0),
        color: swap(color),
        of_context: false,
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePenIndirect(pen: *const [i32; 4]) -> u64 {
    let [style, width, _, color] = unsafe { pen.read_unaligned() };
    CreatePen(style, width, color as u32)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtCreatePen(
    style: u32,
    width: u32,
    brush: *const [u32; 2],
    _: u32,
    _: *const u32,
) -> u64 {
    let [_, color] = unsafe { brush.read_unaligned() };
    CreatePen((style & 0xF) as i32, width as i32, color)
}

#[unsafe(no_mangle)]
pub extern "system" fn UnrealizeObject(_: u64) -> Bool {
    TRUE
}
