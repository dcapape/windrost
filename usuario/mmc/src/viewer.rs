//! The window of the event log: the logs, the events of one of them, what the chosen one says and
//! what can be done with them.

use crate::event_filter::Filter;
use crate::log_dialogs::{self, Change, data_of};
use crate::native::*;
use crate::paint::{self, Canvas, set_visible};
use crate::pane::{Line as PaneLine, Pane};
use crate::rows::{Cell as Text, Row, Thing, View};
use crate::table::{self, Table};
use crate::tree::{self, Folders, Node};
use crate::window::open_elevated;
use crate::{CLASS, icons, title};
use ordenes::either;
use ordenes::elevation::is_elevated;
use ordenes::events::query::Query;
use ordenes::events::{self, APPLICATION, Event, SECURITY, SYSTEM, Walk, level, messages};
use ordenes::manager::Answer;
use ordenes::registry::wide;
use ordenes::tasks::words::date_text;
use std::cell::{Cell, OnceCell, RefCell};
use std::path::Path;
use std::rc::Rc;

/// The console that `mmc.exe` opens to get here.
pub const FILE: &str = "eventvwr.msc";
/// What is seen of a log, from the last one: a list with all of them would take too long.
const MOST: usize = 2000;

/// In the tree: what is not a log.
const ROOT: &str = "\\";
const OF_WINDOWS: &str = "\\windows";
const OF_PROGRAMS: &str = "\\programs";
const SAVED: &str = "\\saved";
/// In front of the path of a file.
const FILE_MARK: &str = "\\file:";

mod id {
    pub const OPEN: u16 = 1000;
    pub const SAVE: u16 = 1001;
    pub const EXIT: u16 = 1002;
    pub const FILTER: u16 = 1010;
    pub const NO_FILTER: u16 = 1011;
    pub const CLEAR: u16 = 1012;
    pub const LOG_PROPERTIES: u16 = 1013;
    pub const FORGET: u16 = 1014;
    pub const PROPERTIES: u16 = 1016;
    pub const COPY: u16 = 1017;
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
                Command(
                    said::<E>("A&brir registro guardado…", "&Open Saved Log…"),
                    id::OPEN,
                ),
                Command(
                    said::<E>("&Guardar eventos como…", "&Save Events As…"),
                    id::SAVE,
                ),
                Line,
                Command(said::<E>("&Salir\tAlt+F4", "E&xit\tAlt+F4"), id::EXIT),
            ],
        ),
        Menu(said::<E>("A&cción", "&Action"), Self::LOG_MENU),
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

    const LOG_MENU: &'static [Entry] = &[
        Command(
            said::<E>("&Filtrar registro actual…", "&Filter Current Log…"),
            id::FILTER,
        ),
        Command(
            said::<E>("&Quitar el filtro", "Clea&r Filter"),
            id::NO_FILTER,
        ),
        Command(
            said::<E>("&Guardar eventos como…", "&Save Events As…"),
            id::SAVE,
        ),
        Line,
        Command(said::<E>("&Vaciar registro…", "&Clear Log…"), id::CLEAR),
        Command(said::<E>("&Propiedades", "&Properties"), id::LOG_PROPERTIES),
    ];

    const EVENT_MENU: &'static [Entry] = &[
        Command(
            said::<E>("&Propiedades de evento\tEntrar", "Event &Properties\tEnter"),
            id::PROPERTIES,
        ),
        Command(said::<E>("&Copiar\tCtrl+C", "&Copy\tCtrl+C"), id::COPY),
        Line,
        Command(
            said::<E>("&Filtrar registro actual…", "&Filter Current Log…"),
            id::FILTER,
        ),
        Command(said::<E>("&Actualizar", "&Refresh"), id::REFRESH),
    ];
}

const TITLE_HEIGHT: i32 = 24;
const TREE_WIDTH: i32 = 230;
const PANE_WIDTH: i32 = 200;
const DETAIL_HEIGHT: i32 = 230;
const GAP: i32 = 4;

/// What is known of the log that is being seen.
#[derive(Default)]
struct Shown {
    events: Vec<Event>,
    /// All those that there are, even if they are not here.
    count: u64,
    /// The number that the next one will have, to know whether there are more.
    next: u64,
    /// There are more that fit, and they are older.
    has_more: bool,
}

struct App {
    window: Window,
    tree: Folders,
    table: Table,
    pane: Pane,
    /// What the chosen event says.
    text: Window,
    font: usize,
    shown: RefCell<Rc<Shown>>,
    filter: RefCell<Filter>,
    /// The files that have been opened.
    saved: RefCell<Vec<String>>,
    problem: RefCell<String>,
    has_new: Cell<bool>,
    is_busy: Cell<bool>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

/// What the logs of Windows are called.
pub fn name_of(channel: &str) -> String {
    match channel {
        APPLICATION => either!("Aplicación", "Application").into(),
        SECURITY => either!("Seguridad", "Security").into(),
        SYSTEM => either!("Sistema", "System").into(),
        other => other.into(),
    }
}

pub fn category_of(event: &Event) -> String {
    match (messages::task_text(event), event.task) {
        ("", 0) => either!("Ninguno", "None").into(),
        ("", task) => format!("({task})"),
        (text, _) => text.into(),
    }
}

/// What Windows says of each error, or of those that only happen here.
fn words(code: u32) -> String {
    const DENIED: u32 = 5;
    const CORRUPT: u32 = 1500;
    match code {
        DENIED => either!(
            "Solo lo puede ver un administrador.",
            "Only an administrator can see it."
        )
        .into(),
        CORRUPT => either!(
            "No es un registro guardado con esta ventana ni con «wevtutil epl». Los .evtx de \
             Windows no se pueden abrir.",
            "It is not a log saved with this window or with “wevtutil epl”. The .evtx files of \
             Windows cannot be opened."
        )
        .into(),
        events::CHANNEL_NOT_FOUND => {
            either!("Ese registro ya no existe.", "That log no longer exists.").into()
        }
        code => std::io::Error::from_raw_os_error(code as i32).to_string(),
    }
}

/// `chosen`: the log that is selected at the beginning, or a file.
pub fn run(chosen: Option<String>) {
    const LOOK_EVERY: u32 = 2000;
    start_controls();
    let images = icons::load();
    let name = wide(CLASS);
    let class = Class {
        style: 0,
        procedure,
        extra: [0; 2],
        instance: 0,
        icon: icon(images, icons::LOG),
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
    app.table.show(View::Events, false);
    set_visible(app.table.window, true);
    app.arrange();
    app.refresh();
    match chosen {
        Some(path) if Path::new(&path).is_file() => app.open(path),
        Some(channel) => app.tree.choose(&channel),
        None => app.tree.choose(SYSTEM),
    }
    app.table.choose_first();
    app.show_actions();
    window.show();
    app.table.window.focus();
    // SAFETY: the window is from here.
    unsafe { SetTimer(window.0, 1, LOOK_EVERY, 0) };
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

fn row(event: &Event) -> Row {
    let cells = [
        messages::level_text(event).into(),
        date_text(events::local_seconds(event.time)),
        event.provider.clone(),
        event.id.to_string(),
        category_of(event),
    ];
    Row {
        cells: cells.map(Text).into(),
        image: match event.level {
            level::CRITICAL | level::ERROR => icons::ERROR,
            level::WARNING => icons::WARNING,
            _ if event.keywords & events::AUDIT_FAILURE != 0 => icons::LOCK,
            _ if event.keywords & events::AUDIT_SUCCESS != 0 => icons::KEY,
            _ => icons::INFORMATION,
        },
        thing: Thing(event.record.to_string()),
        time: event.time,
    }
}

impl App {
    fn new(window: Window, images: usize) -> Self {
        const TEXT: u32 = ws::CHILD | ws::VISIBLE | ws::VSCROLL | 0x4 | 0x40 | 0x800;
        let normal = font("Segoe UI", 12);
        let tree = Folders::create(window, images);
        let table = Table::create(window, images);
        let text = Window::create("EDIT", "", TEXT, (0, 0), window, 0);
        for control in [tree.window, table.window, text] {
            control.send(wm::SET_FONT, normal, 1);
        }
        Self {
            window,
            tree,
            table,
            pane: Pane::create(window, normal),
            text,
            font: normal,
            shown: RefCell::default(),
            filter: RefCell::default(),
            saved: RefCell::default(),
            problem: RefCell::default(),
            has_new: Cell::new(false),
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

    /// Below the list, for the chosen event: its title and its text.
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
        let (middle, detail) = (self.middle(), self.detail());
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
            bottom: detail.top - GAP,
            ..middle
        });
        self.text.place(Rect {
            top: detail.top + TITLE_HEIGHT,
            ..detail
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
            wm::TIMER => self.look(),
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
                // What it hides in one of them may be what is looked for in another.
                self.filter.take();
                self.read();
            }
        } else if from == self.table.window {
            // SAFETY: it is the one of these two notifications.
            let changed = || unsafe { &*(l as *const table::Changed) };
            match code {
                table::CHANGED if changed().is_selection() => self.show_event(),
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

    /// The log that is selected, if it is one.
    fn channel(&self) -> Option<String> {
        let chosen = self.tree.chosen();
        (!chosen.starts_with('\\')).then_some(chosen)
    }

    /// Or the file.
    fn file(&self) -> Option<String> {
        let chosen = self.tree.chosen();
        chosen.strip_prefix(FILE_MARK).map(str::to_owned)
    }

    fn chosen(&self) -> Option<Event> {
        let Thing(record) = self.table.chosen().pop()?;
        let shown = self.shown.borrow();
        let mut all = shown.events.iter();
        all.find(|event| event.record.to_string() == record)
            .cloned()
    }

    fn put_tree(&self) -> Answer {
        let node = |parent, path: &str, name: String, image| Node {
            parent,
            path: path.into(),
            name,
            image,
        };
        let is_of_windows = |name: &str| [APPLICATION, SECURITY, SYSTEM].contains(&name);
        let channels = events::channels();
        let mut nodes = vec![
            node(
                None,
                ROOT,
                either!("Visor de eventos (local)", "Event Viewer (Local)").into(),
                icons::CONSOLE,
            ),
            node(
                Some(ROOT),
                OF_WINDOWS,
                either!("Registros de Windows", "Windows Logs").into(),
                icons::FOLDER,
            ),
        ];
        for name in [APPLICATION, SECURITY, SYSTEM] {
            nodes.push(node(Some(OF_WINDOWS), name, name_of(name), icons::LOG));
        }
        nodes.push(node(
            Some(ROOT),
            OF_PROGRAMS,
            either!(
                "Registros de aplicaciones y servicios",
                "Applications and Services Logs"
            )
            .into(),
            icons::FOLDER,
        ));
        for name in channels.iter().flatten() {
            if !is_of_windows(name) {
                nodes.push(node(Some(OF_PROGRAMS), name, name_of(name), icons::LOG));
            }
        }
        let saved = self.saved.borrow();
        if !saved.is_empty() {
            let name = either!("Registros guardados", "Saved Logs").into();
            nodes.push(node(Some(ROOT), SAVED, name, icons::FOLDER));
        }
        for path in saved.iter() {
            let name = Path::new(path).file_name().unwrap_or_default();
            let name = name.to_string_lossy().into_owned();
            let path = format!("{FILE_MARK}{path}");
            nodes.push(node(Some(SAVED), &path, name, icons::LOG));
        }
        drop(saved);
        self.is_busy.set(true);
        self.tree.fill(&nodes);
        self.is_busy.set(false);
        channels.map(drop)
    }

    /// Reads the logs that there are, and the one that is selected.
    fn refresh(&self) {
        let result = self.put_tree();
        self.read();
        if let Err(code) = result {
            self.problem.replace(words(code));
            self.window.repaint();
        }
    }

    /// Those that fit of the one that is selected, the newest ones first.
    fn walk(&self) -> Answer<Option<Walk>> {
        let all = |channel: &str| Query::parse(channel, "*").ok_or(events::INVALID_QUERY);
        if let Some(path) = self.file() {
            let mut events = events::load(&path)?;
            // They are recognized by their number, and here they can be of several logs.
            for (at, event) in events.iter_mut().enumerate() {
                event.record = at as u64 + 1;
            }
            return Ok(Some(Walk::of(events, all("")?, true)));
        }
        match self.channel() {
            Some(channel) => Ok(Some(Walk::new(all(&channel)?, true)?)),
            None => Ok(None),
        }
    }

    fn read_shown(&self) -> Answer<Shown> {
        let mut shown = Shown::default();
        if let Some(channel) = self.channel() {
            let info = events::info(&channel)?;
            shown.count = info.count;
            shown.next = info.oldest + info.count;
        }
        let Some(mut walk) = self.walk()? else {
            return Ok(shown);
        };
        let filter = self.filter.borrow().clone();
        let mut read = 0;
        while let Some(event) = walk.take()? {
            read += 1;
            if !filter.fits(&event) {
                continue;
            }
            if shown.events.len() == MOST {
                shown.has_more = true;
                break;
            }
            shown.events.push(event);
        }
        shown.count = shown.count.max(read);
        Ok(shown)
    }

    fn read(&self) {
        let (shown, problem) = match self.read_shown() {
            Ok(shown) => (shown, String::new()),
            Err(code) => (Shown::default(), words(code)),
        };
        let rows = shown.events.iter().map(row).collect();
        self.problem.replace(problem);
        self.shown.replace(Rc::new(shown));
        self.has_new.set(false);
        self.table.set(rows);
        self.table.choose_first();
        self.show_event();
        self.show_actions();
    }

    /// Whether there are new ones. The list does not move on its own: someone may be reading it.
    fn look(&self) {
        let Some(channel) = self.channel() else {
            return;
        };
        if self.has_new.get() || !self.problem.borrow().is_empty() {
            return;
        }
        if let Ok(info) = events::info(&channel)
            && info.oldest + info.count != self.shown.borrow().next
        {
            self.has_new.set(true);
            self.window.repaint();
        }
    }

    fn show_event(&self) {
        let text = match self.chosen() {
            Some(event) => {
                let (text, data) = (messages::text_or_data(&event), data_of(&event));
                format!("{text}\r\n\r\n{data}")
            }
            None => String::new(),
        };
        self.text.set_text(&text);
        self.window.repaint();
    }

    /// The panel on the right.
    fn show_actions(&self) {
        use PaneLine::{Action as Do, Heading};
        let mut lines = vec![Heading(self.log_name())];
        let is_log = self.channel().is_some();
        lines.push(Do(
            either!("Abrir registro guardado…", "Open Saved Log…"),
            id::OPEN,
        ));
        if is_log || self.file().is_some() {
            lines.push(Do(
                either!("Filtrar registro actual…", "Filter Current Log…"),
                id::FILTER,
            ));
            if !self.filter.borrow().is_empty() {
                lines.push(Do(
                    either!("Quitar el filtro", "Clear Filter"),
                    id::NO_FILTER,
                ));
            }
            lines.push(Do(
                either!("Guardar eventos como…", "Save Events As…"),
                id::SAVE,
            ));
        }
        if is_log {
            lines.push(Do(either!("Vaciar registro…", "Clear Log…"), id::CLEAR));
            lines.push(Do(either!("Propiedades", "Properties"), id::LOG_PROPERTIES));
        } else if self.file().is_some() {
            lines.push(Do(either!("Quitar de la lista", "Remove"), id::FORGET));
        }
        lines.push(Do(either!("Actualizar", "Refresh"), id::REFRESH));
        if !is_elevated() {
            lines.push(Do(
                either!("Abrir como administrador", "Open as administrator"),
                id::ELEVATE,
            ));
        }
        if let Some(event) = self.chosen() {
            let id = event.id;
            lines.push(Heading(either!(
                format!("Evento {id}, {}", event.provider),
                format!("Event {id}, {}", event.provider)
            )));
            lines.push(Do(
                either!("Propiedades de evento", "Event Properties"),
                id::PROPERTIES,
            ));
            lines.push(Do(either!("Copiar", "Copy"), id::COPY));
        }
        self.pane.set(lines);
        self.window.repaint();
    }

    fn log_name(&self) -> String {
        if let Some(path) = self.file() {
            return path;
        }
        match self.channel() {
            Some(channel) => name_of(&channel),
            None => title().into(),
        }
    }

    /// What goes above the list.
    fn heading(&self) -> String {
        let name = self.log_name();
        let problem = self.problem.borrow();
        if !problem.is_empty() {
            return format!("{name}: {problem}");
        }
        if self.channel().is_none() && self.file().is_none() {
            return either!(
                "Elige un registro para ver sus eventos.",
                "Choose a log to view its events."
            )
            .into();
        }
        let shown = self.shown.borrow();
        let (seen, count) = (shown.events.len(), shown.count);
        let mut text = either!(
            format!("{name}    Número de eventos: {count}"),
            format!("{name}    Number of events: {count}")
        );
        if !self.filter.borrow().is_empty() {
            text += &either!(
                format!("    Filtrados: {seen}"),
                format!("    Filtered: {seen}")
            );
        }
        if shown.has_more {
            text += &either!(
                format!("    Se muestran los {MOST} últimos"),
                format!("    Showing the last {MOST}")
            );
        }
        if self.has_new.get() {
            text += either!(
                "    (!) Hay eventos nuevos: F5",
                "    (!) New events available: F5"
            );
        }
        text
    }

    fn draw(&self, canvas: &Canvas) {
        fill(canvas.0, self.window.client(), FACE);
        let line = |area: Rect| Rect {
            left: area.left + 6,
            bottom: area.top + TITLE_HEIGHT,
            ..area
        };
        let one = paint::ONE_LINE;
        let middle = line(self.middle());
        canvas.text(&self.heading(), middle, self.font, paint::BLACK, one);
        let text = match self.chosen() {
            Some(event) => either!(
                format!("Evento {}, {}", event.id, event.provider),
                format!("Event {}, {}", event.id, event.provider)
            ),
            None => String::new(),
        };
        canvas.text(&text, line(self.detail()), self.font, paint::BLACK, one);
    }

    // --- Keyboard and menus ---

    /// Is it a keyboard message that the window handles?
    fn shortcut(&self, message: &Message) -> bool {
        const TAB: usize = 9;
        const F5: usize = 0x74;
        const CONTROL: i32 = 0x11;
        if message.message != wm::KEY_DOWN {
            return false;
        }
        let focused = Window::focused();
        match message.w {
            TAB if focused == self.tree.window => {
                self.table.window.focus();
                self.table.choose_first();
            }
            TAB if focused == self.table.window => self.text.focus(),
            TAB => self.tree.window.focus(),
            F5 => self.command(id::REFRESH),
            // In the text it is that of what is selected in it.
            0x43 if focused == self.table.window && is_pressed(CONTROL) => self.command(id::COPY),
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
            let menu = either!(Menus::<false>::EVENT_MENU, Menus::<true>::EVENT_MENU);
            pop_up(self.window, menu, at, Some(id::PROPERTIES));
        } else if from == self.tree.window || from == self.table.window {
            let menu = either!(Menus::<false>::LOG_MENU, Menus::<true>::LOG_MENU);
            pop_up(self.window, menu, at, None);
        }
    }

    fn command(&self, command: u16) {
        match command {
            id::OPEN => {
                let title = either!("Abrir registro guardado", "Open Saved Log");
                if let Some(path) = self.window.ask_file(title, Self::files(), false) {
                    self.open(path);
                }
            }
            id::SAVE => _ = self.save(),
            id::EXIT => self.window.close(),
            id::FILTER => {
                let old = self.filter.borrow().clone();
                if let Some(new) = log_dialogs::ask_filter(self.window, &old) {
                    self.filter.replace(new);
                    self.read();
                }
            }
            id::NO_FILTER => {
                self.filter.take();
                self.read();
            }
            id::CLEAR => self.clear(),
            id::LOG_PROPERTIES => self.log_properties(),
            id::FORGET => {
                if let Some(path) = self.file() {
                    self.saved.borrow_mut().retain(|one| *one != path);
                    self.refresh();
                }
            }
            id::PROPERTIES => self.properties(),
            id::COPY => {
                if let Some(event) = self.chosen() {
                    let (text, data) = (messages::text_or_data(&event), data_of(&event));
                    self.window.copy(&format!("{data}\r\n\r\n{text}\r\n"));
                }
            }
            id::REFRESH => self.refresh(),
            id::ELEVATE => self.elevate(),
            id::ABOUT => self.window.inform(either!(
                "Visor de eventos, de windrost\r\n\r\nMuestra lo que windrost, los servicios y los \
                 programas anotan en los registros de eventos, y los filtra, los guarda y los \
                 vacía. También se puede hacer con «wevtutil».",
                "Event Viewer, from windrost\r\n\r\nIt shows what windrost, the services and the \
                 programs write in the event logs, and filters, saves and clears them. It can also \
                 be done with “wevtutil”."
            )),
            _ => {}
        }
    }

    // --- What is done ---

    fn elevate(&self) {
        let chosen = self.channel().or(self.file());
        if open_elevated(self.window, Some(FILE), chosen.as_deref()) {
            self.window.close();
        }
    }

    /// Says what has failed, and offers what may fix it.
    fn failed(&self, code: u32) {
        const DENIED: u32 = 5;
        if code != DENIED || is_elevated() {
            return self.window.error(&words(code));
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

    fn files() -> (&'static str, &'static str) {
        let filter = either!(
            "Eventos (*.xml)\0*.xml\0Todos los archivos\0*.*\0",
            "Events (*.xml)\0*.xml\0All files\0*.*\0"
        );
        (filter, "xml")
    }

    fn open(&self, path: String) {
        if let Err(code) = events::load(&path) {
            return self.window.error(&format!("{path}:\r\n{}", words(code)));
        }
        let node = format!("{FILE_MARK}{path}");
        if !self.saved.borrow().contains(&path) {
            self.saved.borrow_mut().push(path);
        }
        // If it does not say which ones there are, those of before are still there.
        _ = self.put_tree();
        self.tree.choose(&node);
    }

    /// Those that fit, even those that are not in the list. Returns whether they are saved.
    fn save(&self) -> bool {
        let title = either!("Guardar eventos como", "Save Events As");
        if self.channel().is_none() && self.file().is_none() {
            return false;
        }
        let Some(path) = self.window.ask_file(title, Self::files(), true) else {
            return false;
        };
        let write = || {
            let Some(mut walk) = self.walk()? else {
                return Ok(());
            };
            let filter = self.filter.borrow().clone();
            let mut all = Vec::new();
            while let Some(event) = walk.take()? {
                if filter.fits(&event) {
                    all.push(event);
                }
            }
            let everything = Query::parse("", "*").ok_or(events::INVALID_QUERY)?;
            // They come from the newest one, and this turns them round.
            events::export(&mut Walk::of(all, everything, true), &path, true)
        };
        match write() {
            Ok(()) => true,
            Err(code) => {
                self.window.error(&format!("{path}:\r\n{}", words(code)));
                false
            }
        }
    }

    fn clear(&self) {
        let Some(channel) = self.channel() else {
            return;
        };
        let name = name_of(&channel);
        let question = either!(
            format!(
                "Se van a borrar todos los eventos de «{name}», y no se pueden recuperar. Si los \
                 quieres, guárdalos antes.\r\n\r\n¿Vaciar el registro?"
            ),
            format!(
                "All the events of “{name}” are going to be deleted, and they cannot be recovered. \
                 If you want them, save them first.\r\n\r\nClear the log?"
            )
        );
        if !self.window.ask(&question) {
            return;
        }
        match events::clear(&channel) {
            Ok(()) => self.read(),
            Err(code) => self.failed(code),
        }
    }

    fn log_properties(&self) {
        let Some(channel) = self.channel() else {
            return;
        };
        let info = match events::info(&channel) {
            Ok(info) => info,
            Err(code) => return self.failed(code),
        };
        match log_dialogs::ask_log(self.window, &name_of(&channel), &info) {
            Some(Change::Clear) => self.clear(),
            Some(Change::Settings(is_enabled, largest)) => {
                if let Err(code) = events::change(&channel, is_enabled, largest) {
                    self.failed(code);
                }
                self.read();
            }
            None => {}
        }
    }

    /// The next ones are those of the list, in the order in which they are seen.
    fn properties(&self) {
        let shown = self.shown.borrow().clone();
        let Some(Thing(chosen)) = self.table.chosen().pop() else {
            return;
        };
        let find = |row: &Row| {
            let mut all = shown.events.iter();
            all.find(|event| event.record.to_string() == row.thing.0)
                .cloned()
        };
        let all: Vec<Event> = self.table.rows().iter().filter_map(find).collect();
        let at = all.iter().position(|one| one.record.to_string() == chosen);
        let Some(at) = at else { return };
        let last = log_dialogs::show_event(self.window, &all, at);
        self.table.choose(&[Thing(all[last].record.to_string())]);
    }
}
