//! The list of the values of a key, with the authorship of each one.

use crate::icons;
use crate::native::*;
use ordenes::registry::{
    self, Answer, Authors, Key, Mark, SZ, Value, is_text, kind_name, until_null, wide,
};
use std::cell::{Cell, Ref, RefCell};
use std::cmp::Ordering;

pub const DEFAULT: &str = "(Predeterminado)";

const SET_IMAGES: u32 = 0x1003;
const DELETE_ALL: u32 = 0x1009;
const NEXT: u32 = 0x100C;
const SHOW: u32 = 0x1013;
const HEADER: u32 = 0x101F;
const SET_STATE: u32 = 0x102B;
const SET_EXTENDED: u32 = 0x1036;
const INSERT: u32 = 0x104D;
const INSERT_COLUMN: u32 = 0x1061;
const SET_TEXT: u32 = 0x1074;
const EDIT: u32 = 0x1076;
const HEADER_GET: u32 = 0x120B;
const HEADER_SET: u32 = 0x120C;

/// Avisos.
pub const CHANGED: i32 = -101;
pub const COLUMN_CLICK: i32 = -108;
pub const ACTIVATED: i32 = -114;
pub const START_EDIT: i32 = -175;
pub const END_EDIT: i32 = -176;

const COLUMNS: [(&str, i32); 7] = [
    ("Nombre", 150),
    ("Tipo", 100),
    ("Datos", 180),
    ("Modificado", 120),
    ("Modificado por", 110),
    ("Creado", 120),
    ("Creado por", 110),
];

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

/// `NMLVDISPINFOW`.
#[repr(C)]
pub struct Edited {
    notice: Notice,
    mask: u32,
    pub row: i32,
    column: i32,
    state: [u32; 2],
    pub text: usize,
}

const FOCUSED: u32 = 1;
const CHOSEN: u32 = 2;

pub struct Row {
    pub value: Value,
    pub authors: Authors,
    /// False if it is the default one and it has not been given anything.
    pub exists: bool,
}

pub fn hexadecimal(data: &[u8]) -> String {
    let bytes: Vec<String> = data.iter().map(|byte| format!("{byte:02x}")).collect();
    bytes.join(" ")
}

/// The name of a program without its folder.
fn file_name(path: &str) -> &str {
    path.rsplit('\\').next().unwrap_or(path)
}

fn date(mark: &Mark) -> String {
    match mark.time {
        0 => String::new(),
        time => ordenes::folders::date(time),
    }
}

impl Row {
    fn kind(&self) -> String {
        match kind_name(self.value.kind) {
            Some(name) => name.to_owned(),
            None => format!("{:#x}", self.value.kind),
        }
    }

    pub fn data(&self) -> String {
        /// What fits across the width; the dialog is there to see it whole.
        const LONGEST: usize = 256;
        let Value { kind, data, .. } = &self.value;
        if !self.exists {
            return "(valor no establecido)".into();
        }
        if let Some(number) = registry::number(*kind, data) {
            let digits = 2 + 2 * data.len();
            return format!("{number:#0digits$x} ({number})");
        }
        match *kind {
            registry::MULTI_SZ => registry::multi_texts(data).join(" "),
            registry::DWORD | registry::QWORD => "(número no válido)".into(),
            kind if is_text(kind) => until_null(&registry::units(data)),
            _ if data.is_empty() => "(valor binario de longitud cero)".into(),
            _ => hexadecimal(&data[..data.len().min(LONGEST)]),
        }
    }

    fn texts(&self) -> [String; COLUMNS.len()] {
        let Authors { created, modified } = &self.authors;
        let name = match &self.value.name[..] {
            "" => DEFAULT,
            name => name,
        };
        [
            name.to_owned(),
            self.kind(),
            self.data(),
            date(modified),
            file_name(&modified.program).to_owned(),
            date(created),
            file_name(&created.program).to_owned(),
        ]
    }

    /// The default one always goes first when sorting by name.
    fn compare(&self, other: &Self, column: usize) -> Ordering {
        let by_name = |row: &Self| row.value.name.to_lowercase();
        let order = match column {
            0 => Ordering::Equal,
            3 => self.authors.modified.time.cmp(&other.authors.modified.time),
            5 => self.authors.created.time.cmp(&other.authors.created.time),
            2 => {
                let number = |row: &Self| registry::number(row.value.kind, &row.value.data);
                let text = |row: &Self| row.data().to_lowercase();
                (number(self).cmp(&number(other))).then_with(|| text(self).cmp(&text(other)))
            }
            _ => {
                let text = |row: &Self| row.texts()[column].to_lowercase();
                text(self).cmp(&text(other))
            }
        };
        order.then_with(|| by_name(self).cmp(&by_name(other)))
    }
}

/// The values of a key, always with the default one.
pub fn read(key: &Key) -> Answer<Vec<Row>> {
    let mut rows = Vec::new();
    for value in key.values()? {
        rows.push(Row {
            // It may have just been deleted.
            authors: key.authors(Some(&value.name)).unwrap_or_default(),
            value,
            exists: true,
        });
    }
    if !rows.iter().any(|row| row.value.name.is_empty()) {
        rows.push(Row {
            value: Value {
                name: String::new(),
                kind: SZ,
                data: Vec::new(),
            },
            authors: Authors::default(),
            exists: false,
        });
    }
    Ok(rows)
}

pub struct List {
    pub window: Window,
    rows: RefCell<Vec<Row>>,
    /// The column it is sorted by and whether it is reversed.
    order: Cell<(usize, bool)>,
}

impl List {
    pub fn create(parent: Window, images: usize) -> Self {
        const DETAILS: u32 = 1;
        const SHOW_SELECTION: u32 = 8;
        const SHARE_IMAGES: u32 = 0x40;
        const EDIT_LABELS: u32 = 0x200;
        const FULL_ROW: isize = 0x20;
        const DOUBLE_BUFFER: isize = 0x1_0000;
        const SMALL: usize = 1;
        let style = DETAILS | SHOW_SELECTION | SHARE_IMAGES | EDIT_LABELS;
        let style = style | ws::CHILD | ws::VISIBLE;
        let window = Window::create("SysListView32", "", style, (0, 0), parent, 0);
        window.send(SET_EXTENDED, 0, FULL_ROW | DOUBLE_BUFFER);
        window.send(SET_IMAGES, SMALL, images as isize);
        for (at, (name, width)) in COLUMNS.into_iter().enumerate() {
            let text = wide(name);
            let mut column = Column {
                mask: 7,
                width,
                text: text.as_ptr() as usize,
                ..Column::default()
            };
            window.send_with(INSERT_COLUMN, at, &mut column);
        }
        let list = Self {
            window,
            rows: RefCell::default(),
            order: Cell::new((0, false)),
        };
        list.show_order();
        list
    }

    /// The arrow in the header.
    fn show_order(&self) {
        const FORMAT: u32 = 4;
        const UP: i32 = 0x400;
        const DOWN: i32 = 0x200;
        let header = Window(self.window.send(HEADER, 0, 0) as usize);
        let (chosen, reversed) = self.order.get();
        for column in 0..COLUMNS.len() {
            let mut item = HeaderItem {
                mask: FORMAT,
                ..HeaderItem::default()
            };
            header.send_with(HEADER_GET, column, &mut item);
            item.format &= !(UP | DOWN);
            if column == chosen {
                item.format |= if reversed { DOWN } else { UP };
            }
            header.send_with(HEADER_SET, column, &mut item);
        }
    }

    pub fn sort_by(&self, column: usize) {
        let (old, reversed) = self.order.get();
        self.order.set((column, column == old && !reversed));
        self.show_order();
        let chosen = self.chosen_names();
        let rows = self.rows.take();
        self.set(rows, &chosen);
    }

    /// Changes what is shown, and leaves the given ones selected.
    pub fn set(&self, mut rows: Vec<Row>, chosen: &[String]) {
        let (column, reversed) = self.order.get();
        rows.sort_by(|a, b| match reversed {
            true => b.compare(a, column),
            false => a.compare(b, column),
        });
        // Before touching the list, which notifies of everything.
        *self.rows.borrow_mut() = Vec::new();
        self.window.quietly(|| {
            self.window.send(DELETE_ALL, 0, 0);
            rows.iter()
                .enumerate()
                .for_each(|(at, row)| self.add(at, row));
        });
        let marked = |row: &Row| chosen.contains(&row.value.name);
        let marked: Vec<usize> = (0..rows.len()).filter(|&at| marked(&rows[at])).collect();
        *self.rows.borrow_mut() = rows;
        for (order, at) in marked.into_iter().enumerate() {
            let state = if order == 0 { FOCUSED | CHOSEN } else { CHOSEN };
            self.set_state(at, state);
        }
    }

    fn add(&self, at: usize, row: &Row) {
        const TEXT_AND_IMAGE: u32 = 3;
        for (column, text) in row.texts().iter().enumerate() {
            let text = wide(text);
            let mut item = Item {
                mask: TEXT_AND_IMAGE,
                row: at as i32,
                column: column as i32,
                text: text.as_ptr() as usize,
                image: match is_text(row.value.kind) {
                    true => icons::TEXT,
                    false => icons::NUMBERS,
                },
                ..Item::default()
            };
            match column {
                0 => self.window.send_with(INSERT, 0, &mut item),
                _ => self.window.send_with(SET_TEXT, at, &mut item),
            };
        }
    }

    fn set_state(&self, at: usize, state: u32) {
        let mut item = Item {
            state,
            state_mask: FOCUSED | CHOSEN,
            ..Item::default()
        };
        self.window.send_with(SET_STATE, at, &mut item);
        self.window.send(SHOW, at, 0);
    }

    pub fn rows(&self) -> Ref<'_, [Row]> {
        Ref::map(self.rows.borrow(), |rows| &rows[..])
    }

    /// The selected ones.
    fn chosen(&self) -> Vec<usize> {
        const THE_CHOSEN: isize = 2;
        let next = |at: usize| {
            let next = self.window.send(NEXT, at, THE_CHOSEN);
            usize::try_from(next).ok()
        };
        // With -1 it starts at the first one.
        std::iter::successors(next(usize::MAX), |&at| next(at)).collect()
    }

    pub fn chosen_names(&self) -> Vec<String> {
        let (chosen, rows) = (self.chosen(), self.rows());
        let names = chosen.iter().filter_map(|&at| rows.get(at));
        names.map(|row| row.value.name.clone()).collect()
    }

    /// The selected one, if it is just one.
    pub fn current(&self) -> Option<Ref<'_, Row>> {
        let [at] = self.chosen()[..] else {
            return None;
        };
        Ref::filter_map(self.rows.borrow(), |rows| rows.get(at)).ok()
    }

    pub fn edit(&self) {
        if let [at] = self.chosen()[..] {
            self.window.focus();
            self.window.send(EDIT, at, 0);
        }
    }
}
