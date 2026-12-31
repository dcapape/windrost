//! The dialog of one of the triggers of a task: what makes it start, and how many times.

use crate::form::*;
use crate::native::*;
use crate::paint::{set_enabled, set_visible};
use crate::properties::{COMBO, DROP_DOWN, chosen, put_choices, text};
use crate::schedule::day_text;
use ordenes::either;
use ordenes::events;
use ordenes::events::query::Query;
use ordenes::tasks::definition::{CHANGES, Event, Trigger, log_query};
use ordenes::tasks::time::{DAY as WHOLE_DAY, Days, parse_date, parts};
use ordenes::tasks::words::{self, log_parts, session_text};
use ordenes::tasks::{now, offset, user_sid};
use std::cell::RefCell;

const KIND: u16 = 100;
/// Those that are only of some of them start at each hundred.
const TIMED: u16 = 200;
const HOW: u16 = TIMED + 1;
const START_DAY: u16 = TIMED + 2;
const START_TIME: u16 = TIMED + 3;
const DAILY: u16 = 300;
const EVERY: u16 = DAILY + 1;
const EVERY_UNIT: u16 = DAILY + 2;
const WEEK: u16 = 400;
/// Plus the day: Sunday is the first one.
const WEEK_DAY: u16 = WEEK + 10;
const MONTH: u16 = 500;
const MONTH_DAYS: u16 = MONTH + 1;
const ON_DAYS: u16 = MONTH + 2;
const ON_WEEKS: u16 = MONTH + 3;
const WHICH_WEEK: u16 = MONTH + 4;
/// Plus the month.
const OF_MONTH: u16 = MONTH + 10;
const USER: u16 = 600;
const ANYONE: u16 = USER + 1;
const ONLY_ME: u16 = USER + 2;
const LOG: u16 = 700;
const LOG_NAME: u16 = LOG + 1;
const LOG_SOURCE: u16 = LOG + 2;
const LOG_ID: u16 = LOG + 3;
const LOG_QUERY: u16 = LOG + 4;
const MORE: u16 = 800;
const DELAY: u16 = MORE + 1;
const REPEAT: u16 = MORE + 2;
const REPEAT_FOR: u16 = MORE + 3;
const STOP_AT_END: u16 = MORE + 4;
const LIMIT: u16 = MORE + 5;
const END: u16 = MORE + 6;
const ENABLED: u16 = MORE + 7;

const SIZE: [i16; 2] = [300, 288];

/// What the schedules are, in order.
const ONCE: usize = 0;
const EACH_DAY: usize = 1;
const EACH_WEEK: usize = 2;
const EACH_MONTH: usize = 3;

/// The kinds, in order: those of the session go after these.
const AT_TIME: usize = 0;
const AT_BOOT: usize = 1;
const AT_LOGON: usize = 2;
const ON_IDLE: usize = 3;
const ON_EVENT: usize = 4;
const ON_REGISTRATION: usize = 5;
const OF_SESSION: usize = 6;

fn kinds() -> Vec<&'static str> {
    let mut all = vec![
        either!("Según una programación", "On a schedule"),
        either!("Al arrancar el equipo", "At startup"),
        either!("Cuando entre un usuario", "At log on"),
        either!("Cuando nadie use el equipo", "On idle"),
        either!("Con un evento", "On an event"),
        either!(
            "Al crear o cambiar la tarea",
            "At task creation/modification"
        ),
    ];
    all.extend(CHANGES.iter().map(|one| session_text(one.0)));
    all
}

fn kind_of(event: &Event) -> usize {
    match event {
        Event::Time | Event::Calendar(_) => AT_TIME,
        Event::Boot => AT_BOOT,
        Event::Logon => AT_LOGON,
        Event::Idle => ON_IDLE,
        Event::Log { .. } => ON_EVENT,
        Event::Registration => ON_REGISTRATION,
        Event::Session(change) => {
            let at = CHANGES.iter().position(|one| one.0 == *change);
            OF_SESSION + at.unwrap_or(0)
        }
    }
}

/// Minutes, as they are written in a field. Nothing if there are none.
pub fn minutes_text(seconds: i64) -> String {
    match seconds {
        0 => String::new(),
        seconds if seconds % 60 == 0 => (seconds / 60).to_string(),
        seconds => {
            let text = format!("{:.4}", seconds as f64 / 60.0);
            text.trim_end_matches('0').to_owned()
        }
    }
}

pub fn read_minutes(text: &str) -> Option<i64> {
    const MOST: f64 = 60.0 * 24.0 * 366.0 * 10.0;
    if text.is_empty() {
        return Some(0);
    }
    let minutes = text.replace(',', ".").parse::<f64>().ok()?;
    let fits = minutes.is_finite() && (0.0..=MOST).contains(&minutes);
    fits.then(|| (minutes * 60.0).round() as i64)
}

/// The days of a month, as `1, 15, last`.
fn days_text(mask: u32) -> String {
    let days = (0..32).filter(|at| mask >> at & 1 != 0);
    let days = days.map(|at| match at {
        31 => either!("último", "last").to_owned(),
        at => (at + 1).to_string(),
    });
    days.collect::<Vec<_>>().join(", ")
}

fn read_days(text: &str) -> Option<u32> {
    let mut mask = 0;
    for one in text.split([',', ' ']).filter(|one| !one.is_empty()) {
        mask |= match one.to_lowercase().as_str() {
            "último" | "ultimo" | "last" => 1 << 31,
            one => {
                let day = one.parse::<u32>().ok()?;
                1 << (1..=31).contains(&day).then(|| day - 1)?
            }
        };
    }
    (mask != 0).then_some(mask)
}

fn time_text(date: i64) -> String {
    let [_, _, _, hour, minute, second] = parts(date);
    match second {
        0 => format!("{hour:02}:{minute:02}"),
        _ => format!("{hour:02}:{minute:02}:{second:02}"),
    }
}

fn mask_of(dialog: Window, first: u16, count: u16) -> u32 {
    let set = (0..count).filter(|at| is_checked(dialog, first + at));
    set.fold(0, |mask, at| mask | 1 << at)
}

/// What is written in the dialog, or what is wrong. What it does not show stays as it was.
fn read(dialog: Window, old: &Trigger) -> Result<Trigger, &'static str> {
    let text = |id: u16| dialog.item(id).text().trim().to_owned();
    let number = |id: u16| {
        let number = text(id).parse::<i64>().ok();
        number.filter(|one| (1..=999).contains(one)).ok_or(either!(
            "Cada cuánto se repite tiene que ser un número desde 1.",
            "How often it recurs has to be a number from 1."
        ))
    };
    let minutes = |id: u16| {
        read_minutes(&text(id)).ok_or(either!(
            "Los minutos tienen que ser números.",
            "The minutes have to be numbers."
        ))
    };
    let mut new = old.clone();
    let kind = chosen(dialog, KIND);
    if kind == AT_TIME {
        let mut time = text(START_TIME);
        if time.find(':') == Some(1) {
            time.insert(0, '0');
        }
        let seconds = if time.len() == 5 { ":00" } else { "" };
        let start = format!("{}T{time}{seconds}", text(START_DAY));
        new.start = Some(parse_date(&start, offset()).ok_or(either!(
            "La fecha se escribe como 2026-12-31, y la hora, como 09:30.",
            "The date is written as 2026-12-31, and the time, as 09:30."
        ))?);
    } else if kind_of(&old.event) == AT_TIME {
        new.start = None;
    }
    let months = || match mask_of(dialog, OF_MONTH, 12) {
        0 => Err(either!("Elige algún mes.", "Choose a month.")),
        mask => Ok(mask),
    };
    let week_days = || match mask_of(dialog, WEEK_DAY, 7) {
        0 => Err(either!(
            "Elige algún día de la semana.",
            "Choose a day of the week."
        )),
        mask => Ok(mask),
    };
    new.event = match kind {
        AT_TIME => match chosen(dialog, HOW) {
            ONCE => Event::Time,
            EACH_DAY => Event::Calendar(Days::Every(number(EVERY)?)),
            EACH_WEEK => Event::Calendar(Days::Weeks {
                interval: number(EVERY)?,
                days: week_days()?,
            }),
            _ if is_checked(dialog, ON_WEEKS) => Event::Calendar(Days::MonthWeek {
                months: months()?,
                weeks: 1 << chosen(dialog, WHICH_WEEK),
                days: week_days()?,
            }),
            _ => Event::Calendar(Days::Month {
                months: months()?,
                days: read_days(&text(MONTH_DAYS)).ok_or(either!(
                    "Los días se escriben como 1, 15, último.",
                    "The days are written as 1, 15, last."
                ))?,
            }),
        },
        AT_BOOT => Event::Boot,
        AT_LOGON => Event::Logon,
        ON_IDLE => Event::Idle,
        ON_REGISTRATION => Event::Registration,
        ON_EVENT => {
            let own = text(LOG_QUERY);
            let query = match own.is_empty() {
                true => {
                    let log = text(LOG_NAME);
                    let id = text(LOG_ID);
                    if !id.is_empty() && id.parse::<u16>().is_err() {
                        return Err(either!(
                            "El id. del evento tiene que ser un número.",
                            "The event ID has to be a number."
                        ));
                    }
                    log_query(&log, &text(LOG_SOURCE), &id)
                }
                false => own,
            };
            let parsed = Query::parse("", &query);
            if parsed.is_none_or(|query| query.channels().iter().any(String::is_empty)) {
                return Err(either!(
                    "Esa consulta no es correcta.",
                    "That query is not valid."
                ));
            }
            let values = match &old.event {
                Event::Log { values, .. } => values.clone(),
                _ => Vec::new(),
            };
            Event::Log { query, values }
        }
        other => Event::Session(CHANGES[other - OF_SESSION].0),
    };
    if has_user(kind) {
        if is_checked(dialog, ANYONE) {
            new.user.clear();
        } else if is_checked(dialog, ONLY_ME) {
            new.user = user_sid().into();
        }
    } else {
        new.user.clear();
    }
    new.delay = minutes(DELAY)?;
    new.repetition.interval = minutes(REPEAT)?;
    if (1..60).contains(&new.repetition.interval) {
        return Err(either!(
            "No se puede repetir en menos de un minuto.",
            "It cannot repeat in less than a minute."
        ));
    }
    let is_repeated = new.repetition.interval > 0;
    let duration = minutes(REPEAT_FOR)?;
    new.repetition.duration = Some(duration).filter(|one| is_repeated && *one > 0);
    new.repetition.stops_at_end = is_checked(dialog, STOP_AT_END);
    new.limit = Some(minutes(LIMIT)?).filter(|limit| *limit > 0);
    let end = text(END);
    new.end = match end.is_empty() {
        true => None,
        // All that day, unless it already had an hour.
        false if old.end.is_some_and(|old| day_text(old) == end) => old.end,
        false => {
            let end = parse_date(&format!("{end}T00:00:00"), offset());
            let end = end.ok_or(either!(
                "La fecha en la que caduca se escribe como 2026-12-31.",
                "The date when it expires is written as 2026-12-31."
            ))?;
            Some(end + WHOLE_DAY - 1)
        }
    };
    new.is_enabled = is_checked(dialog, ENABLED);
    Ok(new)
}

fn has_user(kind: usize) -> bool {
    kind == AT_LOGON || kind >= OF_SESSION
}

/// Shows only what is of what has been chosen.
fn show(dialog: Window, ids: &[u16]) {
    let kind = chosen(dialog, KIND);
    let how = chosen(dialog, HOW);
    let is_timed = kind == AT_TIME;
    for id in ids {
        let is_seen = match id / 100 * 100 {
            TIMED => is_timed,
            DAILY => is_timed && (how == EACH_DAY || how == EACH_WEEK),
            WEEK => is_timed && how >= EACH_WEEK,
            MONTH => is_timed && how == EACH_MONTH,
            USER => has_user(kind),
            LOG => kind == ON_EVENT,
            _ => continue,
        };
        set_visible(dialog.item(*id), is_seen);
    }
    dialog.item(EVERY_UNIT).set_text(match how {
        EACH_WEEK => either!("semanas", "weeks"),
        _ => either!("días", "days"),
    });
    let by_weeks = is_checked(dialog, ON_WEEKS);
    set_enabled(dialog.item(MONTH_DAYS), !by_weeks);
    set_enabled(dialog.item(WHICH_WEEK), by_weeks);
    for at in 0..7 {
        set_enabled(dialog.item(WEEK_DAY + at), how != EACH_MONTH || by_weeks);
    }
}

fn fill_in(dialog: Window, old: &Trigger, logs: &[String]) {
    put_choices(dialog.item(KIND), kinds().into_iter(), kind_of(&old.event));
    let how = match &old.event {
        Event::Calendar(Days::Every(_)) => EACH_DAY,
        Event::Calendar(Days::Weeks { .. }) => EACH_WEEK,
        Event::Calendar(_) => EACH_MONTH,
        _ => ONCE,
    };
    let schedules = [
        either!("Una vez", "One time"),
        either!("Cada día", "Daily"),
        either!("Cada semana", "Weekly"),
        either!("Cada mes", "Monthly"),
    ];
    put_choices(dialog.item(HOW), schedules.into_iter(), how);
    let start = old.start.unwrap_or_else(|| now() / 60 * 60);
    dialog.item(START_DAY).set_text(&day_text(start));
    dialog.item(START_TIME).set_text(&time_text(start));

    let (mut every, mut week, mut month_days, mut months) = (1, 0, 1, 0xFFF);
    let mut which = 0;
    let mut by_weeks = false;
    match &old.event {
        Event::Calendar(Days::Every(count)) => every = *count,
        Event::Calendar(Days::Weeks { interval, days }) => (every, week) = (*interval, *days),
        Event::Calendar(Days::Month { months: own, days }) => (months, month_days) = (*own, *days),
        Event::Calendar(Days::MonthWeek {
            months: own,
            weeks,
            days,
        }) => {
            (months, week, by_weeks) = (*own, *days, true);
            which = weeks.trailing_zeros() as usize;
        }
        _ => {}
    }
    if week == 0 {
        week = crate::schedule::week_bit(start);
    }
    dialog.item(EVERY).set_text(&every.to_string());
    dialog.item(MONTH_DAYS).set_text(&days_text(month_days));
    set_checked(dialog, if by_weeks { ON_WEEKS } else { ON_DAYS }, true);
    put_choices(
        dialog.item(WHICH_WEEK),
        words::week_places().into_iter(),
        which,
    );
    for at in 0..7 {
        set_checked(dialog, WEEK_DAY + at, week >> at & 1 != 0);
    }
    for at in 0..12 {
        set_checked(dialog, OF_MONTH + at, months >> at & 1 != 0);
    }

    let is_mine = old.user == user_sid();
    if old.user.is_empty() || is_mine {
        set_checked(dialog, if is_mine { ONLY_ME } else { ANYONE }, true);
    }

    let (mut simple, mut own) = (None, "");
    if let Event::Log { query, .. } = &old.event {
        simple = log_parts(query);
        if simple.is_none() {
            own = query;
        }
    }
    let [log, source, id] = simple.unwrap_or_default();
    let at = logs.iter().position(|one| one.eq_ignore_ascii_case(&log));
    put_choices(
        dialog.item(LOG_NAME),
        logs.iter().map(String::as_str),
        at.unwrap_or(0),
    );
    dialog.item(LOG_SOURCE).set_text(&source);
    dialog.item(LOG_ID).set_text(&id);
    dialog.item(LOG_QUERY).set_text(own);

    dialog.item(DELAY).set_text(&minutes_text(old.delay));
    let repetition = &old.repetition;
    dialog
        .item(REPEAT)
        .set_text(&minutes_text(repetition.interval));
    dialog
        .item(REPEAT_FOR)
        .set_text(&minutes_text(repetition.duration.unwrap_or(0)));
    set_checked(dialog, STOP_AT_END, repetition.stops_at_end);
    dialog
        .item(LIMIT)
        .set_text(&minutes_text(old.limit.unwrap_or(0)));
    dialog
        .item(END)
        .set_text(&old.end.map(day_text).unwrap_or_default());
    set_checked(dialog, ENABLED, old.is_enabled);
}

/// Changes one, or makes another one. `None` if it is canceled.
pub fn ask(owner: Window, old: Option<&Trigger>) -> Option<Trigger> {
    let is_new = old.is_none();
    let old = old.cloned().unwrap_or_else(|| {
        let mut new = Trigger::new(Event::Time);
        new.start = Some(now() / 60 * 60);
        new
    });
    let logs = events::channels().unwrap_or_default();
    let button = |id, text, area| item(BUTTON, ws::TAB_STOP, id, text, area);
    let radio = |id, text, area| item(BUTTON, ws::TAB_STOP | AUTO_RADIO, id, text, area);
    let written = |id, area| field(ws::TAB_STOP, id, area);
    let combo = |id, area| item(COMBO, DROP_DOWN, id, "", area);
    let (week, months) = (words::week(), words::months());
    let mut items = vec![
        label(either!("&Empieza:", "Be&gin the task:"), [10, 12, 66, 10]),
        combo(KIND, [78, 10, 212, 140]),
        // With a time.
        text(TIMED, either!("&Cuándo:", "&When:"), [10, 34, 66, 10]),
        combo(HOW, [78, 32, 70, 80]),
        text(TIMED + 4, either!("Desde:", "Start:"), [156, 34, 26, 10]),
        written(START_DAY, [184, 32, 56, 13]),
        written(START_TIME, [244, 32, 46, 13]),
        text(
            DAILY,
            either!("Se repite cada:", "Recur every:"),
            [10, 54, 66, 10],
        ),
        written(EVERY, [78, 52, 30, 13]),
        text(EVERY_UNIT, "", [112, 54, 60, 10]),
        radio(ON_DAYS, either!("Los días:", "Days:"), [10, 103, 66, 10]),
        written(MONTH_DAYS, [78, 101, 120, 13]),
        radio(
            ON_WEEKS,
            either!("El día elegido:", "On the:"),
            [10, 119, 66, 10],
        ),
        combo(WHICH_WEEK, [78, 117, 70, 90]),
        // Of a user.
        radio(
            ANYONE,
            either!("Cualquier usuario", "Any user"),
            [78, 34, 200, 10],
        ),
        radio(ONLY_ME, either!("Solo yo", "Only me"), [78, 48, 200, 10]),
        // Of the event log.
        text(LOG, either!("&Registro:", "&Log:"), [10, 34, 66, 10]),
        combo(LOG_NAME, [78, 32, 212, 100]),
        text(LOG + 5, either!("&Origen:", "&Source:"), [10, 52, 66, 10]),
        written(LOG_SOURCE, [78, 50, 212, 13]),
        text(
            LOG + 6,
            either!("&Id. del evento:", "Event &ID:"),
            [10, 69, 66, 10],
        ),
        written(LOG_ID, [78, 67, 50, 13]),
        text(
            LOG + 7,
            either!("O una consulta, en XML:", "Or a query, in XML:"),
            [10, 86, 280, 10],
        ),
        item(
            EDIT,
            ws::BORDER | ws::TAB_STOP | ws::VSCROLL | 0x4 | 0x40,
            LOG_QUERY,
            "",
            [10, 97, 280, 42],
        ),
        // For all of them.
        item(
            BUTTON,
            GROUP_BOX,
            MORE,
            either!("Más opciones", "Advanced settings"),
            [6, 146, 288, 112],
        ),
        label(
            either!("Retrasarla, en minutos:", "Delay it, in minutes:"),
            [14, 160, 130, 10],
        ),
        written(DELAY, [150, 158, 40, 13]),
        label(
            either!(
                "Repetirla cada tantos minutos:",
                "Repeat it every so many minutes:"
            ),
            [14, 177, 130, 10],
        ),
        written(REPEAT, [150, 175, 40, 13]),
        label(either!("durante:", "for:"), [196, 177, 30, 10]),
        written(REPEAT_FOR, [228, 175, 40, 13]),
        check(
            either!(
                "Al acabar, detener las que sigan",
                "Then stop those still running"
            ),
            STOP_AT_END,
            [150, 191, 140, 11],
        ),
        label(
            either!(
                "Detenerla si dura más, en minutos:",
                "Stop it if it runs longer, in minutes:"
            ),
            [14, 209, 134, 10],
        ),
        written(LIMIT, [150, 207, 40, 13]),
        label(
            either!("Caduca al acabar el día:", "Expires at the end of:"),
            [14, 226, 130, 10],
        ),
        written(END, [150, 224, 56, 13]),
        check(
            either!("&Habilitado", "Ena&bled"),
            ENABLED,
            [14, 242, 130, 11],
        ),
        accept(either!("Aceptar", "OK"), [178, 266, 54, 15]),
        button(CANCEL, either!("Cancelar", "Cancel"), [238, 266, 54, 15]),
    ];
    for (at, day) in (0..).zip(&week) {
        let area = [78 + at as i16 % 4 * 53, 69 + at as i16 / 4 * 12, 52, 11];
        items.push(check(day, WEEK_DAY + at, area));
    }
    for (at, month) in (0..).zip(&months) {
        // Its first letters are enough.
        let end = month.char_indices().nth(3).map_or(month.len(), |one| one.0);
        let area = [156 + at as i16 % 6 * 23, 117 + at as i16 / 6 * 12, 23, 11];
        items.push(check(&month[..end], OF_MONTH + at, area));
    }
    let ids: Vec<u16> = items.iter().map(|one| one.id).collect();
    let start = |dialog: Window| {
        fill_in(dialog, &old, &logs);
        show(dialog, &ids);
    };
    let found = RefCell::new(None);
    let mut act = |dialog: Window, id: u16| {
        match id {
            KIND | HOW | ON_DAYS | ON_WEEKS => show(dialog, &ids),
            OK => match read(dialog, &old) {
                Ok(trigger) => {
                    *found.borrow_mut() = Some(trigger);
                    return Some(1);
                }
                Err(problem) => dialog.error(problem),
            },
            _ => {}
        }
        None
    };
    let title = match is_new {
        true => either!("Nuevo desencadenador", "New Trigger"),
        false => either!("Editar desencadenador", "Edit Trigger"),
    };
    open(owner, title, SIZE, &items, &start, &mut act);
    found.into_inner()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes() {
        for seconds in [0, 30, 60, 90, 100, 3600, 86401] {
            assert_eq!(read_minutes(&minutes_text(seconds)), Some(seconds));
        }
        assert_eq!(read_minutes("x"), None);
        assert_eq!(read_minutes("-1"), None);
    }

    #[test]
    fn days() {
        for mask in [1, 1 << 31, 1 << 30 | 1 << 14 | 1] {
            assert_eq!(read_days(&days_text(mask)), Some(mask));
        }
        assert_eq!(read_days("0"), None);
        assert_eq!(read_days("32"), None);
        assert_eq!(read_days(""), None);
    }
}
