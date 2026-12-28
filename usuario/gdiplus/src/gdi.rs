//! Lo que se le pide a GDI: leer y escribir los píxeles de sus contextos.

use crate::raster::Area;
use crate::{Failure, Result, WholeRect};
use core::ptr;

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: u64) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn CreateDIBSection(
        context: u64,
        information: *const Header,
        usage: u32,
        bits: *mut *mut u8,
        section: u64,
        offset: u32,
    ) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn BitBlt(
        target: u64,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: u64,
        source_x: i32,
        source_y: i32,
        operation: u32,
    ) -> i32;
    fn GetClipBox(context: u64, rect: *mut [i32; 4]) -> i32;
    fn GetDeviceCaps(context: u64, index: i32) -> i32;
    fn GetCurrentObject(context: u64, kind: u32) -> u64;
    fn GetObjectW(object: u64, size: i32, target: *mut u8) -> i32;
    fn GetDIBits(
        context: u64,
        bitmap: u64,
        start: u32,
        lines: u32,
        bits: *mut u8,
        information: *mut Header,
        usage: u32,
    ) -> i32;
    fn CreateRectRgn(left: i32, top: i32, right: i32, bottom: i32) -> u64;
    fn CombineRgn(target: u64, one: u64, other: u64, mode: i32) -> i32;
    fn GetRgnBox(region: u64, rect: *mut [i32; 4]) -> i32;
}

const SOURCE_COPY: u32 = 0xCC_0020;

/// `BITMAPINFOHEADER`.
#[repr(C)]
#[derive(Default)]
struct Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image_size: u32,
    density: [i32; 2],
    colors: [u32; 2],
}

impl Header {
    /// De 32 bits, con la primera fila arriba.
    fn new(width: i32, height: i32) -> Self {
        Self {
            size: size_of::<Self>() as u32,
            width,
            height: -height,
            planes: 1,
            bits: 32,
            ..Self::default()
        }
    }
}

/// Un mapa de bits de GDI de 32 bits, y dónde están sus píxeles.
pub fn bitmap(width: i32, height: i32) -> Result<(u64, *mut u8)> {
    let mut bits = ptr::null_mut();
    let header = Header::new(width, height);
    // SAFETY: los punteros valen durante la llamada.
    let bitmap = unsafe { CreateDIBSection(0, &header, 0, &mut bits, 0, 0) };
    match bitmap {
        0 => Err(Failure::Win32),
        _ => Ok((bitmap, bits)),
    }
}

/// Un contexto en memoria con su mapa de bits.
pub struct Canvas {
    pub context: u64,
    bitmap: u64,
    before: u64,
    pub bits: *mut u8,
    pub width: i32,
    pub height: i32,
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Result<Self> {
        let (bitmap, bits) = bitmap(width, height)?;
        // SAFETY: el mapa de bits es nuestro.
        unsafe {
            let context = CreateCompatibleDC(0);
            Ok(Self {
                context,
                bitmap,
                before: SelectObject(context, bitmap),
                bits,
                width,
                height,
            })
        }
    }

    /// Trae a su esquina un trozo de otro contexto.
    pub unsafe fn take(&self, context: u64, area: &Area) {
        let (width, height) = (area.width() as i32, area.bottom - area.top);
        unsafe {
            BitBlt(
                self.context,
                0,
                0,
                width,
                height,
                context,
                area.left,
                area.top,
                SOURCE_COPY,
            )
        };
    }

    /// Lo devuelve a su sitio.
    pub unsafe fn give_back(&self, context: u64, area: &Area) {
        let (width, height) = (area.width() as i32, area.bottom - area.top);
        unsafe {
            BitBlt(
                context,
                area.left,
                area.top,
                width,
                height,
                self.context,
                0,
                0,
                SOURCE_COPY,
            )
        };
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: todo se creó en `new`.
        unsafe {
            SelectObject(self.context, self.before);
            DeleteDC(self.context);
            DeleteObject(self.bitmap);
        }
    }
}

/// Lo que se puede tocar de un contexto.
pub unsafe fn limits(context: u64) -> Area {
    let mut rect = [0; 4];
    unsafe { GetClipBox(context, &mut rect) };
    let [left, top, right, bottom] = rect;
    Area {
        left,
        top,
        right,
        bottom,
    }
}

/// Puntos por pulgada.
pub unsafe fn density(context: u64) -> f32 {
    const ACROSS: i32 = 88;
    match unsafe { GetDeviceCaps(context, ACROSS) } {
        0 => 96.0,
        density => density as f32,
    }
}

/// `LOGFONTW`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LogicalFont {
    pub height: i32,
    pub width: i32,
    pub escapement: i32,
    pub orientation: i32,
    pub weight: i32,
    pub is_italic: u8,
    pub is_underlined: u8,
    pub is_struck: u8,
    pub charset: u8,
    pub precisions: [u8; 4],
    pub name: [u16; 32],
}

/// La letra que tiene puesta un contexto.
pub unsafe fn font(context: u64) -> Result<LogicalFont> {
    const FONT: u32 = 6;
    let mut font = core::mem::MaybeUninit::<LogicalFont>::zeroed();
    let size = size_of::<LogicalFont>() as i32;
    unsafe {
        let object = GetCurrentObject(context, FONT);
        match GetObjectW(object, size, font.as_mut_ptr().cast()) {
            0 => Err(Failure::InvalidParameter),
            _ => Ok(font.assume_init()),
        }
    }
}

/// Los píxeles de un mapa de bits de GDI: ancho, alto y colores.
pub unsafe fn pixels(bitmap: u64) -> Result<(i32, i32, alloc::vec::Vec<u32>)> {
    /// `BITMAP`.
    #[repr(C)]
    #[derive(Default)]
    struct Bitmap {
        kind: i32,
        width: i32,
        height: i32,
        stride: i32,
        planes: u16,
        bits: u16,
        data: u64,
    }
    let mut size = Bitmap::default();
    let length = size_of::<Bitmap>() as i32;
    unsafe {
        if GetObjectW(bitmap, length, (&raw mut size).cast()) == 0 || size.width <= 0 {
            return Err(Failure::InvalidParameter);
        }
        let (width, height) = (size.width, size.height.abs());
        let mut colors = crate::codec::room(width as usize * height as usize)?;
        let mut header = Header::new(width, height);
        let context = CreateCompatibleDC(0);
        let lines = GetDIBits(
            context,
            bitmap,
            0,
            height as u32,
            colors.as_mut_ptr().cast(),
            &mut header,
            0,
        );
        DeleteDC(context);
        match lines {
            0 => Err(Failure::Win32),
            _ => Ok((width, height, colors)),
        }
    }
}

/// Una zona de GDI hecha de rectángulos.
pub fn region(areas: impl Iterator<Item = Area>) -> Result<u64> {
    const OR: i32 = 2;
    // SAFETY: las zonas son nuestras.
    unsafe {
        let whole = CreateRectRgn(0, 0, 0, 0);
        if whole == 0 {
            return Err(Failure::Win32);
        }
        for area in areas {
            let part = CreateRectRgn(area.left, area.top, area.right, area.bottom);
            CombineRgn(whole, whole, part, OR);
            DeleteObject(part);
        }
        Ok(whole)
    }
}

pub unsafe fn rect_of_region(region: u64) -> Result<WholeRect> {
    const EMPTY: i32 = 1;
    const SIMPLE: i32 = 2;
    let mut rect = [0; 4];
    match unsafe { GetRgnBox(region, &mut rect) } {
        EMPTY | SIMPLE => {
            let [x, y, right, bottom] = rect;
            Ok(WholeRect {
                x,
                y,
                width: right - x,
                height: bottom - y,
            })
        }
        0 => Err(Failure::InvalidParameter),
        _ => Err(Failure::NotImplemented),
    }
}
