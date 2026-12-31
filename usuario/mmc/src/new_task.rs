//! The dialog that makes a task: what it is called, when it starts and which program it opens.

use crate::form::*;
use crate::native::*;
use crate::paint::set_enabled;
use crate::schedule::{day_text, week_bit};
use ordenes::either;
use ordenes::registry::wide;
use ordenes::tasks::definition::{Action, Event, Task, Trigger};
use ordenes::tasks::time::{Days, parse_date, parts, write_date};
use ordenes::tasks::{now, offset, user_sid};
use std::cell::RefCell;

const NAME: u16 = 100;
const DESCRIPTION: u16 = 101;
const WHEN: u16 = 102;
const DAY: u16 = 103;
const TIME: u16 = 104;
const PROGRAM: u16 = 105;
const BROWSE: u16 = 106;
const ARGUMENTS: u16 = 107;
const FOLDER: u16 = 108;
const HIGHEST: u16 = 109;

/// What is offered, in order.
const ONCE: isize = 0;
const DAILY: isize = 1;
const WEEKLY: isize = 2;
const AT_STARTUP: isize = 3;
const AT_LOGON: isize = 4;

const GET_CHOSEN: u32 = 0x147;

fn has_time(when: isize) -> bool {
    when <= WEEKLY
}

/// The task that is written in the dialog, with its name, or what is wrong.
fn read(dialog: Window) -> Result<(String, Task), &'static str> {
    let text = |id: u16| dialog.item(id).text().trim().to_owned();
    let name = text(NAME);
    if name.is_empty() || name.contains(['\\', '/']) {
        return Err(either!(
            "Escribe un nombre para la tarea, sin barras.",
            "Write a name for the task, without slashes."
        ));
    }
    let program = text(PROGRAM).trim_matches('"').to_owned();
    if program.is_empty() {
        return Err(either!(
            "Escribe qué programa tiene que abrir.",
            "Write which program it has to start."
        ));
    }
    let when = dialog.item(WHEN).send(GET_CHOSEN, 0, 0);
    let mut start = None;
    if has_time(when) {
        let mut time = text(TIME);
        if time.len() < 5 {
            time.insert(0, '0');
        }
        let seconds = if time.len() == 5 { ":00" } else { "" };
        start = parse_date(&format!("{}T{time}{seconds}", text(DAY)), offset());
        if start.is_none() {
            return Err(either!(
                "La fecha se escribe como 2026-12-31, y la hora, como 09:30.",
                "The date is written as 2026-12-31, and the time, as 09:30."
            ));
        }
    }
    let event = match when {
        DAILY => Event::Calendar(Days::Every(1)),
        WEEKLY => Event::Calendar(Days::Weeks {
            interval: 1,
            days: week_bit(start.unwrap_or(0)),
        }),
        AT_STARTUP => Event::Boot,
        AT_LOGON => Event::Logon,
        _ => Event::Time,
    };
    let mut trigger = Trigger::new(event);
    trigger.start = start;
    if when == AT_LOGON {
        trigger.user = user_sid().into();
    }
    let own = |variable: &str| std::env::var(variable).unwrap_or_default();
    let task = Task {
        author: format!(r"{}\{}", own("COMPUTERNAME"), own("USERNAME")),
        date: write_date(now()),
        description: text(DESCRIPTION),
        user: user_sid().into(),
        logon: "InteractiveToken".into(),
        is_highest: is_checked(dialog, HIGHEST),
        triggers: vec![trigger],
        actions: vec![Action {
            program,
            arguments: text(ARGUMENTS),
            folder: text(FOLDER),
            ..Action::default()
        }],
        ..Task::default()
    };
    Ok((name, task))
}

/// `None` if it is canceled.
pub fn ask(owner: Window) -> Option<(String, Task)> {
    const COMBO: u16 = 0x85;
    const DROP_DOWN: u32 = ws::TAB_STOP | ws::VSCROLL | 3;
    const ADD_STRING: u32 = 0x143;
    const SET_CHOSEN: u32 = 0x14E;
    const SIZE: [i16; 2] = [262, 196];
    let line = |top: i16| [88, top, 164, 13];
    let button = |id, text, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let items = [
        label(either!("&Nombre:", "&Name:"), [10, 12, 76, 10]),
        field(ws::TAB_STOP, NAME, line(10)),
        label(either!("&Descripción:", "&Description:"), [10, 29, 76, 10]),
        field(ws::TAB_STOP, DESCRIPTION, line(27)),
        label(
            either!("Cuándo &empieza:", "&Begin the task:"),
            [10, 50, 76, 10],
        ),
        item(COMBO, DROP_DOWN, WHEN, "", [88, 48, 164, 90]),
        label(
            either!("&Fecha y hora:", "Da&te and time:"),
            [10, 67, 76, 10],
        ),
        field(ws::TAB_STOP, DAY, [88, 65, 60, 13]),
        field(ws::TAB_STOP, TIME, [152, 65, 40, 13]),
        label(either!("&Programa:", "&Program:"), [10, 88, 76, 10]),
        field(ws::TAB_STOP, PROGRAM, [88, 86, 106, 13]),
        button(BROWSE, either!("E&xaminar…", "B&rowse…"), [198, 85, 54, 15]),
        label(either!("&Argumentos:", "&Arguments:"), [10, 105, 76, 10]),
        field(ws::TAB_STOP, ARGUMENTS, line(103)),
        label(either!("&Iniciar en:", "&Start in:"), [10, 122, 76, 10]),
        field(ws::TAB_STOP, FOLDER, line(120)),
        check(
            either!(
                "Ejecutar con los derechos de un administrador",
                "Run with &highest privileges"
            ),
            HIGHEST,
            [10, 142, 242, 11],
        ),
        accept(either!("Aceptar", "OK"), [139, 171, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [198, 171, 54, 15]),
    ];
    let start = |dialog: Window| {
        for name in [
            either!("Una vez", "One time"),
            either!("Cada día", "Daily"),
            either!(
                "Cada semana, el día de la fecha",
                "Weekly, on the day of the date"
            ),
            either!("Al arrancar el equipo", "At startup"),
            either!("Cuando entre el usuario", "At log on"),
        ] {
            let name = wide(name);
            dialog
                .item(WHEN)
                .send(ADD_STRING, 0, name.as_ptr() as isize);
        }
        dialog.item(WHEN).send(SET_CHOSEN, ONCE as usize, 0);
        let now = now();
        let [_, _, _, hour, minute, _] = parts(now);
        dialog.item(DAY).set_text(&day_text(now));
        dialog
            .item(TIME)
            .set_text(&format!("{hour:02}:{minute:02}"));
    };
    let found = RefCell::new(None);
    let mut act = |dialog: Window, id: u16| {
        match id {
            WHEN => {
                let is_on = has_time(dialog.item(WHEN).send(GET_CHOSEN, 0, 0));
                set_enabled(dialog.item(DAY), is_on);
                set_enabled(dialog.item(TIME), is_on);
            }
            BROWSE => {
                let title = either!("Elegir programa", "Choose Program");
                let filter = either!(
                    "Programas\0*.exe;*.bat;*.cmd\0Todos los archivos\0*.*\0",
                    "Programs\0*.exe;*.bat;*.cmd\0All files\0*.*\0"
                );
                if let Some(file) = dialog.ask_file(title, (filter, "exe"), false) {
                    dialog.item(PROGRAM).set_text(&file);
                }
            }
            OK => match read(dialog) {
                Ok(task) => {
                    *found.borrow_mut() = Some(task);
                    return Some(1);
                }
                Err(problem) => dialog.error(problem),
            },
            _ => {}
        }
        None
    };
    open(
        owner,
        either!("Crear tarea", "Create Task"),
        SIZE,
        &items,
        &start,
        &mut act,
    );
    found.into_inner()
}
