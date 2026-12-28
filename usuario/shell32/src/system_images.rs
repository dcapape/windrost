//! Las listas de iconos del sistema: las mismas imágenes en varios tamaños, con el mismo
//! número en todas. Cada tamaño se hace cuando alguien lo pide.

use crate::icons::{self, Picture};
use crate::lazy::lazy;
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG};
use alloc::vec::Vec;
use comun::user::Lock;

lazy! { c"comctl32.dll":
    fn HIMAGELIST_QueryInterface(list: u64, id: *const u8, target: *mut u64) -> i32;
    fn ImageList_Create(width: i32, height: i32, flags: u32, initial: i32, grow: i32) -> u64;
    fn ImageList_GetIcon(list: u64, at: i32, flags: u32) -> u64;
    fn ImageList_ReplaceIcon(list: u64, at: i32, icon: u64) -> i32;
}

lazy! { c"user32.dll":
    fn DestroyIcon(icon: u64) -> i32;
    fn DrawIconEx(context: u64, x: i32, y: i32, icon: u64, width: i32, height: i32, step: u32, brush: u64, flags: u32) -> i32;
}

/// De dónde sale un icono.
#[derive(Clone, PartialEq)]
pub enum Source {
    Drawn(Picture),
    /// Del archivo, que puede no tener ninguno: entonces es el dibujo.
    Own(Vec<u16>, Picture),
}

/// Los tamaños, por su número (`SHIL_*`). El cuarto es el pequeño otra vez.
pub mod side {
    pub const LARGE: usize = 0;
    pub const SMALL: usize = 1;
    pub const EXTRA_LARGE: usize = 2;
    pub const JUMBO: usize = 4;
}
const SIDES: [i32; 5] = [32, 16, 48, 16, 256];

struct Images {
    sources: Vec<Source>,
    lists: [u64; 5],
}

static IMAGES: Lock<Images> = Lock::new(Images {
    sources: Vec::new(),
    lists: [0; 5],
});

impl Images {
    fn add(list: u64, source: &Source, side: i32) {
        let own = match source {
            Source::Own(path, _) => icons::own_sized(path, 0, side),
            Source::Drawn(_) => 0,
        };
        let (Source::Drawn(picture) | Source::Own(_, picture)) = source;
        let icon = match own {
            0 => icons::drawn(*picture, side),
            icon => icon,
        };
        // SAFETY: son un icono y una lista de aquí.
        unsafe {
            ImageList_ReplaceIcon(list, -1, icon);
            DestroyIcon(icon);
        }
    }

    fn list(&mut self, which: usize) -> u64 {
        const COLORS_AND_MASK: u32 = 0x21;
        if self.lists[which] == 0 {
            let side = SIDES[which];
            // SAFETY: no lleva punteros.
            let list = unsafe { ImageList_Create(side, side, COLORS_AND_MASK, 8, 8) };
            for source in &self.sources {
                Self::add(list, source, side);
            }
            self.lists[which] = list;
        }
        self.lists[which]
    }
}

/// La lista de un tamaño, que dura siempre.
pub fn list(which: usize) -> u64 {
    IMAGES.lock().list(which)
}

/// El número de un icono en todas las listas.
pub fn index(source: Source) -> i32 {
    let mut images = IMAGES.lock();
    let is_it = |known: &Source| match (known, &source) {
        (Source::Own(one, _), Source::Own(other, _)) => same(one, other),
        (one, other) => one == other,
    };
    if let Some(at) = images.sources.iter().position(is_it) {
        return at as i32;
    }
    for (&list, side) in images.lists.iter().zip(SIDES) {
        if list != 0 {
            Images::add(list, &source, side);
        }
    }
    images.sources.push(source);
    images.sources.len() as i32 - 1
}

/// Una copia de un icono, para el programa.
pub fn icon(index: i32, which: usize) -> u64 {
    // SAFETY: la lista existe siempre.
    unsafe { ImageList_GetIcon(list(which), index, 0) }
}

lazy! { c"gdi32.dll":
    fn CreateCompatibleDC(context: u64) -> u64;
    fn CreateDIBSection(context: u64, info: *const [u32; 11], use_: u32, bits: *mut u64, section: u64, offset: u32) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn SelectObject(context: u64, object: u64) -> u64;
}

/// Un mapa de bits de 32 con el icono centrado, del mayor tamaño que quepa. Cero si falla.
pub fn bitmap(index: i32, width: i32, height: i32) -> u64 {
    const NORMAL: u32 = 3;
    let room = width.min(height);
    let which = [side::JUMBO, side::EXTRA_LARGE, side::LARGE, side::SMALL];
    let which = which.into_iter().find(|&which| SIDES[which] <= room);
    // Uno más pequeño que el menor encoge el menor.
    let which = which.unwrap_or(side::SMALL);
    let shown = SIDES[which].min(room);
    // De arriba abajo, con un color por entero.
    let info = [
        40,
        width as u32,
        -height as u32,
        1 | 32 << 16,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    let mut bits = 0;
    // SAFETY: lo que se crea se suelta aquí, menos el resultado.
    unsafe {
        let context = CreateCompatibleDC(0);
        let made = CreateDIBSection(context, &info, 0, &mut bits, 0, 0);
        if made != 0 {
            let before = SelectObject(context, made);
            let icon = icon(index, which);
            let (x, y) = ((width - shown) / 2, (height - shown) / 2);
            DrawIconEx(context, x, y, icon, shown, shown, 0, 0, NORMAL);
            DestroyIcon(icon);
            SelectObject(context, before);
        }
        DeleteDC(context);
        made
    }
}

/// Una de las listas, como objeto (`IImageList`).
unsafe extern "system" fn SHGetImageList(which: i32, id: *const u8, target: *mut u64) -> i32 {
    if target.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let Some(which) = usize::try_from(which).ok().filter(|&at| at < SIDES.len()) else {
            return E_INVALIDARG;
        };
        match list(which) {
            0 => E_FAIL,
            list => HIMAGELIST_QueryInterface(list, id, target),
        }
    }
}

comun::numbered! {
    SHGetImageList: SHGetImageList = 727;
    Shell_GetImageLists: Shell_GetImageLists = 71;
    Shell_GetCachedImageIndexW: Shell_GetCachedImageIndexW = 72;
}

/// La de iconos grandes y la de pequeños.
unsafe extern "system" fn Shell_GetImageLists(large: *mut u64, small: *mut u64) -> i32 {
    for (target, which) in [(large, side::LARGE), (small, side::SMALL)] {
        if !target.is_null() {
            unsafe { *target = list(which) };
        }
    }
    1
}

/// El número del icono de un archivo. Solo el primero que lleve.
unsafe extern "system" fn Shell_GetCachedImageIndexW(
    path: *const u16,
    index_in_file: i32,
    _flags: u32,
) -> i32 {
    if path.is_null() || index_in_file != 0 {
        return -1;
    }
    index(Source::Own(
        unsafe { units(path) }.to_vec(),
        Picture::Document,
    ))
}
