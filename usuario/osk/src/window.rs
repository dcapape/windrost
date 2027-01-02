//! The window. It is always above and never takes the focus, and around its rounded border what is
//! behind is seen.

use crate::system::{self, Colors, Layout, NONE};
use ordenes::language::is_english;
use ordenes::line::wide;
use osk::draw::{self, Fonts, View};
use osk::keys::Keys;
use osk::layout::{Board, What};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use ttf_parser::Face;

const CLASS: &str = "OSKMainClass";
/// What is asked for when something outside has changed.
const CHANGED: u32 = 0x8001;
const REPEATING: usize = 1;
/// The letters of the system and, for what they do not have, others.
const FONTS: [&str; 4] = ["segoeui.ttf", "arial.ttf", "seguisym.ttf", "times.ttf"];

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Point {
    x: i32,
    y: i32,
}

/// `MSG`.
#[repr(C)]
#[derive(Default)]
struct Message {
    window: usize,
    message: u32,
    w: usize,
    l: isize,
    time: u32,
    point: Point,
}

/// `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(usize, u32, usize, isize) -> isize,
    extra: [i32; 2],
    instance: usize,
    icon: usize,
    cursor: usize,
    background: usize,
    menu: *const u16,
    name: *const u16,
}

/// `TRACKMOUSEEVENT`.
#[repr(C)]
struct Track {
    size: u32,
    flags: u32,
    window: usize,
    time: u32,
}

/// `BITMAPINFOHEADER`.
#[repr(C)]
struct Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    depth: u16,
    rest: [u32; 6],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn LoadCursorW(module: usize, name: usize) -> usize;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: usize,
        menu: usize,
        instance: usize,
        parameter: usize,
    ) -> usize;
    fn DefWindowProcW(window: usize, message: u32, w: usize, l: isize) -> isize;
    fn PostMessageW(window: usize, message: u32, w: usize, l: isize) -> i32;
    fn PostQuitMessage(code: i32);
    fn GetMessageW(message: *mut Message, window: usize, first: u32, last: u32) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn DestroyWindow(window: usize) -> i32;
    fn ShowWindow(window: usize, how: i32) -> i32;
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn SetWindowPos(
        window: usize,
        after: isize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    fn UpdateLayeredWindow(
        window: usize,
        screen: usize,
        place: *const Point,
        size: *const Point,
        source: usize,
        from: *const Point,
        key: u32,
        blend: *const [u8; 4],
        flags: u32,
    ) -> i32;
    fn SetCapture(window: usize) -> usize;
    fn ReleaseCapture() -> i32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn SetTimer(window: usize, id: usize, milliseconds: u32, procedure: usize) -> usize;
    fn KillTimer(window: usize, id: usize) -> i32;
    fn TrackMouseEvent(track: *mut Track) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: usize) -> usize;
    fn CreateDIBSection(
        context: usize,
        header: *const Header,
        usage: u32,
        bits: *mut *mut u8,
        section: usize,
        offset: u32,
    ) -> usize;
    fn SelectObject(context: usize, object: usize) -> usize;
    fn DeleteObject(object: usize) -> i32;
    fn DeleteDC(context: usize) -> i32;
}

/// What part of the screen each size takes.
const SIZES: [f32; 3] = [0.72, 1.0, 0.5];

struct Keyboard {
    window: usize,
    board: Board,
    keys: Keys,
    fonts: Fonts<'static>,
    layout: Layout,
    colors: Colors,
    place: Point,
    /// Which of `SIZES`.
    size: usize,
    has_caps: bool,
    has_functions: bool,
    pressed: Option<usize>,
    hot: Option<usize>,
    /// Where the pointer was, and the window, when it started to be moved.
    moving: Option<(Point, Point)>,
    is_followed: bool,
    start: Instant,
}

thread_local! {
    static KEYBOARD: RefCell<Option<Keyboard>> = const { RefCell::new(None) };
}

fn fonts() -> Fonts<'static> {
    // Not where a variable says: whoever opens it may have fewer rights.
    let open = |name: &&str| {
        let data = std::fs::read(format!(r"C:\Windows\Fonts\{name}")).ok()?;
        // They last as long as the program.
        Face::parse(Vec::leak(data), 0).ok()
    };
    Fonts(FONTS.iter().filter_map(open).collect())
}

/// The keyboard of that size, for the screen that there is.
fn board(size: usize, has_functions: bool) -> Board {
    let [left, top, right, bottom] = system::work_area();
    let (width, height) = ((right - left) as f32, (bottom - top) as f32);
    Board::new(width * SIZES[size], height * 0.52, has_functions)
}

/// In the middle, at the bottom.
fn usual_place(board: &Board) -> Point {
    let [left, _, right, bottom] = system::work_area();
    Point {
        x: left + (right - left - board.width as i32) / 2,
        y: bottom - board.height as i32,
    }
}

impl Keyboard {
    fn paint(&self) {
        let view = View {
            board: &self.board,
            keys: &self.keys,
            letters: &self.layout,
            pressed: self.pressed,
            hot: self.hot,
            has_caps: self.has_caps,
            has_functions: self.has_functions,
            is_dark: self.colors.is_dark,
            is_english: is_english(),
            accent: self.colors.accent,
        };
        if let Some(picture) = draw::paint(&view, &self.fonts) {
            show(self.window, self.place, &picture);
        }
    }

    fn press(&mut self, x: f32, y: f32) {
        let Some(number) = self.board.at(x, y) else {
            if self.board.is_handle(x, y) {
                self.moving = Some((cursor(), self.place));
            }
            return;
        };
        let what = self.board.keys[number].what;
        let now = self.start.elapsed().as_millis() as u64;
        self.pressed = Some(number);
        let strokes = self.keys.press(what, now);
        if !strokes.is_empty() {
            system::strike(&strokes);
        }
        if self.keys.repeat().is_some() {
            self.wait(system::repetition()[0]);
        }
    }

    fn release(&mut self, x: f32, y: f32) {
        self.stop_waiting();
        self.moving = None;
        let strokes = self.keys.release();
        if !strokes.is_empty() {
            system::strike(&strokes);
        }
        let Some(number) = self.pressed.take() else {
            return;
        };
        // Those of the keyboard itself, only if the finger is still there.
        if self.board.at(x, y) != Some(number) {
            return;
        }
        match self.board.keys[number].what {
            What::Functions => {
                self.has_functions = !self.has_functions;
                self.board = board(self.size, self.has_functions);
            }
            What::Size => {
                self.size = (self.size + 1) % SIZES.len();
                self.board = board(self.size, self.has_functions);
                self.place = usual_place(&self.board);
            }
            What::Language => Layout::next(),
            // SAFETY: the window is ours.
            What::Close => unsafe {
                PostMessageW(self.window, wm::CLOSE, 0, 0);
            },
            _ => {}
        }
    }

    fn wait(&self, milliseconds: u32) {
        // SAFETY: the window is ours, and there is no function.
        unsafe { SetTimer(self.window, REPEATING, milliseconds, 0) };
    }

    fn stop_waiting(&self) {
        // SAFETY: the same.
        unsafe { KillTimer(self.window, REPEATING) };
    }

    /// The key is still held.
    fn repeat(&self) {
        match self.keys.repeat() {
            Some(stroke) => {
                system::strike(&[stroke]);
                self.wait(system::repetition()[1]);
            }
            None => self.stop_waiting(),
        }
    }

    /// Returns whether it has to be drawn again.
    fn follow(&mut self, x: f32, y: f32) -> bool {
        if let Some((from, place)) = self.moving {
            let now = cursor();
            self.place = Point {
                x: place.x + now.x - from.x,
                y: place.y + now.y - from.y,
            };
            const ONLY_MOVE: u32 = 0x1 | 0x4 | 0x10;
            let Point { x, y } = self.place;
            // SAFETY: the window is ours.
            unsafe { SetWindowPos(self.window, 0, x, y, 0, 0, ONLY_MOVE) };
            return false;
        }
        if !self.is_followed {
            const LEAVE: u32 = 2;
            let mut track = Track {
                size: size_of::<Track>() as u32,
                flags: LEAVE,
                window: self.window,
                time: 0,
            };
            // SAFETY: it is the structure that it asks for.
            self.is_followed = unsafe { TrackMouseEvent(&mut track) } != 0;
        }
        let hot = self.board.at(x, y);
        std::mem::replace(&mut self.hot, hot) != hot
    }

    /// Returns whether something outside is no longer as it was.
    fn look(&mut self, has_caps: bool) -> bool {
        let (layout, colors) = (Layout::now(), Colors::now());
        let before = (self.layout, self.colors, self.has_caps);
        (self.layout, self.colors, self.has_caps) = (layout, colors, has_caps);
        before != (layout, colors, has_caps)
    }

    /// The screen is another one, or the taskbar has changed.
    fn fit(&mut self) {
        let before = (self.board.width, self.board.height);
        let usual = usual_place(&self.board);
        let new = board(self.size, self.has_functions);
        let is_same = before == (new.width, new.height);
        self.board = new;
        let [left, top, right, bottom] = system::work_area();
        let is_inside =
            (left..right).contains(&self.place.x) && (top..bottom).contains(&self.place.y);
        if !is_same || !is_inside || (usual.x, usual.y) == (self.place.x, self.place.y) {
            self.place = usual_place(&self.board);
        }
    }
}

fn cursor() -> Point {
    let mut point = Point::default();
    // SAFETY: it is valid during the call.
    unsafe { GetCursorPos(&mut point) };
    point
}

/// Puts the picture, with what each pixel lets through, and the window where it goes.
fn show(window: usize, place: Point, picture: &Pixmap) {
    const BY_PIXEL: [u8; 4] = [0, 0, 255, 1];
    const WITH_ALPHA: u32 = 2;
    let size = Point {
        x: picture.width() as i32,
        y: picture.height() as i32,
    };
    let header = Header {
        size: size_of::<Header>() as u32,
        width: size.x,
        height: -size.y,
        planes: 1,
        depth: 32,
        rest: [0; 6],
    };
    let mut bits = null_mut();
    // SAFETY: the bitmap is as large as the picture, and all of it is released here.
    unsafe {
        let context = CreateCompatibleDC(0);
        let bitmap = CreateDIBSection(context, &header, 0, &mut bits, 0, 0);
        if !bits.is_null() {
            let data = picture.data();
            let target = std::slice::from_raw_parts_mut(bits, data.len());
            let all = target.as_chunks_mut().0.iter_mut();
            for (to, [red, green, blue, alpha]) in all.zip(data.as_chunks().0) {
                // The blue goes first.
                *to = [*blue, *green, *red, *alpha];
            }
            let old = SelectObject(context, bitmap);
            let from = Point::default();
            UpdateLayeredWindow(
                window, 0, &place, &size, context, &from, 0, &BY_PIXEL, WITH_ALPHA,
            );
            SelectObject(context, old);
            DeleteObject(bitmap);
        }
        DeleteDC(context);
    }
}

mod wm {
    pub const DESTROY: u32 = 0x02;
    pub const CLOSE: u32 = 0x10;
    pub const SETTING_CHANGE: u32 = 0x1A;
    pub const MOUSE_ACTIVATE: u32 = 0x21;
    pub const DISPLAY_CHANGE: u32 = 0x7E;
    pub const TIMER: u32 = 0x113;
    pub const MOUSE_MOVE: u32 = 0x200;
    pub const LEFT_DOWN: u32 = 0x201;
    pub const LEFT_UP: u32 = 0x202;
    pub const LEFT_DOUBLE: u32 = 0x203;
    pub const CAPTURE_CHANGED: u32 = 0x215;
    pub const MOUSE_LEAVE: u32 = 0x2A3;
    /// What whoever reads the fingers asks: `WM_TABLET_QUERYSYSTEMGESTURESTATUS`.
    pub const ABOUT_GESTURES: u32 = 0x2CC;
}

unsafe extern "system" fn procedure(window: usize, message: u32, w: usize, l: isize) -> isize {
    const NO_ACTIVATE: isize = 3;
    /// No right button by holding, and no drawings where the finger is: each one is a key.
    const NO_GESTURES: isize = 0x0001 | 0x0008 | 0x0010 | 0x1_0000;
    match message {
        wm::MOUSE_ACTIVATE => return NO_ACTIVATE,
        wm::ABOUT_GESTURES => return NO_GESTURES,
        wm::DESTROY => {
            // SAFETY: it carries no pointers.
            unsafe { PostQuitMessage(0) };
            return 0;
        }
        _ => {}
    }
    let (x, y) = (f32::from(l as i16), f32::from((l >> 16) as i16));
    let is_done = KEYBOARD.with(|keyboard| {
        // Some of the calls send messages to the window itself: those are of no interest.
        let Ok(mut keyboard) = keyboard.try_borrow_mut() else {
            return false;
        };
        let Some(keyboard) = keyboard.as_mut() else {
            return false;
        };
        let mut is_changed = true;
        match message {
            wm::LEFT_DOWN | wm::LEFT_DOUBLE => {
                // SAFETY: the window is ours.
                unsafe { SetCapture(window) };
                keyboard.press(x, y);
            }
            wm::LEFT_UP => {
                // SAFETY: it carries nothing.
                unsafe { ReleaseCapture() };
                keyboard.release(x, y);
            }
            // Someone else has taken the mouse: nothing can stay pressed.
            wm::CAPTURE_CHANGED if keyboard.pressed.is_some() => keyboard.release(-1.0, -1.0),
            wm::MOUSE_MOVE => is_changed = keyboard.follow(x, y),
            wm::MOUSE_LEAVE => {
                keyboard.is_followed = false;
                keyboard.hot = None;
            }
            wm::TIMER if w == REPEATING => {
                keyboard.repeat();
                is_changed = false;
            }
            CHANGED => is_changed = keyboard.look(w != 0),
            wm::SETTING_CHANGE | wm::DISPLAY_CHANGE => keyboard.fit(),
            _ => return false,
        }
        if is_changed {
            keyboard.paint();
        }
        true
    });
    match is_done {
        true => 0,
        // SAFETY: it is what arrived.
        false => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

static IS_OPEN: AtomicBool = AtomicBool::new(true);

/// From a thread without windows, which sees the locks of the whole system.
fn watch(window: usize) {
    while IS_OPEN.load(Relaxed) {
        // SAFETY: if the window is no longer there, it only fails.
        unsafe { PostMessageW(window, CHANGED, system::has_caps().into(), 0) };
        thread::sleep(Duration::from_millis(250));
    }
}

/// Returns whether it could be opened.
pub fn run() -> bool {
    const TOPMOST: u32 = 0x8;
    const TOOL: u32 = 0x80;
    const LAYERED: u32 = 0x8_0000;
    const NO_ACTIVATE: u32 = 0x800_0000;
    const POPUP: u32 = 0x8000_0000;
    const SHOW_NO_ACTIVATE: i32 = 4;
    const ARROW: usize = 32512;
    let class = wide(CLASS);
    let title = wide(ordenes::either!(
        "Teclado en pantalla",
        "On-Screen Keyboard"
    ));
    // SAFETY: the texts end in a null and live until the end.
    unsafe {
        let other = FindWindowW(class.as_ptr(), null());
        if other != 0 {
            return PostMessageW(other, wm::CLOSE, 0, 0) != 0;
        }
        RegisterClassW(&Class {
            style: 0,
            procedure,
            extra: [0; 2],
            instance: 0,
            icon: 0,
            cursor: LoadCursorW(0, ARROW),
            background: 0,
            menu: NONE,
            name: class.as_ptr(),
        });
        let board = board(0, false);
        let place = usual_place(&board);
        let window = CreateWindowExW(
            TOPMOST | TOOL | LAYERED | NO_ACTIVATE,
            class.as_ptr(),
            title.as_ptr(),
            POPUP,
            place.x,
            place.y,
            board.width as i32,
            board.height as i32,
            0,
            0,
            0,
            0,
        );
        if window == 0 {
            return false;
        }
        let keyboard = Keyboard {
            window,
            board,
            keys: Keys::default(),
            fonts: fonts(),
            layout: Layout::now(),
            colors: Colors::now(),
            place,
            size: 0,
            has_caps: false,
            has_functions: false,
            pressed: None,
            hot: None,
            moving: None,
            is_followed: false,
            start: Instant::now(),
        };
        keyboard.paint();
        KEYBOARD.set(Some(keyboard));
        ShowWindow(window, SHOW_NO_ACTIVATE);
        thread::spawn(move || watch(window));
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            DispatchMessageW(&message);
        }
        IS_OPEN.store(false, Relaxed);
        // It may have been closed with a key pressed.
        if let Some(mut keyboard) = KEYBOARD.take() {
            system::strike(&keyboard.keys.release());
        }
        DestroyWindow(window);
    }
    true
}
