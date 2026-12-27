//! `EM_STREAMIN` y `EM_STREAMOUT`: leer y guardar por partes, con una función del programa.

use crate::clipboard::{first_line, with_feeds};
use crate::document::{Document, END, Kind};
use crate::pages;
use crate::rich::*;
use crate::rtf;
use alloc::vec::Vec;

/// `EDITSTREAM`.
#[repr(C, packed(4))]
pub struct Stream {
    cookie: u64,
    error: u32,
    callback: unsafe extern "system" fn(u64, *mut u8, i32, *mut i32) -> u32,
}

/// `SF_…`.
mod kind {
    pub const TEXT: u32 = 0x1;
    pub const RTF: u32 = 0x2;
    /// RTF sin objetos, y texto con ellos descritos.
    pub const RTF_NO_OBJECTS: u32 = 0x3;
    pub const TEXTIZED: u32 = 0x4;
    pub const UNICODE: u32 = 0x10;
    pub const CODE_PAGE: u32 = 0x20;
    pub const SELECTION: u32 = 0x8000;
}

/// La página en la que va el texto. `None` si no se dice.
fn page_of(how: u32) -> Option<u32> {
    (how & kind::CODE_PAGE != 0).then_some(how >> 16)
}

/// Lee lo que dé el programa. Devuelve cuánto ha leído.
pub unsafe fn load(window: u64, how: u32, stream: *mut Stream) -> u64 {
    const STEP: usize = 4096;
    let mut data = Vec::new();
    unsafe {
        (*stream).error = 0;
        let (cookie, callback) = ((*stream).cookie, (*stream).callback);
        loop {
            let start = data.len();
            data.resize(start + STEP, 0u8);
            let mut done = 0;
            let error = callback(cookie, data.as_mut_ptr().add(start), STEP as i32, &mut done);
            data.truncate(start + (done.max(0) as usize).min(STEP));
            if error != 0 {
                (*stream).error = error;
                data.clear();
                break;
            }
            if done <= 0 {
                break;
            }
        }
    }
    let Some(rich) = rich(window) else { return 0 };
    let is_chosen = how & kind::SELECTION != 0;
    if matches!(how & 0xF, kind::RTF | kind::RTF_NO_OBJECTS) {
        let (count, error) = rich.load_rtf(&data, is_chosen);
        // SAFETY: es el del programa.
        unsafe {
            if (*stream).error == 0 {
                (*stream).error = error;
            }
        }
        return count;
    }
    let units = match page_of(how) {
        _ if how & kind::UNICODE != 0 => {
            let pairs = data.as_chunks::<2>().0.iter();
            pairs.map(|&pair| u16::from_le_bytes(pair)).collect()
        }
        Some(page) => pages::decode(page, &data),
        None => pages::guess(&data),
    };
    rich.put_text(&units, is_chosen, true);
    data.len() as u64
}

/// Guarda el texto. Devuelve cuánto ha escrito.
pub unsafe fn save(window: u64, how: u32, stream: *mut Stream) -> u64 {
    const STEP: usize = 4096;
    let Some(rich) = rich(window) else { return 0 };
    let end = rich.document.text().len();
    let is_rtf = matches!(how & 0xF, kind::RTF | kind::RTF_NO_OBJECTS);
    let (from, to) = match how & kind::SELECTION {
        // El texto no lleva el último salto, y el RTF sí.
        0 => (0, if is_rtf { end } else { end - 1 }),
        _ => rich.range(),
    };
    let data = match how & 0xF {
        _ if is_rtf => rtf::write::write(rich, from, to),
        kind::TEXT | kind::TEXTIZED => {
            let text = with_feeds(&rich.document.text()[from..to]);
            match page_of(how) {
                _ if how & kind::UNICODE != 0 => {
                    text.into_iter().flat_map(u16::to_le_bytes).collect()
                }
                Some(page) => pages::encode(page, &text),
                None => pages::encode(pages::LATIN, &text),
            }
        }
        _ => return 0,
    };
    let mut written = 0;
    unsafe {
        (*stream).error = 0;
        let (cookie, callback) = ((*stream).cookie, (*stream).callback);
        for part in data.chunks(STEP) {
            let mut left = part;
            while !left.is_empty() {
                let mut done = 0;
                // El programa no lo cambia, aunque no lo prometa.
                let source = left.as_ptr().cast_mut();
                let error = callback(cookie, source, left.len() as i32, &mut done);
                if error != 0 || done <= 0 {
                    (*stream).error = error;
                    return written;
                }
                written += done as u64;
                left = &left[(done as usize).min(left.len())..];
            }
        }
    }
    written
}

impl Rich {
    /// Pone un texto sin formato en lo elegido o en todo.
    pub fn put_text(&mut self, text: &[u16], is_chosen: bool, keep: bool) {
        match is_chosen {
            true => {
                let text = clean(text, self.is_multiline);
                let is_empty = self.is_empty();
                let kind = if is_empty { Kind::Insert } else { Kind::Other };
                self.replace(kind, text, keep);
            }
            false => self.set_text(text),
        }
    }

    /// Pone un RTF en lo elegido o en todo. Devuelve cuántas letras tiene, y un error.
    pub fn load_rtf(&mut self, data: &[u8], is_chosen: bool) -> (u64, u32) {
        const NOT_RTF: u32 = 0xFFFF_FFF0;
        const CUT_SHORT: u32 = 0x8007_0026;
        let Some(read) = rtf::read::read(data, self) else {
            if !is_chosen {
                self.set_text(&[]);
            }
            return (0, if data.is_empty() { 0 } else { NOT_RTF });
        };
        let error = if read.is_closed { 0 } else { CUT_SHORT };
        let mut piece = read.piece;
        if !self.is_multiline {
            first_line(&mut piece);
        }
        let count = piece.text.len();
        if self.is_plain {
            // Sin formato, solo cuenta lo que dice.
            self.put_text(&piece.text, is_chosen, true);
        } else if is_chosen {
            self.replace_piece(Kind::Other, piece, true);
        } else {
            // El último final de párrafo ya lo pone el control.
            if piece.text.last() == Some(&END) {
                piece.text.pop();
                piece.paragraphs.pop();
                if let Some(run) = piece.letters.last_mut() {
                    run.0 -= 1;
                }
            }
            let last = if count == 0 { self.normal } else { read.last };
            let count = piece.text.len() as u64;
            let had_text = self.document.length() > 0;
            let mut document = Document::new(last, self.normal_paragraph.clone());
            document.swap(0, 0, piece);
            self.load(document);
            self.todo.text = had_text || count > 0;
            return (count, error);
        }
        (count as u64, error)
    }
}
