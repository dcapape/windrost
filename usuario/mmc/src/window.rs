//! The window: the tree, the toolbar, the services and what can be done with the chosen one.

use crate::model::{self, Action, Info, Work};
use crate::native::*;
use crate::paint::{self, Canvas, set_visible};
use crate::pane::{Line as PaneLine, Pane};
use crate::rows::{self, Thing, View};
use crate::table::{self, Table};
use crate::tabs::Tabs;
use crate::{CLASS, ELEVATED, SELECT, icons, properties, title, tree};
use ordenes::either;
use ordenes::elevation::{is_elevated, quoted};
use ordenes::registry::wide;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

mod id {
    pub const EXPORT: u16 = 1000;
    pub const EXIT: u16 = 1001;
    /// Plus its place in `Action::ALL`.
    pub const ACTION: u16 = 1010;
    pub const PROPERTIES: u16 = 1020;
    pub const REFRESH: u16 = 1021;
    pub const ELEVATE: u16 = 1022;
    pub const ABOUT: u16 = 1023;
    pub const EXTENDED: u16 = 1030;
    pub const STANDARD: u16 = 1031;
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
                Command(said::<E>("&Exportar lista…", "&Export List…"), id::EXPORT),
                Line,
                Command(said::<E>("&Salir\tAlt+F4", "E&xit\tAlt+F4"), id::EXIT),
            ],
        ),
        Menu(said::<E>("A&cción", "&Action"), Self::SERVICE_MENU),
        Menu(
            said::<E>("&Ver", "&View"),
            &[
                Command(said::<E>("&Extendido", "&Extended"), id::EXTENDED),
                Command(said::<E>("E&stándar", "&Standard"), id::STANDARD),
                Line,
                Command(said::<E>("&Actualizar\tF5", "&Refresh\tF5"), id::REFRESH),
            ],
        ),
        Menu(
            said::<E>("A&yuda", "&Help"),
            &[Command(said::<E>("&Acerca de", "&About"), id::ABOUT)],
        ),
    ];

    const SERVICE_MENU: &'static [Entry] = &[
        Command(said::<E>("&Iniciar", "&Start"), id::ACTION),
        Command(said::<E>("&Detener", "St&op"), id::ACTION + 1),
        Command(said::<E>("&Pausar", "Pa&use"), id::ACTION + 2),
        Command(said::<E>("Rea&nudar", "Resu&me"), id::ACTION + 3),
        Command(said::<E>("&Reiniciar", "R&estart"), id::ACTION + 4),
        Line,
        Command(said::<E>("&Actualizar\tF5", "Re&fresh\tF5"), id::REFRESH),
        Line,
        Command(
            said::<E>("Pr&opiedades\tEntrar", "P&roperties\tEnter"),
            id::PROPERTIES,
        ),
    ];

    const LIST_MENU: &'static [Entry] = &[
        Command(said::<E>("&Actualizar", "Re&fresh"), id::REFRESH),
        Command(said::<E>("&Exportar lista…", "&Export List…"), id::EXPORT),
    ];
}

const BAR_HEIGHT: i32 = 30;
const TITLE_HEIGHT: i32 = 24;
const TABS_HEIGHT: i32 = 24;
const TREE_WIDTH: i32 = 170;
const PANE_WIDTH: i32 = 180;
const DETAIL_WIDTH: i32 = 200;
const GAP: i32 = 4;
const TABS: u16 = 60;

/// Something drawn that can be pressed.
#[derive(Clone, Copy)]
struct Spot {
    area: Rect,
    command: u16,
}

struct App {
    window: Window,
    tree: Window,
    table: Table,
    tabs: Tabs,
    pane: Pane,
    images: usize,
    font: usize,
    large_font: usize,
    can_change: bool,
    services: RefCell<Rc<Vec<Info>>>,
    /// Why they could not be read.
    problem: RefCell<String>,
    work: RefCell<Option<Work>>,
    spots: RefCell<Vec<Spot>>,
    /// The command under the mouse.
    hot: Cell<Option<u16>>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

/// `chosen`: the service that is selected at the beginning.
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
        icon: icon(images, icons::CONSOLE),
        // SAFETY: it is the number of one of the Windows ones.
        cursor: unsafe { LoadCursorW(0, cursor::ARROW) },
        background: 0,
        menu: std::ptr::null(),
        name: name.as_ptr(),
    };
    // SAFETY: the class and its name are valid during the call.
    unsafe { RegisterClassW(&class) };
    let (width, height) = work_area();
    let size = ((width * 19 / 20).min(1240), (height * 17 / 20).min(700));
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let menu = either!(Menus::<false>::MENU, Menus::<true>::MENU);
    let window = Window::create(CLASS, title(), style, size, Window(0), menu_bar(menu));
    let app: &'static App = Box::leak(Box::new(App::new(window, images)));
    APP.with(|cell| cell.set(app).ok());
    app.table.show(View::Services, false);
    set_visible(app.table.window, true);
    app.arrange();
    app.refresh(true);
    if let Some(chosen) = chosen {
        app.table.choose(&[Thing(chosen)]);
    }
    app.table.choose_first();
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

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        owner: usize,
        verb: *const u16,
        file: *const u16,
        arguments: *const u16,
        folder: *const u16,
        show: i32,
    ) -> isize;
}

impl App {
    fn new(window: Window, images: usize) -> Self {
        let normal = font("Segoe UI", 12);
        let names = [
            either!("Extendido", "Extended"),
            either!("Estándar", "Standard"),
        ];
        let tree = tree::create(window, images);
        let table = Table::create(window, images);
        for control in [tree, table.window] {
            control.send(wm::SET_FONT, normal, 1);
        }
        Self {
            window,
            tree,
            table,
            tabs: Tabs::create(window, TABS, &names, true, normal),
            pane: Pane::create(window, normal),
            images,
            font: normal,
            large_font: font("Segoe UI", 16),
            can_change: is_elevated(),
            services: RefCell::default(),
            problem: RefCell::default(),
            work: RefCell::default(),
            spots: RefCell::default(),
            hot: Cell::new(None),
        }
    }

    fn is_extended(&self) -> bool {
        self.tabs.chosen() == 0
    }

    /// What is between the tree and the actions, below the toolbar.
    fn middle(&self) -> Rect {
        let all = self.window.client();
        let left = TREE_WIDTH + GAP;
        Rect {
            left,
            top: BAR_HEIGHT,
            right: (all.right - PANE_WIDTH - GAP).max(left),
            bottom: all.bottom,
        }
    }

    fn arrange(&self) {
        let all = self.window.client();
        let middle = self.middle();
        self.tree.place(Rect {
            top: BAR_HEIGHT,
            right: TREE_WIDTH,
            ..all
        });
        self.pane.window().place(Rect {
            left: middle.right + GAP,
            top: BAR_HEIGHT,
            ..all
        });
        let bottom = (middle.bottom - TABS_HEIGHT).max(middle.top);
        self.tabs.0.place(Rect {
            top: bottom,
            ..middle
        });
        let detail = if self.is_extended() { DETAIL_WIDTH } else { 0 };
        self.table.window.place(Rect {
            left: (middle.left + detail).min(middle.right),
            top: middle.top + TITLE_HEIGHT,
            right: middle.right,
            bottom,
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
            wm::RELOAD => self.finished(),
            wm::MOUSE_MOVE => {
                self.set_hot(self.spot_at(l));
                paint::watch_leave(self.window);
            }
            paint::WM_MOUSE_LEAVE => self.set_hot(None),
            wm::LEFT_UP => {
                if let Some(command) = self.spot_at(l) {
                    self.command(command);
                }
            }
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
        if from == self.tabs.0 && code == crate::form::TAB_CHANGED {
            self.arrange();
        } else if from == self.table.window {
            // SAFETY: it is the one of these two notifications.
            let changed = || unsafe { &*(l as *const table::Changed) };
            match code {
                table::CHANGED if changed().is_selection() => self.show_actions(),
                table::COLUMN_CLICK => self.table.sort_by(changed().column as usize),
                table::ACTIVATED => self.window.post(wm::COMMAND, id::PROPERTIES.into(), 0),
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
        let [Thing(name)] = &chosen[..] else {
            return None;
        };
        let services = self.services.borrow();
        services.iter().find(|one| one.name == *name).cloned()
    }

    fn refresh(&self, again: bool) {
        let old = self.services.borrow().clone();
        let (new, problem) = match model::list(&old, again) {
            Ok(new) => (new, String::new()),
            Err(code) => (Vec::new(), model::words(code)),
        };
        if self.problem.replace(problem.clone()) != problem {
            self.window.repaint();
        }
        if new != *old {
            let rows = new.iter().map(rows::of).collect();
            *self.services.borrow_mut() = Rc::new(new);
            self.table.set(rows);
            self.show_actions();
        }
    }

    fn can(&self, action: Action) -> bool {
        self.work.borrow().is_none()
            && self
                .chosen()
                .is_some_and(|one| action.fits(&one.status, one.start))
    }

    /// The panel on the right, and what is drawn.
    fn show_actions(&self) {
        use PaneLine::{Action as Do, Heading};
        let mut lines = vec![
            Heading(tree::title().into()),
            Do(either!("Actualizar", "Refresh"), id::REFRESH),
            Do(either!("Exportar lista…", "Export List…"), id::EXPORT),
        ];
        if !self.can_change {
            lines.push(Do(
                either!("Abrir como administrador", "Open as administrator"),
                id::ELEVATE,
            ));
        }
        if let Some(chosen) = self.chosen() {
            lines.push(Heading(chosen.display.clone()));
            for (at, action) in (0..).zip(Action::ALL) {
                if self.can(action) {
                    lines.push(Do(action.text(), id::ACTION + at));
                }
            }
            lines.push(Do(either!("Propiedades", "Properties"), id::PROPERTIES));
        }
        self.pane.set(lines);
        self.window.repaint();
    }

    fn draw(&self, canvas: &Canvas) {
        let all = self.window.client();
        fill(canvas.0, all, FACE);
        let mut spots = Vec::new();
        self.draw_bar(canvas, &mut spots);
        let middle = self.middle();
        let count = self.services.borrow().len();
        let title = match self.problem.borrow().as_str() {
            "" => format!("{} ({count})", tree::title()),
            problem => format!("{}: {problem}", tree::title()),
        };
        let place = Rect {
            left: middle.left + 6,
            bottom: middle.top + TITLE_HEIGHT,
            ..middle
        };
        canvas.text(&title, place, self.font, paint::BLACK, paint::ONE_LINE);
        if self.is_extended() {
            let area = Rect {
                top: middle.top + TITLE_HEIGHT,
                right: (middle.left + DETAIL_WIDTH).min(middle.right),
                bottom: middle.bottom - TABS_HEIGHT,
                ..middle
            };
            self.draw_detail(canvas, area, &mut spots);
        }
        *self.spots.borrow_mut() = spots;
    }

    fn draw_bar(&self, canvas: &Canvas, spots: &mut Vec<Spot>) {
        const SIDE: i32 = 24;
        let action = |action: Action| {
            let at = Action::ALL.iter().position(|one| *one == action);
            (id::ACTION + at.unwrap_or(0) as u16, self.can(action))
        };
        // The same button is for pausing and for going on.
        let start = match self.can(Action::Resume) {
            true => action(Action::Resume),
            false => action(Action::Start),
        };
        let has_one = self.chosen().is_some();
        let groups: [&[(i32, (u16, bool))]; 2] = [
            &[
                (icons::PROPERTIES, (id::PROPERTIES, has_one)),
                (icons::REFRESH, (id::REFRESH, true)),
                (icons::EXPORT, (id::EXPORT, true)),
            ],
            &[
                (icons::START, start),
                (icons::STOP, action(Action::Stop)),
                (icons::PAUSE, action(Action::Pause)),
                (icons::RESTART, action(Action::Restart)),
            ],
        ];
        let mut left = 6;
        for group in groups {
            for &(image, (command, is_on)) in group {
                let area = Rect {
                    left,
                    top: 3,
                    right: left + SIDE,
                    bottom: 3 + SIDE,
                };
                if is_on {
                    if self.hot.get() == Some(command) {
                        fill(canvas.0, area, WHITE);
                    }
                    spots.push(Spot { area, command });
                }
                let image = if is_on { image } else { image + icons::OFF };
                canvas.icon(self.images, image, left + 4, 7);
                left += SIDE + 2;
            }
            left += 10;
        }
    }

    /// The chosen service, beside the list.
    fn draw_detail(&self, canvas: &Canvas, area: Rect, spots: &mut Vec<Spot>) {
        fill(canvas.0, area, WHITE);
        let inside = Rect {
            left: area.left + 10,
            top: area.top + 10,
            right: area.right - 10,
            bottom: area.bottom,
        };
        let lines = paint::SEVERAL_LINES;
        let Some(chosen) = self.chosen() else {
            let text = either!(
                "Selecciona un servicio para ver su descripción.",
                "Select an item to view its description."
            );
            canvas.text(text, inside, self.font, paint::BLACK, lines);
            return;
        };
        let mut top = inside.top;
        let place = Rect { top, ..inside };
        top += canvas.text(&chosen.display, place, self.large_font, paint::BLACK, lines) + 12;
        if let Some(work) = &*self.work.borrow() {
            let text = match work.action {
                Action::Start => either!("Iniciando", "Starting"),
                Action::Stop => either!("Deteniendo", "Stopping"),
                Action::Pause => either!("Pausando", "Pausing"),
                Action::Resume => either!("Reanudando", "Resuming"),
                Action::Restart => either!("Reiniciando", "Restarting"),
            };
            let text = format!("{text} {}…", work.display);
            let place = Rect { top, ..inside };
            top += canvas.text(&text, place, self.font, paint::GRAY, lines) + 12;
        }
        for (at, action) in (0..).zip(Action::ALL) {
            const LINK: i32 = 20;
            if !self.can(action) {
                continue;
            }
            let command = id::ACTION + at;
            let text = either!(
                format!("{} el servicio", action.text()),
                format!("{} the service", action.text())
            );
            let place = Rect {
                top,
                bottom: top + LINK,
                ..inside
            };
            let color = match self.hot.get() == Some(command) {
                true => paint::BLACK,
                false => paint::BLUE,
            };
            canvas.text(&text, place, self.font, color, paint::ONE_LINE);
            spots.push(Spot {
                area: place,
                command,
            });
            top += LINK;
        }
        if !chosen.description.is_empty() {
            let text = format!(
                "{}\r\n{}",
                either!("Descripción:", "Description:"),
                chosen.description
            );
            let place = Rect {
                top: top + 12,
                ..inside
            };
            canvas.text(&text, place, self.font, paint::BLACK, lines);
        }
    }

    fn spot_at(&self, l: isize) -> Option<u16> {
        let (x, y) = (l as i16 as i32, (l >> 16) as i16 as i32);
        let is_in = |area: &Rect| {
            (area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)
        };
        let spots = self.spots.borrow();
        let found = spots.iter().find(|spot| is_in(&spot.area));
        found.map(|spot| spot.command)
    }

    fn set_hot(&self, hot: Option<u16>) {
        if self.hot.replace(hot) != hot {
            self.window.repaint();
        }
    }

    // --- Keyboard and menus ---

    /// Is it a keyboard message that the window handles?
    fn shortcut(&self, message: &Message) -> bool {
        const TAB: usize = 9;
        const F5: usize = 0x74;
        if message.message != wm::KEY_DOWN {
            return false;
        }
        match message.w {
            TAB => match Window::focused() == self.table.window {
                true => self.tree.focus(),
                false => {
                    self.table.window.focus();
                    self.table.choose_first();
                }
            },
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
            let menu = either!(Menus::<false>::SERVICE_MENU, Menus::<true>::SERVICE_MENU);
            pop_up(self.window, menu, at, Some(id::PROPERTIES));
        } else if from == self.table.window || from == self.tree {
            let menu = either!(Menus::<false>::LIST_MENU, Menus::<true>::LIST_MENU);
            pop_up(self.window, menu, at, None);
        }
    }

    fn command(&self, command: u16) {
        let choose_tab = |at| {
            self.tabs.choose(at);
            self.arrange();
        };
        match command {
            id::EXPORT => self.export(),
            id::EXIT => self.window.close(),
            id::PROPERTIES => self.properties(),
            id::REFRESH => self.refresh(true),
            id::ELEVATE => self.elevate(),
            id::EXTENDED => choose_tab(0),
            id::STANDARD => choose_tab(1),
            id::ABOUT => self.window.inform(either!(
                "Servicios, de windrost\r\n\r\nMuestra los servicios de este equipo y los inicia, los \
                 detiene y los configura. También se puede hacer con «sc» y «net».",
                "Services, from windrost\r\n\r\nIt shows the services of this computer, and starts, \
                 stops and configures them. It can also be done with “sc” and “net”."
            )),
            _ => {
                let at = command.checked_sub(id::ACTION).map(usize::from);
                if let Some(action) = at.and_then(|at| Action::ALL.get(at)) {
                    self.act(*action);
                }
            }
        }
    }

    // --- Changes ---

    fn elevate(&self) {
        let chosen = self.chosen().map(|one| one.name);
        if open_elevated(self.window, None, chosen.as_deref()) {
            self.window.close();
        }
    }

    fn act(&self, action: Action) {
        let Some(chosen) = self.chosen().filter(|_| self.can(action)) else {
            return;
        };
        if !self.can_change {
            let question = either!(
                "Para cambiar los servicios hay que ser administrador.\r\n\r\n¿Quieres volver a \
                 abrir esta ventana como administrador?",
                "Changing the services takes an administrator.\r\n\r\nDo you want to open this \
                 window again as an administrator?"
            );
            if self.window.ask(question) {
                self.elevate();
            }
            return;
        }
        if model::confirm(self.window, &chosen.name, &chosen.display, action) {
            let work = Work::begin(
                self.window,
                &chosen.name,
                &chosen.display,
                action,
                Vec::new(),
            );
            *self.work.borrow_mut() = Some(work);
            self.show_actions();
        }
    }

    /// Something that was being done is over, here or in the properties.
    fn finished(&self) {
        let result = self.work.borrow().as_ref().and_then(Work::result);
        let work = result.is_some().then(|| self.work.take()).flatten();
        self.refresh(false);
        self.show_actions();
        if let (Some(Err(problem)), Some(work)) = (result, work) {
            self.window.error(&problem.text(work.action, &work.display));
        }
    }

    fn properties(&self) {
        let Some(chosen) = self.chosen() else {
            return;
        };
        let (name, display) = (&chosen.name, &chosen.display);
        properties::open_for(self.window, name, display, self.font, self.can_change);
        self.refresh(true);
        self.table.window.focus();
    }

    fn export(&self) {
        let title = either!("Exportar lista", "Export List");
        save_text(self.window, title, &self.table.export());
    }
}

/// Asks for a file and leaves a list in it.
pub fn save_text(window: Window, title: &str, text: &str) {
    let files = (
        either!(
            "Texto con tabulaciones (*.txt)\0*.txt\0Todos los archivos\0*.*\0",
            "Text with tabs (*.txt)\0*.txt\0All files\0*.*\0"
        ),
        "txt",
    );
    if let Some(file) = window.ask_file(title, files, true)
        // With its mark, so that the accents are understood everywhere.
        && let Err(problem) = std::fs::write(&file, format!("\u{FEFF}{text}"))
    {
        window.error(&either!(
            format!("No se puede guardar {file}:\r\n{problem}"),
            format!("{file} cannot be saved:\r\n{problem}")
        ));
    }
}

/// Opens the program again as an administrator, with that console and the same thing chosen. The
/// user is asked first. Returns whether it is open.
pub fn open_elevated(window: Window, file: Option<&str>, chosen: Option<&str>) -> bool {
    const NORMAL: i32 = 1;
    const LAST_ERROR: isize = 32;
    let Ok(program) = std::env::current_exe() else {
        return false;
    };
    let mut arguments = ELEVATED.to_owned();
    if let Some(file) = file {
        let path = program.with_file_name(file);
        arguments += &format!(" {}", quoted(&path.to_string_lossy()));
    }
    if let Some(chosen) = chosen {
        arguments += &format!(" {}", quoted(&format!("{SELECT}{chosen}")));
    }
    let (verb, arguments) = (wide("runas"), wide(&arguments));
    let program = wide(&program.to_string_lossy());
    // SAFETY: all the texts end in a null.
    let result = unsafe {
        ShellExecuteW(
            window.0,
            verb.as_ptr(),
            program.as_ptr(),
            arguments.as_ptr(),
            std::ptr::null(),
            NORMAL,
        )
    };
    result > LAST_ERROR
}
