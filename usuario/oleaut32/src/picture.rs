//! Las imágenes como objeto (`IPicture`), que usan Visual Basic, los controles ActiveX y los
//! programas de MFC: se leen de un archivo (mapas de bits, JPEG, GIF, iconos, punteros y
//! metarchivos), se dibujan y se vuelven a guardar.

use crate::image::{self, Image};
use crate::object::{guid, method, release as drop_reference};
use crate::types::{file_bytes, write_file};
use crate::variant::{convert, follow, kind};
use crate::{E_INVALIDARG, S_OK, text};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering::*};

type Result<T> = core::result::Result<T, i32>;
type Slot = *const ();
type Pair = (i32, i32);

const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_POINTER: i32 = 0x8000_4003_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
/// Los errores de los controles, con los números de Visual Basic.
const FILE_NOT_FOUND: i32 = 0x800A_0035_u32 as i32;
const BAD_VALUE: i32 = 0x800A_017C_u32 as i32;
const NOT_A_PICTURE: i32 = 0x800A_01E1_u32 as i32;

#[repr(C)]
pub struct Point {
    x: i32,
    y: i32,
}

crate::lazy::lazy! { c"gdi32.dll":
    fn CreateDIBSection(
        context: u64, header: *const Header, usage: u32, bits: *mut *mut u32, section: u64,
        offset: u32
    ) -> u64;
    fn GetDIBits(
        context: u64, bitmap: u64, first: u32, count: u32, bits: *mut u32, header: *mut Header,
        usage: u32
    ) -> i32;
    fn CreateCompatibleDC(context: u64) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn GetObjectW(object: u64, size: i32, target: *mut Bitmap) -> i32;
    fn SetStretchBltMode(context: u64, mode: i32) -> i32;
    fn StretchBlt(
        target: u64, x: i32, y: i32, width: i32, height: i32, source: u64, from_x: i32,
        from_y: i32, from_width: i32, from_height: i32, how: u32
    ) -> i32;
    fn GdiAlphaBlend(
        target: u64, x: i32, y: i32, width: i32, height: i32, source: u64, from_x: i32,
        from_y: i32, from_width: i32, from_height: i32, how: u32
    ) -> i32;
    fn SaveDC(context: u64) -> i32;
    fn RestoreDC(context: u64, which: i32) -> i32;
    fn LPtoDP(context: u64, points: *mut Point, count: i32) -> i32;
    fn SetMapMode(context: u64, mode: i32) -> i32;
    fn SetViewportOrgEx(context: u64, x: i32, y: i32, old: *mut Point) -> i32;
    fn SetViewportExtEx(context: u64, x: i32, y: i32, old: *mut Point) -> i32;
    fn SetMetaFileBitsEx(size: u32, data: *const u8) -> u64;
    fn GetMetaFileBitsEx(metafile: u64, size: u32, target: *mut u8) -> u32;
    fn PlayMetaFile(context: u64, metafile: u64) -> i32;
    fn DeleteMetaFile(metafile: u64) -> i32;
    fn SetEnhMetaFileBits(size: u32, data: *const u8) -> u64;
    fn GetEnhMetaFileBits(metafile: u64, size: u32, target: *mut u8) -> u32;
    fn GetEnhMetaFileHeader(metafile: u64, size: u32, target: *mut [i32; 25]) -> u32;
    fn PlayEnhMetaFile(context: u64, metafile: u64, place: *const [i32; 4]) -> i32;
    fn DeleteEnhMetaFile(metafile: u64) -> i32;
}

crate::lazy::lazy! { c"user32.dll":
    fn GetDC(window: u64) -> u64;
    fn ReleaseDC(window: u64, context: u64) -> i32;
    fn GetDpiForSystem() -> u32;
    fn DrawIconEx(
        context: u64, x: i32, y: i32, icon: u64, width: i32, height: i32, step: u32, brush: u64,
        flags: u32
    ) -> i32;
    fn GetIconInfo(icon: u64, target: *mut IconInfo) -> i32;
    fn CreateIconIndirect(information: *const IconInfo) -> u64;
    fn DestroyIcon(icon: u64) -> i32;
    fn LookupIconIdFromDirectoryEx(
        directory: *const u8, is_icon: i32, width: i32, height: i32, flags: u32
    ) -> i32;
    fn CreateIconFromResourceEx(
        data: *const u8, size: u32, is_icon: i32, version: u32, width: i32, height: i32,
        flags: u32
    ) -> u64;
}

crate::lazy::lazy! { c"ole32.dll":
    fn CreateStreamOnHGlobal(memory: u64, owned: i32, target: *mut u64) -> i32;
}

crate::lazy::lazy! { c"shlwapi.dll":
    fn PathCreateFromUrlW(url: *const u16, path: *mut u16, size: *mut u32, flags: u32) -> i32;
}

/// `BITMAPINFOHEADER`, con sitio detrás para la lista de colores.
#[repr(C)]
pub struct Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    others: [u32; 6],
    colors: [u32; 256],
}

impl Header {
    fn new((width, height): Pair, bits: u16) -> Self {
        Self {
            size: 40,
            width,
            height,
            planes: 1,
            bits,
            others: [0; 6],
            colors: [0; 256],
        }
    }
}

/// `BITMAP`.
#[repr(C)]
#[derive(Default)]
pub struct Bitmap {
    kind: i32,
    width: i32,
    height: i32,
    stride: i32,
    planes: u16,
    bits: u16,
    data: u64,
}

/// `ICONINFO`.
#[repr(C)]
#[derive(Default)]
pub struct IconInfo {
    is_icon: i32,
    hot: [u32; 2],
    mask: u64,
    color: u64,
}

/// `PICTDESC`. Lo último solo lo usan los mapas de bits (su paleta) y los metarchivos (su
/// tamaño).
#[repr(C)]
pub struct Description {
    size: u32,
    kind: i32,
    handle: u64,
    more: u64,
}

mod shape {
    pub const UNKNOWN: i32 = -1;
    pub const NONE: i32 = 0;
    pub const BITMAP: i32 = 1;
    pub const METAFILE: i32 = 2;
    pub const ICON: i32 = 3;
    pub const NEW_METAFILE: i32 = 4;
}

struct Data {
    /// Uno de los de `shape`.
    kind: i32,
    handle: u64,
    palette: u64,
    /// El mismo mapa de bits con lo transparente, si hay algo.
    clear: u64,
    /// En puntos de la pantalla y en centésimas de milímetro.
    pixels: Pair,
    size: Pair,
    is_owned: bool,
    /// El archivo del que salió.
    original: Vec<u8>,
    keeps: bool,
    context: u64,
}

impl Drop for Data {
    fn drop(&mut self) {
        // SAFETY: nadie más las suelta: son de este objeto.
        unsafe {
            if self.clear != 0 {
                DeleteObject(self.clear);
            }
            if !self.is_owned || self.handle == 0 {
                return;
            }
            match self.kind {
                shape::BITMAP => {
                    DeleteObject(self.handle);
                    if self.palette != 0 {
                        DeleteObject(self.palette);
                    }
                }
                shape::METAFILE => drop(DeleteMetaFile(self.handle)),
                shape::ICON => drop(DestroyIcon(self.handle)),
                shape::NEW_METAFILE => drop(DeleteEnhMetaFile(self.handle)),
                _ => {}
            }
        }
    }
}

/// Centésimas de milímetro en una pulgada.
const INCH: i64 = 2540;

fn scaled(value: i32, by: i64, over: i64) -> i32 {
    let product = value as i64 * by;
    ((product.abs() + over / 2) / over * product.signum()) as i32
}

fn on_paper(pixels: Pair) -> Pair {
    // SAFETY: no lleva argumentos.
    let dots = unsafe { GetDpiForSystem() }.max(1) as i64;
    (scaled(pixels.0, INCH, dots), scaled(pixels.1, INCH, dots))
}

fn on_screen(size: Pair) -> Pair {
    // SAFETY: no lleva argumentos.
    let dots = unsafe { GetDpiForSystem() }.max(1) as i64;
    (scaled(size.0, dots, INCH), scaled(size.1, dots, INCH))
}

/// Un mapa de bits con esos puntos, de arriba abajo: sus colores o, con ocho bits o menos, el
/// lugar de cada uno en la lista.
fn bitmap(size: Pair, bits: u16, known: &[u32], colors: impl Iterator<Item = u32>) -> Result<u64> {
    let mut header = Header::new(size, bits);
    for (target, color) in header.colors.iter_mut().zip(known) {
        *target = color & 0xFF_FFFF;
    }
    let mut data: *mut u32 = null_mut();
    // SAFETY: la cabecera es buena, y se escribe dentro de lo que se acaba de reservar.
    unsafe {
        let made = CreateDIBSection(0, &header, 0, &mut data, 0, 0);
        if made == 0 || data.is_null() {
            return Err(crate::E_OUTOFMEMORY);
        }
        let deep = bits as usize;
        let stride = (size.0 as usize * deep).div_ceil(32) * 4;
        for (at, color) in colors.enumerate() {
            let (x, y) = (at % size.0 as usize, at / size.0 as usize);
            let row = (size.1 as usize - 1 - y) * stride;
            let place = data.cast::<u8>().add(row + x * deep / 8);
            if deep >= 8 {
                place.copy_from_nonoverlapping(color.to_le_bytes().as_ptr(), deep / 8);
            } else {
                // Lo reservado está a cero.
                *place |= (color as u8) << (8 - deep - x * deep % 8);
            }
        }
        Ok(made)
    }
}

/// Los puntos de un mapa de bits, de abajo arriba, en filas de múltiplos de cuatro bytes.
/// Con ocho bits o menos, detrás va la lista de colores.
fn bits_of(handle: u64, size: Pair, bits: u16) -> Result<(Vec<u8>, Vec<u8>)> {
    let stride = (size.0 as usize * bits as usize).div_ceil(32);
    let mut data = alloc::vec![0_u32; stride * size.1 as usize];
    let mut header = Header::new(size, bits);
    // SAFETY: cabe lo que se pide.
    let lines = unsafe {
        let screen = GetDC(0);
        let bits = data.as_mut_ptr();
        let lines = GetDIBits(screen, handle, 0, size.1 as u32, bits, &mut header, 0);
        ReleaseDC(0, screen);
        lines
    };
    match lines {
        0 => Err(E_FAIL),
        _ => {
            let known = if bits <= 8 { 1 << bits } else { 0 };
            let bytes = |all: &[u32]| all.iter().copied().flat_map(u32::to_le_bytes).collect();
            Ok((bytes(&data), bytes(&header.colors[..known])))
        }
    }
}

fn size_of_bitmap(handle: u64) -> Result<Pair> {
    look_of(handle).map(|found| (found.width, found.height))
}

fn look_of(handle: u64) -> Result<Bitmap> {
    let mut found = Bitmap::default();
    // SAFETY: cabe lo que se pide.
    match unsafe { GetObjectW(handle, size_of::<Bitmap>() as i32, &mut found) } {
        0 => Err(E_INVALIDARG),
        _ => Ok(found),
    }
}

/// Lo que hay en un icono. Sus dos mapas de bits se quedan en `use_it`.
fn with_icon<T>(icon: u64, use_it: impl FnOnce(&IconInfo, Pair) -> Result<T>) -> Result<T> {
    let mut found = IconInfo::default();
    // SAFETY: los dos mapas de bits son copias para quien llama.
    unsafe {
        if GetIconInfo(icon, &mut found) == 0 {
            return Err(E_INVALIDARG);
        }
        let size = match found.color {
            // La máscara lleva las dos partes, una encima de otra.
            0 => size_of_bitmap(found.mask).map(|size| (size.0, size.1 / 2)),
            color => size_of_bitmap(color),
        };
        let result = size.and_then(|size| use_it(&found, size));
        DeleteObject(found.mask);
        if found.color != 0 {
            DeleteObject(found.color);
        }
        result
    }
}

fn half(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// La marca que llevan delante los metarchivos con su tamaño.
const PLACEABLE: u32 = 0x9AC6_CDD7;
const PLACEABLE_SIZE: usize = 22;

/// Qué se quiere de un archivo con varias imágenes.
#[derive(Clone, Copy, Default)]
struct Wanted {
    width: u32,
    height: u32,
    flags: u32,
}

impl Data {
    fn new(kind: i32, handle: u64, pixels: Pair) -> Self {
        Self {
            kind,
            handle,
            palette: 0,
            clear: 0,
            pixels,
            size: on_paper(pixels),
            is_owned: true,
            original: Vec::new(),
            keeps: false,
            context: 0,
        }
    }

    unsafe fn from_handle(given: &Description, is_owned: bool) -> Result<Self> {
        let handle = given.handle;
        let mut data = match given.kind {
            shape::NONE => Self::new(shape::NONE, 0, (0, 0)),
            shape::BITMAP => Self::new(given.kind, handle, size_of_bitmap(handle)?),
            shape::ICON => Self::new(given.kind, handle, with_icon(handle, |_, size| Ok(size))?),
            shape::METAFILE => {
                let size = (given.more as i32, (given.more >> 32) as i32);
                Self::metafile(given.kind, handle, size)
            }
            shape::NEW_METAFILE => Self::metafile(given.kind, handle, frame(handle)?),
            _ => return Err(E_INVALIDARG),
        };
        if given.kind == shape::BITMAP {
            data.palette = given.more;
        }
        data.is_owned = is_owned;
        Ok(data)
    }

    fn metafile(kind: i32, handle: u64, size: Pair) -> Self {
        let mut data = Self::new(kind, handle, on_screen(size));
        data.size = size;
        data
    }

    fn read(file: &[u8], wanted: Wanted) -> Result<Self> {
        let mut data = if let Some(image) = image::decode(file) {
            Self::from_image(&image)?
        } else if file.starts_with(b"BM") {
            return Err(E_INVALIDARG);
        } else if let [0, 0, 1 | 2, 0, ..] = file {
            Self::read_icon(file, wanted).ok_or(NOT_A_PICTURE)?
        } else {
            Self::read_metafile(file).ok_or(NOT_A_PICTURE)?
        };
        data.original = file.to_vec();
        data.keeps = true;
        Ok(data)
    }

    fn from_image(image: &Image) -> Result<Self> {
        let size = (image.width as i32, image.height as i32);
        let colors = || image.colors.iter().copied();
        let handle = match &image.palette {
            Some(palette) => {
                let indexes = palette.indexes.iter().map(|&index| index as u32);
                bitmap(size, palette.bits, &palette.colors, indexes)?
            }
            None => bitmap(size, 24, &[], colors())?,
        };
        let mut data = Self::new(shape::BITMAP, handle, size);
        if colors().any(|color| color >> 24 == 0) {
            // De lo transparente no puede quedar nada en los colores.
            let shown = colors().map(|color| if color >> 24 == 0 { 0 } else { color });
            data.clear = bitmap(size, 32, &[], shown)?;
        }
        Ok(data)
    }

    /// Un archivo de iconos o de punteros: se queda con el más parecido a lo que se quiere.
    fn read_icon(file: &[u8], wanted: Wanted) -> Option<Self> {
        const ENTRY: usize = 16;
        const VERSION: u32 = 0x3_0000;
        const ONE_COLOR: u32 = 1;
        let is_icon = file[2] == 1;
        let count = half(file, 4)? as usize;
        let entries = file.get(6..6 + count * ENTRY)?.as_chunks::<ENTRY>().0;
        // La lista como va en los recursos de un programa.
        let mut directory = file[..6].to_vec();
        for (index, entry) in entries.iter().enumerate() {
            match is_icon {
                true => directory.extend_from_slice(&entry[..12]),
                // De los punteros van el tamaño, los planos y los bits.
                false => {
                    let start = word(entry, 12)? as usize;
                    let bits = half(file, start + 14)
                        .filter(|bits| *bits <= 32)
                        .unwrap_or(32);
                    let (width, height) = (entry[0] as u16, entry[1] as u16 * 2);
                    for part in [width, height, 1, bits] {
                        directory.extend_from_slice(&part.to_le_bytes());
                    }
                    directory.extend_from_slice(&entry[8..12]);
                }
            }
            directory.extend_from_slice(&(index as u16 + 1).to_le_bytes());
        }
        let (width, height) = (wanted.width as i32, wanted.height as i32);
        let flags = wanted.flags & ONE_COLOR;
        // SAFETY: la lista está bien hecha.
        let found = unsafe {
            let list = directory.as_ptr();
            LookupIconIdFromDirectoryEx(list, is_icon as i32, width, height, flags)
        };
        let entry = entries.get(usize::try_from(found).ok()?.checked_sub(1)?)?;
        let (size, start) = (word(entry, 8)? as usize, word(entry, 12)? as usize);
        let mut body = Vec::new();
        if !is_icon {
            // Delante, el punto que señala.
            body.extend_from_slice(&entry[4..8]);
        }
        body.extend_from_slice(file.get(start..start.checked_add(size)?)?);
        // SAFETY: son los datos de esa imagen.
        let icon = unsafe {
            let (data, size) = (body.as_ptr(), body.len() as u32);
            CreateIconFromResourceEx(data, size, is_icon as i32, VERSION, 0, 0, 0)
        };
        let size = (icon != 0).then(|| with_icon(icon, |_, size| Ok(size)).ok())??;
        Some(Self::new(shape::ICON, icon, size))
    }

    fn read_metafile(file: &[u8]) -> Option<Self> {
        const NEW_MARK: u32 = u32::from_le_bytes(*b" EMF");
        if word(file, 0)? == PLACEABLE {
            let edge = |at| Some(half(file, at)? as i16 as i32);
            let inch = half(file, 14)?.max(1) as i64;
            let width = scaled(edge(10)? - edge(6)?, INCH, inch);
            let height = scaled(edge(12)? - edge(8)?, INCH, inch);
            let body = file.get(PLACEABLE_SIZE..)?;
            // SAFETY: el tamaño es el de los datos.
            let handle = unsafe { SetMetaFileBitsEx(body.len() as u32, body.as_ptr()) };
            let size = (width.abs(), height.abs());
            return (handle != 0).then(|| Self::metafile(shape::METAFILE, handle, size));
        }
        if word(file, 40)? != NEW_MARK {
            return None;
        }
        // SAFETY: el tamaño es el de los datos.
        let handle = unsafe { SetEnhMetaFileBits(file.len() as u32, file.as_ptr()) };
        let size = (handle != 0).then(|| frame(handle).ok())??;
        Some(Self::metafile(shape::NEW_METAFILE, handle, size))
    }

    /// El archivo del que salió u otro que se lea igual.
    fn original(&self) -> Result<Vec<u8>> {
        match self.original.is_empty() {
            true => self.file(),
            false => Ok(self.original.clone()),
        }
    }

    /// Un archivo con ella. Los JPEG y los GIF se guardan como mapas de bits.
    fn file(&self) -> Result<Vec<u8>> {
        if self.kind != shape::BITMAP && !self.original.is_empty() {
            return Ok(self.original.clone());
        }
        match self.kind {
            shape::BITMAP => {
                const HEADERS: u32 = 54;
                let depth = match look_of(self.handle)?.bits {
                    bits @ (1 | 4 | 8) => bits,
                    _ => 24,
                };
                let (bits, known) = bits_of(self.handle, self.pixels, depth)?;
                let mut file = b"BM".to_vec();
                let start = HEADERS + known.len() as u32;
                let size = start + bits.len() as u32;
                [size, 0, start]
                    .iter()
                    .for_each(|part| file.extend(part.to_le_bytes()));
                file.extend(dib_header(self.pixels, depth, bits.len()));
                file.extend(known);
                file.extend(bits);
                Ok(file)
            }
            shape::ICON => with_icon(self.handle, icon_file),
            shape::METAFILE => {
                const TWIPS: u16 = 1440;
                let mut file = PLACEABLE.to_le_bytes().to_vec();
                let side = |size| scaled(size, TWIPS as i64, INCH) as u16;
                let (width, height) = (side(self.size.0), side(self.size.1));
                for part in [0, 0, 0, width, height, TWIPS, 0, 0] {
                    file.extend_from_slice(&part.to_le_bytes());
                }
                let sum = file.as_chunks::<2>().0.iter();
                let sum = sum.fold(0, |sum, &pair| sum ^ u16::from_le_bytes(pair));
                file.extend(sum.to_le_bytes());
                file.extend(bytes(|size, to| unsafe {
                    GetMetaFileBitsEx(self.handle, size, to)
                }));
                Ok(file)
            }
            shape::NEW_METAFILE => Ok(bytes(|size, to| unsafe {
                GetEnhMetaFileBits(self.handle, size, to)
            })),
            _ => Ok(Vec::new()),
        }
    }

    fn attributes(&self) -> u32 {
        const SCALABLE: u32 = 1;
        const TRANSPARENT: u32 = 2;
        match self.kind {
            shape::BITMAP if self.clear == 0 => 0,
            shape::BITMAP | shape::ICON => TRANSPARENT,
            shape::METAFILE | shape::NEW_METAFILE => SCALABLE | TRANSPARENT,
            _ => 0,
        }
    }

    /// Dibuja en `place` la parte `from`, que va en centésimas de milímetro y cuenta el alto
    /// desde abajo.
    unsafe fn draw(&self, context: u64, place: [i32; 4], from: [i32; 4]) -> Result<()> {
        const COPY: u32 = 0xCC_0020;
        const BLEND: u32 = 0x01FF_0000;
        const COLOR_ON_COLOR: i32 = 3;
        const NORMAL: u32 = 3;
        const ANISOTROPIC: i32 = 8;
        let [x, y, width, height] = place;
        if width == 0 || height == 0 || from[2] == 0 || from[3] == 0 {
            return Err(BAD_VALUE);
        }
        // SAFETY: lo garantiza quien llama: es un contexto donde se puede dibujar.
        let done = unsafe {
            match self.kind {
                shape::BITMAP => {
                    let across = |value| scaled(value, self.pixels.0 as i64, self.size.0 as i64);
                    let down = |value| scaled(value, self.pixels.1 as i64, self.size.1 as i64);
                    let (left, top) = (across(from[0]), self.pixels.1 - down(from[1]));
                    let (wide, high) = (across(from[2]), -down(from[3]));
                    let source = CreateCompatibleDC(context);
                    let shown = if self.clear != 0 {
                        self.clear
                    } else {
                        self.handle
                    };
                    // Uno que ya está en otro contexto se dibuja desde él.
                    let old = SelectObject(source, shown);
                    let used = if old == 0 { self.context } else { source };
                    let is_plain = width > 0 && height > 0 && wide > 0 && high > 0;
                    let done = if self.clear != 0 && is_plain {
                        GdiAlphaBlend(
                            context, x, y, width, height, used, left, top, wide, high, BLEND,
                        )
                    } else {
                        let mode = SetStretchBltMode(context, COLOR_ON_COLOR);
                        let done = StretchBlt(
                            context, x, y, width, height, used, left, top, wide, high, COPY,
                        );
                        SetStretchBltMode(context, mode);
                        done
                    };
                    SelectObject(source, old);
                    DeleteDC(source);
                    done
                }
                shape::ICON => DrawIconEx(context, x, y, self.handle, width, height, 0, 0, NORMAL),
                shape::METAFILE => {
                    let mut corners = [
                        Point { x, y },
                        Point {
                            x: x + width,
                            y: y + height,
                        },
                    ];
                    SaveDC(context);
                    LPtoDP(context, corners.as_mut_ptr(), 2);
                    let [first, last] = corners;
                    SetMapMode(context, ANISOTROPIC);
                    SetViewportOrgEx(context, first.x, first.y, null_mut());
                    let (wide, high) = (last.x - first.x, last.y - first.y);
                    SetViewportExtEx(context, wide, high, null_mut());
                    let done = PlayMetaFile(context, self.handle);
                    RestoreDC(context, -1);
                    done
                }
                shape::NEW_METAFILE => {
                    PlayEnhMetaFile(context, self.handle, &[x, y, x + width, y + height])
                }
                _ => 1,
            }
        };
        if done != 0 { Ok(()) } else { Err(E_FAIL) }
    }
}

/// Lo que ocupa un metarchivo moderno, que ya lo dice en centésimas de milímetro.
fn frame(metafile: u64) -> Result<Pair> {
    let mut header = [0; 25];
    // SAFETY: cabe lo que se pide.
    match unsafe { GetEnhMetaFileHeader(metafile, 100, &mut header) } {
        0 => Err(E_INVALIDARG),
        _ => Ok((header[8] - header[6], header[9] - header[7])),
    }
}

/// Los datos de algo que primero dice cuántos son.
fn bytes(get: impl Fn(u32, *mut u8) -> u32) -> Vec<u8> {
    let size = get(0, null_mut());
    let mut data = alloc::vec![0; size as usize];
    get(size, data.as_mut_ptr());
    data
}

fn dib_header(size: Pair, bits: u16, bytes: usize) -> Vec<u8> {
    let mut header = Vec::new();
    let depth = 1 | (bits as u32) << 16;
    for part in [
        40,
        size.0 as u32,
        size.1 as u32,
        depth,
        0,
        bytes as u32,
        0,
        0,
        0,
        0,
    ] {
        header.extend(part.to_le_bytes());
    }
    header
}

/// Un archivo con ese icono o puntero.
fn icon_file(icon: &IconInfo, size: Pair) -> Result<Vec<u8>> {
    const START: u32 = 22;
    let (color, bits) = if icon.color != 0 {
        (icon.color, 32)
    } else {
        (icon.mask, 1)
    };
    let mut body = Vec::new();
    match icon.color {
        // Las dos partes ya van juntas, con la máscara arriba.
        0 => {
            let both = (size.0, size.1 * 2);
            body.extend(dib_header(both, bits, 0));
            body.extend([0, 0, 0, 0, 255, 255, 255, 0]);
            body.extend(bits_of(color, both, bits)?.0);
        }
        _ => {
            body.extend(dib_header((size.0, size.1 * 2), bits, 0));
            body.extend(bits_of(color, size, bits)?.0);
            body.extend(bits_of(icon.mask, size, 1)?.0);
        }
    }
    let is_icon = icon.is_icon != 0;
    let mut file = Vec::from([0, 0, if is_icon { 1 } else { 2 }, 0, 1, 0]);
    file.extend([size.0 as u8, size.1 as u8, 0, 0]);
    let more = if is_icon {
        [1, bits]
    } else {
        icon.hot.map(|side| side as u16)
    };
    more.iter().for_each(|part| file.extend(part.to_le_bytes()));
    [body.len() as u32, START]
        .iter()
        .for_each(|part| file.extend(part.to_le_bytes()));
    file.extend(body);
    Ok(file)
}

// --- El objeto ---

#[repr(C)]
struct Picture {
    tables: [*const Slot; 4],
    references: AtomicU32,
    data: Lock<Data>,
}

const DISPATCH: u128 = 0x00020400_0000_0000_C000_000000000046;
const PERSIST: u128 = 0x0000010C_0000_0000_C000_000000000046;
const PERSIST_STREAM: u128 = 0x00000109_0000_0000_C000_000000000046;
const PICTURE: u128 = 0x7BF80980_BF32_101A_8BBB_00AA00300CAB;
const WIDE_PICTURE: u128 = 0xF5185DD8_2012_4B0B_AAD9_F052C6BD482B;
const NAMED_PICTURE: u128 = 0x7BF80981_BF32_101A_8BBB_00AA00300CAB;
/// `CLSID_StdPicture`, con sus bytes en el orden de la memoria.
const CLASS: [u8; 16] = [
    0x04, 0x52, 0xE3, 0x0B, 0x91, 0x8F, 0xCE, 0x11, 0x9D, 0xE3, 0, 0xAA, 0, 0x4B, 0xB8, 0x51,
];

#[repr(transparent)]
struct Slots<const N: usize>([Slot; N]);

// SAFETY: son direcciones de funciones, que no cambian.
unsafe impl<const N: usize> Sync for Slots<N> {}

/// Las dos primeras solo cambian en si caben 32 o 64 bits en los identificadores.
const fn own<const TABLE: usize, Own: Handle>() -> Slots<17> {
    Slots([
        query::<TABLE> as Slot,
        add::<TABLE> as Slot,
        release::<TABLE> as Slot,
        get_handle::<TABLE, Own> as Slot,
        get_palette::<TABLE, Own> as Slot,
        get_type::<TABLE> as Slot,
        get_size::<TABLE, 0> as Slot,
        get_size::<TABLE, 1> as Slot,
        render::<TABLE> as Slot,
        set_palette::<TABLE, Own> as Slot,
        get_context::<TABLE> as Slot,
        select::<TABLE, Own> as Slot,
        get_keeps::<TABLE> as Slot,
        put_keeps::<TABLE> as Slot,
        changed::<TABLE> as Slot,
        save_file::<TABLE> as Slot,
        get_attributes::<TABLE> as Slot,
    ])
}

static OWN: Slots<17> = own::<0, u32>();
static WIDE: Slots<17> = own::<1, u64>();

static NAMED: Slots<7> = Slots([
    query::<2> as Slot,
    add::<2> as Slot,
    release::<2> as Slot,
    type_count as Slot,
    type_information as Slot,
    names as Slot,
    invoke as Slot,
]);

static STORED: Slots<8> = Slots([
    query::<3> as Slot,
    add::<3> as Slot,
    release::<3> as Slot,
    class_id as Slot,
    is_changed as Slot,
    load as Slot,
    save as Slot,
    most_size as Slot,
]);

const STEP: u64 = size_of::<u64>() as u64;

unsafe fn at<'a, const TABLE: usize>(this: u64) -> &'a Picture {
    // SAFETY: lo garantiza quien llama.
    unsafe { &*((this - TABLE as u64 * STEP) as *const Picture) }
}

fn create(data: Data) -> u64 {
    Box::into_raw(Box::new(Picture {
        tables: [
            OWN.0.as_ptr(),
            WIDE.0.as_ptr(),
            NAMED.0.as_ptr(),
            STORED.0.as_ptr(),
        ],
        references: AtomicU32::new(1),
        data: Lock::new(data),
    })) as u64
}

unsafe extern "system" fn query<const TABLE: usize>(
    this: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if id.is_null() || target.is_null() {
        return E_POINTER;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let table = match guid(id) {
            crate::object::UNKNOWN | PICTURE => 0,
            WIDE_PICTURE => 1,
            DISPATCH | NAMED_PICTURE => 2,
            PERSIST | PERSIST_STREAM => 3,
            _ => {
                *target = 0;
                return E_NOINTERFACE;
            }
        };
        *target = this - TABLE as u64 * STEP + table * STEP;
        add::<TABLE>(this);
    }
    S_OK
}

unsafe extern "system" fn add<const TABLE: usize>(this: u64) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { at::<TABLE>(this) }
        .references
        .fetch_add(1, Relaxed)
        + 1
}

unsafe extern "system" fn release<const TABLE: usize>(this: u64) -> u32 {
    // SAFETY: lo garantiza quien llama.
    let left = unsafe { at::<TABLE>(this) }.references.fetch_sub(1, AcqRel) - 1;
    if left == 0 {
        // SAFETY: era la última referencia.
        drop(unsafe { Box::from_raw((this - TABLE as u64 * STEP) as *mut Picture) });
    }
    left
}

/// Escribe un valor para quien llama.
unsafe fn give<T>(target: *mut T, value: T) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { target.write(value) };
    S_OK
}

/// Un identificador de Windows: de los de 32 bits solo cuentan esos.
trait Handle {
    fn new(handle: u64) -> Self;
    fn whole(self) -> u64;
}

impl Handle for u64 {
    fn new(handle: u64) -> Self {
        handle
    }

    fn whole(self) -> u64 {
        self
    }
}

impl Handle for u32 {
    fn new(handle: u64) -> Self {
        handle as u32
    }

    fn whole(self) -> u64 {
        self as i32 as u64
    }
}

unsafe fn give_handle<Own: Handle>(target: *mut Own, handle: u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { give(target, Own::new(handle)) }
}

fn finish(done: Result<()>) -> i32 {
    done.err().unwrap_or(S_OK)
}

unsafe extern "system" fn get_handle<const TABLE: usize, Own: Handle>(
    this: u64,
    target: *mut Own,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { give_handle(target, at::<TABLE>(this).data.lock().handle) }
}

unsafe extern "system" fn get_palette<const TABLE: usize, Own: Handle>(
    this: u64,
    target: *mut Own,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let data = at::<TABLE>(this).data.lock();
        match data.kind {
            shape::BITMAP => give_handle(target, data.palette),
            _ => E_FAIL,
        }
    }
}

unsafe extern "system" fn get_type<const TABLE: usize>(this: u64, target: *mut i16) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { give(target, at::<TABLE>(this).data.lock().kind as i16) }
}

unsafe extern "system" fn get_size<const TABLE: usize, const SIDE: u8>(
    this: u64,
    target: *mut i32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    let (width, height) = unsafe { at::<TABLE>(this) }.data.lock().size;
    unsafe { give(target, if SIDE == 0 { width } else { height }) }
}

unsafe extern "system" fn render<const TABLE: usize>(
    this: u64,
    context: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    from_x: i32,
    from_y: i32,
    from_width: i32,
    from_height: i32,
    _bounds: u64,
) -> i32 {
    let place = [x, y, width, height];
    let from = [from_x, from_y, from_width, from_height];
    // SAFETY: lo garantiza quien llama.
    finish(unsafe { at::<TABLE>(this).data.lock().draw(context, place, from) })
}

unsafe extern "system" fn set_palette<const TABLE: usize, Own: Handle>(
    this: u64,
    palette: Own,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    let mut data = unsafe { at::<TABLE>(this) }.data.lock();
    if data.kind != shape::BITMAP {
        return E_FAIL;
    }
    data.palette = palette.whole();
    S_OK
}

unsafe extern "system" fn get_context<const TABLE: usize>(this: u64, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { give(target, at::<TABLE>(this).data.lock().context) }
}

/// Pone el mapa de bits en un contexto, para dibujar en él.
unsafe extern "system" fn select<const TABLE: usize, Own: Handle>(
    this: u64,
    context: u64,
    old: *mut u64,
    target: *mut Own,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut data = at::<TABLE>(this).data.lock();
        if data.kind != shape::BITMAP {
            return E_FAIL;
        }
        if !old.is_null() {
            *old = data.context;
        }
        if context != 0 {
            SelectObject(context, data.handle);
        }
        data.context = context;
        match target.is_null() {
            true => S_OK,
            false => give_handle(target, data.handle),
        }
    }
}

unsafe extern "system" fn get_keeps<const TABLE: usize>(this: u64, target: *mut i32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { give(target, at::<TABLE>(this).data.lock().keeps as i32) }
}

unsafe extern "system" fn put_keeps<const TABLE: usize>(this: u64, keeps: i32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    let mut data = unsafe { at::<TABLE>(this) }.data.lock();
    data.keeps = keeps != 0;
    if !data.keeps {
        data.original = Vec::new();
    }
    S_OK
}

/// Han dibujado encima: el archivo del que salió ya no vale.
unsafe extern "system" fn changed<const TABLE: usize>(this: u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { at::<TABLE>(this) }.data.lock().original = Vec::new();
    S_OK
}

unsafe extern "system" fn save_file<const TABLE: usize>(
    this: u64,
    stream: u64,
    _copy: i32,
    size: *mut i32,
) -> i32 {
    // SAFETY: lo garantiza quien llama. Lo de escribir llama al programa.
    unsafe {
        let file = at::<TABLE>(this).data.lock().file();
        let done = file.and_then(|file| {
            write(stream, &file)?;
            if !size.is_null() {
                *size = file.len() as i32;
            }
            Ok(())
        });
        finish(done)
    }
}

unsafe extern "system" fn get_attributes<const TABLE: usize>(this: u64, target: *mut u32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { give(target, at::<TABLE>(this).data.lock().attributes()) }
}

// --- Guardarla con lo demás de un documento ---

type Transfer = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;

unsafe fn write(stream: u64, data: &[u8]) -> Result<()> {
    if stream == 0 {
        return Err(E_POINTER);
    }
    // SAFETY: lo garantiza quien llama: es un `IStream`, que aquí solo lee.
    let done = unsafe {
        let start = data.as_ptr().cast_mut();
        method::<Transfer>(stream, 4)(stream, start, data.len() as u32, null_mut())
    };
    if done < 0 { Err(done) } else { Ok(()) }
}

/// Lee hasta esos bytes, o todos los que queden.
unsafe fn read(stream: u64, most: usize) -> Result<Vec<u8>> {
    const PART: usize = 0x1_0000;
    if stream == 0 {
        return Err(E_POINTER);
    }
    let mut data = Vec::new();
    while data.len() < most {
        let start = data.len();
        let size = PART.min(most - start);
        data.resize(start + size, 0);
        let mut count = 0;
        // SAFETY: lo garantiza quien llama: es un `IStream`. Hay sitio para lo que se pide.
        let done = unsafe {
            let place = data.as_mut_ptr().add(start);
            method::<Transfer>(stream, 3)(stream, place, size as u32, &mut count)
        };
        data.truncate(start + size.min(count as usize));
        if done < 0 {
            return Err(done);
        }
        if count == 0 {
            break;
        }
    }
    Ok(data)
}

/// Lo que va delante de una imagen guardada en un documento, y detrás su tamaño.
const MARK: [u8; 4] = *b"lt\0\0";

unsafe extern "system" fn class_id(_: u64, target: *mut [u8; 16]) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { give(target, CLASS) }
}

extern "system" fn is_changed(_: u64) -> i32 {
    crate::S_FALSE
}

unsafe extern "system" fn load(this: u64, stream: u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    let new = unsafe {
        read(stream, 8).and_then(|header| match header.strip_prefix(&MARK) {
            Some(size) if size.len() == 4 => match word(size, 0).unwrap_or(0) {
                0 => Ok(Data::new(shape::NONE, 0, (0, 0))),
                size => Data::read(&read(stream, size as usize)?, Wanted::default()),
            },
            _ => Err(E_FAIL),
        })
    };
    match new {
        Ok(new) => {
            let old = core::mem::replace(&mut *unsafe { at::<3>(this) }.data.lock(), new);
            drop(old);
            S_OK
        }
        Err(status) => status,
    }
}

unsafe extern "system" fn save(this: u64, stream: u64, _clean: i32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    let file = unsafe { at::<3>(this) }.data.lock().original();
    finish(file.and_then(|file| {
        let mut all = MARK.to_vec();
        all.extend((file.len() as u32).to_le_bytes());
        all.extend(file);
        unsafe { write(stream, &all) }
    }))
}

unsafe extern "system" fn most_size(this: u64, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    let file = unsafe { at::<3>(this) }.data.lock().original();
    match file {
        Ok(file) => unsafe { give(target, file.len() as u64 + 8) },
        Err(status) => status,
    }
}

// --- Por su nombre ---

unsafe extern "system" fn type_count(_: u64, target: *mut u32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { give(target, 1) }
}

unsafe extern "system" fn type_information(
    _: u64,
    which: u32,
    _language: u32,
    target: *mut u64,
) -> i32 {
    match which {
        // SAFETY: lo garantiza quien llama.
        0 => unsafe { crate::types::basic_type(NAMED_PICTURE, target) },
        _ => E_INVALIDARG,
    }
}

unsafe extern "system" fn names(
    _: u64,
    _id: *const u8,
    wanted: *const *const u16,
    count: u32,
    _language: u32,
    target: *mut i32,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { crate::types::basic_names(NAMED_PICTURE, wanted, count, target) }
}

/// `DISPPARAMS`.
#[repr(C)]
struct Parameters {
    values: *const [u64; 3],
    named: *const i32,
    count: u32,
    named_count: u32,
}

unsafe extern "system" fn invoke(
    this: u64,
    member: i32,
    _id: *const u8,
    _language: u32,
    how: u16,
    parameters: *const Parameters,
    result: *mut [u64; 3],
    _exception: u64,
    _wrong: u64,
) -> i32 {
    const PALETTE: i32 = 2;
    const RENDER: i32 = 6;
    const METHOD: u16 = 1;
    const GET: u16 = 2;
    const NOT_FOUND: i32 = 0x8002_0003_u32 as i32;
    const BAD_COUNT: i32 = 0x8002_000E_u32 as i32;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut data = at::<2>(this).data.lock();
        let given = match parameters.as_ref() {
            Some(given) if given.count > 0 => {
                core::slice::from_raw_parts(given.values, given.count as usize)
            }
            _ => &[],
        };
        // Van del último al primero.
        let number = |index: usize| -> Result<u64> {
            Ok(convert(given[given.len() - 1 - index].as_ptr().cast(), kind::I8, 0)?[1])
        };
        if member == RENDER && how & METHOD != 0 {
            if given.len() != 10 {
                return BAD_COUNT;
            }
            let run = || {
                let mut sides = [0; 8];
                for (index, side) in sides.iter_mut().enumerate() {
                    *side = number(index + 1)? as i32;
                }
                let [x, y, width, height, from @ ..] = sides;
                data.draw(number(0)?, [x, y, width, height], from)
            };
            return finish(run());
        }
        if member == PALETTE && how & !(METHOD | GET) != 0 {
            let [_] = given else {
                return BAD_COUNT;
            };
            return match number(0) {
                Ok(palette) => {
                    data.palette = palette;
                    S_OK
                }
                Err(status) => status,
            };
        }
        let (kind, content) = match member {
            0 => (kind::I4, data.handle),
            PALETTE => (kind::I4, data.palette),
            3 => (kind::I2, data.kind as u16 as u64),
            4 => (kind::I4, data.size.0 as u32 as u64),
            5 => (kind::I4, data.size.1 as u32 as u64),
            _ => return NOT_FOUND,
        };
        if how & GET == 0 {
            return NOT_FOUND;
        }
        if !result.is_null() {
            result.write([kind as u64, content, 0]);
        }
    }
    S_OK
}

// --- Las funciones ---

/// Da la imagen por la interfaz que se pida.
unsafe fn hand_over(data: Result<Data>, id: *const u8, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        match data {
            Ok(data) => {
                let picture = create(data);
                let done = query::<0>(picture, id, target);
                release::<0>(picture);
                done
            }
            Err(status) => status,
        }
    }
}

pub unsafe extern "system" fn OleCreatePictureIndirect(
    description: *const Description,
    id: *const u8,
    is_owned: i32,
    target: *mut u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let data = match description.as_ref() {
            Some(description) => Data::from_handle(description, is_owned != 0),
            None => Ok(Data::new(shape::UNKNOWN, 0, (0, 0))),
        };
        hand_over(data, id, target)
    }
}

pub unsafe extern "system" fn OleLoadPicture(
    stream: u64,
    size: i32,
    forgets: i32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { OleLoadPictureEx(stream, size, forgets, id, 0, 0, 0, target) }
}

#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn OleLoadPictureEx(
    stream: u64,
    size: i32,
    forgets: i32,
    id: *const u8,
    width: u32,
    height: u32,
    flags: u32,
    target: *mut u64,
) -> i32 {
    let wanted = Wanted {
        width,
        height,
        flags,
    };
    let most = if size > 0 { size as usize } else { usize::MAX };
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let data = read(stream, most).and_then(|file| {
            // Puede venir como se guarda en un documento.
            let body = file.strip_prefix(&MARK).and_then(|rest| rest.get(4..));
            let mut data = Data::read(body.unwrap_or(&file), wanted)?;
            if forgets != 0 {
                data.keeps = false;
                data.original = Vec::new();
            }
            Ok(data)
        });
        hand_over(data, id, target)
    }
}

unsafe fn from_file(name: *const u8, wanted: Wanted, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    let data = unsafe {
        (|| {
            let own = follow(name)?;
            let own = (&raw const own).cast::<u8>();
            if crate::variant::kind_of(own) == kind::EMPTY {
                return Ok(Data::new(shape::NONE, 0, (0, 0)));
            }
            if crate::variant::kind_of(own) != kind::BSTR {
                return Err(E_INVALIDARG);
            }
            match text(crate::variant::content(own)) {
                [] => Ok(Data::new(shape::NONE, 0, (0, 0))),
                path => {
                    let mut data = Data::read(&file_bytes(path).ok_or(FILE_NOT_FOUND)?, wanted)?;
                    data.keeps = false;
                    Ok(data)
                }
            }
        })()
    };
    unsafe { hand_over(data, NAMED_ID.as_ptr(), target) }
}

/// `IID_IPictureDisp`, con sus bytes en el orden de la memoria.
const NAMED_ID: [u8; 16] = [
    0x81, 0x09, 0xF8, 0x7B, 0x32, 0xBF, 0x1A, 0x10, 0x8B, 0xBB, 0, 0xAA, 0, 0x30, 0x0C, 0xAB,
];

pub unsafe extern "system" fn OleLoadPictureFile(name: *const u8, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { from_file(name, Wanted::default(), target) }
}

pub unsafe extern "system" fn OleLoadPictureFileEx(
    name: *const u8,
    width: u32,
    height: u32,
    flags: u32,
    target: *mut u64,
) -> i32 {
    let wanted = Wanted {
        width,
        height,
        flags,
    };
    // SAFETY: lo garantiza quien llama.
    unsafe { from_file(name, wanted, target) }
}

/// Las de internet no: solo las de este equipo, por su ruta o su dirección `file:`.
pub unsafe extern "system" fn OleLoadPicturePath(
    path: *const u16,
    _caller: u64,
    _reserved: u32,
    _color: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const RESOURCE_NOT_FOUND: i32 = 0x800C_0005_u32 as i32;
    if path.is_null() {
        return E_INVALIDARG;
    }
    let mut local = [0; 1024];
    let mut size = local.len() as u32;
    // SAFETY: lo garantiza quien llama. Cabe lo que se dice.
    unsafe {
        let path = match PathCreateFromUrlW(path, local.as_mut_ptr(), &mut size, 0) {
            S_OK => local.as_ptr(),
            _ => path,
        };
        let file = file_bytes(text(path)).ok_or(RESOURCE_NOT_FOUND);
        let data = file.and_then(|file| Data::read(&file, Wanted::default()));
        hand_over(data, id, target)
    }
}

pub unsafe extern "system" fn OleSavePictureFile(object: u64, name: *const u16) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u128, *mut u64) -> i32;
    type SaveAsFile = unsafe extern "system" fn(u64, u64, i32, *mut i32) -> i32;
    type Seek = unsafe extern "system" fn(u64, i64, u32, *mut u64) -> i32;
    const PATH_ERROR: i32 = 0x800A_004B_u32 as i32;
    if object == 0 || name.is_null() {
        return E_INVALIDARG;
    }
    let mut id = NAMED_ID;
    // El de `IPicture` es el número de antes.
    id[0] -= 1;
    let (mut picture, mut stream) = (0, 0);
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let done = method::<Query>(object, 0)(object, id.as_ptr().cast(), &mut picture);
        if done < 0 {
            return done;
        }
        let mut done = CreateStreamOnHGlobal(0, 1, &mut stream);
        if done >= 0 {
            done = method::<SaveAsFile>(picture, 15)(picture, stream, 1, null_mut());
        }
        if done >= 0 {
            method::<Seek>(stream, 5)(stream, 0, 0, null_mut());
            done = match read(stream, usize::MAX) {
                Ok(file) if write_file(text(name), &file) => S_OK,
                Ok(_) => PATH_ERROR,
                Err(status) => status,
            };
        }
        drop_reference(stream);
        drop_reference(picture);
        done
    }
}

/// El mismo dibujo, como puntero.
pub unsafe extern "system" fn OleIconToCursor(_program: u64, icon: u64) -> u64 {
    let made = with_icon(icon, |found, _| {
        let new = IconInfo {
            is_icon: 0,
            hot: found.hot,
            mask: found.mask,
            color: found.color,
        };
        // SAFETY: los mapas de bits se copian.
        Ok(unsafe { CreateIconIndirect(&new) })
    });
    made.unwrap_or(0)
}
