//! The window: the tree with the views, the list or the summary, and what can be done.

use crate::native::*;
use crate::paint::{self, Canvas, set_visible};
use crate::pane::{Line as PaneLine, Pane};
use crate::rows::{self, Thing, View, file_name};
use crate::table::{self, Table};
use crate::tree::{self, Tree};
use crate::{CLASS, TITLE, dialogs, icons};
use comun::firewall::{self as kernel, BLOCKS, ENABLED, OUTBOUND, Policy, Ports, Rule};
use comun::nt::network;
use ordenes::failure;
use ordenes::firewall::{self, Rules, written};
use ordenes::registry::wide;
use std::cell::{Cell, OnceCell, RefCell};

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
    pub const SWITCH: u16 = 1021;
    pub const RESET: u16 = 1022;
    pub const ABOUT: u16 = 1023;
    pub const BLOCK_INBOUND: u16 = 1024;
    pub const BLOCK_OUTBOUND: u16 = 1025;
    /// Plus the place in `VIEWS`.
    pub const VIEW: u16 = 1030;
}

const VIEWS: [View; 5] = [
    View::Overview,
    View::Inbound,
    View::Outbound,
    View::Connections,
    View::Blocked,
];

use Entry::{Command, Line, Menu};

const MENU: &[Entry] = &[
    Menu(
        "&Archivo",
        &[
            Command("&Exportar lista…", id::EXPORT),
            Line,
            Command("&Salir\tAlt+F4", id::EXIT),
        ],
    ),
    Menu(
        "A&cción",
        &[
            Command("Nueva regla de &entrada…", id::NEW_INBOUND),
            Command("Nueva regla de &salida…", id::NEW_OUTBOUND),
            Line,
            Command("&Propiedades…\tEntrar", id::PROPERTIES),
            Command("&Habilitar o deshabilitar\tCtrl+H", id::TOGGLE),
            Command("&Duplicar…", id::DUPLICATE),
            Command("E&liminar\tSupr", id::DELETE),
            Command("&Crear una regla con lo elegido…", id::RULE_FOR_THIS),
            Line,
            Command("&Activar o desactivar el firewall", id::SWITCH),
            Command("&Restaurar las reglas iniciales…", id::RESET),
        ],
    ),
    Menu(
        "&Ver",
        &[
            Command("&Resumen\tCtrl+1", id::VIEW),
            Command("Reglas de &entrada\tCtrl+2", id::VIEW + 1),
            Command("Reglas de &salida\tCtrl+3", id::VIEW + 2),
            Command("&Conexiones\tCtrl+4", id::VIEW + 3),
            Command("&Bloqueos\tCtrl+5", id::VIEW + 4),
            Line,
            Command("&Actualizar\tF5", id::REFRESH),
        ],
    ),
    Menu("A&yuda", &[Command("&Acerca de", id::ABOUT)]),
];

const RULE_MENU: &[Entry] = &[
    Command("&Propiedades…", id::PROPERTIES),
    Command("&Habilitar o deshabilitar", id::TOGGLE),
    Command("&Duplicar…", id::DUPLICATE),
    Line,
    Command("E&liminar", id::DELETE),
];

const RULES_MENU: &[Entry] = &[
    Command("&Nueva regla…", id::NEW),
    Line,
    Command("&Exportar lista…", id::EXPORT),
    Command("&Actualizar", id::REFRESH),
];

const WATCHED_MENU: &[Entry] = &[
    Command("&Crear una regla…", id::RULE_FOR_THIS),
    Line,
    Command("&Exportar lista…", id::EXPORT),
    Command("&Actualizar", id::REFRESH),
];

const VIEW_MENU: &[Entry] = &[
    Command("&Exportar lista…", id::EXPORT),
    Command("&Actualizar", id::REFRESH),
];

const TOP_MENU: &[Entry] = &[
    Command("&Activar o desactivar el firewall", id::SWITCH),
    Command("&Restaurar las reglas iniciales…", id::RESET),
    Line,
    Command("A&ctualizar", id::REFRESH),
];

const TEXTS: (&str, &str) = (
    "Texto con tabulaciones (*.txt)\0*.txt\0Todos los archivos\0*.*\0",
    "txt",
);

const TITLE_HEIGHT: i32 = 24;
const TREE_WIDTH: i32 = 200;
const PANE_WIDTH: i32 = 200;
const GAP: i32 = 4;
const MARGIN: i32 = 18;

struct App {
    window: Window,
    tree: Tree,
    table: Table,
    pane: Pane,
    images: usize,
    font: usize,
    large_font: usize,
    /// The controls of the summary: the button and the two boxes.
    switch: Window,
    boxes: [Window; 2],
    view: Cell<View>,
    /// The last ones read, or why they could not be.
    rules: RefCell<Result<Rules, String>>,
    /// How many things have been blocked.
    blocked: Cell<u64>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

pub fn run() {
    const REFRESH_EVERY: u32 = 2000;
    start_controls();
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
    let size = ((width * 19 / 20).min(1320), (height * 9 / 10).min(720));
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let window = Window::create(CLASS, TITLE, style, size, Window(0), menu_bar(MENU));
    let app: &'static App = Box::leak(Box::new(App::new(window, images)));
    APP.with(|cell| cell.set(app).ok());
    app.arrange();
    app.go_to(View::Overview);
    app.refresh();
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

/// The one that is like this one among those there are now.
fn find<'a>(rules: &'a mut Rules, rule: &Rule) -> ordenes::Result<&'a mut Rule> {
    let found = rules.all.iter_mut().find(|one| *one == rule);
    found.ok_or_else(|| failure(1, "Otro programa acaba de cambiar o eliminar esa regla."))
}

/// `1 regla`, `2 reglas`.
fn count(number: usize, one: &str, several: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { several })
}

impl App {
    fn new(window: Window, images: usize) -> Self {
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
        let switch = button(PUSH_BUTTON, "", id::SWITCH);
        let boxes = [
            button(
                CHECK_BOX,
                "Bloquear las conexiones de entrada que no permita ninguna regla",
                id::BLOCK_INBOUND,
            ),
            button(
                CHECK_BOX,
                "Bloquear las conexiones de salida que no permita ninguna regla",
                id::BLOCK_OUTBOUND,
            ),
        ];
        for control in [tree.window, table.window, switch, boxes[0], boxes[1]] {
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
            switch,
            boxes,
            view: Cell::new(View::Overview),
            rules: RefCell::new(Err(String::new())),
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

    fn arrange(&self) {
        const BUTTON_TOP: i32 = 88;
        const BOXES_TOP: i32 = 132;
        const BOX_HEIGHT: i32 = 24;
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
        let (left, top) = (middle.left + MARGIN, middle.top);
        self.switch.place(Rect {
            left,
            top: top + BUTTON_TOP,
            right: left + 170,
            bottom: top + BUTTON_TOP + 28,
        });
        for (at, control) in (0..).zip(self.boxes) {
            let top = top + BOXES_TOP + at * BOX_HEIGHT;
            control.place(Rect {
                left,
                top,
                right: (middle.right - MARGIN).max(left),
                bottom: top + BOX_HEIGHT,
            });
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
            self.table.show(view);
        }
        set_visible(self.table.window, !is_overview);
        for control in [self.switch, self.boxes[0], self.boxes[1]] {
            set_visible(control, is_overview);
        }
        self.refresh();
        if Window::focused() == self.table.window {
            match is_overview {
                // It can no longer be seen.
                true => self.tree.window.focus(),
                false => self.table.choose_first(),
            }
        }
        self.window.repaint();
    }

    /// Reads everything again. It is done now and then, so it only touches what has changed.
    fn refresh(&self) {
        let new = firewall::load().map_err(|error| error.text);
        let view = self.view.get();
        if let Ok(rules) = &new
            && let Ok(rows) = rows::read(view, rules)
        {
            self.table.set(rows);
        }
        let blocked = firewall::blocked().unwrap_or_default();
        let blocked = blocked.iter().map(|one| u64::from(one.count)).sum();
        let is_same = match (&*self.rules.borrow(), &new) {
            (Ok(old), Ok(new)) => old.policy == new.policy && old.all == new.all,
            (Err(old), Err(new)) => old == new,
            _ => false,
        };
        let is_same = is_same && self.blocked.replace(blocked) == blocked;
        if !is_same {
            *self.rules.borrow_mut() = new;
            self.show_policy();
            self.window.repaint();
        }
        self.show_actions();
    }

    fn policy(&self) -> Option<Policy> {
        self.rules.borrow().as_ref().ok().map(|rules| rules.policy)
    }

    fn show_policy(&self) {
        let policy = self.policy();
        let is_on = policy.is_some_and(|policy| policy.is_off == 0);
        self.switch.set_text(match is_on {
            true => "Desactivar el firewall",
            false => "Activar el firewall",
        });
        paint::set_enabled(self.switch, policy.is_some());
        let blocks = policy.map_or([0; 2], |one| [one.blocks_inbound, one.blocks_outbound]);
        for (control, blocks) in self.boxes.into_iter().zip(blocks) {
            const SET_CHECK: u32 = 0xF1;
            control.send(SET_CHECK, (blocks != 0).into(), 0);
            paint::set_enabled(control, is_on);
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
            _ => format!("{} ({rows})", view.title()),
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
        let rules = self.rules.borrow();
        let (title, color, what) = match &*rules {
            Err(why) => ("No se puede leer el firewall", paint::RED, why.as_str()),
            Ok(rules) if rules.policy.is_off != 0 => (
                "El firewall está desactivado",
                paint::RED,
                "Las reglas no se aplican: se puede conectar cualquiera a los programas que esperan \
                 conexiones.",
            ),
            Ok(rules) => (
                "El firewall está activado",
                paint::GREEN,
                match rules.policy.blocks_inbound {
                    0 => "Entra todo lo que no bloquee una regla.",
                    _ => {
                        "Solo entra lo que permite una regla y las respuestas a lo que piden los \
                         programas."
                    }
                },
            ),
        };
        canvas.icon(self.images, icons::SHIELD, left, middle.top + 20);
        let title_area = area(left + 26, 12, 44);
        canvas.text(title, title_area, self.large_font, color, paint::ONE_LINE);
        let lines = paint::SEVERAL_LINES;
        canvas.text(what, area(left, 48, 84), self.font, paint::BLACK, lines);
        let Ok(rules) = &*rules else {
            return;
        };
        let used = |outbound: bool| {
            let all = rules.all.iter();
            all.filter(|rule| rule.is(ENABLED) && rule.is(OUTBOUND) == outbound)
                .count()
        };
        let summary = format!(
            "Habilitadas: {} y {}.\r\nDesde que se encendió el equipo se ha bloqueado: {}.\r\n\r\n\
             Si una regla bloquea y otra permite lo mismo, gana la que bloquea. Los programas de \
             este equipo siempre pueden conectarse entre ellos.",
            count(used(false), "regla de entrada", "reglas de entrada"),
            count(used(true), "de salida", "de salida"),
            count(self.blocked.get() as usize, "intento", "intentos"),
        );
        canvas.text(
            &summary,
            area(left, 196, 320),
            self.font,
            paint::GRAY,
            lines,
        );
    }

    /// The panel on the right.
    fn show_actions(&self) {
        use PaneLine::{Action, Heading};
        let view = self.view.get();
        let chosen = self.table.chosen();
        let mut lines = vec![Heading(view.title().into())];
        match view {
            View::Overview => {
                let is_on = self.policy().is_some_and(|policy| policy.is_off == 0);
                let switch = if is_on {
                    "Desactivar el firewall"
                } else {
                    "Activar el firewall"
                };
                lines.extend([
                    Action("Nueva regla de entrada…", id::NEW_INBOUND),
                    Action("Nueva regla de salida…", id::NEW_OUTBOUND),
                    Action(switch, id::SWITCH),
                    Action("Restaurar…", id::RESET),
                ]);
            }
            View::Inbound | View::Outbound => lines.push(Action("Nueva regla…", id::NEW)),
            _ => {}
        }
        lines.push(Action("Actualizar", id::REFRESH));
        if view != View::Overview {
            lines.push(Action("Exportar lista…", id::EXPORT));
        }
        let name = match &chosen[..] {
            [] => None,
            [Thing::Rule(rule)] => Some(written(&rule.name)),
            [Thing::Connection(_, path)] => Some(file_name(path).to_owned()),
            [Thing::Blocked(one)] => Some(file_name(&written(&one.program)).to_owned()),
            several => Some(format!("{} elegidas", several.len())),
        };
        if let Some(name) = name {
            lines.push(Heading(if name.is_empty() {
                "Sistema".into()
            } else {
                name
            }));
            let is_single = chosen.len() == 1;
            if view.has_rules() {
                let toggle = match self.would_enable(&chosen) {
                    true => "Habilitar",
                    false => "Deshabilitar",
                };
                lines.push(Action(toggle, id::TOGGLE));
                if is_single {
                    lines.push(Action("Duplicar…", id::DUPLICATE));
                }
                lines.push(Action("Eliminar", id::DELETE));
                if is_single {
                    lines.push(Action("Propiedades…", id::PROPERTIES));
                }
            } else if is_single {
                let what = match view {
                    View::Blocked => "Permitir…",
                    _ => "Crear una regla…",
                };
                lines.push(Action(what, id::RULE_FOR_THIS));
            }
        }
        self.pane.set(lines);
    }

    /// With several, they are only disabled if all of them are enabled.
    fn would_enable(&self, chosen: &[Thing]) -> bool {
        let is_off = |thing: &Thing| matches!(thing, Thing::Rule(rule) if !rule.is(ENABLED));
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
            (_, ENTER) if Window::focused() == self.switch => id::SWITCH,
            _ => return false,
        };
        self.command(command);
        true
    }

    fn next_control(&self, is_back: bool) {
        let all = match self.view.get() {
            View::Overview => {
                let mut all = vec![self.tree.window, self.switch];
                // Without the firewall they are disabled.
                if self.policy().is_some_and(|policy| policy.is_off == 0) {
                    all.extend(self.boxes);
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
                    View::Overview => TOP_MENU,
                    view if view.has_rules() => RULES_MENU,
                    _ => VIEW_MENU,
                };
                pop_up(self.window, menu, at, None);
            }
        } else if from == self.table.window {
            let is_empty = self.table.chosen().is_empty();
            let (menu, bold) = match (view.has_rules(), is_empty) {
                (true, true) => (RULES_MENU, None),
                (true, false) => (RULE_MENU, Some(id::PROPERTIES)),
                (false, true) => (VIEW_MENU, None),
                (false, false) => (WATCHED_MENU, Some(id::RULE_FOR_THIS)),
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
            id::SWITCH => self.switch_firewall(),
            id::RESET => self.reset(),
            id::BLOCK_INBOUND => self.set_policy(|policy| policy.blocks_inbound ^= 1),
            id::BLOCK_OUTBOUND => self.set_policy(|policy| policy.blocks_outbound ^= 1),
            id::ABOUT => self.window.inform(
                "Firewall de mi-os\r\n\r\nLas reglas las aplica el núcleo, y también se pueden \
                 cambiar con «netsh advfirewall».",
            ),
            _ => {
                let view = command.checked_sub(id::VIEW);
                if let Some(view) = view.and_then(|at| VIEWS.get(at as usize)) {
                    self.go_to(*view);
                }
            }
        }
    }

    // --- Changes ---

    /// Changes the rules and shows the result, or why it could not be done.
    fn change(&self, edit: impl FnMut(&mut Rules) -> ordenes::Result) -> bool {
        let result = firewall::change(edit);
        self.refresh();
        if let Err(problem) = &result {
            self.window.error(&problem.text);
        }
        result.is_ok()
    }

    fn set_policy(&self, edit: impl Fn(&mut Policy)) {
        self.change(|rules| {
            edit(&mut rules.policy);
            Ok(())
        });
    }

    fn switch_firewall(&self) {
        let Some(policy) = self.policy() else {
            return;
        };
        let question = "Sin el firewall, cualquiera de la red puede conectarse a los programas que \
             esperan conexiones.\r\n\r\n¿Quieres desactivarlo?";
        if policy.is_off != 0 || self.window.ask(question) {
            self.set_policy(|now| now.is_off = (policy.is_off == 0).into());
        }
    }

    fn reset(&self) {
        let question = "Se eliminarán todas las reglas, y quedarán solo las que trae mi-os.\r\n\r\n\
             ¿Quieres seguir?";
        if self.window.ask(question) {
            self.change(|rules| {
                rules.reset();
                Ok(())
            });
        }
    }

    fn chosen_rules(&self) -> Vec<Rule> {
        let rules = self
            .table
            .chosen()
            .into_iter()
            .filter_map(|thing| match thing {
                Thing::Rule(rule) => Some(rule),
                _ => None,
            });
        rules.collect()
    }

    /// Asks for the rest of a rule and adds it.
    fn add(&self, start: &Rule) {
        let Some(rule) = dialogs::edit(self.window, start, true) else {
            return;
        };
        let added = self.change(|rules| {
            rules.all.push(rule);
            Ok(())
        });
        if added {
            self.go_to(match rule.is(OUTBOUND) {
                true => View::Outbound,
                false => View::Inbound,
            });
            self.table.choose(&Thing::Rule(rule));
            self.table.window.focus();
        }
    }

    fn new_rule(&self, is_outbound: bool) {
        let mut rule = Rule::EMPTY;
        rule.protocol = kernel::TCP;
        // What goes out already can, unless something says otherwise.
        let blocks_all = self
            .policy()
            .is_some_and(|policy| policy.blocks_outbound != 0);
        if is_outbound {
            rule.flags |= if blocks_all {
                OUTBOUND
            } else {
                OUTBOUND | BLOCKS
            };
        }
        self.add(&rule);
    }

    fn edit_rule(&self) {
        let [old] = self.chosen_rules()[..] else {
            return;
        };
        let Some(new) = dialogs::edit(self.window, &old, false) else {
            return;
        };
        let changed = self.change(|rules| {
            *find(rules, &old)? = new;
            Ok(())
        });
        if changed {
            self.table.choose(&Thing::Rule(new));
        }
    }

    fn duplicate(&self) {
        if let [rule] = self.chosen_rules()[..] {
            let mut copy = rule;
            // If it does not fit, it keeps the same name.
            let name = format!("{} (copia)", written(&rule.name));
            if firewall::set_name(&mut copy, &name).is_err() {
                copy.name = rule.name;
            }
            self.add(&copy);
        }
    }

    fn toggle(&self) {
        let chosen = self.table.chosen();
        let enable = self.would_enable(&chosen);
        let old = self.chosen_rules();
        if old.is_empty() {
            return;
        }
        let new = |rule: &Rule| Rule {
            flags: match enable {
                true => rule.flags | ENABLED,
                false => rule.flags & !ENABLED,
            },
            ..*rule
        };
        let changed = self.change(|rules| {
            for rule in &old {
                *find(rules, rule)? = new(rule);
            }
            Ok(())
        });
        if changed && let [rule] = &old[..] {
            self.table.choose(&Thing::Rule(new(rule)));
        }
    }

    fn delete(&self) {
        let chosen = self.chosen_rules();
        let question = match &chosen[..] {
            [] => return,
            [rule] => format!("¿Quieres eliminar la regla «{}»?", written(&rule.name)),
            several => format!("¿Quieres eliminar {} reglas?", several.len()),
        };
        if self.window.ask(&question) {
            self.change(|rules| {
                for rule in &chosen {
                    // If it is no longer there, better.
                    if let Some(at) = rules.all.iter().position(|one| one == rule) {
                        rules.all.remove(at);
                    }
                }
                Ok(())
            });
        }
    }

    /// Starts a rule with what is known of a connection or of something blocked.
    fn rule_for_this(&self) {
        let (path, protocol, ends, is_outbound) = match &self.table.chosen()[..] {
            [Thing::Connection(one, path)] => {
                let protocol = match one.kind {
                    network::TCP => kernel::TCP,
                    _ => kernel::UDP,
                };
                // Whoever waits for others has nobody at the other end.
                let is_outbound = one.peer.port != 0;
                let ends = (one.local.port, one.peer.port);
                (path.clone(), protocol, ends, is_outbound)
            }
            [Thing::Blocked(one)] => {
                let is_outbound = one.flags & OUTBOUND != 0;
                let ends = (one.local.port, one.peer.port);
                (written(&one.program), one.protocol, ends, is_outbound)
            }
            _ => return,
        };
        let is_blocked = self.view.get() == View::Blocked;
        let blocks_outbound = self
            .policy()
            .is_some_and(|policy| policy.blocks_outbound != 0);
        if is_blocked && is_outbound && !blocks_outbound {
            self.window.inform(
                "Lo ha bloqueado una regla de salida, y las que bloquean ganan a las que permiten. \
                 Para permitirlo, cambia o deshabilita esa regla.",
            );
            self.go_to(View::Outbound);
            return;
        }
        let mut rule = Rule::EMPTY;
        rule.protocol = protocol;
        if is_outbound {
            rule.flags |= OUTBOUND;
        }
        if !is_blocked && is_outbound && !blocks_outbound {
            rule.flags |= BLOCKS;
        }
        // The port of whoever serves: the other end takes any.
        let port = if is_outbound { ends.1 } else { ends.0 };
        if Rule::has_ports(protocol) && port != 0 {
            let place = match is_outbound {
                true => &mut rule.remote_ports,
                false => &mut rule.local_ports,
            };
            place[0] = Ports {
                first: port,
                last: port,
            };
        }
        // If they do not fit, they are left empty for whoever is typing.
        let _ = firewall::set_program(&mut rule, &path);
        let _ = firewall::set_name(&mut rule, file_name(&path));
        self.add(&rule);
    }

    fn export(&self) {
        let view = self.view.get();
        if view == View::Overview {
            self.window
                .inform("Elige antes, a la izquierda, la lista que quieres exportar.");
            return;
        }
        let text = self.table.export();
        if let Some(file) = self.window.ask_file("Exportar lista", TEXTS, true)
            // With its mark, so that the accents are understood everywhere.
            && let Err(problem) = std::fs::write(&file, format!("\u{FEFF}{text}"))
        {
            self.window
                .error(&format!("No se puede guardar {file}:\r\n{problem}"));
        }
    }
}
