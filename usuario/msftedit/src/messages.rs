//! The messages the control handles.

use crate::base::*;
use crate::clipboard::{self, with_feeds};
use crate::document::{END, Kind};
use crate::draw::theme;
use crate::format::*;
use crate::host::{command, host, otherwise, pointer_in, redraw, set_style, style_of};
use crate::input;
use crate::native::*;
use crate::pages;
use crate::print;
use crate::rich::*;
use crate::rtf;
use crate::stream;
use crate::view;
use crate::words;
use crate::{object, ole};
use alloc::vec::Vec;

/// Those that are not in `native.rs`.
mod more {
    pub const SET_REDRAW: u32 = 0x000B;
    pub const GET_TEXT: u32 = 0x000D;
    pub const GET_TEXT_LENGTH: u32 = 0x000E;
    pub const NC_CALC_SIZE: u32 = 0x0083;
    pub const NC_PAINT: u32 = 0x0085;
    pub const SYSTEM_KEY_DOWN: u32 = 0x0104;
    pub const UNICODE_CHAR: u32 = 0x0109;
    pub const CUT: u32 = 0x0300;
    pub const COPY: u32 = 0x0301;
    pub const PASTE: u32 = 0x0302;
    pub const CLEAR: u32 = 0x0303;
    pub const UNDO: u32 = 0x0304;
    pub const MOUSE_WHEEL_SIDE: u32 = 0x020E;
}

/// Those of text boxes, and those this one adds.
mod em {
    pub const GET_SEL: u32 = 0xB0;
    pub const SET_SEL: u32 = 0xB1;
    pub const GET_RECT: u32 = 0xB2;
    pub const SET_RECT: u32 = 0xB3;
    pub const SET_RECT_QUIET: u32 = 0xB4;
    pub const SCROLL: u32 = 0xB5;
    pub const LINE_SCROLL: u32 = 0xB6;
    pub const SCROLL_CARET: u32 = 0xB7;
    pub const GET_MODIFY: u32 = 0xB8;
    pub const SET_MODIFY: u32 = 0xB9;
    pub const LINE_COUNT: u32 = 0xBA;
    pub const LINE_INDEX: u32 = 0xBB;
    pub const LINE_LENGTH: u32 = 0xC1;
    pub const REPLACE_SEL: u32 = 0xC2;
    pub const GET_LINE: u32 = 0xC4;
    pub const LIMIT_TEXT: u32 = 0xC5;
    pub const CAN_UNDO: u32 = 0xC6;
    pub const UNDO: u32 = 0xC7;
    pub const LINE_FROM_CHAR: u32 = 0xC9;
    pub const SET_PASSWORD: u32 = 0xCC;
    pub const EMPTY_UNDO: u32 = 0xCD;
    pub const FIRST_LINE: u32 = 0xCE;
    pub const SET_READ_ONLY: u32 = 0xCF;
    pub const GET_PASSWORD: u32 = 0xD2;
    pub const SET_MARGINS: u32 = 0xD3;
    pub const GET_MARGINS: u32 = 0xD4;
    pub const GET_LIMIT: u32 = 0xD5;
    pub const POS_FROM_CHAR: u32 = 0xD6;
    pub const CHAR_FROM_POS: u32 = 0xD7;
    pub const CAN_PASTE: u32 = 0x432;
    pub const DISPLAY_BAND: u32 = 0x433;
    pub const EX_GET_SEL: u32 = 0x434;
    pub const EX_LIMIT_TEXT: u32 = 0x435;
    pub const EX_LINE_FROM_CHAR: u32 = 0x436;
    pub const EX_SET_SEL: u32 = 0x437;
    pub const FIND_TEXT: u32 = 0x438;
    pub const FORMAT_RANGE: u32 = 0x439;
    pub const GET_CHAR_FORMAT: u32 = 0x43A;
    pub const GET_EVENT_MASK: u32 = 0x43B;
    pub const GET_OLE_INTERFACE: u32 = 0x43C;
    pub const GET_PARA_FORMAT: u32 = 0x43D;
    pub const GET_SEL_TEXT: u32 = 0x43E;
    pub const HIDE_SELECTION: u32 = 0x43F;
    pub const PASTE_SPECIAL: u32 = 0x440;
    pub const REQUEST_RESIZE: u32 = 0x441;
    pub const SELECTION_TYPE: u32 = 0x442;
    pub const SET_BACK_COLOR: u32 = 0x443;
    pub const SET_CHAR_FORMAT: u32 = 0x444;
    pub const SET_EVENT_MASK: u32 = 0x445;
    pub const SET_OLE_CALLBACK: u32 = 0x446;
    pub const SET_PARA_FORMAT: u32 = 0x447;
    pub const SET_TARGET_DEVICE: u32 = 0x448;
    pub const STREAM_IN: u32 = 0x449;
    pub const STREAM_OUT: u32 = 0x44A;
    pub const GET_TEXT_RANGE: u32 = 0x44B;
    pub const FIND_WORD_BREAK: u32 = 0x44C;
    pub const SET_OPTIONS: u32 = 0x44D;
    pub const GET_OPTIONS: u32 = 0x44E;
    pub const FIND_TEXT_EX: u32 = 0x44F;
    pub const SET_UNDO_LIMIT: u32 = 0x452;
    pub const REDO: u32 = 0x454;
    pub const CAN_REDO: u32 = 0x455;
    pub const UNDO_NAME: u32 = 0x456;
    pub const REDO_NAME: u32 = 0x457;
    pub const STOP_GROUP_TYPING: u32 = 0x458;
    pub const SET_TEXT_MODE: u32 = 0x459;
    pub const GET_TEXT_MODE: u32 = 0x45A;
    pub const AUTO_URL_DETECT: u32 = 0x45B;
    pub const GET_AUTO_URL_DETECT: u32 = 0x45C;
    pub const GET_TEXT_EX: u32 = 0x45E;
    pub const GET_TEXT_LENGTH_EX: u32 = 0x45F;
    pub const SHOW_SCROLL_BAR: u32 = 0x460;
    pub const SET_TEXT_EX: u32 = 0x461;
    pub const SET_LANG_OPTIONS: u32 = 0x478;
    pub const GET_LANG_OPTIONS: u32 = 0x479;
    pub const FIND_TEXT_WIDE: u32 = 0x47B;
    pub const FIND_TEXT_EX_WIDE: u32 = 0x47C;
    pub const SET_TYPOGRAPHY: u32 = 0x4CA;
    pub const GET_TYPOGRAPHY: u32 = 0x4CB;
    pub const SET_EDIT_STYLE: u32 = 0x4CC;
    pub const GET_EDIT_STYLE: u32 = 0x4CD;
    pub const GET_SCROLL_POS: u32 = 0x4DD;
    pub const SET_SCROLL_POS: u32 = 0x4DE;
    pub const SET_FONT_SIZE: u32 = 0x4DF;
    pub const GET_ZOOM: u32 = 0x4E0;
    pub const SET_ZOOM: u32 = 0x4E1;
}

const NONE: u64 = u64::MAX;

impl Control for Rich {
    fn new(window: u64, creation: &Creation) -> Self {
        Rich::create(window, creation)
    }

    fn message(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
        let mut given = (message, wparam, lparam);
        let model = rich(window).map(|rich| rich.model.clone());
        if let Some(answer) = model.and_then(|model| model.filtered(&mut given)) {
            return answer;
        }
        let (message, wparam, lparam) = given;
        // SAFETY: the data are those the program sends with each message.
        let result = unsafe {
            match filter(window, message, wparam, lparam) {
                true => 0,
                false => handle(window, message, wparam, lparam),
            }
        };
        // While the frame is being measured it cannot be changed: on creation this arrives before
        // anything else.
        if message != more::NC_CALC_SIZE {
            settle(window);
        }
        result
    }
}

/// `EN_MSGFILTER`: the program can keep the keys and the mouse for itself.
fn filter(window: u64, message: u32, wparam: u64, lparam: u64) -> bool {
    const LAST_KEY: u32 = 0x109;
    let event = match message {
        wm::KEY_DOWN..=LAST_KEY => event::KEYS,
        wm::MOUSE_FIRST..=0x20E => event::MOUSE,
        wm::HORIZONTAL_SCROLL | wm::VERTICAL_SCROLL => event::SCROLL,
        _ => return false,
    };
    let wants = rich(window).is_some_and(|rich| rich.events & event != 0);
    // The scrolling ones have their own notification.
    wants
        && event != event::SCROLL
        && notify_about(window, en::FILTER, (message, wparam, lparam), (0, 0))
}

unsafe fn text_at(address: u64) -> Vec<u16> {
    unsafe { read_text(address, false) }
}

/// Copies a text, with its null if it fits. Returns how many characters.
unsafe fn give(text: &[u16], target: u64, room: usize) -> u64 {
    if target == 0 || room == 0 {
        return 0;
    }
    let mut count = text.len().min(room - 1);
    // A break is not split.
    if count > 0 && count < text.len() && text[count - 1] == END && text[count] == 0x0A {
        count -= 1;
    }
    let target = target as *mut u16;
    unsafe {
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        *target.add(count) = 0;
    }
    count as u64
}

unsafe fn handle(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    let whole = (message, wparam, lparam);
    let (x, y) = (low(lparam), high(lparam));
    unsafe {
        match message {
            // Teclado.
            wm::KEY_DOWN => {
                if !input::press(window, wparam, lparam) {
                    return otherwise(window, message, wparam, lparam);
                }
                return 0;
            }
            more::SYSTEM_KEY_DOWN if wparam == key::BACK => {
                return edit(window, em::UNDO, 0, 0);
            }
            wm::CHAR => {
                input::write(window, whole);
                return 0;
            }
            more::UNICODE_CHAR => {
                const ASK: u64 = 0xFFFF;
                if wparam == ASK {
                    return 1;
                }
                let mut units = [0; 2];
                if let Some(letter) = char::from_u32(wparam as u32) {
                    for &mut unit in letter.encode_utf16(&mut units) {
                        input::write(window, (wm::CHAR, unit as u64, lparam));
                    }
                }
                return 0;
            }
            wm::GET_DIALOG_CODE => {
                const ARROWS: u64 = 0x1;
                const TAB: u64 = 0x2;
                const ALL: u64 = 0x4;
                const SELECTS: u64 = 0x8;
                const CHARS: u64 = 0x80;
                let is_multiline = rich(window).is_some_and(|rich| rich.is_multiline);
                let all = if is_multiline { ALL } else { 0 };
                return ARROWS | TAB | SELECTS | CHARS | all;
            }
            // Mouse.
            wm::LEFT_DOWN | wm::LEFT_DOUBLE => {
                if !input::notify_link(window, whole, x, y) {
                    input::mouse_down(window, x, y, message == wm::LEFT_DOUBLE);
                }
                return 0;
            }
            wm::MOUSE_MOVE => {
                if !input::notify_link(window, whole, x, y) {
                    input::mouse_move(window, x, y);
                }
                return 0;
            }
            wm::LEFT_UP => {
                input::mouse_up(window);
                input::notify_link(window, whole, x, y);
                return 0;
            }
            wm::RIGHT_DOWN => {
                if !input::notify_link(window, whole, x, y) {
                    input::right_down(window, x, y);
                }
                return 0;
            }
            wm::RIGHT_UP | wm::RIGHT_DOUBLE => {
                if input::notify_link(window, whole, x, y) {
                    return 0;
                }
            }
            wm::WHEEL => {
                input::wheel(window, wparam);
                return 0;
            }
            more::MOUSE_WHEEL_SIDE => {
                if let Some(rich) = rich(window) {
                    let step = high(wparam) / 2;
                    rich.scroll_to(rich.scroll.x + step, rich.scroll.y);
                }
                return 0;
            }
            wm::CAPTURE_CHANGED => input::lose_capture(window),
            wm::TIMER if input::tick(window, wparam) => return 0,
            wm::SET_CURSOR => {
                const CLIENT: i32 = 1;
                if low(lparam) == CLIENT {
                    let at = pointer_in(window);
                    if input::notify_link(window, whole, at.x, at.y) || input::set_cursor(window) {
                        return 1;
                    }
                }
            }
            // Ventana.
            wm::SET_FOCUS => {
                if let Some(rich) = rich(window) {
                    rich.has_focus = true;
                    rich.todo.view = true;
                    let (from, to) = rich.range();
                    rich.dirty_range(from, to);
                }
                crate::drag::register(window);
                view::paint_edge(window);
                command(window, en::SET_FOCUS);
                return 0;
            }
            wm::KILL_FOCUS => {
                if let Some(rich) = rich(window) {
                    rich.has_focus = false;
                    rich.history.close();
                    rich.drop_caret();
                    let (from, to) = rich.range();
                    rich.dirty_range(from, to);
                }
                view::paint_edge(window);
                command(window, en::KILL_FOCUS);
                return 0;
            }
            wm::SIZE => {
                if let Some(rich) = rich(window) {
                    if !rich.fit() {
                        rich.scroll_to(rich.scroll.x, rich.scroll.y);
                    }
                    rich.todo.view = true;
                }
                return 0;
            }
            wm::ENABLE => redraw(window),
            wm::ERASE_BACKGROUND => return 1,
            wm::PAINT => {
                view::paint(window, wparam);
                // It may never have the keyboard before something is dragged over it.
                crate::drag::register_once(window);
                return 0;
            }
            wm::PRINT_CLIENT => {
                view::paint(window, wparam);
                return 0;
            }
            more::NC_PAINT => {
                let result = otherwise(window, message, wparam, lparam);
                view::paint_edge(window);
                return result;
            }
            more::SET_REDRAW => {
                if let Some(rich) = rich(window) {
                    rich.is_quiet = wparam == 0;
                    rich.todo.view = true;
                    rich.dirty(0, i32::MAX);
                }
                return 0;
            }
            wm::VERTICAL_SCROLL | wm::HORIZONTAL_SCROLL => {
                scroll_bar(window, message == wm::VERTICAL_SCROLL, wparam);
                return 0;
            }
            wm::SET_FONT => {
                set_font(window, wparam);
                return 0;
            }
            wm::GET_FONT => return rich(window).map_or(0, |rich| rich.font),
            // Portapapeles.
            more::COPY => {
                clipboard::copy(window);
                return 0;
            }
            more::CUT => {
                clipboard::cut(window, whole);
                return 0;
            }
            more::PASTE => {
                clipboard::paste(window, whole, 0);
                return 0;
            }
            more::CLEAR => {
                clipboard::clear(window, whole, Kind::Delete);
                return 0;
            }
            // Texto.
            wm::SET_TEXT => {
                let text = text_at(lparam);
                if let Some(rich) = rich(window) {
                    rich.set_text(&text);
                }
                return 1;
            }
            more::GET_TEXT => {
                return rich(window).map_or(0, |rich| {
                    let text = with_feeds(&rich.document.text()[..rich.document.length()]);
                    give(&text, lparam, wparam as usize)
                });
            }
            more::GET_TEXT_LENGTH => {
                return rich(window).map_or(0, |rich| {
                    with_feeds(&rich.document.text()[..rich.document.length()]).len() as u64
                });
            }
            more::UNDO | em::GET_SEL..=em::CHAR_FROM_POS | 0x432..=0x4FF => {
                return edit(window, message, wparam, lparam);
            }
            _ => {}
        }
        otherwise(window, message, wparam, lparam)
    }
}

/// Those of text boxes.
unsafe fn edit(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    // Those that can call the program do not have the state borrowed.
    unsafe {
        match message {
            em::REPLACE_SEL => {
                let text = text_at(lparam);
                if !may_change(window, (wm::SET_TEXT, wparam, lparam)) {
                    return 0;
                }
                if let Some(rich) = rich(window) {
                    rich.put_any(&text, true, wparam != 0);
                }
                return 0;
            }
            em::SET_CHAR_FORMAT => return set_letters(window, wparam, lparam),
            em::SET_PARA_FORMAT => {
                let whole = (message, wparam, lparam);
                let Some(asked) = AskedParagraph::read(lparam) else {
                    return 0;
                };
                if rich(window).is_none_or(|rich| rich.is_plain) || !may_change(window, whole) {
                    return 0;
                }
                if let Some(rich) = rich(window) {
                    rich.format_paragraphs(|format| asked.apply(format));
                }
                return 1;
            }
            em::STREAM_IN => return stream::load(window, wparam as u32, lparam as *mut _),
            em::STREAM_OUT => return stream::save(window, wparam as u32, lparam as *mut _),
            em::PASTE_SPECIAL => {
                clipboard::paste(window, (message, wparam, lparam), wparam as u32);
                return 0;
            }
            em::CAN_PASTE => return clipboard::can_paste(window, wparam as u32) as u64,
            em::REQUEST_RESIZE => {
                request_size(window);
                return 0;
            }
            _ => {}
        }
        let Some(rich) = rich(window) else { return 0 };
        if message == more::UNDO {
            return rich.undo(false) as u64;
        }
        rich.edit_message(message, wparam, lparam)
    }
}

fn scroll_bar(window: u64, is_vertical: bool, wparam: u64) {
    const TRACKED: u32 = 0x10;
    let mut info = ScrollInfo {
        size: size_of::<ScrollInfo>() as u32,
        mask: TRACKED,
        ..ScrollInfo::default()
    };
    // SAFETY: the pointer is valid.
    match host(window) {
        Some(_) => info.tracked = high(wparam) & 0xFFFF,
        None => _ = unsafe { GetScrollInfo(window, is_vertical as i32, &mut info) },
    }
    let Some(rich) = rich(window) else { return };
    let old = rich.scroll;
    if is_vertical {
        rich.scroll_by(wparam & 0xFFFF, info.tracked);
    } else {
        const STEP: i32 = 20;
        let page = rich.area().width();
        let x = match wparam & 0xFFFF {
            0 => old.x - STEP,
            1 => old.x + STEP,
            2 => old.x - page,
            3 => old.x + page,
            4 | 5 => info.tracked,
            6 => 0,
            7 => i32::MAX,
            _ => return,
        };
        rich.scroll_to(x, old.y);
    }
    if rich.scroll != old && rich.events & event::SCROLL != 0 {
        let code = match is_vertical {
            true => en::VERTICAL_SCROLL,
            false => en::HORIZONTAL_SCROLL,
        };
        command(window, code);
    }
}

/// `WM_SETFONT`: applies to the whole text.
fn set_font(window: u64, font: u64) {
    const ITALIC: usize = 20;
    const WEIGHT: usize = 16;
    let mut data = [0u8; size_of::<LogFont>()];
    // SAFETY: what is stated fits.
    let size = unsafe {
        let font = crate::draw::font_or_default(font);
        GetObjectW(font, data.len() as i32, data.as_mut_ptr())
    };
    let Some(rich) = rich(window) else { return };
    rich.font = font;
    if size as usize != data.len() {
        return;
    }
    let number = |at: usize| i32::from_le_bytes(data[at..at + 4].try_into().unwrap());
    let mut name = [0; 32];
    for (unit, pair) in name.iter_mut().zip(data[28..].as_chunks::<2>().0) {
        *unit = u16::from_le_bytes(*pair);
    }
    let face = rich.faces.number(&name);
    let height = match number(0) {
        0 => rich.normal.height,
        height => (height.abs() * 1440 + rich.fonts.dpi / 2) / rich.fonts.dpi,
    };
    let change = |letter: &mut Letter| {
        letter.face = face;
        letter.height = height;
        letter.set_weight(number(WEIGHT).clamp(0, 1000) as u16);
        letter.set(effect::ITALIC, data[ITALIC] != 0);
        letter.set(effect::UNDERLINE, data[ITALIC + 1] != 0);
        letter.set(effect::STRIKE_OUT, data[ITALIC + 2] != 0);
        letter.charset = data[ITALIC + 3];
        letter.pitch = data[ITALIC + 7];
    };
    change(&mut rich.normal);
    let end = rich.document.text().len();
    rich.document.change_letters(0, end, change);
    rich.arrange();
}

/// `EM_SETCHARFORMAT`.
unsafe fn set_letters(window: u64, scope: u64, lparam: u64) -> u64 {
    const SELECTION: u64 = 1;
    const WORD: u64 = 2;
    const ALL: u64 = 4;
    let Some(rich) = rich(window) else { return 0 };
    let Some(asked) = (unsafe { read_letter(lparam, &mut rich.faces) }) else {
        return 0;
    };
    if scope & ALL != 0 {
        asked.apply(&mut rich.normal);
        let end = rich.document.text().len();
        rich.format_letters(0, end, |letter| asked.apply(letter));
        rich.todo.selection = true;
        return 1;
    }
    if scope & SELECTION == 0 {
        // What had the default format also changes.
        let old = rich.normal;
        asked.apply(&mut rich.normal);
        let new = rich.normal;
        let end = rich.document.text().len();
        let change = |letter: &mut Letter| {
            if *letter == old {
                *letter = new;
            }
        };
        rich.document.change_letters(0, end, change);
        rich.arrange();
        return 1;
    }
    if rich.is_plain || !may_change(window, (em::SET_CHAR_FORMAT, scope, lparam)) {
        return 0;
    }
    let Some(rich) = self::rich(window) else {
        return 0;
    };
    let (mut from, mut to) = rich.range();
    if from == to && scope & WORD != 0 {
        let text = rich.document.text();
        let (start, end) = words::around(text, from.min(rich.document.length()));
        // Only if the position is inside it.
        if start < from && words::classify(text[start]) == words::class::LETTER {
            (from, to) = (start, end);
        }
    }
    if from == to {
        let mut letter = rich.typing_letter();
        asked.apply(&mut letter);
        rich.typing = Some(letter);
        rich.todo.view = true;
    } else {
        rich.format_letters(from, to, |letter| asked.apply(letter));
    }
    // The selection is the same, but it no longer looks the same.
    rich.todo.selection = true;
    1
}

/// `FINDTEXTEX`.
#[repr(C, packed(4))]
struct Search {
    range: [i32; 2],
    text: u64,
    found: [i32; 2],
}

/// `TEXTRANGE`.
#[repr(C, packed(4))]
struct TextRange {
    range: [i32; 2],
    text: u64,
}

/// `GETTEXTEX`.
#[repr(C)]
struct TextAsked {
    size: u32,
    flags: u32,
    page: u32,
    default: u64,
    used: u64,
}

const UNICODE: u32 = 1200;

impl Rich {
    /// Sets a text that may be RTF.
    fn put_any(&mut self, text: &[u16], is_chosen: bool, keep: bool) {
        let head = text.iter().take(16).map(|&unit| unit as u8);
        if rtf::is_rtf(&head.collect::<Vec<u8>>()) {
            let bytes = pages::encode(pages::LATIN, text);
            self.load_rtf(&bytes, is_chosen);
        } else {
            self.put_text(text, is_chosen, keep);
        }
        if !keep {
            self.history.forget();
        }
    }

    /// Scrolls as a scroll bar asks.
    fn scroll_by(&mut self, code: u64, tracked: i32) {
        let (x, y) = (self.scroll.x, self.scroll.y);
        let line = self.layout.line_at(y);
        let lines = &self.layout.lines;
        match code {
            0 => {
                // To the start of this one, or of the previous one.
                let is_cut = lines[line].top < y;
                let top = lines[line.saturating_sub(!is_cut as usize)].top;
                let height = lines[line].height;
                self.scroll_to(x, if is_cut { y - height } else { top });
            }
            1 => self.scroll_to(x, y + lines[line].height),
            2 => self.turn_page(false),
            3 => self.turn_page(true),
            4 | 5 => self.scroll_to(x, tracked),
            6 => self.scroll_to(x, 0),
            7 => self.scroll_to(x, i32::MAX),
            _ => {}
        }
    }

    /// Selects with the positions of `EM_SETSEL`. Returns where it ends.
    fn choose(&mut self, first: i32, last: i32) -> u64 {
        let length = self.document.length();
        let (first, last) = match first {
            // It stays at the caret.
            -1 => (self.caret as i64, self.caret as i64),
            _ => {
                let place = |at: i32| if at < 0 { i64::MAX } else { at as i64 };
                (place(first), place(last))
            }
        };
        let (from, to) = (first.min(last), first.max(last));
        let (from, to) = match from >= length as i64 {
            true => (length, length),
            false if to > length as i64 => (from as usize, length + 1),
            false => (from as usize, to as usize),
        };
        // In reverse, the caret stays in front.
        match first > last {
            true => self.select(to, from),
            false => self.select(from, to),
        }
        self.todo.show = true;
        to as u64
    }

    /// The line of a number that may be -1.
    fn line_number(&self, wparam: u64) -> usize {
        match wparam as i32 {
            -1 => self.layout.line_of(self.caret, self.at_end),
            line => line as u32 as usize,
        }
    }

    unsafe fn find(&self, flags: u64, asked: &Search) -> Option<(usize, usize)> {
        let wanted = unsafe { text_at(asked.text) };
        let [first, last] = asked.range;
        let at = words::find(self.document.text(), &wanted, flags, first, last)?;
        Some((at, at + wanted.len()))
    }

    unsafe fn edit_message(&mut self, message: u32, wparam: u64, lparam: u64) -> u64 {
        const E_INVALIDARG: u64 = 0xFFFF_FFFF_8007_0057;
        const E_UNEXPECTED: u64 = 0xFFFF_FFFF_8000_FFFF;
        let length = self.document.length();
        unsafe {
            match message {
                // Selection.
                em::GET_SEL => {
                    let (from, to) = self.range();
                    for (target, value) in [(wparam, from), (lparam, to)] {
                        if target != 0 {
                            *(target as *mut u32) = value as u32;
                        }
                    }
                    let most = |at: usize| at.min(0xFFFF) as u64;
                    most(from) | most(to) << 16
                }
                em::SET_SEL => self.choose(wparam as i32, lparam as i32),
                em::EX_GET_SEL => {
                    let (from, to) = self.range();
                    (lparam as *mut [i32; 2]).write_unaligned([from as i32, to as i32]);
                    0
                }
                em::EX_SET_SEL => {
                    let [first, last] = (lparam as *const [i32; 2]).read_unaligned();
                    self.choose(first, last)
                }
                em::HIDE_SELECTION => {
                    self.hides_selection = wparam != 0;
                    let (from, to) = self.range();
                    self.dirty_range(from, to);
                    0
                }
                em::SELECTION_TYPE => selection_type(self) as u64,
                em::GET_SEL_TEXT => {
                    let (from, to) = self.range();
                    let text = &self.document.text()[from..to.min(length)];
                    give(text, lparam, usize::MAX)
                }

                // Lines and positions.
                em::LINE_COUNT => self.layout.lines.len() as u64,
                em::LINE_INDEX => {
                    let line = self.line_number(wparam);
                    let line = self.layout.lines.get(line);
                    line.map_or(NONE, |line| line.start as u64)
                }
                em::LINE_LENGTH => {
                    let visible = |line: usize| {
                        let line = &self.layout.lines[line];
                        let text = &self.document.text()[line.start..line.end];
                        let has_end = matches!(text.last(), Some(&(END | 0x0B)));
                        (line.start, line.end - has_end as usize)
                    };
                    if wparam as i32 == -1 {
                        // What is not selected of the lines of the selection.
                        let (from, to) = self.range();
                        let first = visible(self.layout.line_of(from, false));
                        let last = visible(self.layout.line_of(to, false));
                        return (from - first.0 + last.1.saturating_sub(to)) as u64;
                    }
                    let at = wparam as usize;
                    if at > length {
                        return 0;
                    }
                    let (start, end) = visible(self.layout.line_of(at, false));
                    (end - start) as u64
                }
                em::GET_LINE => {
                    let Some(line) = self.layout.lines.get(wparam as i32 as u32 as usize) else {
                        return 0;
                    };
                    let target = lparam as *mut u16;
                    let room = target.read_unaligned() as usize;
                    let text = &self.document.text()[line.start..line.end];
                    let count = text.len().min(room);
                    target.copy_from_nonoverlapping(text.as_ptr(), count);
                    if count < room {
                        *target.add(count) = 0;
                    }
                    count as u64
                }
                em::LINE_FROM_CHAR | em::EX_LINE_FROM_CHAR => {
                    let at = match message {
                        em::LINE_FROM_CHAR => wparam as i32,
                        _ => lparam as i32,
                    };
                    let at = match at {
                        -1 => self.range().0,
                        at => (at as u32 as usize).min(length),
                    };
                    self.layout.line_of(at, false) as u64
                }
                em::FIRST_LINE => self.layout.line_at(self.scroll.y) as u64,
                em::POS_FROM_CHAR => {
                    // The point goes first, except in the old form, which returns it.
                    let is_new = wparam > 0xFFFF_FFFF || lparam < wparam;
                    let at = if is_new { lparam } else { wparam };
                    let at = (at as u32 as usize).min(length);
                    let line = self.layout.line_of(at, false);
                    let top = self.layout.lines[line].top;
                    let (x, origin) = (self.x_of(at, false), self.origin());
                    let place = Point {
                        x: origin.x + x,
                        y: origin.y + top,
                    };
                    if !is_new {
                        return pack(place.x, place.y);
                    }
                    *(wparam as *mut Point) = place;
                    0
                }
                em::CHAR_FROM_POS if lparam == 0 => 0,
                em::CHAR_FROM_POS => {
                    let at = *(lparam as *const Point);
                    self.at_point(at.x, at.y).0 as u64
                }
                em::FIND_WORD_BREAK => {
                    let at = (lparam as usize).min(length);
                    let text = self.document.text();
                    match wparam {
                        0 | 6 => words::around(text, at).0 as u64,
                        1 | 7 => words::around(text, at).1 as u64,
                        2 => (words::classify(text[at]) & words::class::IS_BREAK != 0) as u64,
                        3 => words::classify(text[at]) as u64,
                        4 => words::left(text, at) as u64,
                        5 => words::right(text, at) as u64,
                        _ => 0,
                    }
                }

                // Desplazamiento.
                em::SCROLL => {
                    let old = self.layout.line_at(self.scroll.y);
                    self.scroll_by(wparam, 0);
                    let moved = self.layout.line_at(self.scroll.y) as i64 - old as i64;
                    1 << 16 | moved as i16 as u16 as u64
                }
                em::LINE_SCROLL => {
                    let first = self.layout.line_at(self.scroll.y);
                    // One cut off at the top no longer counts.
                    let is_cut = self.layout.lines[first].top < self.scroll.y;
                    let line = first as i64 + is_cut as i64 + lparam as i32 as i64;
                    let line = line.clamp(0, self.layout.lines.len() as i64 - 1) as usize;
                    let y = self.layout.lines[line].top;
                    self.scroll_to(self.scroll.x, y);
                    1
                }
                em::SCROLL_CARET => {
                    self.todo.must_show = true;
                    0
                }
                em::GET_SCROLL_POS => {
                    *(lparam as *mut Point) = self.scroll;
                    1
                }
                em::SET_SCROLL_POS => {
                    let at = *(lparam as *const Point);
                    self.scroll_to(at.x, at.y);
                    1
                }
                em::SHOW_SCROLL_BAR => {
                    const VERTICAL: u64 = 1;
                    const BOTH: u64 = 3;
                    let on = lparam != 0;
                    if matches!(wparam, VERTICAL | BOTH) {
                        self.bars.1 = on;
                    }
                    if matches!(wparam, 0 | BOTH) {
                        self.bars.0 = on;
                    }
                    self.todo.view = true;
                    0
                }

                // Texto.
                em::GET_TEXT_RANGE => {
                    let asked = &*(lparam as *const TextRange);
                    let [first, last] = asked.range;
                    let last = if last < 0 { length } else { last as usize };
                    let last = last.min(length);
                    if first < 0 || first as usize >= last {
                        if asked.text != 0 {
                            *(asked.text as *mut u16) = 0;
                        }
                        return 0;
                    }
                    let text = &self.document.text()[first as usize..last];
                    let target = asked.text as *mut u16;
                    target.copy_from_nonoverlapping(text.as_ptr(), text.len());
                    *target.add(text.len()) = 0;
                    text.len() as u64
                }
                em::GET_TEXT_EX => self.text_ex(&*(wparam as *const TextAsked), lparam),
                em::GET_TEXT_LENGTH_EX => {
                    const CRLF: u32 = 1;
                    const PRECISE: u32 = 2;
                    const CLOSE: u32 = 4;
                    const LETTERS: u32 = 8;
                    const BYTES: u32 = 0x10;
                    let [flags, page] = *(wparam as *const [u32; 2]);
                    if flags & (LETTERS | BYTES) == LETTERS | BYTES
                        || flags & (PRECISE | CLOSE) == PRECISE | CLOSE
                    {
                        return E_INVALIDARG;
                    }
                    let text = &self.document.text()[..length];
                    let count = match flags & CRLF {
                        0 => text.len(),
                        _ => with_feeds(text).len(),
                    };
                    // Without saying in what, they are characters.
                    if flags == 0 || flags & LETTERS != 0 {
                        return count as u64;
                    }
                    match page {
                        UNICODE => count as u64 * 2,
                        _ if flags & PRECISE == 0 => count as u64 * 2,
                        _ if flags & CRLF == 0 => pages::encode(page, text).len() as u64,
                        _ => pages::encode(page, &with_feeds(text)).len() as u64,
                    }
                }
                em::SET_TEXT_EX => {
                    const KEEP_UNDO: u32 = 1;
                    const SELECTION: u32 = 2;
                    let [flags, page] = *(wparam as *const [u32; 2]);
                    let bytes = |address: u64| match address {
                        0 => &[][..],
                        _ => core::ffi::CStr::from_ptr(address as *const _).to_bytes(),
                    };
                    let (is_chosen, keep) = (flags & SELECTION != 0, flags & KEEP_UNDO != 0);
                    if page != UNICODE && rtf::is_rtf(bytes(lparam)) {
                        self.load_rtf(bytes(lparam), is_chosen);
                        return 1;
                    }
                    let text = match page {
                        UNICODE => text_at(lparam),
                        0 => pages::guess(bytes(lparam)),
                        _ => pages::decode(page, bytes(lparam)),
                    };
                    let count = clean(&text, self.is_multiline).len() as u64;
                    if is_chosen {
                        self.put_any(&text, true, keep);
                        return count;
                    }
                    if !keep {
                        self.put_any(&text, false, false);
                        return 1;
                    }
                    let text = clean(&text, self.is_multiline);
                    self.typing = Some(self.normal);
                    self.replace_range(Kind::Other, 0, length, text, true);
                    self.select(0, 0);
                    1
                }
                em::FIND_TEXT | em::FIND_TEXT_WIDE => {
                    let asked = &*(lparam as *const Search);
                    self.find(wparam, asked)
                        .map_or(NONE, |found| found.0 as u64)
                }
                em::FIND_TEXT_EX | em::FIND_TEXT_EX_WIDE => {
                    let asked = &mut *(lparam as *mut Search);
                    let found = self.find(wparam, asked);
                    asked.found = found.map_or([-1, -1], |(from, to)| [from as i32, to as i32]);
                    found.map_or(NONE, |found| found.0 as u64)
                }
                em::GET_MODIFY => match self.is_modified {
                    true => NONE,
                    false => 0,
                },
                em::SET_MODIFY => {
                    self.is_modified = wparam != 0;
                    0
                }
                em::LIMIT_TEXT | em::EX_LIMIT_TEXT => {
                    let limit = if message == em::LIMIT_TEXT {
                        wparam
                    } else {
                        lparam
                    };
                    self.limit = match limit as u32 {
                        0 => 0x1_0000,
                        limit => limit.min(0x7FFF_FFFE) as usize,
                    };
                    0
                }
                em::GET_LIMIT => self.limit as u64,

                // Deshacer.
                em::CAN_UNDO => self.history.can_undo() as u64,
                em::CAN_REDO => self.history.can_redo() as u64,
                em::UNDO => self.undo(false) as u64,
                em::REDO => self.undo(true) as u64,
                em::UNDO_NAME => self.history.undo_name(),
                em::REDO_NAME => self.history.redo_name(),
                em::EMPTY_UNDO => {
                    self.history.forget();
                    0
                }
                em::STOP_GROUP_TYPING => {
                    self.history.close();
                    0
                }
                em::SET_UNDO_LIMIT => {
                    self.history.set_limit(wparam as u32 as usize);
                    wparam
                }

                // Formato.
                em::GET_CHAR_FORMAT => {
                    const ALL: u32 = 0xFFFF_FFFF;
                    let (from, to) = self.range();
                    let mut mask = ALL;
                    let mut letter = self.normal;
                    if wparam & 1 != 0 {
                        let mut letters = self.document.letters(from, to).map(|run| run.2);
                        letter = letters.next().unwrap_or_else(|| self.typing_letter());
                        for other in letters {
                            mask &= !letter.difference(&other);
                            letter = other;
                        }
                        if letter.has(effect::FIXED_LINK) {
                            // The link command is not visible, but that is not reported.
                            letter.set(effect::HIDDEN, false);
                        }
                    }
                    write_letter(lparam, &Asked { mask, letter }, &self.faces) as u64
                }
                em::GET_PARA_FORMAT => {
                    let (first, end) = self.chosen_paragraphs();
                    let formats = (first..end).map(|index| &**self.document.paragraph(index));
                    self.document.paragraph(first).write(lparam, formats) as u64
                }
                em::SET_FONT_SIZE => {
                    let change = wparam as i32;
                    let resize =
                        |letter: &mut Letter| letter.height = resized(letter.height, change);
                    let (from, to) = self.range();
                    if from == to {
                        let mut letter = self.typing_letter();
                        resize(&mut letter);
                        self.typing = Some(letter);
                        self.todo.view = true;
                    } else {
                        self.format_letters(from, to, resize);
                    }
                    1
                }
                em::SET_BACK_COLOR => {
                    let old = self.back.unwrap_or(theme::window());
                    self.back = (wparam == 0).then_some(lparam as u32 & 0xFF_FFFF);
                    self.dirty(0, i32::MAX);
                    old as u64
                }
                em::GET_ZOOM => {
                    let (up, down) = match self.fonts.zoom {
                        (1, 1) => (0, 0),
                        zoom => zoom,
                    };
                    *(wparam as *mut i32) = up;
                    *(lparam as *mut i32) = down;
                    1
                }
                em::SET_ZOOM => {
                    const MOST: i32 = 64;
                    let (up, down) = (wparam as i32, lparam as i32);
                    if (up, down) == (0, 0) {
                        self.set_zoom(1, 1);
                        return 1;
                    }
                    let is_good = up > 0
                        && down > 0
                        && (up as i64) < down as i64 * MOST as i64
                        && (up as i64 * MOST as i64) > down as i64;
                    if is_good {
                        self.set_zoom(up, down);
                    }
                    is_good as u64
                }

                // How it behaves.
                em::GET_EVENT_MASK => self.events as u64,
                em::SET_EVENT_MASK => core::mem::replace(&mut self.events, lparam as u32) as u64,
                em::GET_OPTIONS => self.options as u64,
                em::SET_OPTIONS => {
                    let new = lparam as u32;
                    let options = match wparam {
                        1 => new,
                        2 => self.options | new,
                        3 => self.options & new,
                        4 => self.options ^ new,
                        _ => return self.options as u64,
                    };
                    self.set_options(options);
                    self.options as u64
                }
                em::SET_READ_ONLY => {
                    let options = match wparam {
                        0 => self.options & !es::READ_ONLY,
                        _ => self.options | es::READ_ONLY,
                    };
                    self.set_options(options);
                    1
                }
                em::GET_PASSWORD => self.password as u64,
                em::SET_PASSWORD => {
                    self.password = wparam as u16;
                    self.arrange();
                    0
                }
                em::SET_TEXT_MODE => {
                    const PLAIN: u64 = 1;
                    if length > 0 {
                        return E_UNEXPECTED;
                    }
                    self.is_plain = wparam & PLAIN != 0;
                    0
                }
                em::GET_TEXT_MODE => {
                    // With several undo steps, and with all characters.
                    const USUAL: u64 = 0x28;
                    USUAL | if self.is_plain { 1 } else { 2 }
                }
                em::AUTO_URL_DETECT => {
                    self.finds_links = wparam != 0;
                    0
                }
                em::GET_AUTO_URL_DETECT => self.finds_links as u64,
                em::SET_TARGET_DEVICE => {
                    // All that counts is whether it wraps: the rest is for printing.
                    self.wraps = self.is_multiline && lparam == 0;
                    self.arrange();
                    1
                }
                em::GET_EDIT_STYLE => self.edit_style as u64,
                em::SET_EDIT_STYLE => {
                    let mask = lparam as u32;
                    self.edit_style = self.edit_style & !mask | wparam as u32 & mask;
                    self.edit_style as u64
                }
                em::GET_LANG_OPTIONS => self.languages as u64,
                em::SET_LANG_OPTIONS => {
                    self.languages = lparam as u32;
                    1
                }
                em::GET_TYPOGRAPHY => self.typography as u64,
                em::SET_TYPOGRAPHY => {
                    let mask = lparam as u32;
                    self.typography = self.typography & !mask | wparam as u32 & mask;
                    1
                }

                // Margins.
                em::GET_RECT => {
                    *(lparam as *mut Rect) = self.area();
                    0
                }
                em::SET_RECT | em::SET_RECT_QUIET => {
                    let all = client(self.window);
                    self.insets = match lparam {
                        0 => Rect::new(1, 0, 1, 0),
                        _ => {
                            let area = &*(lparam as *const Rect);
                            let (right, bottom) =
                                (all.right - area.right, all.bottom - area.bottom);
                            Rect::new(area.left, area.top, right, bottom)
                        }
                    };
                    self.arrange();
                    0
                }
                em::GET_MARGINS => pack(self.insets.left, self.insets.right),
                em::SET_MARGINS => {
                    const USE_FONT: i32 = -1;
                    let side = |value: i32| if value == USE_FONT { 1 } else { value };
                    if wparam & 1 != 0 {
                        self.insets.left = side(low(lparam));
                    }
                    if wparam & 2 != 0 {
                        self.insets.right = side(high(lparam));
                    }
                    self.arrange();
                    0
                }

                // Printer and objects.
                em::FORMAT_RANGE => {
                    if lparam == 0 {
                        self.printing = None;
                        return 0;
                    }
                    let asked = &mut *(lparam as *mut print::Asked);
                    self.format_range(asked, wparam != 0) as u64
                }
                em::DISPLAY_BAND => {
                    if lparam == 0 {
                        return 0;
                    }
                    self.display_band(&*(lparam as *const Rect)) as u64
                }
                em::GET_OLE_INTERFACE => {
                    *(lparam as *mut u64) = match host(self.window) {
                        Some(_) => {
                            const ANY: u128 = 0;
                            let face = self.face(ANY);
                            object::add_reference(face);
                            face
                        }
                        None => ole::create(self.model.clone()),
                    };
                    1
                }
                em::SET_OLE_CALLBACK => {
                    if lparam != 0 {
                        object::add_reference(lparam);
                    }
                    let old = core::mem::replace(&mut self.ole, lparam);
                    object::release(old);
                    1
                }
                _ => 0,
            }
        }
    }

    fn set_options(&mut self, options: u32) {
        const IN_STYLE: u32 =
            0xC0 | es::KEEP_SELECTION | es::READ_ONLY | es::WANT_RETURN | es::SELECTION_BAR;
        const EXTRA: u32 = 0x8001;
        self.options = options & (IN_STYLE | EXTRA);
        set_style(
            self.window,
            style_of(self.window) & !IN_STYLE | options & IN_STYLE,
        );
        self.arrange();
    }

    /// `EM_GETTEXTEX`.
    unsafe fn text_ex(&self, asked: &TextAsked, target: u64) -> u64 {
        const CRLF: u32 = 1;
        const SELECTION: u32 = 2;
        const NO_HIDDEN: u32 = 8;
        let (from, to) = match asked.flags & SELECTION {
            0 => (0, self.document.length()),
            _ => (self.range().0, self.range().1.min(self.document.length())),
        };
        let mut text = Vec::with_capacity(to.saturating_sub(from));
        for (from, to, letter) in self.document.letters(from, to) {
            if asked.flags & NO_HIDDEN == 0 || !letter.has(effect::HIDDEN) {
                text.extend_from_slice(&self.document.text()[from..to]);
            }
        }
        if asked.flags & CRLF != 0 {
            text = with_feeds(&text);
        }
        if asked.page == UNICODE {
            return unsafe { give(&text, target, asked.size as usize / 2) };
        }
        let page = if asked.page == 0 {
            pages::LATIN
        } else {
            asked.page
        };
        let bytes = pages::encode(page, &text);
        let room = asked.size as usize;
        if target == 0 || room == 0 {
            return 0;
        }
        let mut count = bytes.len().min(room - 1);
        // A character is not split.
        let is_middle =
            |at: usize| page == pages::UTF8 && bytes.get(at).is_some_and(|b| b >> 6 == 2);
        while count > 0 && is_middle(count) {
            count -= 1;
        }
        let target = target as *mut u8;
        unsafe {
            target.copy_from_nonoverlapping(bytes.as_ptr(), count);
            *target.add(count) = 0;
        }
        count as u64
    }
}

/// `EM_SETFONTSIZE`: adds some points and moves to the next of the common sizes.
fn resized(height: i32, change: i32) -> i32 {
    const POINT: i32 = 20;
    const MOST: i32 = 1638;
    const BIG: [i32; 5] = [28, 36, 48, 72, 80];
    let size = (height / POINT).saturating_add(change).clamp(1, MOST);
    let is_up = change > 0;
    let size = match size {
        ..=12 => size,
        // The even ones.
        13..=28 => size + if is_up { size % 2 } else { -(size % 2) },
        29..=80 if is_up => BIG.into_iter().find(|&big| big >= size).unwrap_or(size),
        29..=80 => BIG.into_iter().rfind(|&big| big <= size).unwrap_or(size),
        // And the tens.
        _ if is_up => (size + 9) / 10 * 10,
        _ => size / 10 * 10,
    };
    size.min(MOST) * POINT
}
