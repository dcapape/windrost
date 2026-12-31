//! Drawing of the list.

use super::{Column, List, contents, extended, is, list, lvn, style, view};
use crate::base::{Header as Notice, id_of, is_enabled, notify_with, parent_of, send, style_of};
use crate::draw::{
    Custom, DEFAULT_COLOR, NO_COLOR, answer, ask, check_box, clipped, fill, focus, format, frame,
    item_state, stage, text, theme,
};
use crate::header::fmt;
use crate::images::{ImageList_Draw, draw_disabled, ild, size_of_images};
use crate::native::*;

/// `NMLVCUSTOMDRAW`.
#[repr(C)]
#[derive(Default)]
struct CustomItem {
    base: Custom,
    text: u32,
    back: u32,
    column: i32,
    kind: u32,
    face: u32,
    effects: [i32; 4],
    area: Rect,
    align: u32,
}

/// Colors of what is being drawn.
#[derive(Clone, Copy)]
struct Colors {
    text: u32,
    back: u32,
}

pub fn draw(window: u64, context: u64, whole: &Rect, update: &Rect) {
    let Some(found) = list(window) else {
        return;
    };
    let style = style_of(window);
    let back = super::color_or(found.back, theme::window());
    if found.back != NO_COLOR {
        fill(context, whole, back);
    } else {
        crate::draw::parent_back(window, context, whole);
    }
    let (first, last) = found.visible();
    if style & style::OWNER_DATA != 0 && last > first {
        // `NMLVCACHEHINT`.
        #[repr(C)]
        struct Hint {
            header: Notice,
            range: [i32; 2],
        }
        let mut hint = Hint {
            header: Notice::default(),
            range: [first, last - 1],
        };
        notify_with(window, lvn::CACHE_HINT, &mut hint);
    }
    let mut custom = CustomItem {
        base: Custom {
            stage: stage::BEFORE,
            context,
            area: *whole,
            ..Custom::default()
        },
        ..CustomItem::default()
    };
    let asked = ask(window, &mut custom);
    if asked & answer::SKIP != 0 {
        return;
    }
    if found.layout.is_some() {
        // Rows can end up partly behind the header.
        let top = found.place.top;
        // SAFETY: the context belongs to whoever is drawing, who leaves it as it was.
        unsafe { IntersectClipRect(context, whole.left, top, whole.right, whole.bottom) };
        super::groups::draw(window, context);
    }
    for at in first..last {
        let Some(found) = list(window) else {
            return;
        };
        if found.layout.is_some() {
            let top = found.cell_at(at).y - found.scroll.y;
            if top >= update.bottom || top + 2 * found.place.cell.y <= update.top {
                continue;
            }
        }
        if found.view == view::REPORT {
            let row = found.cell_area(at, 0);
            if row.bottom <= update.top || row.top >= update.bottom {
                continue;
            }
        }
        draw_item(window, context, at, asked, style);
    }
    let Some(found) = list(window) else {
        return;
    };
    if found.view == view::REPORT && found.has_extended(extended::GRID) {
        draw_grid(found, context, whole);
    }
    if let Some(band) = found.band {
        frame(context, &band, theme::accent());
    }
    if asked & answer::AFTER != 0 {
        custom.base.stage = stage::AFTER;
        ask(window, &mut custom);
    }
}

fn draw_grid(found: &List, context: u64, whole: &Rect) {
    let place = &found.place;
    for column in &found.columns {
        let x = column.left + column.width - 1 - found.scroll.x;
        fill(
            context,
            &Rect::new(x, place.top, x + 1, whole.bottom),
            theme::line(),
        );
    }
    if found.layout.is_some() {
        // Only below each row: there are none between groups.
        for at in 0..found.count() {
            let row = found.cell_area(at, 0);
            if row.bottom > place.top && row.top < whole.bottom {
                let line = Rect::new(0, row.bottom - 1, whole.right, row.bottom);
                fill(context, &line, theme::line());
            }
        }
        return;
    }
    let mut y = place.top + place.row - 1;
    while place.row > 0 && y < whole.bottom {
        fill(context, &Rect::new(0, y, whole.right, y + 1), theme::line());
        y += place.row;
    }
}

fn draw_item(window: u64, context: u64, at: i32, asked: u64, style: u32) {
    let Some(found) = list(window) else {
        return;
    };
    let is_report = found.view == view::REPORT;
    let state = found.state_of(at);
    let is_selected = state & (is::SELECTED | is::DROP_TARGET) != 0;
    let shows_selection = is_selected && (found.has_focus || style & style::SHOW_SELECTION != 0);
    if is_report && style & style::OWNER_DRAWN != 0 {
        owner_draw(window, context, at, state);
        return;
    }
    let base_colors = Colors {
        text: super::color_or(found.text_color, theme::text()),
        back: match found.text_back {
            DEFAULT_COLOR => NO_COLOR,
            back => back,
        },
    };
    let mut item_flags = 0;
    if shows_selection {
        item_flags |= item_state::SELECTED;
    }
    if state & is::FOCUSED != 0 && found.has_focus {
        item_flags |= item_state::FOCUSED;
    }
    let bounds = match found.view {
        view::REPORT => found.bounds(window, at),
        _ => None,
    };
    let data = found.data_of(at);
    let mut custom = CustomItem {
        base: Custom {
            stage: stage::ITEM | stage::BEFORE,
            context,
            area: bounds.unwrap_or_default(),
            item: at as u64,
            state: item_flags,
            data,
            ..Custom::default()
        },
        text: base_colors.text,
        back: match base_colors.back {
            NO_COLOR => super::color_or(found.back, theme::window()),
            back => back,
        },
        ..CustomItem::default()
    };
    let untouched = custom.back;
    // SAFETY: what is saved is restored when the item is finished.
    let saved = unsafe { SaveDC(context) };
    let reply = match asked & answer::EACH_ITEM {
        0 => 0,
        _ => {
            if !is_report && let Some(parts) = found.parts(window, at) {
                custom.base.area = parts.bounds;
            }
            ask(window, &mut custom)
        }
    };
    if reply & answer::SKIP == 0 {
        let colors = Colors {
            text: super::color_or(custom.text, base_colors.text),
            back: match custom.back {
                back if back == untouched => base_colors.back,
                back => back,
            },
        };
        // The program can remove the selection to paint it itself.
        let shows_selection = match asked & answer::EACH_ITEM {
            0 => shows_selection,
            _ => custom.base.state & item_state::SELECTED != 0,
        };
        if is_report {
            let looks = Looks {
                at,
                state,
                shows_selection,
                colors,
                each_column: reply & answer::EACH_ITEM != 0,
            };
            draw_row(window, context, &looks, &mut custom, untouched);
        } else {
            draw_icon(window, context, at, state, shows_selection, colors);
        }
        if reply & answer::AFTER != 0 {
            custom.base.stage = stage::ITEM | stage::AFTER;
            ask(window, &mut custom);
        }
    }
    // SAFETY: it is what was saved before.
    unsafe { RestoreDC(context, saved) };
}

/// What changes the appearance of a row.
struct Looks {
    at: i32,
    state: u32,
    shows_selection: bool,
    colors: Colors,
    each_column: bool,
}

fn draw_row(window: u64, context: u64, looks: &Looks, custom: &mut CustomItem, untouched: u32) {
    let Some(found) = list(window) else {
        return;
    };
    let is_full = found.has_extended(extended::FULL_ROW);
    let Some(bounds) = found.bounds(window, looks.at) else {
        return;
    };
    let count = found.columns.len();
    let chosen = selected_colors(found.has_focus);
    if looks.shows_selection && is_full {
        fill(context, &bounds, chosen.back);
    }
    for column in 0..count {
        let Some(found) = list(window) else {
            return;
        };
        let Some(&shape) = found.columns.get(column) else {
            return;
        };
        let area = found.cell_area(looks.at, column);
        let mut colors = looks.colors;
        let mut reply = 0;
        // SAFETY: what is saved is restored when the cell is finished.
        let saved = unsafe { SaveDC(context) };
        if looks.each_column {
            custom.base.stage = stage::SUBITEM | stage::ITEM | stage::BEFORE;
            custom.base.area = area;
            custom.column = column as i32;
            custom.area = area;
            reply = ask(window, custom);
            colors.text = super::color_or(custom.text, colors.text);
            colors.back = match custom.back {
                back if back == untouched => looks.colors.back,
                back => back,
            };
        }
        if reply & answer::SKIP == 0 && area.width() > 0 {
            let is_chosen = looks.shows_selection && is_full;
            if is_chosen {
                colors = chosen;
            } else if colors.back != NO_COLOR {
                fill(context, &area, colors.back);
            }
            clipped(context, &area, || {
                if column == 0 {
                    draw_first(window, context, looks, colors);
                } else {
                    draw_cell(
                        window,
                        context,
                        looks.at,
                        column,
                        &shape,
                        &area,
                        colors.text,
                    );
                }
            });
        }
        if reply & answer::AFTER != 0 {
            custom.base.stage = stage::SUBITEM | stage::ITEM | stage::AFTER;
            ask(window, custom);
        }
        // SAFETY: it is what was saved before.
        unsafe { RestoreDC(context, saved) };
    }
    let Some(found) = list(window) else {
        return;
    };
    if looks.state & is::FOCUSED != 0 && found.has_focus && is_full && !looks.shows_selection {
        focus(context, &bounds);
    }
}

fn selected_colors(has_focus: bool) -> Colors {
    match has_focus {
        true => Colors {
            text: theme::accent_text(),
            back: theme::accent(),
        },
        false => Colors {
            text: theme::text(),
            back: theme::selected_away(),
        },
    }
}

/// The state box: the program's or a check box.
fn draw_state(found: &List, context: u64, state: u32, x: i32, y: i32, height: i32) {
    let image = state >> 12 & 0xF;
    if image == 0 {
        return;
    }
    if let Some((_, own)) = size_of_images(found.images[2]) {
        let y = y + (height - own) / 2;
        ImageList_Draw(found.images[2], image as i32 - 1, context, x, y, 1);
        return;
    }
    const SIDE: i32 = 13;
    let area = Rect::sized(x + 1, y + (height - SIDE) / 2, SIDE, SIDE);
    check_box(context, &area, image == 2, false);
}

/// The image of an item, blended if it is selected or cut.
fn draw_image(images: u64, at: i32, context: u64, x: i32, y: i32, state: u32, chosen: bool) {
    if at < 0 {
        return;
    }
    let style = if chosen {
        ild::BLEND_HALF
    } else if state & is::CUT != 0 {
        ild::BLEND_QUARTER
    } else {
        0
    };
    let overlay = state & is::OVERLAY;
    ImageList_Draw(
        images,
        at,
        context,
        x,
        y,
        ild::TRANSPARENT | style | overlay,
    );
}

fn draw_first(window: u64, context: u64, looks: &Looks, mut colors: Colors) {
    let given = contents(window, looks.at, 0);
    let width = crate::draw::measure(context, &given.text).x;
    let Some(found) = list(window) else {
        return;
    };
    let mut parts = found.parts_with(window, looks.at, width, &given.text);
    if super::is_virtual(window) && given.indent > 0 {
        let shift = given.indent * found.place.small.x;
        parts.icon.left += shift;
        parts.label.left += shift;
        parts.text = Rect::new(
            parts.text.left + shift,
            parts.text.top,
            (parts.text.right + shift).min(parts.label.right),
            parts.text.bottom,
        );
    }
    let is_full = found.has_extended(extended::FULL_ROW);
    let y = parts.bounds.top;
    let height = parts.bounds.height();
    let state = match super::is_virtual(window) {
        true => looks.state | virtual_state(window, looks.at),
        false => looks.state,
    };
    let Some(found) = list(window) else {
        return;
    };
    let x = parts.icon.left - found.place.state_width;
    draw_state(found, context, state, x, y, height);
    if found.images[1] != 0 {
        let y = y + (height - found.place.small.y) / 2;
        let x = parts.icon.left;
        let is_chosen = looks.shows_selection && found.has_focus && !is_full;
        draw_image(
            found.images[1],
            given.image,
            context,
            x,
            y,
            state,
            is_chosen,
        );
    }
    if looks.shows_selection && !is_full {
        colors = selected_colors(found.has_focus);
        fill(context, &parts.text, colors.back);
    }
    let space = Rect::new(
        parts.label.left + 2,
        parts.label.top,
        parts.label.right - 2,
        parts.label.bottom,
    );
    let color = match is_enabled(window) {
        true => colors.text,
        false => theme::text_disabled(),
    };
    text(context, &given.text, &space, format::LINE, color);
    if looks.state & is::FOCUSED != 0 && found.has_focus && !is_full && !looks.shows_selection {
        focus(context, &parts.text);
    }
}

/// What only the program knows: the check box and the cut mark.
fn virtual_state(window: u64, at: i32) -> u32 {
    let Some(mask) = list(window).map(|list| list.callback_mask) else {
        return 0;
    };
    match mask {
        0 => 0,
        mask => super::ask(window, at, 0, super::mask::STATE).state & mask,
    }
}

fn draw_cell(
    window: u64,
    context: u64,
    at: i32,
    column: usize,
    shape: &Column,
    area: &Rect,
    color: u32,
) {
    let given = contents(window, at, column as i32);
    let Some(found) = list(window) else {
        return;
    };
    let mut space = Rect::new(area.left + 6, area.top, area.right - 6, area.bottom);
    if found.has_extended(extended::SUBITEM_IMAGES) && given.image >= 0 && found.images[1] != 0 {
        let size = found.place.small;
        let y = (area.top + area.bottom - size.y) / 2;
        ImageList_Draw(found.images[1], given.image, context, area.left + 2, y, 1);
        space.left = area.left + size.x + 4;
    }
    let align = match shape.format & fmt::ALIGN {
        fmt::RIGHT => format::RIGHT,
        fmt::CENTER => format::CENTER,
        _ => 0,
    };
    let color = match is_enabled(window) {
        true => color,
        false => theme::text_disabled(),
    };
    text(context, &given.text, &space, format::LINE | align, color);
}

fn draw_icon(window: u64, context: u64, at: i32, state: u32, chosen: bool, mut colors: Colors) {
    let given = contents(window, at, 0);
    let width = crate::draw::measure(context, &given.text).x;
    let Some(found) = list(window) else {
        return;
    };
    let parts = found.parts_with(window, at, width, &given.text);
    let is_big = found.view == view::ICONS || found.view == view::TILES;
    let images = found.images[!is_big as usize];
    let size = if is_big {
        found.place.big
    } else {
        found.place.small
    };
    let (x, y) = (
        (parts.icon.left + parts.icon.right - size.x) / 2,
        (parts.icon.top + parts.icon.bottom - size.y) / 2,
    );
    if images != 0 {
        if is_enabled(window) {
            let is_chosen = chosen && found.has_focus;
            draw_image(images, given.image, context, x, y, state, is_chosen);
        } else {
            draw_disabled(images, given.image, context, x, y);
        }
    }
    let state_x = parts.icon.left - if is_big { 0 } else { found.place.state_width };
    let (top, height) = (parts.icon.top, parts.icon.height());
    draw_state(found, context, state, state_x, top, height);
    if chosen {
        colors = selected_colors(found.has_focus);
    }
    if colors.back != NO_COLOR {
        fill(context, &parts.text, colors.back);
    }
    let space = Rect::new(
        parts.text.left + 2,
        parts.text.top,
        parts.text.right - 2,
        parts.text.bottom,
    );
    let options = match found.view {
        view::ICONS if style_of(window) & style::NO_WRAP == 0 && width > space.width() => {
            format::CENTER | format::WRAP | format::NO_PREFIX | format::END_ELLIPSIS
        }
        view::ICONS => format::CENTER | format::LINE,
        _ => format::LINE,
    };
    let space = match options & format::WRAP {
        0 => space,
        _ => Rect::new(space.left, space.top + 1, space.right, space.bottom),
    };
    let color = match is_enabled(window) {
        true => colors.text,
        false => theme::text_disabled(),
    };
    clipped(context, &parts.text, || {
        text(context, &given.text, &space, options, color)
    });
    if state & is::FOCUSED != 0 && found.has_focus && !chosen {
        focus(context, &parts.text);
    }
}

/// Lists whose rows are drawn by the program.
fn owner_draw(window: u64, context: u64, at: i32, state: u32) {
    const LIST: u32 = 102;
    let Some(found) = list(window) else {
        return;
    };
    let Some(area) = found.bounds(window, at) else {
        return;
    };
    let mut flags = 0;
    if state & is::SELECTED != 0 {
        flags |= item_state::SELECTED;
    }
    if state & is::FOCUSED != 0 && found.has_focus {
        flags |= item_state::FOCUSED;
    }
    let id = id_of(window);
    let mut item = crate::status::DrawItem {
        kind: LIST,
        id: id as u32,
        item: at as u32,
        action: 1,
        state: flags,
        window,
        context,
        area,
        data: found.data_of(at),
    };
    // SAFETY: what is saved is restored right here.
    unsafe {
        let saved = SaveDC(context);
        send(parent_of(window), wm::DRAW_ITEM, id, &raw mut item as u64);
        RestoreDC(context, saved);
    }
}
