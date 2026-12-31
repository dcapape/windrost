//! The properties of a task: all of what it has can be changed here, and its history is seen. The
//! pages are in the same dialog, and only one is seen.

use crate::action_dialog;
use crate::form::*;
use crate::icons;
use crate::native::*;
use crate::paint::{set_enabled, set_visible};
use crate::properties::{
    COMBO, DROP_DOWN, LIST, LIST_ADD, chosen, put_choices, show_page, text as note,
};
use crate::rows::{Cell as Text, Row, Thing, View};
use crate::schedule;
use crate::table::Table;
use crate::tabs::Tabs;
use crate::trigger_dialog::{self, minutes_text, read_minutes};
use ordenes::either;
use ordenes::events::{self, Event, Walk, level, messages, query::Query};
use ordenes::tasks::definition::{Instances, Task};
use ordenes::tasks::words::{date_text, trigger_text};
use ordenes::tasks::{self, user_sid};
use std::cell::{Cell, OnceCell, RefCell};

const TABS: u16 = 50;
/// Each page has a hundred numbers.
const PAGE: u16 = 100;
const GENERAL: u16 = PAGE;
const AUTHOR: u16 = GENERAL + 20;
const DESCRIPTION: u16 = GENERAL + 21;
const AS_USER: u16 = GENERAL + 22;
const AS_SYSTEM: u16 = GENERAL + 23;
const HIGHEST: u16 = GENERAL + 24;
const HIDDEN: u16 = GENERAL + 25;
/// The lists: each one with its buttons after it.
const TRIGGERS: u16 = 2 * PAGE;
const ACTIONS: u16 = 3 * PAGE;
const ADD: u16 = 1;
const EDIT_ONE: u16 = 2;
const REMOVE: u16 = 3;
const MOVE_UP: u16 = 4;
const MOVE_DOWN: u16 = 5;
const CONDITIONS: u16 = 4 * PAGE;
const ONLY_IF_IDLE: u16 = CONDITIONS + 20;
const IDLE_FOR: u16 = CONDITIONS + 21;
const IDLE_WAIT: u16 = CONDITIONS + 22;
const STOP_ON_USE: u16 = CONDITIONS + 23;
const RESTART_ON_IDLE: u16 = CONDITIONS + 24;
const NOT_ON_BATTERIES: u16 = CONDITIONS + 25;
const STOP_ON_BATTERIES: u16 = CONDITIONS + 26;
const NEEDS_NETWORK: u16 = CONDITIONS + 27;
const SETTINGS: u16 = 5 * PAGE;
const ON_DEMAND: u16 = SETTINGS + 20;
const WHEN_AVAILABLE: u16 = SETTINGS + 21;
const RETRY_AFTER: u16 = SETTINGS + 22;
const RETRY_COUNT: u16 = SETTINGS + 23;
const LIMIT: u16 = SETTINGS + 24;
const DELETE_AFTER: u16 = SETTINGS + 25;
const DELETES: u16 = SETTINGS + 26;
const INSTANCES: u16 = SETTINGS + 27;
const HISTORY: u16 = 6 * PAGE;
const EVENT: u16 = HISTORY + 20;
const REFRESH: u16 = HISTORY + 21;

const SIZE: [i16; 2] = [330, 262];
const SYSTEM_SID: &str = "S-1-5-18";
/// What is seen of the history, from the last one.
const MOST_EVENTS: usize = 500;

const LIST_CLEAR: u32 = 0x184;
const LIST_SET: u32 = 0x186;
const LIST_GET: u32 = 0x188;

fn instances() -> [(Instances, &'static str); 4] {
    [
        (
            Instances::IgnoreNew,
            either!("No empezar otra", "Do not start a new instance"),
        ),
        (
            Instances::Parallel,
            either!("Ejecutar otra a la vez", "Run a new instance in parallel"),
        ),
        (
            Instances::Queue,
            either!("Ponerla en cola", "Queue a new instance"),
        ),
        (
            Instances::StopExisting,
            either!(
                "Detener la que está en marcha",
                "Stop the existing instance"
            ),
        ),
    ]
}

fn button(id: u16, text: &str, area: [i16; 4]) -> Item<'_> {
    item(BUTTON, ws::TAB_STOP, id, text, area)
}

fn written(id: u16, area: [i16; 4]) -> Item<'static> {
    field(ws::TAB_STOP, id, area)
}

fn general<'a>(name: &'a str, folder: &'a str, user: &'a str) -> Vec<Item<'a>> {
    let radio = |id, text, area| item(BUTTON, ws::TAB_STOP | AUTO_RADIO, id, text, area);
    vec![
        note(GENERAL, either!("Nombre:", "Name:"), [10, 28, 60, 10]),
        note(GENERAL + 1, name, [74, 28, 246, 10]),
        note(
            GENERAL + 2,
            either!("Ubicación:", "Location:"),
            [10, 42, 60, 10],
        ),
        note(GENERAL + 3, folder, [74, 42, 246, 10]),
        note(GENERAL + 4, either!("Autor:", "Author:"), [10, 57, 60, 10]),
        written(AUTHOR, [74, 55, 246, 13]),
        note(
            GENERAL + 5,
            either!("&Descripción:", "&Description:"),
            [10, 74, 60, 10],
        ),
        item(
            EDIT,
            ws::BORDER | ws::VSCROLL | ws::TAB_STOP | MULTI_LINE,
            DESCRIPTION,
            "",
            [74, 72, 246, 60],
        ),
        note(
            GENERAL + 6,
            either!(
                "Se ejecuta con la cuenta:",
                "When running the task, use the account:"
            ),
            [10, 142, 200, 10],
        ),
        radio(AS_USER, user, [20, 154, 200, 11]),
        radio(AS_SYSTEM, "SYSTEM", [20, 167, 200, 11]),
        check(
            either!(
                "Ejecutar con los derechos de un administrador",
                "Run with &highest privileges"
            ),
            HIGHEST,
            [10, 186, 300, 11],
        ),
        check(either!("&Oculta", "Hidd&en"), HIDDEN, [10, 200, 300, 11]),
    ]
}

/// A list and what can be done with it.
fn listed(page: u16, title: &'static str, is_sorted: bool) -> Vec<Item<'static>> {
    const NOTIFIES: u32 = 1;
    let style = ws::BORDER | ws::VSCROLL | ws::TAB_STOP | NOTIFIES | 0x100;
    let mut items = vec![
        note(page + 10, title, [10, 28, 310, 10]),
        item(LIST, style, page, "", [10, 40, 310, 160]),
        button(page + ADD, either!("&Nuevo…", "&New…"), [10, 206, 54, 15]),
        button(
            page + EDIT_ONE,
            either!("&Editar…", "&Edit…"),
            [68, 206, 54, 15],
        ),
        button(
            page + REMOVE,
            either!("E&liminar", "&Delete"),
            [126, 206, 54, 15],
        ),
    ];
    if is_sorted {
        items.push(button(
            page + MOVE_UP,
            either!("&Subir", "Move &up"),
            [204, 206, 56, 15],
        ));
        items.push(button(
            page + MOVE_DOWN,
            either!("&Bajar", "Move do&wn"),
            [264, 206, 56, 15],
        ));
    }
    items
}

fn conditions() -> Vec<Item<'static>> {
    let minutes = either!("minutos", "minutes");
    vec![
        check(
            either!(
                "Empezar solo si nadie usa el &equipo desde hace:",
                "Start only if the &computer is idle for:"
            ),
            ONLY_IF_IDLE,
            [10, 30, 200, 11],
        ),
        written(IDLE_FOR, [214, 29, 36, 13]),
        note(CONDITIONS, minutes, [254, 31, 60, 10]),
        note(
            CONDITIONS + 1,
            either!("Esperar a que nadie lo use durante:", "Wait for idle for:"),
            [22, 47, 188, 10],
        ),
        written(IDLE_WAIT, [214, 45, 36, 13]),
        note(CONDITIONS + 2, minutes, [254, 47, 60, 10]),
        check(
            either!(
                "Detenerla si vuelve a usarse",
                "Stop if the computer ceases to be idle"
            ),
            STOP_ON_USE,
            [22, 62, 290, 11],
        ),
        check(
            either!(
                "Volver a empezar si deja de usarse otra vez",
                "Restart if the idle state resumes"
            ),
            RESTART_ON_IDLE,
            [22, 75, 290, 11],
        ),
        check(
            either!(
                "Empezar solo si el equipo está &conectado a la corriente",
                "Start only if the computer is on &AC power"
            ),
            NOT_ON_BATTERIES,
            [10, 98, 300, 11],
        ),
        check(
            either!(
                "Detenerla si pasa a usar la batería",
                "Stop if the computer switches to battery power"
            ),
            STOP_ON_BATTERIES,
            [10, 111, 300, 11],
        ),
        check(
            either!(
                "Empezar solo si hay &red",
                "Start only if a &network connection is available"
            ),
            NEEDS_NETWORK,
            [10, 134, 300, 11],
        ),
    ]
}

fn settings() -> Vec<Item<'static>> {
    let minutes = either!("minutos", "minutes");
    vec![
        check(
            either!(
                "Se puede ejecutar cuando se &pida",
                "Allow the task to be run on &demand"
            ),
            ON_DEMAND,
            [10, 30, 300, 11],
        ),
        check(
            either!(
                "Ejecutarla en cuanto se pueda si no empezó a su &hora",
                "Run the task as soon as possible after a scheduled start is &missed"
            ),
            WHEN_AVAILABLE,
            [10, 44, 300, 11],
        ),
        note(
            SETTINGS,
            either!(
                "Si falla, volver a empezar cada:",
                "If the task fails, restart every:"
            ),
            [10, 64, 140, 10],
        ),
        written(RETRY_AFTER, [152, 62, 36, 13]),
        note(SETTINGS + 1, minutes, [192, 64, 34, 10]),
        note(SETTINGS + 2, either!("hasta", "up to"), [228, 64, 24, 10]),
        written(RETRY_COUNT, [254, 62, 30, 13]),
        note(SETTINGS + 3, either!("veces", "times"), [288, 64, 30, 10]),
        note(
            SETTINGS + 4,
            either!(
                "Detenerla si dura más de:",
                "Stop the task if it runs longer than:"
            ),
            [10, 82, 140, 10],
        ),
        written(LIMIT, [152, 80, 36, 13]),
        note(SETTINGS + 5, minutes, [192, 82, 60, 10]),
        check(
            either!(
                "Eliminarla cuando ya no vaya a empezar más, al cabo de:",
                "Delete it when it is not scheduled to run again, after:"
            ),
            DELETES,
            [10, 101, 210, 11],
        ),
        written(DELETE_AFTER, [224, 100, 36, 13]),
        note(SETTINGS + 6, minutes, [264, 102, 50, 10]),
        note(
            SETTINGS + 7,
            either!(
                "Si ya está en marcha cuando tiene que empezar:",
                "If the task is already running, then:"
            ),
            [10, 124, 300, 10],
        ),
        item(COMBO, DROP_DOWN, INSTANCES, "", [10, 136, 200, 80]),
    ]
}

fn history() -> Vec<Item<'static>> {
    vec![
        // The list is made afterwards, above this.
        item(
            EDIT,
            ws::BORDER | ws::VSCROLL | READ_ONLY | 0x4,
            EVENT,
            "",
            [10, 158, 310, 44],
        ),
        button(
            REFRESH,
            either!("Ac&tualizar", "&Refresh"),
            [10, 206, 60, 15],
        ),
    ]
}

/// The last events of a task, the newest one first.
fn events_of(path: &str) -> ordenes::manager::Answer<Vec<Event>> {
    let query = Query::parse(events::TASKS, "*").unwrap_or_else(|| unreachable!());
    let mut walk = Walk::new(query, true)?;
    let mut found = Vec::new();
    while let Some(event) = walk.take()? {
        let is_own = event
            .value("TaskName")
            .is_some_and(|name| name.eq_ignore_ascii_case(path));
        if is_own {
            found.push(event);
            if found.len() == MOST_EVENTS {
                break;
            }
        }
    }
    Ok(found)
}

fn row(at: usize, event: &Event) -> Row {
    let cells = [
        messages::level_text(event).into(),
        date_text(events::local_seconds(event.time)),
        event.id.to_string(),
        messages::text_or_data(event).replace(['\r', '\n'], " "),
    ];
    Row {
        cells: cells.map(Text).into(),
        image: match event.level {
            level::CRITICAL | level::ERROR | level::WARNING => icons::OLD_TASK,
            _ => icons::TASK,
        },
        thing: Thing(at.to_string()),
        time: event.time,
    }
}

/// Puts the texts in a list again, with one selected.
fn put_list(list: Window, texts: &[String], at: usize) {
    list.send(LIST_CLEAR, 0, 0);
    for text in texts {
        let text = ordenes::registry::wide(text);
        list.send(LIST_ADD, 0, text.as_ptr() as isize);
    }
    if !texts.is_empty() {
        list.send(LIST_SET, at.min(texts.len() - 1), 0);
    }
}

fn put_lists(dialog: Window, task: &Task, at: [usize; 2]) {
    let triggers: Vec<String> = task.triggers.iter().map(trigger_text).collect();
    let action = |one: &ordenes::tasks::definition::Action| {
        format!("{} {}", one.program, one.arguments)
            .trim()
            .to_owned()
    };
    let actions: Vec<String> = task.actions.iter().map(action).collect();
    for ((page, texts), at) in [(TRIGGERS, triggers), (ACTIONS, actions)].iter().zip(at) {
        put_list(dialog.item(*page), texts, at);
        for id in [EDIT_ONE, REMOVE] {
            set_enabled(dialog.item(page + id), !texts.is_empty());
        }
    }
    for id in [MOVE_UP, MOVE_DOWN] {
        set_enabled(dialog.item(ACTIONS + id), task.actions.len() > 1);
    }
}

fn put(dialog: Window, task: &Task) {
    dialog.item(AUTHOR).set_text(&task.author);
    dialog.item(DESCRIPTION).set_text(&task.description);
    let is_mine = task.group.is_empty() && (task.user.is_empty() || is_me(&task.user));
    if is_mine {
        set_checked(dialog, AS_USER, true);
    } else if is_system(&task.user) {
        set_checked(dialog, AS_SYSTEM, true);
    }
    let one = &task.settings;
    let checks = [
        (HIGHEST, task.is_highest),
        (HIDDEN, one.is_hidden),
        (ONLY_IF_IDLE, one.only_if_idle),
        (STOP_ON_USE, one.stop_on_idle_end),
        (RESTART_ON_IDLE, one.restart_on_idle),
        (NOT_ON_BATTERIES, one.not_on_batteries),
        (STOP_ON_BATTERIES, one.stop_on_batteries),
        (NEEDS_NETWORK, one.needs_network),
        (ON_DEMAND, one.on_demand),
        (WHEN_AVAILABLE, one.start_when_available),
        (DELETES, one.delete_after.is_some()),
    ];
    for (id, value) in checks {
        set_checked(dialog, id, value);
    }
    let spans = [
        (IDLE_FOR, one.idle_duration),
        (IDLE_WAIT, one.idle_wait),
        (RETRY_AFTER, one.restart_interval),
        (LIMIT, one.limit),
        (DELETE_AFTER, one.delete_after.unwrap_or(0)),
    ];
    for (id, value) in spans {
        dialog.item(id).set_text(&minutes_text(value));
    }
    let count = match one.restart_count {
        0 => String::new(),
        count => count.to_string(),
    };
    dialog.item(RETRY_COUNT).set_text(&count);
    let all = instances();
    let at = all
        .iter()
        .position(|(one, _)| *one == task.settings.instances);
    put_choices(
        dialog.item(INSTANCES),
        all.iter().map(|one| one.1),
        at.unwrap_or(0),
    );
}

fn is_me(user: &str) -> bool {
    let name = std::env::var("USERNAME").unwrap_or_default();
    let own = user.rsplit('\\').next().unwrap_or(user);
    user == user_sid() || own.eq_ignore_ascii_case(&name)
}

fn is_system(user: &str) -> bool {
    user == SYSTEM_SID || user.to_uppercase().ends_with("SYSTEM")
}

/// What is written in the dialog, over what there was, or what is wrong.
fn read(dialog: Window, old: &Task) -> Result<Task, &'static str> {
    let is = |id: u16| is_checked(dialog, id);
    let text = |id: u16| dialog.item(id).text().trim().to_owned();
    let minutes = |id: u16| {
        read_minutes(&text(id)).ok_or(either!(
            "Los minutos tienen que ser números.",
            "The minutes have to be numbers."
        ))
    };
    if old.actions.is_empty() {
        return Err(either!(
            "La tarea tiene que abrir algún programa.",
            "The task has to start a program."
        ));
    }
    let mut new = old.clone();
    new.author = text(AUTHOR);
    new.description = text(DESCRIPTION);
    if is(AS_USER) && !old.user.is_empty() && !is_me(&old.user)
        || is(AS_USER) && !old.group.is_empty()
    {
        (new.user, new.logon) = (user_sid().into(), "InteractiveToken".into());
        new.group.clear();
    } else if is(AS_SYSTEM) && !is_system(&old.user) {
        new.user = SYSTEM_SID.into();
        new.logon.clear();
        new.group.clear();
    }
    new.is_highest = is(HIGHEST);
    let one = &mut new.settings;
    one.is_hidden = is(HIDDEN);
    one.only_if_idle = is(ONLY_IF_IDLE);
    one.stop_on_idle_end = is(STOP_ON_USE);
    one.restart_on_idle = is(RESTART_ON_IDLE);
    one.not_on_batteries = is(NOT_ON_BATTERIES);
    one.stop_on_batteries = is(STOP_ON_BATTERIES);
    one.needs_network = is(NEEDS_NETWORK);
    one.on_demand = is(ON_DEMAND);
    one.start_when_available = is(WHEN_AVAILABLE);
    one.idle_duration = minutes(IDLE_FOR)?;
    one.idle_wait = minutes(IDLE_WAIT)?;
    one.limit = minutes(LIMIT)?;
    one.restart_interval = minutes(RETRY_AFTER)?;
    let count = text(RETRY_COUNT);
    one.restart_count = match count.as_str() {
        "" => 0,
        count => count.parse::<u16>().map(i64::from).map_err(|_| {
            either!(
                "Cuántas veces vuelve a empezar tiene que ser un número.",
                "How many times it restarts has to be a number."
            )
        })?,
    };
    if (one.restart_interval > 0) != (one.restart_count > 0) {
        return Err(either!(
            "Para que vuelva a empezar si falla hacen falta los minutos y las veces.",
            "To restart it if it fails, both the minutes and the times are needed."
        ));
    }
    one.delete_after = is(DELETES).then(|| minutes(DELETE_AFTER)).transpose()?;
    if one.delete_after.is_some() && new.triggers.iter().all(|one| one.end.is_none()) {
        return Err(either!(
            "Para eliminarla sola, alguno de sus desencadenadores tiene que caducar.",
            "To delete it on its own, one of its triggers has to expire."
        ));
    }
    one.instances = instances()[chosen(dialog, INSTANCES)].0;
    Ok(new)
}

/// Opens them. Whether something has been changed, or why it could not be.
pub fn open_for(owner: Window, path: &str, font: usize) -> Result<bool, u32> {
    let (_, xml) = tasks::get(path)?;
    let old = Task::parse(&xml)?;
    let task = RefCell::new(old.clone());
    let (folder, name) = path.rsplit_once('\\').unwrap_or_default();
    let folder = if folder.is_empty() { "\\" } else { folder };
    let own = |variable: &str| std::env::var(variable).unwrap_or_default();
    let user = format!(r"{}\{}", own("COMPUTERNAME"), own("USERNAME"));
    let pages = [
        general(name, folder, &user),
        listed(
            TRIGGERS,
            either!("La tarea empieza cuando:", "The task starts when:"),
            false,
        ),
        listed(
            ACTIONS,
            either!(
                "La tarea abre estos programas, uno detrás de otro:",
                "The task starts these programs, one after another:"
            ),
            true,
        ),
        conditions(),
        settings(),
        history(),
    ];
    const PAGE_OF_HISTORY: usize = 5;
    let ids: Vec<Vec<u16>> = pages
        .iter()
        .map(|page| page.iter().map(|one| one.id).collect())
        .collect();
    let mut items: Vec<Item> = pages.into_iter().flatten().collect();
    items.push(accept(either!("Aceptar", "OK"), [206, 240, 54, 15]));
    items.push(button(
        CANCEL,
        either!("Cancelar", "Cancel"),
        [266, 240, 54, 15],
    ));

    let tabs = Cell::new(None);
    let table: OnceCell<Table> = OnceCell::new();
    let found: RefCell<Vec<Event>> = RefCell::default();
    let shown = Cell::new(None);
    let refresh = |dialog: Window| {
        let Some(table) = table.get() else {
            return;
        };
        let new = match events_of(path) {
            Ok(new) => new,
            Err(code) => return dialog.item(EVENT).set_text(&schedule::words(code)),
        };
        table.set(
            new.iter()
                .enumerate()
                .map(|(at, one)| row(at, one))
                .collect(),
        );
        *found.borrow_mut() = new;
        shown.set(None);
        table.choose_first();
    };
    let begin = |dialog: Window| {
        const EVERY: u32 = 200;
        let names = [
            either!("General", "General"),
            either!("Desencadenadores", "Triggers"),
            either!("Acciones", "Actions"),
            either!("Condiciones", "Conditions"),
            either!("Configuración", "Settings"),
            either!("Historial", "History"),
        ];
        let row = Tabs::create(dialog, TABS, &names, false, font);
        row.0.place(Rect {
            left: 8,
            top: 6,
            right: dialog.client().right - 8,
            bottom: 34,
        });
        tabs.set(Some(row));
        let list = Table::create(dialog, icons::load());
        list.window.send(wm::SET_FONT, font, 1);
        list.show(View::History, false);
        // As wide as the text below, and up to it.
        let text = dialog.item(EVENT);
        let (area, whole) = (text.area(), dialog.area());
        let client = dialog.client();
        let border = (whole.right - whole.left - client.right) / 2;
        let title = whole.bottom - whole.top - client.bottom - border;
        list.window.place(Rect {
            left: area.left - whole.left - border,
            top: 44,
            right: area.right - whole.left - border,
            bottom: area.top - whole.top - title - 6,
        });
        _ = table.set(list);
        put(dialog, &task.borrow());
        put_lists(dialog, &task.borrow(), [0, 0]);
        show_page(dialog, &ids, 0);
        // SAFETY: the dialog is from here.
        unsafe { SetTimer(dialog.0, 1, EVERY, 0) };
    };
    let mut problem = None;
    let is_changed = Cell::new(false);
    let mut act = |dialog: Window, id: u16| {
        const DENIED: u32 = 5;
        let selected = |page: u16| dialog.item(page).send(LIST_GET, 0, 0).max(0) as usize;
        let mut at = [selected(TRIGGERS), selected(ACTIONS)];
        let mut own = task.borrow_mut();
        match id {
            TABS => {
                let at = tabs.get().map_or(0, Tabs::chosen);
                show_page(dialog, &ids, at);
                if let Some(table) = table.get() {
                    set_visible(table.window, at == PAGE_OF_HISTORY);
                }
                if at == PAGE_OF_HISTORY {
                    refresh(dialog);
                }
                return None;
            }
            TICK => {
                // The event that is selected is seen whole.
                let chosen = table.get().and_then(|table| table.chosen().pop());
                let chosen = chosen.and_then(|one| one.0.parse::<usize>().ok());
                if chosen != shown.replace(chosen)
                    && let Some(event) = chosen.and_then(|at| found.borrow().get(at).cloned())
                {
                    let text = messages::text_or_data(&event);
                    dialog.item(EVENT).set_text(&text);
                }
                return None;
            }
            REFRESH => {
                refresh(dialog);
                return None;
            }
            OK => {
                let new = match read(dialog, &own) {
                    Ok(new) => new,
                    Err(problem) => {
                        dialog.error(problem);
                        return None;
                    }
                };
                if new == old {
                    return Some(1);
                }
                match tasks::register(path, &new.write(), tasks::UPDATE) {
                    Ok(()) => {
                        is_changed.set(true);
                        return Some(1);
                    }
                    // Whoever opened it may be able to do something about it.
                    Err(code) if code & 0xFFFF == DENIED => {
                        problem = Some(code);
                        return Some(1);
                    }
                    Err(code) => dialog.error(&schedule::words(code)),
                }
                return None;
            }
            _ => {}
        }
        // With two clicks it is changed: the list only notifies of the selection, and of nothing
        // else is this called.
        let (page, what) = (id / PAGE * PAGE, id % PAGE);
        match (page, what) {
            (TRIGGERS, ADD) => match trigger_dialog::ask(dialog, None) {
                Some(new) => {
                    own.triggers.push(new);
                    at[0] = own.triggers.len() - 1;
                }
                None => return None,
            },
            (TRIGGERS, EDIT_ONE) if at[0] < own.triggers.len() => {
                match trigger_dialog::ask(dialog, Some(&own.triggers[at[0]])) {
                    Some(new) => own.triggers[at[0]] = new,
                    None => return None,
                }
            }
            (TRIGGERS, REMOVE) if at[0] < own.triggers.len() => _ = own.triggers.remove(at[0]),
            (ACTIONS, ADD) => match action_dialog::ask(dialog, None) {
                Some(new) => {
                    own.actions.push(new);
                    at[1] = own.actions.len() - 1;
                }
                None => return None,
            },
            (ACTIONS, EDIT_ONE) if at[1] < own.actions.len() => {
                match action_dialog::ask(dialog, Some(&own.actions[at[1]])) {
                    Some(new) => own.actions[at[1]] = new,
                    None => return None,
                }
            }
            (ACTIONS, REMOVE) if at[1] < own.actions.len() => _ = own.actions.remove(at[1]),
            (ACTIONS, MOVE_UP) if at[1] > 0 => {
                own.actions.swap(at[1], at[1] - 1);
                at[1] -= 1;
            }
            (ACTIONS, MOVE_DOWN) if at[1] + 1 < own.actions.len() => {
                own.actions.swap(at[1], at[1] + 1);
                at[1] += 1;
            }
            _ => return None,
        }
        put_lists(dialog, &own, at);
        None
    };
    let title = either!(format!("Propiedades: {name}"), format!("{name} Properties"));
    open(owner, &title, SIZE, &items, &begin, &mut act);
    match problem {
        Some(code) => Err(code),
        None => Ok(is_changed.get()),
    }
}
