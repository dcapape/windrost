//! The window: the families on the left and, on the right, the chosen one with its three pages.

use crate::CLASS;
use crate::buffer::{self, Buffer, area, color};
use crate::details::Details;
use crate::folder::FOLDER;
use crate::font::Font;
use crate::grid::{Grid, Step};
use crate::install::{self, Outcome};
use crate::library::{self, Family};
use crate::list;
use crate::native::*;
use crate::paint::{self, ONE_LINE, set_visible};
use crate::sample::{self, Page};
use crate::scroll::{Scroll, WM_MOUSE_WHEEL, WM_VSCROLL};
use ordenes::either;
use ordenes::registry::wide;
use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::null;
use std::rc::Rc;

mod id {
    pub const OPEN: u16 = 1000;
    pub const INSTALL: u16 = 1001;
    pub const REMOVE: u16 = 1002;
    pub const FOLDER: u16 = 1003;
    pub const EXIT: u16 = 1004;
    pub const COPY: u16 = 1010;
    pub const FIND: u16 = 1011;
    pub const LARGER: u16 = 1020;
    pub const SMALLER: u16 = 1021;
    pub const USUAL_SIZE: u16 = 1022;
    pub const REFRESH: u16 = 1023;
    pub const USUAL_TEXT: u16 = 1024;
    pub const ABOUT: u16 = 1030;
    /// Plus the place in `PAGES`.
    pub const PAGE: u16 = 1040;
    pub const SEARCH: u16 = 1050;
    pub const TEXT: u16 = 1051;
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
                Command(said::<E>("&Abrir…\tCtrl+O", "&Open…\tCtrl+O"), id::OPEN),
                Command(
                    said::<E>("&Instalar en el sistema…", "&Install in the system…"),
                    id::INSTALL,
                ),
                Command(
                    said::<E>("&Quitar del sistema…", "&Remove from the system…"),
                    id::REMOVE,
                ),
                Line,
                Command(
                    said::<E>("Abrir la &carpeta de las fuentes", "Open the fonts &folder"),
                    id::FOLDER,
                ),
                Line,
                Command(said::<E>("&Salir\tAlt+F4", "E&xit\tAlt+F4"), id::EXIT),
            ],
        ),
        Menu(
            said::<E>("&Edición", "&Edit"),
            &[
                Command(said::<E>("&Copiar\tCtrl+C", "&Copy\tCtrl+C"), id::COPY),
                Command(
                    said::<E>("&Buscar una familia\tCtrl+F", "&Find a family\tCtrl+F"),
                    id::FIND,
                ),
                Command(
                    said::<E>("Volver al &texto inicial", "Back to the initial &text"),
                    id::USUAL_TEXT,
                ),
            ],
        ),
        Menu(
            said::<E>("&Ver", "&View"),
            &[
                Command(said::<E>("&Muestra\tCtrl+1", "&Sample\tCtrl+1"), id::PAGE),
                Command(
                    said::<E>("&Caracteres\tCtrl+2", "&Characters\tCtrl+2"),
                    id::PAGE + 1,
                ),
                Command(
                    said::<E>("&Detalles\tCtrl+3", "&Details\tCtrl+3"),
                    id::PAGE + 2,
                ),
                Line,
                Command(
                    said::<E>("Más &grande\tCtrl++", "&Larger\tCtrl++"),
                    id::LARGER,
                ),
                Command(
                    said::<E>("Más &pequeña\tCtrl+-", "S&maller\tCtrl+-"),
                    id::SMALLER,
                ),
                Command(
                    said::<E>("&Tamaño normal\tCtrl+0", "&Usual size\tCtrl+0"),
                    id::USUAL_SIZE,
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
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Sample,
    Characters,
    Details,
}

const PAGES: [Tab; 3] = [Tab::Sample, Tab::Characters, Tab::Details];

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Sample => either!("Muestra", "Sample"),
            Self::Characters => either!("Caracteres", "Characters"),
            Self::Details => either!("Detalles", "Details"),
        }
    }
}

/// What there is to press above the pages.
#[derive(Clone, Copy, PartialEq)]
enum Hit {
    Style(usize),
    Page(Tab),
    Smaller,
    Larger,
}

const PART: &str = "MiOsFuentesParte";
const LEFT: i32 = 300;
const MARGIN: i32 = 28;
const SIZES: [i32; 15] = [10, 12, 14, 18, 20, 24, 28, 32, 40, 48, 60, 72, 96, 120, 160];
const USUAL_SIZE: i32 = 32;

/// Heights of what is above the pages.
const STYLES_TOP: i32 = 84;
const TABS_TOP: i32 = 124;
const HEADER: i32 = 160;
const TEXT_HEIGHT: i32 = 46;
const FOOT: i32 = 30;

/// `MINMAXINFO`.
#[repr(C)]
struct Limits([Point; 5]);

#[link(name = "user32")]
unsafe extern "system" {
    fn GetParent(window: usize) -> usize;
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
    search: Window,
    /// The text of the sample.
    text: Window,
    install: Window,
    list: Window,
    sheet: Window,
    /// Those of the program: small, normal and large.
    fonts: [usize; 3],
    /// First those of the files that have been opened.
    families: RefCell<Rc<Vec<Family>>>,
    /// The places of those that match what is searched for.
    listed: RefCell<Vec<usize>>,
    /// The chosen one, in `families`, and its style.
    family: Cell<usize>,
    style: Cell<usize>,
    tab: Cell<Tab>,
    size: Cell<i32>,
    /// The user has written another text.
    is_own_text: Cell<bool>,
    /// The program is writing in a field, not the user.
    is_writing: Cell<bool>,
    list_scroll: Scroll,
    scrolls: [Scroll; 3],
    page: RefCell<Option<Page>>,
    grid: RefCell<Option<Grid>>,
    details: RefCell<Option<Details>>,
    /// The chosen character.
    character: Cell<usize>,
    hot_family: Cell<Option<usize>>,
    hot: Cell<Option<Hit>>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

fn register(name: &str, icon: usize) {
    let name = wide(name);
    // To know when it is pressed twice.
    const DOUBLE_CLICKS: u32 = 8;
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

/// A letter on a blue square.
fn own_icon(families: &[Family]) -> usize {
    const SIDE: u32 = 32;
    let font = families.iter().find(|one| one.fonts[0].covers("a"));
    let mut picture = tiny_skia::Pixmap::new(SIDE, SIDE).unwrap();
    let [_, red, green, blue] = color::ACCENT.to_be_bytes();
    picture.fill(tiny_skia::Color::from_rgba8(red, green, blue, 255));
    if let Some(family) = font {
        let font = family.fonts[list::plain(family)];
        let run = font.shape("a");
        let size = 34.0;
        let x = (SIDE as f32 - run.width(size)) / 2.0;
        let mut path = tiny_skia::PathBuilder::new();
        font.outline(&run, &mut path, (x, 25.0), size, f32::MAX);
        let mut paint = tiny_skia::Paint::default();
        paint.set_color(tiny_skia::Color::WHITE);
        if let Some(path) = path.finish() {
            let (rule, whole) = (
                tiny_skia::FillRule::Winding,
                tiny_skia::Transform::identity(),
            );
            picture.fill_path(&path, &paint, rule, whole, None);
        }
    }
    let pixels = picture.pixels().iter();
    let pixels =
        pixels.map(|one| u32::from_be_bytes([one.alpha(), one.red(), one.green(), one.blue()]));
    icon(images(SIDE as usize, &[pixels.collect()]), 0)
}

pub fn run(path: Option<&str>) {
    start_controls();
    let system = library::system();
    register(CLASS, own_icon(&system));
    register(PART, 0);
    let (width, height) = work_area();
    let size = ((width * 19 / 20).min(1180), (height * 19 / 20).min(780));
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let menu = either!(Menus::<false>::MENU, Menus::<true>::MENU);
    let title = crate::title();
    let window = Window::create(CLASS, title, style, size, Window(0), menu_bar(menu));
    let app: &'static App = Box::leak(Box::new(App::new(window, system)));
    APP.with(|cell| cell.set(app).ok());
    app.arrange();
    match path {
        Some(path) => app.open(path),
        None => app.choose(app.first(), None),
    }
    window.show();
    app.list.focus();
    run_messages(|message| app.shortcut(message));
}

unsafe extern "system" fn procedure(window: usize, message: u32, w: usize, l: isize) -> isize {
    let app = APP.with(|cell| cell.get().copied());
    let own = Window(window);
    let answer = app.and_then(|app| match own {
        _ if own == app.window => app.handle(message, w, l),
        _ if own == app.list => app.handle_list(message, w, l),
        _ if own == app.sheet => app.handle_sheet(message, w, l),
        _ => None,
    });
    if let Some(answer) = answer {
        return answer;
    }
    let is_main = app.is_some_and(|app| own == app.window);
    if message == wm::DESTROY && is_main {
        quit();
        return 0;
    }
    // SAFETY: it is what Windows does with what is not handled.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Where the mouse is, in a message.
fn point(l: isize) -> (i32, i32) {
    (l as i16 as i32, (l >> 16) as i16 as i32)
}

fn contains(area: Rect, (x, y): (i32, i32)) -> bool {
    (area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)
}

const WM_CHAR: u32 = 0x102;
const WM_DOUBLE_CLICK: u32 = 0x203;
const WM_KILL_FOCUS: u32 = 0x08;
const WM_MIN_MAX: u32 = 0x24;

mod key {
    pub const TAB: usize = 0x09;
    pub const ENTER: usize = 0x0D;
    pub const ESCAPE: usize = 0x1B;
    pub const PAGE_UP: usize = 0x21;
    pub const PAGE_DOWN: usize = 0x22;
    pub const END: usize = 0x23;
    pub const HOME: usize = 0x24;
    pub const LEFT: usize = 0x25;
    pub const UP: usize = 0x26;
    pub const RIGHT: usize = 0x27;
    pub const DOWN: usize = 0x28;
    pub const F5: usize = 0x74;
}

impl App {
    fn new(window: Window, system: Vec<Family>) -> Self {
        const AUTO_HSCROLL: u32 = 0x80;
        const SET_CUE: u32 = 0x1501;
        let fonts = [12, 15, 26].map(|height| font("Segoe UI", height));
        let field = |id: u16| {
            let style = ws::CHILD | ws::VISIBLE | ws::BORDER | ws::TAB_STOP | AUTO_HSCROLL;
            let field = Window::create("Edit", "", style, (0, 0), window, id.into());
            field.send(wm::SET_FONT, fonts[1], 1);
            field
        };
        let part = || {
            let style = ws::CHILD | ws::VISIBLE | ws::VSCROLL;
            Window::create(PART, "", style, (0, 0), window, 0)
        };
        let search = field(id::SEARCH);
        let cue = wide(either!("Buscar una familia", "Find a family"));
        search.send(SET_CUE, 1, cue.as_ptr() as isize);
        let install = Window::create(
            "Button",
            either!("Instalar…", "Install…"),
            ws::CHILD | ws::TAB_STOP,
            (0, 0),
            window,
            id::INSTALL.into(),
        );
        install.send(wm::SET_FONT, fonts[0], 1);
        let listed = (0..system.len()).collect();
        Self {
            window,
            search,
            text: field(id::TEXT),
            install,
            list: part(),
            sheet: part(),
            fonts,
            families: RefCell::new(Rc::new(system)),
            listed: RefCell::new(listed),
            family: Cell::new(0),
            style: Cell::new(0),
            tab: Cell::new(Tab::Sample),
            size: Cell::new(USUAL_SIZE),
            is_own_text: Cell::new(false),
            is_writing: Cell::new(false),
            list_scroll: Scroll::default(),
            scrolls: Default::default(),
            page: RefCell::default(),
            grid: RefCell::default(),
            details: RefCell::default(),
            character: Cell::new(0),
            hot_family: Cell::new(None),
            hot: Cell::new(None),
        }
    }

    fn families(&self) -> Rc<Vec<Family>> {
        self.families.borrow().clone()
    }

    fn font(&self) -> Option<&'static Font> {
        let families = self.families();
        let family = families.get(self.family.get())?;
        family.fonts.get(self.style.get()).copied()
    }

    fn scroll(&self) -> &Scroll {
        &self.scrolls[self.tab.get() as usize]
    }

    /// The first one to be shown: with letters, and not the one of the windows.
    fn first(&self) -> usize {
        let families = self.families();
        let is_good = |one: &Family| !one.fonts[0].is_symbols();
        families.iter().position(is_good).unwrap_or(0)
    }

    // --- Where everything goes ---

    fn arrange(&self) {
        let all = self.window.client();
        self.search.place(area(12, 12, LEFT - 12, 40));
        self.list.place(area(0, 50, LEFT - 1, all.bottom - FOOT));
        let button = 110;
        let right = all.right - MARGIN;
        self.install.place(area(right - button, 24, right, 54));
        let is_sample = self.tab.get() == Tab::Sample;
        set_visible(self.text, is_sample);
        let top = if is_sample {
            HEADER + TEXT_HEIGHT
        } else {
            HEADER
        };
        self.text
            .place(area(LEFT + MARGIN, HEADER + 12, right, HEADER + 40));
        self.sheet.place(area(LEFT, top, all.right, all.bottom));
        self.count_list();
        self.lay_out();
        self.window.repaint();
    }

    fn count_list(&self) {
        let height = self.listed.borrow().len() as i32 * list::ROW;
        let page = self.list.client().bottom;
        self.list_scroll.set(self.list, height, page);
    }

    /// Places what the page has, for the font and the width of now.
    fn lay_out(&self) {
        let Some(font) = self.font() else {
            return;
        };
        let families = self.families();
        let size = self.sheet.client();
        let height = match self.tab.get() {
            Tab::Sample => {
                let page = Page::new(font, &self.text.text(), self.size.get(), size.right);
                let height = page.height;
                self.page.replace(Some(page));
                height
            }
            Tab::Characters => {
                let grid = Grid::new(font, size.right);
                let height = grid.height;
                self.grid.replace(Some(grid));
                height
            }
            Tab::Details => {
                let details = Details::new(&families[self.family.get()], font);
                let height =
                    buffer::measure(size.right, |buffer| details.draw(buffer, 0, self.fonts[1]));
                self.details.replace(Some(details));
                height
            }
        };
        self.scroll().set(self.sheet, height, size.bottom);
    }

    /// What there is to press above the pages, and where.
    fn hits(&self) -> Vec<(Hit, Rect)> {
        let (mut all, mut left) = (Vec::new(), LEFT + MARGIN);
        let right = self.window.client().right - MARGIN;
        let families = self.families();
        if let Some(family) = families.get(self.family.get()) {
            for (at, font) in family.fonts.iter().enumerate() {
                let wide = font.shape(&font.style).width(16.0).max(24.0) as i32 + 28;
                // Those that do not fit are reached with the keyboard.
                if left + wide > right {
                    break;
                }
                let place = area(left, STYLES_TOP, left + wide, STYLES_TOP + 30);
                all.push((Hit::Style(at), place));
                left += wide + 8;
            }
        }
        for (at, tab) in (0..).zip(PAGES) {
            const EACH: i32 = 104;
            let left = LEFT + MARGIN - 12 + at * EACH;
            let place = area(left, TABS_TOP, left + EACH, HEADER);
            all.push((Hit::Page(tab), place));
        }
        if self.tab.get() == Tab::Sample {
            let button = |left| area(left, TABS_TOP + 2, left + 28, TABS_TOP + 30);
            all.push((Hit::Smaller, button(right - 112)));
            all.push((Hit::Larger, button(right - 28)));
        }
        all
    }

    // --- What is chosen ---

    fn choose(&self, family: usize, style: Option<usize>) {
        let families = self.families();
        let Some(chosen) = families.get(family) else {
            return;
        };
        self.family.set(family);
        let style = style.unwrap_or_else(|| list::plain(chosen));
        self.style.set(style.min(chosen.fonts.len() - 1));
        self.character.set(self.usual_character());
        for scroll in &self.scrolls {
            scroll.go(self.sheet, 0);
        }
        set_visible(self.install, chosen.is_open);
        self.write_text();
        self.lay_out();
        self.window.repaint();
        self.show_chosen();
    }

    /// Makes the chosen one be seen in the list.
    fn show_chosen(&self) {
        let chosen = self.family.get();
        let place = self.listed.borrow().iter().position(|&one| one == chosen);
        if let Some(place) = place {
            let top = place as i32 * list::ROW;
            self.list_scroll.show(self.list, top, top + list::ROW);
        }
        self.list.repaint();
    }

    /// The letter that best tells one font from another.
    fn usual_character(&self) -> usize {
        let all = self.font().map_or(&[][..], |font| font.characters());
        let place = |letter| all.iter().position(|one| one.code == letter as u32);
        place('g').unwrap_or(0)
    }

    /// Puts the text of the sample, if the user has not written another.
    fn write_text(&self) {
        let Some(font) = self.font().filter(|_| !self.is_own_text.get()) else {
            return;
        };
        let text = match font.is_symbols() {
            true => sample::own_text(font),
            false => sample::usual_text().into(),
        };
        self.is_writing.set(true);
        self.text.set_text(&text);
        self.is_writing.set(false);
    }

    fn go_to(&self, tab: Tab) {
        self.tab.set(tab);
        self.arrange();
        if tab == Tab::Characters {
            self.show_character();
        }
    }

    fn set_size(&self, size: i32) {
        if self.tab.get() == Tab::Sample {
            self.size.set(size);
            self.lay_out();
            self.window.repaint();
        }
    }

    fn change_size(&self, is_larger: bool) {
        let now = self.size.get();
        let size = match is_larger {
            true => SIZES.into_iter().find(|&size| size > now),
            false => SIZES.into_iter().rfind(|&size| size < now),
        };
        self.set_size(size.unwrap_or(now));
    }

    fn press(&self, hit: Hit) {
        match hit {
            Hit::Style(style) => self.choose_style(style),
            Hit::Page(tab) => self.go_to(tab),
            Hit::Smaller => self.change_size(false),
            Hit::Larger => self.change_size(true),
        }
    }

    /// Keeps the character that is being looked at.
    fn choose_style(&self, style: usize) {
        let code = self.chosen_code();
        self.choose(self.family.get(), Some(style));
        let all = self.font().map_or(&[][..], |font| font.characters());
        if let Some(place) = all.iter().position(|one| Some(one.code) == code) {
            self.character.set(place);
            self.show_character();
        }
    }

    fn chosen_code(&self) -> Option<u32> {
        let all = self.font()?.characters();
        Some(all.get(self.character.get())?.code)
    }

    /// Lists only the families with that in their name, or in that of the one they stand for.
    fn search(&self) {
        let wanted = self.search.text().trim().to_lowercase();
        let families = self.families();
        let matches = |family: &Family| {
            let windows = family.stands_for.unwrap_or_default().to_lowercase();
            family.name.to_lowercase().contains(&wanted) || windows.contains(&wanted)
        };
        let listed: Vec<usize> = (0..families.len())
            .filter(|&at| matches(&families[at]))
            .collect();
        let is_there = listed.contains(&self.family.get());
        let first = listed.first().copied();
        *self.listed.borrow_mut() = listed;
        self.count_list();
        match first {
            Some(first) if !is_there => self.choose(first, None),
            _ => self.show_chosen(),
        }
        self.window.repaint();
    }

    /// Moves in the list, by as many places as it says.
    fn move_in_list(&self, by: i32) {
        let listed = self.listed.borrow().clone();
        let chosen = self.family.get();
        let place = listed.iter().position(|&one| one == chosen).unwrap_or(0);
        let place = (place as i32).saturating_add(by);
        let last = listed.len() as i32 - 1;
        if last >= 0 {
            self.choose(listed[place.clamp(0, last) as usize], None);
        }
    }

    // --- Files ---

    /// Reads the folder again. Those of files stay.
    fn reload(&self, chosen: &str) {
        let families = self.families();
        let mut all: Vec<Family> = Vec::new();
        for family in families.iter().filter(|family| family.is_open) {
            all.push(Family {
                name: family.name.clone(),
                fonts: family.fonts.clone(),
                ..*family
            });
        }
        all.extend(library::system());
        self.replace(all, |family| !family.is_open && family.name == chosen);
    }

    fn replace(&self, families: Vec<Family>, is_chosen: impl Fn(&Family) -> bool) {
        let chosen = families.iter().position(is_chosen);
        *self.listed.borrow_mut() = (0..families.len()).collect();
        *self.families.borrow_mut() = Rc::new(families);
        self.is_writing.set(true);
        self.search.set_text("");
        self.is_writing.set(false);
        self.count_list();
        self.choose(chosen.unwrap_or_else(|| self.first()), None);
    }

    fn open(&self, path: &str) {
        let mut opened = match library::open(path) {
            Ok(opened) => opened,
            Err(error) => {
                let why = match error.kind() {
                    std::io::ErrorKind::InvalidData => Outcome::NotAFont,
                    _ => Outcome::NotReadable,
                };
                self.choose(self.first(), None);
                return self.window.error(&format!("{path}\r\n\r\n{}", why.text()));
            }
        };
        let path = opened[0].fonts[0].path.clone();
        // Of what was open, the same file is not repeated.
        for family in self.families().iter() {
            if !family.is_open || family.fonts[0].path != path {
                opened.push(Family {
                    name: family.name.clone(),
                    fonts: family.fonts.clone(),
                    ..*family
                });
            }
        }
        self.replace(opened, |family| family.is_open);
    }

    fn ask_to_open(&self) {
        let filter = either!(
            "Fuentes (*.ttf, *.otf, *.ttc)\0*.ttf;*.otf;*.ttc;*.otc\0Todos los archivos\0*.*\0",
            "Fonts (*.ttf, *.otf, *.ttc)\0*.ttf;*.otf;*.ttc;*.otc\0All files\0*.*\0"
        );
        let title = either!("Abrir una fuente", "Open a font");
        if let Some(path) = self.window.ask_file(title, (filter, "ttf"), false) {
            self.open(&path);
        }
    }

    fn is_open(&self) -> bool {
        let families = self.families();
        families
            .get(self.family.get())
            .is_some_and(|one| one.is_open)
    }

    fn install(&self) {
        let Some(font) = self.font().filter(|_| self.is_open()) else {
            return self.window.inform(either!(
                "Esa fuente ya está en el sistema. Para instalar otra, abre antes su archivo.",
                "That font is already in the system. To install another one, open its file first."
            ));
        };
        match install::as_administrator(install::INSTALL, &font.path) {
            None => {}
            Some(Outcome::Done) => {
                // It is no longer one of a file.
                let families = self.families();
                let others = families.iter().filter(|one| one.fonts[0].path != font.path);
                let others = others.filter(|one| one.is_open).map(|one| Family {
                    name: one.name.clone(),
                    fonts: one.fonts.clone(),
                    ..*one
                });
                let all = others.chain(library::system()).collect();
                self.replace(all, |one| !one.is_open && one.name == font.family);
                self.window.inform(&either!(
                    format!(
                        "«{}» ya está en el sistema. Los programas abiertos la tendrán cuando se \
                         vuelvan a abrir.",
                        font.family
                    ),
                    format!(
                        "“{}” is now in the system. The programs that are open will have it when \
                         they are opened again.",
                        font.family
                    )
                ));
            }
            Some(outcome) => self.window.error(outcome.text()),
        }
    }

    fn remove(&self) {
        let Some(font) = self.font() else {
            return;
        };
        if self.is_open() {
            return self.window.inform(either!(
                "Esa fuente es la de un archivo abierto, no una del sistema.",
                "That font is that of an open file, not one of the system."
            ));
        }
        if install::is_of_the_system(font.file()) {
            return self.window.inform(Outcome::NotOurs.text());
        }
        let question = either!(
            format!("¿Quitar del sistema el archivo «{}»?", font.file()),
            format!("Remove the file “{}” from the system?", font.file())
        );
        if self.window.ask(&question) {
            match install::as_administrator(install::REMOVE, font.file()) {
                None => {}
                Some(Outcome::Done) => self.reload(&font.family),
                Some(outcome) => self.window.error(outcome.text()),
            }
        }
    }

    fn copy(&self) {
        match self.tab.get() {
            Tab::Sample => self.window.copy(&self.text.text()),
            Tab::Characters => {
                if let Some(letter) = self.chosen_code().and_then(char::from_u32) {
                    self.window.copy(letter.encode_utf8(&mut [0; 4]));
                }
            }
            Tab::Details => {
                if let Some(details) = self.details.borrow().as_ref() {
                    self.window.copy(&details.text());
                }
            }
        }
    }

    fn command(&self, command: u16) {
        match command {
            id::OPEN => self.ask_to_open(),
            id::INSTALL => self.install(),
            id::REMOVE => self.remove(),
            id::FOLDER => {
                const NORMAL: i32 = 1;
                let (verb, folder) = (wide("open"), wide(FOLDER));
                // SAFETY: the texts end in a null.
                unsafe {
                    let window = self.window.0;
                    ShellExecuteW(
                        window,
                        verb.as_ptr(),
                        folder.as_ptr(),
                        null(),
                        null(),
                        NORMAL,
                    )
                };
            }
            id::EXIT => self.window.close(),
            id::COPY => self.copy(),
            id::FIND => {
                const EM_SET_SELECTION: u32 = 0xB1;
                self.search.focus();
                self.search.send(EM_SET_SELECTION, 0, -1);
            }
            id::USUAL_TEXT => {
                self.is_own_text.set(false);
                self.write_text();
                self.lay_out();
            }
            id::LARGER => self.change_size(true),
            id::SMALLER => self.change_size(false),
            id::USUAL_SIZE => self.set_size(USUAL_SIZE),
            id::REFRESH => {
                let families = self.families();
                if let Some(family) = families.get(self.family.get()) {
                    self.reload(&family.name);
                }
            }
            id::ABOUT => self.window.inform(either!(
                "Fuentes, de windrost\r\n\r\nCada muestra se dibuja con el contorno que hay en el \
                 archivo de la fuente: si le falta una letra, se ve que falta. Los demás \
                 programas la toman de otra.",
                "Fonts, from windrost\r\n\r\nEach sample is drawn with the outline that is in the \
                 file of the font: if a letter is missing, it is seen to be missing. The other \
                 programs take it from another font."
            )),
            _ => {
                let page = command.checked_sub(id::PAGE);
                if let Some(tab) = page.and_then(|at| PAGES.get(at as usize)) {
                    self.go_to(*tab);
                }
            }
        }
    }

    // --- Messages ---

    /// Is it a keyboard message that the window handles?
    fn shortcut(&self, message: &Message) -> bool {
        const CONTROL: i32 = 0x11;
        const SHIFT: i32 = 0x10;
        const F: usize = b'F' as usize;
        const O: usize = b'O' as usize;
        const C: usize = b'C' as usize;
        const ZERO: usize = b'0' as usize;
        const FIRST: usize = b'1' as usize;
        const LAST: usize = b'3' as usize;
        // Those next to the letters and those of the numbers.
        const PLUS: usize = 0xBB;
        const MINUS: usize = 0xBD;
        const ADD: usize = 0x6B;
        const SUBTRACT: usize = 0x6D;
        // The boxes have their own keys.
        let is_ours = Window(message.window) == self.window
            // SAFETY: it carries no pointers.
            || Window(unsafe { GetParent(message.window) }) == self.window;
        if message.message != wm::KEY_DOWN || !is_ours {
            return false;
        }
        let focus = Window::focused();
        let is_field = focus == self.search || focus == self.text;
        let command = match (is_pressed(CONTROL), message.w) {
            (true, F) => id::FIND,
            (true, O) => id::OPEN,
            (true, C) if !is_field => id::COPY,
            (true, page @ FIRST..=LAST) => id::PAGE + (page - FIRST) as u16,
            (true, PLUS | ADD) => id::LARGER,
            (true, MINUS | SUBTRACT) => id::SMALLER,
            (true, ZERO) => id::USUAL_SIZE,
            (true, _) => return false,
            (_, key::F5) => id::REFRESH,
            (_, key::TAB) => {
                self.next_part(is_pressed(SHIFT));
                return true;
            }
            (_, key::ENTER) if focus == self.install => id::INSTALL,
            (_, key::UP) if focus == self.search => {
                self.move_in_list(-1);
                return true;
            }
            (_, key::DOWN) if focus == self.search => {
                self.move_in_list(1);
                return true;
            }
            (_, key::ESCAPE | key::ENTER) if focus == self.search => {
                if message.w == key::ESCAPE {
                    self.search.set_text("");
                }
                self.list.focus();
                return true;
            }
            _ => return false,
        };
        self.command(command);
        true
    }

    fn next_part(&self, is_back: bool) {
        let mut all = vec![self.search, self.list];
        if self.is_open() {
            all.push(self.install);
        }
        if self.tab.get() == Tab::Sample {
            all.push(self.text);
        }
        all.push(self.sheet);
        let focus = Window::focused();
        let at = all.iter().position(|&one| one == focus).unwrap_or(0);
        let step = if is_back { all.len() - 1 } else { 1 };
        all[(at + step) % all.len()].focus();
    }

    fn handle(&self, message: u32, w: usize, l: isize) -> Option<isize> {
        const CHANGED: usize = 0x300;
        match message {
            wm::SIZE => self.arrange(),
            wm::ERASE => return Some(1),
            paint::WM_PAINT => buffer::paint(self.window, |buffer| self.draw(buffer)),
            wm::SET_FOCUS => self.list.focus(),
            WM_MIN_MAX => {
                // SAFETY: it is the structure that this message brings.
                let limits = unsafe { &mut *(l as *mut Limits) };
                limits.0[3] = Point { x: 820, y: 520 };
            }
            wm::COMMAND if w >> 16 == CHANGED && !self.is_writing.get() => {
                match w as u16 {
                    id::SEARCH => self.search(),
                    id::TEXT => {
                        self.is_own_text.set(true);
                        self.lay_out();
                    }
                    _ => return None,
                };
            }
            wm::COMMAND if w >> 16 == 0 => self.command(w as u16),
            WM_MOUSE_WHEEL => self.wheel(w),
            wm::LEFT_DOWN | WM_DOUBLE_CLICK => {
                let hits = self.hits();
                let hit = hits.iter().find(|hit| contains(hit.1, point(l)));
                if let Some(&(hit, _)) = hit {
                    self.press(hit);
                }
            }
            wm::MOUSE_MOVE => {
                let hits = self.hits();
                let hit = hits.iter().find(|hit| contains(hit.1, point(l)));
                self.set_hot(hit.map(|hit| hit.0));
                paint::watch_leave(self.window);
            }
            paint::WM_MOUSE_LEAVE => self.set_hot(None),
            _ => return None,
        }
        Some(0)
    }

    fn set_hot(&self, hot: Option<Hit>) {
        if self.hot.replace(hot) != hot {
            self.window.repaint();
        }
    }

    /// It goes to the part under the mouse. With Control, it changes the size.
    fn wheel(&self, w: usize) {
        const CONTROL: usize = 8;
        if w & CONTROL != 0 {
            return self.change_size((w >> 16) as i16 > 0);
        }
        match self.window.mouse().x < LEFT {
            true => self.list_scroll.wheel(self.list, w),
            false => self.scroll().wheel(self.sheet, w),
        }
    }

    fn handle_list(&self, message: u32, w: usize, l: isize) -> Option<isize> {
        let place = || {
            let (_, y) = point(l);
            let place = usize::try_from((y + self.list_scroll.at()) / list::ROW).ok()?;
            (place < self.listed.borrow().len()).then_some(place)
        };
        match message {
            wm::ERASE => return Some(1),
            paint::WM_PAINT => buffer::paint(self.list, |buffer| {
                let families = self.families();
                let listed = self.listed.borrow();
                let shown: Vec<&Family> = listed.iter().map(|&at| &families[at]).collect();
                let chosen = listed.iter().position(|&one| one == self.family.get());
                let state = (
                    self.list_scroll.at(),
                    chosen,
                    self.hot_family.get(),
                    Window::focused() == self.list,
                );
                list::draw(buffer, &shown, state, self.fonts[0], self.fonts[1]);
            }),
            wm::SET_FOCUS | WM_KILL_FOCUS => self.list.repaint(),
            WM_VSCROLL => self.list_scroll.moved(self.list, w as u16, list::ROW),
            WM_MOUSE_WHEEL => self.wheel(w),
            wm::LEFT_DOWN | WM_DOUBLE_CLICK => {
                self.list.focus();
                if let Some(place) = place() {
                    let family = self.listed.borrow()[place];
                    self.choose(family, None);
                }
            }
            wm::MOUSE_MOVE => {
                let hot = place();
                if self.hot_family.replace(hot) != hot {
                    self.list.repaint();
                }
                paint::watch_leave(self.list);
            }
            paint::WM_MOUSE_LEAVE => {
                self.hot_family.set(None);
                self.list.repaint();
            }
            wm::KEY_DOWN => {
                let page = (self.list_scroll.page() / list::ROW).max(1);
                self.move_in_list(match w {
                    key::UP => -1,
                    key::DOWN => 1,
                    key::PAGE_UP => -page,
                    key::PAGE_DOWN => page,
                    key::HOME => i32::MIN,
                    key::END => i32::MAX,
                    key::LEFT | key::RIGHT => {
                        self.next_style(w == key::RIGHT);
                        return Some(0);
                    }
                    _ => return None,
                });
            }
            WM_CHAR => self.jump_to(w as u16),
            _ => return None,
        }
        Some(0)
    }

    fn next_style(&self, is_forward: bool) {
        let families = self.families();
        let count = families
            .get(self.family.get())
            .map_or(1, |family| family.fonts.len());
        let style = self.style.get();
        self.choose_style(match is_forward {
            true => (style + 1).min(count - 1),
            false => style.saturating_sub(1),
        });
    }

    /// To the next family that starts with that letter.
    fn jump_to(&self, letter: u16) {
        let Some(letter) = char::from_u32(letter.into()).filter(|one| !one.is_control()) else {
            return;
        };
        let families = self.families();
        let listed = self.listed.borrow().clone();
        let chosen = self.family.get();
        let now = listed.iter().position(|&one| one == chosen).unwrap_or(0);
        let next = (1..=listed.len()).map(|step| listed[(now + step) % listed.len()]);
        let wanted = letter.to_lowercase().to_string();
        let mut next = next.filter(|&at| families[at].name.to_lowercase().starts_with(&wanted));
        if let Some(family) = next.next() {
            self.choose(family, None);
        }
    }

    fn handle_sheet(&self, message: u32, w: usize, l: isize) -> Option<isize> {
        let is_grid = self.tab.get() == Tab::Characters;
        match message {
            wm::ERASE => return Some(1),
            paint::WM_PAINT => buffer::paint(self.sheet, |buffer| self.draw_sheet(buffer)),
            wm::SET_FOCUS | WM_KILL_FOCUS => self.sheet.repaint(),
            WM_VSCROLL => self.scroll().moved(self.sheet, w as u16, 48),
            WM_MOUSE_WHEEL => self.wheel(w),
            wm::LEFT_DOWN | WM_DOUBLE_CLICK => {
                self.sheet.focus();
                let at = point(l);
                if !is_grid {
                    return Some(0);
                }
                if contains(Grid::button(self.sheet.client().right), at) {
                    self.copy();
                    return Some(0);
                }
                let y = at.1 + self.scroll().at();
                let grid = self.grid.borrow();
                let chosen = grid.as_ref().and_then(|grid| grid.at(at.0, y));
                if let Some(chosen) = chosen {
                    self.character.set(chosen);
                    self.sheet.repaint();
                    if message == WM_DOUBLE_CLICK {
                        self.copy();
                    }
                }
            }
            wm::KEY_DOWN if is_grid => return self.move_in_grid(w),
            wm::KEY_DOWN => {
                let order = match w {
                    key::UP => 0,
                    key::DOWN => 1,
                    key::PAGE_UP => 2,
                    key::PAGE_DOWN => 3,
                    key::HOME => 6,
                    key::END => 7,
                    _ => return None,
                };
                self.scroll().moved(self.sheet, order, 48);
            }
            // What is typed is looked for.
            WM_CHAR if is_grid => {
                let all = self.font().map_or(&[][..], |font| font.characters());
                let place = all.iter().position(|one| one.code as usize == w);
                if let Some(place) = place.filter(|_| w > 0x20) {
                    self.character.set(place);
                    self.show_character();
                }
            }
            _ => return None,
        }
        Some(0)
    }

    fn move_in_grid(&self, w: usize) -> Option<isize> {
        let count = self.font()?.characters().len();
        let page = Grid::rows_in(self.sheet.client().bottom);
        let (step, times) = match w {
            key::LEFT => (Step::Left, 1),
            key::RIGHT => (Step::Right, 1),
            key::UP => (Step::Up, 1),
            key::DOWN => (Step::Down, 1),
            key::PAGE_UP => (Step::Up, page),
            key::PAGE_DOWN => (Step::Down, page),
            key::HOME => (Step::Left, count),
            key::END => (Step::Right, count),
            key::ENTER => {
                self.copy();
                return Some(0);
            }
            _ => return None,
        };
        let mut chosen = self.character.get();
        if let Some(grid) = self.grid.borrow().as_ref() {
            chosen = match (w, times) {
                (key::HOME, _) => 0,
                (key::END, _) => count.saturating_sub(1),
                _ => (0..times).fold(chosen, |at, _| grid.step(at, step, count)),
            };
        }
        self.character.set(chosen);
        self.show_character();
        Some(0)
    }

    /// Makes the chosen character be seen.
    fn show_character(&self) {
        if self.tab.get() != Tab::Characters {
            return;
        }
        let grid = self.grid.borrow();
        let row = grid
            .as_ref()
            .and_then(|grid| grid.row_of(self.character.get()));
        if let Some((top, bottom)) = row {
            self.scroll().show(self.sheet, top, bottom);
        }
        self.sheet.repaint();
    }

    // --- Drawing ---

    fn draw(&self, buffer: &mut Buffer) {
        let [small, normal, large] = self.fonts;
        let all = area(0, 0, buffer.width, buffer.height);
        buffer.fill(all, color::WHITE);
        buffer.fill(area(0, 0, LEFT, all.bottom), color::PANEL);
        buffer.fill(area(LEFT - 1, 0, LEFT, all.bottom), color::LINE);
        let families = self.families();
        let count = families.len();
        let fonts: usize = families.iter().map(|family| family.fonts.len()).sum();
        let text = either!(
            format!("{count} familias, {fonts} fuentes"),
            format!("{count} families, {fonts} fonts")
        );
        let place = area(14, all.bottom - FOOT, LEFT - 8, all.bottom);
        buffer.text(&text, place, small, color::GRAY, ONE_LINE);
        let (Some(family), Some(font)) = (families.get(self.family.get()), self.font()) else {
            return;
        };

        let left = LEFT + MARGIN;
        let right = all.right - MARGIN - if family.is_open { 122 } else { 0 };
        if font.covers(&family.name) {
            const SIZE: f32 = 36.0;
            let run = font.shape(&family.name);
            let wide = (right - left) as f32;
            let size = (SIZE * wide / run.width(SIZE).max(1.0)).min(SIZE);
            let at = (left as f32, 48.0);
            buffer.sample(font, &run, at, size, right as f32, color::TEXT);
        } else {
            let place = area(left, 14, right, 54);
            buffer.text(&family.name, place, large, color::TEXT, ONE_LINE);
        }
        let mut note = match family.is_open {
            true => font.path.clone(),
            false => font.file().to_owned(),
        };
        if let Some(windows) = family.stands_for {
            note = either!(
                format!("Hace de {windows}  ·  {note}"),
                format!("Stands for {windows}  ·  {note}")
            );
        }
        let place = area(left, 60, right, 78);
        buffer.text(&note, place, small, color::GRAY, ONE_LINE);

        const CENTER: u32 = 1;
        buffer.fill(area(LEFT, HEADER - 1, all.right, HEADER), color::LINE);
        for (hit, place) in self.hits() {
            let is_hot = self.hot.get() == Some(hit);
            let inside = if is_hot { color::HOT } else { color::WHITE };
            match hit {
                Hit::Style(at) => {
                    let one = family.fonts[at];
                    let is_chosen = at == self.style.get();
                    let (border, inside, ink) = match is_chosen {
                        true => (color::ACCENT, color::ACCENT, color::WHITE),
                        false => (color::LINE, inside, color::TEXT),
                    };
                    buffer.frame_round(place, 15.0, border, inside);
                    if one.covers(&one.style) {
                        let run = one.shape(&one.style);
                        let wide = (place.right - place.left) as f32;
                        let x = place.left as f32 + (wide - run.width(16.0)) / 2.0;
                        let at = (x, (place.top + 20) as f32);
                        buffer.sample(one, &run, at, 16.0, place.right as f32, ink);
                    } else {
                        buffer.text(&one.style, place, small, ink, ONE_LINE | CENTER);
                    }
                }
                Hit::Page(tab) => {
                    let is_chosen = tab == self.tab.get();
                    let ink = match is_chosen || is_hot {
                        true => color::TEXT,
                        false => color::GRAY,
                    };
                    buffer.text(tab.title(), place, normal, ink, ONE_LINE | CENTER);
                    if is_chosen {
                        let mark = area(place.left + 14, HEADER - 3, place.right - 14, HEADER);
                        buffer.fill(mark, color::ACCENT);
                    }
                }
                Hit::Smaller | Hit::Larger => {
                    buffer.frame_round(place, 5.0, color::LINE, inside);
                    let sign = if hit == Hit::Larger { "+" } else { "−" };
                    buffer.text(sign, place, normal, color::TEXT, ONE_LINE | CENTER);
                    if hit == Hit::Smaller {
                        let between = area(place.right, place.top, place.right + 56, place.bottom);
                        let size = format!("{} px", self.size.get());
                        buffer.text(&size, between, small, color::GRAY, ONE_LINE | CENTER);
                    }
                }
            }
        }
    }

    fn draw_sheet(&self, buffer: &mut Buffer) {
        buffer.fill(area(0, 0, buffer.width, buffer.height), color::WHITE);
        let Some(font) = self.font() else {
            return;
        };
        let [small, normal, _] = self.fonts;
        let scroll = self.scroll().at();
        match self.tab.get() {
            Tab::Sample => {
                if let Some(page) = self.page.borrow().as_ref() {
                    page.draw(buffer, font, scroll, small);
                }
            }
            Tab::Characters => {
                if let Some(grid) = self.grid.borrow().as_ref() {
                    let is_focused = Window::focused() == self.sheet;
                    let state = (scroll, self.character.get(), is_focused);
                    grid.draw(buffer, font, state, (small, normal));
                }
            }
            Tab::Details => {
                if let Some(details) = self.details.borrow().as_ref() {
                    details.draw(buffer, scroll, normal);
                }
            }
        }
    }
}
