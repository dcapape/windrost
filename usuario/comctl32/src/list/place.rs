//! Where each item of the list goes, and the scroll bars.

use super::groups::Grid;
use super::{List, extended, list, style, text_of, view};
use crate::base::{client, style_of};
use crate::draw::{line_height, measure, measuring};
use crate::images::size_of_images;
use crate::native::*;

/// The size of a scroll bar.
const BAR: i32 = 17;
/// Width of the check box in front of each item.
const CHECK: i32 = 16;
/// What is added to the icons to separate them.
const ICON_GAP: i32 = 61;
/// Characters that fit next to a small icon.
const SMALL_LETTERS: i32 = 16;
/// Width of the cells without icons.
const NO_ICONS: i32 = 96;

const HORIZONTAL: i32 = 0;
const VERTICAL: i32 = 1;

#[derive(Default)]
pub struct Place {
    /// Interior without the bars.
    pub width: i32,
    pub height: i32,
    /// Where the header ends.
    pub top: i32,
    /// Height of a row.
    pub row: i32,
    pub line: i32,
    pub state_width: i32,
    /// Size of the small images, if there are any, and of the normal ones.
    pub small: Point,
    pub big: Point,
    /// Cells of the views that are not details.
    pub cell: Point,
    pub columns: i32,
    pub rows: i32,
    pub list_width: Option<i32>,
    /// Everything it takes up.
    content: Point,
}

/// Parts of an item.
pub struct Parts {
    pub bounds: Rect,
    pub icon: Rect,
    pub label: Rect,
    /// The name without the part that overflows the column.
    pub text: Rect,
}

impl List {
    fn size_of(&self, which: usize, missing: i32) -> Point {
        let size = size_of_images(self.images[which]);
        let (x, y) = size.unwrap_or((missing, missing));
        Point { x, y }
    }

    /// Calculates the measurements and puts the header and the bars in place.
    pub fn arrange(&mut self, window: u64) {
        let style = style_of(window);
        let inner = client(window);
        let mut width = inner.right;
        let mut height = inner.bottom;
        if style & ws::VERTICAL_SCROLL != 0 {
            width += BAR;
        }
        if style & ws::HORIZONTAL_SCROLL != 0 {
            height += BAR;
        }
        let whole = width;
        let line = match self.place.line {
            0 => line_height(self.font),
            line => line,
        };
        let count = self.count();
        let state_width = match (self.has_extended(extended::CHECK_BOXES), self.images[2]) {
            (false, 0) => 0,
            (_, 0) => CHECK,
            (_, images) => size_of_images(images).map_or(0, |size| size.0),
        };
        let small_width = match size_of_images(self.images[1]) {
            Some((image, _)) => image + SMALL_LETTERS * crate::draw::average_width(self.font),
            None => NO_ICONS,
        } + state_width;
        let (small, big) = (self.size_of(1, 0), self.size_of(0, 32));
        let has_header = self.view == view::REPORT && style & style::NO_HEADER == 0;
        let top = match has_header {
            true => crate::header::height(self.font),
            false => 0,
        };
        let row = match self.view {
            view::LIST => (line + 1).max(small.y + 1),
            _ => match self.asked_height {
                Some(height) => height,
                None => (line + 4).max(small.y + 1),
            },
        };
        let cell = match (self.view, self.spacing) {
            (view::ICONS, Some(spacing)) => spacing,
            (view::ICONS, None) => Point {
                x: big.x + ICON_GAP,
                y: big.y + ICON_GAP,
            },
            (view::TILES, _) => Point {
                x: big.x + 192,
                y: (big.y + 4).max(2 * line + 4),
            },
            (view::SMALL, _) => Point {
                x: small_width,
                y: row,
            },
            _ => Point {
                x: self.place.list_width.unwrap_or(small_width),
                y: row,
            },
        };
        let can_scroll = style & style::NO_SCROLL == 0;
        let (mut needs_x, mut needs_y) = (false, false);
        let (mut columns, mut rows) = (1, 1);
        let mut content = Point::default();
        let mut layout = None;
        // One bar takes up space, and that can make the other necessary.
        for _ in 0..3 {
            let free = Point {
                x: whole - if needs_y { BAR } else { 0 },
                y: height - if needs_x { BAR } else { 0 },
            };
            match self.view {
                view::REPORT => {
                    rows = ((free.y - top) / row.max(1)).max(0);
                    content.x = self.columns.iter().map(|column| column.width).sum();
                    content.y = count.saturating_mul(row).saturating_add(top);
                }
                view::LIST => {
                    rows = ((height - BAR) / cell.y.max(1)).max(1);
                    content.x = ((count + rows - 1) / rows).saturating_mul(cell.x);
                    content.y = 0;
                }
                _ => {
                    columns = (free.x / cell.x.max(1)).max(1);
                    rows = (count + columns - 1) / columns;
                    content.x = 0;
                    content.y = rows.saturating_mul(cell.y);
                    for place in self.items.iter().filter_map(|item| item.place) {
                        content.x = content.x.max(place.x + cell.x);
                        content.y = content.y.max(place.y + cell.y);
                    }
                }
            }
            if self.is_grouped() {
                let is_report = self.view == view::REPORT;
                let found = self.lay_out(&Grid {
                    top,
                    columns,
                    cell: Point {
                        y: if is_report { row } else { cell.y },
                        ..cell
                    },
                    width: free.x,
                    line,
                    is_report,
                });
                content.y = found.bottom;
                layout = Some(found);
            }
            needs_x = can_scroll && content.x > free.x;
            needs_y = can_scroll && content.y > free.y;
        }
        self.place = Place {
            width: whole - if needs_y { BAR } else { 0 },
            height: height - if needs_x { BAR } else { 0 },
            top,
            row,
            line,
            state_width,
            small,
            big,
            cell,
            columns,
            rows,
            list_width: self.place.list_width,
            content,
        };
        self.layout = layout;
        self.scroll = self.clamped_scroll(self.scroll);
        if can_scroll {
            self.set_bars(window, needs_x, needs_y);
        }
        if self.header != 0 && self.view == view::REPORT {
            let area = Rect::sized(-self.scroll.x, 0, whole + self.scroll.x, top);
            crate::base::place(self.header, &area);
        }
    }

    fn set_bars(&self, window: u64, needs_x: bool, needs_y: bool) {
        const RANGE: u32 = 1;
        const PAGE: u32 = 2;
        const POSITION: u32 = 4;
        let place = &self.place;
        let (step_x, step_y) = self.steps();
        let vertical = match self.view {
            // In rows, as programs count them.
            view::REPORT if self.layout.is_none() => {
                (self.count(), place.rows, self.scroll.y / step_y)
            }
            _ => (place.content.y, place.height, self.scroll.y),
        };
        let horizontal = match self.view {
            view::LIST => (
                place.content.x / step_x,
                place.width / step_x,
                self.scroll.x / step_x,
            ),
            _ => (place.content.x, place.width, self.scroll.x),
        };
        let style = style_of(window);
        for (bar, needed, flag, (count, page, position)) in [
            (HORIZONTAL, needs_x, ws::HORIZONTAL_SCROLL, horizontal),
            (VERTICAL, needs_y, ws::VERTICAL_SCROLL, vertical),
        ] {
            if !needed && style & flag == 0 {
                continue;
            }
            let info = ScrollInfo {
                size: size_of::<ScrollInfo>() as u32,
                mask: RANGE | PAGE | POSITION,
                maximum: if needed { count - 1 } else { 0 },
                page: if needed { page.max(1) as u32 } else { 1 },
                position,
                ..ScrollInfo::default()
            };
            // SAFETY: the pointer is valid.
            unsafe { SetScrollInfo(window, bar, &info, 1) };
        }
    }

    /// The scroll step in each direction.
    pub fn steps(&self) -> (i32, i32) {
        let place = &self.place;
        match self.view {
            view::REPORT if self.layout.is_none() => (1, place.row.max(1)),
            view::LIST => (place.cell.x.max(1), 1),
            _ => (1, 1),
        }
    }

    pub fn clamped_scroll(&self, wanted: Point) -> Point {
        let place = &self.place;
        let (step_x, step_y) = self.steps();
        let most_x = match self.view {
            view::LIST => {
                let shown = (place.width / step_x).max(1);
                (place.content.x / step_x - shown).max(0) * step_x
            }
            _ => (place.content.x - place.width).max(0),
        };
        let most_y = match self.view {
            view::REPORT if self.layout.is_none() => {
                (self.count() - place.rows).max(0).saturating_mul(step_y)
            }
            _ => (place.content.y - place.height).max(0),
        };
        let round = |value: i32, step: i32| value.saturating_add(step / 2).div_euclid(step) * step;
        Point {
            x: round(wanted.x, step_x).clamp(0, most_x),
            y: round(wanted.y, step_y).clamp(0, most_y),
        }
    }

    /// Corner of the cell of an item, not counting the scroll.
    pub fn cell_at(&self, at: i32) -> Point {
        let place = &self.place;
        if self.layout.is_some() {
            return self.place_in_group(at);
        }
        match self.view {
            view::REPORT => Point {
                x: 0,
                y: at.saturating_mul(place.row).saturating_add(place.top),
            },
            view::LIST => Point {
                x: at / place.rows.max(1) * place.cell.x,
                y: at % place.rows.max(1) * place.cell.y,
            },
            _ => {
                if let Some(own) = self.items.get(at as usize).and_then(|item| item.place) {
                    return own;
                }
                Point {
                    x: at % place.columns.max(1) * place.cell.x,
                    y: at / place.columns.max(1) * place.cell.y,
                }
            }
        }
    }

    fn indent_of(&self, at: i32) -> i32 {
        let indent = self.items.get(at as usize).map_or(0, |item| item.indent);
        indent * self.place.small.x
    }

    /// Parts of an item, in the window. Measures the name, and may have to request it for that.
    pub fn parts(&self, window: u64, at: i32) -> Option<Parts> {
        if !self.has(at) {
            return None;
        }
        let font = self.font;
        let text = text_of(window, at, 0);
        let width = measuring(font, |context| measure(context, &text).x);
        let found = list(window)?;
        Some(found.parts_with(window, at, width, &text))
    }

    pub fn parts_with(&self, window: u64, at: i32, width: i32, text: &[u16]) -> Parts {
        let place = &self.place;
        let corner = self.cell_at(at);
        let (x, y) = (corner.x - self.scroll.x, corner.y - self.scroll.y);
        match self.view {
            view::REPORT => {
                let total: i32 = self.columns.iter().map(|column| column.width).sum();
                let first = self.columns.first();
                let left = first.map_or(0, |column| column.left);
                let edge = left + first.map_or(0, |column| column.width) - self.scroll.x;
                let start = left - self.scroll.x + 4 + place.state_width + self.indent_of(at);
                let bottom = y + place.row;
                let icon = Rect::new(start, y, start + place.small.x, bottom);
                let label = Rect::new(icon.right, y, edge.max(icon.right), bottom);
                let end = (icon.right + width + 8).min(label.right);
                Parts {
                    bounds: Rect::new(x, y, x + total, bottom),
                    icon,
                    label,
                    text: Rect {
                        right: end.max(label.left),
                        ..label
                    },
                }
            }
            view::LIST | view::SMALL => {
                let gap = if self.view == view::SMALL { 2 } else { 0 };
                let x = x + place.state_width;
                let icon = Rect::new(x, y + gap, x + place.small.x, y + gap + place.row);
                let end = match self.view {
                    view::LIST => x - place.state_width + place.cell.x,
                    _ => icon.right + width + 4,
                };
                let label = Rect::new(icon.right, y + gap, end, y + gap + place.row);
                let text = Rect {
                    right: (icon.right + width + 4).min(end),
                    ..label
                };
                Parts {
                    bounds: Rect::new(x, y + gap, end, y + gap + place.row),
                    icon,
                    label,
                    text,
                }
            }
            view::TILES => {
                let icon = Rect::sized(x + 2, y + 2, place.big.x, place.big.y);
                let end = x + place.cell.x;
                let label = Rect::new(icon.right + 4, y, end, y + place.cell.y);
                Parts {
                    bounds: Rect::sized(x, y, place.cell.x, place.cell.y),
                    icon,
                    label,
                    text: label,
                }
            }
            _ => {
                let most = place.cell.x - 1;
                let icon = Rect::sized(x, y, most, place.big.y + 4);
                let can_wrap = style_of(window) & style::NO_WRAP == 0;
                let (lines, width) = match width + 4 > most {
                    true if can_wrap => (self.lines(text, most - 4), most),
                    true => (1, most),
                    false => (1, width + 4),
                };
                let left = x + (most - width) / 2;
                let top = icon.bottom + 1;
                let label = match self.has_extended(extended::HIDE_LABELS) {
                    true => Rect::new(x, icon.bottom, x + most, icon.bottom),
                    false => Rect::sized(left, top, width, lines * place.line + 2),
                };
                Parts {
                    bounds: Rect::new(x, y, x + most, label.bottom),
                    icon,
                    label,
                    text: label,
                }
            }
        }
    }

    /// Lines of a name below an icon: two at most.
    fn lines(&self, text: &[u16], width: i32) -> i32 {
        use crate::draw::format;
        let mut area = Rect::sized(0, 0, width, 0);
        let options = format::MEASURE | format::WRAP | format::NO_PREFIX;
        measuring(self.font, |context| {
            // SAFETY: the length is that of the text.
            unsafe {
                DrawTextW(
                    context,
                    text.as_ptr(),
                    text.len() as i32,
                    &mut area,
                    options,
                )
            };
        });
        (area.height() / self.place.line.max(1)).clamp(1, 2)
    }

    pub fn bounds(&self, window: u64, at: i32) -> Option<Rect> {
        if self.view == view::REPORT {
            // Without measuring the name, which is not needed.
            return self
                .has(at)
                .then(|| self.parts_with(window, at, 0, &[]).bounds);
        }
        Some(self.parts(window, at)?.bounds)
    }

    pub fn label(&self, window: u64, at: i32) -> Option<Rect> {
        Some(self.parts(window, at)?.text)
    }

    /// A cell of the details.
    pub fn cell_area(&self, at: i32, column: usize) -> Rect {
        let y = self.cell_at(at).y - self.scroll.y;
        match self.columns.get(column) {
            Some(found) => {
                let left = found.left - self.scroll.x;
                Rect::sized(left, y, found.width, self.place.row)
            }
            None => Rect::default(),
        }
    }

    /// Those that are visible, even partly: the first and the one after the last.
    pub fn visible(&self) -> (i32, i32) {
        let place = &self.place;
        let count = self.count();
        if self.layout.is_some() {
            return (0, count);
        }
        let (first, last) = match self.view {
            view::REPORT => {
                let first = self.scroll.y / place.row.max(1);
                let shown = (place.height - place.top) / place.row.max(1) + 1;
                (first, first + shown)
            }
            view::LIST => {
                let first = self.scroll.x / place.cell.x.max(1);
                let shown = place.width / place.cell.x.max(1) + 1;
                (first * place.rows, (first + shown) * place.rows)
            }
            _ if self.items.iter().any(|item| item.place.is_some()) => (0, count),
            _ => {
                let first = self.scroll.y / place.cell.y.max(1);
                let shown = place.height / place.cell.y.max(1) + 2;
                (first * place.columns, (first + shown) * place.columns)
            }
        };
        (first.clamp(0, count), last.clamp(0, count))
    }

    pub fn per_page(&self) -> i32 {
        let place = &self.place;
        match self.view {
            view::REPORT => place.rows,
            view::LIST => place.rows * (place.width / place.cell.x.max(1)).max(1),
            _ => self.count(),
        }
    }

    pub fn top_index(&self) -> i32 {
        if let Some(layout) = &self.layout {
            let top = self.scroll.y + self.place.top;
            let is_shown = |&&at: &&i32| self.cell_at(at).y >= top;
            return layout.order.iter().find(is_shown).copied().unwrap_or(-1);
        }
        match self.view {
            view::REPORT => self.scroll.y / self.place.row.max(1),
            view::LIST => self.scroll.x / self.place.cell.x.max(1) * self.place.rows,
            _ => 0,
        }
    }

    /// How much to scroll for an item to be visible.
    pub fn scroll_to_show(&self, window: u64, at: i32, partial: bool) -> Point {
        let place = &self.place;
        let mut new = self.scroll;
        match self.view {
            view::REPORT if self.layout.is_none() => {
                let row = place.row.max(1);
                let (top, shown) = (self.scroll.y / row, place.rows.max(1));
                let extra = partial as i32;
                if at < top {
                    new.y = at.saturating_mul(row);
                } else if at >= top + shown + extra {
                    new.y = (at - shown + 1).saturating_mul(row);
                }
            }
            _ => {
                let Some(area) = self.bounds(window, at) else {
                    return new;
                };
                // Collapsed, it cannot be shown.
                if self.layout.is_some() && self.position(at) < 0 {
                    return new;
                }
                if area.top < place.top {
                    new.y += area.top - place.top;
                    // With the very first one, its title appears too.
                    if self.layout.is_some() && self.position(at) == 0 {
                        new.y = 0;
                    }
                } else if area.bottom > place.height {
                    new.y += (area.bottom - place.height).min(area.top - place.top);
                }
                let cell = self.cell_at(at).x;
                if self.view == view::LIST {
                    let shown = (place.width / place.cell.x.max(1)).max(1) * place.cell.x;
                    if cell < self.scroll.x {
                        new.x = cell;
                    } else if cell + place.cell.x > self.scroll.x + shown {
                        new.x = cell + place.cell.x - shown;
                    }
                }
            }
        }
        self.clamped_scroll(new)
    }

    /// The item an arrow key goes to.
    pub fn neighbour(&self, at: i32, direction: u64) -> i32 {
        if self.layout.is_some() {
            return self.neighbour_in_groups(at, direction);
        }
        let count = self.count();
        let place = &self.place;
        let step = match (self.view, direction) {
            (view::REPORT, key::UP) => -1,
            (view::REPORT, key::DOWN) => 1,
            (view::REPORT, _) => 0,
            (view::LIST, key::UP) => -1,
            (view::LIST, key::DOWN) => 1,
            (view::LIST, key::LEFT) => -place.rows,
            (view::LIST, _) => place.rows,
            (_, key::LEFT) => -1,
            (_, key::RIGHT) => 1,
            (_, key::UP) => -place.columns,
            (_, _) => place.columns,
        };
        let next = at + step;
        if next >= 0 && next < count { next } else { at }
    }

    /// Space for a drag or for `LVM_APPROXIMATEVIEWRECT`.
    pub fn needed(&self, count: i32) -> Point {
        let place = &self.place;
        match self.view {
            view::REPORT => Point {
                x: self.columns.iter().map(|column| column.width).sum(),
                y: place.top + (count + 1) * place.row,
            },
            view::LIST => Point {
                x: (count + place.rows - 1) / place.rows.max(1) * place.cell.x,
                y: place.rows * place.cell.y,
            },
            _ => Point {
                x: place.columns * place.cell.x,
                y: (count + place.columns - 1) / place.columns.max(1) * place.cell.y,
            },
        }
    }

    pub fn content(&self) -> Point {
        self.place.content
    }
}
