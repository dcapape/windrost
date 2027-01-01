//! Messages of the list.

use super::input::{self, HitTest};
use super::*;
use crate::base::{has_focus, shared};

pub mod lvm {
    pub const BACK_COLOR: u32 = 0x1000;
    pub const SET_BACK_COLOR: u32 = 0x1001;
    pub const IMAGES: u32 = 0x1002;
    pub const SET_IMAGES: u32 = 0x1003;
    pub const COUNT: u32 = 0x1004;
    pub const ITEM_A: u32 = 0x1005;
    pub const SET_ITEM_A: u32 = 0x1006;
    pub const INSERT_A: u32 = 0x1007;
    pub const DELETE: u32 = 0x1008;
    pub const DELETE_ALL: u32 = 0x1009;
    pub const CALLBACK_MASK: u32 = 0x100A;
    pub const SET_CALLBACK_MASK: u32 = 0x100B;
    pub const NEXT: u32 = 0x100C;
    pub const FIND_A: u32 = 0x100D;
    pub const RECT: u32 = 0x100E;
    pub const SET_POSITION: u32 = 0x100F;
    pub const POSITION: u32 = 0x1010;
    pub const STRING_WIDTH_A: u32 = 0x1011;
    pub const HIT_TEST: u32 = 0x1012;
    pub const SHOW: u32 = 0x1013;
    pub const SCROLL: u32 = 0x1014;
    pub const REDRAW: u32 = 0x1015;
    pub const ARRANGE: u32 = 0x1016;
    pub const EDIT_A: u32 = 0x1017;
    pub const EDIT_CONTROL: u32 = 0x1018;
    pub const COLUMN_A: u32 = 0x1019;
    pub const SET_COLUMN_A: u32 = 0x101A;
    pub const INSERT_COLUMN_A: u32 = 0x101B;
    pub const DELETE_COLUMN: u32 = 0x101C;
    pub const COLUMN_WIDTH: u32 = 0x101D;
    pub const SET_COLUMN_WIDTH: u32 = 0x101E;
    pub const HEADER: u32 = 0x101F;
    pub const DRAG_IMAGE: u32 = 0x1021;
    pub const VIEW_RECT: u32 = 0x1022;
    pub const TEXT_COLOR: u32 = 0x1023;
    pub const SET_TEXT_COLOR: u32 = 0x1024;
    pub const TEXT_BACK: u32 = 0x1025;
    pub const SET_TEXT_BACK: u32 = 0x1026;
    pub const TOP: u32 = 0x1027;
    pub const PER_PAGE: u32 = 0x1028;
    pub const ORIGIN: u32 = 0x1029;
    pub const UPDATE: u32 = 0x102A;
    pub const SET_STATE: u32 = 0x102B;
    pub const STATE: u32 = 0x102C;
    pub const TEXT_A: u32 = 0x102D;
    pub const SET_TEXT_A: u32 = 0x102E;
    pub const SET_COUNT: u32 = 0x102F;
    pub const SORT: u32 = 0x1030;
    pub const SET_POSITION_32: u32 = 0x1031;
    pub const SELECTED_COUNT: u32 = 0x1032;
    pub const SPACING: u32 = 0x1033;
    pub const SET_SPACING: u32 = 0x1035;
    pub const SET_EXTENDED: u32 = 0x1036;
    pub const EXTENDED: u32 = 0x1037;
    pub const SUBITEM_RECT: u32 = 0x1038;
    pub const SUBITEM_HIT_TEST: u32 = 0x1039;
    pub const SET_ORDER: u32 = 0x103A;
    pub const ORDER: u32 = 0x103B;
    pub const SET_HOT: u32 = 0x103C;
    pub const HOT: u32 = 0x103D;
    pub const APPROXIMATE: u32 = 0x1040;
    pub const MARK: u32 = 0x1042;
    pub const SET_MARK: u32 = 0x1043;
    pub const SET_HOVER_TIME: u32 = 0x1047;
    pub const HOVER_TIME: u32 = 0x1048;
    pub const SET_TIPS: u32 = 0x104A;
    pub const ITEM_W: u32 = 0x104B;
    pub const SET_ITEM_W: u32 = 0x104C;
    pub const INSERT_W: u32 = 0x104D;
    pub const TIPS: u32 = 0x104E;
    pub const SORT_BY_INDEX: u32 = 0x1051;
    pub const FIND_W: u32 = 0x1053;
    pub const STRING_WIDTH_W: u32 = 0x1057;
    pub const COLUMN_W: u32 = 0x105F;
    pub const SET_COLUMN_W: u32 = 0x1060;
    pub const INSERT_COLUMN_W: u32 = 0x1061;
    pub const TEXT_W: u32 = 0x1073;
    pub const SET_TEXT_W: u32 = 0x1074;
    pub const EDIT_W: u32 = 0x1076;
    pub const SET_VIEW: u32 = 0x108E;
    pub const VIEW: u32 = 0x108F;
    pub const CANCEL_EDIT: u32 = 0x10B3;
    pub const INDEX_TO_ID: u32 = 0x10B4;
    pub const ID_TO_INDEX: u32 = 0x10B5;
    pub const IS_VISIBLE: u32 = 0x10B6;
}

const NOTHING: u64 = u64::MAX;

/// Parts of an item that can be requested.
mod part {
    pub const ICON: i32 = 1;
    pub const LABEL: i32 = 2;
    pub const SELECTED: i32 = 3;
}

pub unsafe fn handle(window: u64, message: u32, w: u64, l: u64) -> u64 {
    let Some(found) = list(window) else {
        return 0;
    };
    let index = w as i32;
    unsafe {
        match message {
            wm::CREATE => {
                if let Some(height) = measure_rows(window) {
                    found.asked_height = Some(height);
                }
                create_header(window);
                found.arrange(window);
                0
            }
            wm::DESTROY => {
                delete_all(window);
                if style_of(window) & style::SHARE_IMAGES == 0
                    && let Some(found) = list(window)
                {
                    for images in core::mem::take(&mut found.images) {
                        crate::images::ImageList_Destroy(images);
                    }
                }
                0
            }
            wm::NOTIFY_FORMAT => {
                const NARROW: u64 = 1;
                const WIDE: u64 = 2;
                const AGAIN: u64 = 4;
                if l == AGAIN {
                    found.is_wide = wants_wide(window, parent_of(window));
                }
                if found.is_wide { WIDE } else { NARROW }
            }
            wm::SET_UNICODE => {
                let old = found.is_wide;
                found.is_wide = w != 0;
                old as u64
            }
            wm::GET_UNICODE => found.is_wide as u64,
            wm::NOTIFY if l != 0 && (*(l as *const Notice)).window == found.header => {
                from_header(window, w, l)
            }
            wm::COMMAND => crate::label::forward(window, found.editing, w, l),
            wm::SIZE => {
                found.arrange(window);
                redraw(window);
                0
            }
            wm::SET_FONT => {
                found.font = w;
                found.place.line = 0;
                send(found.header, wm::SET_FONT, w, l);
                found.arrange(window);
                redraw(window);
                0
            }
            wm::GET_FONT => found.font,
            wm::STYLE_CHANGED => {
                let [old, new] = *(l as *const [u32; 2]);
                const STYLE: i32 = -16;
                if index == STYLE
                    && (old ^ new) & !(ws::VERTICAL_SCROLL | ws::HORIZONTAL_SCROLL) != 0
                {
                    if (old ^ new) & style::VIEW != 0 {
                        set_view(window, new & style::VIEW);
                    }
                    found.arrange(window);
                    redraw(window);
                }
                0
            }
            wm::SET_FOCUS | wm::KILL_FOCUS => {
                found.has_focus = message == wm::SET_FOCUS;
                redraw(window);
                let code = match message {
                    wm::SET_FOCUS => crate::base::nm::FOCUS,
                    _ => crate::base::nm::NO_FOCUS,
                };
                crate::base::notify(window, code);
                0
            }
            wm::ENABLE => {
                redraw(window);
                0
            }
            wm::GET_DIALOG_CODE => {
                const ARROWS: u64 = 1;
                const CHARACTERS: u64 = 0x80;
                ARROWS | CHARACTERS
            }
            wm::KEY_DOWN => {
                input::key_down(window, w);
                0
            }
            wm::CHAR => {
                input::typed(window, w as u16);
                0
            }
            wm::LEFT_DOWN => {
                input::left_down(window, w, l);
                0
            }
            wm::LEFT_DOUBLE => {
                input::double_click(window, w, l);
                0
            }
            wm::RIGHT_DOWN => {
                input::right_down(window, w, l);
                0
            }
            wm::RIGHT_UP => 0,
            wm::TIMER => {
                input::timer(window, w);
                0
            }
            wm::CONTEXT_MENU if l as u32 == u32::MAX => {
                let at = input::menu_place(window);
                DefWindowProcW(window, message, w, pack(at.x, at.y))
            }
            wm::SET_CURSOR if found.has_extended(extended::ONE_CLICK) => {
                const HAND: u64 = 32649;
                if input::hovered(window) >= 0 {
                    SetCursor(LoadCursorW(0, HAND));
                    return 1;
                }
                DefWindowProcW(window, message, w, l)
            }
            wm::VERTICAL_SCROLL | wm::HORIZONTAL_SCROLL => {
                input::scroll(window, w, message == wm::VERTICAL_SCROLL);
                0
            }
            wm::WHEEL => {
                input::wheel(window, w);
                0
            }
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                let font = found.font;
                crate::draw::paint(window, w, font, |context, area, update| {
                    super::draw::draw(window, context, area, update)
                });
                0
            }

            lvm::COUNT => found.count() as u64,
            lvm::INSERT_A | lvm::INSERT_W => {
                insert(window, &*(l as *const Raw), message == lvm::INSERT_A) as i64 as u64
            }
            lvm::ITEM_A | lvm::ITEM_W => {
                get_item(window, &mut *(l as *mut Raw), message == lvm::ITEM_A) as u64
            }
            lvm::SET_ITEM_A | lvm::SET_ITEM_W => {
                set_item(window, &*(l as *const Raw), message == lvm::SET_ITEM_A) as u64
            }
            lvm::DELETE => delete(window, index) as u64,
            lvm::DELETE_ALL => {
                delete_all(window);
                1
            }
            lvm::TEXT_A | lvm::TEXT_W => {
                let raw = &mut *(l as *mut Raw);
                if raw.text == 0 || raw.room <= 0 {
                    return 0;
                }
                let text = text_of(window, index, raw.column);
                give_text(&text, raw.text, raw.room, message == lvm::TEXT_A) as u64
            }
            lvm::SET_TEXT_A | lvm::SET_TEXT_W => {
                let raw = Raw {
                    mask: mask::TEXT,
                    item: index,
                    ..*(l as *const Raw)
                };
                set_item(window, &raw, message == lvm::SET_TEXT_A) as u64
            }
            lvm::SET_STATE => {
                let raw = &*(l as *const Raw);
                change_state(window, index, raw.state, raw.state_mask) as u64
            }
            lvm::STATE => match found.has(index) {
                true => (found.state_of(index) & l as u32) as u64,
                false => 0,
            },
            lvm::SET_COUNT => {
                const KEEP_SCROLL: u64 = 2;
                if style_of(window) & style::OWNER_DATA == 0 {
                    // It is only to reserve space in advance: if there is none, it does not matter.
                    _ = found.items.try_reserve(index.max(0) as usize);
                    return 1;
                }
                const MOST: i32 = 100_000_000;
                let count = index.max(0) as usize;
                let more = count.saturating_sub(found.states.len());
                if index > MOST || found.states.try_reserve_exact(more).is_err() {
                    return 0;
                }
                found.states.resize(count, 0);
                if found.focus >= index {
                    found.focus = -1;
                }
                if found.mark >= index {
                    found.mark = -1;
                }
                let old = found.scroll;
                found.arrange(window);
                if l & KEEP_SCROLL != 0 && old == found.scroll {
                    found.scroll = old;
                }
                redraw(window);
                1
            }
            lvm::SELECTED_COUNT => found.selected().count() as u64,
            lvm::NEXT => next(window, index, l as u32) as i64 as u64,
            lvm::FIND_A | lvm::FIND_W => {
                let raw = &*(l as *const RawFind);
                find(window, index, raw, message == lvm::FIND_A) as i64 as u64
            }
            lvm::SORT | lvm::SORT_BY_INDEX => {
                let order: Option<Order> = core::mem::transmute(l as usize);
                sort(window, order, w, message == lvm::SORT_BY_INDEX) as u64
            }
            lvm::MARK => found.mark as i64 as u64,
            lvm::SET_MARK => {
                let old = found.mark;
                if (l as i32) < found.count() {
                    found.mark = l as i32;
                }
                old as i64 as u64
            }
            lvm::HOT => found.hot as i64 as u64,
            lvm::SET_HOT => core::mem::replace(&mut found.hot, index) as i64 as u64,

            lvm::RECT => {
                let area = &mut *(l as *mut Rect);
                let Some(parts) = found.parts(window, index) else {
                    return 0;
                };
                *area = match area.left {
                    part::ICON => parts.icon,
                    part::LABEL => parts.label,
                    part::SELECTED if found.view == view::REPORT => Rect {
                        left: parts.icon.left,
                        ..parts.text
                    },
                    _ => parts.bounds,
                };
                1
            }
            lvm::SUBITEM_RECT => {
                let area = &mut *(l as *mut Rect);
                let (column, wanted) = (area.top, area.left);
                if found.view != view::REPORT || !found.has(index) {
                    return 0;
                }
                if column == 0 {
                    area.left = wanted;
                    return handle(window, lvm::RECT, w, l);
                }
                let mut cell = found.cell_area(index, column.max(0) as usize);
                if wanted == part::ICON {
                    let has_images = found.has_extended(extended::SUBITEM_IMAGES);
                    let width = if has_images { found.place.small.x } else { 0 };
                    cell.right = cell.left + width;
                }
                *area = cell;
                1
            }
            lvm::POSITION => {
                let Some(parts) = found.parts(window, index) else {
                    return 0;
                };
                let place = match found.view {
                    view::ICONS => Point {
                        x: (parts.icon.left + parts.icon.right - found.place.big.x) / 2,
                        y: parts.icon.top + 2,
                    },
                    view::REPORT => Point {
                        x: parts.icon.left,
                        y: parts.bounds.top,
                    },
                    _ => {
                        let corner = found.cell_at(index);
                        Point {
                            x: corner.x - found.scroll.x,
                            y: corner.y - found.scroll.y,
                        }
                    }
                };
                *(l as *mut Point) = place;
                1
            }
            lvm::SET_POSITION | lvm::SET_POSITION_32 => {
                let mut place = match message {
                    lvm::SET_POSITION => Point {
                        x: low(l),
                        y: high(l),
                    },
                    _ => *(l as *const Point),
                };
                if !matches!(found.view, view::ICONS | view::SMALL) || !found.has(index) {
                    return 0;
                }
                if found.view == view::ICONS {
                    place.x -= (found.place.cell.x - 1 - found.place.big.x) / 2;
                    place.y -= 2;
                }
                if style_of(window) & style::AUTO_ARRANGE == 0
                    && let Some(item) = found.items.get_mut(index as usize)
                {
                    item.place = Some(place);
                }
                found.arrange(window);
                redraw(window);
                1
            }
            lvm::ARRANGE => {
                for item in &mut found.items {
                    item.place = None;
                }
                found.arrange(window);
                redraw(window);
                1
            }
            lvm::HIT_TEST => {
                let test = &mut *(l as *mut HitTest);
                (test.item, test.flags) = found.hit(window, test.at.x, test.at.y);
                test.item as i64 as u64
            }
            lvm::SUBITEM_HIT_TEST => {
                let test = &mut *(l as *mut HitTest);
                *test = found.hit_cell(window, test.at.x, test.at.y);
                test.item as i64 as u64
            }
            lvm::SHOW => ensure_visible(window, index, l != 0) as u64,
            lvm::IS_VISIBLE => {
                let (first, last) = found.visible();
                (first..last).contains(&index) as u64
            }
            lvm::SCROLL => {
                // In the list view it is counted in columns.
                let dx = match found.view {
                    view::LIST => index.saturating_mul(found.steps().0),
                    _ => index,
                };
                scroll_by(window, dx, l as i32);
                1
            }
            lvm::TOP => found.top_index() as u64,
            lvm::PER_PAGE => found.per_page() as u64,
            lvm::ORIGIN => {
                *(l as *mut Point) = found.scroll;
                1
            }
            lvm::VIEW_RECT => {
                let content = found.content();
                let scroll = found.scroll;
                *(l as *mut Rect) = Rect::sized(-scroll.x, -scroll.y, content.x, content.y);
                1
            }
            lvm::APPROXIMATE => {
                let count = if index < 0 { found.count() } else { index };
                let needed = found.needed(count);
                pack(needed.x, needed.y)
            }
            lvm::SPACING => {
                let size = match (w, found.view) {
                    (0, view::ICONS) => found.place.cell,
                    (0, _) => Point {
                        x: found.place.big.x + 61,
                        y: found.place.big.y + 61,
                    },
                    _ => found.place.cell,
                };
                pack(size.x, size.y)
            }
            lvm::SET_SPACING => {
                let old = found.place.cell;
                let (x, y) = (low(l), high(l));
                found.spacing = (l as u32 != u32::MAX).then_some(Point {
                    x: if x == 0 { old.x } else { x },
                    y: if y == 0 { old.y } else { y },
                });
                found.arrange(window);
                redraw(window);
                pack(old.x, old.y)
            }
            lvm::STRING_WIDTH_A | lvm::STRING_WIDTH_W => {
                let text = read_text(l, message == lvm::STRING_WIDTH_A);
                crate::draw::measuring(found.font, |context| {
                    crate::draw::measure(context, &text).x as u64
                })
            }
            lvm::REDRAW => {
                redraw(window);
                1
            }
            lvm::UPDATE => {
                found.arrange(window);
                redraw(window);
                1
            }

            lvm::INSERT_COLUMN_A | lvm::INSERT_COLUMN_W => {
                let raw = &*(l as *const RawColumn);
                let is_narrow = message == lvm::INSERT_COLUMN_A;
                insert_column(window, index, raw, is_narrow) as i64 as u64
            }
            lvm::DELETE_COLUMN => delete_column(window, w as usize) as u64,
            lvm::COLUMN_A | lvm::COLUMN_W => {
                let raw = &mut *(l as *mut RawColumn);
                get_column(window, index, raw, message == lvm::COLUMN_A) as u64
            }
            lvm::SET_COLUMN_A | lvm::SET_COLUMN_W => {
                let raw = &*(l as *const RawColumn);
                set_column(window, w as usize, raw, message == lvm::SET_COLUMN_A) as u64
            }
            lvm::COLUMN_WIDTH => match found.view {
                view::LIST => found.place.cell.x as u64,
                _ => found
                    .columns
                    .get(w as usize)
                    .map_or(0, |column| column.width as u64),
            },
            lvm::SET_COLUMN_WIDTH => set_column_width(window, index, l as i16 as i32) as u64,
            lvm::HEADER => found.header,
            lvm::ORDER | lvm::SET_ORDER => {
                let message = match message {
                    lvm::ORDER => hdm::ORDER,
                    _ => hdm::SET_ORDER,
                };
                let result = send(found.header, message, w, l);
                refresh_columns(window);
                result
            }

            // The fourth is that of the group titles.
            lvm::IMAGES if index == 3 => found.groups.images,
            lvm::IMAGES => found.images.get(w as usize).copied().unwrap_or(0),
            lvm::SET_IMAGES => {
                let place = match w {
                    3 => &mut found.groups.images,
                    0..3 => &mut found.images[w as usize],
                    _ => return 0,
                };
                let old = core::mem::replace(place, l);
                found.arrange(window);
                redraw(window);
                old
            }
            lvm::DRAG_IMAGE => {
                let is_big = matches!(found.view, view::ICONS | view::TILES);
                let images = found.images[!is_big as usize];
                let place = found.parts(window, index).map(|parts| parts.icon);
                if let Some(place) = place
                    && l != 0
                {
                    *(l as *mut Point) = Point {
                        x: place.left,
                        y: place.top,
                    };
                }
                let image = contents(window, index, 0).image;
                let icon = crate::images::ImageList_GetIcon(images, image, 0);
                if icon == 0 {
                    return 0;
                }
                let (width, height) = crate::images::size_of_images(images).unwrap_or((1, 1));
                let new = crate::images::ImageList_Create(width, height, 0x21, 1, 1);
                crate::images::ImageList_AddIcon(new, icon);
                DestroyIcon(icon);
                new
            }
            lvm::BACK_COLOR => match found.back {
                DEFAULT_COLOR => theme::window() as u64,
                back => back as u64,
            },
            lvm::TEXT_COLOR => color_or(found.text_color, theme::text()) as u64,
            lvm::TEXT_BACK => match found.text_back {
                DEFAULT_COLOR => NO_COLOR as u64,
                back => back as u64,
            },
            lvm::SET_BACK_COLOR | lvm::SET_TEXT_COLOR | lvm::SET_TEXT_BACK => {
                let place = match message {
                    lvm::SET_BACK_COLOR => &mut found.back,
                    lvm::SET_TEXT_COLOR => &mut found.text_color,
                    _ => &mut found.text_back,
                };
                *place = l as u32;
                redraw(window);
                1
            }

            lvm::EXTENDED => found.extended as u64,
            lvm::SET_EXTENDED => {
                let mask = if w == 0 { u32::MAX } else { w as u32 };
                let old = found.extended;
                found.extended = old & !mask | l as u32 & mask;
                let changed = old ^ found.extended;
                if changed & extended::CHECK_BOXES != 0 {
                    let is_on = found.has_extended(extended::CHECK_BOXES);
                    let value = if is_on { 0x1000 } else { 0 };
                    if style_of(window) & style::OWNER_DATA == 0 {
                        change_state(window, -1, value, is::IMAGE);
                    }
                }
                if changed != 0
                    && let Some(found) = list(window)
                {
                    found.arrange(window);
                    redraw(window);
                }
                old as u64
            }
            lvm::VIEW => found.view as u64,
            lvm::SET_VIEW => match w as u32 {
                new @ 0..=view::TILES => {
                    set_view(window, new);
                    1
                }
                _ => NOTHING,
            },
            lvm::EDIT_A | lvm::EDIT_W => {
                if index < 0 {
                    end_edit(window);
                    return 0;
                }
                let text = match l {
                    0 => None,
                    text => Some(read_text(text, message == lvm::EDIT_A)),
                };
                if !has_focus(window) {
                    SetFocus(window);
                }
                edit(window, index, text)
            }
            lvm::EDIT_CONTROL => found.editing.map_or(0, |(_, edit)| edit),
            lvm::CANCEL_EDIT => {
                if let Some((_, edit)) = found.editing {
                    crate::label::end(edit, false);
                }
                0
            }
            lvm::CALLBACK_MASK => found.callback_mask as u64,
            lvm::SET_CALLBACK_MASK => {
                found.callback_mask = w as u32;
                1
            }
            lvm::HOVER_TIME => found.hover_time as u64,
            lvm::SET_HOVER_TIME => core::mem::replace(&mut found.hover_time, l as u32) as u64,
            lvm::TIPS => found.tips,
            lvm::SET_TIPS => core::mem::replace(&mut found.tips, w),
            lvm::INDEX_TO_ID | lvm::ID_TO_INDEX => w,
            _ => match groups::handle(window, message, w, l) {
                Some(result) => result,
                None => shared(window, message, w, l),
            },
        }
    }
}

/// Height of the rows drawn by the program: the program says it.
fn measure_rows(window: u64) -> Option<i32> {
    #[repr(C)]
    struct Measure {
        kind: u32,
        id: u32,
        item: u32,
        width: u32,
        height: u32,
        data: u64,
    }
    const LIST: u32 = 102;
    if style_of(window) & style::OWNER_DRAWN == 0 {
        return None;
    }
    let id = crate::base::id_of(window);
    let row = crate::draw::line_height(0) + 4;
    let mut measure = Measure {
        kind: LIST,
        id: id as u32,
        item: 0,
        width: 0,
        height: row as u32,
        data: 0,
    };
    let data = &raw mut measure as u64;
    send(parent_of(window), wm::MEASURE_ITEM, id, data);
    Some((measure.height as i32).max(1))
}

fn set_view(window: u64, new: u32) {
    let Some(found) = list(window) else {
        return;
    };
    end_edit(window);
    found.view = new;
    found.scroll = Point::default();
    let how = if new == view::REPORT { 8 } else { 0 };
    // SAFETY: it is the header of this list.
    unsafe { ShowWindow(found.header, how) };
    found.arrange(window);
    redraw(window);
}
