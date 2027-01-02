//! The window: the users and the groups on the left, those that there are in the middle and what can
//! be done with the chosen one on the right.

use super::model::{self, Group, User};
use super::{dialogs, properties};
use crate::native::*;
use crate::paint::{self, Canvas, set_visible};
use crate::pane::{Line as PaneLine, Pane};
use crate::rows::{Cell as Text, Row, Thing, View};
use crate::table::{self, Table};
use crate::tree::{self, Folders, Node};
use crate::window::{open_elevated, save_text};
use crate::{CLASS, icons, title};
use ordenes::either;
use ordenes::elevation::is_elevated;
use ordenes::registry::wide;
use std::cell::{Cell, OnceCell, RefCell};

/// The console that `mmc.exe` opens to get here.
const FILE: &str = "lusrmgr.msc";
/// The paths of the tree.
const ROOT: &str = "\\";
const USERS: &str = "\\Users";
const GROUPS: &str = "\\Groups";

mod id {
    pub const NEW_USER: u16 = 1000;
    pub const NEW_GROUP: u16 = 1001;
    pub const EXPORT_LIST: u16 = 1002;
    pub const EXIT: u16 = 1003;
    pub const SET_PASSWORD: u16 = 1010;
    pub const RENAME: u16 = 1011;
    pub const DELETE: u16 = 1012;
    pub const PROPERTIES: u16 = 1013;
    pub const REFRESH: u16 = 1020;
    pub const ELEVATE: u16 = 1021;
    pub const ABOUT: u16 = 1022;
}

use Entry::{Command, Line, Menu};

const fn said<const E: bool>(spanish: &'static str, english: &'static str) -> &'static str {
    if E { english } else { spanish }
}

/// The menus, in English or in Spanish.
struct Menus<const E: bool>;

impl<const E: bool> Menus<E> {
    const NEW_USER: Entry = Command(said::<E>("Usuario &nuevo…", "&New User…"), id::NEW_USER);
    const NEW_GROUP: Entry = Command(said::<E>("&Grupo nuevo…", "New &Group…"), id::NEW_GROUP);
    const RENAME: Entry = Command(
        said::<E>("Cambiar no&mbre…\tF2", "Rena&me…\tF2"),
        id::RENAME,
    );
    const DELETE: Entry = Command(said::<E>("E&liminar\tSupr", "&Delete\tDel"), id::DELETE);
    const PROPERTIES: Entry = Command(
        said::<E>("&Propiedades\tEntrar", "P&roperties\tEnter"),
        id::PROPERTIES,
    );
    const SET_PASSWORD: Entry = Command(
        said::<E>("&Establecer contraseña…", "&Set Password…"),
        id::SET_PASSWORD,
    );
    const REFRESH: Entry = Command(said::<E>("&Actualizar\tF5", "Re&fresh\tF5"), id::REFRESH);

    const MENU: &'static [Entry] = &[
        Menu(
            said::<E>("&Archivo", "&File"),
            &[
                Command(
                    said::<E>("&Exportar lista…", "&Export List…"),
                    id::EXPORT_LIST,
                ),
                Line,
                Command(said::<E>("&Salir\tAlt+F4", "E&xit\tAlt+F4"), id::EXIT),
            ],
        ),
        Menu(
            said::<E>("A&cción", "&Action"),
            &[
                Self::NEW_USER,
                Self::NEW_GROUP,
                Line,
                Self::SET_PASSWORD,
                Self::RENAME,
                Self::DELETE,
                Line,
                Self::PROPERTIES,
            ],
        ),
        Menu(said::<E>("&Ver", "&View"), &[Self::REFRESH]),
        Menu(
            said::<E>("A&yuda", "&Help"),
            &[Command(said::<E>("&Acerca de", "&About"), id::ABOUT)],
        ),
    ];

    const USER_MENU: &'static [Entry] = &[
        Self::SET_PASSWORD,
        Line,
        Self::RENAME,
        Self::DELETE,
        Line,
        Self::PROPERTIES,
    ];
    const GROUP_MENU: &'static [Entry] = &[Self::RENAME, Self::DELETE, Line, Self::PROPERTIES];
    const USERS_MENU: &'static [Entry] = &[Self::NEW_USER, Line, Self::REFRESH];
    const GROUPS_MENU: &'static [Entry] = &[Self::NEW_GROUP, Line, Self::REFRESH];
    const ROOT_MENU: &'static [Entry] = &[Self::NEW_USER, Self::NEW_GROUP, Line, Self::REFRESH];
}

const TITLE_HEIGHT: i32 = 24;
const TREE_WIDTH: i32 = 200;
const PANE_WIDTH: i32 = 200;
const GAP: i32 = 4;

/// What is seen in the middle.
#[derive(Clone, PartialEq, Default)]
enum Shown {
    #[default]
    None,
    Both,
    Users(Vec<User>),
    Groups(Vec<Group>),
}

struct App {
    window: Window,
    tree: Folders,
    table: Table,
    pane: Pane,
    font: usize,
    shown: RefCell<Shown>,
    /// Why they could not be read.
    problem: RefCell<String>,
    /// It is being changed, and the controls notify of it.
    is_busy: Cell<bool>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

fn users_name() -> &'static str {
    either!("Usuarios", "Users")
}

fn groups_name() -> &'static str {
    either!("Grupos", "Groups")
}

/// `chosen`: the path of what is selected at the beginning.
pub fn run(chosen: Option<String>) {
    const REFRESH_EVERY: u32 = 3000;
    start_controls();
    let images = icons::load();
    let name = wide(CLASS);
    let class = Class {
        style: 0,
        procedure,
        extra: [0; 2],
        instance: 0,
        icon: icon(images, icons::GROUP),
        // SAFETY: it is the number of one of the Windows ones.
        cursor: unsafe { LoadCursorW(0, cursor::ARROW) },
        background: 0,
        menu: std::ptr::null(),
        name: name.as_ptr(),
    };
    // SAFETY: the class and its name are valid during the call.
    unsafe { RegisterClassW(&class) };
    let (width, height) = work_area();
    let size = ((width * 19 / 20).min(1060), (height * 17 / 20).min(600));
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let menu = either!(Menus::<false>::MENU, Menus::<true>::MENU);
    let window = Window::create(CLASS, title(), style, size, Window(0), menu_bar(menu));
    let app: &'static App = Box::leak(Box::new(App::new(window, images)));
    APP.with(|cell| cell.set(app).ok());
    app.fill_tree();
    set_visible(app.table.window, true);
    app.arrange();
    let (place, name) = match chosen.as_deref().and_then(|path| path.rsplit_once('\\')) {
        Some((place, name)) if !place.is_empty() => (place, Some(name)),
        _ => (USERS, None),
    };
    app.go(place);
    if let Some(name) = name {
        app.table.choose(&[Thing(name.into())]);
    }
    app.table.choose_first();
    app.show_actions();
    window.show();
    app.table.window.focus();
    // SAFETY: the window is from here.
    unsafe { SetTimer(window.0, 1, REFRESH_EVERY, 0) };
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

impl App {
    fn new(window: Window, images: usize) -> Self {
        let normal = font("Segoe UI", 12);
        let tree = Folders::create(window, images);
        let table = Table::create(window, images);
        for control in [tree.window, table.window] {
            control.send(wm::SET_FONT, normal, 1);
        }
        Self {
            window,
            tree,
            table,
            pane: Pane::create(window, normal),
            font: normal,
            shown: RefCell::default(),
            problem: RefCell::default(),
            is_busy: Cell::new(false),
        }
    }

    fn fill_tree(&self) {
        let node = |parent, path: &str, name: &str, image| Node {
            parent,
            path: path.into(),
            name: name.into(),
            image,
        };
        self.is_busy.set(true);
        self.tree.fill(&[
            node(None, ROOT, title(), icons::CONSOLE),
            node(Some(ROOT), USERS, users_name(), icons::FOLDER),
            node(Some(ROOT), GROUPS, groups_name(), icons::FOLDER),
        ]);
        self.is_busy.set(false);
    }

    /// What is between the tree and the actions.
    fn middle(&self) -> Rect {
        let all = self.window.client();
        let left = TREE_WIDTH + GAP;
        Rect {
            left,
            right: (all.right - PANE_WIDTH - GAP).max(left),
            ..all
        }
    }

    fn arrange(&self) {
        let all = self.window.client();
        let middle = self.middle();
        self.tree.window.place(Rect {
            right: TREE_WIDTH,
            ..all
        });
        self.pane.window().place(Rect {
            left: middle.right + GAP,
            ..all
        });
        self.table.window.place(Rect {
            top: middle.top + TITLE_HEIGHT,
            ..middle
        });
        self.window.repaint();
    }

    fn handle(&'static self, message: u32, w: usize, l: isize) -> Option<isize> {
        match message {
            wm::SIZE => self.arrange(),
            wm::ERASE => return Some(1),
            paint::WM_PAINT => paint::paint(self.window, |canvas| self.draw(canvas)),
            wm::SET_FOCUS => self.table.window.focus(),
            wm::COMMAND if w >> 16 == 0 => self.command(w as u16),
            wm::TIMER => self.refresh(),
            // SAFETY: it is the structure the controls send.
            wm::NOTIFY => return unsafe { self.noticed(l) },
            wm::CONTEXT_MENU => self.context_menu(Window(w), l),
            _ => return None,
        }
        Some(0)
    }

    /// # Safety
    /// `l` is what a `WM_NOTIFY` brings.
    unsafe fn noticed(&'static self, l: isize) -> Option<isize> {
        // SAFETY: all the structures start with the header.
        let Notice { from, code, .. } = unsafe { *(l as *const Notice) };
        if from == self.tree.window && code == tree::SELECTED_OTHER {
            if !self.is_busy.get() {
                self.refresh();
                self.table.choose_first();
                self.show_actions();
            }
        } else if from == self.table.window {
            // SAFETY: it is the one of these two notifications.
            let changed = || unsafe { &*(l as *const table::Changed) };
            match code {
                table::CHANGED if changed().is_selection() => self.show_actions(),
                table::ACTIVATED => self.window.post(wm::COMMAND, id::PROPERTIES.into(), 0),
                table::COLUMN_CLICK => self.table.sort_by(changed().column as usize),
                _ => return None,
            }
        } else {
            return None;
        }
        Some(0)
    }

    // --- What is shown ---

    /// The name of the chosen one, or the path of its place if it is one of both.
    fn chosen(&self) -> Option<String> {
        match &self.table.chosen()[..] {
            [Thing(name)] => Some(name.clone()),
            _ => None,
        }
    }

    fn is_in(&self, place: &str) -> bool {
        self.tree.chosen() == place
    }

    /// Chooses another place of the tree, with what it has.
    fn go(&self, place: &str) {
        self.is_busy.set(true);
        self.tree.choose(place);
        self.is_busy.set(false);
        self.refresh();
    }

    fn refresh(&self) {
        // Changing the list notifies of the selected one.
        if self.is_busy.replace(true) {
            return;
        }
        let place = self.tree.chosen();
        let read = match place.as_str() {
            USERS => model::users().map(Shown::Users),
            GROUPS => model::groups().map(Shown::Groups),
            _ => Ok(Shown::Both),
        };
        let (new, problem) = match read {
            Ok(new) => (new, String::new()),
            Err(code) if place == USERS => (Shown::Users(Vec::new()), model::words(code)),
            Err(code) => (Shown::Groups(Vec::new()), model::words(code)),
        };
        if self.problem.replace(problem.clone()) != problem {
            self.window.repaint();
        }
        if new != *self.shown.borrow() {
            let (view, rows) = match &new {
                Shown::Users(all) => (View::Users, all.iter().map(model::user_row).collect()),
                Shown::Groups(all) => (View::Groups, all.iter().map(model::group_row).collect()),
                Shown::Both | Shown::None => (View::Accounts, places()),
            };
            let old = self.shown.replace(new);
            let is_other =
                std::mem::discriminant(&old) != std::mem::discriminant(&*self.shown.borrow());
            if is_other {
                self.table.show(view, false);
            }
            self.table.set(rows);
            self.show_actions();
        }
        self.is_busy.set(false);
    }

    /// The panel on the right, and what is drawn.
    fn show_actions(&self) {
        use PaneLine::{Action as Do, Heading};
        let mut lines = vec![Heading(title().into())];
        if !self.is_in(GROUPS) {
            lines.push(Do(either!("Usuario nuevo…", "New User…"), id::NEW_USER));
        }
        if !self.is_in(USERS) {
            lines.push(Do(either!("Grupo nuevo…", "New Group…"), id::NEW_GROUP));
        }
        lines.push(Do(
            either!("Exportar lista…", "Export List…"),
            id::EXPORT_LIST,
        ));
        lines.push(Do(either!("Actualizar", "Refresh"), id::REFRESH));
        if !is_elevated() {
            lines.push(Do(
                either!("Abrir como administrador", "Open as administrator"),
                id::ELEVATE,
            ));
        }
        if let Some(chosen) = self.chosen().filter(|_| !self.is_in(ROOT)) {
            lines.push(Heading(chosen));
            if self.is_in(USERS) {
                lines.push(Do(
                    either!("Establecer contraseña…", "Set Password…"),
                    id::SET_PASSWORD,
                ));
            }
            lines.push(Do(either!("Cambiar nombre…", "Rename…"), id::RENAME));
            lines.push(Do(either!("Eliminar", "Delete"), id::DELETE));
            lines.push(Do(either!("Propiedades", "Properties"), id::PROPERTIES));
        }
        self.pane.set(lines);
        self.window.repaint();
    }

    fn draw(&self, canvas: &Canvas) {
        fill(canvas.0, self.window.client(), FACE);
        let middle = self.middle();
        let name = match &*self.shown.borrow() {
            Shown::Users(all) => format!("{} ({})", users_name(), all.len()),
            Shown::Groups(all) => format!("{} ({})", groups_name(), all.len()),
            _ => title().into(),
        };
        let text = match self.problem.borrow().as_str() {
            "" => name,
            problem => format!("{name}: {problem}"),
        };
        let place = Rect {
            left: middle.left + 6,
            bottom: middle.top + TITLE_HEIGHT,
            ..middle
        };
        canvas.text(&text, place, self.font, paint::BLACK, paint::ONE_LINE);
    }

    // --- Keyboard and menus ---

    /// Is it a keyboard message that the window handles?
    fn shortcut(&self, message: &Message) -> bool {
        const TAB: usize = 9;
        const DELETE: usize = 0x2E;
        const F2: usize = 0x71;
        const F5: usize = 0x74;
        if message.message != wm::KEY_DOWN {
            return false;
        }
        match message.w {
            TAB => match Window::focused() == self.table.window {
                true => self.tree.window.focus(),
                false => {
                    self.table.window.focus();
                    self.table.choose_first();
                }
            },
            DELETE => self.command(id::DELETE),
            F2 => self.command(id::RENAME),
            F5 => self.command(id::REFRESH),
            _ => return false,
        }
        true
    }

    fn context_menu(&self, from: Window, l: isize) {
        let mut at = Point {
            x: l as i16 as i32,
            y: (l >> 16) as i16 as i32,
        };
        // With the keyboard it brings no position.
        if l == -1 {
            let area = from.area();
            at = Point {
                x: area.left + 40,
                y: area.top + 40,
            };
        }
        if from != self.table.window && from != self.tree.window {
            return;
        }
        let has_chosen = from == self.table.window && self.chosen().is_some();
        let menu = match self.tree.chosen().as_str() {
            USERS if has_chosen => either!(Menus::<false>::USER_MENU, Menus::<true>::USER_MENU),
            GROUPS if has_chosen => either!(Menus::<false>::GROUP_MENU, Menus::<true>::GROUP_MENU),
            USERS => either!(Menus::<false>::USERS_MENU, Menus::<true>::USERS_MENU),
            GROUPS => either!(Menus::<false>::GROUPS_MENU, Menus::<true>::GROUPS_MENU),
            _ => either!(Menus::<false>::ROOT_MENU, Menus::<true>::ROOT_MENU),
        };
        pop_up(self.window, menu, at, None);
    }

    fn command(&self, command: u16) {
        let failed = |owner: Window, code: u32| self.failed(owner, code);
        match command {
            id::NEW_USER => {
                let created = dialogs::new_user(self.window, &failed);
                self.show_new(USERS, created);
            }
            id::NEW_GROUP => {
                let created = dialogs::new_group(self.window, &failed);
                self.show_new(GROUPS, created);
            }
            id::EXPORT_LIST => {
                let title = either!("Exportar lista", "Export List");
                save_text(self.window, title, &self.table.export());
            }
            id::EXIT => self.window.close(),
            id::REFRESH => self.refresh(),
            id::ELEVATE => self.elevate(),
            id::ABOUT => self.window.inform(either!(
                "Usuarios y grupos locales, de windrost\r\n\r\nMuestra las cuentas y los grupos de \
                 este equipo, y los crea, los cambia y los elimina. También se puede hacer con \
                 «net user» y «net localgroup».",
                "Local Users and Groups, from windrost\r\n\r\nIt shows the accounts and the groups \
                 of this computer, and creates, changes and deletes them. It can also be done with \
                 “net user” and “net localgroup”."
            )),
            _ => self.act(command),
        }
    }

    // --- Changes ---

    fn elevate(&self) {
        let (place, chosen) = (self.tree.chosen(), self.chosen());
        let path = match chosen {
            Some(name) if place != ROOT => Some(format!("{place}\\{name}")),
            _ => None,
        };
        if open_elevated(self.window, Some(FILE), path.as_deref()) {
            self.window.close();
        }
    }

    /// Says what has failed, and offers what may fix it.
    fn failed(&self, owner: Window, code: u32) {
        const DENIED: u32 = 5;
        if code != DENIED || is_elevated() {
            return owner.error(&model::words(code));
        }
        let question = either!(
            "Eso solo lo puede hacer un administrador.\r\n\r\n¿Quieres volver a abrir esta ventana \
             como administrador?",
            "Only an administrator can do that.\r\n\r\nDo you want to open this window again as an \
             administrator?"
        );
        if owner.ask(question) {
            self.elevate();
        }
    }

    fn show_new(&self, place: &str, created: Option<String>) {
        if let Some(name) = created {
            self.go(place);
            self.table.choose(&[Thing(name)]);
        }
    }

    fn act(&self, command: u16) {
        let Some(chosen) = self.chosen() else {
            return;
        };
        if self.is_in(ROOT) {
            if command == id::PROPERTIES {
                self.go(&chosen);
                self.table.choose_first();
            }
            return;
        }
        let is_user = self.is_in(USERS);
        let failed = |owner: Window, code: u32| self.failed(owner, code);
        let result = match command {
            id::SET_PASSWORD if is_user => {
                dialogs::set_password(self.window, &chosen, &failed);
                Ok(())
            }
            id::RENAME => {
                let Some(new) = dialogs::rename(self.window, &chosen) else {
                    return;
                };
                let result = match is_user {
                    true => model::rename_user(&chosen, &new),
                    false => model::rename_group(&chosen, &new),
                };
                self.refresh();
                if result.is_ok() {
                    self.table.choose(&[Thing(new)]);
                }
                result
            }
            id::DELETE => {
                if !self.window.ask(&question(&chosen, is_user)) {
                    return;
                }
                match is_user {
                    true => model::delete_user(&chosen),
                    false => model::delete_group(&chosen),
                }
            }
            id::PROPERTIES if is_user => {
                properties::open_user(self.window, &chosen, self.font, &failed).map(drop)
            }
            id::PROPERTIES => properties::open_group(self.window, &chosen, &failed).map(drop),
            _ => return,
        };
        self.refresh();
        if let Err(code) = result {
            self.failed(self.window, code);
        }
    }
}

/// What there is in the root of the tree.
fn places() -> Vec<Row> {
    let row = |path: &str, name: &str| Row {
        cells: vec![Text(name.into())],
        image: icons::FOLDER,
        thing: Thing(path.into()),
        time: 0,
    };
    vec![row(GROUPS, groups_name()), row(USERS, users_name())]
}

fn question(name: &str, is_user: bool) -> String {
    if is_user {
        return either!(
            format!(
                "¿Quieres eliminar la cuenta «{name}»?\r\n\r\nOtra cuenta que se llame igual será \
                 distinta: no tendrá sus permisos ni sus grupos. Los archivos de su carpeta se \
                 quedan en el disco."
            ),
            format!(
                "Do you want to delete the account “{name}”?\r\n\r\nAnother account with the same \
                 name will be a different one: it will not have its permissions or its groups. The \
                 files in its folder stay on the disk."
            )
        );
    }
    either!(
        format!(
            "¿Quieres eliminar el grupo «{name}»?\r\n\r\nOtro grupo que se llame igual será \
             distinto, y no tendrá sus permisos. Las cuentas que tiene no se eliminan."
        ),
        format!(
            "Do you want to delete the group “{name}”?\r\n\r\nAnother group with the same name \
             will be a different one, and will not have its permissions. The accounts in it are \
             not deleted."
        )
    )
}
