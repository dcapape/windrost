//! The window: the tree with the views, the list or the summary, and what can be done.

use crate::model::{Policy, Profile, Result, Rule, Setting, System, TCP, UDP};
use crate::native::*;
use crate::paint::{self, Canvas, set_visible};
use crate::pane::{Line as PaneLine, Pane};
use crate::rows::{self, Thing, View, file_name};
use crate::table::{self, Table};
use crate::tree::{self, Tree};
use crate::{CLASS, TITLE, dialogs, icons, windows};
use ordenes::either;
use ordenes::registry::wide;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

mod id {
    pub const EXPORT: u16 = 1000;
    pub const EXIT: u16 = 1001;
    pub const NEW_INBOUND: u16 = 1010;
    pub const NEW_OUTBOUND: u16 = 1011;
    /// In the direction being looked at.
    pub const NEW: u16 = 1012;
    pub const PROPERTIES: u16 = 1013;
    pub const TOGGLE: u16 = 1014;
    pub const DUPLICATE: u16 = 1015;
    pub const DELETE: u16 = 1016;
    /// From a connection or from something blocked.
    pub const RULE_FOR_THIS: u16 = 1017;
    pub const REFRESH: u16 = 1020;
    pub const ELEVATE: u16 = 1021;
    pub const RESET: u16 = 1022;
    pub const ABOUT: u16 = 1023;
    /// Plus the place in `VIEWS`.
    pub const VIEW: u16 = 1030;
    // Plus the place of the kind of network.
    pub const SWITCH: u16 = 1040;
    pub const BLOCK_INBOUND: u16 = 1050;
    pub const BLOCK_OUTBOUND: u16 = 1060;
    pub const LAST: u16 = 1069;
}

const VIEWS: [View; 5] = [
    View::Overview,
    View::Inbound,
    View::Outbound,
    View::Connections,
    View::Blocked,
];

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
                Command(said::<E>("&Exportar lista…", "&Export list…"), id::EXPORT),
                Line,
                Command(said::<E>("&Salir\tAlt+F4", "E&xit\tAlt+F4"), id::EXIT),
            ],
        ),
        Menu(
            said::<E>("A&cción", "&Action"),
            &[
                Command(
                    said::<E>("Nueva regla de &entrada…", "New &inbound rule…"),
                    id::NEW_INBOUND,
                ),
                Command(
                    said::<E>("Nueva regla de &salida…", "New &outbound rule…"),
                    id::NEW_OUTBOUND,
                ),
                Line,
                Command(
                    said::<E>("&Propiedades…\tEntrar", "&Properties…\tEnter"),
                    id::PROPERTIES,
                ),
                Command(
                    said::<E>(
                        "&Habilitar o deshabilitar\tCtrl+H",
                        "&Enable or disable\tCtrl+H",
                    ),
                    id::TOGGLE,
                ),
                Command(said::<E>("&Duplicar…", "D&uplicate…"), id::DUPLICATE),
                Command(said::<E>("E&liminar\tSupr", "&Delete\tDel"), id::DELETE),
                Command(
                    said::<E>(
                        "&Crear una regla con lo elegido…",
                        "&Create a rule from the selection…",
                    ),
                    id::RULE_FOR_THIS,
                ),
                Line,
                Command(
                    said::<E>(
                        "&Restaurar las reglas iniciales…",
                        "&Restore the initial rules…",
                    ),
                    id::RESET,
                ),
            ],
        ),
        Menu(
            said::<E>("&Ver", "&View"),
            &[
                Command(said::<E>("&Resumen\tCtrl+1", "&Overview\tCtrl+1"), id::VIEW),
                Command(
                    said::<E>("Reglas de &entrada\tCtrl+2", "&Inbound rules\tCtrl+2"),
                    id::VIEW + 1,
                ),
                Command(
                    said::<E>("Reglas de &salida\tCtrl+3", "Ou&tbound rules\tCtrl+3"),
                    id::VIEW + 2,
                ),
                Command(
                    said::<E>("&Conexiones\tCtrl+4", "&Connections\tCtrl+4"),
                    id::VIEW + 3,
                ),
                Command(
                    said::<E>("&Bloqueos\tCtrl+5", "&Blocked\tCtrl+5"),
                    id::VIEW + 4,
                ),
                Line,
                Command(said::<E>("&Actualizar\tF5", "&Refresh\tF5"), id::REFRESH),
            ],
        ),
        Menu(
            said::<E>("A&yuda", "&Help"),
            &[Command(said::<E>("&Acerca de", "&About"), id::ABOUT)],
        ),
    ];

    const RULE_MENU: &'static [Entry] = &[
        Command(said::<E>("&Propiedades…", "&Properties…"), id::PROPERTIES),
        Command(
            said::<E>("&Habilitar o deshabilitar", "&Enable or disable"),
            id::TOGGLE,
        ),
        Command(said::<E>("&Duplicar…", "D&uplicate…"), id::DUPLICATE),
        Line,
        Command(said::<E>("E&liminar", "&Delete"), id::DELETE),
    ];

    const RULES_MENU: &'static [Entry] = &[
        Command(said::<E>("&Nueva regla…", "&New rule…"), id::NEW),
        Line,
        Command(said::<E>("&Exportar lista…", "&Export list…"), id::EXPORT),
        Command(said::<E>("&Actualizar", "Re&fresh"), id::REFRESH),
    ];

    const WATCHED_MENU: &'static [Entry] = &[
        Command(
            said::<E>("&Crear una regla…", "&Create a rule…"),
            id::RULE_FOR_THIS,
        ),
        Line,
        Command(said::<E>("&Exportar lista…", "&Export list…"), id::EXPORT),
        Command(said::<E>("&Actualizar", "Re&fresh"), id::REFRESH),
    ];

    const VIEW_MENU: &'static [Entry] = &[
        Command(said::<E>("&Exportar lista…", "&Export list…"), id::EXPORT),
        Command(said::<E>("&Actualizar", "Re&fresh"), id::REFRESH),
    ];

    const TOP_MENU: &'static [Entry] = &[
        Command(
            said::<E>(
                "&Restaurar las reglas iniciales…",
                "&Restore the initial rules…",
            ),
            id::RESET,
        ),
        Line,
        Command(said::<E>("A&ctualizar", "Re&fresh"), id::REFRESH),
    ];
}

fn list_files() -> (&'static str, &'static str) {
    (
        either!(
            "Texto con tabulaciones (*.txt)\0*.txt\0Todos los archivos\0*.*\0",
            "Text with tabs (*.txt)\0*.txt\0All files\0*.*\0"
        ),
        "txt",
    )
}

const TITLE_HEIGHT: i32 = 24;
const TREE_WIDTH: i32 = 200;
const PANE_WIDTH: i32 = 200;
const GAP: i32 = 4;
const MARGIN: i32 = 18;

/// On mi-os, when it has been opened with `runas /trustlevel`.
fn limited() -> &'static str {
    either!(
        "Este programa se ha abierto con menos derechos: solo se puede mirar.",
        "This program has been opened with fewer rights: it can only look."
    )
}

struct App {
    window: Window,
    tree: Tree,
    table: Table,
    pane: Pane,
    images: usize,
    font: usize,
    large_font: usize,
    system: Rc<dyn System>,
    /// What is chosen, as it was the last time.
    policy: RefCell<Policy>,
    /// The controls of the summary for each kind of network: the button and the two boxes.
    settings: Vec<[Window; 3]>,
    view: Cell<View>,
    rules: RefCell<Rc<Vec<Rule>>>,
    /// Why something could not be read.
    problem: RefCell<String>,
    /// How many things have been blocked, if it is known without asking.
    blocked: Cell<u64>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

pub fn run() {
    const REFRESH_EVERY: u32 = 2000;
    start_controls();
    let system = crate::model::system().and_then(|system| Ok((system.policy()?, system)));
    let (policy, system) = match system {
        Ok((policy, system)) => (policy, Rc::from(system)),
        Err(problem) => return Window(0).error(&problem),
    };
    let images = icons::load();
    let name = wide(CLASS);
    let class = Class {
        style: 0,
        procedure,
        extra: [0; 2],
        instance: 0,
        icon: icon(images, icons::SHIELD),
        // SAFETY: it is the number of one of the Windows ones.
        cursor: unsafe { LoadCursorW(0, cursor::ARROW) },
        background: 0,
        menu: std::ptr::null(),
        name: name.as_ptr(),
    };
    // SAFETY: the class and its name are valid during the call.
    unsafe { RegisterClassW(&class) };
    let (width, height) = work_area();
    let size = ((width * 19 / 20).min(1320), (height * 19 / 20).min(720));
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let menu = either!(Menus::<false>::MENU, Menus::<true>::MENU);
    let window = Window::create(CLASS, TITLE, style, size, Window(0), menu_bar(menu));
    let app: &'static App = Box::leak(Box::new(App::new(window, images, system, policy)));
    APP.with(|cell| cell.set(app).ok());
    app.arrange();
    app.go_to(View::Overview);
    app.refresh();
    app.show_policy();
    window.show();
    app.tree.window.focus();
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

/// `de dominio`, `privada`. In English it goes first: `Domain`.
fn kind(profile: &Profile) -> String {
    if ordenes::language::is_english() {
        return profile.name.into();
    }
    let name = profile.name.to_lowercase();
    match name.as_str() {
        "dominio" => format!("de {name}"),
        _ => name,
    }
}

fn switch_text(profile: &Profile) -> &'static str {
    match profile.is_on {
        true => either!("Desactivar el firewall", "Turn the firewall off"),
        false => either!("Activar el firewall", "Turn the firewall on"),
    }
}

/// `1 regla`, `2 reglas`.
fn count(number: usize, one: &str, several: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { several })
}

impl App {
    fn new(window: Window, images: usize, system: Rc<dyn System>, policy: Policy) -> Self {
        const PUSH_BUTTON: u32 = 0;
        const CHECK_BOX: u32 = 2;
        let normal = font("Segoe UI", 12);
        let tree = Tree::create(window, images);
        let table = Table::create(window, images);
        let pane = Pane::create(window, normal);
        let button = |kind, text, id: u16| {
            let style = kind | ws::CHILD | ws::TAB_STOP;
            Window::create("Button", text, style, (0, 0), window, id.into())
        };
        let of_profile = |at: u16| {
            [
                button(PUSH_BUTTON, "", id::SWITCH + at),
                button(
                    CHECK_BOX,
                    either!(
                        "Bloquear las conexiones de entrada que no permita ninguna regla",
                        "Block inbound connections that no rule allows"
                    ),
                    id::BLOCK_INBOUND + at,
                ),
                button(
                    CHECK_BOX,
                    either!(
                        "Bloquear las conexiones de salida que no permita ninguna regla",
                        "Block outbound connections that no rule allows"
                    ),
                    id::BLOCK_OUTBOUND + at,
                ),
            ]
        };
        let settings: Vec<_> = (0..policy.profiles.len() as u16).map(of_profile).collect();
        for control in [tree.window, table.window]
            .iter()
            .chain(settings.as_flattened())
        {
            control.send(wm::SET_FONT, normal, 1);
        }
        Self {
            window,
            tree,
            table,
            pane,
            images,
            font: normal,
            large_font: font("Segoe UI", 21),
            system,
            policy: RefCell::new(policy),
            settings,
            view: Cell::new(View::Overview),
            rules: RefCell::default(),
            problem: RefCell::default(),
            blocked: Cell::new(0),
        }
    }

    /// Where the list or the summary goes.
    fn middle(&self) -> Rect {
        let all = self.window.client();
        Rect {
            left: TREE_WIDTH + GAP,
            top: TITLE_HEIGHT,
            right: (all.right - PANE_WIDTH - GAP).max(TREE_WIDTH + GAP),
            bottom: all.bottom,
        }
    }

    /// Where the part of a kind of network starts, and that of its button and its boxes from there.
    fn place_of(&self, at: usize) -> (i32, i32, i32) {
        const FIRST: i32 = 84;
        const EACH: i32 = 112;
        match self.settings.len() {
            1 => (FIRST, 4, 48),
            _ => (FIRST + EACH * at as i32, 72, 22),
        }
    }

    fn arrange(&self) {
        const BOX_HEIGHT: i32 = 24;
        const BUTTON: (i32, i32) = (170, 28);
        let all = self.window.client();
        let middle = self.middle();
        self.tree.window.place(Rect {
            right: TREE_WIDTH,
            ..all
        });
        self.table.window.place(middle);
        self.pane.window().place(Rect {
            left: middle.right + GAP,
            ..all
        });
        let left = middle.left + MARGIN;
        for (at, [switch, boxes @ ..]) in self.settings.iter().enumerate() {
            let (top, button_top, boxes_top) = self.place_of(at);
            let top = middle.top + top;
            switch.place(Rect {
                left,
                top: top + button_top,
                right: left + BUTTON.0,
                bottom: top + button_top + BUTTON.1,
            });
            for (at, control) in (0..).zip(boxes) {
                let top = top + boxes_top + at * BOX_HEIGHT;
                control.place(Rect {
                    left,
                    top,
                    right: (middle.right - MARGIN).max(left),
                    bottom: top + BOX_HEIGHT,
                });
            }
        }
        self.window.repaint();
    }

    fn handle(&'static self, message: u32, w: usize, l: isize) -> Option<isize> {
        match message {
            wm::SIZE => self.arrange(),
            wm::ERASE => return Some(1),
            paint::WM_PAINT => paint::paint(self.window, |canvas| self.draw(canvas)),
            wm::SET_FOCUS => self.tree.window.focus(),
            wm::COMMAND if w >> 16 == 0 => self.command(w as u16),
            wm::TIMER => self.tick(),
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
            self.show_view(self.tree.view());
        } else if from == self.table.window {
            // SAFETY: it is the one of these two notifications.
            let changed = || unsafe { &*(l as *const table::Changed) };
            match code {
                table::CHANGED if changed().is_selection() => self.show_actions(),
                table::COLUMN_CLICK => self.table.sort_by(changed().column as usize),
                table::ACTIVATED => self.command(match self.view.get().has_rules() {
                    true => id::PROPERTIES,
                    false => id::RULE_FOR_THIS,
                }),
                _ => return None,
            }
        } else {
            return None;
        }
        Some(0)
    }

    // --- What is shown ---

    fn go_to(&self, view: View) {
        self.tree.select(view);
        // If it was already the selected one, nobody notifies.
        self.show_view(view);
    }

    fn show_view(&self, view: View) {
        let is_other = self.view.replace(view) != view;
        let is_overview = view == View::Overview;
        if is_other {
            self.table.show(view, self.settings.len() > 1);
        }
        set_visible(self.table.window, !is_overview);
        for control in self.settings.as_flattened() {
            set_visible(*control, is_overview);
        }
        self.show_rows();
        if Window::focused() == self.table.window {
            match is_overview {
                // It can no longer be seen.
                true => self.tree.window.focus(),
                false => self.table.choose_first(),
            }
        }
        self.window.repaint();
    }

    /// Now and then. In Windows reading the rules takes a while, so it is only done when asked for.
    fn tick(&self) {
        if self.system.is_quick() {
            self.refresh();
        } else if !self.view.get().has_rules() {
            self.read_policy();
            self.show_rows();
        }
    }

    /// Reads everything again. It only touches what has changed.
    fn refresh(&self) {
        self.read_policy();
        let new = self.system.rules().unwrap_or_else(|problem| {
            self.set_problem(problem);
            Vec::new()
        });
        if **self.rules.borrow() != new {
            *self.rules.borrow_mut() = Rc::new(new);
            self.window.repaint();
        }
        if self.system.is_quick() {
            let blocked = self.system.blocked().unwrap_or_default();
            let blocked = blocked.iter().map(|one| u64::from(one.count)).sum();
            if self.blocked.replace(blocked) != blocked {
                self.window.repaint();
            }
        }
        self.show_rows();
    }

    fn set_problem(&self, problem: String) {
        if self.problem.replace(problem.clone()) != problem {
            self.window.repaint();
        }
    }

    fn read_policy(&self) {
        match self.system.policy() {
            Ok(new) => {
                self.set_problem(String::new());
                if self.policy.replace(new.clone()) != new {
                    self.show_policy();
                    self.window.repaint();
                }
            }
            Err(problem) => self.set_problem(problem),
        }
    }

    /// Fills the list with what is known.
    fn show_rows(&self) {
        let view = self.view.get();
        let before = self.table.rows().len();
        let rows = match view {
            View::Overview => Ok(Vec::new()),
            View::Connections => Ok(rows::of_connections()),
            View::Blocked => rows::of_everything_blocked(&*self.system),
            _ => {
                let rules = self.rules.borrow().clone();
                Ok(rows::of_rules(view, &rules, &self.policy.borrow()))
            }
        };
        let rows = rows.unwrap_or_else(|problem| {
            self.set_problem(problem);
            Vec::new()
        });
        self.table.set(rows);
        if self.table.rows().len() != before {
            self.window.repaint();
        }
        self.show_actions();
    }

    fn show_policy(&self) {
        let profiles = self.policy.borrow().profiles.clone();
        for ([switch, boxes @ ..], profile) in self.settings.iter().zip(&profiles) {
            switch.set_text(switch_text(profile));
            let blocks = [profile.blocks_inbound, profile.blocks_outbound];
            for (control, blocks) in boxes.iter().zip(blocks) {
                const SET_CHECK: u32 = 0xF1;
                control.send(SET_CHECK, blocks.into(), 0);
                paint::set_enabled(*control, profile.is_on);
            }
        }
    }

    fn draw(&self, canvas: &Canvas) {
        let all = self.window.client();
        fill(canvas.0, all, FACE);
        let middle = self.middle();
        let title = Rect {
            top: 0,
            bottom: TITLE_HEIGHT,
            left: middle.left + 6,
            ..middle
        };
        let view = self.view.get();
        let rows = self.table.rows().len();
        let text = match view {
            View::Overview => view.title().into(),
            _ if self.problem.borrow().is_empty() => format!("{} ({rows})", view.title()),
            _ => {
                let problem = self.problem.borrow().replace("\r\n", " ");
                format!("{}: {problem}", view.title())
            }
        };
        canvas.text(&text, title, self.font, paint::BLACK, paint::ONE_LINE);
        if view == View::Overview {
            self.draw_overview(canvas, middle);
        }
    }

    fn draw_overview(&self, canvas: &Canvas, middle: Rect) {
        let (left, right) = (middle.left + MARGIN, middle.right - MARGIN);
        let area = |left, top, bottom| Rect {
            left,
            top: middle.top + top,
            right,
            bottom: middle.top + bottom,
        };
        let policy = self.policy.borrow();
        let problem = self.problem.borrow();
        let mut used = policy.profiles.iter().filter(|one| one.is_in_use);
        let (title, color, what) = if !problem.is_empty() {
            (
                either!(
                    "No se puede leer el firewall",
                    "The firewall cannot be read"
                ),
                paint::RED,
                problem.as_str(),
            )
        } else if used.clone().any(|one| !one.is_on) {
            (
                either!("El firewall está desactivado", "The firewall is off"),
                paint::RED,
                either!(
                    "Las reglas no se aplican: se puede conectar cualquiera a los programas que \
                     esperan conexiones.",
                    "The rules are not applied: anyone can connect to the programs that wait for \
                     connections."
                ),
            )
        } else {
            let what = match used.all(|one| one.blocks_inbound) {
                true => {
                    either!(
                        "Solo entra lo que permite una regla y las respuestas a lo que piden los \
                         programas.",
                        "Only what a rule allows comes in, and the replies to what the programs \
                         ask for."
                    )
                }
                false => either!(
                    "Entra todo lo que no bloquee una regla.",
                    "Everything that no rule blocks comes in."
                ),
            };
            (
                either!("El firewall está activado", "The firewall is on"),
                paint::GREEN,
                what,
            )
        };
        canvas.icon(self.images, icons::SHIELD, left, middle.top + 20);
        let title_area = area(left + 26, 12, 44);
        canvas.text(title, title_area, self.large_font, color, paint::ONE_LINE);
        let lines = paint::SEVERAL_LINES;
        canvas.text(what, area(left, 48, 84), self.font, paint::BLACK, lines);
        let has_profiles = policy.profiles.len() > 1;
        for (at, profile) in policy.profiles.iter().enumerate().filter(|_| has_profiles) {
            let top = self.place_of(at).0;
            let state = match profile.is_on {
                _ if profile.blocks_everything && profile.is_on => {
                    either!(
                        "activado, y bloquea toda la entrada, también la que permiten las reglas",
                        "on, and it blocks everything inbound, even what the rules allow"
                    )
                }
                true => either!("activado", "on"),
                false => either!("desactivado", "off"),
            };
            let use_ = if profile.is_in_use {
                either!(", en uso", ", in use")
            } else {
                ""
            };
            let color = match (profile.is_on, profile.is_in_use) {
                (false, _) => paint::RED,
                (_, true) => paint::GREEN,
                _ => paint::BLACK,
            };
            let text = either!(
                format!("Red {}{use_}: {state}", kind(profile)),
                format!("{} network{use_}: {state}", kind(profile))
            );
            let place = area(left, top, top + 20);
            canvas.text(&text, place, self.font, color, paint::ONE_LINE);
        }
        let rules = self.rules.borrow();
        let used = |outbound: bool| {
            let mine = |rule: &&Rule| rule.is_enabled && rule.is_outbound == outbound;
            rules.iter().filter(mine).count()
        };
        let mut summary = either!(
            format!(
                "Habilitadas: {} y {}.\r\n",
                count(used(false), "regla de entrada", "reglas de entrada"),
                count(used(true), "de salida", "de salida"),
            ),
            format!(
                "Enabled: {} and {}.\r\n",
                count(used(false), "inbound rule", "inbound rules"),
                count(used(true), "outbound", "outbound"),
            )
        );
        if self.system.is_quick() {
            summary += &either!(
                format!(
                    "Desde que se encendió el equipo se ha bloqueado: {}.\r\n",
                    count(self.blocked.get() as usize, "intento", "intentos"),
                ),
                format!(
                    "Blocked since the computer was turned on: {}.\r\n",
                    count(self.blocked.get() as usize, "attempt", "attempts"),
                )
            );
        }
        for warning in [policy.warning, self.warning()] {
            if !warning.is_empty() {
                summary += &format!("\r\n{warning}\r\n");
            }
        }
        summary += either!(
            "\r\nSi una regla bloquea y otra permite lo mismo, gana la que bloquea. Los programas \
             de este equipo siempre pueden conectarse entre ellos.",
            "\r\nIf one rule blocks something and another allows it, the one that blocks wins. \
             The programs on this computer can always connect to each other."
        );
        let (top, button, boxes) = self.place_of(self.settings.len() - 1);
        let top = top + button.max(boxes + 20) + 44;
        let place = area(left, top, top + 160);
        canvas.text(&summary, place, self.font, paint::GRAY, lines);
    }

    fn warning(&self) -> &'static str {
        match self.system.can_change() {
            true => "",
            false if !self.system.can_elevate() => limited(),
            false => either!(
                "Sin ser administrador solo se puede mirar.",
                "Without being an administrator, you can only look."
            ),
        }
    }

    /// The panel on the right.
    fn show_actions(&self) {
        use PaneLine::{Action, Heading};
        let view = self.view.get();
        let chosen = self.table.chosen();
        let mut lines = vec![Heading(view.title().into())];
        match view {
            View::Overview => {
                lines.extend([
                    Action(
                        either!("Nueva regla de entrada…", "New inbound rule…"),
                        id::NEW_INBOUND,
                    ),
                    Action(
                        either!("Nueva regla de salida…", "New outbound rule…"),
                        id::NEW_OUTBOUND,
                    ),
                ]);
                // With several, each one has its own button.
                if let [only] = &self.policy.borrow().profiles[..] {
                    lines.push(Action(switch_text(only), id::SWITCH));
                }
                lines.push(Action(either!("Restaurar…", "Restore…"), id::RESET));
            }
            View::Inbound | View::Outbound => {
                lines.push(Action(either!("Nueva regla…", "New rule…"), id::NEW))
            }
            _ => {}
        }
        lines.push(Action(either!("Actualizar", "Refresh"), id::REFRESH));
        if view != View::Overview {
            lines.push(Action(
                either!("Exportar lista…", "Export list…"),
                id::EXPORT,
            ));
        }
        if !self.system.can_change() && self.system.can_elevate() {
            lines.push(Action(
                either!("Abrir como administrador", "Open as administrator"),
                id::ELEVATE,
            ));
        }
        let name = match &chosen[..] {
            [] => None,
            [Thing::Rule(rule)] => Some(rule.name.clone()),
            [Thing::Connection(_, path)] => Some(file_name(path).to_owned()),
            [Thing::Blocked(one)] => Some(file_name(&one.program).to_owned()),
            several => Some(either!(
                format!("{} elegidas", several.len()),
                format!("{} selected", several.len())
            )),
        };
        if let Some(name) = name {
            lines.push(Heading(if name.is_empty() {
                either!("Sistema", "System").into()
            } else {
                name
            }));
            let is_single = chosen.len() == 1;
            if view.has_rules() {
                let toggle = match self.would_enable(&chosen) {
                    true => either!("Habilitar", "Enable"),
                    false => either!("Deshabilitar", "Disable"),
                };
                lines.push(Action(toggle, id::TOGGLE));
                if is_single {
                    lines.push(Action(either!("Duplicar…", "Duplicate…"), id::DUPLICATE));
                }
                lines.push(Action(either!("Eliminar", "Delete"), id::DELETE));
                if is_single {
                    lines.push(Action(
                        either!("Propiedades…", "Properties…"),
                        id::PROPERTIES,
                    ));
                }
            } else if is_single {
                let what = match view {
                    View::Blocked => either!("Permitir…", "Allow…"),
                    _ => either!("Crear una regla…", "Create a rule…"),
                };
                lines.push(Action(what, id::RULE_FOR_THIS));
            }
        }
        self.pane.set(lines);
    }

    /// With several, they are only disabled if all of them are enabled.
    fn would_enable(&self, chosen: &[Thing]) -> bool {
        let is_off = |thing: &Thing| matches!(thing, Thing::Rule(rule) if !rule.is_enabled);
        chosen.iter().any(is_off)
    }

    // --- Keyboard and menus ---

    /// Is it a keyboard message that the window handles?
    fn shortcut(&self, message: &Message) -> bool {
        const TAB: usize = 9;
        const ENTER: usize = 13;
        const DELETE: usize = 0x2E;
        const F5: usize = 0x74;
        const SHIFT: i32 = 0x10;
        const CONTROL: i32 = 0x11;
        const FIRST_VIEW: usize = b'1' as usize;
        const LAST_VIEW: usize = b'5' as usize;
        const H: usize = b'H' as usize;
        const N: usize = b'N' as usize;
        if message.message != wm::KEY_DOWN {
            return false;
        }
        let in_table = Window::focused() == self.table.window;
        let command = match (is_pressed(CONTROL), message.w) {
            (true, view @ FIRST_VIEW..=LAST_VIEW) => id::VIEW + (view - FIRST_VIEW) as u16,
            (true, N) => id::NEW,
            (true, H) => id::TOGGLE,
            (true, _) => return false,
            (_, TAB) => {
                self.next_control(is_pressed(SHIFT));
                return true;
            }
            (_, F5) => id::REFRESH,
            (_, DELETE) if in_table => id::DELETE,
            // Of a button, the space is what presses it.
            (_, ENTER) => match self
                .settings
                .iter()
                .position(|one| one[0] == Window::focused())
            {
                Some(at) => id::SWITCH + at as u16,
                None => return false,
            },
            _ => return false,
        };
        self.command(command);
        true
    }

    fn next_control(&self, is_back: bool) {
        let all = match self.view.get() {
            View::Overview => {
                let mut all = vec![self.tree.window];
                for (controls, profile) in self.settings.iter().zip(&self.policy.borrow().profiles)
                {
                    // The boxes are disabled without the firewall.
                    let [switch, boxes @ ..] = *controls;
                    let boxes = boxes.into_iter().filter(|_| profile.is_on);
                    // As they are on the screen.
                    match self.settings.len() {
                        1 => all.extend([switch].into_iter().chain(boxes)),
                        _ => all.extend(boxes.chain([switch])),
                    }
                }
                all
            }
            _ => vec![self.tree.window, self.table.window],
        };
        let focus = Window::focused();
        let at = all.iter().position(|&one| one == focus).unwrap_or(0);
        let step = if is_back { all.len() - 1 } else { 1 };
        let next = all[(at + step) % all.len()];
        next.focus();
        if next == self.table.window {
            self.table.choose_first();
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
        let view = self.view.get();
        if from == self.tree.window {
            if by_keyboard || self.tree.select_under_mouse() {
                let menu = match self.view.get() {
                    View::Overview => either!(Menus::<false>::TOP_MENU, Menus::<true>::TOP_MENU),
                    view if view.has_rules() => {
                        either!(Menus::<false>::RULES_MENU, Menus::<true>::RULES_MENU)
                    }
                    _ => either!(Menus::<false>::VIEW_MENU, Menus::<true>::VIEW_MENU),
                };
                pop_up(self.window, menu, at, None);
            }
        } else if from == self.table.window {
            let is_empty = self.table.chosen().is_empty();
            let (menu, bold) = match (view.has_rules(), is_empty) {
                (true, true) => (
                    either!(Menus::<false>::RULES_MENU, Menus::<true>::RULES_MENU),
                    None,
                ),
                (true, false) => (
                    either!(Menus::<false>::RULE_MENU, Menus::<true>::RULE_MENU),
                    Some(id::PROPERTIES),
                ),
                (false, true) => (
                    either!(Menus::<false>::VIEW_MENU, Menus::<true>::VIEW_MENU),
                    None,
                ),
                (false, false) => (
                    either!(Menus::<false>::WATCHED_MENU, Menus::<true>::WATCHED_MENU),
                    Some(id::RULE_FOR_THIS),
                ),
            };
            pop_up(self.window, menu, at, bold);
        }
    }

    fn command(&self, command: u16) {
        match command {
            id::EXPORT => self.export(),
            id::EXIT => self.window.close(),
            id::NEW => self.new_rule(self.view.get() == View::Outbound),
            id::NEW_INBOUND => self.new_rule(false),
            id::NEW_OUTBOUND => self.new_rule(true),
            id::PROPERTIES => self.edit_rule(),
            id::DUPLICATE => self.duplicate(),
            id::TOGGLE => self.toggle(),
            id::DELETE => self.delete(),
            id::RULE_FOR_THIS => self.rule_for_this(),
            id::REFRESH => self.refresh(),
            id::ELEVATE => self.elevate(),
            id::RESET => self.reset(),
            id::SWITCH..=id::LAST => {
                let command = command - id::SWITCH;
                self.change_setting(command / 10, (command % 10).into());
            }
            id::ABOUT => self.window.inform(either!(
                "Firewall, de mi-os\r\n\r\nMuestra y cambia las reglas del sistema en el que está \
                 abierto. También se pueden cambiar con «netsh advfirewall».",
                "Firewall, from mi-os\r\n\r\nIt shows and changes the rules of the system it is \
                 open on. They can also be changed with “netsh advfirewall”."
            )),
            _ => {
                let view = command.checked_sub(id::VIEW);
                if let Some(view) = view.and_then(|at| VIEWS.get(at as usize)) {
                    self.go_to(*view);
                }
            }
        }
    }

    // --- Changes ---

    fn elevate(&self) {
        if windows::open_as_administrator(self.window.0) {
            self.window.close();
        }
    }

    /// Can something be changed? If it takes being an administrator, it offers it.
    fn can_change(&self) -> bool {
        let question = either!(
            "Para cambiar el firewall hay que ser administrador.\r\n\r\n¿Quieres volver a abrir \
             esta ventana como administrador?",
            "Changing the firewall takes an administrator.\r\n\r\nDo you want to open this window \
             again as an administrator?"
        );
        let can = self.system.can_change();
        if !can && !self.system.can_elevate() {
            self.window.error(limited());
        } else if !can && self.window.ask(question) {
            self.elevate();
        }
        can
    }

    /// Shows how it is left, or why it could not be done.
    fn finish(&self, result: Result) -> bool {
        self.refresh();
        if let Err(problem) = &result {
            self.window.error(problem);
        }
        result.is_ok()
    }

    /// `what`: the button or one of the two boxes. `at`: of which kind of network.
    fn change_setting(&self, what: u16, at: usize) {
        let profile = self.policy.borrow().profiles.get(at).cloned();
        let Some(profile) = profile else {
            return;
        };
        let (setting, value) = match what {
            0 => (Setting::IsOn, !profile.is_on),
            1 => (Setting::BlocksInbound, !profile.blocks_inbound),
            _ => (Setting::BlocksOutbound, !profile.blocks_outbound),
        };
        let question = either!(
            "Sin el firewall, cualquiera de la red puede conectarse a los programas que esperan \
             conexiones.\r\n\r\n¿Quieres desactivarlo?",
            "Without the firewall, anyone on the network can connect to the programs that wait \
             for connections.\r\n\r\nDo you want to turn it off?"
        );
        let is_off = matches!(setting, Setting::IsOn) && !value;
        if self.can_change() && (!is_off || self.window.ask(question)) {
            self.finish(self.system.set(profile.bit, setting, value));
        }
    }

    fn reset(&self) {
        let question = match self.settings.len() {
            1 => {
                either!(
                    "Se eliminarán todas las reglas, y quedarán solo las que trae \
                     mi-os.\r\n\r\n¿Quieres seguir?",
                    "All the rules will be deleted, and only those that come with mi-os will be \
                     left.\r\n\r\nDo you want to go on?"
                )
            }
            _ => {
                either!(
                    "Se eliminarán todas las reglas que habéis añadido tú y tus programas, y el \
                     firewall de Windows quedará como recién instalado. Algunos programas pueden \
                     dejar de recibir conexiones.\r\n\r\nAntes se puede guardar una copia con \
                     «netsh advfirewall export archivo.wfw».\r\n\r\n¿Quieres seguir?",
                    "All the rules that you and your programs have added will be deleted, and the \
                     Windows firewall will be as if just installed. Some programs may stop \
                     receiving connections.\r\n\r\nYou can save a copy before with “netsh \
                     advfirewall export file.wfw”.\r\n\r\nDo you want to go on?"
                )
            }
        };
        if self.can_change() && self.window.ask(question) {
            self.finish(self.system.reset());
        }
    }

    fn chosen_rules(&self) -> Vec<Rule> {
        let chosen = self.table.chosen().into_iter();
        let rules = chosen.filter_map(|thing| match thing {
            Thing::Rule(rule) => Some(rule),
            _ => None,
        });
        rules.collect()
    }

    fn ask_rule(&self, start: &Rule, is_new: bool) -> Option<Rule> {
        let policy = self.policy.borrow().clone();
        dialogs::edit(self.window, &*self.system, &policy, start, is_new)
    }

    /// Asks for the rest of a rule and adds it.
    fn add(&self, start: &Rule) {
        if !self.can_change() {
            return;
        }
        let Some(rule) = self.ask_rule(start, true) else {
            return;
        };
        if self.finish(self.system.add(&rule)) {
            self.go_to(match rule.is_outbound {
                true => View::Outbound,
                false => View::Inbound,
            });
            self.table.choose(&[Thing::Rule(rule)]);
            self.table.window.focus();
        }
    }

    /// For every kind of network.
    fn empty_rule(&self, is_outbound: bool) -> Rule {
        let mut rule = Rule::new(is_outbound);
        rule.profiles = self
            .policy
            .borrow()
            .profiles
            .iter()
            .map(|one| one.bit)
            .sum();
        rule
    }

    fn new_rule(&self, is_outbound: bool) {
        let mut rule = self.empty_rule(is_outbound);
        // What goes out already can, unless something says otherwise.
        rule.blocks = is_outbound && !self.policy.borrow().blocks_outbound();
        self.add(&rule);
    }

    fn edit_rule(&self) {
        let [old] = &self.chosen_rules()[..] else {
            return;
        };
        let Some(new) = self.ask_rule(old, false) else {
            return;
        };
        if *old != new
            && self.can_change()
            && self.finish(self.system.replace(&[(old.clone(), new.clone())]))
        {
            self.table.choose(&[Thing::Rule(new)]);
        }
    }

    fn duplicate(&self) {
        if let [rule] = &self.chosen_rules()[..] {
            let mut copy = rule.clone();
            copy.name += either!(" (copia)", " (copy)");
            self.add(&copy);
        }
    }

    fn toggle(&self) {
        let is_enabled = self.would_enable(&self.table.chosen());
        let old = self.chosen_rules();
        if old.is_empty() || !self.can_change() {
            return;
        }
        let new = |rule: &Rule| Rule {
            is_enabled,
            ..rule.clone()
        };
        let changes: Vec<_> = old.iter().map(|rule| (rule.clone(), new(rule))).collect();
        if self.finish(self.system.replace(&changes)) {
            let new = changes.into_iter().map(|(_, rule)| Thing::Rule(rule));
            self.table.choose(&new.collect::<Vec<_>>());
        }
    }

    fn delete(&self) {
        let chosen = self.chosen_rules();
        let question = match &chosen[..] {
            [] => return,
            [rule] => either!(
                format!("¿Quieres eliminar la regla «{}»?", rule.name),
                format!("Do you want to delete the rule “{}”?", rule.name)
            ),
            several => either!(
                format!("¿Quieres eliminar {} reglas?", several.len()),
                format!("Do you want to delete {} rules?", several.len())
            ),
        };
        if self.can_change() && self.window.ask(&question) {
            self.finish(self.system.remove(&chosen));
        }
    }

    /// Starts a rule with what is known of a connection or of something blocked.
    fn rule_for_this(&self) {
        let (path, protocol, ends, is_outbound) = match &self.table.chosen()[..] {
            [Thing::Connection(one, path)] => {
                let protocol = if one.is_tcp { TCP } else { UDP };
                let peer = one.peer.map_or(0, |peer| peer.port());
                // Whoever waits for others has nobody at the other end.
                let ends = (one.local.port(), peer);
                (path.clone(), protocol, ends, one.peer.is_some())
            }
            [Thing::Blocked(one)] => {
                let ends = (one.local_port, one.peer_port);
                (one.program.clone(), one.protocol, ends, one.is_outbound)
            }
            _ => return,
        };
        let is_blocked = self.view.get() == View::Blocked;
        let blocks_outbound = self.policy.borrow().blocks_outbound();
        if is_blocked && is_outbound && !blocks_outbound {
            self.window.inform(either!(
                "Lo ha bloqueado una regla de salida, y las que bloquean ganan a las que \
                 permiten. Para permitirlo, cambia o deshabilita esa regla.",
                "An outbound rule has blocked it, and those that block win over those that allow. \
                 To allow it, change or disable that rule."
            ));
            self.go_to(View::Outbound);
            return;
        }
        let mut rule = self.empty_rule(is_outbound);
        rule.protocol = protocol;
        rule.blocks = !is_blocked && is_outbound && !blocks_outbound;
        // The port of whoever serves: the other end takes any.
        let port = if is_outbound { ends.1 } else { ends.0 };
        if Rule::has_ports(protocol) && port != 0 {
            let place = match is_outbound {
                true => &mut rule.remote_ports,
                false => &mut rule.local_ports,
            };
            *place = port.to_string();
        }
        rule.name = file_name(&path).to_owned();
        rule.program = path;
        self.add(&rule);
    }

    fn export(&self) {
        let view = self.view.get();
        if view == View::Overview {
            self.window.inform(either!(
                "Elige antes, a la izquierda, la lista que quieres exportar.",
                "First choose, on the left, the list you want to export."
            ));
            return;
        }
        let text = self.table.export();
        let title = either!("Exportar lista", "Export list");
        if let Some(file) = self.window.ask_file(title, list_files(), true)
            // With its mark, so that the accents are understood everywhere.
            && let Err(problem) = std::fs::write(&file, format!("\u{FEFF}{text}"))
        {
            self.window.error(&either!(
                format!("No se puede guardar {file}:\r\n{problem}"),
                format!("{file} cannot be saved:\r\n{problem}")
            ));
        }
    }
}
