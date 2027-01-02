//! The window: the image, and a bar with the buttons below.

use crate::native::*;
use crate::paint::{self, ONE_LINE, set_enabled, set_visible};
use crate::photo;
use crate::view::{self, Status};
use ordenes::either;
use ordenes::registry::wide;
use std::cell::{OnceCell, RefCell};
use std::ptr::null;

const CLASS: &str = "WindrostCamera";
/// How high the bar is.
const BAR: i32 = 64;
const MARGIN: i32 = 16;

mod id {
    pub const PHOTO: u16 = 1000;
    pub const CHANGE: u16 = 1001;
    pub const FOLDER: u16 = 1002;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> usize;
    fn SetStretchBltMode(context: usize, mode: i32) -> i32;
    fn StretchDIBits(
        context: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source_x: i32,
        source_y: i32,
        source_width: i32,
        source_height: i32,
        points: *const u32,
        header: *const BitmapHeader,
        usage: u32,
        operation: u32,
    ) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FillRect(context: usize, area: *const Rect, brush: usize) -> i32;
    fn InvalidateRect(window: usize, area: *const Rect, erase: i32) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        window: usize,
        verb: *const u16,
        file: *const u16,
        arguments: *const u16,
        folder: *const u16,
        show: i32,
    ) -> isize;
}

struct App {
    window: Window,
    photo: Window,
    change: Window,
    folder: Window,
    font: usize,
    black: usize,
    /// What has happened with the last photo.
    notice: RefCell<String>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

/// A camera, white on a blue square.
fn own_icon() -> usize {
    const SIDE: i32 = 32;
    const BLUE: u32 = 0xFF00_5FB8;
    const WHITE: u32 = 0xFFFF_FFFF;
    let point = |x: i32, y: i32| {
        let far = (2 * x - 31).pow(2) + (2 * y - 35).pow(2);
        let is_body = (4..28).contains(&x) && (10..26).contains(&y);
        let is_top = (11..21).contains(&x) && (7..10).contains(&y);
        let is_ring = (64..=144).contains(&far);
        if (is_body || is_top) && !is_ring {
            WHITE
        } else {
            BLUE
        }
    };
    let all = (0..SIDE * SIDE).map(|at| point(at % SIDE, at / SIDE));
    icon(images(SIDE as usize, &[all.collect()]), 0)
}

pub fn run() {
    start_controls();
    let name = wide(CLASS);
    let class = Class {
        // All of it again when its size changes.
        style: 3,
        procedure,
        extra: [0; 2],
        instance: 0,
        icon: own_icon(),
        // SAFETY: it is the number of one of the Windows ones.
        cursor: unsafe { LoadCursorW(0, cursor::ARROW) },
        background: 0,
        menu: null(),
        name: name.as_ptr(),
    };
    // SAFETY: the class and its name are valid during the call.
    unsafe { RegisterClassW(&class) };
    let (width, height) = work_area();
    let size = ((width * 19 / 20).min(960), (height * 19 / 20).min(660));
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let window = Window::create(CLASS, crate::title(), style, size, Window(0), 0);
    let font = font("Segoe UI", 15);
    let button = |text: &str, id: u16| {
        let style = ws::CHILD | ws::VISIBLE | ws::TAB_STOP;
        let own = Window::create("Button", text, style, (0, 0), window, id.into());
        own.send(wm::SET_FONT, font, 1);
        own
    };
    let app: &'static App = Box::leak(Box::new(App {
        window,
        photo: button(either!("Hacer una foto", "Take a photo"), id::PHOTO),
        change: button(either!("Otra cámara", "Other camera"), id::CHANGE),
        folder: button(either!("Ver las fotos", "See the photos"), id::FOLDER),
        font,
        // SAFETY: it carries no pointers.
        black: unsafe { CreateSolidBrush(0) },
        notice: RefCell::default(),
    }));
    APP.with(|cell| cell.set(app).ok());
    app.arrange();
    window.show();
    app.photo.focus();
    view::start(window);
    run_messages(|message| app.shortcut(message));
}

unsafe extern "system" fn procedure(window: usize, message: u32, w: usize, l: isize) -> isize {
    let app = APP.with(|cell| cell.get().copied());
    let app = app.filter(|app| app.window == Window(window));
    if let Some(answer) = app.and_then(|app| app.handle(message, w)) {
        return answer;
    }
    if message == wm::DESTROY && app.is_some() {
        quit();
        return 0;
    }
    // SAFETY: it is what Windows does with what is not handled.
    unsafe { DefWindowProcW(window, message, w, l) }
}

impl App {
    fn handle(&self, message: u32, w: usize) -> Option<isize> {
        const MINIMIZED: usize = 1;
        match message {
            wm::SIZE => {
                // Nobody sees it: the camera turns its light off.
                view::want(w != MINIMIZED);
                if w != MINIMIZED {
                    self.arrange();
                }
            }
            wm::ERASE => return Some(1),
            paint::WM_PAINT => self.paint(),
            view::CHANGED if w != 0 => {
                let image = self.image();
                // SAFETY: the area is there during the call.
                unsafe { InvalidateRect(self.window.0, &image, 0) };
            }
            view::CHANGED => self.arrange(),
            wm::COMMAND => match w as u16 {
                id::PHOTO => self.take(),
                id::CHANGE => {
                    self.notice.take();
                    view::change();
                }
                id::FOLDER => self.open_folder(),
                _ => return None,
            },
            _ => return None,
        }
        Some(0)
    }

    fn shortcut(&self, message: &Message) -> bool {
        const TAB: usize = 0x09;
        const ENTER: usize = 0x0D;
        if message.message != wm::KEY_DOWN {
            return false;
        }
        match message.w {
            ENTER => self.window.post(wm::COMMAND, self.focused().into(), 0),
            TAB => {
                let all = [self.photo, self.change, self.folder];
                let shown = all.iter().enumerate();
                let can = |one: &Window| one.client().right > 0;
                let now = all.iter().position(|one| *one == Window::focused());
                let start = now.map_or(0, |now| now + 1);
                let next = shown
                    .cycle()
                    .skip(start)
                    .take(all.len())
                    .find(|(at, one)| can(one) && (*at != 1 || view::count() > 1));
                if let Some((_, next)) = next {
                    next.focus();
                }
            }
            _ => return false,
        }
        true
    }

    fn focused(&self) -> u16 {
        match Window::focused() {
            one if one == self.change => id::CHANGE,
            one if one == self.folder => id::FOLDER,
            _ => id::PHOTO,
        }
    }

    fn image(&self) -> Rect {
        let all = self.window.client();
        Rect {
            bottom: (all.bottom - BAR).max(0),
            ..all
        }
    }

    fn arrange(&self) {
        let all = self.window.client();
        let top = all.bottom - BAR + 16;
        let place = |own: Window, left: i32, right: i32| {
            own.place(Rect {
                left,
                top,
                right,
                bottom: top + 32,
            });
        };
        let middle = all.right / 2;
        place(self.photo, middle - 80, middle + 80);
        let right = all.right - MARGIN;
        place(self.folder, right - 130, right);
        place(self.change, right - 260, right - 138);
        set_visible(self.change, view::count() > 1);
        let can = matches!(view::status(), Status::Showing(_));
        set_enabled(self.photo, can);
        self.window.repaint();
    }

    fn text(&self) -> String {
        match view::status() {
            Status::Looking => either!("Buscando la cámara…", "Looking for the camera…").into(),
            Status::None => either!(
                "No hay ninguna cámara, o todavía no tiene su controlador",
                "There is no camera, or it does not have its driver yet"
            )
            .into(),
            Status::Failed(name) => either!(
                format!("«{name}» no da imágenes: puede que la use otro programa"),
                format!("“{name}” gives no images: another program may be using it")
            ),
            Status::Showing(_) | Status::Resting => String::new(),
        }
    }

    fn paint(&self) {
        let all = self.window.client();
        let image = self.image();
        paint::paint(self.window, |canvas| {
            let fill = |left, top, right, bottom| {
                let area = Rect {
                    left,
                    top,
                    right,
                    bottom,
                };
                // SAFETY: the area is there during the call.
                unsafe { FillRect(canvas.0, &area, self.black) };
            };
            let (width, height) = (image.right, image.bottom);
            let is_shown = width > 0 && height > 0;
            let shown = view::with_picture(|picture| {
                let (own_width, own_height) = (picture.width as i32, picture.height as i32);
                // As large as it fits, without changing its shape.
                let wide = (width * own_height).min(height * own_width);
                let (w, h) = (wide / own_height, wide / own_width);
                let (x, y) = ((width - w) / 2, (height - h) / 2);
                let header = BitmapHeader::new(own_width, own_height);
                if is_shown {
                    const SMOOTH: i32 = 4;
                    const COPY: u32 = 0x00CC_0020;
                    // SAFETY: the image has all its points.
                    unsafe {
                        SetStretchBltMode(canvas.0, SMOOTH);
                        let points = picture.points.as_ptr();
                        StretchDIBits(
                            canvas.0, x, y, w, h, 0, 0, own_width, own_height, points, &header, 0,
                            COPY,
                        );
                    }
                }
                (x, y, x + w, y + h)
            });
            match shown {
                Some((left, top, right, bottom)) => {
                    fill(0, 0, width, top);
                    fill(0, bottom, width, height);
                    fill(0, top, left, bottom);
                    fill(right, top, width, bottom);
                }
                None => {
                    fill(0, 0, width, height);
                    const CENTER: u32 = 1;
                    let white = paint::Color::fixed(0xFF_FFFF);
                    canvas.text(&self.text(), image, self.font, white, ONE_LINE | CENTER);
                }
            }
            let bar = Rect { top: height, ..all };
            fill_bar(canvas.0, bar);
            let text = match (&*self.notice.borrow(), view::status()) {
                (notice, _) if !notice.is_empty() => notice.clone(),
                (_, Status::Showing(name)) => name,
                _ => String::new(),
            };
            let place = Rect {
                left: MARGIN,
                right: all.right / 2 - 96,
                ..bar
            };
            canvas.text(&text, place, self.font, paint::BLACK, ONE_LINE);
        });
    }

    fn take(&self) {
        let Some(picture) = view::with_picture(|picture| picture.clone()) else {
            return;
        };
        let path = photo::save(&picture);
        let name = path.as_ref().and_then(|path| path.file_name());
        let notice = match name {
            Some(name) => {
                let name = name.to_string_lossy();
                either!(format!("Guardada: {name}"), format!("Saved: {name}"))
            }
            None => either!(
                "No se ha podido guardar la foto",
                "The photo could not be saved"
            )
            .into(),
        };
        self.notice.replace(notice);
        self.window.repaint();
    }

    fn open_folder(&self) {
        let _ = std::fs::create_dir_all(photo::folder());
        let path = wide(&photo::folder().to_string_lossy());
        // SAFETY: the text ends in a null.
        unsafe { ShellExecuteW(self.window.0, null(), path.as_ptr(), null(), null(), 1) };
    }
}

fn fill_bar(context: usize, area: Rect) {
    fill(context, area, FACE);
}
