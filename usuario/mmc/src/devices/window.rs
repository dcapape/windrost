//! The window: the menus, the toolbar and the tree.

use super::model::{self, Device, Outline};
use super::tree::{self, Tree};
use super::view::{self, Classes, View};
use super::{icons, properties, uninstall, update};
use crate::native::*;
use crate::paint::{self, Canvas};
use crate::window::open_elevated;
use crate::{CLASS, title};
use ordenes::drivers::{self, State};
use ordenes::either;
use ordenes::elevation::is_elevated;
use ordenes::registry::wide;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

mod id {
    pub const EXIT: u16 = 1001;
    pub const PROPERTIES: u16 = 1010;
    pub const SCAN: u16 = 1011;
    pub const UPDATE: u16 = 1012;
    pub const DISABLE: u16 = 1013;
    pub const ENABLE: u16 = 1014;
    pub const UNINSTALL: u16 = 1015;
    pub const ELEVATE: u16 = 1016;
    /// Plus its place in `VIEWS`.
    pub const VIEW: u16 = 1020;
    pub const HIDDEN: u16 = 1030;
    pub const ABOUT: u16 = 1040;
}

use Entry::{Command, Line, Menu};

const VIEWS: [View; 4] = [
    View::Types,
    View::Connections,
    View::ResourceTypes,
    View::ResourceConnections,
];
/// The places of these menus in the bar.
const ACTION_MENU: i32 = 1;
const VIEW_MENU: i32 = 2;

const FILE: &str = "devmgmt.msc";
const BAR_HEIGHT: i32 = 30;
const STATUS_HEIGHT: i32 = 22;
const WM_DEVICE_CHANGE: u32 = 0x219;
const DOUBLE_CLICK: i32 = -3;
const ENTER: i32 = -4;

/// The menu of the window. That of the actions is filled each time that another device is chosen.
fn menus() -> Vec<Entry> {
    // They last as long as the window.
    vec![
        Menu(
            either!("&Archivo", "&File"),
            Vec::leak(vec![Command(
                either!("&Salir\tAlt+F4", "E&xit\tAlt+F4"),
                id::EXIT,
            )]),
        ),
        Menu(either!("A&cción", "&Action"), &[]),
        Menu(
            either!("&Ver", "&View"),
            Vec::leak(vec![
                Command(
                    either!("D&ispositivos por tipo", "D&evices by type"),
                    id::VIEW,
                ),
                Command(
                    either!("Dispositivos por &conexión", "De&vices by connection"),
                    id::VIEW + 1,
                ),
                Command(
                    either!("Recursos por &tipo", "Resources by t&ype"),
                    id::VIEW + 2,
                ),
                Command(
                    either!("Recursos por co&nexión", "Resources by co&nnection"),
                    id::VIEW + 3,
                ),
                Line,
                Command(
                    either!("&Mostrar dispositivos ocultos", "Sho&w hidden devices"),
                    id::HIDDEN,
                ),
            ]),
        ),
        Menu(
            either!("A&yuda", "&Help"),
            Vec::leak(vec![Command(
                either!(
                    "&Acerca del Administrador de dispositivos",
                    "&About Device Manager"
                ),
                id::ABOUT,
            )]),
        ),
    ]
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetMenu(window: usize) -> usize;
    fn GetSubMenu(menu: usize, at: i32) -> usize;
    fn CheckMenuItem(menu: usize, item: u32, flags: u32) -> u32;
    fn CheckMenuRadioItem(menu: usize, first: u32, last: u32, chosen: u32, flags: u32) -> i32;
    fn DeleteMenu(menu: usize, item: u32, flags: u32) -> i32;
    fn AppendMenuW(menu: usize, flags: u32, id: usize, text: *const u16) -> i32;
}

/// Something of the toolbar that can be pressed.
#[derive(Clone, Copy)]
struct Spot {
    area: Rect,
    command: u16,
}

struct App {
    window: Window,
    tree: Tree,
    images: usize,
    font: usize,
    computer: String,
    is_elevated: bool,
    view: Cell<View>,
    has_hidden: Cell<bool>,
    classes: RefCell<Classes>,
    devices: RefCell<Rc<Vec<Device>>>,
    /// What says whether they have changed.
    outline: RefCell<Outline>,
    spots: RefCell<Vec<Spot>>,
    /// The command under the mouse.
    hot: Cell<Option<u16>>,
    /// There is a dialog that waits for an answer.
    is_busy: Cell<bool>,
}

thread_local! {
    static APP: OnceCell<&'static App> = const { OnceCell::new() };
}

/// `chosen`: the ID of the device that is selected at the beginning.
pub fn run(chosen: Option<String>) {
    /// What there is in windrost does not notify, and in Windows it does.
    const LOOK_EVERY: u32 = 1500;
    start_controls();
    let images = icons::load();
    let name = wide(CLASS);
    let class = Class {
        style: 0,
        procedure,
        extra: [0; 2],
        instance: 0,
        icon: icon(images, icons::of_class("Computer")),
        // SAFETY: it is the number of one of the Windows ones.
        cursor: unsafe { LoadCursorW(0, cursor::ARROW) },
        background: 0,
        menu: std::ptr::null(),
        name: name.as_ptr(),
    };
    // SAFETY: the class and its name are valid during the call.
    unsafe { RegisterClassW(&class) };
    let (width, height) = work_area();
    let size = ((width * 9 / 10).min(780), (height * 17 / 20).min(570));
    let style = ws::OVERLAPPED | ws::CLIP_CHILDREN;
    let window = Window::create(CLASS, title(), style, size, Window(0), menu_bar(&menus()));
    let app: &'static App = Box::leak(Box::new(App::new(window, images)));
    APP.with(|cell| cell.set(app).ok());
    app.arrange();
    app.refresh(true);
    app.check_views();
    if let Some(chosen) = chosen {
        app.tree.choose(&chosen);
    }
    window.show();
    app.tree.window.focus();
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

impl App {
    fn new(window: Window, images: usize) -> Self {
        let font = font("Segoe UI", 12);
        let tree = Tree::create(window, images);
        tree.window.send(wm::SET_FONT, font, 1);
        Self {
            window,
            tree,
            images,
            font,
            computer: std::env::var("COMPUTERNAME")
                .unwrap_or_else(|_| either!("Este equipo", "This computer").into()),
            is_elevated: is_elevated(),
            view: Cell::new(View::Types),
            has_hidden: Cell::new(false),
            classes: RefCell::new(Classes::read()),
            devices: RefCell::default(),
            outline: RefCell::default(),
            spots: RefCell::default(),
            hot: Cell::new(None),
            is_busy: Cell::new(false),
        }
    }

    fn arrange(&self) {
        let all = self.window.client();
        self.tree.window.place(Rect {
            top: BAR_HEIGHT,
            bottom: (all.bottom - STATUS_HEIGHT).max(BAR_HEIGHT),
            ..all
        });
        self.window.repaint();
    }

    fn handle(&'static self, message: u32, w: usize, l: isize) -> Option<isize> {
        match message {
            wm::SIZE => self.arrange(),
            wm::ERASE => return Some(1),
            paint::WM_PAINT => paint::paint(self.window, |canvas| self.draw(canvas)),
            wm::SET_FOCUS => self.tree.window.focus(),
            wm::COMMAND if w >> 16 == 0 => self.command(w as u16),
            // Several may arrive together: they are looked at later, all at once.
            WM_DEVICE_CHANGE => {
                self.window.post(wm::RELOAD, 0, 0);
                return Some(1);
            }
            wm::TIMER | wm::RELOAD => self.refresh(false),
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
            wm::CONTEXT_MENU => self.context_menu(l),
            _ => return None,
        }
        Some(0)
    }

    /// # Safety
    /// `l` is what a `WM_NOTIFY` brings.
    unsafe fn noticed(&'static self, l: isize) -> Option<isize> {
        // SAFETY: all the structures start with the header.
        let Notice { from, code, .. } = unsafe { *(l as *const Notice) };
        if from != self.tree.window {
            return None;
        }
        match code {
            tree::SELECTED_OTHER => self.show_actions(),
            // Those that contain others are opened, which the control does by itself.
            DOUBLE_CLICK | ENTER if self.opens_properties() => {
                self.window.post(wm::COMMAND, id::PROPERTIES.into(), 0);
                return Some(1);
            }
            _ => return None,
        }
        Some(0)
    }

    /// In the views by connection, with the double click a device that has others inside is opened.
    fn opens_properties(&self) -> bool {
        const CHILD: usize = 4;
        const NEXT: u32 = 0x110A;
        const SELECTED: usize = 9;
        let tree = self.tree.window;
        let item = tree.send(NEXT, SELECTED, 0);
        self.chosen().is_some() && tree.send(NEXT, CHILD, item) == 0
    }

    // --- What is shown ---

    fn chosen(&self) -> Option<Device> {
        let id = self.tree.chosen()?.device?;
        let devices = self.devices.borrow();
        devices.iter().find(|one| one.id == id).cloned()
    }

    /// `again`: even if it seems that nothing has changed.
    fn refresh(&self, again: bool) {
        let has_hidden = self.has_hidden.get();
        let outline = model::outline(has_hidden);
        if !again && *self.outline.borrow() == outline {
            return;
        }
        *self.outline.borrow_mut() = outline;
        *self.devices.borrow_mut() = Rc::new(model::list(has_hidden));
        self.show(false);
    }

    fn show(&self, is_other_view: bool) {
        let devices = self.devices.borrow().clone();
        let lines = view::lines(
            self.view.get(),
            &devices,
            &self.computer,
            self.has_hidden.get(),
            &mut self.classes.borrow_mut(),
        );
        self.tree.set(lines, is_other_view);
        self.show_actions();
    }

    /// What can be done with the chosen one, for the menus.
    fn actions(&self) -> Vec<Entry> {
        let scan = Command(
            either!("&Buscar cambios de hardware", "Sc&an for hardware changes"),
            id::SCAN,
        );
        let elevate = Command(
            either!("Abrir como ad&ministrador", "Open as ad&ministrator"),
            id::ELEVATE,
        );
        let Some(device) = self.chosen() else {
            let mut all = vec![scan];
            if !self.is_elevated {
                all.push(elevate);
            }
            return all;
        };
        let mut all = Vec::new();
        if device.is_present {
            all.push(Command(
                either!("&Actualizar controlador", "U&pdate driver"),
                id::UPDATE,
            ));
        }
        if device.can_disable() {
            all.push(Command(
                either!("&Deshabilitar dispositivo", "&Disable device"),
                id::DISABLE,
            ));
        } else if device.is_disabled() {
            all.push(Command(
                either!("&Habilitar dispositivo", "&Enable device"),
                id::ENABLE,
            ));
        }
        // The drivers of windrost are not installed, so they cannot be removed either.
        if model::has_installed(&device) {
            all.push(Command(
                either!("Desi&nstalar el dispositivo", "&Uninstall device"),
                id::UNINSTALL,
            ));
        }
        all.extend([Line, scan]);
        if !self.is_elevated {
            all.push(elevate);
        }
        all.extend([
            Line,
            Command(either!("&Propiedades", "P&roperties"), id::PROPERTIES),
        ]);
        all
    }

    /// The menu of the actions and the toolbar, after choosing another one.
    fn show_actions(&self) {
        const BY_POSITION: u32 = 0x400;
        const SEPARATOR: u32 = 0x800;
        // SAFETY: the menu is the one of the window, and the texts end in a null.
        unsafe {
            let menu = GetSubMenu(GetMenu(self.window.0), ACTION_MENU);
            while DeleteMenu(menu, 0, BY_POSITION) != 0 {}
            for entry in self.actions() {
                match entry {
                    Command(text, id) => AppendMenuW(menu, 0, id.into(), wide(text).as_ptr()),
                    _ => AppendMenuW(menu, SEPARATOR, 0, std::ptr::null()),
                };
            }
        }
        self.window.repaint();
    }

    /// The marks of the menu of the views.
    fn check_views(&self) {
        const CHECKED: u32 = 8;
        let at = VIEWS.iter().position(|one| *one == self.view.get());
        let first = u32::from(id::VIEW);
        let chosen = first + at.unwrap_or(0) as u32;
        let hidden = if self.has_hidden.get() { CHECKED } else { 0 };
        // SAFETY: the menu is the one of the window.
        unsafe {
            let menu = GetSubMenu(GetMenu(self.window.0), VIEW_MENU);
            CheckMenuRadioItem(menu, first, first + VIEWS.len() as u32 - 1, chosen, 0);
            CheckMenuItem(menu, id::HIDDEN.into(), hidden);
        }
    }

    fn draw(&self, canvas: &Canvas) {
        let all = self.window.client();
        fill(canvas.0, all, FACE);
        let mut spots = Vec::new();
        self.draw_bar(canvas, &mut spots);
        *self.spots.borrow_mut() = spots;
        let status = Rect {
            left: 6,
            top: all.bottom - STATUS_HEIGHT,
            ..all
        };
        canvas.text(
            &self.status(),
            status,
            self.font,
            paint::BLACK,
            paint::ONE_LINE,
        );
    }

    /// The command under the mouse, or what there is.
    fn status(&self) -> String {
        let hot = self.hot.get();
        let text = match hot {
            Some(id::PROPERTIES) => either!(
                "Abre las propiedades de lo seleccionado.",
                "Opens the properties for the current selection."
            ),
            Some(id::SCAN) => either!(
                "Busca hardware que haya cambiado.",
                "Scans for changed hardware."
            ),
            Some(id::UPDATE) => either!(
                "Actualiza el controlador del dispositivo.",
                "Updates the driver of the device."
            ),
            Some(id::DISABLE) => either!("Deshabilita el dispositivo.", "Disables the device."),
            Some(id::ENABLE) => either!("Habilita el dispositivo.", "Enables the device."),
            Some(id::UNINSTALL) => {
                either!("Desinstala el dispositivo.", "Uninstalls the device.")
            }
            _ => "",
        };
        if !text.is_empty() {
            return text.into();
        }
        let devices = self.devices.borrow();
        let count = devices.len();
        let wrong = devices.iter().filter(|one| one.is_wrong()).count();
        match wrong {
            0 => either!(format!("{count} dispositivos"), format!("{count} devices")),
            _ => either!(
                format!("{count} dispositivos, {wrong} con problemas"),
                format!("{count} devices, {wrong} with problems")
            ),
        }
    }

    fn draw_bar(&self, canvas: &Canvas, spots: &mut Vec<Spot>) {
        const SIDE: i32 = 24;
        let chosen = self.chosen();
        let mut groups = vec![
            vec![(icons::PROPERTIES, id::PROPERTIES, chosen.is_some())],
            vec![(icons::HELP, id::ABOUT, true)],
            vec![(icons::SCAN, id::SCAN, true)],
        ];
        if let Some(device) = &chosen {
            let mut tools = Vec::new();
            if device.is_present {
                tools.push((icons::UPDATE, id::UPDATE, true));
            }
            if model::has_installed(device) {
                tools.push((icons::UNINSTALL, id::UNINSTALL, true));
            }
            if device.can_disable() {
                tools.push((icons::DISABLE, id::DISABLE, true));
            } else if device.is_disabled() {
                tools.push((icons::ENABLE, id::ENABLE, true));
            }
            groups.push(tools);
        }
        let mut left = 6;
        for (at, group) in groups.into_iter().enumerate() {
            if at > 0 {
                let line = Rect {
                    left: left + 3,
                    top: 5,
                    right: left + 4,
                    bottom: BAR_HEIGHT - 5,
                };
                const SHADOW: i32 = 16;
                fill(canvas.0, line, SHADOW);
                left += 8;
            }
            for (image, command, is_on) in group {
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
                left += SIDE + 1;
            }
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
        const F5: usize = 0x74;
        const DELETE: usize = 0x2E;
        const ENTER: usize = 0x0D;
        if ![wm::KEY_DOWN, wm::ALT_KEY_DOWN].contains(&message.message) {
            return false;
        }
        match message.w {
            F5 => self.command(id::SCAN),
            ENTER if self.chosen().is_some() => self.command(id::PROPERTIES),
            DELETE
                if self
                    .chosen()
                    .is_some_and(|device| model::has_installed(&device)) =>
            {
                self.command(id::UNINSTALL)
            }
            _ => return false,
        }
        true
    }

    fn context_menu(&self, l: isize) {
        let mut at = Point {
            x: l as i16 as i32,
            y: (l >> 16) as i16 as i32,
        };
        // With the keyboard it brings no position.
        if l == -1 {
            at = self.tree.below_chosen();
        } else if !self.tree.choose_pointed() {
            return;
        }
        let bold = self.chosen().map(|_| id::PROPERTIES);
        pop_up(self.window, &self.actions(), at, bold);
    }

    fn command(&self, command: u16) {
        if self.is_busy.replace(true) {
            return;
        }
        match command {
            id::EXIT => self.window.close(),
            id::PROPERTIES => self.properties(),
            id::SCAN => self.scan(),
            id::UPDATE => self.act(Action::Update),
            id::DISABLE => self.act(Action::Disable),
            id::ENABLE => self.act(Action::Enable),
            id::UNINSTALL => self.act(Action::Uninstall),
            id::ELEVATE => self.elevate(),
            id::HIDDEN => {
                self.has_hidden.set(!self.has_hidden.get());
                self.check_views();
                self.refresh(true);
            }
            id::ABOUT => self.window.inform(either!(
                "Administrador de dispositivos, de windrost\r\n\r\nMuestra el hardware que hay en \
                 este equipo, el controlador que lleva cada dispositivo y los problemas que tiene.",
                "Device Manager, from windrost\r\n\r\nIt shows the hardware of this computer, the \
                 driver of each device and the problems that it has."
            )),
            _ => {
                let at = command.checked_sub(id::VIEW).map(usize::from);
                if let Some(view) = at.and_then(|at| VIEWS.get(at))
                    && self.view.replace(*view) != *view
                {
                    self.check_views();
                    self.show(true);
                }
            }
        }
        self.is_busy.set(false);
    }

    // --- Changes ---

    fn scan(&self) {
        set_cursor(cursor::WAIT);
        let result = drivers::scan();
        self.refresh(true);
        set_cursor(cursor::ARROW);
        if let Err(code) = result {
            self.window.error(&why(code));
        }
    }

    fn elevate(&self) {
        let chosen = self.chosen().map(|one| one.id);
        if open_elevated(self.window, Some(FILE), chosen.as_deref()) {
            self.window.close();
        }
    }

    fn act(&self, action: Action) {
        let Some(device) = self.chosen() else {
            return;
        };
        if perform(self.window, &device, action, self.is_elevated) == Outcome::NeedsAdministrator {
            self.elevate();
        }
        self.refresh(true);
    }

    fn properties(&self) {
        let Some(device) = self.chosen() else {
            return;
        };
        let (class, image) = {
            let mut classes = self.classes.borrow_mut();
            (classes.words(device.class), classes.image(&device))
        };
        let outcome = properties::open_for(
            self.window,
            &device,
            (&class, image),
            self.font,
            self.is_elevated,
        );
        if outcome == Outcome::NeedsAdministrator {
            self.elevate();
        }
        self.refresh(true);
        self.tree.window.focus();
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Update,
    Disable,
    Enable,
    RollBack,
    Uninstall,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outcome {
    Done,
    /// It has not been done, and whoever asked for it already knows why.
    Nothing,
    /// The window has to be opened again as an administrator.
    NeedsAdministrator,
}

/// Why something could not be done.
pub fn why(code: u32) -> String {
    const NOT_SUPPORTED: u32 = 50;
    let text = match code {
        drivers::NOT_DISABLEABLE => either!(
            "Este dispositivo no se puede deshabilitar.",
            "This device cannot be disabled."
        ),
        drivers::BUSY => either!(
            "Algún programa está usando el dispositivo. Ciérralo y vuelve a probar.",
            "A program is using the device. Close it and try again."
        ),
        drivers::IN_USE => either!(
            "Otro dispositivo usa el mismo controlador, así que no se ha eliminado.",
            "Another device uses the same driver, so it has not been removed."
        ),
        NOT_SUPPORTED if paint::is_windrost() => either!(
            "windrost solo puede instalar controladores de dispositivos PCI y USB.",
            "windrost can only install drivers of PCI and USB devices."
        ),
        0xE000_0100 => either!(
            "El archivo .inf no es el de un controlador.",
            "The .inf file is not that of a driver."
        ),
        0xE000_022D => either!(
            "El controlador no es para esta versión de Windows.",
            "The driver is not for this version of Windows."
        ),
        drivers::NOT_SIGNED => either!(
            "El controlador no está firmado.",
            "The driver is not digitally signed."
        ),
        drivers::CHANGED => either!(
            "Los archivos del controlador no son los que se firmaron.",
            "The files of the driver are not the ones that were signed."
        ),
        drivers::NOT_TRUSTED => either!(
            "El controlador está firmado por alguien en quien este equipo no confía.",
            "The driver is signed by someone that this computer does not trust."
        ),
        0xE000_0219 => either!(
            "El archivo .inf no dice qué servicio hay que instalar.",
            "The .inf file does not say which service has to be installed."
        ),
        _ => return crate::model::words(code),
    };
    text.into()
}

/// Does it with a device, after asking.
pub fn perform(window: Window, device: &Device, action: Action, is_elevated: bool) -> Outcome {
    if action == Action::Update && !model::can_update(device) {
        window.inform(either!(
            "Los controladores de windrost forman parte del sistema, y se actualizan con él.",
            "The drivers of windrost are part of the system, and they are updated with it."
        ));
        return Outcome::Nothing;
    }
    if !is_elevated {
        let question = either!(
            "Para cambiar los dispositivos hay que ser administrador.\r\n\r\n¿Quieres volver a \
             abrir esta ventana como administrador?",
            "Changing the devices takes an administrator.\r\n\r\nDo you want to open this window \
             again as an administrator?"
        );
        return match window.ask(question) {
            true => Outcome::NeedsAdministrator,
            false => Outcome::Nothing,
        };
    }
    let name = &device.name;
    let question = match action {
        Action::Disable => Some(either!(
            format!(
                "{name}\r\n\r\nSi deshabilitas este dispositivo, dejará de funcionar. ¿Seguro que \
                 quieres deshabilitarlo?"
            ),
            format!(
                "{name}\r\n\r\nDisabling this device will cause it to stop functioning. Do you \
                 really want to disable it?"
            )
        )),
        // These have their own windows.
        Action::Uninstall | Action::Update | Action::RollBack | Action::Enable => None,
    };
    if question.is_some_and(|question| !window.ask(&question)) {
        return Outcome::Nothing;
    }
    let result = match action {
        Action::Update if paint::is_windrost() => return update::ask(window, device),
        Action::Update => drivers::show_update(window.0, &device.id),
        Action::Disable => drivers::change(&device.id, State::Disabled).map(|()| false),
        Action::Enable => drivers::change(&device.id, State::Enabled).map(|()| false),
        Action::Uninstall => return uninstall::ask(window, device),
        Action::RollBack => match drivers::roll_back(window.0, &device.id) {
            Err(drivers::ALREADY_BEST) => {
                window.inform(either!(
                    "No hay ningún controlador anterior al que volver.",
                    "There is no previous driver to roll back to."
                ));
                return Outcome::Nothing;
            }
            result => result,
        },
    };
    match result {
        Ok(needs_restart) => {
            tell_restart(window, needs_restart);
            Outcome::Done
        }
        Err(drivers::CANCELLED | 0) => Outcome::Nothing,
        Err(code) => {
            window.error(&format!("{name}\r\n\r\n{}", why(code)));
            Outcome::Nothing
        }
    }
}

pub fn tell_restart(window: Window, needs_restart: bool) {
    if needs_restart {
        window.inform(either!(
            "Reinicia el equipo para que el cambio termine de aplicarse.",
            "Restart the computer for the change to take full effect."
        ));
    }
}
