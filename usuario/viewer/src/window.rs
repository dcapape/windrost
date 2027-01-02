//! The window: only the picture. The rest is in the keys and in the menu of the right button, and under
//! the videos there is a bar with the time.

use crate::loader::{Loader, Next};
use crate::native::*;
use crate::paint::{self, ONE_LINE, set_visible};
use crate::surface::Surface;
use crate::theme::Theme;
use crate::video::{Event, Video};
use ordenes::either;
use ordenes::registry::wide;
use pictures::folder::{self, Kind, PICTURES, VIDEOS};
use pictures::scale::Picture;
use pictures::view::View;
use std::cell::{Cell, OnceCell, RefCell};
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::time::{Duration, Instant};

const CLASS: &str = "WindrostViewer";
/// Where videos are seen.
const SCREEN: &str = "WindrostViewerScreen";

mod id {
    pub const OPEN: u16 = 1000;
    pub const PREVIOUS: u16 = 1001;
    pub const NEXT: u16 = 1002;
    pub const WHOLE: u16 = 1003;
    pub const ACTUAL: u16 = 1004;
    pub const FULL_SCREEN: u16 = 1005;
    pub const THEME: u16 = 1006;
    pub const SYSTEM_THEME: u16 = 1007;
    pub const PAUSE: u16 = 1008;
    pub const SOUND: u16 = 1009;
    pub const EXIT: u16 = 1010;
}

mod key {
    pub const ENTER: usize = 0x0D;
    pub const ESCAPE: usize = 0x1B;
    pub const SPACE: usize = 0x20;
    pub const END: usize = 0x23;
    pub const HOME: usize = 0x24;
    pub const LEFT: usize = 0x25;
    pub const UP: usize = 0x26;
    pub const RIGHT: usize = 0x27;
    pub const DOWN: usize = 0x28;
    pub const ZERO: usize = 0x30;
    pub const ONE: usize = 0x31;
    pub const M: usize = 0x4D;
    pub const O: usize = 0x4F;
    pub const T: usize = 0x54;
    pub const NUMBER_ZERO: usize = 0x60;
    pub const NUMBER_ONE: usize = 0x61;
    pub const ADD: usize = 0x6B;
    pub const SUBTRACT: usize = 0x6D;
    pub const F11: usize = 0x7A;
    pub const PLUS: usize = 0xBB;
    pub const MINUS: usize = 0xBD;
    pub const CONTROL: i32 = 0x11;
}

const WM_SYSTEM_COLORS: u32 = 0x15;
const WM_SETTING_CHANGE: u32 = 0x1A;
const WM_MIN_MAX: u32 = 0x24;
const WM_DOUBLE_CLICK: u32 = 0x203;
const WM_MOUSE_WHEEL: u32 = 0x20A;
const WM_DROP_FILES: u32 = 0x233;
/// Ours: there is another frame, and something has happened to the video. With the number of what was
/// being opened, since they may come late.
const WM_FRAME: u32 = 0x8010;
const WM_VIDEO: u32 = 0x8011;

/// The next frame, and the time of the video.
const FRAME_TIMER: usize = 1;
const BAR_TIMER: usize = 2;

const BAR: i32 = 36;
/// The sides of the line of the time, inside the bar.
const BAR_LEFT: i32 = 44;
const BAR_RIGHT: i32 = 116;
/// How much each step of the wheel zooms.
const STEP: f64 = 1.2;

/// `WINDOWPLACEMENT`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Placement {
    size: u32,
    rest: [i32; 10],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowPlacement(window: usize, target: *mut Placement) -> i32;
    fn SetWindowPlacement(window: usize, placement: *const Placement) -> i32;
    fn SetWindowPos(
        window: usize,
        after: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn KillTimer(window: usize, id: usize) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn DragAcceptFiles(window: usize, accept: i32);
    fn DragQueryFileW(drop: usize, index: u32, target: *mut u16, size: u32) -> u32;
    fn DragFinish(drop: usize);
}

/// What is seen.
enum Shown {
    /// Nothing has been opened, or not yet.
    Nothing,
    Picture(Picture),
    Video(Video),
    Failed,
}

struct App {
    window: Window,
    screen: Window,
    font: usize,
    /// Those of the folder, and which one is open.
    files: RefCell<Vec<PathBuf>>,
    at: Cell<usize>,
    /// How many have been opened.
    number: Cell<usize>,
    shown: RefCell<Shown>,
    loader: RefCell<Option<Loader>>,
    /// What is seen is still the previous one.
    is_old: Cell<bool>,
    /// It is time for the next frame, but it was not ready.
    is_waiting: Cell<bool>,
    is_paused: Cell<bool>,
    /// When the next frame has to be seen.
    due: Cell<Option<Instant>>,
    view: Cell<View>,
    surface: RefCell<Option<Surface>>,
    theme: Cell<Theme>,
    /// Where the mouse was, while it moves the picture.
    drag: Cell<Option<(i32, i32)>>,
    /// The mouse is moving the time of the video.
    is_seeking: Cell<bool>,
    /// The style and the place that it had before taking the whole screen.
    before: Cell<Option<(isize, Placement)>>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

fn register(name: &str, icon: usize) {
    const DOUBLE_CLICKS: u32 = 8;
    let name = wide(name);
    let class = Class {
        style: DOUBLE_CLICKS,
        procedure,
        extra: [0; 2],
        instance: 0,
        icon,
        // SAFETY: it is the number of one of the Windows ones.
        cursor: unsafe { LoadCursorW(0, cursor::ARROW) },
        background: 0,
        menu: null(),
        name: name.as_ptr(),
    };
    // SAFETY: the class and its name are valid during the call.
    unsafe { RegisterClassW(&class) };
}

/// Two mountains and the sun.
fn own_icon() -> usize {
    const SIDE: i32 = 32;
    let color = |at: i32| {
        let (x, y) = (at % SIDE, at / SIDE);
        let mountain = |top_x: i32, top_y: i32| (x - top_x).abs() <= y - top_y;
        if !(1..31).contains(&x) || !(4..28).contains(&y) {
            0
        } else if mountain(12, 13) {
            0xFF1B_5E4B
        } else if mountain(22, 17) {
            0xFF2F_8F6F
        } else if (x - 23).pow(2) + (y - 10).pow(2) <= 9 {
            0xFFFF_D35A
        } else {
            0xFF6C_B8F6
        }
    };
    icon(
        images(SIDE as usize, &[(0..SIDE * SIDE).map(color).collect()]),
        0,
    )
}

pub fn run(path: Option<&Path>) {
    crate::codec::start();
    start_controls();
    register(CLASS, own_icon());
    register(SCREEN, 0);
    let (width, height) = work_area();
    let size = ((width * 4 / 5).min(1200), (height * 17 / 20).min(860));
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let window = Window::create(CLASS, crate::title(), style, size, Window(0), 0);
    let screen = Window::create(SCREEN, "", ws::CHILD, (0, 0), window, 0);
    let app: &'static App = Box::leak(Box::new(App {
        window,
        screen,
        font: font("Segoe UI", 14),
        files: RefCell::default(),
        at: Cell::new(0),
        number: Cell::new(0),
        shown: RefCell::new(Shown::Nothing),
        loader: RefCell::new(None),
        is_old: Cell::new(false),
        is_waiting: Cell::new(false),
        is_paused: Cell::new(false),
        due: Cell::new(None),
        view: Cell::new(View::new((1, 1), (1, 1), false)),
        surface: RefCell::new(None),
        theme: Cell::new(Theme::read()),
        drag: Cell::new(None),
        is_seeking: Cell::new(false),
        before: Cell::new(None),
    }));
    APP.with(|cell| cell.set(app).ok());
    app.theme.get().apply(window);
    // SAFETY: it carries no pointers.
    unsafe { DragAcceptFiles(window.0, 1) };
    if let Some(path) = path {
        app.open(path);
    }
    window.show();
    window.focus();
    run_messages(|_| false);
}

unsafe extern "system" fn procedure(window: usize, message: u32, w: usize, l: isize) -> isize {
    let app = APP.with(|cell| cell.get().copied());
    let answer = app.and_then(|app| match Window(window) {
        own if own == app.window => app.handle(message, w, l),
        own if own == app.screen => app.handle_screen(message, w, l),
        _ => None,
    });
    answer.unwrap_or_else(|| {
        // SAFETY: it is what Windows does with what is not handled.
        unsafe { DefWindowProcW(window, message, w, l) }
    })
}

/// Where the mouse is, in a message.
fn point(l: isize) -> (i32, i32) {
    (l as i16 as i32, (l >> 16) as i16 as i32)
}

fn clock(milliseconds: i64) -> String {
    let seconds = milliseconds / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

impl App {
    // --- Files ---

    fn open(&self, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let (files, at) = folder::neighbors(&path);
        self.files.replace(files);
        self.at.set(at);
        self.load();
    }

    fn path(&self) -> Option<PathBuf> {
        self.files.borrow().get(self.at.get()).cloned()
    }

    /// Goes to another one of the folder, which is read again: there may be others now.
    fn go(&self, choose: impl FnOnce(usize, usize, bool) -> usize) {
        let Some(path) = self.path() else {
            return;
        };
        let (mut files, at) = folder::neighbors(&path);
        // If it has been deleted, the one that follows takes its place.
        let is_gone = files.len() > 1 && !path.exists();
        if is_gone {
            files.remove(at);
        }
        let new = choose(at, files.len(), is_gone);
        let is_same = files[new] == path;
        self.files.replace(files);
        self.at.set(new);
        if is_same {
            self.show_title();
        } else {
            self.load();
        }
    }

    fn previous(&self) {
        self.go(|at, count, _| (at + count - 1) % count);
    }

    fn next(&self) {
        self.go(|at, count, is_gone| (at + usize::from(!is_gone)) % count);
    }

    fn ask(&self) {
        let list = |kinds: &[&str]| {
            let all: Vec<_> = kinds.iter().map(|kind| format!("*.{kind}")).collect();
            all.join(";")
        };
        let (pictures, videos) = (list(&PICTURES), list(&VIDEOS));
        let names = either!(
            ["Imágenes y vídeos", "Todos los archivos"],
            ["Pictures and videos", "All files"]
        );
        let filter = format!("{}\0{pictures};{videos}\0{}\0*.*\0", names[0], names[1]);
        let title = either!("Abrir", "Open");
        if let Some(path) = self.window.ask_file(title, (&filter, ""), false) {
            self.open(Path::new(&path));
        }
    }

    /// Takes the first one of those dropped on the window.
    fn receive(&self, drop: usize) {
        let mut path = vec![0; 32768];
        // SAFETY: the text has the size that is given, and nobody uses the block afterwards.
        unsafe {
            DragQueryFileW(drop, 0, path.as_mut_ptr(), path.len() as u32);
            DragFinish(drop);
        }
        let path = ordenes::registry::until_null(&path);
        if !path.is_empty() {
            self.open(Path::new(&path));
        }
    }

    /// Opens the chosen one. Until it is ready, the previous picture is still seen.
    fn load(&self) {
        let Some(path) = self.path() else {
            return;
        };
        let number = self.number.get() + 1;
        self.number.set(number);
        self.stop_timers();
        self.loader.replace(None);
        self.is_paused.set(false);
        self.is_waiting.set(false);
        self.due.set(None);
        self.drag.set(None);
        self.is_seeking.set(false);
        let is_video = folder::kind(&path) == Some(Kind::Video);
        let was_video = matches!(*self.shown.borrow(), Shown::Video(_));
        if is_video || was_video {
            // It is closed without having it borrowed, since it waits for its threads.
            let old = self.shown.replace(Shown::Nothing);
            drop(old);
        }
        self.is_old.set(true);
        if is_video {
            self.load_video(&path, number);
        } else {
            set_visible(self.screen, false);
            self.is_waiting.set(true);
            let loader = Loader::start(path, self.window, WM_FRAME, number);
            self.loader.replace(Some(loader));
        }
        self.show_title();
    }

    fn load_video(&self, path: &Path, number: usize) {
        const OFTEN: u32 = 200;
        let video = Video::open(path, self.screen, self.window, WM_VIDEO, number);
        let Some(video) = video else {
            return self.fail();
        };
        video.set_back(self.theme.get().colors().back);
        self.shown.replace(Shown::Video(video));
        self.arrange();
        set_visible(self.screen, true);
        // SAFETY: the window is ours, and it receives the message.
        unsafe { SetTimer(self.window.0, BAR_TIMER, OFTEN, 0) };
        self.window.repaint();
    }

    fn fail(&self) {
        self.stop_timers();
        self.is_old.set(false);
        let old = self.shown.replace(Shown::Failed);
        drop(old);
        set_visible(self.screen, false);
        self.show_title();
        self.window.repaint();
    }

    fn stop_timers(&self) {
        // SAFETY: they carry no pointers.
        unsafe {
            KillTimer(self.window.0, FRAME_TIMER);
            KillTimer(self.window.0, BAR_TIMER);
        }
    }

    // --- What is seen ---

    /// The size of the place for the picture, without the bar of the videos.
    fn room(&self) -> (i32, i32) {
        let area = self.window.client();
        let bar = if self.has_bar() { BAR } else { 0 };
        (area.right, (area.bottom - bar).max(1))
    }

    fn has_bar(&self) -> bool {
        self.before.get().is_none() && matches!(*self.shown.borrow(), Shown::Video(_))
    }

    fn window_size(&self) -> (u32, u32) {
        let (width, height) = self.room();
        (width.max(1) as u32, height as u32)
    }

    /// Shows the next frame, if it is ready.
    fn advance(&self) {
        let next = match &*self.loader.borrow() {
            Some(loader) => loader.next(),
            None => return,
        };
        self.is_waiting.set(matches!(next, Next::NotYet));
        match next {
            Next::Frame(frame) => {
                let is_first = self.is_old.replace(false);
                if is_first {
                    self.view
                        .set(View::new(frame.picture.size(), self.window_size(), false));
                }
                self.shown.replace(Shown::Picture(frame.picture));
                // It says the zoom only if there is a picture.
                if is_first {
                    self.show_title();
                }
                let wait = frame
                    .milliseconds
                    .map(|time| Duration::from_millis(time.into()));
                self.schedule(wait);
                self.window.repaint();
            }
            // An animation that is broken in the middle stays as it was.
            Next::Failed if self.is_old.get() => self.fail(),
            _ => {}
        }
    }

    /// The next frame, counting from when this one should have been seen: the delays do not add up.
    fn schedule(&self, wait: Option<Duration>) {
        let Some(wait) = wait else {
            self.due.set(None);
            return;
        };
        let now = Instant::now();
        let due = self
            .due
            .get()
            .map_or(now + wait, |due| (due + wait).max(now));
        self.due.set(Some(due));
        self.start_timer();
    }

    fn start_timer(&self) {
        if let (Some(due), false) = (self.due.get(), self.is_paused.get()) {
            let left = due.saturating_duration_since(Instant::now()).as_millis() as u32;
            // SAFETY: the window is ours, and it receives the message.
            unsafe { SetTimer(self.window.0, FRAME_TIMER, left.max(1), 0) };
        }
    }

    fn toggle_pause(&self) {
        if let Shown::Video(video) = &*self.shown.borrow() {
            video.toggle();
        } else if self.due.get().is_some() {
            let is_paused = !self.is_paused.get();
            self.is_paused.set(is_paused);
            if is_paused {
                self.stop_timers();
            } else {
                self.due.set(Some(Instant::now()));
                self.start_timer();
            }
        }
        self.window.repaint();
    }

    fn with_video(&self, work: impl FnOnce(&Video)) {
        if let Shown::Video(video) = &*self.shown.borrow() {
            work(video);
        }
    }

    fn handle_video(&self, event: Event) {
        match event {
            Event::Ready => {
                let mut size = None;
                self.with_video(|video| size = video.size());
                if let Some(size) = size {
                    self.is_old.set(false);
                    self.view.set(View::new(size, self.window_size(), true));
                    self.show_view();
                }
            }
            Event::Failed => self.fail(),
            Event::Ended | Event::Other => {}
        }
        self.window.repaint();
    }

    fn show_title(&self) {
        let Some(path) = self.path() else {
            return self.window.set_text(crate::title());
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let (at, count) = (self.at.get() + 1, self.files.borrow().len());
        let is_seen = matches!(*self.shown.borrow(), Shown::Picture(_) | Shown::Video(_));
        let zoom = match is_seen && !self.is_old.get() {
            true => format!(" · {:.0} %", self.view.get().place().scale * 100.0),
            false => String::new(),
        };
        self.window
            .set_text(&format!("{name} · {at}/{count}{zoom}"));
    }

    fn change_view(&self, change: impl FnOnce(&mut View)) {
        if self.is_old.get() || matches!(*self.shown.borrow(), Shown::Nothing | Shown::Failed) {
            return;
        }
        let mut view = self.view.get();
        change(&mut view);
        self.view.set(view);
        self.show_view();
    }

    fn show_view(&self) {
        self.with_video(|video| video.show_part(self.view.get().seen()));
        self.show_title();
        self.window.repaint();
    }

    fn zoom(&self, at: (i32, i32), steps: f64) {
        self.change_view(|view| view.zoom(at, STEP.powf(steps)));
    }

    fn middle(&self) -> (i32, i32) {
        let (width, height) = self.room();
        (width / 2, height / 2)
    }

    /// Where the mouse is, or the middle if it is outside.
    fn pointer(&self) -> (i32, i32) {
        let (at, room) = (self.window.mouse(), self.room());
        match (0..room.0).contains(&at.x) && (0..room.1).contains(&at.y) {
            true => (at.x, at.y),
            false => self.middle(),
        }
    }

    fn arrange(&self) {
        let (right, bottom) = self.room();
        self.screen.place(Rect {
            left: 0,
            top: 0,
            right,
            bottom,
        });
        let mut view = self.view.get();
        view.resize(self.window_size());
        self.view.set(view);
        self.with_video(|video| video.show_part(view.seen()));
    }

    fn set_theme(&self, theme: Theme) {
        self.theme.set(theme);
        theme.apply(self.window);
        self.with_video(|video| video.set_back(theme.colors().back));
        self.window.repaint();
    }

    fn toggle_full_screen(&self) {
        const STYLE: i32 = -16;
        const FRAME: isize = 0x00CF_0000;
        const CHANGED: u32 = 0x20 | 0x200;
        const KEEP_PLACE: u32 = 1 | 2 | 4;
        // SAFETY: the structure is valid during the calls, with its size.
        unsafe {
            let own = self.window.0;
            if let Some((style, placement)) = self.before.take() {
                SetWindowLongPtrW(own, STYLE, style);
                SetWindowPlacement(own, &placement);
                SetWindowPos(own, 0, 0, 0, 0, 0, CHANGED | KEEP_PLACE);
            } else {
                let size = size_of::<Placement>() as u32;
                let mut placement = Placement {
                    size,
                    rest: [0; 10],
                };
                GetWindowPlacement(own, &mut placement);
                let style = GetWindowLongPtrW(own, STYLE);
                self.before.set(Some((style, placement)));
                SetWindowLongPtrW(own, STYLE, style & !FRAME);
                let (width, height) = (GetSystemMetrics(0), GetSystemMetrics(1));
                SetWindowPos(own, 0, 0, 0, width, height, CHANGED);
            }
        }
        self.arrange();
        self.show_title();
        self.window.repaint();
    }

    // --- Drawing ---

    fn paint(&self) {
        let area = self.window.client();
        let mut surface = self.surface.borrow_mut();
        if !surface
            .as_ref()
            .is_some_and(|old| (old.width, old.height) == (area.right, area.bottom))
        {
            *surface = Surface::new(area.right, area.bottom);
        }
        let colors = self.theme.get().colors();
        paint::paint(self.window, |canvas| {
            let Some(surface) = &mut *surface else {
                return;
            };
            surface.fill(area, colors.back);
            let message = match &mut *self.shown.borrow_mut() {
                Shown::Picture(picture) => {
                    let (width, place) = (surface.width as usize, self.view.get().place());
                    let tiles = [colors.back, colors.tile];
                    picture.draw(surface.pixels(), width, place, tiles);
                    None
                }
                Shown::Video(video) => {
                    if self.before.get().is_none() {
                        self.paint_bar(surface, video);
                    }
                    None
                }
                Shown::Failed => Some(either!(
                    "No se puede abrir este archivo",
                    "This file cannot be opened"
                )),
                Shown::Nothing if self.path().is_none() => Some(either!(
                    "Arrastra aquí una imagen, o pulsa Ctrl+O",
                    "Drop a picture here, or press Ctrl+O"
                )),
                Shown::Nothing => None,
            };
            if let Some(message) = message {
                const CENTER: u32 = 1;
                surface.text(message, area, self.font, colors.text, ONE_LINE | CENTER);
            }
            surface.show(canvas);
        });
    }

    /// The line of the time of the video, in the window.
    fn bar_line(&self) -> Rect {
        let area = self.window.client();
        let middle = area.bottom - BAR / 2;
        let right = (area.right - BAR_RIGHT).max(BAR_LEFT + 1);
        Rect {
            left: BAR_LEFT,
            top: middle - 2,
            right,
            bottom: middle + 2,
        }
    }

    fn paint_bar(&self, surface: &mut Surface, video: &Video) {
        let colors = self.theme.get().colors();
        let line = self.bar_line();
        let middle = line.top + 2;
        let bar = |left: i32, width: i32, half: i32| Rect {
            left,
            top: middle - half,
            right: left + width,
            bottom: middle + half,
        };
        if video.is_playing() {
            surface.fill(bar(17, 4, 7), colors.text);
            surface.fill(bar(25, 4, 7), colors.text);
        } else {
            for x in 0..14 {
                surface.fill(bar(17 + x, 1, (15 - x) / 2), colors.text);
            }
        }
        let (at, whole) = video.times();
        let part = if whole > 0 {
            at as f64 / whole as f64
        } else {
            0.0
        };
        let seen = ((line.right - line.left) as f64 * part) as i32;
        surface.fill(line, colors.line);
        surface.fill(
            Rect {
                right: line.left + seen,
                ..line
            },
            colors.accent,
        );
        surface.fill(bar(line.left + seen - 2, 4, 7), colors.accent);
        let area = Rect {
            left: line.right + 10,
            top: middle - BAR / 2,
            right: surface.width - 8,
            bottom: middle + BAR / 2,
        };
        let text = format!("{} / {}", clock(at), clock(whole));
        surface.text(&text, area, self.font, colors.text, ONE_LINE);
    }

    // --- Messages ---

    fn handle(&self, message: u32, w: usize, l: isize) -> Option<isize> {
        match message {
            paint::WM_PAINT => self.paint(),
            wm::ERASE => return Some(1),
            wm::SIZE => {
                self.arrange();
                self.show_title();
                self.window.repaint();
            }
            WM_MIN_MAX => {
                // SAFETY: it is a `MINMAXINFO`, whose fourth point is the smallest size.
                unsafe { (*(l as *mut [Point; 5]))[3] = Point { x: 360, y: 240 } };
            }
            WM_FRAME if w == self.number.get() && self.is_waiting.get() => self.advance(),
            WM_VIDEO if w == self.number.get() => self.handle_video(Event::read(l)),
            wm::TIMER if w == FRAME_TIMER => {
                // SAFETY: it carries no pointers.
                unsafe { KillTimer(self.window.0, FRAME_TIMER) };
                self.advance();
            }
            wm::TIMER if w == BAR_TIMER => {
                if self.has_bar() {
                    self.window.repaint();
                }
            }
            wm::KEY_DOWN => return self.press(w).then_some(0),
            wm::COMMAND => self.command(w as u16),
            wm::CONTEXT_MENU => self.show_menu(l),
            WM_MOUSE_WHEEL => {
                let steps = f64::from((w >> 16) as i16) / 120.0;
                self.zoom(self.pointer(), steps);
            }
            wm::LEFT_DOWN | WM_DOUBLE_CLICK | wm::MOUSE_MOVE | wm::LEFT_UP => {
                self.handle_mouse(message, point(l));
            }
            wm::CAPTURE_CHANGED => {
                self.drag.set(None);
                self.is_seeking.set(false);
            }
            WM_DROP_FILES => self.receive(w),
            WM_SETTING_CHANGE | WM_SYSTEM_COLORS => {
                let theme = Theme::read();
                // Applying it makes the system tell it again.
                if theme != self.theme.get() {
                    self.set_theme(theme);
                }
                return None;
            }
            wm::DESTROY => {
                self.loader.replace(None);
                let old = self.shown.replace(Shown::Nothing);
                drop(old);
                quit();
            }
            _ => return None,
        }
        Some(0)
    }

    /// The window of the videos is in the same corner, so the places of the mouse are the same.
    fn handle_screen(&self, message: u32, w: usize, l: isize) -> Option<isize> {
        match message {
            paint::WM_PAINT => {
                paint::paint(self.screen, |_| {});
                self.with_video(Video::draw);
                Some(0)
            }
            wm::ERASE => Some(1),
            wm::LEFT_DOWN | WM_DOUBLE_CLICK | wm::MOUSE_MOVE | wm::LEFT_UP => {
                self.handle(message, w, l)
            }
            _ => None,
        }
    }

    fn handle_mouse(&self, message: u32, (x, y): (i32, i32)) {
        let is_bar = self.has_bar() && y >= self.room().1;
        match message {
            wm::LEFT_DOWN | WM_DOUBLE_CLICK if is_bar => {
                if x < BAR_LEFT - 6 {
                    self.toggle_pause();
                } else {
                    self.window.capture();
                    self.is_seeking.set(true);
                    self.seek(x);
                }
            }
            WM_DOUBLE_CLICK => self.toggle_full_screen(),
            wm::LEFT_DOWN if self.view.get().can_move() => {
                self.window.capture();
                self.drag.set(Some((x, y)));
            }
            wm::MOUSE_MOVE if self.is_seeking.get() => self.seek(x),
            wm::MOUSE_MOVE => {
                if let Some(old) = self.drag.get() {
                    self.drag.set(Some((x, y)));
                    self.change_view(|view| view.move_by(x - old.0, y - old.1));
                }
            }
            wm::LEFT_UP => release_mouse(),
            _ => {}
        }
    }

    fn seek(&self, x: i32) {
        let line = self.bar_line();
        let part = f64::from(x - line.left) / f64::from(line.right - line.left);
        self.with_video(|video| video.go_to(part));
        self.window.repaint();
    }

    /// Whether the key does something.
    fn press(&self, pressed: usize) -> bool {
        const VOLUME: f32 = 0.05;
        let has_control = is_pressed(key::CONTROL);
        match pressed {
            key::O if has_control => self.ask(),
            key::LEFT => self.previous(),
            key::RIGHT => self.next(),
            key::HOME => self.go(|_, _, _| 0),
            key::END => self.go(|_, count, _| count - 1),
            key::UP => self.with_video(|video| video.change_volume(VOLUME)),
            key::DOWN => self.with_video(|video| video.change_volume(-VOLUME)),
            key::SPACE => self.toggle_pause(),
            key::M => self.command(id::SOUND),
            key::T => self.command(id::THEME),
            key::ADD | key::PLUS => self.zoom(self.middle(), 1.0),
            key::SUBTRACT | key::MINUS => self.zoom(self.middle(), -1.0),
            key::ZERO | key::NUMBER_ZERO => self.command(id::WHOLE),
            key::ONE | key::NUMBER_ONE => self.command(id::ACTUAL),
            key::F11 | key::ENTER => self.toggle_full_screen(),
            key::ESCAPE if self.before.get().is_some() => self.toggle_full_screen(),
            key::ESCAPE => self.window.close(),
            _ => return false,
        }
        true
    }

    fn command(&self, id: u16) {
        match id {
            id::OPEN => self.ask(),
            id::PREVIOUS => self.previous(),
            id::NEXT => self.next(),
            id::WHOLE => self.change_view(View::show_whole),
            id::ACTUAL => self.change_view(|view| view.show_actual(self.pointer())),
            id::FULL_SCREEN => self.toggle_full_screen(),
            id::THEME => self.set_theme(Theme::choose(Some(!self.theme.get().is_dark))),
            id::SYSTEM_THEME => self.set_theme(Theme::choose(None)),
            id::PAUSE => self.toggle_pause(),
            id::SOUND => self.with_video(Video::toggle_sound),
            id::EXIT => self.window.close(),
            _ => {}
        }
    }

    fn show_menu(&self, l: isize) {
        use Entry::{Command, Line};
        let is_video = matches!(*self.shown.borrow(), Shown::Video(_));
        let mut entries = vec![
            Command(either!("&Abrir…\tCtrl+O", "&Open…\tCtrl+O"), id::OPEN),
            Line,
        ];
        if self.path().is_some() {
            entries.extend([
                Command(
                    either!("A&nterior\tIzquierda", "&Previous\tLeft"),
                    id::PREVIOUS,
                ),
                Command(either!("&Siguiente\tDerecha", "&Next\tRight"), id::NEXT),
                Line,
            ]);
        }
        if is_video || self.due.get().is_some() {
            let pause = either!("&Pausa\tEspacio", "Pa&use\tSpace");
            entries.push(Command(pause, id::PAUSE));
            if is_video {
                entries.push(Command(either!("Si&lencio\tM", "&Mute\tM"), id::SOUND));
            }
            entries.push(Line);
        }
        let theme = self.theme.get();
        entries.extend([
            Command(either!("&Entera\t0", "&Whole picture\t0"), id::WHOLE),
            Command(either!("&Tamaño real\t1", "&Actual size\t1"), id::ACTUAL),
            Command(
                either!("Pantalla &completa\tF11", "&Full screen\tF11"),
                id::FULL_SCREEN,
            ),
            Line,
            Command(
                match theme.is_dark {
                    true => either!("&Modo claro\tT", "&Light mode\tT"),
                    false => either!("&Modo oscuro\tT", "&Dark mode\tT"),
                },
                id::THEME,
            ),
        ]);
        if theme.own.is_some() {
            let system = either!("Modo del s&istema", "&System mode");
            entries.push(Command(system, id::SYSTEM_THEME));
        }
        entries.extend([
            Line,
            Command(either!("Sali&r\tEsc", "E&xit\tEsc"), id::EXIT),
        ]);
        // From the keyboard it comes without a place.
        let at = match l {
            -1 => mouse(),
            _ => {
                let (x, y) = point(l);
                Point { x, y }
            }
        };
        pop_up(self.window, &entries, at, None);
    }
}
