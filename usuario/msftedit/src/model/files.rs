//! Abrir y guardar el documento, en un archivo o en un `IStream` del programa.

use super::dispatch::{self, Value};
use super::*;
use crate::clipboard::with_feeds;
use crate::object::method;
use crate::pages;
use crate::rtf;
use crate::system::*;

/// El archivo del documento.
#[derive(Clone)]
pub struct File {
    pub path: Vec<u16>,
    kind: i32,
    page: i32,
}

/// `tomRTF` y lo demás que se dice al abrir y al guardar.
mod flag {
    pub const RTF: i32 = 1;
    pub const TEXT: i32 = 2;
    pub const KIND: i32 = 0xF;
    pub const PASTE: i32 = 0x1000;
    pub const DENY_READ: i32 = 0x200;
    pub const DENY_WRITE: i32 = 0x400;
}

const UTF16: u32 = 1200;
const READ: u32 = 0x8000_0000;
const WRITE: u32 = 0x4000_0000;

type Move = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;

/// De dónde se lee o adónde se escribe.
enum Place {
    File(Vec<u16>),
    /// `IStream`.
    Stream(u64),
}

fn last_error() -> i32 {
    // SAFETY: solo lee el error del hilo.
    (unsafe { GetLastError() } & 0xFFFF | 0x8007_0000) as i32
}

/// La ruta entera, sin el cero.
fn full(path: &[u16]) -> Vec<u16> {
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    // SAFETY: la primera llamada dice cuánto ocupa la segunda.
    unsafe {
        let room = GetFullPathNameW(path.as_ptr(), 0, core::ptr::null_mut(), 0);
        let mut target = alloc::vec![0; room as usize];
        let length = GetFullPathNameW(path.as_ptr(), room, target.as_mut_ptr(), 0);
        target.truncate(length as usize);
        target
    }
}

/// Un archivo abierto, que se cierra solo.
struct Opened(u64);

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: es de aquí.
        unsafe { CloseHandle(self.0) };
    }
}

impl Opened {
    fn new(path: &[u16], access: u32, flags: i32) -> Result<Self, i32> {
        const SHARE_READ: u32 = 1;
        const SHARE_WRITE: u32 = 2;
        const CREATE_ALWAYS: u32 = 2;
        const OPEN_EXISTING: u32 = 3;
        const INVALID: u64 = u64::MAX;
        let mut share = SHARE_READ | SHARE_WRITE;
        if flags & flag::DENY_READ != 0 {
            share &= !SHARE_READ;
        }
        if flags & flag::DENY_WRITE != 0 {
            share &= !SHARE_WRITE;
        }
        // En los números del programa van en el mismo orden que en Windows.
        let creation = match (flags >> 4 & 0xF) as u32 {
            0 if access == WRITE => CREATE_ALWAYS,
            0 => OPEN_EXISTING,
            creation => creation,
        };
        let path: Vec<u16> = path.iter().copied().chain([0]).collect();
        // SAFETY: la ruta es válida durante la llamada.
        match unsafe { CreateFileW(path.as_ptr(), access, share, 0, creation, 0, 0) } {
            INVALID => Err(last_error()),
            file => Ok(Self(file)),
        }
    }
}

impl Place {
    unsafe fn read(value: *const Value) -> Option<Self> {
        if value.is_null() {
            return None;
        }
        match unsafe { dispatch::read(&*value) } {
            dispatch::Read::Text(path) if !path.is_empty() => Some(Self::File(full(&path))),
            dispatch::Read::Object(object) if object != 0 => {
                /// `IID_IStream`, tal como está en memoria.
                const STREAM: [u8; 16] = [0xC, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
                type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
                let mut stream = 0;
                // SAFETY: es un objeto COM del programa.
                unsafe { method::<Query>(object, 0)(object, STREAM.as_ptr(), &mut stream) };
                (stream != 0).then_some(Self::Stream(stream))
            }
            _ => None,
        }
    }

    fn load(&self, flags: i32) -> Result<Vec<u8>, i32> {
        const STEP: usize = 0x1_0000;
        let file = match self {
            Self::File(path) => Some(Opened::new(path, READ, flags)?),
            Self::Stream(_) => None,
        };
        let mut data = Vec::new();
        loop {
            let start = data.len();
            data.resize(start + STEP, 0u8);
            let mut done = 0;
            // SAFETY: hay sitio para lo que se pide.
            unsafe {
                let target = data.as_mut_ptr().add(start);
                match (self, &file) {
                    (_, Some(file)) => {
                        if ReadFile(file.0, target, STEP as u32, &mut done, 0) == 0 {
                            return Err(last_error());
                        }
                    }
                    (&Self::Stream(stream), _) => {
                        let result =
                            method::<Move>(stream, 3)(stream, target, STEP as u32, &mut done);
                        if result < 0 {
                            return Err(result);
                        }
                    }
                    _ => {}
                }
            }
            data.truncate(start + (done as usize).min(STEP));
            if done == 0 {
                return Ok(data);
            }
        }
    }

    fn save(&self, data: &[u8], flags: i32) -> Result<(), i32> {
        const STEP: usize = 0x10_0000;
        let file = match self {
            Self::File(path) => Some(Opened::new(path, WRITE, flags)?),
            Self::Stream(_) => None,
        };
        for part in data.chunks(STEP) {
            let mut done = 0;
            // SAFETY: los datos son válidos durante la llamada, y nadie los cambia.
            unsafe {
                let count = part.len() as u32;
                let source = part.as_ptr().cast_mut();
                match (self, &file) {
                    (_, Some(file)) => {
                        if WriteFile(file.0, source, count, &mut done, 0) == 0 {
                            return Err(last_error());
                        }
                    }
                    (&Self::Stream(stream), _) => {
                        let result = method::<Move>(stream, 4)(stream, source, count, &mut done);
                        if result < 0 {
                            return Err(result);
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Apunta que el documento es el de este sitio.
    fn note(self, model: &Model, kind: i32, page: i32) {
        if let Self::File(path) = &self {
            let path = path.clone();
            *model.file.borrow_mut() = Some(File { path, kind, page });
        }
        model.is_saved.set(true);
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Self::Stream(stream) = self {
            // SAFETY: la referencia es de aquí.
            unsafe { crate::object::release(*stream) };
        }
    }
}

/// Las letras de unos datos, en la página que se diga o en la que parezca.
fn decode(data: &[u8], page: i32) -> Vec<u16> {
    let units = |data: &[u8]| {
        let pairs = data.as_chunks::<2>().0.iter();
        pairs.map(|&pair| u16::from_le_bytes(pair)).collect()
    };
    match data {
        [0xFF, 0xFE, rest @ ..] => units(rest),
        [0xEF, 0xBB, 0xBF, rest @ ..] => pages::decode(pages::UTF8, rest),
        _ if page as u32 == UTF16 => units(data),
        _ if page == 0 => pages::guess(data),
        _ => pages::decode(page as u32, data),
    }
}

pub unsafe fn open(model: &Model, value: *const Value, flags: i32, page: i32) -> i32 {
    let Some(place) = (unsafe { Place::read(value) }) else {
        return E_INVALIDARG;
    };
    let data = match place.load(flags) {
        Ok(data) => data,
        Err(error) => return error,
    };
    let is_rtf = match flags & flag::KIND {
        flag::RTF => true,
        flag::TEXT => false,
        _ => rtf::is_rtf(&data),
    };
    let is_chosen = flags & flag::PASTE != 0;
    model.with(|rich| {
        match is_rtf {
            true => drop(rich.load_rtf(&data, is_chosen)),
            false => rich.put_text(&decode(&data, page), is_chosen, true),
        }
        if !is_chosen {
            place.note(model, if is_rtf { flag::RTF } else { flag::TEXT }, page);
        }
        S_OK
    })
}

pub unsafe fn save(model: &Model, value: *const Value, flags: i32, page: i32) -> i32 {
    let known = model.file.borrow().clone();
    let given = unsafe { Place::read(value) };
    let is_known = given.is_none();
    let Some(place) = given.or_else(|| Some(Place::File(known.as_ref()?.path.clone()))) else {
        return E_INVALIDARG;
    };
    // Lo que no se diga, como se abrió.
    let old = known.filter(|_| is_known);
    let page = match (page, &old) {
        (0, Some(old)) => old.page,
        _ => page,
    };
    model.with(|rich| {
        let kind = match (flags & flag::KIND, &old) {
            (0, Some(old)) => old.kind,
            (0, None) if rich.is_plain => flag::TEXT,
            (0, None) => flag::RTF,
            (kind, _) => kind,
        };
        let end = rich.document.text().len();
        let data = match kind {
            flag::RTF => rtf::write::write(rich, 0, end),
            _ => {
                let text = with_feeds(&rich.document.text()[..end - 1]);
                match page as u32 {
                    0 => pages::encode(pages::LATIN, &text),
                    UTF16 => {
                        let units = [0xFEFF].into_iter().chain(text);
                        units.flat_map(u16::to_le_bytes).collect()
                    }
                    pages::UTF8 => {
                        let mut data = alloc::vec![0xEF, 0xBB, 0xBF];
                        data.extend(pages::encode(pages::UTF8, &text));
                        data
                    }
                    page => pages::encode(page, &text),
                }
            }
        };
        match place.save(&data, flags) {
            Ok(()) => {
                place.note(model, kind, page);
                S_OK
            }
            Err(error) => error,
        }
    })
}
