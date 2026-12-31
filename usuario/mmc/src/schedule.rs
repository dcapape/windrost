//! The scheduled tasks as they are shown.

use crate::icons;
use crate::rows::{Cell, Row, Thing};
use ordenes::either;
use ordenes::manager::Answer;
use ordenes::tasks::definition::{Event, Task, Trigger};
use ordenes::tasks::time::{Days, date_of, parts, week_day};
use ordenes::tasks::{self, HAS_NOT_RUN, IS_RUNNING, Status, state};

#[derive(Clone, PartialEq)]
pub struct Info {
    pub status: Status,
    /// What it does and when, if it could be read.
    pub task: Option<Task>,
}

impl Info {
    pub fn name(&self) -> &str {
        self.status.path.rsplit('\\').next().unwrap_or_default()
    }
}

/// All the folders, each one after the one that contains it.
pub fn folders() -> Answer<Vec<String>> {
    fn add(path: String, all: &mut Vec<String>) -> Answer {
        let mut inside = tasks::folders(&path)?;
        inside.sort_by_key(|name| name.to_lowercase());
        let start = path.trim_end_matches('\\').to_owned();
        all.push(path);
        for name in inside {
            add(format!("{start}\\{name}"), all)?;
        }
        Ok(())
    }
    let mut all = Vec::new();
    add("\\".into(), &mut all)?;
    Ok(all)
}

/// Those of a folder. Of those that were already known, only how they are is read, unless `again`.
pub fn list(folder: &str, known: &[Info], again: bool) -> Answer<Vec<Info>> {
    let of = |status: Status| {
        let old = known.iter().find(|one| one.status.path == status.path);
        let task = match old.filter(|_| !again) {
            Some(old) => old.task.clone(),
            None => {
                let xml = tasks::get(&status.path).map(|(_, xml)| xml);
                xml.and_then(|xml| Task::parse(&xml)).ok()
            }
        };
        Info { status, task }
    };
    Ok(tasks::list(folder, false)?.into_iter().map(of).collect())
}

// --- Texts ---

pub fn state_text(state: u32) -> &'static str {
    match state {
        state::DISABLED => either!("Deshabilitada", "Disabled"),
        state::QUEUED => either!("En cola", "Queued"),
        state::RUNNING => either!("En ejecución", "Running"),
        _ => either!("Lista", "Ready"),
    }
}

/// A date, as `31/12/2026 09:30:00` or `12/31/2026 09:30:00`.
pub fn date_text(date: i64) -> String {
    let [year, month, day, hour, minute, second] = parts(date);
    let time = format!("{hour:02}:{minute:02}:{second:02}");
    either!(
        format!("{day:02}/{month:02}/{year} {time}"),
        format!("{month:02}/{day:02}/{year} {time}")
    )
}

pub fn result_text(result: u32) -> String {
    let text = match result {
        0 => either!(
            "La operación se completó correctamente.",
            "The operation completed successfully."
        ),
        HAS_NOT_RUN => either!(
            "La tarea todavía no se ha ejecutado.",
            "The task has not yet run."
        ),
        IS_RUNNING => either!(
            "La tarea se está ejecutando.",
            "The task is currently running."
        ),
        _ => either!("Terminó con otro código.", "It ended with another code."),
    };
    format!("{text} (0x{result:X})")
}

/// What each error of the scheduler means.
pub fn words(code: u32) -> String {
    const NOT_FOUND: u32 = 2;
    const EXISTS: u32 = 183;
    let text = match code & 0xFFFF {
        _ if code == tasks::MALFORMED || code == tasks::UNEXPECTED => either!(
            "La definición de la tarea no es correcta.",
            "The definition of the task is not valid."
        ),
        _ if code == tasks::IS_DISABLED => {
            either!("La tarea está deshabilitada.", "The task is disabled.")
        }
        5 => either!(
            "Acceso denegado. Puede que haga falta abrir la ventana como administrador.",
            "Access is denied. It may take opening the window as an administrator."
        ),
        NOT_FOUND => either!("La tarea ya no existe.", "The task no longer exists."),
        EXISTS => either!(
            "Ya hay una tarea con ese nombre.",
            "There is already a task with that name."
        ),
        123 => either!("Ese nombre no es válido.", "That name is not valid."),
        _ => return std::io::Error::from_raw_os_error(code as i32).to_string(),
    };
    text.into()
}

fn chosen(mask: u32, names: &[&str]) -> String {
    let names = names.iter().enumerate();
    let names = names.filter(|(at, _)| mask >> at & 1 != 0);
    names.map(|(_, name)| *name).collect::<Vec<_>>().join(", ")
}

/// Sunday is the first one.
fn week() -> [&'static str; 7] {
    either!(
        [
            "domingo",
            "lunes",
            "martes",
            "miércoles",
            "jueves",
            "viernes",
            "sábado"
        ],
        [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday"
        ]
    )
}

fn months(mask: u32) -> String {
    let names = either!(
        [
            "enero",
            "febrero",
            "marzo",
            "abril",
            "mayo",
            "junio",
            "julio",
            "agosto",
            "septiembre",
            "octubre",
            "noviembre",
            "diciembre"
        ],
        [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December"
        ]
    );
    match mask {
        0xFFF => either!("todos los meses", "every month").into(),
        mask => chosen(mask, &names),
    }
}

fn of_days(days: &Days) -> String {
    match days {
        Days::Every(1) => either!("todos los días", "every day").into(),
        Days::Every(count) => either!(format!("cada {count} días"), format!("every {count} days")),
        Days::Weeks { interval, days } => {
            let days = chosen(*days, &week());
            match interval {
                1 => either!(
                    format!("cada semana: {days}"),
                    format!("every week: {days}")
                ),
                count => either!(
                    format!("cada {count} semanas: {days}"),
                    format!("every {count} weeks: {days}")
                ),
            }
        }
        Days::Month { months: own, days } => {
            let numbers = (0..31).filter(|at| days >> at & 1 != 0);
            let mut numbers: Vec<String> = numbers.map(|at: u32| (at + 1).to_string()).collect();
            if days >> 31 != 0 {
                numbers.push(either!("el último", "the last one").into());
            }
            let (months, days) = (months(*own), numbers.join(", "));
            either!(
                format!("{months}, los días {days}"),
                format!("{months}, on days {days}")
            )
        }
        Days::MonthWeek {
            months: own,
            weeks,
            days,
        } => {
            let names = either!(
                ["primero", "segundo", "tercero", "cuarto", "último"],
                ["first", "second", "third", "fourth", "last"]
            );
            let (months, weeks) = (months(*own), chosen(*weeks, &names));
            format!("{months}, {weeks} {}", chosen(*days, &week()))
        }
    }
}

fn span_text(seconds: i64) -> String {
    let of = |count: i64, one: &str, many: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        count => Some(format!("{count} {many}")),
    };
    let all = [
        of(
            seconds / 86400,
            either!("día", "day"),
            either!("días", "days"),
        ),
        of(
            seconds / 3600 % 24,
            either!("hora", "hour"),
            either!("horas", "hours"),
        ),
        of(
            seconds / 60 % 60,
            either!("minuto", "minute"),
            either!("minutos", "minutes"),
        ),
        of(
            seconds % 60,
            either!("segundo", "second"),
            either!("segundos", "seconds"),
        ),
    ];
    let all: Vec<String> = all.into_iter().flatten().collect();
    all.join(" ")
}

/// When a trigger starts the task.
pub fn trigger_text(trigger: &Trigger) -> String {
    let start = trigger.start.unwrap_or(0);
    let [_, _, _, hour, minute, _] = parts(start);
    let mut text = match &trigger.event {
        Event::Time => either!(
            format!("Una vez, el {}", date_text(start)),
            format!("Once, at {}", date_text(start))
        ),
        Event::Calendar(days) => {
            let days = of_days(days);
            either!(
                format!("A las {hour:02}:{minute:02}, {days}"),
                format!("At {hour:02}:{minute:02}, {days}")
            )
        }
        Event::Boot => either!("Al arrancar el equipo", "At system startup").into(),
        Event::Logon if trigger.user.is_empty() => {
            either!("Cuando entre cualquier usuario", "At log on of any user").into()
        }
        Event::Logon => {
            let own = std::env::var("USERNAME").unwrap_or_default();
            let user = match trigger.user == ordenes::tasks::user_sid() {
                true => &own,
                false => &trigger.user,
            };
            either!(
                format!("Cuando entre {user}"),
                format!("At log on of {user}")
            )
        }
        Event::Idle => either!("Cuando nadie use el equipo", "When the computer is idle").into(),
        Event::Registration => either!(
            "Al crear o cambiar la tarea",
            "When the task is created or changed"
        )
        .into(),
    };
    if trigger.repetition.interval > 0 {
        let every = span_text(trigger.repetition.interval);
        text += &either!(
            format!("; se repite cada {every}"),
            format!("; repeats every {every}")
        );
        if let Some(duration) = trigger.repetition.duration {
            let duration = span_text(duration);
            text += &either!(format!(" durante {duration}"), format!(" for {duration}"));
        }
    }
    if !trigger.is_enabled {
        text += either!(" (deshabilitado)", " (disabled)");
    }
    text
}

/// The bit of the week day of a date.
pub fn week_bit(date: i64) -> u32 {
    1 << week_day(date.div_euclid(86400))
}

/// Today, as it is written in the form.
pub fn day_text(date: i64) -> String {
    let [year, month, day] = date_of(date.div_euclid(86400));
    format!("{year:04}-{month:02}-{day:02}")
}

pub fn row(info: &Info) -> Row {
    let status = &info.status;
    let task = info.task.as_ref();
    let date = |date: Option<i64>| date.map_or(String::new(), date_text);
    let triggers = task.map_or(String::new(), |task| match &task.triggers[..] {
        [] => String::new(),
        [one] => trigger_text(one),
        _ => either!("Varios desencadenadores", "Multiple triggers defined").into(),
    });
    let cells = [
        info.name().to_owned(),
        state_text(status.state).into(),
        triggers,
        date(status.next),
        date(status.last),
        result_text(status.result),
        task.map_or(String::new(), |task| task.author.clone()),
    ];
    Row {
        cells: cells.map(Cell).into(),
        image: match status.is_enabled {
            true => icons::TASK,
            false => icons::OLD_TASK,
        },
        thing: Thing(status.path.clone()),
    }
}

/// Everything that is known about one, for below the list.
pub fn detail(info: &Info) -> String {
    let status = &info.status;
    let mut lines = vec![format!(
        "{} {}",
        either!("Último resultado:", "Last run result:"),
        result_text(status.result)
    )];
    let Some(task) = &info.task else {
        lines.push(
            either!(
                "No se pudo leer su definición.",
                "Its definition could not be read."
            )
            .into(),
        );
        return lines.join("\r\n");
    };
    if !task.description.is_empty() {
        lines.push(format!(
            "{} {}",
            either!("Descripción:", "Description:"),
            task.description
        ));
    }
    if task.is_highest {
        lines.push(
            either!(
                "Se ejecuta con los derechos de un administrador.",
                "It runs with the rights of an administrator."
            )
            .into(),
        );
    }
    let mut add = |title: &str, all: Vec<String>| {
        lines.push(String::new());
        lines.push(title.into());
        match all.is_empty() {
            true => lines.push(either!("    (ninguno)", "    (none)").into()),
            false => lines.extend(all.into_iter().map(|one| format!("    {one}"))),
        }
    };
    let triggers = task.triggers.iter().map(trigger_text).collect();
    add(either!("Desencadenadores:", "Triggers:"), triggers);
    let action = |one: &ordenes::tasks::definition::Action| {
        let text = format!("{} {}", one.program, one.arguments);
        match one.folder.as_str() {
            "" => text,
            folder => format!("{text} ({folder})"),
        }
    };
    let actions = task.actions.iter().map(action).collect();
    add(
        either!("Programas que abre:", "Programs that it starts:"),
        actions,
    );
    lines.join("\r\n")
}
