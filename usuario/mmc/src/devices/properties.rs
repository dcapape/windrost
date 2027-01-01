//! The properties of a device: what it is and how it is, its driver, everything that is known of it
//! and what it has reserved. The pages are in the same dialog, and only one is seen.

use super::model::{self, Device, Key, Resource, Sheet, Value, has_installed, key, problem};
use super::window::{Action, Outcome, perform};
use super::words::{self, Bits};
use super::{events, icons};
use crate::form::*;
use crate::native::*;
use crate::paint::{is_windrost, set_enabled, set_visible};
use crate::properties::{COMBO, DROP_DOWN, LIST, LIST_ADD, chosen, put_choices, show_page, text};
use crate::rows::{Cell as RowCell, Row, Thing, View};
use crate::table::Table;
use crate::tabs::Tabs;
use ordenes::either;
use ordenes::services::Manager;
use std::cell::{Cell, OnceCell, RefCell};

const TABS: u16 = 50;
/// Each page has a hundred numbers.
const PAGE: u16 = 100;
const GENERAL: u16 = PAGE;
const DRIVER: u16 = 2 * PAGE;
const DETAILS: u16 = 3 * PAGE;
const RESOURCES: u16 = 4 * PAGE;
const EVENTS: u16 = 5 * PAGE;
/// In each page, except in that of the details, which has them too.
const ICON: u16 = 0;
const NAME: u16 = 1;
const FRAME: u16 = GENERAL + 10;
const STATE: u16 = GENERAL + 20;
const FIX: u16 = GENERAL + 21;
const FILES: u16 = DRIVER + 20;
const UPDATE: u16 = DRIVER + 21;
const SWITCH: u16 = DRIVER + 22;
const UNINSTALL: u16 = DRIVER + 23;
const ROLL_BACK: u16 = DRIVER + 24;
const PROPERTY: u16 = DETAILS + 20;
const VALUE: u16 = DETAILS + 21;
const EVENT: u16 = EVENTS + 20;
const ALL_EVENTS: u16 = EVENTS + 21;

const SIZE: [i16; 2] = [262, 268];
const LEFT: i16 = 12;
const WIDTH: i16 = 238;

/// What the page of the details offers, if the device has it.
fn known() -> Vec<(&'static str, Key, Bits)> {
    use Bits::{Abilities, None, Status};
    vec![
        (
            either!("Descripción del dispositivo", "Device description"),
            key::DESCRIPTION,
            None,
        ),
        (
            either!("Id. de hardware", "Hardware Ids"),
            key::HARDWARE,
            None,
        ),
        (
            either!("Id. compatibles", "Compatible Ids"),
            key::COMPATIBLE,
            None,
        ),
        (either!("Servicio", "Service"), key::SERVICE, None),
        (either!("Clase", "Class"), key::CLASS_NAME, None),
        (either!("GUID de clase", "Class Guid"), key::CLASS, None),
        (
            either!("Clave de controlador", "Driver key"),
            key::DRIVER_KEY,
            None,
        ),
        (
            either!("Marcas de configuración", "Config flags"),
            key::CONFIGURATION,
            None,
        ),
        (either!("Fabricante", "Manufacturer"), key::MAKER, None),
        (
            either!("Nombre descriptivo", "Friendly name"),
            key::NAME,
            None,
        ),
        (
            either!("Información de ubicación", "Location information"),
            key::LOCATION,
            None,
        ),
        (
            either!(
                "Nombre de objeto de dispositivo físico",
                "Physical Device Object name"
            ),
            key::OBJECT,
            None,
        ),
        (
            either!("Capacidades", "Capabilities"),
            key::ABILITIES,
            Abilities,
        ),
        (
            either!("Filtros superiores", "Upper filters"),
            key::UPPER,
            None,
        ),
        (
            either!("Filtros inferiores", "Lower filters"),
            key::LOWER,
            None,
        ),
        (either!("Número de bus", "Bus number"), key::BUS, None),
        (either!("Enumerador", "Enumerator"), key::ENUMERATOR, None),
        (either!("Dirección", "Address"), key::ADDRESS, None),
        (
            either!("Rutas de acceso de ubicación", "Location paths"),
            key::PATHS,
            None,
        ),
        (
            either!(
                "Ruta de acceso a instancia del dispositivo",
                "Device instance path"
            ),
            key::INSTANCE,
            None,
        ),
        (
            either!("Estado del nodo de dispositivo", "Device node status"),
            key::STATUS,
            Status,
        ),
        (
            either!("Código de problema", "Problem code"),
            key::PROBLEM,
            None,
        ),
        (either!("Primario", "Parent"), key::PARENT, None),
        (either!("Secundarios", "Children"), key::CHILDREN, None),
        (
            either!("Elementos del mismo nivel", "Siblings"),
            key::SIBLINGS,
            None,
        ),
        (
            either!(
                "Descripción de dispositivo que notifica el bus",
                "Bus reported device description"
            ),
            key::REPORTED,
            None,
        ),
        (
            either!("Fecha de instalación", "Install date"),
            key::INSTALLED,
            None,
        ),
        (
            either!("Fecha de primera instalación", "First install date"),
            key::FIRST_INSTALLED,
            None,
        ),
        (
            either!("Fecha de última llegada", "Last arrival date"),
            key::ARRIVED,
            None,
        ),
        (
            either!("Fecha de última retirada", "Last removal date"),
            key::REMOVED,
            None,
        ),
        (
            either!("Fecha del controlador", "Driver date"),
            key::DRIVER_DATE,
            None,
        ),
        (
            either!("Versión del controlador", "Driver version"),
            key::DRIVER_VERSION,
            None,
        ),
        (
            either!("Descripción del controlador", "Driver description"),
            key::DRIVER_DESCRIPTION,
            None,
        ),
        (either!("Nombre de Inf", "Inf name"), key::DRIVER_FILE, None),
        (
            either!("Sección de Inf", "Inf section"),
            key::DRIVER_SECTION,
            None,
        ),
        (
            either!("Id. de dispositivo coincidente", "Matching device Id"),
            key::DRIVER_MATCH,
            None,
        ),
        (
            either!("Proveedor del controlador", "Driver provider"),
            key::DRIVER_PROVIDER,
            None,
        ),
    ]
}

/// The icon and the name, which go on top of every page.
fn heading(page: u16, name: &str) -> [Item<'_>; 2] {
    const IS_ICON: u32 = 3;
    const NO_PREFIX: u32 = 0x80;
    [
        item(STATIC, IS_ICON, page + ICON, "", [LEFT, 28, 21, 20]),
        item(STATIC, NO_PREFIX, page + NAME, name, [42, 32, 208, 18]),
    ]
}

/// What is said of it, each thing with its name. `names`: how wide these are.
fn rows<'a>(page: u16, names: i16, all: &'a [(&'a str, String)]) -> Vec<Item<'a>> {
    const NO_PREFIX: u32 = 0x80;
    /// It ends in dots if it does not fit.
    const ELLIPSIS: u32 = 0x4000;
    const LEFT: i16 = 42;
    let style = NO_PREFIX | ELLIPSIS;
    let mut items = Vec::new();
    for (at, (name, value)) in (0..).zip(all) {
        let top = 56 + 13 * at;
        let id = page + 2 + 2 * at as u16;
        items.push(text(id, name, [LEFT, top, names, 10]));
        let area = [LEFT + names, top, 208 - names, 10];
        items.push(item(STATIC, style, id + 1, value, area));
    }
    items
}

fn or_unknown(text: String) -> String {
    match text.is_empty() {
        true => either!("Desconocido", "Unknown").into(),
        false => text,
    }
}

/// The one of the page of the state, with what it says and what it does.
fn fix(device: &Device) -> Option<(&'static str, Action)> {
    match device.problem {
        _ if !device.is_present => None,
        problem::DISABLED => Some((
            either!("&Habilitar dispositivo", "&Enable Device"),
            Action::Enable,
        )),
        0 => None,
        _ => Some((
            either!("&Actualizar controlador…", "U&pdate Driver…"),
            Action::Update,
        )),
    }
}

fn general<'a>(device: &'a Device, about: &'a [(&'a str, String)]) -> Vec<Item<'a>> {
    let mut items: Vec<Item> = heading(GENERAL, &device.name).into();
    items.extend(rows(GENERAL, 70, about));
    items.push(item(
        BUTTON,
        GROUP_BOX,
        FRAME,
        either!("Estado del dispositivo", "Device status"),
        [LEFT, 102, WIDTH, 122],
    ));
    const LINES: u32 = 0x4 | ws::VSCROLL;
    items.push(item(
        EDIT,
        ws::BORDER | READ_ONLY | LINES,
        STATE,
        "",
        [LEFT + 8, 115, WIDTH - 16, 82],
    ));
    if let Some((words, _)) = fix(device) {
        items.push(item(
            BUTTON,
            ws::TAB_STOP,
            FIX,
            words,
            [LEFT + WIDTH - 114, 203, 106, 15],
        ));
    }
    items
}

fn driver<'a>(device: &'a Device, about: &'a [(&'a str, String)]) -> Vec<Item<'a>> {
    let mut items: Vec<Item> = heading(DRIVER, &device.name).into();
    items.extend(rows(DRIVER, 94, about));
    let switch = match device.is_disabled() {
        true => (
            either!("&Habilitar dispositivo", "&Enable Device"),
            either!("Habilita el dispositivo.", "Enable the device."),
        ),
        false => (
            either!("&Deshabilitar dispositivo", "&Disable Device"),
            either!("Deshabilita el dispositivo.", "Disable the device."),
        ),
    };
    let buttons = [
        (
            FILES,
            either!("De&talles del controlador", "Dr&iver Details"),
            either!(
                "Muestra de dónde sale el controlador.",
                "View where the driver comes from."
            ),
        ),
        (
            UPDATE,
            either!("&Actualizar controlador", "U&pdate Driver"),
            either!(
                "Actualiza el controlador de este dispositivo.",
                "Update the driver for this device."
            ),
        ),
        (
            ROLL_BACK,
            either!("&Revertir controlador", "&Roll Back Driver"),
            either!(
                "Si el dispositivo falla después de actualizar el controlador, vuelve al anterior.",
                "If the device fails after updating the driver, roll back to the previous one."
            ),
        ),
        (SWITCH, switch.0, switch.1),
        (
            UNINSTALL,
            either!("Desi&nstalar el dispositivo", "&Uninstall Device"),
            either!(
                "Desinstala el dispositivo del sistema (avanzado).",
                "Uninstall the device from the system (Advanced)."
            ),
        ),
    ];
    for (at, (id, name, about)) in (0..).zip(buttons) {
        let top = 118 + 22 * at;
        items.push(item(BUTTON, ws::TAB_STOP, id, name, [LEFT, top, 104, 15]));
        let words = [LEFT + 112, top, WIDTH - 112, 18];
        items.push(text(DRIVER + 30 + at as u16, about, words));
    }
    items
}

fn details(name: &str) -> Vec<Item<'_>> {
    const FREE_HEIGHT: u32 = 0x100;
    const SIDEWAYS: u32 = 0x10_0000;
    let style = ws::BORDER | ws::VSCROLL | ws::TAB_STOP | FREE_HEIGHT | SIDEWAYS;
    let mut items: Vec<Item> = heading(DETAILS, name).into();
    items.extend([
        text(
            DETAILS + 2,
            either!("&Propiedad", "&Property"),
            [LEFT, 54, WIDTH, 10],
        ),
        item(COMBO, DROP_DOWN, PROPERTY, "", [LEFT, 65, WIDTH, 160]),
        text(
            DETAILS + 3,
            either!("&Valor", "&Value"),
            [LEFT, 85, WIDTH, 10],
        ),
        item(LIST, style, VALUE, "", [LEFT, 96, WIDTH, 128]),
    ]);
    items
}

fn resources<'a>(device: &'a Device) -> Vec<Item<'a>> {
    const CONFLICT: u32 = 12;
    let mut items: Vec<Item> = heading(RESOURCES, &device.name).into();
    items.extend([
        text(
            RESOURCES + 2,
            either!("Configuración de &recursos:", "&Resource settings:"),
            [LEFT, 54, WIDTH, 10],
        ),
        text(
            RESOURCES + 3,
            either!(
                "Lista de dispositivos en conflicto:",
                "Conflicting device list:"
            ),
            [LEFT, 176, WIDTH, 10],
        ),
        text(
            RESOURCES + 4,
            match device.problem {
                CONFLICT => either!(
                    "Otro dispositivo usa lo que este necesita.",
                    "Another device is using what this one needs."
                ),
                _ => either!("No hay conflictos.", "No conflicts."),
            },
            [LEFT, 188, WIDTH, 10],
        ),
    ]);
    items
}

fn happened(device: &Device) -> Vec<Item<'_>> {
    const LINES: u32 = 0x4 | ws::VSCROLL;
    let mut items: Vec<Item> = heading(EVENTS, &device.name).into();
    items.extend([
        text(
            EVENTS + 2,
            either!("&Eventos:", "&Events"),
            [LEFT, 54, WIDTH, 10],
        ),
        text(
            EVENTS + 3,
            either!("&Información:", "&Information"),
            [LEFT, 134, WIDTH, 10],
        ),
        item(
            EDIT,
            ws::BORDER | READ_ONLY | LINES,
            EVENT,
            "",
            [LEFT, 145, WIDTH, 58],
        ),
        item(
            BUTTON,
            ws::TAB_STOP,
            ALL_EVENTS,
            either!("&Ver todos los eventos…", "&View All Events…"),
            [LEFT + WIDTH - 106, 208, 106, 15],
        ),
    ]);
    items
}

/// Makes a list between two texts of a page.
fn list_between(dialog: Window, [above, below]: [u16; 2], view: View, font: usize) -> Table {
    let list = Table::create(dialog, 0);
    list.show(view, false);
    list.window.send(wm::SET_FONT, font, 1);
    let (above, below) = (dialog.item(above).area(), dialog.item(below).area());
    let corner = origin(dialog);
    let left = above.left - corner.x;
    list.window.place(Rect {
        left,
        top: above.bottom - corner.y + 2,
        right: dialog.client().right - left,
        bottom: below.top - corner.y - 6,
    });
    list
}

/// Where the driver comes from. In Windows it is a service, which says it.
fn show_files(dialog: Window, sheet: &Sheet) {
    let service = sheet.text(&key::SERVICE);
    if service.is_empty() {
        return dialog.inform(either!(
            "Este dispositivo no tiene ningún controlador, o no le hace falta.",
            "This device has no driver, or it does not need one."
        ));
    }
    let path = || {
        const CONNECT: u32 = 1;
        const QUERY_CONFIG: u32 = 1;
        let manager = Manager::open(CONNECT).ok()?;
        let service = manager.service(&service, QUERY_CONFIG).ok()?;
        Some(service.configuration().ok()?.path)
    };
    let place = match () {
        _ if is_windrost() && sheet.text(&key::DRIVER_FILE).is_empty() => either!(
            "Forma parte del núcleo de windrost.",
            "It is part of the kernel of windrost."
        )
        .to_owned(),
        _ => path().unwrap_or_default(),
    };
    let lines = [
        (either!("Controlador", "Driver"), service.clone()),
        (
            either!("Proveedor", "Provider"),
            sheet.text(&key::DRIVER_PROVIDER),
        ),
        (
            either!("Versión", "Version"),
            sheet.text(&key::DRIVER_VERSION),
        ),
        (either!("Archivo", "File"), place),
        ("Inf", sheet.text(&key::DRIVER_FILE)),
    ];
    let lines = lines.into_iter().filter(|(_, value)| !value.is_empty());
    let lines: Vec<String> = lines
        .map(|(name, value)| format!("{name}: {value}"))
        .collect();
    dialog.inform(&lines.join("\r\n"));
}

type Procedure = unsafe extern "system" fn(usize, u32, usize, isize) -> isize;

thread_local! {
    /// The one that the dialog had.
    static BEFORE: Cell<Option<Procedure>> = const { Cell::new(None) };
}

/// The texts have the color of the page they are on, which is not that of the dialog.
fn whiten(dialog: Window) {
    const DIALOG_PROCEDURE: i32 = 8;
    // SAFETY: a dialog keeps its procedure there, and the new one calls the one that there was.
    unsafe {
        let new = procedure as Procedure as usize as isize;
        let old = SetWindowLongPtrW(dialog.0, DIALOG_PROCEDURE, new);
        BEFORE.set(std::mem::transmute::<isize, Option<Procedure>>(old));
    }
}

unsafe extern "system" fn procedure(dialog: usize, message: u32, w: usize, l: isize) -> isize {
    const COLOR_OF_TEXT: u32 = 0x138;
    const PAGE: i32 = 5;
    const TEXT: i32 = 8;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetSysColor(which: i32) -> u32;
        fn GetSysColorBrush(which: i32) -> usize;
    }
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn SetBkColor(context: usize, color: u32) -> u32;
        fn SetTextColor(context: usize, color: u32) -> u32;
    }
    // SAFETY: the message brings a context, and the rest goes to the one that there was.
    unsafe {
        if message == COLOR_OF_TEXT {
            SetBkColor(w, GetSysColor(PAGE));
            SetTextColor(w, GetSysColor(TEXT));
            return GetSysColorBrush(PAGE) as isize;
        }
        // The tabs do not paint under the frame of the state, which does not paint its inside.
        if message == wm::ERASE {
            let (dialog, area) = (Window(dialog), Window(dialog).item(FRAME).area());
            let corner = origin(dialog);
            let inside = Rect {
                left: area.left - corner.x,
                top: area.top - corner.y,
                right: area.right - corner.x,
                bottom: area.bottom - corner.y,
            };
            fill(w, dialog.client(), FACE);
            fill(w, inside, PAGE);
            return 1;
        }
        BEFORE
            .get()
            .map_or(0, |before| before(dialog, message, w, l))
    }
}

/// Opens them. `class`: what it is called, and the image of the device.
pub fn open_for(
    owner: Window,
    device: &Device,
    (class, image): (&str, i32),
    font: usize,
    is_elevated: bool,
) -> Outcome {
    let sheet = Sheet::open(&device.id);
    let reserved = model::resources(&device.id);
    let about = [
        (
            either!("Tipo de dispositivo:", "Device type:"),
            class.to_owned(),
        ),
        (
            either!("Fabricante:", "Manufacturer:"),
            or_unknown(sheet.text(&key::MAKER)),
        ),
        (
            either!("Ubicación:", "Location:"),
            or_unknown(sheet.text(&key::LOCATION)),
        ),
    ];
    let absent = || either!("No disponible", "Not available").to_owned();
    let date = match sheet.get(&key::DRIVER_DATE) {
        Some(Value::Time(time)) => words::date(time, false),
        _ => absent(),
    };
    let or_absent = |text: String| if text.is_empty() { absent() } else { text };
    let about_driver = [
        (
            either!("Proveedor del controlador:", "Driver Provider:"),
            or_absent(sheet.text(&key::DRIVER_PROVIDER)),
        ),
        (either!("Fecha del controlador:", "Driver Date:"), date),
        (
            either!("Versión del controlador:", "Driver Version:"),
            or_absent(sheet.text(&key::DRIVER_VERSION)),
        ),
        (
            either!("Firmante digital:", "Digital Signer:"),
            match sheet.text(&key::DRIVER_FILE) {
                inf if inf.is_empty() => absent(),
                inf => ordenes::drivers::signer(&inf).unwrap_or_else(|_| {
                    either!("No está firmado digitalmente", "Not digitally signed").into()
                }),
            },
        ),
    ];
    let mut pages = vec![
        general(device, &about),
        driver(device, &about_driver),
        details(&device.name),
        happened(device),
    ];
    let mut names = vec![
        either!("General", "General"),
        either!("Controlador", "Driver"),
        either!("Detalles", "Details"),
        either!("Eventos", "Events"),
    ];
    if !reserved.is_empty() {
        pages.push(resources(device));
        names.push(either!("Recursos", "Resources"));
    }
    let ids: Vec<Vec<u16>> = pages
        .iter()
        .map(|page| page.iter().map(|one| one.id).collect())
        .collect();
    let mut items: Vec<Item> = pages.into_iter().flatten().collect();
    items.push(accept(either!("Aceptar", "OK"), [139, 246, 54, 15]));
    items.push(item(
        BUTTON,
        ws::TAB_STOP,
        CANCEL,
        either!("Cancelar", "Cancel"),
        [198, 246, 54, 15],
    ));

    let mut properties = known();
    let mut values = Vec::new();
    properties.retain(|(_, key, _)| {
        let value = sheet.get(key);
        let is_there = value.is_some();
        values.extend(value);
        is_there
    });
    let values: Vec<Vec<String>> = values
        .iter()
        .zip(&properties)
        .map(|(value, (_, _, bits))| words::value(value, bits))
        .collect();

    let tabs = Cell::new(None);
    // Each one with the page it is on.
    let tables: OnceCell<Vec<(usize, Table)>> = OnceCell::new();
    const PAGE_OF_EVENTS: usize = 3;
    let found = RefCell::new(events::of(&device.id));
    let waited = Cell::new(0u32);
    let list_events = |list: &Table| {
        let rows = (0..)
            .zip(&*found.borrow())
            .map(|(at, one)| events::row(at, one))
            .collect();
        list.set(rows);
        list.choose_first();
    };
    let shown = Cell::new(None);
    let outcome = Cell::new(Outcome::Nothing);
    let show_value = |dialog: Window| {
        const EMPTY: u32 = 0x184;
        const SET_WIDTH: u32 = 0x194;
        let list = dialog.item(VALUE);
        list.send(EMPTY, 0, 0);
        let lines = values.get(chosen(dialog, PROPERTY));
        let mut widest = 0;
        for line in lines.into_iter().flatten() {
            widest = widest.max(line.chars().count());
            let line = ordenes::registry::wide(line);
            list.send(LIST_ADD, 0, line.as_ptr() as isize);
        }
        // More or less what the widest letters take up.
        list.send(SET_WIDTH, widest * 8, 0);
    };
    let begin = |dialog: Window| {
        const SET_ICON: u32 = 0x170;
        let row = Tabs::create(dialog, TABS, &names, false, font);
        // Around all the pages, up to the buttons.
        row.0.place(Rect {
            left: 8,
            top: 6,
            right: dialog.client().right - 8,
            bottom: dialog.item(OK).area().top - origin(dialog).y - 8,
        });
        whiten(dialog);
        tabs.set(Some(row));
        let large = icons::large(image);
        for page in [GENERAL, DRIVER, DETAILS, EVENTS, RESOURCES] {
            dialog.item(page + ICON).send(SET_ICON, large, 0);
        }
        dialog.item(STATE).set_text(&words::state(device));
        let has_driver = !sheet.text(&key::SERVICE).is_empty();
        set_enabled(dialog.item(FILES), has_driver);
        set_enabled(dialog.item(UPDATE), device.is_present);
        let can_switch = device.can_disable() || device.is_disabled();
        set_enabled(dialog.item(SWITCH), can_switch);
        set_enabled(dialog.item(ROLL_BACK), model::has_previous(device));
        set_enabled(dialog.item(UNINSTALL), has_installed(device));
        let names = properties.iter().map(|one| one.0);
        put_choices(dialog.item(PROPERTY), names, 0);
        show_value(dialog);
        const EVERY: u32 = 200;
        let list = list_between(dialog, [EVENTS + 2, EVENTS + 3], View::DeviceEvents, font);
        list_events(&list);
        let mut lists = vec![(PAGE_OF_EVENTS, list)];
        if !reserved.is_empty() {
            let between = [RESOURCES + 2, RESOURCES + 3];
            let list = list_between(dialog, between, View::Resources, font);
            list.set(reserved.iter().map(row_of).collect());
            lists.push((ids.len() - 1, list));
        }
        _ = tables.set(lists);
        set_enabled(dialog.item(ALL_EVENTS), events::has_viewer());
        // SAFETY: the dialog is from here.
        unsafe { SetTimer(dialog.0, 1, EVERY, 0) };
        // Also behind the lists, which have been the last ones.
        row.0.put_behind();
        show_page(dialog, &ids, 0);
    };
    let mut act = |dialog: Window, id: u16| {
        let perform = |action: Action| {
            let result = perform(dialog, device, action, is_elevated);
            outcome.set(result);
            // What it shows is no longer true, or it is opened again.
            (result != Outcome::Nothing).then_some(1)
        };
        match id {
            TABS => {
                let at = tabs.get().map_or(0, Tabs::chosen);
                show_page(dialog, &ids, at);
                for (page, table) in tables.get().into_iter().flatten() {
                    set_visible(table.window, at == *page);
                }
            }
            TICK => {
                // The event that is selected is seen whole.
                let (_, table) = tables.get()?.first()?;
                // They are written shortly after the device appears.
                const TURNS: u32 = 10;
                waited.set(waited.get() + 1);
                if found.borrow().is_empty() && waited.get().is_multiple_of(TURNS) {
                    let new = events::of(&device.id);
                    if !new.is_empty() {
                        found.replace(new);
                        list_events(table);
                    }
                }
                let chosen = table.chosen().pop();
                let chosen = chosen.and_then(|one| one.0.parse::<usize>().ok());
                if chosen != shown.replace(chosen) {
                    let found = found.borrow();
                    let event = chosen.and_then(|at| found.get(at));
                    let text = event.map(ordenes::events::messages::text_or_data);
                    dialog.item(EVENT).set_text(&text.unwrap_or_default());
                }
            }
            ALL_EVENTS => events::open_viewer(dialog, &device.id),
            PROPERTY => show_value(dialog),
            FILES => show_files(dialog, &sheet),
            UPDATE => return perform(Action::Update),
            ROLL_BACK => return perform(Action::RollBack),
            UNINSTALL => return perform(Action::Uninstall),
            SWITCH if device.is_disabled() => return perform(Action::Enable),
            SWITCH => return perform(Action::Disable),
            FIX => return perform(fix(device)?.1),
            OK => return Some(1),
            _ => {}
        }
        None
    };
    let title = either!(
        format!("Propiedades: {}", device.name),
        format!("{} Properties", device.name)
    );
    open(owner, &title, SIZE, &items, &begin, &mut act);
    outcome.get()
}

/// Where the inside of a window starts on the screen.
fn origin(window: Window) -> Point {
    let (on_screen, inside) = (mouse(), window.mouse());
    Point {
        x: on_screen.x - inside.x,
        y: on_screen.y - inside.y,
    }
}

fn row_of(resource: &Resource) -> Row {
    let kind = words::kind(resource);
    let setting = words::resource(resource);
    Row {
        thing: Thing(format!("{kind} {setting}")),
        cells: vec![RowCell(kind.into()), RowCell(setting)],
        image: -1,
        time: 0,
    }
}
