//! The clipboard: as RTF and as text.

use crate::document::{END, Kind, Piece};
use crate::format::effect;
use crate::host::real_window;
use crate::rich::*;
use crate::rtf;
use crate::system::*;
use alloc::vec::Vec;

const UNICODE_TEXT: u32 = 13;

/// The format in which text is stored with its fonts.
pub fn rtf_format() -> u32 {
    let name = crate::base::wide("Rich Text Format");
    // SAFETY: the name is valid during the call.
    unsafe { RegisterClipboardFormatW(name.as_ptr()) }
}

/// Stores some data. The clipboard has to be open.
fn give(format: u32, data: &[u8]) {
    const MOVEABLE: u32 = 2;
    // SAFETY: the block is as big as the data, and becomes the clipboard's.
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

/// Reads some data. The clipboard has to be open.
fn take(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the block belongs to the clipboard and does not change while it is open.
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

/// The selection as it is displayed, with Windows line breaks.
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

/// A range in the two forms in which it leaves the control, with their nulls.
pub fn text_and_rtf(rich: &mut Rich, from: usize, to: usize) -> (Vec<u8>, Option<Vec<u8>>) {
    let text = visible_text(rich, from, to.min(rich.document.length()));
    let text = text.into_iter().chain([0]).flat_map(u16::to_le_bytes);
    let rich_text = (!rich.is_plain).then(|| {
        let mut data = rtf::write::write(rich, from, to);
        data.push(0);
        data
    });
    (text.collect(), rich_text)
}

pub fn copy_range(window: u64, (from, to): (usize, usize)) {
    let Some(rich) = rich(window) else { return };
    if from == to || rich.password != 0 {
        return;
    }
    let (text, rich_text) = text_and_rtf(rich, from, to);
    // SAFETY: it is opened and closed here. Emptying it may send messages, and the state is no
    // longer used.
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

/// Removes the selection, if possible.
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

/// Whether there is something that can be pasted, in one format or in any.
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
    // SAFETY: it only queries.
    !rich.is_read_only() && known.any(|&one| unsafe { IsClipboardFormatAvailable(one) } != 0)
}

/// What is on the clipboard.
pub enum Taken {
    Piece(Piece),
    /// Without formatting.
    Text(Vec<u16>),
}

pub fn paste(window: u64, message: (u32, u64, u64), format: u32) {
    if !can_paste(window, format) || !may_change(window, message) {
        return;
    }
    let taken = taken(window, format);
    if let Some(rich) = rich(window) {
        rich.put(Kind::Paste, taken);
    }
}

/// What can be pasted, already prepared for the control.
pub fn taken(window: u64, format: u32) -> Option<Taken> {
    let is_plain = rich(window).is_none_or(|rich| rich.is_plain);
    let mut rtf = None;
    let mut text = None;
    // SAFETY: it is opened and closed here.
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
    /// Prepares some data for the control, which may come in two forms.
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

    /// Puts it in place of the selection, if it fits. Returns how much it has put in.
    pub fn put(&mut self, kind: Kind, taken: Option<Taken>) -> usize {
        match taken {
            Some(Taken::Piece(piece)) if self.has_room(piece.text.len()) => {
                let count = piece.text.len();
                self.replace_piece(kind, piece, true);
                count
            }
            Some(Taken::Text(text)) if self.has_room(text.len()) => {
                let count = text.len();
                self.replace(kind, text, true);
                count
            }
            _ => 0,
        }
    }
}

/// Reduces a piece to its first line.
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
    /// Whether a text fits in place of the selection. If not, that is recorded.
    fn has_room(&mut self, count: usize) -> bool {
        let (from, to) = self.range();
        let fits = self.document.length() + count <= self.limit.saturating_add(to - from);
        self.todo.is_full |= !fits;
        fits
    }
}
