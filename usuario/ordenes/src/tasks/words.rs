//! When a task starts, as it is told to whoever looks at it.

use super::definition::{Change, Event, Trigger, log_query};
use super::time::{Days, parts};
use super::xml::Node;
use crate::either;

/// A date, as `31/12/2026 09:30:00` or `12/31/2026 09:30:00`.
pub fn date_text(date: i64) -> String {
    let [year, month, day, hour, minute, second] = parts(date);
    let time = format!("{hour:02}:{minute:02}:{second:02}");
    either!(
        format!("{day:02}/{month:02}/{year} {time}"),
        format!("{month:02}/{day:02}/{year} {time}")
    )
}

fn chosen(mask: u32, names: &[&str]) -> String {
    let names = names.iter().enumerate();
    let names = names.filter(|(at, _)| mask >> at & 1 != 0);
    names.map(|(_, name)| *name).collect::<Vec<_>>().join(", ")
}

/// Sunday is the first one.
pub fn week() -> [&'static str; 7] {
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

pub fn months() -> [&'static str; 12] {
    either!(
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
    )
}

fn months_text(mask: u32) -> String {
    match mask {
        0xFFF => either!("todos los meses", "every month").into(),
        mask => chosen(mask, &months()),
    }
}

/// Which one of those of a month.
pub fn week_places() -> [&'static str; 5] {
    either!(
        ["primero", "segundo", "tercero", "cuarto", "último"],
        ["first", "second", "third", "fourth", "last"]
    )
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
            let (months, days) = (months_text(*own), numbers.join(", "));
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
            let (months, weeks) = (months_text(*own), chosen(*weeks, &week_places()));
            format!("{months}, {weeks} {}", chosen(*days, &week()))
        }
    }
}

pub fn span_text(seconds: i64) -> String {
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
            let user = match trigger.user == super::user_sid() {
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
        Event::Log { query, .. } => log_text(query),
        Event::Session(change) => session_text(*change).into(),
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

pub fn session_text(change: Change) -> &'static str {
    match change {
        Change::Connect => either!("Al conectar la sesión", "On session connect"),
        Change::Disconnect => either!("Al desconectar la sesión", "On session disconnect"),
        Change::RemoteConnect => either!(
            "Al conectar desde otro equipo",
            "On connection from another computer"
        ),
        Change::RemoteDisconnect => either!(
            "Al desconectar desde otro equipo",
            "On disconnection from another computer"
        ),
        Change::Lock => either!("Al bloquear el equipo", "On workstation lock"),
        Change::Unlock => either!("Al desbloquear el equipo", "On workstation unlock"),
    }
}

/// The log, the source and the number of one of the simple ones, which `log_query` writes.
pub fn log_parts(query: &str) -> Option<[String; 3]> {
    let list = Node::parse(query)?;
    let [query] = &list.children[..] else {
        return None;
    };
    let [select] = &query.children[..] else {
        return None;
    };
    let log = select.attribute("Path").or(query.attribute("Path"))?;
    let path = select.text.trim();
    let within = |text: &str, start: &str, end: &str| {
        let from = text.find(start)? + start.len();
        let length = text[from..].find(end)?;
        Some(text[from..][..length].to_owned())
    };
    let source = within(path, "@Name='", "'").or_else(|| within(path, "@Name=\"", "\""));
    let id = path.split_once("EventID=").map(|(_, rest)| {
        let is_digit = |letter: &char| letter.is_ascii_digit();
        rest.chars().take_while(is_digit).collect::<String>()
    });
    let parts = [
        log.to_owned(),
        source.unwrap_or_default(),
        id.unwrap_or_default(),
    ];
    // Any other says more than this.
    let same = Node::parse(&log_query(&parts[0], &parts[1], &parts[2]))?;
    let same = same.children.first()?.children.first()?.text.clone();
    let flat = |text: &str| text.split_whitespace().collect::<String>();
    (select.name == "Select" && flat(&same) == flat(path)).then_some(parts)
}

fn log_text(query: &str) -> String {
    let Some([log, source, id]) = log_parts(query) else {
        return either!("Con algunos eventos", "On some events").into();
    };
    let mut text = either!(
        format!("Con un evento. Registro: {log}"),
        format!("On an event. Log: {log}")
    );
    if !source.is_empty() {
        text += &either!(format!(", origen: {source}"), format!(", source: {source}"));
    }
    if !id.is_empty() {
        text += &either!(
            format!(", id. de evento: {id}"),
            format!(", event ID: {id}")
        );
    }
    text
}
