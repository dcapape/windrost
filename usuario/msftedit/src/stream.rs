//! `EM_STREAMIN` and `EM_STREAMOUT`: reading and saving in parts, with a function of the program's.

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
    /// RTF without objects, and text with them described.
    pub const RTF_NO_OBJECTS: u32 = 0x3;
    pub const TEXTIZED: u32 = 0x4;
    pub const UNICODE: u32 = 0x10;
    pub const CODE_PAGE: u32 = 0x20;
    pub const SELECTION: u32 = 0x8000;
}

/// The code page the text is in. `None` if it is not given.
fn page_of(how: u32) -> Option<u32> {
    (how & kind::CODE_PAGE != 0).then_some(how >> 16)
}

/// Reads what the program gives. Returns how much it has read.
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
        // SAFETY: it is the program's.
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

/// Saves the text. Returns how much it has written.
pub unsafe fn save(window: u64, how: u32, stream: *mut Stream) -> u64 {
    const STEP: usize = 4096;
    let Some(rich) = rich(window) else { return 0 };
    let end = rich.document.text().len();
    let is_rtf = matches!(how & 0xF, kind::RTF | kind::RTF_NO_OBJECTS);
    let (from, to) = match how & kind::SELECTION {
        // The text does not include the last break, and the RTF does.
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
                // The program does not change it, although it does not promise so.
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
    /// Puts an unformatted text in the selection or in everything.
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

    /// Puts an RTF in the selection or in everything. Returns how many characters it has, and an
    /// error.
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
            // Without formatting, only what it says counts.
            self.put_text(&piece.text, is_chosen, true);
        } else if is_chosen {
            self.replace_piece(Kind::Other, piece, true);
        } else {
            // The last paragraph end is already put in by the control.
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
