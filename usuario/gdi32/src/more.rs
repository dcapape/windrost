//! Lo que casi nadie pide: contextos de información, los límites de lo dibujado y otras
//! maneras de copiar imágenes.

use crate::bitmap::InfoHeader;
use crate::context::CreateDCW;
use crate::objects::{CreatePatternBrush, Object, table};
use crate::text::ExtTextOutW;
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, Point, TRUE, fail};
use comun::window::Rect;

const FAILED: i32 = -1;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateICW(a: u64, b: u64, c: u64, d: u64) -> u64 {
    unsafe { CreateDCW(a, b, c, d) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDCA(a: u64, b: u64, c: u64, d: u64) -> u64 {
    unsafe { CreateDCW(a, b, c, d) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateICA(a: u64, b: u64, c: u64, d: u64) -> u64 {
    unsafe { CreateDCW(a, b, c, d) }
}

/// Solo cambia algo en una impresora.
#[unsafe(no_mangle)]
pub extern "system" fn ResetDCW(_: u64, _: u64) -> u64 {
    fail(INVALID_HANDLE) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn ResetDCA(_: u64, _: u64) -> u64 {
    fail(INVALID_HANDLE) as u64
}

#[unsafe(no_mangle)]
pub extern "system" fn CancelDC(context: u64) -> Bool {
    match table().context(context) {
        Some(_) => TRUE,
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn StartDocA(context: u64, _document: u64) -> i32 {
    if table().context(context).is_none() {
        fail(INVALID_HANDLE);
    }
    FAILED
}

/// Solo sirve mientras se imprime.
#[unsafe(no_mangle)]
pub extern "system" fn SetAbortProc(_: u64, _: u64) -> i32 {
    FAILED
}

/// Peticiones al controlador. Cero es que no la conoce, y no conoce ninguna.
#[unsafe(no_mangle)]
pub extern "system" fn ExtEscape(_: u64, _: i32, _: i32, _: u64, _: i32, _: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn Escape(_: u64, _: i32, _: i32, _: u64, _: u64) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn DrawEscape(_: u64, _: i32, _: i32, _: u64) -> i32 {
    0
}

const DCB_RESET: u32 = 1;
const DCB_ACCUMULATE: u32 = 2;
const DCB_ENABLE: u32 = 4;
const DCB_DISABLE: u32 = 8;

/// Por dónde se ha dibujado desde la última vez.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBoundsRect(context: u64, target: *mut Rect, flags: u32) -> u32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return fail(INVALID_HANDLE) as u32;
    };
    let bounds = context.bounds;
    if !target.is_null() {
        let (x, y) = (context.area.left, context.area.top);
        // SAFETY: lo garantiza quien llama.
        unsafe { target.write_unaligned(context.back(&bounds.offset(x, y))) };
    }
    if flags & DCB_RESET != 0 {
        context.bounds = Rect::default();
    }
    if bounds.is_empty() {
        DCB_RESET
    } else {
        DCB_RESET | DCB_ACCUMULATE
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetBoundsRect(context: u64, area: *const Rect, flags: u32) -> u32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        return fail(INVALID_HANDLE) as u32;
    };
    let empty = context.bounds.is_empty();
    let before = if context.counts_bounds {
        DCB_ENABLE
    } else {
        DCB_DISABLE
    } | if empty {
        DCB_RESET
    } else {
        DCB_RESET | DCB_ACCUMULATE
    };
    if flags & DCB_RESET != 0 {
        context.bounds = Rect::default();
    }
    if flags & DCB_ACCUMULATE != 0 && !area.is_null() {
        // SAFETY: lo garantiza quien llama.
        let area = context.place_area(unsafe { &*area });
        let area = area.offset(-context.area.left, -context.area.top);
        context.bounds = context.bounds.union(&area);
    }
    if flags & DCB_ENABLE != 0 {
        context.counts_bounds = true;
    }
    if flags & DCB_DISABLE != 0 {
        context.counts_bounds = false;
    }
    before
}

/// Lo que se reparte entre los espacios de una línea.
#[unsafe(no_mangle)]
pub extern "system" fn SetTextJustification(context: u64, extra: i32, breaks: i32) -> Bool {
    crate::record::point(
        context,
        crate::record::SET_TEXT_JUSTIFICATION,
        extra,
        breaks,
    );
    match table().context(context) {
        Some(context) => {
            context.state.justified = (extra, breaks);
            TRUE
        }
        None => fail(INVALID_HANDLE),
    }
}

/// Qué fuentes de puntos valen. No hay ninguna, así que solo se guarda.
#[unsafe(no_mangle)]
pub extern "system" fn SetMapperFlags(context: u64, flags: u32) -> u32 {
    crate::record::number(context, crate::record::SET_MAPPER_FLAGS, flags);
    match table().context(context) {
        Some(context) => core::mem::replace(&mut context.state.mapper, flags),
        None => {
            fail(INVALID_HANDLE);
            u32::MAX
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAspectRatioFilterEx(context: u64, target: *mut Point) -> Bool {
    if table().context(context).is_none() || target.is_null() {
        return fail(INVALID_HANDLE);
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { target.write_unaligned(Point::default()) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetBitmapDimensionEx(
    bitmap: u64,
    x: i32,
    y: i32,
    old: *mut Point,
) -> Bool {
    let mut table = table();
    let Some(Object::Bitmap(bitmap)) = table.get_mut(bitmap) else {
        return fail(INVALID_HANDLE);
    };
    let before = core::mem::replace(&mut bitmap.dimension, Point { x, y });
    if !old.is_null() {
        // SAFETY: lo garantiza quien llama.
        unsafe { old.write_unaligned(before) };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetBitmapDimensionEx(bitmap: u64, target: *mut Point) -> Bool {
    match table().bitmap(bitmap) {
        Some(bitmap) if !target.is_null() => {
            // SAFETY: lo garantiza quien llama.
            unsafe { target.write_unaligned(bitmap.dimension) };
            TRUE
        }
        _ => fail(INVALID_HANDLE),
    }
}

/// Un pincel con la imagen de un DIB: la cabecera, los colores y los píxeles van seguidos.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDIBPatternBrushPt(info: *const InfoHeader, usage: u32) -> u64 {
    const FROM_PALETTE: u32 = 1;
    if info.is_null() || usage == FROM_PALETTE {
        return fail(INVALID_PARAMETER) as u64;
    }
    let bitmap = unsafe {
        let bits = info.cast::<u8>().add(crate::bitmap::bits_offset(info));
        crate::bitmap::bitmap_of(info, bits)
    };
    if bitmap == 0 {
        return fail(INVALID_PARAMETER) as u64;
    }
    let brush = CreatePatternBrush(bitmap);
    crate::objects::DeleteObject(bitmap);
    brush
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalLock(block: u64) -> *const u8;
    fn GlobalUnlock(block: u64) -> i32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDIBPatternBrush(block: u64, usage: u32) -> u64 {
    // SAFETY: si no es un bloque da nulo, y se comprueba.
    unsafe {
        let info = GlobalLock(block);
        let brush = CreateDIBPatternBrushPt(info.cast(), usage);
        if !info.is_null() {
            GlobalUnlock(block);
        }
        brush
    }
}

/// `POLYTEXTW`.
#[repr(C)]
pub struct PolyText {
    x: i32,
    y: i32,
    count: u32,
    text: *const u16,
    flags: u32,
    area: Rect,
    spacing: *const i32,
}

impl PolyText {
    /// Uno con el texto en bytes, que está en el mismo sitio.
    ///
    /// # Safety
    ///
    /// El texto tiene que ser de ese largo.
    pub unsafe fn narrow(&self) -> (&Self, &[u8]) {
        let bytes = match self.text.is_null() {
            true => &[][..],
            // SAFETY: lo garantiza quien llama.
            false => unsafe { core::slice::from_raw_parts(self.text.cast(), self.count as usize) },
        };
        (self, bytes)
    }

    /// El mismo con otro texto, que tiene que durar lo que se use.
    pub fn with(&self, text: &[u16], has_spacing: bool) -> Self {
        Self {
            count: text.len() as u32,
            text: text.as_ptr(),
            area: Rect { ..self.area },
            spacing: if has_spacing {
                self.spacing
            } else {
                core::ptr::null()
            },
            ..*self
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PolyTextOutW(context: u64, all: *const PolyText, count: i32) -> Bool {
    for index in 0..count.max(0) as usize {
        // SAFETY: quien llama garantiza que hay `count`.
        let done = unsafe {
            let one = &*all.add(index);
            ExtTextOutW(
                context,
                one.x,
                one.y,
                one.flags,
                &one.area,
                one.text,
                one.count,
                one.spacing,
            )
        };
        if done == FALSE {
            return FALSE;
        }
    }
    TRUE
}

/// Rellena desde un punto lo que tiene ese color, o hasta llegar a él.
#[unsafe(no_mangle)]
pub extern "system" fn ExtFloodFill(context: u64, x: i32, y: i32, color: u32, kind: u32) -> Bool {
    const SURFACE: u32 = 1;
    crate::record::flood(context, x, y, color, kind);
    let mut table = table();
    let Some(target) = table.context(context) else {
        return fail(INVALID_HANDLE);
    };
    let start = target.place(Point { x, y });
    let visible = crate::region::Region(target.visible());
    let (bounds, bitmap) = (visible.bounds(), target.bitmap);
    let wanted = crate::colors::pixel(color) & 0xFF_FFFF;
    let Some(surface) = table.bitmap(bitmap) else {
        return FALSE;
    };
    let inside = |x: i32, y: i32| {
        let is_same = surface.read(x, y) & 0xFF_FFFF == wanted;
        visible.contains(x, y) && is_same == (kind == SURFACE)
    };
    if !visible.contains(start.x, start.y) || !inside(start.x, start.y) {
        return FALSE;
    }
    // Por filas: de cada tramo se miran el de encima y el de debajo.
    let width = bounds.width() as usize;
    let mut done = alloc::vec![false; width * bounds.height() as usize];
    let at = |x: i32, y: i32| (y - bounds.top) as usize * width + (x - bounds.left) as usize;
    let mut areas = alloc::vec::Vec::new();
    let mut pending = alloc::vec![(start.x, start.y)];
    while let Some((x, y)) = pending.pop() {
        if done[at(x, y)] {
            continue;
        }
        let mut left = x;
        while left > bounds.left && inside(left - 1, y) && !done[at(left - 1, y)] {
            left -= 1;
        }
        let mut right = x + 1;
        while right < bounds.right && inside(right, y) && !done[at(right, y)] {
            right += 1;
        }
        done[at(left, y)..at(left, y) + (right - left) as usize].fill(true);
        areas.push(Rect::new(left, y, right, y + 1));
        for y in [y - 1, y + 1] {
            if !(bounds.top..bounds.bottom).contains(&y) {
                continue;
            }
            let mut before = false;
            for x in left..right {
                let here = !done[at(x, y)] && inside(x, y);
                if here && !before {
                    pending.push((x, y));
                }
                before = here;
            }
        }
    }
    const PATCOPY: u8 = 0xF0;
    crate::draw::fill(&mut table, context, &areas, PATCOPY)
}

#[unsafe(no_mangle)]
pub extern "system" fn FloodFill(context: u64, x: i32, y: i32, color: u32) -> Bool {
    ExtFloodFill(context, x, y, color, 0)
}

/// Datos del programa en un metarchivo. En otro contexto no hay dónde ponerlos.
#[unsafe(no_mangle)]
pub extern "system" fn GdiComment(context: u64, size: u32, data: *const u8) -> Bool {
    if data.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: quien llama garantiza el tamaño.
    let data = unsafe { core::slice::from_raw_parts(data, size as usize) };
    match crate::record::comment(context, data) {
        true => TRUE,
        false => fail(INVALID_HANDLE),
    }
}

/// Que nadie dibuja en una pantalla tapada: aquí no pasa.
#[unsafe(no_mangle)]
pub extern "system" fn D3DKMTCheckOcclusion(_: u64) -> u32 {
    0
}
