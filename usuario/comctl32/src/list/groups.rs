//! The groups of the list: a title, and below it the items it holds.

use super::input::set_mark;
use super::{Item, List, change_state, end_edit, is, is_virtual, list, lvn, style, unfocus, view};
use crate::base::{
    Header as Notice, client, contains, give_text, notify_with, read_text, redraw, sorted, style_of,
};
use crate::draw::{Direction, chevron, fill, font_or_default, format, frame, measure, text, theme};
use crate::images::{ImageList_Draw, ild, size_of_images};
use crate::native::*;
use alloc::vec::Vec;

/// What is given of a group.
mod field {
    pub const HEADER: u32 = 0x1;
    pub const FOOTER: u32 = 0x2;
    pub const STATE: u32 = 0x4;
    pub const ALIGN: u32 = 0x8;
    pub const ID: u32 = 0x10;
    pub const SUBTITLE: u32 = 0x100;
    pub const TASK: u32 = 0x200;
    pub const ABOVE: u32 = 0x400;
    pub const BELOW: u32 = 0x800;
    pub const IMAGE: u32 = 0x1000;
    pub const EXTENDED_IMAGE: u32 = 0x2000;
    pub const ITEMS: u32 = 0x4000;
    pub const SUBSET: u32 = 0x8000;
}

/// State of a group.
mod state {
    pub const COLLAPSED: u32 = 0x1;
    pub const HIDDEN: u32 = 0x2;
    pub const NO_HEADER: u32 = 0x4;
    pub const COLLAPSIBLE: u32 = 0x8;
    pub const FOCUSED: u32 = 0x10;
    /// Only its first rows are shown, and a link that shows the others.
    pub const SUBSET: u32 = 0x40;
}

/// Parts of a group that are returned when looking up a point.
pub mod hit {
    pub const HEADER: u32 = 0x1000_0000;
    pub const FOOTER: u32 = 0x2000_0000;
    pub const COLLAPSE: u32 = 0x4000_0000;
    pub const SUBSET: u32 = 0x200_0000;
}

/// The item has no group.
pub const NO_GROUP: i32 = -2;
/// The program says it each time.
pub const ASK_GROUP: i32 = -1;
/// Where the ones that are not visible go.
const FAR: Point = Point {
    x: 0,
    y: i32::MIN / 4,
};
const MARGIN: i32 = 8;
const BUTTON: i32 = 24;

/// `LVGROUP`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Raw {
    size: u32,
    mask: u32,
    header: u64,
    header_room: i32,
    footer: u64,
    footer_room: i32,
    id: i32,
    state_mask: u32,
    state: u32,
    align: u32,
    subtitle: u64,
    subtitle_room: i32,
    task: u64,
    task_room: i32,
    above: u64,
    above_room: i32,
    below: u64,
    below_room: i32,
    image: i32,
    extended_image: i32,
    first: i32,
    count: u32,
    subset: u64,
    subset_room: i32,
}

/// The one ending in `uAlign`, from before Vista.
const OLD_SIZE: usize = core::mem::offset_of!(Raw, subtitle);

/// Reads only what the structure says it measures.
unsafe fn read(raw: *const Raw) -> Option<Raw> {
    // SAFETY: the size is the one given by the program, and never more than what there is here.
    unsafe {
        let size = (*raw.cast::<u32>()) as usize;
        if size < OLD_SIZE {
            return None;
        }
        let mut whole = core::mem::zeroed::<Raw>();
        let size = size.min(size_of::<Raw>());
        core::ptr::copy_nonoverlapping(raw.cast::<u8>(), (&raw mut whole).cast(), size);
        if size < size_of::<Raw>() {
            whole.mask &= field::HEADER | field::FOOTER | field::STATE | field::ALIGN | field::ID;
        }
        Some(whole)
    }
}

/// The texts, in the order they have in the structure.
const HEADER: usize = 0;
const FOOTER: usize = 1;
const SUBTITLE: usize = 2;
const TASK: usize = 3;
const ABOVE: usize = 4;
const BELOW: usize = 5;
const SUBSET: usize = 6;
const FIELDS: [u32; 7] = [
    field::HEADER,
    field::FOOTER,
    field::SUBTITLE,
    field::TASK,
    field::ABOVE,
    field::BELOW,
    field::SUBSET,
];

impl Raw {
    fn texts(&self) -> [(u64, i32); 7] {
        [
            (self.header, self.header_room),
            (self.footer, self.footer_room),
            (self.subtitle, self.subtitle_room),
            (self.task, self.task_room),
            (self.above, self.above_room),
            (self.below, self.below_room),
            (self.subset, self.subset_room),
        ]
    }
}

#[derive(Clone, Default)]
pub struct Group {
    pub id: i32,
    texts: [Vec<u16>; 7],
    state: u32,
    align: u32,
    image: Option<i32>,
    extended_image: Option<i32>,
    /// In a list whose items are kept by the program: the first of this group and how many there
    /// are.
    range: Option<(i32, u32)>,
}

impl Group {
    fn holds(&self, at: i32) -> bool {
        self.range
            .is_some_and(|(first, count)| at >= first && ((at - first) as u32) < count)
    }

    fn is(&self, state: u32) -> bool {
        self.state & state != 0
    }

    /// The descriptions, which only go with an image and a centered title.
    fn descriptions(&self) -> impl Iterator<Item = &[u16]> {
        const CENTER: u32 = 2;
        let has_place = self.image.is_some_and(|image| image >= 0)
            && self.extended_image.is_none_or(|image| image < 0)
            && self.align & 7 == CENTER;
        let texts = [&self.texts[ABOVE], &self.texts[BELOW]];
        let texts = texts.into_iter().map(Vec::as_slice);
        texts.filter(move |text| has_place && !text.is_empty())
    }

    unsafe fn change(&mut self, raw: &Raw) {
        for (at, (address, _)) in raw.texts().into_iter().enumerate() {
            if raw.mask & FIELDS[at] != 0 {
                // SAFETY: the caller guarantees it. In groups they are always wide.
                self.texts[at] = unsafe { read_text(address, false) };
            }
        }
        if raw.mask & field::ID != 0 {
            self.id = raw.id;
        }
        if raw.mask & field::STATE != 0 {
            self.state = self.state & !raw.state_mask | raw.state & raw.state_mask;
        }
        if raw.mask & field::ALIGN != 0 {
            self.align = raw.align;
        }
        if raw.mask & field::IMAGE != 0 {
            self.image = Some(raw.image);
        }
        if raw.mask & field::EXTENDED_IMAGE != 0 {
            self.extended_image = Some(raw.extended_image);
        }
        if raw.mask & field::ITEMS != 0 {
            self.range = Some((raw.first, raw.count));
        }
    }
}

/// Where each thing goes, not counting the scroll.
#[derive(Default)]
pub struct Layout {
    places: Vec<Point>,
    /// The visible ones, in the order they go.
    pub order: Vec<i32>,
    /// For each group: its title, its footer, and where it ends.
    areas: Vec<Areas>,
    pub bottom: i32,
    pub right: i32,
}

#[derive(Clone, Copy, Default)]
struct Areas {
    header: Rect,
    footer: Rect,
    /// The link that shows the rows that are missing.
    subset: Rect,
    whole: Rect,
}

/// Measurements used to place the items.
pub struct Grid {
    pub top: i32,
    pub columns: i32,
    pub cell: Point,
    pub width: i32,
    pub line: i32,
    pub is_report: bool,
}

/// `LVGROUPMETRICS`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Metrics {
    size: u32,
    mask: u32,
    /// Around each group.
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
    border_colors: [u32; 4],
    header_color: u32,
    footer_color: u32,
}

#[derive(Default)]
pub struct Groups {
    all: Vec<Group>,
    pub is_on: bool,
    metrics: Metrics,
    /// How many rows are shown of the groups that do not show all of them.
    rows: i32,
    /// The ones that go in the titles.
    pub images: u64,
}

impl List {
    /// The items have to be placed by groups.
    pub fn is_grouped(&self) -> bool {
        self.groups.is_on && self.view != view::LIST
    }

    /// The position of the group of each item. Those that belong to none have the one after the
    /// last.
    fn groups_of_items(&self) -> Vec<usize> {
        let none = self.groups.all.len();
        if self.states.is_empty() {
            let group = |item: &Item| self.group_at(item.group).unwrap_or(none);
            return self.items.iter().map(group).collect();
        }
        let group = |at: i32| self.groups.all.iter().position(|group| group.holds(at));
        let all = 0..self.count();
        all.map(|at| group(at).unwrap_or(none)).collect()
    }

    fn group_at(&self, id: i32) -> Option<usize> {
        self.groups.all.iter().position(|group| group.id == id)
    }

    /// Height of the title of a group.
    fn header_height(&self, group: &Group, line: i32) -> i32 {
        if group.is(state::NO_HEADER) {
            return 0;
        }
        let image = match group.image {
            Some(0..) => size_of_images(self.groups.images).map_or(0, |size| size.1 + 4),
            _ => 0,
        };
        let below = group.descriptions().count() as i32;
        let lines = 1 + !group.texts[SUBTITLE].is_empty() as i32 + below;
        (line * lines + 10).max(image)
    }

    /// Places the items below the title of their group.
    pub fn lay_out(&self, grid: &Grid) -> Layout {
        let count = self.count() as usize;
        let metrics = &self.groups.metrics;
        let mut members: Vec<Vec<i32>> = alloc::vec![Vec::new(); self.groups.all.len() + 1];
        // Those that belong to none go after all the others, without a title.
        for (at, group) in (0..).zip(self.groups_of_items()) {
            members[group].push(at);
        }
        let mut layout = Layout {
            places: alloc::vec![FAR; count],
            order: Vec::with_capacity(count),
            areas: Vec::with_capacity(self.groups.all.len()),
            bottom: grid.top,
            right: 0,
        };
        let mut y = grid.top;
        let left = metrics.left as i32;
        let wide = grid.width - left - metrics.right as i32;
        for (at, members) in members.iter().enumerate() {
            let group = self.groups.all.get(at);
            let is_hidden = group.is_some_and(|group| group.is(state::HIDDEN));
            // An empty group is not shown.
            if members.is_empty() || is_hidden {
                if group.is_some() {
                    layout.areas.push(Areas::default());
                }
                continue;
            }
            y += metrics.top as i32;
            let start = y;
            let height = group.map_or(0, |group| self.header_height(group, grid.line));
            let header = Rect::sized(left, y, wide, height);
            y += height;
            let mut subset = Rect::default();
            if !group.is_some_and(|group| group.is(state::COLLAPSED)) {
                let columns = if grid.is_report {
                    1
                } else {
                    grid.columns.max(1)
                };
                let mut rows = (members.len() as i32 + columns - 1) / columns;
                let most = self.groups.rows;
                let is_cut =
                    most > 0 && rows > most && group.is_some_and(|group| group.is(state::SUBSET));
                if is_cut {
                    rows = most;
                }
                let shown = members.iter().take((rows * columns) as usize);
                for (order, &item) in (0..).zip(shown) {
                    layout.places[item as usize] = Point {
                        x: left + order % columns * grid.cell.x,
                        y: y + order / columns * grid.cell.y,
                    };
                    layout.order.push(item);
                }
                y += rows * grid.cell.y;
                if is_cut {
                    subset = Rect::sized(left, y, wide, grid.line + 6);
                    y += subset.height();
                }
                layout.right = layout
                    .right
                    .max(left + columns.min(members.len() as i32) * grid.cell.x);
            }
            let has_footer = group.is_some_and(|group| !group.texts[FOOTER].is_empty());
            let footer = match has_footer {
                true => Rect::sized(left, y, wide, grid.line + 6),
                false => Rect::default(),
            };
            y += footer.height();
            let whole = Rect::new(left, start, left + wide, y);
            if group.is_some() {
                layout.areas.push(Areas {
                    header,
                    footer,
                    subset,
                    whole,
                });
            }
            y += metrics.bottom as i32;
        }
        layout.bottom = y;
        layout
    }

    pub fn place_in_group(&self, at: i32) -> Point {
        let places = self.layout.as_ref().map(|layout| &layout.places);
        places
            .and_then(|places| places.get(at as usize))
            .copied()
            .unwrap_or(FAR)
    }

    /// A part of a group, in the window.
    fn shown(&self, area: Rect) -> Rect {
        // The titles do not scroll sideways.
        let y = self.scroll.y;
        Rect::new(area.left, area.top - y, area.right, area.bottom - y)
    }

    fn areas_of(&self, at: usize) -> Option<Areas> {
        let areas = self.layout.as_ref()?.areas.get(at)?;
        Some(Areas {
            header: self.shown(areas.header),
            footer: self.shown(areas.footer),
            subset: self.shown(areas.subset),
            whole: self.shown(areas.whole),
        })
    }

    /// The group at a point, and in which part of it.
    pub fn hit_group(&self, x: i32, y: i32) -> Option<(usize, u32)> {
        let layout = self.layout.as_ref()?;
        if self.view == view::REPORT && y < self.place.top {
            return None;
        }
        (0..layout.areas.len()).find_map(|at| {
            let areas = self.areas_of(at)?;
            let is_collapsible = self.groups.all[at].is(state::COLLAPSIBLE);
            if contains(&areas.header, x, y) {
                let is_button = is_collapsible && x >= areas.header.right - BUTTON;
                return Some((
                    at,
                    if is_button {
                        hit::COLLAPSE
                    } else {
                        hit::HEADER
                    },
                ));
            }
            if contains(&areas.subset, x, y) {
                return Some((at, hit::SUBSET));
            }
            contains(&areas.footer, x, y).then_some((at, hit::FOOTER))
        })
    }

    /// The details row at a given height.
    pub fn row_at(&self, y: i32) -> i32 {
        let row = self.place.row.max(1);
        let Some(layout) = &self.layout else {
            return (y - self.place.top).div_euclid(row) + self.scroll.y / row;
        };
        if y < self.place.top {
            return -1;
        }
        let wanted = y + self.scroll.y;
        let is_there = |&at: &i32| {
            let top = layout.places[at as usize].y;
            wanted >= top && wanted < top + row
        };
        layout.order.iter().copied().find(is_there).unwrap_or(-1)
    }

    /// The position of an item in the order in which they are seen.
    pub fn position(&self, at: i32) -> i32 {
        match &self.layout {
            Some(layout) => {
                let found = layout.order.iter().position(|&other| other == at);
                found.map_or(-1, |found| found as i32)
            }
            None => at,
        }
    }

    /// The one at a position in that order, or the nearest.
    pub fn at_position(&self, position: i32) -> i32 {
        match &self.layout {
            Some(layout) => {
                let last = layout.order.len() as i32 - 1;
                let position = position.clamp(0, last.max(0)) as usize;
                layout.order.get(position).copied().unwrap_or(-1)
            }
            None => position.clamp(0, (self.count() - 1).max(0)),
        }
    }

    /// The one an arrow key goes to.
    pub fn neighbour_in_groups(&self, at: i32, direction: u64) -> i32 {
        let Some(layout) = &self.layout else {
            return at;
        };
        let now = self.position(at);
        let from = self.place_in_group(at);
        let is_report = self.view == view::REPORT;
        let next = match direction {
            key::UP | key::LEFT if is_report || direction == key::LEFT => now - 1,
            key::DOWN | key::RIGHT if is_report || direction == key::RIGHT => now + 1,
            _ => {
                // The nearest row in that direction, and in it the one that falls closest.
                let is_up = direction == key::UP;
                let place = |&other: &i32| layout.places[other as usize];
                let is_beyond = |other: &&i32| match is_up {
                    true => place(other).y < from.y,
                    false => place(other).y > from.y,
                };
                let nearest = layout.order.iter().filter(is_beyond).min_by_key(|other| {
                    let place = place(other);
                    ((place.y - from.y).abs(), (place.x - from.x).abs())
                });
                return nearest.copied().unwrap_or(at);
            }
        };
        match next >= 0 && (next as usize) < layout.order.len() {
            true => layout.order[next as usize],
            false => at,
        }
    }
}

// Notifications and mouse.

fn rearrange(window: u64) {
    if let Some(found) = list(window) {
        found.arrange(window);
        redraw(window);
    }
}

/// Changes the state of a group, and reports it.
fn set_state(window: u64, at: usize, value: u32, mask: u32) {
    // `NMLVGROUP`.
    #[repr(C)]
    struct Told {
        header: Notice,
        id: i32,
        new: u32,
        old: u32,
    }
    let Some(group) = list(window).and_then(|list| list.groups.all.get_mut(at)) else {
        return;
    };
    let old = group.state;
    let new = old & !mask | value & mask;
    if new == old {
        return;
    }
    group.state = new;
    let mut told = Told {
        header: Notice::default(),
        id: group.id,
        new,
        old,
    };
    notify_with(window, lvn::GROUP_INFO, &mut told);
    rearrange(window);
}

fn toggle(window: u64, at: usize) {
    let group = list(window).and_then(|list| list.groups.all.get(at));
    let Some(group) = group.filter(|group| group.is(state::COLLAPSIBLE)) else {
        return;
    };
    end_edit(window);
    let value = state::COLLAPSED & !group.state;
    set_state(window, at, value, state::COLLAPSED);
}

/// Leaves the keyboard on the title of a group, or on none.
pub fn set_focus(window: u64, group: Option<usize>) {
    let Some(found) = list(window) else {
        return;
    };
    for at in 0..found.groups.all.len() {
        let value = if Some(at) == group { state::FOCUSED } else { 0 };
        set_state(window, at, value, state::FOCUSED);
    }
}

fn focused(found: &List) -> Option<usize> {
    let is_focused = |group: &Group| group.is(state::FOCUSED);
    found.groups.all.iter().position(is_focused)
}

/// A click on the title: selects its items, or collapses it. Answers whether it was on one.
pub fn left_down(window: u64, at: Point, keys: u64) -> bool {
    const CONTROL: u64 = 8;
    let Some(found) = list(window) else {
        return false;
    };
    let Some((group, part)) = found.hit_group(at.x, at.y) else {
        set_focus(window, None);
        return false;
    };
    if part == hit::FOOTER {
        return false;
    }
    if part == hit::COLLAPSE {
        toggle(window, group);
        return true;
    }
    if part == hit::SUBSET {
        end_edit(window);
        set_state(window, group, 0, state::SUBSET);
        return true;
    }
    if found
        .task_area(window, group)
        .is_some_and(|area| contains(&area, at.x, at.y))
    {
        tell_task(window, group);
        return true;
    }
    let id = found.groups.all[group].id;
    let members = found.members(id);
    set_focus(window, Some(group));
    if style_of(window) & style::SINGLE != 0 {
        return true;
    }
    if keys & CONTROL == 0 {
        super::deselect_all(window);
    }
    for (order, &item) in members.iter().enumerate() {
        change_state(window, item, is::SELECTED, is::SELECTED);
        if order == 0 {
            unfocus(window);
            change_state(window, item, is::FOCUSED, is::FOCUSED);
            set_mark(window, item);
        }
    }
    true
}

/// Two clicks on the title collapse it.
pub fn double_click(window: u64, at: Point) -> bool {
    let hit = list(window).and_then(|list| list.hit_group(at.x, at.y));
    match hit {
        Some((group, hit::HEADER | hit::COLLAPSE)) => {
            toggle(window, group);
            true
        }
        _ => false,
    }
}

/// With the keyboard on a title, the left and right arrows collapse and expand it.
pub fn key_down(window: u64, w: u64) -> bool {
    let Some(group) = list(window).and_then(|list| focused(list)) else {
        return false;
    };
    let value = match w {
        key::LEFT => state::COLLAPSED,
        key::RIGHT => 0,
        key::UP | key::DOWN | key::HOME | key::END => {
            set_focus(window, None);
            return false;
        }
        _ => return false,
    };
    let is_collapsible = list(window)
        .and_then(|list| list.groups.all.get(group))
        .is_some_and(|group| group.is(state::COLLAPSIBLE));
    if is_collapsible {
        set_state(window, group, value, state::COLLAPSED);
    }
    true
}

/// `NMLVLINK`: the title's command has been clicked.
fn tell_task(window: u64, at: usize) {
    const LINK_CLICK: i32 = -184;
    const HOT: u32 = 0x1;
    #[repr(C)]
    struct Told {
        header: Notice,
        mask: u32,
        link: i32,
        state: [u32; 2],
        id: [u16; 48],
        url: [u16; 2084],
        item: i32,
        group: i32,
    }
    let Some(group) = list(window).and_then(|list| list.groups.all.get(at)) else {
        return;
    };
    let mut told = Told {
        header: Notice::default(),
        mask: HOT,
        link: 0,
        state: [0; 2],
        id: [0; 48],
        url: [0; 2084],
        item: -1,
        group: group.id,
    };
    notify_with(window, LINK_CLICK, &mut told);
}

// Dibujo.

impl List {
    fn members(&self, id: i32) -> Vec<i32> {
        let Some(wanted) = self.group_at(id) else {
            return Vec::new();
        };
        let all = (0..).zip(self.groups_of_items());
        all.filter(|&(_, group)| group == wanted)
            .map(|(at, _)| at)
            .collect()
    }

    /// Where the command of a title goes, on the right.
    fn task_area(&self, window: u64, at: usize) -> Option<Rect> {
        let group = self.groups.all.get(at)?;
        let task = &group.texts[TASK];
        if task.is_empty() || window == 0 {
            return None;
        }
        let header = self.areas_of(at)?.header;
        let width = crate::draw::measuring(self.font, |context| measure(context, task).x);
        let button = if group.is(state::COLLAPSIBLE) {
            BUTTON
        } else {
            0
        };
        let right = header.right - button - MARGIN;
        Some(Rect::new(right - width, header.top, right, header.bottom))
    }
}

pub fn draw(window: u64, context: u64) {
    let Some(found) = list(window) else {
        return;
    };
    let whole = client(window);
    for (at, group) in found.groups.all.iter().enumerate() {
        let Some(areas) = found.areas_of(at) else {
            return;
        };
        if areas.whole.bottom <= found.place.top || areas.whole.top >= whole.bottom {
            continue;
        }
        if !areas.header.is_empty() {
            draw_header(window, found, context, at, group, &areas.header);
        }
        if !areas.subset.is_empty() {
            let area = Rect {
                left: areas.subset.left + MARGIN,
                right: areas.subset.right - MARGIN,
                ..areas.subset
            };
            let own: Vec<u16> = "Mostrar todos".encode_utf16().collect();
            let link = match &group.texts[SUBSET] {
                link if link.is_empty() => &own,
                link => link,
            };
            let options = format::ONE_LINE | format::MIDDLE | format::END_ELLIPSIS;
            text(context, link, &area, options, theme::accent_ink());
        }
        if !areas.footer.is_empty() {
            let color = match found.groups.metrics.footer_color {
                0 => theme::text(),
                color => color,
            };
            let area = Rect {
                left: areas.footer.left + MARGIN,
                right: areas.footer.right - MARGIN,
                ..areas.footer
            };
            let options = aligned(group.align >> 3) | format::ONE_LINE | format::MIDDLE;
            text(context, &group.texts[FOOTER], &area, options, color);
        }
    }
}

/// The `LVGA_*` options for the titles; those of the footers are the same, higher up.
fn aligned(align: u32) -> u32 {
    match align & 7 {
        2 => format::CENTER,
        4 => format::RIGHT,
        _ => 0,
    }
}

fn draw_header(window: u64, found: &List, context: u64, at: usize, group: &Group, header: &Rect) {
    let line = found.place.line;
    let mut area = Rect {
        left: header.left + MARGIN,
        right: header.right - MARGIN,
        ..*header
    };
    if group.is(state::FOCUSED) && found.has_focus {
        frame(context, header, theme::accent());
    }
    let middle = header.top + 5 + line / 2;
    if group.is(state::COLLAPSIBLE) {
        let button = Rect::sized(header.right - BUTTON, middle - 8, BUTTON - 4, 16);
        let direction = match group.is(state::COLLAPSED) {
            true => Direction::Down,
            false => Direction::Up,
        };
        chevron(context, &button, direction, 4, theme::arrow());
        area.right = header.right - BUTTON - MARGIN;
    }
    if let Some(task) = found.task_area(window, at) {
        let options = format::ONE_LINE | format::MIDDLE;
        text(
            context,
            &group.texts[TASK],
            &task,
            options,
            theme::accent_ink(),
        );
        area.right = task.left - MARGIN;
    }
    if let (Some(image @ 0..), Some((width, height))) =
        (group.image, size_of_images(found.groups.images))
    {
        let y = (header.top + header.bottom - height) / 2;
        ImageList_Draw(
            found.groups.images,
            image,
            context,
            area.left,
            y,
            ild::TRANSPARENT,
        );
        area.left += width + MARGIN;
    }
    let color = match found.groups.metrics.header_color {
        0 => theme::title(),
        color => color,
    };
    // SAFETY: it is the list's font.
    unsafe { SelectObject(context, font_or_default(found.font)) };
    let title = Rect::sized(area.left, header.top + 5, area.width(), line);
    let options = aligned(group.align) | format::ONE_LINE | format::END_ELLIPSIS;
    text(context, &group.texts[HEADER], &title, options, color);
    // The line that follows the title.
    let width = measure(context, &group.texts[HEADER]).x.min(title.width());
    let (start, end) = match group.align & 7 {
        2 => {
            let left = title.left + (title.width() - width) / 2;
            (left, left + width)
        }
        4 => (title.right - width, title.right),
        _ => (title.left, title.left + width),
    };
    for (left, right) in [(title.left, start - MARGIN), (end + MARGIN, title.right)] {
        if right > left {
            let rule = Rect::new(left, middle, right, middle + 1);
            fill(context, &rule, theme::line());
        }
    }
    let subtitle = &group.texts[SUBTITLE][..];
    let below = [subtitle].into_iter().filter(|text| !text.is_empty());
    let mut top = title.bottom;
    for line_text in below.chain(group.descriptions()) {
        let below = Rect {
            top,
            bottom: top + line,
            ..title
        };
        text(context, line_text, &below, options, theme::text());
        top += line;
    }
}

// Mensajes.

const NOTHING: u64 = u64::MAX;

pub mod lvm {
    pub const STATE: u32 = 0x105C;
    pub const FOCUSED: u32 = 0x105D;
    pub const RECT: u32 = 0x1062;
    pub const INSERT: u32 = 0x1091;
    pub const SET_INFO: u32 = 0x1093;
    pub const INFO: u32 = 0x1095;
    pub const REMOVE: u32 = 0x1096;
    pub const MOVE: u32 = 0x1097;
    pub const COUNT: u32 = 0x1098;
    pub const INFO_BY_INDEX: u32 = 0x1099;
    pub const MOVE_ITEM: u32 = 0x109A;
    pub const SET_METRICS: u32 = 0x109B;
    pub const METRICS: u32 = 0x109C;
    pub const ENABLE: u32 = 0x109D;
    pub const SORT: u32 = 0x109E;
    pub const INSERT_SORTED: u32 = 0x109F;
    pub const REMOVE_ALL: u32 = 0x10A0;
    pub const HAS: u32 = 0x10A1;
    pub const IS_ENABLED: u32 = 0x10AF;
    pub const SET_SUBSET_ROWS: u32 = 0x10BE;
    pub const SUBSET_ROWS: u32 = 0x10BF;
}

/// Compares two groups by their number.
type Order = unsafe extern "system" fn(i32, i32, u64) -> i32;

unsafe fn insert(window: u64, at: i32, raw: *const Raw) -> u64 {
    // SAFETY: the caller guarantees it.
    let Some(raw) = (unsafe { read(raw) }) else {
        return NOTHING;
    };
    let Some(found) = list(window) else {
        return NOTHING;
    };
    if raw.mask & field::ID != 0 && found.group_at(raw.id).is_some() {
        return NOTHING;
    }
    let mut group = Group::default();
    // SAFETY: igual.
    unsafe { group.change(&raw) };
    let count = found.groups.all.len();
    let at = usize::try_from(at).map_or(count, |at| at.min(count));
    found.groups.all.insert(at, group);
    rearrange(window);
    at as u64
}

unsafe fn give(found: &List, at: usize, raw: *mut Raw) -> bool {
    // SAFETY: the caller guarantees it.
    let Some(mut whole) = (unsafe { read(raw) }) else {
        return false;
    };
    let group = &found.groups.all[at];
    for (at, (address, room)) in whole.texts().into_iter().enumerate() {
        if whole.mask & FIELDS[at] != 0 && address != 0 && room > 0 {
            // SAFETY: it is the place given by the program.
            unsafe { give_text(&group.texts[at], address, room, false) };
        }
    }
    if whole.mask & field::STATE != 0 {
        whole.state = group.state & whole.state_mask;
    }
    if whole.mask & field::ALIGN != 0 {
        whole.align = group.align;
    }
    if whole.mask & field::ID != 0 {
        whole.id = group.id;
    }
    if whole.mask & field::IMAGE != 0 {
        whole.image = group.image.unwrap_or(-1);
    }
    if whole.mask & field::EXTENDED_IMAGE != 0 {
        whole.extended_image = group.extended_image.unwrap_or(-1);
    }
    if whole.mask & field::ITEMS != 0 {
        let members = found.members(group.id);
        whole.first = members.first().copied().unwrap_or(-1);
        whole.count = members.len() as u32;
    }
    // SAFETY: the same that was read is written.
    unsafe {
        let size = (*raw.cast::<u32>() as usize).min(size_of::<Raw>());
        // The mask stays as it was.
        whole.mask = (*raw).mask;
        core::ptr::copy_nonoverlapping((&raw const whole).cast::<u8>(), raw.cast(), size);
    }
    true
}

unsafe fn sort(window: u64, order: Option<Order>, data: u64) -> bool {
    let (Some(found), Some(order)) = (list(window), order) else {
        return false;
    };
    let ids: Vec<i32> = found.groups.all.iter().map(|group| group.id).collect();
    // SAFETY: it is the function the program gives for this.
    let compare = |one: usize, two: usize| unsafe { order(ids[one], ids[two], data) };
    let places = sorted(ids.len(), compare);
    let Some(found) = list(window) else {
        return false;
    };
    let old = core::mem::take(&mut found.groups.all);
    let moved = places.iter().filter_map(|&at| old.get(at).cloned());
    found.groups.all = moved.collect();
    rearrange(window);
    true
}

unsafe fn insert_sorted(window: u64, given: u64) -> u64 {
    // `LVINSERTGROUPSORTED`.
    #[repr(C)]
    struct Given {
        order: Option<Order>,
        data: u64,
        group: Raw,
    }
    // SAFETY: it is the structure of the message. Its contents are read according to its size.
    unsafe {
        let given = given as *const Given;
        let (order, data) = ((*given).order, (*given).data);
        let group = &raw const (*given).group;
        let (Some(found), Some(order), Some(raw)) = (list(window), order, read(group)) else {
            return NOTHING;
        };
        let ids: Vec<i32> = found.groups.all.iter().map(|group| group.id).collect();
        let at = ids.iter().position(|&id| order(raw.id, id, data) < 0);
        insert(window, at.unwrap_or(ids.len()) as i32, group)
    }
}

/// A rectangle of a group: its `top` says which part is wanted.
fn area(found: &List, at: usize, part: i32) -> Option<Rect> {
    const WHOLE: i32 = 0;
    const HEADER_AREA: i32 = 1;
    const LABEL: i32 = 2;
    const SUBSET_LINK: i32 = 3;
    let areas = found.areas_of(at)?;
    match part {
        WHOLE => Some(areas.whole),
        HEADER_AREA => Some(areas.header),
        SUBSET_LINK => Some(areas.subset),
        LABEL => {
            let title = &found.groups.all[at].texts[HEADER];
            let width = crate::draw::measuring(found.font, |context| measure(context, title).x);
            let (left, top) = (areas.header.left + MARGIN, areas.header.top + 5);
            Some(Rect::sized(left, top, width, found.place.line))
        }
        _ => None,
    }
}

pub unsafe fn handle(window: u64, message: u32, w: u64, l: u64) -> Option<u64> {
    let found = list(window)?;
    let by_id = found.group_at(w as i32);
    // SAFETY: the pointers of each message are those its documentation says.
    unsafe {
        Some(match message {
            lvm::ENABLE => {
                // Without knowing which items belong to each group, it is not possible.
                let knows = |group: &Group| group.range.is_some();
                if is_virtual(window) && !found.groups.all.iter().any(knows) && w as u32 != 0 {
                    return Some(NOTHING);
                }
                let old = core::mem::replace(&mut found.groups.is_on, w as u32 != 0);
                if old == found.groups.is_on {
                    return Some(0);
                }
                found.scroll = Point::default();
                rearrange(window);
                1
            }
            lvm::IS_ENABLED => found.groups.is_on as u64,
            lvm::SET_SUBSET_ROWS => {
                found.groups.rows = (w as i32).max(0);
                rearrange(window);
                1
            }
            lvm::SUBSET_ROWS => found.groups.rows as u64,
            lvm::INSERT => insert(window, w as i32, l as *const Raw),
            lvm::INSERT_SORTED => {
                insert_sorted(window, w);
                0
            }
            lvm::SET_INFO => {
                let (Some(at), Some(raw)) = (by_id, read(l as *const Raw)) else {
                    return Some(NOTHING);
                };
                let group = &mut found.groups.all[at];
                let state = group.state;
                group.change(&raw);
                let (id, new) = (group.id, group.state);
                // It is notified as if it had been changed by hand.
                group.state = state;
                set_state(window, at, new, u32::MAX);
                rearrange(window);
                id as i64 as u64
            }
            lvm::INFO => match by_id {
                Some(at) if give(found, at, l as *mut Raw) => w as i32 as i64 as u64,
                _ => NOTHING,
            },
            lvm::INFO_BY_INDEX => {
                let is_there = (w as usize) < found.groups.all.len();
                (is_there && give(found, w as usize, l as *mut Raw)) as u64
            }
            lvm::REMOVE => {
                let Some(at) = by_id else {
                    return Some(NOTHING);
                };
                found.groups.all.remove(at);
                rearrange(window);
                at as u64
            }
            lvm::REMOVE_ALL => {
                found.groups.all.clear();
                rearrange(window);
                0
            }
            lvm::MOVE => {
                if let Some(at) = by_id {
                    let group = found.groups.all.remove(at);
                    let to = (l as usize).min(found.groups.all.len());
                    found.groups.all.insert(to, group);
                    rearrange(window);
                }
                0
            }
            lvm::MOVE_ITEM => {
                if let Some(item) = found.items.get_mut(w as usize) {
                    item.group = l as i32;
                    rearrange(window);
                }
                0
            }
            lvm::COUNT => found.groups.all.len() as u64,
            lvm::HAS => by_id.is_some() as u64,
            lvm::STATE => by_id.map_or(0, |at| (found.groups.all[at].state & l as u32) as u64),
            lvm::FOCUSED => focused(found).map_or(NOTHING, |at| at as u64),
            lvm::SORT => sort(window, core::mem::transmute::<u64, Option<Order>>(w), l) as u64,
            lvm::RECT => {
                let target = l as *mut Rect;
                match by_id.and_then(|at| area(found, at, (*target).top)) {
                    Some(area) => {
                        *target = area;
                        1
                    }
                    None => 0,
                }
            }
            lvm::METRICS | lvm::SET_METRICS => {
                const BORDERS: u32 = 1;
                const BORDER_COLORS: u32 = 2;
                const TEXT_COLORS: u32 = 4;
                let given = &mut *(l as *mut Metrics);
                let own = &mut found.groups.metrics;
                let mask = given.mask;
                let (from, to) = match message {
                    lvm::METRICS => (*own, given),
                    _ => (*given, own),
                };
                if mask & BORDERS != 0 {
                    (to.left, to.top) = (from.left, from.top);
                    (to.right, to.bottom) = (from.right, from.bottom);
                }
                if mask & BORDER_COLORS != 0 {
                    to.border_colors = from.border_colors;
                }
                if mask & TEXT_COLORS != 0 {
                    to.header_color = from.header_color;
                    to.footer_color = from.footer_color;
                }
                if message == lvm::SET_METRICS {
                    rearrange(window);
                }
                0
            }
            _ => return None,
        })
    }
}

impl Metrics {
    /// Those of Windows 10: nothing at the sides, and a little below each group.
    pub fn usual() -> Self {
        const BELOW: u32 = 12;
        Self {
            bottom: BELOW,
            ..Self::default()
        }
    }
}

impl Groups {
    pub fn new() -> Self {
        Self {
            metrics: Metrics::usual(),
            ..Self::default()
        }
    }
}
