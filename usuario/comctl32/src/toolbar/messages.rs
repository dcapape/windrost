//! Messages of the toolbar.

use super::*;
use crate::base::{give_text, length_in, read_text, shared};
use crate::draw::{paint, prefix_of};

mod tb {
    pub const ENABLE: u32 = 0x401;
    pub const CHECK: u32 = 0x402;
    pub const PRESS: u32 = 0x403;
    pub const HIDE: u32 = 0x404;
    pub const HALF: u32 = 0x405;
    pub const MARK: u32 = 0x406;
    pub const IS_ENABLED: u32 = 0x409;
    pub const IS_MARKED: u32 = 0x40E;
    pub const SET_STATE: u32 = 0x411;
    pub const STATE: u32 = 0x412;
    pub const ADD_BITMAP: u32 = 0x413;
    pub const ADD_A: u32 = 0x414;
    pub const INSERT_A: u32 = 0x415;
    pub const DELETE: u32 = 0x416;
    pub const BUTTON: u32 = 0x417;
    pub const COUNT: u32 = 0x418;
    pub const TO_INDEX: u32 = 0x419;
    pub const SAVE_A: u32 = 0x41A;
    pub const CUSTOMIZE: u32 = 0x41B;
    pub const ADD_STRING_A: u32 = 0x41C;
    pub const RECT: u32 = 0x41D;
    pub const RAW_SIZE: u32 = 0x41E;
    pub const SET_SIZE: u32 = 0x41F;
    pub const SET_BITMAP_SIZE: u32 = 0x420;
    pub const AUTO_SIZE: u32 = 0x421;
    pub const TIPS: u32 = 0x423;
    pub const SET_TIPS: u32 = 0x424;
    pub const SET_PARENT: u32 = 0x425;
    pub const ROWS: u32 = 0x428;
    pub const BITMAP_FLAGS: u32 = 0x429;
    pub const SET_COMMAND: u32 = 0x42A;
    pub const CHANGE_IMAGE: u32 = 0x42B;
    pub const IMAGE: u32 = 0x42C;
    pub const TEXT_A: u32 = 0x42D;
    pub const SET_INDENT: u32 = 0x42F;
    pub const SET_IMAGES: u32 = 0x430;
    pub const IMAGES: u32 = 0x431;
    pub const LOAD_IMAGES: u32 = 0x432;
    pub const RECT_OF: u32 = 0x433;
    pub const SET_HOT_IMAGES: u32 = 0x434;
    pub const HOT_IMAGES: u32 = 0x435;
    pub const SET_DISABLED_IMAGES: u32 = 0x436;
    pub const DISABLED_IMAGES: u32 = 0x437;
    pub const SET_STYLE: u32 = 0x438;
    pub const STYLE: u32 = 0x439;
    pub const SIZE: u32 = 0x43A;
    pub const SET_WIDTHS: u32 = 0x43B;
    pub const SET_TEXT_ROWS: u32 = 0x43C;
    pub const TEXT_ROWS: u32 = 0x43D;
    pub const INFO_W: u32 = 0x43F;
    pub const SET_INFO_W: u32 = 0x440;
    pub const INFO_A: u32 = 0x441;
    pub const SET_INFO_A: u32 = 0x442;
    pub const INSERT_W: u32 = 0x443;
    pub const ADD_W: u32 = 0x444;
    pub const HIT_TEST: u32 = 0x445;
    pub const SET_TEXT_OPTIONS: u32 = 0x446;
    pub const HOT: u32 = 0x447;
    pub const SET_HOT: u32 = 0x448;
    pub const TEXT_W: u32 = 0x44B;
    pub const SAVE_W: u32 = 0x44C;
    pub const ADD_STRING_W: u32 = 0x44D;
    pub const ACCELERATOR_A: u32 = 0x44E;
    pub const INSERT_MARK: u32 = 0x44F;
    pub const SET_INSERT_MARK: u32 = 0x450;
    pub const MOVE: u32 = 0x452;
    pub const WHOLE: u32 = 0x453;
    pub const SET_EXTENDED: u32 = 0x454;
    pub const EXTENDED: u32 = 0x455;
    pub const PADDING: u32 = 0x456;
    pub const SET_PADDING: u32 = 0x457;
    pub const SET_MARK_COLOR: u32 = 0x458;
    pub const MARK_COLOR: u32 = 0x459;
    pub const ACCELERATOR_W: u32 = 0x45A;
    pub const STRING_W: u32 = 0x45B;
    pub const STRING_A: u32 = 0x45C;
    pub const IDEAL: u32 = 0x463;
    pub const DROPDOWN_RECT: u32 = 0x467;
    pub const SET_PRESSED_IMAGES: u32 = 0x468;
    pub const PRESSED_IMAGES: u32 = 0x469;
}

/// `TBBUTTONINFO`.
#[repr(C)]
struct Info {
    size: u32,
    mask: u32,
    command: i32,
    image: i32,
    state: u8,
    style: u8,
    width: u16,
    data: u64,
    text: u64,
    room: i32,
}

mod field {
    pub const IMAGE: u32 = 0x1;
    pub const TEXT: u32 = 0x2;
    pub const STATE: u32 = 0x4;
    pub const STYLE: u32 = 0x8;
    pub const DATA: u32 = 0x10;
    pub const COMMAND: u32 = 0x20;
    pub const SIZE: u32 = 0x40;
    /// The position of the button is given, not its command.
    pub const BY_INDEX: u32 = 0x8000_0000;
}

const NOTHING: u64 = u64::MAX;

pub unsafe fn insert(window: u64, at: usize, raw: &Raw, is_narrow: bool) {
    /// Below this they are text numbers, not addresses.
    const NUMBERS: i64 = 0x1_0000;
    let Some(found) = bar(window) else {
        return;
    };
    let is_text = raw.style & kind::SEPARATOR == 0 && !(-1..NUMBERS).contains(&raw.text);
    let mut button = Button {
        image: raw.image,
        command: raw.command,
        state: raw.state,
        style: raw.style,
        data: raw.data,
        given: raw.text,
        text: is_text.then(|| unsafe { read_text(raw.text as u64, is_narrow) }),
        asked: 0,
        own: 0,
        area: Rect::default(),
    };
    button.own = found.measure(&button, style_of(window));
    if found.owns_tips && !button.has(kind::SEPARATOR) {
        tip::add(found.tips, window, button.command as u64);
    }
    let at = at.min(found.buttons.len());
    found.buttons.insert(at, button);
    if found.arrow_room.x != found.room(style_of(window)).x {
        found.measure_all(window);
    }
}

/// Adds texts: consecutive, with two nulls at the end, or those of a resource.
unsafe fn add_strings(found: &mut Bar, instance: u64, given: u64, is_narrow: bool) -> usize {
    const NUMBERS: u64 = 0x1_0000;
    const MOST: usize = 1024;
    let first = found.strings.len();
    if instance != 0 && given < NUMBERS {
        let mut buffer = alloc::vec![0u16; MOST];
        let room = MOST as i32;
        let count = unsafe { LoadStringW(instance, given as u32, buffer.as_mut_ptr(), room) };
        buffer.truncate(count.max(0) as usize);
        // The first character is the separator.
        if let Some((&separator, rest)) = buffer.split_first() {
            let parts = rest.split(|&unit| unit == separator);
            let parts = parts.filter(|part| !part.is_empty());
            found.strings.extend(parts.map(<[u16]>::to_vec));
        }
        return first;
    }
    let mut at = given;
    unsafe {
        while at != 0 {
            let (length, step) = match is_narrow {
                true => (core::ffi::CStr::from_ptr(at as *const _).count_bytes(), 1),
                false => (read_text(at, false).len(), 2),
            };
            if length == 0 {
                break;
            }
            found.strings.push(read_text(at, is_narrow));
            at += (length as u64 + 1) * step;
        }
    }
    first
}

fn set_images(window: u64, which: usize, group: u32, images: u64) -> u64 {
    let Some(found) = bar(window) else {
        return 0;
    };
    let lists = &mut found.images[which];
    let old = match lists.iter_mut().find(|(id, _)| *id == group) {
        Some((_, old)) => core::mem::replace(old, images),
        None => {
            lists.push((group, images));
            0
        }
    };
    lists.retain(|&(_, images)| images != 0);
    if which == 0 {
        found.measure_all(window);
    }
    redraw(window);
    old
}

fn images_of(found: &Bar, which: usize, group: u64) -> u64 {
    found.images[which]
        .iter()
        .find(|&&(id, _)| id as u64 == group)
        .map_or(0, |&(_, images)| images)
}

/// The button whose underlined letter is the given one.
fn accelerator(found: &Bar, unit: u16) -> Option<&Button> {
    let wanted = crate::base::lower(&[unit]).first().copied();
    found.buttons.iter().find(|button| {
        !button.has(kind::SEPARATOR | kind::NO_PREFIX)
            && !button.is(is::HIDDEN)
            && prefix_of(&found.text_of(button)) == wanted
    })
}

/// A tooltip asks for the text of a button.
unsafe fn give_tip(window: u64, w: u64, l: u64) -> u64 {
    // `NMTBGETINFOTIP`.
    #[repr(C)]
    struct Tip {
        header: Notice,
        text: u64,
        room: i32,
        command: i32,
        data: u64,
    }
    /// Where the text goes in `NMTTDISPINFO`.
    const TEXT: u64 = 24;
    const ROOM: usize = 1024;
    let Some(found) = bar(window) else {
        return 0;
    };
    let command = w as i32;
    let Some(at) = found.index_of(command) else {
        return 0;
    };
    let style = style_of(window);
    let button = &found.buttons[at];
    // The one that does not fit on the button is shown here.
    let hidden = match found.shown_text(button, style).is_empty() {
        true => without_prefix(&found.text_of(button)),
        false => Vec::new(),
    };
    let mut buffer = alloc::vec![0u16; ROOM];
    let mut asked = Tip {
        header: Notice::default(),
        text: buffer.as_mut_ptr() as u64,
        room: ROOM as i32,
        command,
        data: button.data,
    };
    let is_wide = found.is_wide;
    tell(window, form(window, tbn::GET_TIP), &mut asked);
    let mut text = unsafe { read_text(asked.text, !is_wide) };
    if text.is_empty() {
        text = hidden;
    }
    if text.is_empty() {
        return send(target_of(window), wm::NOTIFY, w, l);
    }
    let Some(found) = bar(window) else {
        return 0;
    };
    found.tip_text = text.into_iter().chain([0]).collect();
    // SAFETY: it is the structure of the notification, in the form requested when asking.
    unsafe { *((l + TEXT) as *mut u64) = found.tip_text.as_ptr() as u64 };
    0
}

pub unsafe fn handle(window: u64, message: u32, w: u64, l: u64) -> u64 {
    let Some(found) = bar(window) else {
        return 0;
    };
    // The messages of a button give its command.
    let by_command = found.index_of(w as i32);
    unsafe {
        match message {
            wm::CREATE => 0,
            wm::DESTROY => {
                let count = found.buttons.len();
                for at in 0..count {
                    tell_button(window, tbn::DELETING, at);
                }
                if let Some(found) = bar(window) {
                    if found.owns_tips {
                        DestroyWindow(found.tips);
                    }
                    if found.bitmaps != 0 {
                        crate::images::ImageList_Destroy(found.bitmaps);
                    }
                }
                0
            }
            wm::NOTIFY_FORMAT => {
                const NARROW: u64 = 1;
                const WIDE: u64 = 2;
                const QUERY: u64 = 3;
                const AGAIN: u64 = 4;
                if l == AGAIN {
                    found.is_wide = wants_wide(window, parent_of(window));
                }
                // Tooltips are always answered in the wide form.
                match found.is_wide || l == QUERY {
                    true => WIDE,
                    false => NARROW,
                }
            }
            wm::SET_UNICODE => core::mem::replace(&mut found.is_wide, w != 0) as u64,
            wm::GET_UNICODE => found.is_wide as u64,
            wm::NOTIFY => {
                let code = (*(l as *const Notice)).code;
                if found.tips != 0
                    && (*(l as *const Notice)).window == found.tips
                    && matches!(code, tip::ttn::GET_INFO_A | tip::ttn::GET_INFO_W)
                {
                    return give_tip(window, w, l);
                }
                send(parent_of(window), message, w, l)
            }
            wm::COMMAND => send(parent_of(window), message, w, l),
            wm::SIZE => {
                if style_of(window) & style::NO_RESIZE == 0 && !found.is_sizing {
                    found.is_sizing = true;
                    auto_size(window);
                    if let Some(found) = bar(window) {
                        found.is_sizing = false;
                    }
                } else {
                    found.arrange(window);
                    redraw(window);
                }
                0
            }
            wm::NC_CALC_SIZE => {
                let result = DefWindowProcW(window, message, w, l);
                if style_of(window) & style::NO_DIVIDER == 0 {
                    (*(l as *mut Rect)).top += DIVIDER;
                }
                result
            }
            wm::STYLE_CHANGED => {
                found.measure_all(window);
                redraw(window);
                0
            }
            wm::SET_FONT => {
                found.font = w;
                found.measure_all(window);
                redraw(window);
                0
            }
            wm::GET_FONT => found.font,
            wm::ENABLE => {
                redraw(window);
                0
            }
            wm::GET_DIALOG_CODE => {
                const ARROWS: u64 = 1;
                const CHARACTERS: u64 = 0x80;
                ARROWS | CHARACTERS
            }
            wm::SET_FOCUS => {
                if found.hot < 0 {
                    key_down(window, key::RIGHT);
                }
                0
            }
            wm::KILL_FOCUS => {
                found.keeps_hot = false;
                set_hot(window, -1, 0);
                0
            }
            wm::KEY_DOWN => {
                key_down(window, w);
                0
            }
            wm::LEFT_DOWN => {
                left_down(window, w, l);
                0
            }
            wm::LEFT_DOUBLE => {
                let hit = found.hit(low(l), high(l));
                if hit >= 0 {
                    left_down(window, w, l);
                } else if style_of(window) & style::ADJUSTABLE != 0 {
                    custom::customize(window);
                } else {
                    let at = Point {
                        x: low(l),
                        y: high(l),
                    };
                    tell_mouse(window, nm::DOUBLE_CLICK, -1, at);
                }
                0
            }
            wm::LEFT_UP => {
                left_up(window, w, l);
                0
            }
            wm::RIGHT_UP => {
                let at = Point {
                    x: low(l),
                    y: high(l),
                };
                let hit = found.hit(at.x, at.y);
                match tell_mouse(window, nm::RIGHT_CLICK, hit, at) {
                    0 => DefWindowProcW(window, message, w, l),
                    _ => 0,
                }
            }
            wm::MOUSE_MOVE => {
                mouse_move(window, w, l);
                0
            }
            wm::MOUSE_LEAVE => {
                if !found.keeps_hot && found.pressed < 0 {
                    set_hot(window, -1, 1);
                }
                0
            }
            wm::CAPTURE_CHANGED => {
                if l != window
                    && let Ok(at) = usize::try_from(found.pressed)
                {
                    found.pressed = -1;
                    if let Some(button) = found.buttons.get_mut(at) {
                        button.state &= !is::PRESSED;
                    }
                    redraw(window);
                }
                0
            }
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                paint(window, w, found.font, |context, area, _| {
                    draw(window, context, area)
                });
                0
            }

            tb::ADD_A | tb::ADD_W => {
                let given = core::slice::from_raw_parts(l as *const Raw, w as usize);
                for raw in given {
                    insert(window, usize::MAX, raw, message == tb::ADD_A);
                }
                found.arrange(window);
                redraw(window);
                1
            }
            tb::INSERT_A | tb::INSERT_W => {
                insert(
                    window,
                    w as usize,
                    &*(l as *const Raw),
                    message == tb::INSERT_A,
                );
                found.arrange(window);
                redraw(window);
                1
            }
            tb::DELETE => delete(window, w as usize) as u64,
            tb::COUNT => found.buttons.len() as u64,
            tb::BUTTON => match found.buttons.get_mut(w as usize) {
                Some(button) => {
                    // The program reads it up to the null, which stays after the text.
                    if let Some(text) = &mut button.text {
                        text.push(0);
                        text.pop();
                    }
                    *(l as *mut Raw) = Raw {
                        text: match &button.text {
                            Some(text) => text.as_ptr() as i64,
                            None => button.given,
                        },
                        ..button.raw()
                    };
                    1
                }
                None => 0,
            },
            tb::TO_INDEX => by_command.map_or(NOTHING, |at| at as u64),
            tb::RAW_SIZE => 0,

            tb::ENABLE | tb::CHECK | tb::PRESS | tb::HIDE | tb::HALF | tb::MARK => {
                let Some(at) = by_command else {
                    return 0;
                };
                let is_on = l as u16 != 0;
                if message == tb::CHECK {
                    check(window, at, is_on);
                    return 1;
                }
                let state = match message {
                    tb::ENABLE => is::ENABLED,
                    tb::PRESS => is::PRESSED,
                    tb::HIDE => is::HIDDEN,
                    tb::HALF => is::HALF,
                    _ => is::MARKED,
                };
                let button = &mut found.buttons[at];
                match is_on {
                    true => button.state |= state,
                    false => button.state &= !state,
                }
                if message == tb::HIDE {
                    found.arrange(window);
                }
                redraw(window);
                1
            }
            tb::IS_ENABLED..=tb::IS_MARKED => {
                let states = [
                    is::ENABLED,
                    is::CHECKED,
                    is::PRESSED,
                    is::HIDDEN,
                    is::HALF,
                    is::MARKED,
                ];
                let state = states[(message - tb::IS_ENABLED) as usize];
                by_command.map_or(0, |at| (found.buttons[at].state & state) as u64)
            }
            tb::STATE => by_command.map_or(NOTHING, |at| found.buttons[at].state as u64),
            tb::SET_STATE => {
                let Some(at) = by_command else {
                    return 0;
                };
                found.buttons[at].state = l as u8;
                found.arrange(window);
                redraw(window);
                1
            }
            tb::SET_COMMAND => {
                let Some(button) = found.buttons.get_mut(w as usize) else {
                    return 0;
                };
                let old = core::mem::replace(&mut button.command, l as i32);
                if found.owns_tips {
                    tip::remove(found.tips, window, old as u64);
                    tip::add(found.tips, window, l);
                    found.arrange(window);
                }
                1
            }
            tb::IMAGE => by_command.map_or(0, |at| found.buttons[at].image as i64 as u64),
            tb::CHANGE_IMAGE => {
                let Some(at) = by_command else {
                    return 0;
                };
                found.buttons[at].image = l as i32;
                redraw(window);
                1
            }

            tb::RECT | tb::RECT_OF | tb::DROPDOWN_RECT => {
                let at = match message {
                    tb::RECT_OF => by_command,
                    _ => Some(w as usize),
                };
                let Some(button) = at.and_then(|at| found.buttons.get(at)) else {
                    return 0;
                };
                if button.is(is::HIDDEN) {
                    return 0;
                }
                let mut area = button.area;
                if message == tb::DROPDOWN_RECT {
                    area.left = area.right - found.arrow_of(button);
                }
                *(l as *mut Rect) = area;
                1
            }
            tb::HIT_TEST => {
                let at = &*(l as *const Point);
                found.hit(at.x, at.y) as i64 as u64
            }
            tb::HOT => found.hot as i64 as u64,
            tb::SET_HOT => {
                let old = found.hot;
                found.keeps_hot = w as i32 >= 0;
                set_hot(window, w as i32, 0);
                old as i64 as u64
            }
            tb::MOVE => {
                let (from, to) = (w as usize, l as usize);
                if from >= found.buttons.len() || to >= found.buttons.len() {
                    return 0;
                }
                let button = found.buttons.remove(from);
                found.buttons.insert(to, button);
                found.arrange(window);
                redraw(window);
                1
            }

            tb::SIZE => pack(found.size.x, found.size.y),
            tb::SET_SIZE => {
                found.asked = Point {
                    x: low(l),
                    y: high(l),
                };
                found.measure_all(window);
                redraw(window);
                1
            }
            tb::SET_BITMAP_SIZE => {
                found.bitmap_size = Point {
                    x: low(l).max(0),
                    y: high(l).max(0),
                };
                found.measure_all(window);
                redraw(window);
                1
            }
            tb::SET_WIDTHS => {
                found.width_limits = [low(l), high(l)];
                found.arrange(window);
                redraw(window);
                1
            }
            tb::PADDING => pack(found.padding.x, found.padding.y),
            tb::SET_PADDING => {
                let old = pack(found.padding.x, found.padding.y);
                if low(l) >= 0 {
                    found.padding.x = low(l);
                }
                if high(l) >= 0 {
                    found.padding.y = high(l);
                }
                found.measure_all(window);
                redraw(window);
                old
            }
            tb::AUTO_SIZE => {
                found.is_sizing = true;
                auto_size(window);
                if let Some(found) = bar(window) {
                    found.is_sizing = false;
                }
                0
            }
            tb::WHOLE => {
                let whole = found.whole();
                *(l as *mut Point) = whole;
                1
            }
            tb::IDEAL => {
                let whole = found.whole();
                let size = &mut *(l as *mut Point);
                match w {
                    0 => size.x = whole.x,
                    _ => size.y = whole.y,
                }
                1
            }
            tb::ROWS => found.rows as u64,
            tb::SET_INDENT => {
                found.indent = w as i32;
                found.arrange(window);
                redraw(window);
                1
            }
            tb::TEXT_ROWS => found.text_rows as u64,
            tb::SET_TEXT_ROWS => {
                found.text_rows = w as i32;
                found.measure_all(window);
                redraw(window);
                1
            }
            tb::SET_TEXT_OPTIONS => {
                let old = found.text_options;
                found.text_options = old & !(w as u32) | l as u32 & w as u32;
                old as u64
            }

            tb::SET_IMAGES => set_images(window, 0, w as u32, l),
            tb::SET_HOT_IMAGES => set_images(window, 1, w as u32, l),
            tb::SET_DISABLED_IMAGES => set_images(window, 2, w as u32, l),
            tb::SET_PRESSED_IMAGES => set_images(window, 3, w as u32, l),
            tb::IMAGES => match images_of(found, 0, w) {
                // The one for the pictures added one by one.
                0 if w == 0 => found.bitmaps,
                images => images,
            },
            tb::HOT_IMAGES => images_of(found, 1, w),
            tb::DISABLED_IMAGES => images_of(found, 2, w),
            tb::PRESSED_IMAGES => images_of(found, 3, w),
            tb::BITMAP_FLAGS => 0,
            tb::ADD_BITMAP => {
                // `TBADDBITMAP`.
                #[repr(C)]
                struct Added {
                    instance: u64,
                    id: u64,
                }
                const COMMON: u64 = u64::MAX;
                const MASKED: u32 = 0x21;
                let added = &*(l as *const Added);
                let Point { x, y } = found.bitmap_size;
                if found.bitmaps == 0 {
                    found.bitmaps = crate::images::ImageList_Create(x, y, MASKED, w as i32, 8);
                }
                let first = crate::images::ImageList_GetImageCount(found.bitmaps);
                let bitmap = match added.instance {
                    COMMON => 0,
                    0 => added.id,
                    module => LoadImageW(module, added.id, 0, 0, 0, 0),
                };
                let number = found.bitmap_count;
                if bitmap == 0 && added.instance != COMMON {
                    // That is how Windows does it: it only counts if it is the first.
                    if number == 0 {
                        found.bitmap_count = w as i32;
                    }
                    return 0;
                }
                found.bitmap_count += w as i32;
                if bitmap != 0 {
                    crate::images::ImageList_AddMasked(found.bitmaps, bitmap, theme::GRAY);
                }
                if added.instance == COMMON {
                    custom::add_common(found.bitmaps, added.id);
                }
                // Even if pictures are missing, those that come after keep their number.
                let count = crate::images::ImageList_GetImageCount(found.bitmaps);
                if count < first + w as i32 {
                    crate::images::ImageList_SetImageCount(found.bitmaps, first as u32 + w as u32);
                }
                if added.instance != 0 && added.instance != COMMON {
                    DeleteObject(bitmap);
                }
                redraw(window);
                number as u64
            }
            tb::LOAD_IMAGES => custom::load_common(window, w),
            tb::CUSTOMIZE => {
                custom::customize(window);
                0
            }
            tb::SAVE_A | tb::SAVE_W => {
                let place = &*(l as *const custom::Place);
                let is_narrow = message == tb::SAVE_A;
                (match w {
                    0 => custom::restore(window, place, is_narrow),
                    _ => custom::save(window, place, is_narrow),
                }) as u64
            }

            tb::ADD_STRING_A | tb::ADD_STRING_W => {
                add_strings(found, w, l, message == tb::ADD_STRING_A) as u64
            }
            tb::STRING_A | tb::STRING_W => {
                let Some(text) = found.strings.get(high(w) as usize) else {
                    return NOTHING;
                };
                if l == 0 {
                    return length_in(text, message == tb::STRING_A) as u64;
                }
                give_text(text, l, low(w), message == tb::STRING_A) as u64
            }
            tb::TEXT_A | tb::TEXT_W => {
                let Some(at) = by_command else {
                    return NOTHING;
                };
                let text = found.text_of(&found.buttons[at]);
                if l != 0 {
                    give_text(&text, l, i32::MAX, message == tb::TEXT_A);
                }
                length_in(&text, message == tb::TEXT_A) as u64
            }
            tb::INFO_A | tb::INFO_W => {
                let info = &mut *(l as *mut Info);
                let at = match info.mask & field::BY_INDEX {
                    0 => by_command,
                    _ => Some(w as usize),
                };
                let Some((at, button)) = at.and_then(|at| Some((at, found.buttons.get(at)?)))
                else {
                    return NOTHING;
                };
                if info.mask & field::IMAGE != 0 {
                    info.image = button.image;
                }
                if info.mask & field::TEXT != 0 {
                    let text = found.text_of(button);
                    give_text(&text, info.text, info.room, message == tb::INFO_A);
                }
                if info.mask & field::STATE != 0 {
                    info.state = button.state;
                }
                if info.mask & field::STYLE != 0 {
                    info.style = button.style;
                }
                if info.mask & field::DATA != 0 {
                    info.data = button.data;
                }
                if info.mask & field::COMMAND != 0 {
                    info.command = button.command;
                }
                if info.mask & field::SIZE != 0 {
                    info.width = button.area.width() as u16;
                }
                at as u64
            }
            tb::SET_INFO_A | tb::SET_INFO_W => {
                let info = &*(l as *const Info);
                let at = match info.mask & field::BY_INDEX {
                    0 => by_command,
                    _ => Some(w as usize),
                };
                let Some(at) = at else {
                    return 0;
                };
                let Some(button) = found.buttons.get_mut(at) else {
                    return 0;
                };
                if info.mask & field::IMAGE != 0 {
                    button.image = info.image;
                }
                if info.mask & field::TEXT != 0 {
                    button.text = Some(read_text(info.text, message == tb::SET_INFO_A));
                }
                if info.mask & field::STATE != 0 {
                    button.state = info.state;
                }
                if info.mask & field::STYLE != 0 {
                    button.style = info.style;
                }
                if info.mask & field::DATA != 0 {
                    button.data = info.data;
                }
                if info.mask & field::COMMAND != 0 {
                    button.command = info.command;
                }
                if info.mask & field::SIZE != 0 {
                    button.asked = info.width as i32;
                }
                found.buttons[at].own = found.measure(&found.buttons[at], style_of(window));
                found.arrange(window);
                redraw(window);
                1
            }

            tb::STYLE => style_of(window) as u64,
            tb::SET_STYLE => {
                set_style(window, l as u32);
                found.measure_all(window);
                redraw(window);
                0
            }
            tb::EXTENDED => found.extended as u64,
            tb::SET_EXTENDED => {
                let mask = if w == 0 { u32::MAX } else { w as u32 };
                let old = found.extended;
                found.extended = old & !mask | l as u32 & mask;
                if (old ^ found.extended) & extended::MIXED != 0 {
                    found.measure_all(window);
                } else {
                    found.arrange(window);
                }
                redraw(window);
                old as u64
            }
            tb::TIPS => {
                ensure_tips(window);
                bar(window).map_or(0, |bar| bar.tips)
            }
            tb::SET_TIPS => {
                if found.owns_tips {
                    DestroyWindow(found.tips);
                }
                (found.tips, found.owns_tips) = (w, false);
                0
            }
            tb::SET_PARENT => core::mem::replace(&mut found.target, w),
            tb::ACCELERATOR_A | tb::ACCELERATOR_W => match accelerator(found, w as u16) {
                Some(button) => {
                    *(l as *mut u32) = button.command as u32;
                    1
                }
                None => 0,
            },
            tb::INSERT_MARK | tb::SET_INSERT_MARK => {
                let mark = &mut *(l as *mut (i32, u32));
                match message {
                    tb::INSERT_MARK => *mark = found.insert_mark,
                    _ => {
                        found.insert_mark = *mark;
                        redraw(window);
                    }
                }
                1
            }
            tb::MARK_COLOR => found.mark_color as u64,
            tb::SET_MARK_COLOR => core::mem::replace(&mut found.mark_color, l as u32) as u64,
            _ => shared(window, message, w, l),
        }
    }
}
