//! GDI objects and their handles.

use crate::bitmap::Bitmap;
use crate::context::Context;
use crate::metafile::Metafile;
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
    Palette(Vec<u32>),
    Metafile(Metafile),
}

#[derive(Clone)]
pub struct Brush {
    pub kind: BrushKind,
    pub style: u32,
    pub color: u32,
    pub hatch: u64,
}

#[derive(Clone)]
pub enum BrushKind {
    /// A color, already as a pixel.
    Solid(u32),
    /// The one the context says (`DC_BRUSH`).
    Context,
    Null,
    /// Lines of one color; each row of eight pixels is a byte.
    Hatch(u32, [u8; 8]),
    Pattern {
        width: i32,
        height: i32,
        pixels: Vec<u32>,
        /// One-bit: it uses the colors of the context.
        mono: bool,
    },
}

#[derive(Clone, Copy, Default)]
pub struct Pen {
    pub style: u32,
    pub width: i32,
    /// As a pixel. It does not count if it is the one of the context.
    pub color: u32,
    pub of_context: bool,
    /// From `ExtCreatePen`, and whether its width is real (`PS_GEOMETRIC`).
    pub extended: bool,
    pub geometric: bool,
    pub cap: u8,
    pub join: u8,
    /// The dashes of `PS_USERSTYLE`.
    dashes: [u32; 16],
    count: u8,
    /// What the brush it was requested with is like.
    brush: (u32, u64),
}

impl Pen {
    pub const NULL: u32 = 5;
    /// The border of the shapes goes on the inside.
    pub const INSIDE: u32 = 6;
    const USER: u32 = 7;
    const ALTERNATE: u32 = 8;

    /// The dashes and gaps given by the program.
    pub fn own_dashes(&self) -> &[u32] {
        &self.dashes[..self.count as usize]
    }

    /// Those of a one-pixel line.
    pub fn thin_dashes(&self) -> &[u32] {
        match self.style {
            1 => &[18, 6],
            2 => &[3, 3],
            3 => &[9, 6, 3, 6],
            4 => &[9, 3, 3, 3, 3, 3],
            Self::USER => self.own_dashes(),
            Self::ALTERNATE => &[1, 1],
            _ => &[],
        }
    }

    /// The style as the program gave it.
    pub fn whole_style(&self) -> u32 {
        self.style
            | (self.cap as u32) << 8
            | (self.join as u32) << 12
            | (self.geometric as u32) << 16
    }

    pub fn brush(&self) -> (u32, u64) {
        self.brush
    }
}

pub struct Table {
    slots: Vec<(u16, Option<Object>)>,
}

static TABLE: Lock<Table> = Lock::new(Table { slots: Vec::new() });

const FIRST: u64 = 0x10;

/// Objects that always exist, in the order of `GetStockObject`.
mod stock {
    pub const DC_BRUSH: usize = 18;
    pub const DC_PEN: usize = 19;
    /// It is not in the Windows list: the bitmap of a new context.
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
            color,
            of_context,
            ..Pen::default()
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
        15 => Some(Object::Palette(crate::colors::STOCK.to_vec())),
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

/// The number of one of those that always exist.
pub fn stock_index(handle: u64) -> Option<usize> {
    (0..stock::BITMAP).find(|&index| stock_handle(index) == handle)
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
        // Some programs store handles in 32 bits.
        (slot.0 as u64 == handle >> 16 & 0xFFFF).then_some(index)
    }

    pub fn get(&self, handle: u64) -> Option<&Object> {
        self.slots[self.index(handle)?].1.as_ref()
    }

    pub fn get_mut(&mut self, handle: u64) -> Option<&mut Object> {
        let index = self.index(handle)?;
        self.slots[index].1.as_mut()
    }

    pub fn remove(&mut self, handle: u64) -> Option<Object> {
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
    if index >= stock::BITMAP || index == 9 {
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
        return TRUE; // stock ones are not deleted
    }
    let in_use = table.contexts().any(|context| context.bitmap == handle);
    match table.get(handle) {
        None => FALSE,
        Some(Object::Context(_)) => {
            drop(table);
            crate::context::DeleteDC(handle)
        }
        Some(Object::Bitmap(_)) if in_use => FALSE,
        // Metafiles have their own function.
        Some(Object::Metafile(_)) => FALSE,
        Some(_) => {
            for context in table.contexts() {
                if let Some(recorder) = &mut context.recorder {
                    recorder.forget(handle);
                }
            }
            table.remove(handle);
            TRUE
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumObjects(
    context: u64,
    kind: i32,
    told: Option<unsafe extern "system" fn(*mut u8, u64) -> i32>,
    data: u64,
) -> i32 {
    /// The usual colors, for which there are pens and brushes.
    const COLORS: [u32; 16] = [
        0x00_0000, 0x00_0080, 0x00_8000, 0x00_8080, 0x80_0000, 0x80_0080, 0x80_8000, 0xC0_C0C0,
        0x80_8080, 0x00_00FF, 0x00_FF00, 0x00_FFFF, 0xFF_0000, 0xFF_00FF, 0xFF_FF00, 0xFF_FFFF,
    ];
    let Some(told) = told.filter(|_| table().context(context).is_some()) else {
        return -1;
    };
    let mut result = 1;
    let kinds: &[u32] = match kind {
        1 => &[0, 1, 2, 3, 4], // OBJ_PEN: the styles
        2 => &[0],             // OBJ_BRUSH: lisos
        _ => return -1,
    };
    for color in COLORS {
        for &style in kinds {
            // SAFETY: the structures live until the function of the program returns.
            result = unsafe {
                let mut pen = [style, 0, 0, color];
                let hatch = 0;
                let mut brush = LogBrush {
                    style,
                    color,
                    hatch,
                };
                match kind {
                    1 => told(pen.as_mut_ptr().cast(), data),
                    _ => told((&raw mut brush).cast(), data),
                }
            };
            if result == 0 {
                return 0;
            }
        }
    }
    result
}

/// Removes a metafile, which is no longer valid.
pub fn take_metafile(handle: u64, enhanced: bool) -> Option<Metafile> {
    let mut table = table();
    match table.get(handle)? {
        Object::Metafile(metafile) if metafile.enhanced == enhanced => {}
        _ => return None,
    }
    match table.remove(handle)? {
        Object::Metafile(metafile) => Some(metafile),
        _ => None,
    }
}

/// Removes a context from the table.
pub fn remove_context(handle: u64) -> bool {
    let mut table = table();
    table.context(handle).is_some() && table.remove(handle).is_some()
}

#[unsafe(no_mangle)]
pub extern "system" fn SelectObject(context: u64, handle: u64) -> u64 {
    const REGION_ERROR: u64 = 0xFFFF_FFFF;
    crate::record::select(context, handle);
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
        // A bitmap can only be in one context.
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
        1 | 11 => context.state.pen,
        2 => context.state.brush,
        5 => context.state.palette,
        6 => context.state.font,
        7 => context.bitmap,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetObjectType(handle: u64) -> u32 {
    match table().get(handle) {
        Some(Object::Pen(pen)) if pen.extended => 11,
        Some(Object::Pen(_)) => 1,
        Some(Object::Brush(_)) => 2,
        Some(Object::Context(context)) if context.is_memory() => 10,
        Some(Object::Context(context)) if context.recorder.is_some() => {
            context.recorder.as_ref().map_or(0, |r| r.object_type())
        }
        Some(Object::Context(_)) => 3,
        Some(Object::Font(_)) => 6,
        Some(Object::Bitmap(_)) => 7,
        Some(Object::Region(_)) => 8,
        Some(Object::Palette(_)) => 5,
        Some(Object::Metafile(metafile)) => metafile.object_type(),
        None => 0,
    }
}

#[repr(C)]
struct LogBrush {
    style: u32,
    color: u32,
    hatch: u64,
}

/// Copies as much of a structure as fits and returns how many bytes.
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
            Some(Object::Palette(entries)) => give(&(entries.len() as u16), target, size),
            Some(Object::Pen(pen)) if pen.extended => {
                let log = ExtLogPen {
                    style: pen.whole_style(),
                    width: pen.width as u32,
                    brush_style: pen.brush.0,
                    color: swap(pen.color),
                    hatch: pen.brush.1,
                    count: pen.count as u32,
                };
                // The dashes go right after; there is always room for at least one.
                const FIXED: usize = core::mem::offset_of!(ExtLogPen, count) + 4;
                let whole = FIXED + 4 * pen.count.max(1) as usize;
                if target.is_null() {
                    return whole as i32;
                }
                if (size.max(0) as usize) < whole {
                    return 0;
                }
                (&raw const log)
                    .cast::<u8>()
                    .copy_to_nonoverlapping(target, FIXED);
                pen.dashes
                    .as_ptr()
                    .cast::<u8>()
                    .copy_to_nonoverlapping(target.add(FIXED), whole - FIXED);
                whole as i32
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
    // The structure is `{ style, color, hatch }`, with that same size.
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
        ..Pen::default()
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePenIndirect(pen: *const [i32; 4]) -> u64 {
    let [style, width, _, color] = unsafe { pen.read_unaligned() };
    CreatePen(style, width, color as u32)
}

/// `EXTLOGPEN`, without its dashes.
#[repr(C)]
struct ExtLogPen {
    style: u32,
    width: u32,
    brush_style: u32,
    color: u32,
    hatch: u64,
    count: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtCreatePen(
    style: u32,
    width: u32,
    brush: *const [u32; 4],
    count: u32,
    lengths: *const u32,
) -> u64 {
    let geometric = style & 0x1_0000 != 0;
    let kind = style & 0xF;
    let own = kind == Pen::USER;
    // SAFETY: it is a `LOGBRUSH`, which does not have to be aligned.
    let [brush_style, color, low, high] = unsafe { brush.read_unaligned() };
    let hatch = low as u64 | (high as u64) << 32;
    let dash_count = if own { count as usize } else { 0 };
    // Those without a real width are one pixel wide, and only they can be drawn as alternate dots.
    let is_wrong = (own && (lengths.is_null() || !(1..=16).contains(&count)))
        || (!own && count != 0)
        || (!geometric && width != 1)
        || (geometric && kind == Pen::ALTERNATE)
        || (!geometric && kind == Pen::INSIDE);
    if is_wrong {
        return fail(INVALID_PARAMETER) as u64;
    }
    let mut dashes = [0; 16];
    for (index, dash) in dashes.iter_mut().enumerate().take(dash_count) {
        // SAFETY: the caller guarantees that there are `count`.
        *dash = unsafe { lengths.add(index).read_unaligned() };
    }
    const HOLLOW: u32 = 1;
    table().add(Object::Pen(Pen {
        style: if brush_style == HOLLOW {
            Pen::NULL
        } else {
            kind
        },
        width: width.min(i32::MAX as u32) as i32,
        color: swap(color),
        of_context: false,
        extended: true,
        geometric,
        cap: (style >> 8 & 0xF) as u8,
        join: (style >> 12 & 0xF) as u8,
        dashes,
        count: dash_count as u8,
        brush: (brush_style, hatch),
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn UnrealizeObject(_: u64) -> Bool {
    TRUE
}
