//! El portapapeles: como RTF y como texto.

use crate::document::{END, Kind, Piece};
use crate::format::effect;
use crate::host::real_window;
use crate::rich::*;
use crate::rtf;
use crate::system::*;
use alloc::vec::Vec;

const UNICODE_TEXT: u32 = 13;

/// El formato en el que se guarda el texto con sus letras.
pub fn rtf_format() -> u32 {
    let name = crate::base::wide("Rich Text Format");
    // SAFETY: el nombre es válido durante la llamada.
    unsafe { RegisterClipboardFormatW(name.as_ptr()) }
}

/// Guarda unos datos. El portapapeles tiene que estar abierto.
fn give(format: u32, data: &[u8]) {
    const MOVEABLE: u32 = 2;
    // SAFETY: el bloque mide lo que los datos, y pasa a ser del portapapeles.
    unsafe {
        let block = GlobalAlloc(MOVEABLE, data.len());
        let target = GlobalLock(block);
        if target.is_null() {
            return;
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        GlobalUnlock(block);
        if SetClipboardData(format, block) == 0 {
            GlobalFree(block);
        }
    }
}

/// Lee unos datos. El portapapeles tiene que estar abierto.
fn take(format: u32) -> Option<Vec<u8>> {
    // SAFETY: el bloque es del portapapeles y no cambia mientras está abierto.
    unsafe {
        let block = GetClipboardData(format);
        if block == 0 {
            return None;
        }
        let data = GlobalLock(block);
        if data.is_null() {
            return None;
        }
        let data = core::slice::from_raw_parts(data, GlobalSize(block)).to_vec();
        GlobalUnlock(block);
        Some(data)
    }
}

/// Lo elegido como se ve, con los saltos de Windows.
pub fn visible_text(rich: &Rich, from: usize, to: usize) -> Vec<u16> {
    let mut text = Vec::with_capacity(to - from);
    for (from, to, letter) in rich.document.letters(from, to) {
        if !letter.has(effect::HIDDEN) {
            text.extend_from_slice(&rich.document.text()[from..to]);
        }
    }
    with_feeds(&text)
}

pub fn with_feeds(text: &[u16]) -> Vec<u16> {
    let mut result = Vec::with_capacity(text.len());
    for &unit in text {
        match unit {
            END | 0x0B => result.extend([END, 0x0A]),
            _ => result.push(unit),
        }
    }
    result
}

pub fn copy(window: u64) {
    if let Some(rich) = rich(window) {
        copy_range(window, rich.range());
    }
}

pub fn copy_range(window: u64, (from, to): (usize, usize)) {
    let Some(rich) = rich(window) else { return };
    if from == to || rich.password != 0 {
        return;
    }
    let text = visible_text(rich, from, to.min(rich.document.length()));
    let text: Vec<u8> = text
        .into_iter()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    let rich_text = (!rich.is_plain).then(|| {
        let mut data = rtf::write::write(rich, from, to);
        data.push(0);
        data
    });
    // SAFETY: se abre y se cierra aquí. Vaciarlo puede mandar mensajes, y el estado ya no se
    // usa.
    unsafe {
        if OpenClipboard(real_window(window)) == 0 {
            return;
        }
        EmptyClipboard();
        if let Some(data) = rich_text {
            give(rtf_format(), &data);
        }
        give(UNICODE_TEXT, &text);
        CloseClipboard();
    }
}

/// Quita lo elegido, si se puede.
pub fn clear(window: u64, message: (u32, u64, u64), kind: Kind) {
    let can = rich(window).is_some_and(|rich| !rich.is_read_only() && !rich.is_empty());
    if can
        && may_change(window, message)
        && let Some(rich) = rich(window)
    {
        rich.replace(kind, Vec::new(), true);
    }
}

pub fn cut(window: u64, message: (u32, u64, u64)) {
    copy(window);
    if rich(window).is_some_and(|rich| rich.password == 0) {
        clear(window, message, Kind::Cut);
    }
}

/// Si hay algo que se pueda pegar, de un formato o de cualquiera.
pub fn can_paste(window: u64, format: u32) -> bool {
    let Some(rich) = rich(window) else {
        return false;
    };
    let rtf = rtf_format();
    let wanted = match format {
        0 if rich.is_plain => &[UNICODE_TEXT][..],
        0 => &[rtf, UNICODE_TEXT],
        _ => &[format],
    };
    let mut known = wanted
        .iter()
        .filter(|&&one| one == rtf || one == UNICODE_TEXT);
    // SAFETY: solo consulta.
    !rich.is_read_only() && known.any(|&one| unsafe { IsClipboardFormatAvailable(one) } != 0)
}

/// Lo que hay en el portapapeles.
pub enum Taken {
    Piece(Piece),
    /// Sin formato.
    Text(Vec<u16>),
}

pub fn paste(window: u64, message: (u32, u64, u64), format: u32) {
    if !can_paste(window, format) || !may_change(window, message) {
        return;
    }
    let taken = taken(window, format);
    if let Some(rich) = rich(window) {
        rich.put(taken);
    }
}

/// Lo que se puede pegar, ya preparado para el control.
pub fn taken(window: u64, format: u32) -> Option<Taken> {
    let is_plain = rich(window).is_none_or(|rich| rich.is_plain);
    let mut rtf = None;
    let mut text = None;
    // SAFETY: se abre y se cierra aquí.
    unsafe {
        if OpenClipboard(real_window(window)) == 0 {
            return None;
        }
        if !is_plain && format != UNICODE_TEXT {
            rtf = take(rtf_format());
        }
        if rtf.is_none() {
            text = take(UNICODE_TEXT);
        }
        CloseClipboard();
    }
    rich(window)?.prepared(rtf, text)
}

impl Rich {
    /// Prepara para el control unos datos, que pueden venir de dos formas.
    pub fn prepared(&mut self, rtf: Option<Vec<u8>>, text: Option<Vec<u8>>) -> Option<Taken> {
        let rich = self;
        if let Some(data) = rtf
            && let Some(read) = rtf::read::read(&data, rich)
        {
            let mut piece = read.piece;
            if !rich.is_multiline {
                first_line(&mut piece);
            }
            return Some(Taken::Piece(piece));
        }
        let data = text?;
        let units = data
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair));
        let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
        Some(Taken::Text(clean(&units, rich.is_multiline)))
    }

    /// Lo pone en lugar de lo elegido, si cabe. Devuelve cuánto ha puesto.
    pub fn put(&mut self, taken: Option<Taken>) -> usize {
        match taken {
            Some(Taken::Piece(piece)) if self.has_room(piece.text.len()) => {
                let count = piece.text.len();
                self.replace_piece(Kind::Paste, piece, true);
                count
            }
            Some(Taken::Text(text)) if self.has_room(text.len()) => {
                let count = text.len();
                self.replace(Kind::Paste, text, true);
                count
            }
            _ => 0,
        }
    }
}

/// Deja un trozo en su primera línea.
pub fn first_line(piece: &mut Piece) {
    let Some(end) = piece.text.iter().position(|&unit| unit == END) else {
        return;
    };
    piece.text.truncate(end);
    piece.paragraphs.truncate(1);
    let mut left = end;
    for run in &mut piece.letters {
        run.0 = run.0.min(left);
        left -= run.0;
    }
}

impl Rich {
    /// Si cabe un texto en lugar de lo elegido. Si no, queda dicho.
    fn has_room(&mut self, count: usize) -> bool {
        let (from, to) = self.range();
        let fits = self.document.length() + count <= self.limit.saturating_add(to - from);
        self.todo.is_full |= !fits;
        fits
    }
}
