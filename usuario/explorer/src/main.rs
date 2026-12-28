//! `explorer.exe`: la ventana con la que se abre una carpeta. Lo que hay en ella lo enseña el
//! `ExplorerBrowser` de `shell32`, que también lleva la cuenta de por dónde se ha pasado; aquí
//! solo están la barra de la ruta y los botones.
//!
//! Se le pide como al de Windows: `explorer C:\carpeta`, o `explorer /select,C:\archivo` para
//! que se vea elegido. Sin nada, enseña «Este equipo».

#![windows_subsystem = "windows"]

mod line;
mod native;

use line::Request;
use native::*;
use std::cell::{Cell, OnceCell, RefCell};

const CLASS: &str = "CabinetWClass";
const COMPUTER: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";

const BAR: i32 = 36;
const BUTTON: i32 = 32;
const GAP: i32 = 4;

const BACK: u64 = 1;
const FORWARD: u64 = 2;
const UP: u64 = 3;

mod go {
    pub const PARENT: u32 = 0x2000;
    pub const BACK: u32 = 0x4000;
    pub const FORWARD: u32 = 0x8000;
}

struct App {
    window: u64,
    buttons: [u64; 3],
    address: u64,
    /// `IExplorerBrowser`.
    browser: u64,
    /// Lo que hay que elegir cuando se vea la carpeta.
    chosen: RefCell<Vec<String>>,
    /// Cuántas carpetas se pueden desandar, y cuántas volver a andar.
    before: Cell<u32>,
    after: Cell<u32>,
    has_arrived: Cell<bool>,
    /// Cómo se ha ido a la que se está abriendo.
    going: Cell<u32>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

fn app() -> Option<&'static App> {
    APP.with(|app| app.get().copied())
}

type Browse = unsafe extern "system" fn(u64, u64, u32) -> i32;

/// Una ruta como lista de identificadores, que hay que soltar.
fn list_of(path: &str) -> Option<(u64, bool)> {
    const FOLDER: u32 = 0x2000_0000;
    let (path, mut list, mut attributes) = (wide(path), 0, FOLDER);
    // SAFETY: el texto acaba en nulo.
    let status =
        unsafe { SHParseDisplayName(path.as_ptr(), 0, &mut list, FOLDER, &mut attributes) };
    (status == 0 && list != 0).then_some((list, attributes & FOLDER != 0))
}

impl App {
    /// Va a otra carpeta. La lista puede faltar si se vuelve o se sube.
    fn browse(&self, list: u64, how: u32) -> bool {
        self.going.set(how);
        // SAFETY: es el `BrowseToIDList` del explorador.
        unsafe { method::<Browse>(self.browser, 13)(self.browser, list, how) >= 0 }
    }

    /// Lo que se ha escrito en la barra, o lo que se pide al abrir.
    fn go_to(&self, path: &str) -> bool {
        const NORMAL: i32 = 1;
        let path = path.trim().trim_matches('"');
        let Some((list, is_folder)) = list_of(path) else {
            let text = wide(&format!(
                "No se encuentra «{path}».\r\nComprueba que esté bien escrito."
            ));
            const WARNING: u32 = 0x30;
            // SAFETY: los textos acaban en nulo.
            unsafe {
                MessageBoxW(
                    self.window,
                    text.as_ptr(),
                    wide("Archivos").as_ptr(),
                    WARNING,
                )
            };
            return false;
        };
        let done = match is_folder {
            true => self.browse(list, 0),
            // SAFETY: el texto acaba en nulo.
            false => unsafe {
                ShellExecuteW(self.window, 0, wide(path).as_ptr(), 0, 0, NORMAL) > 32
            },
        };
        // SAFETY: es la que se acaba de dar.
        unsafe { CoTaskMemFree(list) };
        done
    }

    fn command(&self, command: u64) {
        match command {
            BACK if self.before.get() > 0 => _ = self.browse(0, go::BACK),
            FORWARD if self.after.get() > 0 => _ = self.browse(0, go::FORWARD),
            UP => _ = self.browse(0, go::PARENT),
            _ => {}
        }
    }

    fn place(&self) {
        type Place = unsafe extern "system" fn(u64, u64, *const Rect) -> i32;
        let mut area = Rect::default();
        // SAFETY: son las ventanas y el explorador de aquí.
        unsafe {
            GetClientRect(self.window, &mut area);
            let mut x = GAP;
            for button in self.buttons {
                MoveWindow(button, x, GAP, BUTTON, BAR - 2 * GAP, 1);
                x += BUTTON + 2;
            }
            let width = (area.right - x - 2 * GAP).max(0);
            MoveWindow(self.address, x + GAP, GAP, width, BAR - 2 * GAP, 1);
            area.top = BAR.min(area.bottom);
            method::<Place>(self.browser, 5)(self.browser, 0, &area);
        }
    }

    /// Ya se ve otra carpeta.
    fn arrived(&self, list: u64) {
        const SHOWN: u32 = 0;
        const WHOLE: u32 = 0x8004_C000;
        let name = |form: u32| {
            let mut name = std::ptr::null_mut();
            // SAFETY: la lista es la que da el explorador, y el nombre se suelta.
            unsafe {
                SHGetNameFromIDList(list, form, &mut name);
                let own = text(name);
                CoTaskMemFree(name as u64);
                own
            }
        };
        let (before, after) = (self.before.get(), self.after.get());
        let (before, after) = match self.going.replace(0) {
            go::BACK => (before.saturating_sub(1), after + 1),
            go::FORWARD => (before + 1, after.saturating_sub(1)),
            // La primera no tiene ninguna detrás.
            _ if before == 0 && after == 0 && !self.has_arrived.replace(true) => (0, 0),
            _ => (before + 1, 0),
        };
        self.before.set(before);
        self.after.set(after);
        // SAFETY: los textos acaban en nulo.
        unsafe {
            SetWindowTextW(self.window, wide(&name(SHOWN)).as_ptr());
            SetWindowTextW(self.address, wide(&name(WHOLE)).as_ptr());
            EnableWindow(self.buttons[0], (before > 0) as i32);
            EnableWindow(self.buttons[1], (after > 0) as i32);
        }
    }

    /// Elige lo que se ha pedido. Hace falta que la vista tenga ya sus cosas.
    fn choose(&self) {
        type View = unsafe extern "system" fn(u64, *const Id, *mut u64) -> i32;
        type Select = unsafe extern "system" fn(u64, u64, u32) -> i32;
        const VIEW: Id = id(0x000214E3_0000_0000_C000_000000000046);
        const SELECT: u32 = 1;
        const ONLY: u32 = 4;
        const SHOW: u32 = 8;
        const FOCUS: u32 = 0x10;
        let chosen = self.chosen.take();
        let mut view = 0;
        // SAFETY: son funciones de los objetos del explorador, con sus tipos.
        unsafe {
            if chosen.is_empty()
                || method::<View>(self.browser, 17)(self.browser, &VIEW, &mut view) != 0
            {
                return;
            }
            let mut how = SELECT | ONLY | SHOW | FOCUS;
            for path in chosen {
                let Some((list, _)) = list_of(&path) else {
                    continue;
                };
                method::<Select>(view, 14)(view, ILFindLastID(list), how);
                CoTaskMemFree(list);
                how = SELECT;
            }
            method::<unsafe extern "system" fn(u64) -> u32>(view, 2)(view);
        }
    }
}

// --- Los avisos del explorador (`IExplorerBrowserEvents`) ---

unsafe extern "system" fn events_query(this: u64, _id: u64, target: *mut u64) -> i32 {
    // SAFETY: solo se le piden los avisos, y dura siempre.
    unsafe { *target = this };
    0
}

extern "system" fn keep(_: u64) -> u32 {
    1
}

extern "system" fn nothing(_: u64, _: u64) -> i32 {
    0
}

extern "system" fn arrived(_: u64, list: u64) -> i32 {
    if let Some(app) = app() {
        app.arrived(list);
        app.choose();
    }
    0
}

struct Events([usize; 7]);

fn events() -> u64 {
    let table = Events([
        events_query as *const () as usize,
        keep as *const () as usize,
        keep as *const () as usize,
        nothing as *const () as usize,
        nothing as *const () as usize,
        arrived as *const () as usize,
        nothing as *const () as usize,
    ]);
    let table: &'static Events = Box::leak(Box::new(table));
    let object: &'static usize = Box::leak(Box::new(&raw const table.0 as usize));
    &raw const *object as u64
}

// --- La ventana ---

unsafe extern "system" fn procedure(window: u64, message: u32, wide: u64, long: u64) -> u64 {
    const DESTROY: u32 = 2;
    const SIZE: u32 = 5;
    const FOCUS: u32 = 7;
    const COMMAND: u32 = 0x111;
    if let Some(app) = app() {
        match message {
            SIZE => {
                app.place();
                return 0;
            }
            COMMAND if (BACK..=UP).contains(&(wide & 0xFFFF)) => {
                app.command(wide & 0xFFFF);
                return 0;
            }
            FOCUS => {
                give_focus(app);
                return 0;
            }
            DESTROY => {
                type Destroy = unsafe extern "system" fn(u64) -> i32;
                // SAFETY: es el explorador de aquí, que ya no se usa más.
                unsafe {
                    method::<Destroy>(app.browser, 4)(app.browser);
                    PostQuitMessage(0);
                }
                return 0;
            }
            _ => {}
        }
    }
    // SAFETY: son los datos de este mensaje.
    unsafe { DefWindowProcW(window, message, wide, long) }
}

const INPUT: Id = id(0x68284FAA_6A48_11D0_8C78_00C04FD918B4);
type Query = unsafe extern "system" fn(u64, *const Id, *mut u64) -> i32;

/// Hace algo con el `IInputObject` del explorador.
fn with_input(app: &App, action: impl FnOnce(u64) -> bool) -> bool {
    let mut input = 0;
    // SAFETY: es el explorador de aquí, y se suelta lo que da.
    unsafe {
        if method::<Query>(app.browser, 0)(app.browser, &INPUT, &mut input) != 0 {
            return false;
        }
        let result = action(input);
        method::<unsafe extern "system" fn(u64) -> u32>(input, 2)(input);
        result
    }
}

fn give_focus(app: &App) {
    type Activate = unsafe extern "system" fn(u64, i32, u64) -> i32;
    // SAFETY: es el `UIActivateIO` de lo que se acaba de pedir.
    with_input(app, |input| unsafe {
        method::<Activate>(input, 3)(input, 1, 0) == 0
    });
}

/// Las teclas de la ventana: las de moverse y las de la barra de la ruta.
fn takes(app: &App, message: &Message) -> bool {
    const KEY: u32 = 0x100;
    const KEY_WITH_ALT: u32 = 0x104;
    const ENTER: u64 = 0x0D;
    const ESCAPE: u64 = 0x1B;
    const LEFT: u64 = 0x25;
    const ABOVE: u64 = 0x26;
    const RIGHT: u64 = 0x27;
    const D: u64 = 0x44;
    const SELECT_TEXT: u32 = 0xB1;
    // SAFETY: no tiene requisitos.
    let in_address = unsafe { GetFocus() } == app.address;
    match (message.message, message.wide) {
        (KEY_WITH_ALT, LEFT) => app.command(BACK),
        (KEY_WITH_ALT, RIGHT) => app.command(FORWARD),
        (KEY_WITH_ALT, ABOVE) => app.command(UP),
        // SAFETY: es la caja de aquí.
        (KEY_WITH_ALT, D) => unsafe {
            SetFocus(app.address);
            SendMessageW(app.address, SELECT_TEXT, 0, u64::MAX);
        },
        (KEY, ENTER) if in_address => {
            let mut path = [0; 1024];
            // SAFETY: se dice cuánto cabe.
            let path = unsafe {
                GetWindowTextW(app.address, path.as_mut_ptr(), path.len() as i32);
                text(path.as_ptr())
            };
            if app.go_to(&path) {
                give_focus(app);
            }
        }
        (KEY, ESCAPE) if in_address => give_focus(app),
        (KEY..=KEY_WITH_ALT, _) if !in_address => {
            type Translate = unsafe extern "system" fn(u64, *const Message) -> i32;
            // SAFETY: es el `TranslateAcceleratorIO` de lo que se acaba de pedir.
            return with_input(app, |input| unsafe {
                method::<Translate>(input, 5)(input, message) == 0
            });
        }
        _ => return false,
    }
    true
}

/// La letra con la que se escriben los títulos de los iconos.
fn font() -> u64 {
    const ICON_FONT: u32 = 0x1F;
    let mut font = [0u8; 92];
    // SAFETY: caben los 92 bytes de `LOGFONTW`.
    unsafe {
        SystemParametersInfoW(ICON_FONT, 92, font.as_mut_ptr(), 0);
        CreateFontIndirectW(font.as_ptr())
    }
}

fn open(request: &Request) -> bool {
    const EXPLORER_CLASS: Id = id(0x71F96385_DDD6_48D3_A0C1_AE06E8B055FB);
    const EXPLORER: Id = id(0xDFD3B6B5_C10C_4BE9_85F6_A66969F402F6);
    const IN_PROCESS: u32 = 1;
    const OVERLAPPED: u32 = 0x02CF_0000;
    const CHILD: u32 = 0x5000_0000;
    const TAB_STOP: u32 = 0x1_0000;
    const BORDER: u32 = 0x80_0000;
    const SCROLLS: u32 = 0x80;
    const BY_DEFAULT: i32 = i32::MIN;
    const ARROW: u64 = 32512;
    const WINDOW_COLOR: u64 = 6;
    const SET_FONT: u32 = 0x30;
    const SHOW: i32 = 10;
    const DETAILS: [u32; 2] = [4, 0];
    type Begin = unsafe extern "system" fn(u64, u64, *const Rect, *const [u32; 2]) -> i32;
    type Advise = unsafe extern "system" fn(u64, u64, *mut u32) -> i32;
    let class = wide(CLASS);
    // SAFETY: los textos acaban en nulo y las estructuras duran toda la llamada.
    unsafe {
        OleInitialize(0);
        let icon = folder_icon();
        RegisterClassExW(&Class {
            size: size_of::<Class>() as u32,
            style: 0,
            procedure,
            extra: [0; 2],
            module: 0,
            icon,
            cursor: LoadCursorW(0, ARROW),
            brush: WINDOW_COLOR,
            menu: 0,
            name: class.as_ptr(),
            small_icon: icon,
        });
        let (x, y) = (BY_DEFAULT, BY_DEFAULT);
        let title = wide("Archivos");
        let (class, title) = (class.as_ptr(), title.as_ptr());
        let window = CreateWindowExW(0, class, title, OVERLAPPED, x, y, 820, 520, 0, 0, 0, 0);
        let font = font();
        let control = |class: &str, text: &str, style: u32, id: u64| {
            let (class, text) = (wide(class), wide(text));
            let (class, text) = (class.as_ptr(), text.as_ptr());
            let style = CHILD | TAB_STOP | style;
            let made = CreateWindowExW(0, class, text, style, 0, 0, 0, 0, window, id, 0, 0);
            SendMessageW(made, SET_FONT, font, 1);
            made
        };
        let buttons = [("←", BACK), ("→", FORWARD), ("↑", UP)];
        let buttons = buttons.map(|(text, id)| control("BUTTON", text, 0, id));
        let address = control("EDIT", "", BORDER | SCROLLS, 0);
        let mut browser = 0;
        CoCreateInstance(&EXPLORER_CLASS, 0, IN_PROCESS, &EXPLORER, &mut browser);
        if window == 0 || browser == 0 {
            return false;
        }
        let area = Rect::default();
        method::<Begin>(browser, 3)(browser, window, &area, &DETAILS);
        let app = App {
            window,
            buttons,
            address,
            browser,
            chosen: RefCell::new(request.chosen.clone()),
            before: Cell::new(0),
            after: Cell::new(0),
            has_arrived: Cell::new(false),
            going: Cell::new(0),
        };
        let app: &'static App = Box::leak(Box::new(app));
        APP.with(|own| _ = own.set(app));
        method::<Advise>(browser, 9)(browser, events(), &mut 0);
        app.place();
        if !app.go_to(request.folder.as_deref().unwrap_or(COMPUTER)) {
            return false;
        }
        ShowWindow(window, SHOW);
        give_focus(app);
    }
    true
}

fn folder_icon() -> u64 {
    const FOLDER: u32 = 0x10;
    const ICON_WITHOUT_LOOKING: u32 = 0x110;
    let mut info = FileInfo {
        icon: 0,
        index: 0,
        attributes: 0,
        name: [0; 260],
        kind: [0; 80],
    };
    let name = wide("carpeta");
    let (name, size) = (name.as_ptr() as u64, size_of::<FileInfo>() as u32);
    // SAFETY: el texto acaba en nulo y se dice cuánto mide la estructura.
    unsafe { SHGetFileInfoW(name, FOLDER, &mut info, size, ICON_WITHOUT_LOOKING) };
    info.icon
}

fn main() {
    // SAFETY: la línea dura lo que el programa.
    let request = line::parse(&unsafe { text(GetCommandLineW()) });
    if !open(&request) {
        std::process::exit(1);
    }
    let mut message = Message::default();
    // SAFETY: el mensaje es de aquí.
    unsafe {
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            if app().is_some_and(|app| takes(app, &message)) {
                continue;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
