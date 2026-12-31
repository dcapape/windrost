//! The window of the scheduled tasks: the folders, the tasks of one of them, what is known about the
//! chosen one and what can be done with it.

use crate::native::*;
use crate::paint::{self, Canvas, set_visible};
use crate::pane::{Line as PaneLine, Pane};
use crate::rows::{Thing, View};
use crate::schedule::{self, Info};
use crate::table::{self, Table};
use crate::tree::{self, Folders};
use crate::window::{open_elevated, save_text};
use crate::{CLASS, action_dialog, icons, new_task, task_properties, title};
use ordenes::either;
use ordenes::elevation::is_elevated;
use ordenes::regfile;
use ordenes::registry::wide;
use ordenes::tasks::definition::Task;
use ordenes::tasks::{self, CREATE, state};
use std::cell::{Cell, OnceCell, RefCell};
use std::path::Path;
use std::rc::Rc;

/// The console that `mmc.exe` opens to get here.
pub const FILE: &str = "taskschd.msc";

mod id {
    pub const NEW: u16 = 1000;
    pub const IMPORT: u16 = 1001;
    pub const EXPORT_LIST: u16 = 1002;
    pub const EXIT: u16 = 1003;
    pub const RUN: u16 = 1010;
    pub const END: u16 = 1011;
    pub const ENABLE: u16 = 1012;
    pub const DISABLE: u16 = 1013;
    pub const EXPORT: u16 = 1014;
    pub const DELETE: u16 = 1015;
    pub const PROPERTIES: u16 = 1016;
    pub const NEW_FOLDER: u16 = 1017;
    pub const DELETE_FOLDER: u16 = 1018;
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
    const MENU: &'static [Entry] = &[
        Menu(
            said::<E>("&Archivo", "&File"),
            &[
                Command(said::<E>("&Crear tarea…", "&Create Task…"), id::NEW),
                Command(said::<E>("&Importar tarea…", "&Import Task…"), id::IMPORT),
                Command(
                    said::<E>("&Exportar lista…", "Export &List…"),
                    id::EXPORT_LIST,
                ),
                Line,
                Command(said::<E>("&Nueva carpeta…", "&New Folder…"), id::NEW_FOLDER),
                Command(
                    said::<E>("Eliminar la car&peta", "Delete Fol&der"),
                    id::DELETE_FOLDER,
                ),
                Line,
                Command(said::<E>("&Salir\tAlt+F4", "E&xit\tAlt+F4"), id::EXIT),
            ],
        ),
        Menu(said::<E>("A&cción", "&Action"), Self::TASK_MENU),
        Menu(
            said::<E>("&Ver", "&View"),
            &[Command(
                said::<E>("&Actualizar\tF5", "&Refresh\tF5"),
                id::REFRESH,
            )],
        ),
        Menu(
            said::<E>("A&yuda", "&Help"),
            &[Command(said::<E>("&Acerca de", "&About"), id::ABOUT)],
        ),
    ];

    const TASK_MENU: &'static [Entry] = &[
        Command(said::<E>("&Ejecutar", "&Run"), id::RUN),
        Command(said::<E>("&Finalizar", "&End"), id::END),
        Command(said::<E>("&Habilitar", "E&nable"), id::ENABLE),
        Command(said::<E>("&Deshabilitar", "&Disable"), id::DISABLE),
        Command(said::<E>("E&xportar…", "E&xport…"), id::EXPORT),
        Line,
        Command(said::<E>("E&liminar\tSupr", "De&lete\tDel"), id::DELETE),
        Line,
        Command(
            said::<E>("&Propiedades\tEntrar", "&Properties\tEnter"),
            id::PROPERTIES,
        ),
    ];

    const LIST_MENU: &'static [Entry] = &[
        Command(said::<E>("&Crear tarea…", "&Create Task…"), id::NEW),
        Command(said::<E>("&Importar tarea…", "&Import Task…"), id::IMPORT),
        Command(said::<E>("&Actualizar", "Re&fresh"), id::REFRESH),
    ];

    const FOLDER_MENU: &'static [Entry] = &[
        Command(said::<E>("&Crear tarea…", "&Create Task…"), id::NEW),
        Command(said::<E>("&Importar tarea…", "&Import Task…"), id::IMPORT),
        Line,
        Command(said::<E>("&Nueva carpeta…", "&New Folder…"), id::NEW_FOLDER),
        Command(
            said::<E>("&Eliminar la carpeta", "&Delete Folder"),
            id::DELETE_FOLDER,
        ),
    ];
}

const TITLE_HEIGHT: i32 = 24;
const TREE_WIDTH: i32 = 190;
const PANE_WIDTH: i32 = 190;
const DETAIL_HEIGHT: i32 = 230;
const GAP: i32 = 4;

struct App {
    window: Window,
    tree: Folders,
    table: Table,
    pane: Pane,
    font: usize,
    large_font: usize,
    tasks: RefCell<Rc<Vec<Info>>>,
    /// Why they could not be read.
    problem: RefCell<String>,
    /// The folder is being changed, and the tree notifies of it.
    is_busy: Cell<bool>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

/// `chosen`: the path of the task that is selected at the beginning.
pub fn run(chosen: Option<String>) {
    const REFRESH_EVERY: u32 = 1500;
    start_controls();
    let images = icons::load();
    let name = wide(CLASS);
    let class = Class {
        style: 0,
        procedure,
        extra: [0; 2],
        instance: 0,
        icon: icon(images, icons::TASK),
        // SAFETY: it is the number of one of the Windows ones.
        cursor: unsafe { LoadCursorW(0, cursor::ARROW) },
        background: 0,
        menu: std::ptr::null(),
        name: name.as_ptr(),
    };
    // SAFETY: the class and its name are valid during the call.
    unsafe { RegisterClassW(&class) };
    let (width, height) = work_area();
    let size = ((width * 19 / 20).min(1240), (height * 17 / 20).min(720));
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let menu = either!(Menus::<false>::MENU, Menus::<true>::MENU);
    let window = Window::create(CLASS, title(), style, size, Window(0), menu_bar(menu));
    let app: &'static App = Box::leak(Box::new(App::new(window, images)));
    APP.with(|cell| cell.set(app).ok());
    app.table.show(View::Tasks, false);
    set_visible(app.table.window, true);
    app.arrange();
    let folder = chosen.as_ref().and_then(|path| path.rsplit_once('\\'));
    app.refresh(true);
    if let Some((folder, _)) = folder {
        app.tree
            .choose(if folder.is_empty() { "\\" } else { folder });
        app.refresh(true);
    }
    if let Some(chosen) = chosen {
        app.table.choose(&[Thing(chosen)]);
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
            large_font: font("Segoe UI", 16),
            tasks: RefCell::default(),
            problem: RefCell::default(),
            is_busy: Cell::new(false),
        }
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

    /// Below the list, for the chosen task.
    fn detail(&self) -> Rect {
        let middle = self.middle();
        let highest = middle.top + TITLE_HEIGHT;
        Rect {
            top: (middle.bottom - DETAIL_HEIGHT).max(highest),
            ..middle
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
            bottom: self.detail().top - GAP,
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
            wm::TIMER => self.refresh(false),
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
                self.refresh(true);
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

    fn chosen(&self) -> Option<Info> {
        let chosen = self.table.chosen();
        let [Thing(path)] = &chosen[..] else {
            return None;
        };
        let tasks = self.tasks.borrow();
        tasks.iter().find(|one| one.status.path == *path).cloned()
    }

    fn refresh(&self, again: bool) {
        // Changing the folders notifies of the selected one.
        if self.is_busy.replace(true) {
            return;
        }
        let old = self.tasks.borrow().clone();
        let read = || {
            if again {
                self.tree.set(&schedule::folders()?);
            }
            schedule::list(&self.tree.chosen(), &old, again)
        };
        let (new, problem) = match read() {
            Ok(new) => (new, String::new()),
            Err(code) => (Vec::new(), schedule::words(code)),
        };
        if self.problem.replace(problem.clone()) != problem {
            self.window.repaint();
        }
        if new != *old {
            let rows = new.iter().map(schedule::row).collect();
            *self.tasks.borrow_mut() = Rc::new(new);
            self.table.set(rows);
            self.show_actions();
        }
        self.is_busy.set(false);
    }

    /// The panel on the right, and what is drawn.
    fn show_actions(&self) {
        use PaneLine::{Action as Do, Heading};
        let mut lines = vec![
            Heading(title().into()),
            Do(either!("Crear tarea…", "Create Task…"), id::NEW),
            Do(either!("Importar tarea…", "Import Task…"), id::IMPORT),
            Do(either!("Nueva carpeta…", "New Folder…"), id::NEW_FOLDER),
            Do(either!("Actualizar", "Refresh"), id::REFRESH),
        ];
        if self.tree.chosen() != "\\" {
            let text = either!("Eliminar la carpeta", "Delete Folder");
            lines.insert(4, Do(text, id::DELETE_FOLDER));
        }
        if !is_elevated() {
            lines.push(Do(
                either!("Abrir como administrador", "Open as administrator"),
                id::ELEVATE,
            ));
        }
        if let Some(chosen) = self.chosen() {
            lines.push(Heading(chosen.name().into()));
            if chosen.status.is_enabled {
                lines.push(Do(either!("Ejecutar", "Run"), id::RUN));
            }
            if chosen.status.state == state::RUNNING {
                lines.push(Do(either!("Finalizar", "End"), id::END));
            }
            lines.push(match chosen.status.is_enabled {
                true => Do(either!("Deshabilitar", "Disable"), id::DISABLE),
                false => Do(either!("Habilitar", "Enable"), id::ENABLE),
            });
            lines.push(Do(either!("Exportar…", "Export…"), id::EXPORT));
            lines.push(Do(either!("Eliminar", "Delete"), id::DELETE));
            lines.push(Do(either!("Propiedades", "Properties"), id::PROPERTIES));
        }
        self.pane.set(lines);
        self.window.repaint();
    }

    fn draw(&self, canvas: &Canvas) {
        fill(canvas.0, self.window.client(), FACE);
        let middle = self.middle();
        let folder = self.tree.chosen();
        let title = match self.problem.borrow().as_str() {
            "" => format!("{folder} ({})", self.tasks.borrow().len()),
            problem => format!("{folder}: {problem}"),
        };
        let place = Rect {
            left: middle.left + 6,
            bottom: middle.top + TITLE_HEIGHT,
            ..middle
        };
        canvas.text(&title, place, self.font, paint::BLACK, paint::ONE_LINE);
        let area = self.detail();
        fill(canvas.0, area, WHITE);
        let mut inside = Rect {
            left: area.left + 10,
            top: area.top + 8,
            right: area.right - 10,
            bottom: area.bottom,
        };
        let lines = paint::SEVERAL_LINES;
        let Some(chosen) = self.chosen() else {
            let text = either!(
                "Selecciona una tarea para ver qué hace y cuándo.",
                "Select a task to view what it does and when."
            );
            canvas.text(text, inside, self.font, paint::BLACK, lines);
            return;
        };
        inside.top += canvas.text(chosen.name(), inside, self.large_font, paint::BLACK, lines) + 6;
        let text = schedule::detail(&chosen);
        canvas.text(&text, inside, self.font, paint::BLACK, lines);
    }

    // --- Keyboard and menus ---

    /// Is it a keyboard message that the window handles?
    fn shortcut(&self, message: &Message) -> bool {
        const TAB: usize = 9;
        const DELETE: usize = 0x2E;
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
        if from == self.table.window && self.chosen().is_some() {
            let menu = either!(Menus::<false>::TASK_MENU, Menus::<true>::TASK_MENU);
            pop_up(self.window, menu, at, None);
        } else if from == self.tree.window {
            let menu = either!(Menus::<false>::FOLDER_MENU, Menus::<true>::FOLDER_MENU);
            pop_up(self.window, menu, at, None);
        } else if from == self.table.window {
            let menu = either!(Menus::<false>::LIST_MENU, Menus::<true>::LIST_MENU);
            pop_up(self.window, menu, at, None);
        }
    }

    fn command(&self, command: u16) {
        match command {
            id::NEW => self.create(),
            id::IMPORT => self.import(),
            id::EXPORT_LIST => {
                let title = either!("Exportar lista", "Export List");
                save_text(self.window, title, &self.table.export());
            }
            id::EXIT => self.window.close(),
            id::REFRESH => self.refresh(true),
            id::NEW_FOLDER => self.create_folder(),
            id::DELETE_FOLDER => self.delete_folder(),
            id::ELEVATE => self.elevate(),
            id::ABOUT => self.window.inform(either!(
                "Programador de tareas, de windrost\r\n\r\nMuestra las tareas programadas de este \
                 equipo y lo que han hecho, y las crea, las cambia, las ejecuta y las elimina. \
                 También se puede hacer con «schtasks».",
                "Task Scheduler, from windrost\r\n\r\nIt shows the scheduled tasks of this computer \
                 and what they have done, and creates, changes, runs and deletes them. It can also \
                 be done with “schtasks”."
            )),
            _ => self.act(command),
        }
    }

    // --- Changes ---

    fn elevate(&self) {
        let chosen = self.chosen().map(|one| one.status.path);
        if open_elevated(self.window, Some(FILE), chosen.as_deref()) {
            self.window.close();
        }
    }

    /// Says what has failed, and offers what may fix it.
    fn failed(&self, code: u32) {
        const DENIED: u32 = 5;
        if code & 0xFFFF != DENIED || is_elevated() {
            return self.window.error(&schedule::words(code));
        }
        let question = either!(
            "Eso solo lo puede hacer un administrador.\r\n\r\n¿Quieres volver a abrir esta ventana \
             como administrador?",
            "Only an administrator can do that.\r\n\r\nDo you want to open this window again as an \
             administrator?"
        );
        if self.window.ask(question) {
            self.elevate();
        }
    }

    fn act(&self, command: u16) {
        let Some(chosen) = self.chosen() else {
            return;
        };
        let path = &chosen.status.path;
        let result = match command {
            id::RUN => tasks::run(path, &[]).map(drop),
            id::END => tasks::end(path, 0),
            id::ENABLE => tasks::enable(path, true),
            id::DISABLE => tasks::enable(path, false),
            id::EXPORT => return self.export(&chosen),
            id::PROPERTIES => match task_properties::open_for(self.window, path, self.font) {
                Ok(true) => Ok(()),
                Ok(false) => return,
                Err(code) => Err(code),
            },
            id::DELETE => {
                let name = chosen.name();
                let question = either!(
                    format!("¿Quieres eliminar la tarea «{name}»?"),
                    format!("Do you want to delete the task “{name}”?")
                );
                if !self.window.ask(&question) {
                    return;
                }
                tasks::delete(path)
            }
            _ => return,
        };
        self.refresh(true);
        if let Err(code) = result {
            self.failed(code);
        }
    }

    fn create_folder(&self) {
        let Some(name) = action_dialog::ask_folder(self.window) else {
            return;
        };
        let path = self.path_of(&name);
        let result = tasks::create_folder(&path, "");
        self.refresh(true);
        match result {
            Ok(()) => self.tree.choose(&path),
            Err(code) => self.failed(code),
        }
    }

    fn delete_folder(&self) {
        let path = self.tree.chosen();
        let Some((parent, name)) = path.rsplit_once('\\').filter(|(_, name)| !name.is_empty())
        else {
            return;
        };
        let question = either!(
            format!("¿Quieres eliminar la carpeta «{name}»?"),
            format!("Do you want to delete the folder “{name}”?")
        );
        if !self.window.ask(&question) {
            return;
        }
        match tasks::delete_folder(&path) {
            Ok(()) => {
                self.tree
                    .choose(if parent.is_empty() { "\\" } else { parent });
                self.refresh(true);
            }
            Err(code) => self.failed(code),
        }
    }

    fn path_of(&self, name: &str) -> String {
        tasks::full_path(&format!("{}\\{name}", self.tree.chosen()))
    }

    fn create(&self) {
        let Some((name, task)) = new_task::ask(self.window) else {
            return;
        };
        self.register(&name, &task);
    }

    /// Asks before replacing one.
    fn register(&self, name: &str, task: &Task) {
        const EXISTS: u32 = 183;
        let (path, xml) = (self.path_of(name), task.write());
        let mut result = tasks::register(&path, &xml, CREATE);
        if result.is_err_and(|code| code & 0xFFFF == EXISTS) {
            let question = either!(
                format!("Ya hay una tarea «{name}». ¿Quieres sustituirla?"),
                format!("There is already a task “{name}”. Do you want to replace it?")
            );
            if !self.window.ask(&question) {
                return;
            }
            result = tasks::register(&path, &xml, CREATE | tasks::UPDATE);
        }
        self.refresh(true);
        match result {
            Ok(()) => self.table.choose(&[Thing(path)]),
            Err(code) => self.failed(code),
        }
    }

    fn files() -> (&'static str, &'static str) {
        let filter = either!(
            "Tareas (*.xml)\0*.xml\0Todos los archivos\0*.*\0",
            "Tasks (*.xml)\0*.xml\0All files\0*.*\0"
        );
        (filter, "xml")
    }

    fn import(&self) {
        let title = either!("Importar tarea", "Import Task");
        let Some(file) = self.window.ask_file(title, Self::files(), false) else {
            return;
        };
        let data = match std::fs::read(&file) {
            Ok(data) => data,
            Err(problem) => return self.window.error(&format!("{file}:\r\n{problem}")),
        };
        let name = Path::new(&file).file_stem().unwrap_or_default();
        match Task::parse(&regfile::decode(&data)) {
            Ok(task) => self.register(&name.to_string_lossy(), &task),
            Err(code) => self.window.error(&schedule::words(code)),
        }
    }

    fn export(&self, chosen: &Info) {
        let title = either!("Exportar tarea", "Export Task");
        let xml = match tasks::get(&chosen.status.path) {
            Ok((_, xml)) => xml,
            Err(code) => return self.failed(code),
        };
        if let Some(file) = self.window.ask_file(title, Self::files(), true)
            // It says in it that it is in UTF-16.
            && let Err(problem) = std::fs::write(&file, regfile::encode(&xml))
        {
            self.window.error(&format!("{file}:\r\n{problem}"));
        }
    }
}
