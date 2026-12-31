//! The window: the path bar, the tree, the list and, below, who has written what is selected.

use crate::dialogs::{self, Query};
use crate::list::{self, List};
use crate::native::*;
use crate::search::{Found, Search};
use crate::tree::{self, Tree};
use crate::{CLASS, TITLE, icons, permissions, system_error};
use ordenes::authors::describe;
use ordenes::registry::{self, Answer, Authors, Key, Path, READ, WRITE, units, wide};
use std::cell::{Cell, OnceCell, RefCell};
use std::time::{Duration, Instant};

mod id {
    pub const IMPORT: u16 = 1000;
    pub const EXPORT: u16 = 1001;
    pub const EXIT: u16 = 1002;
    pub const MODIFY: u16 = 1010;
    pub const MODIFY_BYTES: u16 = 1011;
    pub const DELETE: u16 = 1012;
    pub const RENAME: u16 = 1013;
    pub const COPY_NAME: u16 = 1014;
    pub const FIND: u16 = 1015;
    pub const FIND_NEXT: u16 = 1016;
    pub const REFRESH: u16 = 1017;
    pub const ABOUT: u16 = 1018;
    pub const PERMISSIONS: u16 = 1019;
    pub const NEW_KEY: u16 = 1020;
    /// Plus the type.
    pub const NEW_VALUE: u16 = 1100;
}

use Entry::{Command, Line, Menu};

const NEW: &[Entry] = &[
    Command("&Clave", id::NEW_KEY),
    Line,
    Command("Valor de &cadena", id::NEW_VALUE + registry::SZ as u16),
    Command("Valor &binario", id::NEW_VALUE + registry::BINARY as u16),
    Command(
        "Valor de &DWORD (32 bits)",
        id::NEW_VALUE + registry::DWORD as u16,
    ),
    Command(
        "Valor de &QWORD (64 bits)",
        id::NEW_VALUE + registry::QWORD as u16,
    ),
    Command(
        "Valor de cadena &múltiple",
        id::NEW_VALUE + registry::MULTI_SZ as u16,
    ),
    Command(
        "Valor de cadena &expandible",
        id::NEW_VALUE + registry::EXPAND_SZ as u16,
    ),
];

const MENU: &[Entry] = &[
    Menu(
        "&Archivo",
        &[
            Command("&Importar…", id::IMPORT),
            Command("&Exportar…", id::EXPORT),
            Line,
            Command("&Salir", id::EXIT),
        ],
    ),
    Menu(
        "&Edición",
        &[
            Command("&Modificar…", id::MODIFY),
            Command("Modificar datos &binarios…", id::MODIFY_BYTES),
            Line,
            Menu("&Nuevo", NEW),
            Line,
            Command("&Permisos…", id::PERMISSIONS),
            Line,
            Command("&Eliminar\tSupr", id::DELETE),
            Command("&Cambiar nombre\tF2", id::RENAME),
            Line,
            Command("C&opiar nombre de clave", id::COPY_NAME),
            Line,
            Command("&Buscar…\tCtrl+F", id::FIND),
            Command("B&uscar siguiente\tF3", id::FIND_NEXT),
        ],
    ),
    Menu("&Ver", &[Command("&Actualizar\tF5", id::REFRESH)]),
    Menu("A&yuda", &[Command("&Acerca de", id::ABOUT)]),
];

const KEY_MENU: &[Entry] = &[
    Menu("&Nuevo", NEW),
    Command("&Buscar…", id::FIND),
    Line,
    Command("&Eliminar", id::DELETE),
    Command("&Cambiar nombre", id::RENAME),
    Line,
    Command("E&xportar…", id::EXPORT),
    Command("&Permisos…", id::PERMISSIONS),
    Line,
    Command("C&opiar nombre de clave", id::COPY_NAME),
];

const VALUE_MENU: &[Entry] = &[
    Command("&Modificar…", id::MODIFY),
    Command("Modificar datos &binarios…", id::MODIFY_BYTES),
    Line,
    Command("&Eliminar", id::DELETE),
    Command("&Cambiar nombre", id::RENAME),
];

const EMPTY_MENU: &[Entry] = &[Menu("&Nuevo", NEW)];

const BAR_HEIGHT: i32 = 24;
const DETAILS_HEIGHT: i32 = 62;
const GAP: i32 = 5;
const NARROWEST: i32 = 80;

/// Where Windows stores the last key that was looked at.
const SETTINGS: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Applets\Regedit";
const LAST_KEY: &str = "LastKey";

/// Those that it asks for, and how they end.
const FILES: (&str, &str) = (
    "Archivos de registro (*.reg)\0*.reg\0Todos los archivos\0*.*\0",
    "reg",
);

struct App {
    window: Window,
    address: Window,
    tree: Tree,
    list: List,
    details: Window,
    /// The key being looked at. None in "Equipo".
    path: RefCell<Option<Path>>,
    /// What the tree takes up, and whether it is being changed with the mouse.
    split: Cell<i32>,
    dragging: Cell<bool>,
    query: RefCell<Query>,
    /// The value that is selected when the key is read again, if it has just been renamed.
    renamed: RefCell<Option<String>>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

pub fn run() {
    start_controls();
    let images = icons::load();
    let name = wide(CLASS);
    let class = Class {
        style: 0,
        procedure,
        extra: [0; 2],
        instance: 0,
        icon: icon(images, icons::COMPUTER),
        // SAFETY: it is the number of one of the Windows ones.
        cursor: unsafe { LoadCursorW(0, cursor::ARROW) },
        background: 0,
        menu: std::ptr::null(),
        name: name.as_ptr(),
    };
    // SAFETY: the class and its name are valid during the call.
    unsafe { RegisterClassW(&class) };
    let (width, height) = work_area();
    let size = ((width * 9 / 10).min(1180), (height * 9 / 10).min(700));
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let window = Window::create(CLASS, TITLE, style, size, Window(0), menu_bar(MENU));
    let app = App::new(window, images);
    let app: &'static App = Box::leak(Box::new(app));
    APP.with(|cell| cell.set(app).ok());
    app.arrange();
    window.show();
    app.start();
    run_messages(|message| app.shortcut(message));
}

unsafe extern "system" fn procedure(window: usize, message: u32, w: usize, l: isize) -> isize {
    let app = APP.with(|cell| cell.get().copied());
    // The final messages arrive when the controls are no longer there.
    if let Some(result) = app.and_then(|app| app.handle(message, w, l)) {
        return result;
    }
    if message == wm::DESTROY {
        quit();
        return 0;
    }
    // SAFETY: it is what Windows does with what is not handled.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// The two lines of the authorship.
fn author_lines(authors: &Authors) -> String {
    let marks = [
        ("Creación:", &authors.created),
        ("Último cambio:", &authors.modified),
    ];
    let lines = marks.map(|(what, mark)| {
        // The program, at the end: it is what may not fit.
        let text = match describe(mark) {
            Ok([date, program, user]) => [date, user, program].join("\t"),
            Err(why) => why.to_owned(),
        };
        format!("{what}\t{text}")
    });
    lines.join("\r\n")
}

/// The first name not in use: "Nuevo valor #1", "Nuevo valor #2"…
fn unused(start: &str, used: &[String]) -> String {
    let is_used = |name: &String| used.iter().any(|n| n.to_lowercase() == name.to_lowercase());
    let mut names = (1..).map(|number| format!("{start} #{number}"));
    names.find(|name| !is_used(name)).unwrap_or_default()
}

impl App {
    fn new(window: Window, images: usize) -> Self {
        const AUTO_HSCROLL: u32 = 0x80;
        const READ_ONLY_LINES: u32 = 0x800 | 0x4;
        const EM_SET_TABS: u32 = 0xCB;
        let edit = |style| {
            let style = style | AUTO_HSCROLL | ws::CHILD | ws::VISIBLE;
            Window::create("Edit", "", style, (0, 0), window, 0)
        };
        let address = edit(0);
        let tree = Tree::create(window, images);
        let list = List::create(window, images);
        let details = edit(READ_ONLY_LINES);
        let font = font("Segoe UI", 12);
        for control in [address, tree.0, list.window, details] {
            control.send(wm::SET_FONT, font, 1);
        }
        // In quarters of a letter.
        let mut tabs = [62, 142, 250];
        details.send_with(EM_SET_TABS, tabs.len(), &mut tabs);
        Self {
            window,
            address,
            tree,
            list,
            details,
            path: RefCell::default(),
            split: Cell::new(270),
            dragging: Cell::new(false),
            query: RefCell::default(),
            renamed: RefCell::default(),
        }
    }

    /// Goes back to where it was the last time.
    fn start(&self) {
        let last = Path::parse(SETTINGS)
            .and_then(|path| path.open(READ).ok()?.value(LAST_KEY).ok())
            .and_then(|value| typed_path(&registry::until_null(&units(&value.data))));
        if let Some(path) = last {
            self.tree.go(&path);
        }
        self.tree.0.focus();
    }

    fn save_last(&self) {
        let text = match &*self.path.borrow() {
            Some(path) => path.to_string(),
            None => String::new(),
        };
        if let Some(Ok((key, _))) = Path::parse(SETTINGS).map(|path| path.create(READ | WRITE)) {
            let data = registry::text_data(&text);
            // If it is the same one it is not written, as it would be recorded as a change.
            if key.value(LAST_KEY).is_ok_and(|old| old.data == data) {
                return;
            }
            // It does not matter if it cannot be done.
            let _ = key.set(LAST_KEY, registry::SZ, &data);
        }
    }

    fn arrange(&self) {
        let all = self.window.client();
        let widest = (all.right - GAP - NARROWEST).max(NARROWEST);
        let split = self.split.get().clamp(NARROWEST, widest);
        let top = BAR_HEIGHT + 1;
        let bottom = all.bottom - DETAILS_HEIGHT;
        let place = |window: Window, left, top, right, bottom| {
            window.place(Rect {
                left,
                top,
                right,
                bottom,
            });
        };
        place(self.address, 6, 4, all.right - 6, BAR_HEIGHT - 2);
        place(self.tree.0, 0, top, split, all.bottom);
        place(self.list.window, split + GAP, top, all.right, bottom);
        place(
            self.details,
            split + GAP + 6,
            bottom + 7,
            all.right - 6,
            all.bottom - 3,
        );
    }

    fn handle(&'static self, message: u32, w: usize, l: isize) -> Option<isize> {
        match message {
            wm::SIZE => self.arrange(),
            wm::ERASE => {
                let mut area = self.window.client();
                fill(w, area, FACE);
                area.bottom = BAR_HEIGHT;
                fill(w, area, WHITE);
                return Some(1);
            }
            wm::SET_FOCUS => self.tree.0.focus(),
            wm::SET_CURSOR if w == self.window.0 && l as u16 == 1 && self.is_on_gap() => {
                set_cursor(cursor::SIDES);
                return Some(1);
            }
            wm::LEFT_DOWN if self.is_on_gap() => {
                self.dragging.set(true);
                self.window.capture();
            }
            wm::MOUSE_MOVE if self.dragging.get() => {
                self.split.set(l as i16 as i32 - GAP / 2);
                self.arrange();
                self.window.repaint();
            }
            wm::LEFT_UP if self.dragging.get() => release_mouse(),
            wm::CAPTURE_CHANGED => self.dragging.set(false),
            wm::COMMAND if l == 0 => self.command(w as u16),
            // SAFETY: it is the structure the controls send.
            wm::NOTIFY => return unsafe { self.noticed(l) },
            wm::CONTEXT_MENU => self.context_menu(Window(w), l),
            wm::RELOAD => {
                let renamed = self.renamed.take().map(|name| vec![name]);
                self.show_key(&renamed.unwrap_or_else(|| self.list.chosen_names()));
            }
            wm::EDIT_LABEL if w == 0 => self.list.edit(),
            wm::EDIT_LABEL => self.tree.edit(self.tree.selected()),
            wm::DESTROY => {
                self.save_last();
                return None;
            }
            _ => return None,
        }
        Some(0)
    }

    fn is_on_gap(&self) -> bool {
        let point = self.window.mouse();
        let left = self.split.get();
        point.y > BAR_HEIGHT && (left..left + GAP).contains(&point.x)
    }

    /// # Safety
    /// `l` is what a `WM_NOTIFY` brings.
    unsafe fn noticed(&'static self, l: isize) -> Option<isize> {
        // SAFETY: all the structures start with the header, and each notification brings its own.
        let text = |text: usize| (text != 0).then(|| unsafe { read_text(text as *const u16) });
        let Notice { from, code, .. } = unsafe { *(l as *const Notice) };
        if from == self.tree.0 {
            match code {
                tree::ASKED => self.tree.answer(unsafe { &mut *(l as *mut tree::Asked) }),
                tree::EXPANDING => {
                    const EXPAND: u32 = 2;
                    let changed = unsafe { &*(l as *const tree::Changed) };
                    if changed.action & 3 == EXPAND {
                        self.tree.fill(changed.new.item);
                    }
                }
                tree::SELECTED_OTHER => {
                    let changed = unsafe { &*(l as *const tree::Changed) };
                    *self.path.borrow_mut() = self.tree.path(changed.new.item);
                    self.show_key(&[]);
                }
                tree::START_EDIT => {
                    let item = unsafe { (*(l as *const tree::Asked)).item.item };
                    return Some(self.tree.is_root(item).into());
                }
                tree::END_EDIT => {
                    let item = unsafe { &(*(l as *const tree::Asked)).item };
                    let name = text(item.text);
                    return Some(name.is_some_and(|name| self.rename_key(&name)).into());
                }
                _ => return None,
            }
        } else if from == self.list.window {
            match code {
                list::CHANGED => {
                    let changed = unsafe { &*(l as *const list::Changed) };
                    const CHOSEN: u32 = 2;
                    if (changed.new_state ^ changed.old_state) & CHOSEN != 0 {
                        self.show_details();
                    }
                }
                list::COLUMN_CLICK => {
                    let column = unsafe { (*(l as *const list::Changed)).column };
                    self.list.sort_by(column as usize);
                }
                list::ACTIVATED => self.command(id::MODIFY),
                list::START_EDIT => {
                    let row = unsafe { (*(l as *const list::Edited)).row };
                    let rows = self.list.rows();
                    let is_default = |row: &list::Row| row.value.name.is_empty();
                    return Some(rows.get(row as usize).is_none_or(is_default).into());
                }
                list::END_EDIT => {
                    let edited = unsafe { &*(l as *const list::Edited) };
                    let name = text(edited.text);
                    let row = edited.row as usize;
                    return Some(
                        name.is_some_and(|name| self.rename_value(row, &name))
                            .into(),
                    );
                }
                _ => return None,
            }
        } else {
            return None;
        }
        Some(0)
    }

    // --- What is shown ---

    /// Reads the selected key and leaves those values selected.
    fn show_key(&self, chosen: &[String]) {
        let path = self.path.borrow().clone();
        let text = match &path {
            Some(path) => format!(r"Equipo\{path}"),
            None => "Equipo".into(),
        };
        self.address.set_text(&text);
        let rows = path.map(|path| path.open(READ).and_then(|key| list::read(&key)));
        // If it cannot be read, the reason is given below.
        let rows = rows.and_then(Result::ok).unwrap_or_default();
        self.list.set(rows, chosen);
        self.show_details();
    }

    /// Whose the selected value is or, if there is none, the key.
    fn show_details(&self) {
        let value = self.list.current().filter(|row| row.exists);
        let text = match (value, &*self.path.borrow()) {
            (Some(row), _) => {
                let name = match &row.value.name[..] {
                    "" => list::DEFAULT,
                    name => name,
                };
                format!("Valor «{name}»\r\n{}", author_lines(&row.authors))
            }
            (None, Some(path)) => match path.open(READ).and_then(|key| key.authors(None)) {
                Ok(authors) => {
                    let name = path.split().map(|(_, name)| name.to_owned());
                    let name = name.unwrap_or_else(|| path.to_string());
                    format!("Clave «{name}»\r\n{}", author_lines(&authors))
                }
                Err(code) => format!("No se puede leer la clave: {}", system_error(code)),
            },
            (None, None) => String::new(),
        };
        self.details.set_text(&text);
    }

    /// Shows why something could not be done.
    fn check<T>(&self, what: &str, result: Answer<T>) -> Option<T> {
        match result {
            Ok(result) => Some(result),
            Err(code) => {
                self.window
                    .error(&format!("{what}\r\n{}", system_error(code)));
                None
            }
        }
    }

    fn open(&self) -> Answer<Key> {
        match &*self.path.borrow() {
            Some(path) => path.open(READ | WRITE),
            None => Err(registry::ACCESS_DENIED),
        }
    }

    // --- Keyboard and menus ---

    /// Is it a keyboard message that the window handles?
    fn shortcut(&self, message: &Message) -> bool {
        const TAB: usize = 9;
        const ENTER: usize = 13;
        const ESCAPE: usize = 27;
        const DELETE: usize = 0x2E;
        const F2: usize = 0x71;
        const F3: usize = 0x72;
        const F5: usize = 0x74;
        const SHIFT: i32 = 0x10;
        const CONTROL: i32 = 0x11;
        const D: usize = b'D' as usize;
        const F: usize = b'F' as usize;
        let focus = Window::focused();
        let panes = [self.address, self.tree.0, self.list.window, self.details];
        // If it is none of them, it is the field of a name being changed.
        let Some(at) = panes.iter().position(|&pane| pane == focus) else {
            return false;
        };
        let in_panes = at == 1 || at == 2;
        if message.message == wm::ALT_KEY_DOWN && message.w == D {
            const EM_SET_SELECTION: u32 = 0xB1;
            self.address.focus();
            self.address.send(EM_SET_SELECTION, 0, -1);
            // It goes on its way, so that it does not look as if Alt was pressed alone.
            return false;
        }
        if message.message != wm::KEY_DOWN {
            return false;
        }
        let command = match (is_pressed(CONTROL), message.w) {
            (true, F) => id::FIND,
            (true, _) => return false,
            (_, TAB) => {
                let step = if is_pressed(SHIFT) { 3 } else { 1 };
                panes[(at + step) % panes.len()].focus();
                return true;
            }
            (_, F3) => id::FIND_NEXT,
            (_, F5) => id::REFRESH,
            (_, ENTER) if at == 0 => {
                self.go_to_typed();
                return true;
            }
            (_, ESCAPE) if at == 0 => {
                self.show_key(&self.list.chosen_names());
                self.tree.0.focus();
                return true;
            }
            (_, DELETE) if in_panes => id::DELETE,
            (_, F2) if in_panes => id::RENAME,
            _ => return false,
        };
        self.command(command);
        true
    }

    fn go_to_typed(&self) {
        let text = self.address.text();
        match typed_path(&text) {
            Some(path) => {
                if self.tree.go(&path) {
                    self.tree.0.focus();
                } else {
                    self.window.error(&format!("No existe la clave {path}."));
                }
            }
            None => self.window.error(&format!("«{text}» no es una clave.")),
        }
    }

    fn context_menu(&self, from: Window, l: isize) {
        let mut at = Point {
            x: l as i16 as i32,
            y: (l >> 16) as i16 as i32,
        };
        // With the keyboard it brings no position.
        let by_keyboard = l == -1;
        if by_keyboard {
            let area = from.area();
            at = Point {
                x: area.left + 40,
                y: area.top + 40,
            };
        }
        if from == self.tree.0 {
            if !by_keyboard {
                match self.tree.under_mouse() {
                    0 => return,
                    item => self.tree.select(item),
                }
            }
            if self.path.borrow().is_some() {
                self.tree.0.focus();
                pop_up(self.window, KEY_MENU, at, None);
            }
        } else if from == self.list.window && self.path.borrow().is_some() {
            match self.list.chosen_names().is_empty() {
                true => pop_up(self.window, EMPTY_MENU, at, None),
                false => pop_up(self.window, VALUE_MENU, at, Some(id::MODIFY)),
            }
        }
    }

    fn command(&self, command: u16) {
        match command {
            id::IMPORT => self.import(),
            id::EXPORT => self.export(),
            id::EXIT => self.window.close(),
            id::MODIFY => self.modify(false),
            id::MODIFY_BYTES => self.modify(true),
            id::DELETE => self.delete(),
            id::RENAME if self.is_on_values() => self.list.edit(),
            id::RENAME => self.tree.edit(self.tree.selected()),
            id::COPY_NAME => {
                if let Some(path) = &*self.path.borrow() {
                    self.window.copy(&path.to_string());
                }
            }
            id::FIND => {
                let old = self.query.borrow().clone();
                if let Some(query) = dialogs::find(self.window, &old) {
                    *self.query.borrow_mut() = query;
                    self.find_next();
                }
            }
            id::FIND_NEXT if self.query.borrow().text.is_empty() => self.command(id::FIND),
            id::FIND_NEXT => self.find_next(),
            id::REFRESH => {
                let path = self.path.borrow().clone();
                let chosen = self.list.chosen_names();
                self.tree.refresh_all();
                // It may no longer be there, or have changed place.
                if let Some(path) = path.filter(|path| Some(path) != self.path.borrow().as_ref()) {
                    self.tree.go(&path);
                }
                self.show_key(&chosen);
            }
            id::ABOUT => self.window.inform(
                "Editor del Registro de windrost\r\n\r\nAdemás de cambiar el registro, enseña qué \
                 programa y qué usuario crearon cada clave y cada valor, quién los cambió por \
                 última vez, y cuándo.",
            ),
            id::PERMISSIONS => {
                let path = self.path.borrow().clone();
                if let Some(path) = path {
                    permissions::open(self.window, &path);
                    // It may no longer let itself be read, or do it again.
                    self.show_key(&self.list.chosen_names());
                }
            }
            id::NEW_KEY => self.new_key(),
            kind if (id::NEW_VALUE..id::NEW_VALUE + 12).contains(&kind) => {
                self.new_value((kind - id::NEW_VALUE).into());
            }
            _ => {}
        }
    }

    /// Is the focus on the list, with something selected?
    fn is_on_values(&self) -> bool {
        Window::focused() == self.list.window && !self.list.chosen_names().is_empty()
    }

    // --- Cambios ---

    fn new_key(&self) {
        let parent = self.tree.selected();
        let result = self.open().and_then(|key| {
            let name = unused("Nueva clave", &key.children()?);
            key.create(&name, READ)?;
            Ok(name)
        });
        if let Some(name) = self.check("No se puede crear la clave.", result) {
            self.tree.add(parent, &name);
            self.window.post(wm::EDIT_LABEL, 1, 0);
        }
    }

    fn new_value(&self, kind: u32) {
        let data = match kind {
            registry::DWORD => vec![0; 4],
            registry::QWORD => vec![0; 8],
            registry::BINARY => Vec::new(),
            registry::MULTI_SZ => registry::multi_data([]),
            _ => registry::text_data(""),
        };
        let result = self.open().and_then(|key| {
            let used: Vec<String> = key.values()?.into_iter().map(|value| value.name).collect();
            let name = unused("Nuevo valor", &used);
            key.set(&name, kind, &data)?;
            Ok(name)
        });
        if let Some(name) = self.check("No se puede crear el valor.", result) {
            self.show_key(&[name]);
            self.window.post(wm::EDIT_LABEL, 0, 0);
        }
    }

    fn rename_key(&self, name: &str) -> bool {
        let Some(path) = self.path.borrow().clone() else {
            return false;
        };
        let Some((parent, old)) = path.split() else {
            return false;
        };
        if old == name {
            return true;
        }
        let result = match name.is_empty() || name.contains('\\') {
            true => Err(registry::ACCESS_DENIED),
            false => parent
                .open(READ | WRITE)
                .and_then(|key| key.rename(old, name)),
        };
        let problem = format!(
            "No se puede llamar «{name}» a la clave: ya hay otra, el nombre no vale o es del sistema."
        );
        if self.check(&problem, result).is_none() {
            return false;
        }
        *self.path.borrow_mut() = Some(parent.child(name));
        self.window.post(wm::RELOAD, 0, 0);
        true
    }

    fn rename_value(&self, row: usize, name: &str) -> bool {
        let old = self.list.rows().get(row).map(|row| row.value.name.clone());
        let Some(old) = old.filter(|old| old != name) else {
            return true;
        };
        let used = |row: &list::Row| {
            row.value.name.to_lowercase() == name.to_lowercase() && row.value.name != old
        };
        if name.is_empty() || self.list.rows().iter().any(used) {
            let problem = format!("No se puede llamar «{name}» al valor: ya hay otro.");
            self.window.error(&problem);
            return false;
        }
        let result = self
            .open()
            .and_then(|key| match name.to_lowercase() == old.to_lowercase() {
                // It is the same one with different case: it has to be removed first.
                true => {
                    let value = key.value(&old)?;
                    key.delete_value(&old)?;
                    key.set(name, value.kind, &value.data)
                }
                false => key.rename_value(&old, name),
            });
        let done = self
            .check("No se puede cambiar el nombre.", result)
            .is_some();
        *self.renamed.borrow_mut() = done.then(|| name.to_owned());
        // When the list has finished changing it.
        self.window.post(wm::RELOAD, 0, 0);
        done
    }

    fn delete(&self) {
        if self.is_on_values() {
            let names = self.list.chosen_names();
            let question = match &names[..] {
                [_] => "¿Seguro que quieres eliminar este valor?",
                _ => "¿Seguro que quieres eliminar estos valores?",
            };
            if !self.window.ask(question) {
                return;
            }
            let exists = |name: &&String| {
                let rows = self.list.rows();
                rows.iter()
                    .any(|row| row.exists && row.value.name == **name)
            };
            let result = self.open().and_then(|key| {
                let mut names = names.iter().filter(exists);
                names.try_for_each(|name| key.delete_value(name))
            });
            self.check("No se puede eliminar.", result);
            self.show_key(&[]);
            return;
        }
        let item = self.tree.selected();
        let Some(path) = self.path.borrow().clone() else {
            return;
        };
        if self.tree.is_root(item) {
            return;
        }
        let question = format!(
            "¿Seguro que quieres eliminar esta clave, con todo lo que tiene dentro?\r\n\r\n{path}"
        );
        if self.window.ask(&question) {
            let result = registry::delete(&path, 0);
            match self.check("No se puede eliminar la clave.", result) {
                Some(()) => self.tree.remove(item),
                // A part may have been deleted.
                None => self.command(id::REFRESH),
            }
        }
    }

    fn modify(&self, as_bytes: bool) {
        let Some((name, kind, data)) = self.list.current().map(|row| {
            let value = &row.value;
            (value.name.clone(), value.kind, value.data.clone())
        }) else {
            return;
        };
        let owner = self.window;
        // What a text field would alter is edited as bytes.
        let units = units(&data);
        let text = String::from_utf16(units.split(|&unit| unit == 0).next().unwrap_or_default());
        let is_plain = |text: &String| !text.replace("\r\n", "").contains(['\r', '\n']);
        let new = match (kind, registry::number(kind, &data)) {
            _ if as_bytes => dialogs::edit_bytes(owner, &name, &data),
            (registry::DWORD, Some(number)) => dialogs::edit_number(owner, &name, number, 32)
                .map(|number| (number as u32).to_le_bytes().to_vec()),
            (registry::QWORD, Some(number)) => dialogs::edit_number(owner, &name, number, 64)
                .map(|number| number.to_le_bytes().to_vec()),
            (registry::MULTI_SZ, _) => {
                dialogs::edit_texts(owner, &name, &registry::multi_texts(&data))
                    .map(|texts| registry::multi_data(texts.iter().map(String::as_str)))
            }
            (registry::SZ | registry::EXPAND_SZ, _) if text.as_ref().is_ok_and(is_plain) => {
                dialogs::edit_text(owner, &name, &text.unwrap_or_default())
                    .map(|text| registry::text_data(&text))
            }
            _ => dialogs::edit_bytes(owner, &name, &data),
        };
        if let Some(new) = new {
            let result = self.open().and_then(|key| key.set(&name, kind, &new));
            self.check("No se puede cambiar el valor.", result);
            self.show_key(&[name]);
        }
        self.list.window.focus();
    }

    fn import(&self) {
        if let Some(file) = self
            .window
            .ask_file("Importar archivo del registro", FILES, false)
            && crate::import_asking(self.window, &file)
        {
            self.command(id::REFRESH);
        }
    }

    fn export(&self) {
        let path = self.path.borrow().clone();
        if let Some(file) = self
            .window
            .ask_file("Exportar archivo del registro", FILES, true)
        {
            set_cursor(cursor::WAIT);
            let result = crate::export(&file, path.as_ref());
            set_cursor(cursor::ARROW);
            if let Err(problem) = result {
                self.window.error(&problem);
            }
        }
    }

    fn find_next(&self) {
        /// What is searched between one look at the messages and the next.
        const TURN: Duration = Duration::from_millis(40);
        let query = self.query.borrow().clone();
        let path = self.path.borrow().clone();
        let after = self.list.chosen_names().pop();
        let mut search = Search::new(&query, path.as_ref());
        // First, what is left of the current key.
        let here = path.and_then(|path| search.values(&path, after.as_deref()));
        let found = match here {
            Some(found) => Some(Some(found)),
            None => dialogs::wait(self.window, "Buscando en el registro…", &mut || {
                let start = Instant::now();
                while start.elapsed() < TURN {
                    if let Some(result) = search.step() {
                        return Some(result);
                    }
                }
                None
            }),
        };
        match found {
            // It has been canceled.
            None => {}
            Some(None) => self
                .window
                .inform("No hay más coincidencias en el registro."),
            Some(Some(Found::Key(path))) => {
                self.tree.go(&path);
                self.tree.0.focus();
            }
            Some(Some(Found::Value(path, name))) => {
                self.tree.go(&path);
                self.show_key(&[name]);
                self.list.window.focus();
            }
        }
    }
}

/// A path written by hand, with "Equipo" in front or without it.
fn typed_path(text: &str) -> Option<Path> {
    let text = text.trim();
    let start = text.split(['\\', '/']).next().unwrap_or_default();
    let has_top = ["equipo", "computer", "mi pc"].contains(&&start.to_lowercase()[..]);
    let rest = if has_top {
        text.get(start.len() + 1..)?
    } else {
        text
    };
    Path::parse(rest)
}

/// # Safety
/// The text ends in a null.
unsafe fn read_text(text: *const u16) -> String {
    // SAFETY: the caller guarantees it.
    let units = (0..).map(|at| unsafe { *text.add(at) });
    String::from_utf16_lossy(&units.take_while(|&unit| unit != 0).collect::<Vec<_>>())
}
