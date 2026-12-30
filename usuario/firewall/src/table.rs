//! The list in the middle.

use crate::native::*;
use crate::rows::{Row, Thing, View};
use ordenes::registry::wide;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const SET_IMAGES: u32 = 0x1003;
const DELETE: u32 = 0x1008;
const DELETE_ALL: u32 = 0x1009;
const NEXT: u32 = 0x100C;
const SHOW: u32 = 0x1013;
const DELETE_COLUMN: u32 = 0x101C;
const HEADER: u32 = 0x101F;
const SET_STATE: u32 = 0x102B;
const SET_EXTENDED: u32 = 0x1036;
const SET_ITEM: u32 = 0x104C;
const INSERT: u32 = 0x104D;
const INSERT_COLUMN: u32 = 0x1061;
const SET_TEXT: u32 = 0x1074;
const HEADER_GET: u32 = 0x120B;
const HEADER_SET: u32 = 0x120C;

/// Avisos.
pub const CHANGED: i32 = -101;
pub const COLUMN_CLICK: i32 = -108;
pub const ACTIVATED: i32 = -114;

const FOCUSED: u32 = 1;
const CHOSEN: u32 = 2;

/// `LVITEMW`.
#[repr(C)]
#[derive(Default)]
struct Item {
    mask: u32,
    row: i32,
    column: i32,
    state: u32,
    state_mask: u32,
    text: usize,
    size: i32,
    image: i32,
    data: isize,
    rest: [usize; 5],
}

/// `LVCOLUMNW`.
#[repr(C)]
#[derive(Default)]
struct Column {
    mask: u32,
    format: i32,
    width: i32,
    text: usize,
    rest: [usize; 4],
}

/// `HDITEMW`.
#[repr(C)]
#[derive(Default)]
struct HeaderItem {
    mask: u32,
    width: i32,
    text: usize,
    bitmap: usize,
    size: i32,
    format: i32,
    rest: [usize; 5],
}

/// `NMLISTVIEW`.
#[repr(C)]
pub struct Changed {
    notice: Notice,
    pub row: i32,
    pub column: i32,
    pub new_state: u32,
    pub old_state: u32,
}

impl Changed {
    /// Has it been selected, or is it no longer?
    pub fn is_selection(&self) -> bool {
        (self.new_state ^ self.old_state) & CHOSEN != 0
    }
}

pub struct Table {
    pub window: Window,
    /// The control notifies in the middle of the changes, so nobody keeps them borrowed.
    rows: RefCell<Rc<Vec<Row>>>,
    columns: RefCell<Vec<(&'static str, i32)>>,
    /// The column it is sorted by and whether it is reversed. None, as they come.
    order: Cell<Option<(usize, bool)>>,
}

impl Table {
    pub fn create(parent: Window, images: usize) -> Self {
        const DETAILS: u32 = 1;
        const SHOW_SELECTION: u32 = 8;
        const SHARE_IMAGES: u32 = 0x40;
        const FULL_ROW: isize = 0x20;
        const DOUBLE_BUFFER: isize = 0x1_0000;
        const SMALL: usize = 1;
        let style = DETAILS | SHOW_SELECTION | SHARE_IMAGES | ws::CHILD;
        let window = Window::create("SysListView32", "", style, (0, 0), parent, 0);
        window.send(SET_EXTENDED, 0, FULL_ROW | DOUBLE_BUFFER);
        window.send(SET_IMAGES, SMALL, images as isize);
        Self {
            window,
            rows: RefCell::default(),
            columns: RefCell::default(),
            order: Cell::new(None),
        }
    }

    pub fn rows(&self) -> Rc<Vec<Row>> {
        self.rows.borrow().clone()
    }

    /// Empties it and puts the columns of another view.
    pub fn show(&self, view: View, has_profiles: bool) {
        self.rows.take();
        self.window.send(DELETE_ALL, 0, 0);
        self.order.set(view.has_rules().then_some((0, false)));
        let columns = view.columns(has_profiles);
        if columns != *self.columns.borrow() {
            self.window.quietly(|| self.put_columns(columns));
        }
        self.show_order();
    }

    fn put_columns(&self, columns: Vec<(&'static str, i32)>) {
        for _ in self.columns.replace(columns) {
            self.window.send(DELETE_COLUMN, 0, 0);
        }
        for (at, (name, width)) in self.columns.borrow().iter().enumerate() {
            const FORMAT_WIDTH_AND_TEXT: u32 = 7;
            let text = wide(name);
            let mut column = Column {
                mask: FORMAT_WIDTH_AND_TEXT,
                width: *width,
                text: text.as_ptr() as usize,
                ..Column::default()
            };
            self.window.send_with(INSERT_COLUMN, at, &mut column);
        }
    }

    /// The arrow in the header.
    fn show_order(&self) {
        const FORMAT: u32 = 4;
        const UP: i32 = 0x400;
        const DOWN: i32 = 0x200;
        let header = Window(self.window.send(HEADER, 0, 0) as usize);
        for column in 0..self.columns.borrow().len() {
            let mut item = HeaderItem {
                mask: FORMAT,
                ..HeaderItem::default()
            };
            header.send_with(HEADER_GET, column, &mut item);
            item.format &= !(UP | DOWN);
            match self.order.get() {
                Some((chosen, true)) if chosen == column => item.format |= DOWN,
                Some((chosen, false)) if chosen == column => item.format |= UP,
                _ => {}
            }
            header.send_with(HEADER_SET, column, &mut item);
        }
    }

    pub fn sort_by(&self, column: usize) {
        let reversed = self.order.get() == Some((column, false));
        self.order.set(Some((column, reversed)));
        self.show_order();
        let rows = self.rows().to_vec();
        self.set(rows);
    }

    /// Changes only what is different, so that whatever is being looked at does not move.
    pub fn set(&self, mut rows: Vec<Row>) {
        if let Some((column, reversed)) = self.order.get() {
            rows.sort_by(|a, b| match reversed {
                true => b.compare(a, column),
                false => a.compare(b, column),
            });
        }
        const MANY: usize = 50;
        match self.rows().len().abs_diff(rows.len()) > MANY {
            // Without drawing it with each one.
            true => self.window.quietly(|| self.update(rows)),
            false => self.update(rows),
        }
    }

    fn update(&self, rows: Vec<Row>) {
        let old = self.rows();
        let chosen = self.chosen();
        let new = Rc::new(rows);
        *self.rows.borrow_mut() = new.clone();
        for (at, row) in new.iter().enumerate() {
            let before = old.get(at);
            if before.is_none_or(|before| before.image != row.image) {
                self.put_image(at, row.image, before.is_none());
            }
            for (column, cell) in row.cells.iter().enumerate() {
                if before.is_none_or(|before| before.cells[column] != *cell) {
                    let text = wide(&cell.0);
                    let mut item = Item {
                        column: column as i32,
                        text: text.as_ptr() as usize,
                        ..Item::default()
                    };
                    self.window.send_with(SET_TEXT, at, &mut item);
                }
            }
        }
        for at in (new.len()..old.len()).rev() {
            self.window.send(DELETE, at, 0);
        }
        // The selection goes with the things, not with their places.
        let is_chosen = |row: &Row| chosen.iter().any(|thing| thing.is_same(&row.thing));
        let wanted: Vec<bool> = new.iter().map(is_chosen).collect();
        let places = self.chosen_places();
        for (at, wanted) in wanted.into_iter().enumerate() {
            if wanted != places.contains(&at) {
                self.set_state(at, if wanted { CHOSEN } else { 0 }, CHOSEN);
            }
        }
    }

    fn put_image(&self, at: usize, image: i32, is_new: bool) {
        const IMAGE: u32 = 2;
        let mut item = Item {
            mask: IMAGE,
            row: at as i32,
            image,
            ..Item::default()
        };
        let message = if is_new { INSERT } else { SET_ITEM };
        self.window.send_with(message, 0, &mut item);
    }

    fn set_state(&self, at: usize, state: u32, state_mask: u32) {
        let mut item = Item {
            state,
            state_mask,
            ..Item::default()
        };
        self.window.send_with(SET_STATE, at, &mut item);
    }

    /// Leaves only these selected.
    pub fn choose(&self, things: &[Thing]) {
        const ALL: usize = usize::MAX;
        let is_wanted = |row: &Row| things.iter().any(|thing| thing.is_same(&row.thing));
        let rows = self.rows();
        let wanted = rows.iter().enumerate().filter(|(_, row)| is_wanted(row));
        let places: Vec<usize> = wanted.map(|(at, _)| at).collect();
        let Some(first) = places.first() else {
            return;
        };
        self.set_state(ALL, 0, CHOSEN);
        for at in &places {
            self.set_state(*at, CHOSEN, CHOSEN);
        }
        self.set_state(*first, FOCUSED, FOCUSED);
        self.window.send(SHOW, *first, 0);
    }

    /// So that the arrows of the keyboard have somewhere to start.
    pub fn choose_first(&self) {
        if self.chosen_places().is_empty() && !self.rows().is_empty() {
            self.set_state(0, FOCUSED | CHOSEN, FOCUSED | CHOSEN);
        }
    }

    fn chosen_places(&self) -> Vec<usize> {
        const THE_CHOSEN: isize = 2;
        let next = |at: usize| {
            let next = self.window.send(NEXT, at, THE_CHOSEN);
            usize::try_from(next).ok()
        };
        // With -1 it starts at the first one.
        std::iter::successors(next(usize::MAX), |&at| next(at)).collect()
    }

    pub fn chosen(&self) -> Vec<Thing> {
        let rows = self.rows();
        let places = self.chosen_places().into_iter();
        places
            .filter_map(|at| rows.get(at).map(|row| row.thing.clone()))
            .collect()
    }

    /// The list as text, with tabs between the columns, as Windows exports it.
    pub fn export(&self) -> String {
        let columns = self.columns.borrow();
        let names = columns.iter().map(|one| one.0);
        let mut text = names.collect::<Vec<_>>().join("\t") + "\r\n";
        for row in self.rows().iter() {
            let cells: Vec<&str> = row.cells.iter().map(|cell| cell.0.as_str()).collect();
            text += &cells.join("\t");
            text += "\r\n";
        }
        text
    }
}
