//! The dialogs of the event log: one of its events, and how one of the logs is.

use crate::event_filter::Filter;
use crate::form::*;
use crate::native::*;
use crate::paint::set_enabled;
use crate::viewer;
use ordenes::either;
use ordenes::events::{self, Event, Info, messages};
use ordenes::tasks::words::date_text;
use std::cell::Cell;

const MESSAGE: u16 = 100;
const DATA: u16 = 101;
const PREVIOUS: u16 = 102;
const NEXT: u16 = 103;
const COPY: u16 = 104;
const AS_XML: u16 = 105;

const ENABLED: u16 = 110;
const LARGEST: u16 = 111;
const CLEAR: u16 = 112;

/// Text that can be selected but not changed.
const SHOWN: u32 = ws::BORDER | ws::VSCROLL | ws::TAB_STOP | READ_ONLY | 0x4 | 0x40;
const BARE: u32 = ws::TAB_STOP | READ_ONLY | AUTO_HSCROLL;

/// What goes under the text of an event, a line for each thing.
pub fn data_of(event: &Event) -> String {
    let words = event.words();
    let audit = [events::AUDIT_SUCCESS, events::AUDIT_FAILURE];
    let mut words: Vec<&str> = words;
    if audit.iter().any(|bit| event.keywords & bit != 0) {
        words.push(messages::level_text(event));
    }
    words.dedup();
    let user = match event.user.as_str() {
        "" => either!("No disponible", "N/A").to_owned(),
        sid => ordenes::registry::account(sid),
    };
    let lines = [
        (
            either!("Registro", "Log Name"),
            viewer::name_of(&event.channel),
        ),
        (either!("Origen", "Source"), event.provider.clone()),
        (either!("Id. del evento", "Event ID"), event.id.to_string()),
        (
            either!("Nivel", "Level"),
            messages::level_text(event).into(),
        ),
        (
            either!("Registrado", "Logged"),
            date_text(events::local_seconds(event.time)),
        ),
        (
            either!("Categoría de la tarea", "Task Category"),
            viewer::category_of(event),
        ),
        (either!("Palabras clave", "Keywords"), words.join(", ")),
        (either!("Usuario", "User"), user),
        (either!("Equipo", "Computer"), event.computer.clone()),
    ];
    let lines = lines.map(|(name, value)| format!("{name}: {value}"));
    lines.join("\r\n")
}

/// The XML with a line for each part, which is easier to read.
fn xml_of(event: &Event) -> String {
    let xml = event.rendered_xml();
    // The texts do not have these marks: there they are written in another way.
    xml.replace("><", ">\r\n<")
}

/// Shows one of them, and lets the others be seen. Returns the place of the last one seen.
pub fn show_event(owner: Window, all: &[Event], at: usize) -> usize {
    let place = Cell::new(at);
    let is_xml = Cell::new(false);
    let button = |id, text, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let items = [
        item(EDIT, SHOWN, MESSAGE, "", [10, 10, 330, 130]),
        item(EDIT, SHOWN, DATA, "", [10, 146, 330, 82]),
        button(
            PREVIOUS,
            either!("&Anterior", "&Previous"),
            [10, 236, 54, 15],
        ),
        button(NEXT, either!("&Siguiente", "&Next"), [68, 236, 54, 15]),
        button(COPY, either!("&Copiar", "&Copy"), [126, 236, 54, 15]),
        button(AS_XML, either!("&Ver XML", "&XML View"), [184, 236, 54, 15]),
        item(
            BUTTON,
            ws::TAB_STOP | DEFAULT_BUTTON,
            CANCEL,
            either!("Cerrar", "Close"),
            [286, 236, 54, 15],
        ),
    ];
    let put = |dialog: Window| {
        let event = &all[place.get()];
        let text = match is_xml.get() {
            true => xml_of(event),
            false => messages::text_or_data(event),
        };
        dialog.item(MESSAGE).set_text(&text);
        dialog.item(DATA).set_text(&data_of(event));
        dialog.item(AS_XML).set_text(match is_xml.get() {
            true => either!("&Ver texto", "Te&xt View"),
            false => either!("&Ver XML", "&XML View"),
        });
        set_enabled(dialog.item(PREVIOUS), place.get() > 0);
        set_enabled(dialog.item(NEXT), place.get() + 1 < all.len());
    };
    let mut act = |dialog: Window, id: u16| {
        match id {
            PREVIOUS if place.get() > 0 => place.set(place.get() - 1),
            NEXT if place.get() + 1 < all.len() => place.set(place.get() + 1),
            AS_XML => is_xml.set(!is_xml.get()),
            COPY => {
                let event = &all[place.get()];
                let (text, data) = (messages::text_or_data(event), data_of(event));
                dialog.copy(&format!("{data}\r\n\r\n{text}\r\n\r\n{}\r\n", event.xml()));
                return None;
            }
            _ => return None,
        }
        put(dialog);
        None
    };
    let title = either!("Propiedades del evento", "Event Properties");
    open(owner, title, [350, 259], &items, &put, &mut act);
    place.get()
}

/// What can be done with a log from its properties.
pub enum Change {
    Clear,
    /// Whether it is enabled and its largest size, if they are others.
    Settings(Option<bool>, Option<u64>),
}

fn size_text(size: u64) -> String {
    const KB: u64 = 1024;
    match size {
        size if size < KB => format!("{size} bytes"),
        size if size < KB * KB => format!("{} KB", size / KB),
        size => format!("{:.1} MB", size as f64 / (KB * KB) as f64),
    }
}

/// How a log is. `None` if there is nothing to change.
pub fn ask_log(owner: Window, name: &str, info: &Info) -> Option<Change> {
    const SMALLEST: u64 = 1024;
    const MOST: u64 = 4_194_240;
    let date = |time: u64| match time {
        0 => "—".to_owned(),
        time => date_text(events::local_seconds(time)),
    };
    let (created, written) = (date(info.created), date(info.written));
    let (size, count) = (size_text(info.size), info.count.to_string());
    let rows = [
        (either!("Nombre:", "Full Name:"), name),
        (either!("Archivo:", "Log path:"), info.file.as_str()),
        (either!("Tamaño:", "Log size:"), size.as_str()),
        (either!("Eventos:", "Events:"), count.as_str()),
        (either!("Creado:", "Created:"), created.as_str()),
        (either!("Modificado:", "Modified:"), written.as_str()),
    ];
    let button = |id, text, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let mut items = Vec::new();
    for (at, (title, value)) in rows.into_iter().enumerate() {
        let top = 10 + at as i16 * 15;
        items.push(label(title, [10, top + 1, 60, 10]));
        items.push(item(EDIT, BARE, TICK, value, [72, top, 208, 12]));
    }
    items.extend([
        check(
            either!("&Habilitar registro", "&Enable logging"),
            ENABLED,
            [10, 104, 200, 10],
        ),
        label(
            either!("&Tamaño máximo (KB):", "Ma&ximum log size (KB):"),
            [10, 122, 90, 10],
        ),
        field(ws::TAB_STOP, LARGEST, [104, 120, 60, 13]),
        label(
            either!(
                "Cuando se llena, se quitan los eventos más antiguos.",
                "When it is full, the oldest events are removed."
            ),
            [10, 138, 270, 10],
        ),
        button(
            CLEAR,
            either!("&Vaciar registro", "Clea&r Log"),
            [10, 156, 66, 15],
        ),
        accept(either!("Aceptar", "OK"), [167, 156, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [226, 156, 54, 15]),
    ]);
    let old = info.largest / 1024;
    let start = |dialog: Window| {
        set_checked(dialog, ENABLED, info.is_enabled);
        // Those of always cannot be turned off.
        set_enabled(dialog.item(ENABLED), !info.is_classic);
        dialog.item(LARGEST).set_text(&old.to_string());
    };
    let mut found = None;
    let mut act = |dialog: Window, id: u16| {
        match id {
            CLEAR => {
                found = Some(Change::Clear);
                return Some(1);
            }
            OK => {
                let size = dialog.item(LARGEST).text().trim().parse().ok();
                let Some(size) = size.filter(|size| (SMALLEST..=MOST).contains(size)) else {
                    dialog.error(&either!(
                        format!("El tamaño máximo tiene que estar entre {SMALLEST} y {MOST} KB."),
                        format!("The maximum size has to be between {SMALLEST} and {MOST} KB.")
                    ));
                    return None;
                };
                let is_enabled = is_checked(dialog, ENABLED);
                let is_enabled = (is_enabled != info.is_enabled).then_some(is_enabled);
                let size = (size != old).then_some(size * 1024);
                if is_enabled.is_some() || size.is_some() {
                    found = Some(Change::Settings(is_enabled, size));
                }
                return Some(1);
            }
            _ => {}
        }
        None
    };
    let title = either!("Propiedades del registro", "Log Properties");
    open(owner, title, [290, 179], &items, &start, &mut act);
    found
}

/// The filter that the user wants, starting from another.
pub fn ask_filter(owner: Window, old: &Filter) -> Option<Filter> {
    old.ask(owner)
}
