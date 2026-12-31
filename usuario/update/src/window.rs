//! The window: what the service says, and its buttons.

use crate::native::{self, *};
use crate::{CLASS, TITLE, pipe};
use ordenes::registry::wide;
use ordenes::{either, elevation};
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use updates::{Request, State, Status};

#[link(name = "user32")]
unsafe extern "system" {
    fn EnableWindow(window: usize, enable: i32) -> i32;
    fn GetSysColorBrush(color: i32) -> usize;
    fn IsDialogMessageW(window: usize, message: *const Message) -> i32;
    fn ShowWindow(window: usize, how: i32) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn SetBkMode(context: usize, mode: i32) -> i32;
}

mod id {
    pub const SEARCH: usize = 1001;
    pub const INSTALL: usize = 1002;
    pub const AUTOMATIC: usize = 1003;
    pub const PAUSE: usize = 1004;
    pub const HISTORY: usize = 1005;
    pub const LIST: usize = 1006;
}

/// The service has answered. It carries what it says, or a null if it does not answer.
const NEWS: u32 = 0x8000;
const COLOR_STATIC: u32 = 0x138;
const SET_ICON: u32 = 0x80;

const SET_CHECK: u32 = 0xF1;
const SET_PROGRESS: u32 = 0x402;

const LIST_DELETE_ALL: u32 = 0x1009;
const LIST_NEXT: u32 = 0x100C;
const LIST_SET_EXTENDED: u32 = 0x1036;
const LIST_INSERT: u32 = 0x104D;
const LIST_SET_COLUMN: u32 = 0x1060;
const LIST_INSERT_COLUMN: u32 = 0x1061;
const LIST_SET_TEXT: u32 = 0x1074;
const LIST_SET_WIDTH: u32 = 0x101E;
const LIST_CHANGED: i32 = -101;
/// A double click, or Enter.
const LIST_ACTIVATED: i32 = -114;

const COLUMNS: usize = 5;
/// The last one has what is left.
const WIDTHS: [i32; COLUMNS - 1] = [130, 100, 100, 120];
type Row = [String; COLUMNS];

/// `LVITEMW`.
#[repr(C)]
#[derive(Default)]
struct Item {
    mask: u32,
    row: i32,
    column: i32,
    state: [u32; 2],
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

struct App {
    window: Window,
    headline: Window,
    detail: Window,
    progress: Window,
    search: Window,
    install: Window,
    list: Window,
    automatic: Window,
    pause: Window,
    history: Window,
    requests: Sender<Request>,
    /// `None` until the service answers.
    state: RefCell<Option<State>>,
    rows: RefCell<Vec<Row>>,
    shows_history: Cell<bool>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

fn app() -> Option<&'static App> {
    APP.with(|app| app.get().copied())
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs())
}

fn date(seconds: u64) -> String {
    /// From 1601 to 1970, in seconds.
    const START: u64 = 11_644_473_600;
    ordenes::folders::date((seconds + START) * 10_000_000)
}

fn megabytes(size: u64) -> String {
    if size == 0 {
        return String::new();
    }
    let tenths = (size * 10).div_ceil(1_000_000);
    let point = either!(',', '.');
    format!("{}{point}{} MB", tenths / 10, tenths % 10)
}

/// Talks to the service, so that the window does not wait for it.
fn talk(window: usize, requests: &Receiver<Request>) {
    use std::sync::mpsc::RecvTimeoutError::Disconnected;
    const EVERY: Duration = Duration::from_millis(700);
    let mut request = Request::Status;
    loop {
        let state = pipe::ask(&request).ok();
        let state = state.map_or(0, |state| Box::into_raw(Box::new(state)) as isize);
        Window(window).post(NEWS, 0, state);
        request = match requests.recv_timeout(EVERY) {
            Ok(request) => request,
            Err(Disconnected) => return,
            Err(_) => Request::Status,
        };
    }
}

/// If the user says no, everything stays as it was.
fn ask_as_administrator(request: &Request) {
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let program = elevation::quoted(&program.to_string_lossy());
    let request = request.write().replace('\t', " ");
    _ = elevation::open(&format!("{program} {} {request}", crate::ASK), false);
}

fn status(status: &Status) -> String {
    match status {
        Status::Pending => either!("Pendiente de instalar", "Pending install").into(),
        Status::Queued => either!("En espera", "Waiting").into(),
        Status::Installing(100) => either!("Instalando…", "Installing…").into(),
        Status::Installing(done) => either!(
            format!("Descargando: {done} %"),
            format!("Downloading: {done}%")
        ),
        Status::Open => either!(
            "Está abierta: ciérrala para actualizarla",
            "It is open: close it to update it"
        )
        .into(),
        Status::Failed(why) => format!("Error: {why}"),
    }
}

fn pending_rows(state: &State) -> Vec<Row> {
    let updates = state.pending.iter().map(|one| {
        [
            one.id.clone(),
            one.from.clone(),
            one.to.clone(),
            megabytes(one.size),
            status(&one.status),
        ]
    });
    let notices = state.notices.iter().map(|(id, text)| {
        let none = String::new;
        [id.clone(), none(), none(), none(), text.clone()]
    });
    updates.chain(notices).collect()
}

fn history_rows(state: &State) -> Vec<Row> {
    let rows = state.history.iter().map(|one| {
        [
            one.id.clone(),
            one.from.clone(),
            one.to.clone(),
            date(one.time),
            match &one.error {
                None => either!("Instalada", "Installed").into(),
                Some(why) => format!("Error: {why}"),
            },
        ]
    });
    rows.collect()
}

/// The big text.
fn headline(state: &State, now: u64) -> String {
    if state.is_searching {
        return either!("Buscando actualizaciones…", "Checking for updates…").into();
    }
    if let Some((id, _)) = state.installing() {
        return either!(format!("Actualizando {id}…"), format!("Updating {id}…"));
    }
    match state.pending.len() {
        _ if state.is_paused(now) => {
            either!("Actualizaciones en pausa", "Updates are paused").into()
        }
        0 if state.last_search == 0 => either!(
            "Todavía no se han buscado actualizaciones",
            "Updates have not been checked yet"
        )
        .into(),
        0 => either!("Las apps están al día", "Your apps are up to date").into(),
        1 => either!("Hay 1 actualización pendiente", "There is 1 update pending").into(),
        count => either!(
            format!("Hay {count} actualizaciones pendientes"),
            format!("There are {count} updates pending")
        ),
    }
}

/// What goes under it.
fn detail(state: &State, now: u64) -> String {
    if state.is_paused(now) {
        let until = date(state.paused_until);
        return either!(
            format!("Hasta el {until} no se buscará ni instalará nada solo."),
            format!("Until {until} nothing is checked or installed on its own.")
        );
    }
    let last = match state.last_search {
        0 => String::new(),
        time => either!(
            format!("Última comprobación: {}", date(time)),
            format!("Last checked: {}", date(time))
        ),
    };
    match &state.error {
        Some(error) => either!(
            format!("No se ha podido comprobar: {error}. {last}"),
            format!("The check failed: {error}. {last}")
        ),
        None => last,
    }
}

impl App {
    fn new(window: Window) -> Self {
        const PUSH: u32 = ws::TAB_STOP;
        const AUTO_CHECK: u32 = 3 | ws::TAB_STOP;
        const NO_PREFIX: u32 = 0x80;
        const REPORT: u32 = 1 | 8 | ws::TAB_STOP | ws::BORDER;
        const FULL_ROW: isize = 0x20;
        const DOUBLE_BUFFER: isize = 0x1_0000;
        let normal = font("Segoe UI", 13);
        let control = |class, text: &str, style, id| {
            let style = style | ws::CHILD | ws::VISIBLE;
            let control = Window::create(class, text, style, (0, 0), window, id);
            control.send(wm::SET_FONT, normal, 1);
            control
        };
        let headline = control("Static", "", NO_PREFIX, 0);
        headline.send(wm::SET_FONT, font("Segoe UI", 24), 1);
        let search = either!("Buscar actualizaciones", "Check for updates");
        let automatic = either!(
            "Instalar las actualizaciones automáticamente",
            "Install updates automatically"
        );
        let (requests, received) = channel();
        let number = window.0;
        thread::spawn(move || talk(number, &received));
        let app = Self {
            window,
            headline,
            detail: control("Static", "", NO_PREFIX, 0),
            progress: control("msctls_progress32", "", 0, 0),
            search: control("Button", search, PUSH, id::SEARCH),
            install: control("Button", "", PUSH, id::INSTALL),
            list: control("SysListView32", "", REPORT, id::LIST),
            automatic: control("Button", automatic, AUTO_CHECK, id::AUTOMATIC),
            pause: control("Button", "", PUSH, id::PAUSE),
            history: control("Button", "", PUSH, id::HISTORY),
            requests,
            state: RefCell::default(),
            rows: RefCell::default(),
            shows_history: Cell::new(false),
        };
        let extended = FULL_ROW | DOUBLE_BUFFER;
        app.list.send(LIST_SET_EXTENDED, 0, extended);
        for (at, width) in WIDTHS.into_iter().chain([0]).enumerate() {
            const WIDTH: u32 = 2;
            let mut column = Column {
                mask: WIDTH,
                width,
                ..Column::default()
            };
            app.list.send_with(LIST_INSERT_COLUMN, at, &mut column);
        }
        app.name_columns();
        app.show();
        app
    }

    /// The fourth one is not the same in the history.
    fn name_columns(&self) {
        const TEXT: u32 = 4;
        let fourth = match self.shows_history.get() {
            true => either!("Fecha", "Date"),
            false => either!("Tamaño", "Size"),
        };
        let names = either!(
            ["App", "Instalada", "Nueva", fourth, "Estado"],
            ["App", "Installed", "New", fourth, "Status"]
        );
        for (at, name) in names.into_iter().enumerate() {
            let text = wide(name);
            let mut column = Column {
                mask: TEXT,
                text: text.as_ptr() as usize,
                ..Column::default()
            };
            self.list.send_with(LIST_SET_COLUMN, at, &mut column);
        }
    }

    fn arrange(&self) {
        const EDGE: i32 = 20;
        const BUTTON: i32 = 30;
        const GAP: i32 = 10;
        let Rect { right, bottom, .. } = self.window.client();
        let place = |control: Window, left, top, right, height| {
            control.place(Rect {
                left,
                top,
                right,
                bottom: top + height,
            });
        };
        let end = right - EDGE;
        place(self.headline, EDGE, 16, end, 36);
        place(self.detail, EDGE, 56, end, 34);
        place(self.progress, EDGE, 92, end, 6);
        place(self.search, EDGE, 108, EDGE + 180, BUTTON);
        let left = EDGE + 180 + GAP;
        place(self.install, left, 108, left + 200, BUTTON);
        let last = bottom - EDGE - BUTTON;
        place(self.list, EDGE, 152, end, last - GAP - 152);
        // Without the border and the scroll bar.
        let rest = end - EDGE - 20 - WIDTHS.iter().sum::<i32>();
        self.list
            .send(LIST_SET_WIDTH, WIDTHS.len(), rest.max(200) as isize);
        place(self.history, end - 130, last, end, BUTTON);
        place(
            self.pause,
            end - 130 - GAP - 130,
            last,
            end - 130 - GAP,
            BUTTON,
        );
        place(self.automatic, EDGE, last, end - 280, BUTTON);
    }

    /// The updates that are selected.
    fn chosen(&self) -> Vec<String> {
        const SELECTED: isize = 2;
        let mut ids = Vec::new();
        if self.shows_history.get() {
            return ids;
        }
        let state = self.state.borrow();
        let mut at = usize::MAX;
        loop {
            let next = self.list.send(LIST_NEXT, at, SELECTED);
            if next < 0 {
                return ids;
            }
            at = next as usize;
            // After the updates there are the notices.
            let one = state.as_ref().and_then(|state| state.pending.get(at));
            ids.extend(one.map(|one| one.id.clone()));
        }
    }

    /// Without this, a control would be drawn again for nothing.
    fn set_text(control: Window, text: &str) {
        if control.text() != text {
            control.set_text(text);
        }
    }

    fn enable(control: Window, is_enabled: bool) {
        // SAFETY: it carries no pointers.
        unsafe { EnableWindow(control.0, is_enabled.into()) };
    }

    fn show(&self) {
        const HIDE: i32 = 0;
        const SHOW: i32 = 5;
        let (now, state) = (now(), self.state.borrow().clone());
        let is_there = state.is_some();
        let state = state.unwrap_or_default();
        let installing = state.installing().map(|(_, done)| done);
        let (big, small) = match is_there {
            true => (headline(&state, now), detail(&state, now)),
            false => (
                either!("El servicio no responde", "The service is not responding").into(),
                either!(
                    "Windrost Update necesita su servicio. Si está detenido, inícialo en Servicios.",
                    "Windrost Update needs its service. If it is stopped, start it in Services."
                )
                .into(),
            ),
        };
        Self::set_text(self.headline, &big);
        Self::set_text(self.detail, &small);
        self.progress
            .send(SET_PROGRESS, installing.unwrap_or(0) as usize, 0);
        // SAFETY: it carries no pointers.
        unsafe {
            let how = if installing.is_some() { SHOW } else { HIDE };
            ShowWindow(self.progress.0, how)
        };
        self.show_install();
        let pause = match state.is_paused(now) {
            true => either!("Reanudar", "Resume"),
            false => either!("Pausar 7 días", "Pause for 7 days"),
        };
        Self::set_text(self.pause, pause);
        let history = match self.shows_history.get() {
            true => either!("Ver pendientes", "View pending"),
            false => either!("Ver historial", "View history"),
        };
        Self::set_text(self.history, history);
        self.automatic.send(SET_CHECK, state.is_automatic.into(), 0);
        Self::enable(self.search, is_there && !state.is_searching);
        for control in [self.automatic, self.pause, self.history] {
            Self::enable(control, is_there);
        }
        self.fill(match self.shows_history.get() {
            true => history_rows(&state),
            false => pending_rows(&state),
        });
    }

    fn show_install(&self) {
        let text = match self.chosen().len() {
            0 => either!("Instalar todas", "Install all").to_owned(),
            count => either!(
                format!("Instalar seleccionadas ({count})"),
                format!("Install selected ({count})")
            ),
        };
        Self::set_text(self.install, &text);
        let can_wait = |state: &State| {
            let mut all = state.pending.iter();
            all.any(|one| !matches!(one.status, Status::Queued | Status::Installing(_)))
        };
        let can_install = self.state.borrow().as_ref().is_some_and(can_wait);
        Self::enable(self.install, can_install && !self.shows_history.get());
    }

    /// Changes only what is different, so as not to lose what is selected.
    fn fill(&self, rows: Vec<Row>) {
        const TEXT: u32 = 1;
        let old = self.rows.replace(rows.clone());
        let is_same = old.len() == rows.len() && old.iter().zip(&rows).all(|(a, b)| a[0] == b[0]);
        let send = |message, row: usize, column: usize, text: &str| {
            let text = wide(text);
            let mut item = Item {
                mask: TEXT,
                row: row as i32,
                column: column as i32,
                text: text.as_ptr() as usize,
                ..Item::default()
            };
            let at = if message == LIST_INSERT { 0 } else { row };
            self.list.send_with(message, at, &mut item);
        };
        if !is_same {
            self.list.send(LIST_DELETE_ALL, 0, 0);
        }
        for (at, row) in rows.iter().enumerate() {
            if !is_same {
                send(LIST_INSERT, at, 0, &row[0]);
            }
            for column in 1..COLUMNS {
                if !is_same || old[at][column] != row[column] {
                    send(LIST_SET_TEXT, at, column, &row[column]);
                }
            }
        }
        if !is_same {
            self.show_install();
        }
    }

    /// What does not fit in the row that has been chosen.
    fn explain(&self) {
        const SELECTED: isize = 2;
        let at = self.list.send(LIST_NEXT, usize::MAX, SELECTED);
        let row = usize::try_from(at).ok();
        let row = row.and_then(|at| self.rows.borrow().get(at).cloned());
        if let Some([name, .., status]) = row {
            self.window.inform(&format!("{name}\r\n\r\n{status}"));
        }
    }

    fn ask(&self, request: Request) {
        if request.needs_administrator() && !elevation::is_elevated() {
            thread::spawn(move || ask_as_administrator(&request));
            return;
        }
        // It only fails if the window is closing.
        let _ = self.requests.send(request);
    }

    fn press(&self, button: usize) {
        let is = |test: fn(&State) -> bool| self.state.borrow().as_ref().is_some_and(test);
        match button {
            id::SEARCH => self.ask(Request::Search),
            id::INSTALL => self.ask(Request::Install(self.chosen())),
            id::AUTOMATIC => self.ask(Request::Automatic(!is(|state| state.is_automatic))),
            id::PAUSE => self.ask(Request::Pause(!is(|state| state.is_paused(now())))),
            id::HISTORY => {
                self.shows_history.set(!self.shows_history.get());
                self.name_columns();
                // The rows are others, even if the names match.
                self.fill(Vec::new());
                self.show();
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn procedure(window: usize, message: u32, w: usize, l: isize) -> isize {
    const TRANSPARENT: i32 = 1;
    // SAFETY: Windows gives what each message says.
    unsafe {
        if message == COLOR_STATIC {
            SetBkMode(w, TRANSPARENT);
            return GetSysColorBrush(native::WHITE) as isize;
        }
        if message == wm::DESTROY {
            quit();
            return 0;
        }
        let Some(app) = app() else {
            return DefWindowProcW(window, message, w, l);
        };
        match message {
            NEWS => {
                let state = (l != 0).then(|| *Box::from_raw(l as *mut State));
                *app.state.borrow_mut() = state;
                app.show();
            }
            wm::SIZE => app.arrange(),
            // In the upper half there is what has happened: a zero is pressing it.
            wm::COMMAND if w >> 16 == 0 => app.press(w & 0xFFFF),
            wm::NOTIFY => {
                let notice = *(l as *const Notice);
                match notice.code {
                    LIST_CHANGED if notice.from == app.list => app.show_install(),
                    LIST_ACTIVATED if notice.from == app.list => app.explain(),
                    _ => {}
                }
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
    }
    0
}

/// A blue circle with an arrow that goes down to a line.
fn picture(side: usize) -> Vec<u32> {
    const BLUE: u32 = 0xFF00_78D7;
    const WHITE: u32 = 0xFFFF_FFFF;
    let pixel = |at: usize| {
        // From -1 to 1, from the center.
        let place = |at: usize| (2 * at + 1) as f32 / side as f32 - 1.0;
        let (x, y) = (place(at % side).abs(), place(at / side));
        let is_stem = x < 0.12 && (-0.6..0.0).contains(&y);
        let is_head = (-0.05..0.33).contains(&y) && x < 0.33 - y;
        let is_line = x < 0.45 && (0.42..0.58).contains(&y);
        match x.hypot(y) < 1.0 {
            true if is_stem || is_head || is_line => WHITE,
            true => BLUE,
            false => 0,
        }
    };
    (0..side * side).map(pixel).collect()
}

pub fn run() {
    const WINDOW_COLOR: usize = 6;
    start_controls();
    let name = wide(CLASS);
    let [small, large] = [16, 32].map(|side| icon(images(side, &[picture(side)]), 0));
    // SAFETY: the name lasts during the call.
    unsafe {
        let class = Class {
            style: 0,
            procedure,
            extra: [0; 2],
            instance: 0,
            icon: large,
            cursor: LoadCursorW(0, cursor::ARROW),
            background: WINDOW_COLOR,
            menu: std::ptr::null(),
            name: name.as_ptr(),
        };
        RegisterClassW(&class);
    }
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let size = work_area();
    let size = (size.0.min(760), size.1.min(540));
    let window = Window::create(CLASS, TITLE, style, size, Window(0), 0);
    window.send(SET_ICON, 0, small as isize);
    window.send(SET_ICON, 1, large as isize);
    let app: &'static App = Box::leak(Box::new(App::new(window)));
    let _ = APP.with(|place| place.set(app));
    app.arrange();
    window.show();
    app.search.focus();
    // SAFETY: the message is valid during the call. It moves between the controls with the keys.
    run_messages(|message| unsafe { IsDialogMessageW(window.0, message) != 0 });
}
