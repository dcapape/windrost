//! `schtasks`: creates, changes, shows and runs scheduled tasks. The options and what it writes are
//! those of Windows.

use ordenes::manager::Answer;
use ordenes::tasks::definition::{Action, Event, MONTHS, Trigger, WEEK};
use ordenes::tasks::time::{DAY, Days, Repetition, date_of, parse_date, parts};
use ordenes::tasks::xml::Node;
use ordenes::tasks::{
    self, ALREADY_RUNNING, CREATE, DISABLE, IS_DISABLED, MALFORMED, NOT_RUNNING, NOT_SUPPORTED,
    Status, Task, UNEXPECTED, UPDATE, full_path, now, state, user_sid,
};
use ordenes::{Failure, Result, confirm, failure, help, pages, say};
use std::{env, fs};

const FILE_NOT_FOUND: u32 = 2;
const PATH_NOT_FOUND: u32 = 3;
const NONE_MAPPED: u32 = 1332;
const SYSTEM_SID: &str = "S-1-5-18";

fn words(error: u32) -> String {
    match error {
        FILE_NOT_FOUND | PATH_NOT_FOUND => "The system cannot find the file specified.".into(),
        5 => "Access is denied.".into(),
        145 => "The directory is not empty.".into(),
        183 => "Cannot create a file when that file already exists.".into(),
        NONE_MAPPED => "No mapping between account names and security IDs was done.".into(),
        MALFORMED => "The task XML is malformed.".into(),
        UNEXPECTED => "The task XML contains an unexpected node.".into(),
        NOT_RUNNING => "There is no running instance of the task.".into(),
        ALREADY_RUNNING => "An instance of this task is already running.".into(),
        IS_DISABLED => "The task is disabled.".into(),
        NOT_SUPPORTED => "The request is not supported.".into(),
        other => crate::sc::words(other),
    }
}

fn error(text: impl std::fmt::Display) -> Failure {
    failure(1, format!("ERROR: {text}"))
}

fn by_code(code: u32) -> Failure {
    error(words(code))
}

fn wrong(option: &str) -> Failure {
    error(format!(
        "Invalid syntax. Value expected for '{option}'.\r\nType \"SCHTASKS /?\" for usage."
    ))
}

// --- Options ---

/// The options, by their names without the slash and in lowercase.
struct Options(Vec<(String, Option<String>)>);

impl Options {
    /// `with_value` are those that take something, `alone` those that do not and `either` those that
    /// may.
    fn read(
        arguments: &[String],
        with_value: &[&str],
        alone: &[&str],
        either: &[&str],
    ) -> Result<Self> {
        let mut found: Vec<(String, Option<String>)> = Vec::new();
        let mut rest = arguments.iter().peekable();
        while let Some(argument) = rest.next() {
            let name = argument
                .strip_prefix(['/', '-'])
                .unwrap_or("")
                .to_lowercase();
            let has = |names: &[&str]| names.contains(&name.as_str());
            let value = if has(with_value) {
                Some(rest.next().ok_or_else(|| wrong(argument))?.clone())
            } else if has(either) {
                rest.next_if(|next| !next.starts_with('/')).cloned()
            } else if has(alone) {
                None
            } else {
                return Err(error(format!(
                    "Invalid argument/option - '{argument}'.\r\nType \"SCHTASKS /?\" for usage."
                )));
            };
            if found.iter().any(|(other, _)| *other == name) {
                return Err(error(format!(
                    "Invalid syntax. '{argument}' option is not allowed more than '1' time(s)."
                )));
            }
            found.push((name, value));
        }
        // There are no other computers to ask.
        if ["s", "u", "p"]
            .iter()
            .any(|name| found.iter().any(|(other, _)| other == name))
        {
            return Err(by_code(NOT_SUPPORTED));
        }
        Ok(Self(found))
    }

    fn has(&self, name: &str) -> bool {
        self.0.iter().any(|(other, _)| other == name)
    }

    fn get(&self, name: &str) -> Option<&str> {
        let found = self.0.iter().find(|(other, _)| other == name)?;
        found.1.as_deref()
    }

    fn need(&self, name: &str) -> Result<&str> {
        self.get(name)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                error(format!(
                    "Invalid syntax. Mandatory option '/{name}' is missing.\r\n\
                 Type \"SCHTASKS /?\" for usage."
                ))
            })
    }
}

fn invalid(option: &str) -> Failure {
    error(format!(
        "Invalid value for /{} option.",
        option.to_uppercase()
    ))
}

/// The order of the date here: the year, the month or the day first.
#[derive(Clone, Copy)]
enum Order {
    Month,
    Day,
    Year,
}

fn date_order() -> Order {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocaleInfoW(locale: u32, kind: u32, target: *mut u16, count: i32) -> i32;
    }
    const USER: u32 = 0x400;
    const ORDER: u32 = 0x21;
    let mut text = [0; 4];
    // SAFETY: the count is that of the target.
    unsafe { GetLocaleInfoW(USER, ORDER, text.as_mut_ptr(), 4) };
    match text[0] as u8 {
        b'1' => Order::Day,
        b'2' => Order::Year,
        _ => Order::Month,
    }
}

fn show_date(date: i64) -> String {
    let [year, month, day, ..] = parts(date);
    match date_order() {
        Order::Month => format!("{month}/{day}/{year}"),
        Order::Day => format!("{day:02}/{month:02}/{year}"),
        Order::Year => format!("{year}/{month:02}/{day:02}"),
    }
}

fn show_time(date: i64) -> String {
    let [.., hour, minute, second] = parts(date);
    format!("{hour}:{minute:02}:{second:02}")
}

fn show_both(date: Option<i64>, without: &str) -> String {
    date.map_or(without.into(), |date| {
        format!("{} {}", show_date(date), show_time(date))
    })
}

/// The start of that day. With the year first it is always understood.
fn read_date(text: &str) -> Option<i64> {
    let all: Vec<&str> = text.split(['/', '-', '.']).collect();
    let &[one, two, three] = all.as_slice() else {
        return None;
    };
    let (year, month, day) = match date_order() {
        _ if one.len() == 4 => (one, two, three),
        Order::Day => (three, two, one),
        _ => (three, one, two),
    };
    parse_date(&format!("{year}-{month}-{day}T00:00:00"), 0)
}

/// Seconds since the day starts.
fn read_time(text: &str) -> Option<i64> {
    parse_date(&format!("1970-01-01T{text}"), 0).filter(|_| !text.contains(['Z', '+', '-']))
}

// --- When ---

const DAY_NAMES: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];
const WEEK_NAMES: [&str; 5] = ["FIRST", "SECOND", "THIRD", "FOURTH", "LAST"];

/// The bits of a list with commas. `*` is all of them.
fn mask(text: &str, find: impl Fn(&str) -> Option<usize>, all: u32) -> Option<u32> {
    if text == "*" {
        return Some(all);
    }
    text.split(',')
        .try_fold(0, |mask, one| Some(mask | 1 << find(one.trim())?))
}

fn position(names: &[&str], length: usize) -> impl Fn(&str) -> Option<usize> {
    let names: Vec<String> = names
        .iter()
        .map(|name| name[..length.min(name.len())].to_uppercase())
        .collect();
    move |one| names.iter().position(|name| *name == one.to_uppercase())
}

/// What the options of `/create` say about when, with the kind of schedule in uppercase.
fn trigger_of(options: &Options, schedule: &str) -> Result<Trigger> {
    let number = |lowest: i64, highest: i64| match options.get("mo") {
        None => Ok(1),
        Some(text) => {
            let number = text.parse::<i64>().ok();
            let number = number.filter(|number| (lowest..=highest).contains(number));
            number.ok_or_else(|| invalid("mo"))
        }
    };
    let week_days = |usual: u32| match options.get("d") {
        None => Ok(usual),
        Some(text) => mask(text, position(&DAY_NAMES, 3), 0x7F).ok_or_else(|| invalid("d")),
    };
    let today = now().div_euclid(DAY);
    let start_day = match options.get("sd") {
        Some(text) => read_date(text)
            .ok_or_else(|| invalid("sd"))?
            .div_euclid(DAY),
        None => today,
    };
    let time = match options.get("st") {
        Some(text) => Some(read_time(text).ok_or_else(|| invalid("st"))?),
        None => None,
    };
    let mut repetition = Repetition::default();
    let [_, month, _] = date_of(start_day);
    let event = match schedule {
        "MINUTE" => {
            repetition.interval = 60 * number(1, 1439)?;
            Event::Time
        }
        "HOURLY" => {
            repetition.interval = 3600 * number(1, 23)?;
            Event::Time
        }
        "DAILY" => Event::Calendar(Days::Every(number(1, 365)?)),
        "WEEKLY" => Event::Calendar(Days::Weeks {
            interval: number(1, 52)?,
            days: week_days(1 << (start_day + 4).rem_euclid(7))?,
        }),
        "MONTHLY" => {
            let months = match options.get("m") {
                None => None,
                Some(text) => {
                    let months = mask(text, position(&MONTHS, 3), 0xFFF);
                    Some(months.ok_or_else(|| invalid("m"))?)
                }
            };
            let modifier = options.get("mo").unwrap_or("1").to_uppercase();
            if let Some(week) = position(&WEEK_NAMES, 6)(&modifier)
                && (modifier != "LAST" || options.has("d"))
            {
                Event::Calendar(Days::MonthWeek {
                    months: months.unwrap_or(0xFFF),
                    weeks: 1 << week,
                    days: match options.has("d") {
                        true => week_days(0)?,
                        false => return Err(wrong("/d")),
                    },
                })
            } else {
                let is_last = modifier == "LASTDAY";
                if is_last && months.is_none() {
                    return Err(wrong("/m"));
                }
                let of_month = |one: &str| {
                    let day = one.parse::<usize>().ok()?;
                    (1..=31).contains(&day).then_some(day - 1)
                };
                let days = match options.get("d") {
                    _ if is_last => 1 << 31,
                    None => 1,
                    Some(text) => mask(text, of_month, 0x7FFF_FFFF).ok_or_else(|| invalid("d"))?,
                };
                let step = if is_last { 1 } else { number(1, 12)? };
                let every = (0..12).step_by(step as usize);
                let every = every.fold(0, |mask, at| mask | 1 << ((month - 1 + at) % 12));
                Event::Calendar(Days::Month {
                    months: months.unwrap_or(every),
                    days,
                })
            }
        }
        "ONCE" => Event::Time,
        "ONSTART" => Event::Boot,
        "ONLOGON" => Event::Logon,
        "ONIDLE" => Event::Idle,
        "ONEVENT" => {
            // The log in `/ec`, and which of its events in `/mo`.
            let log = options.need("ec")?;
            let path = options.need("mo")?;
            let query = Node {
                attributes: vec![("Path".into(), log.into())],
                ..Node::with_text("Select", path)
            };
            let list = Node {
                children: vec![Node {
                    attributes: vec![("Id".into(), "0".into()), ("Path".into(), log.into())],
                    children: vec![query],
                    ..Node::new("Query")
                }],
                ..Node::new("QueryList")
            };
            let query = list.write_flat();
            if ordenes::events::query::Query::parse("", &query).is_none() {
                return Err(invalid("mo"));
            }
            let values = Vec::new();
            Event::Log { query, values }
        }
        _ => return Err(invalid("sc")),
    };
    let mut trigger = Trigger::new(event);
    if matches!(trigger.event, Event::Time | Event::Calendar(_)) {
        if schedule == "ONCE" && time.is_none() {
            return Err(wrong("/st"));
        }
        // Without a time it is the one of now, without its seconds.
        let time = time.unwrap_or(now().rem_euclid(DAY) / 60 * 60);
        trigger.start = Some(DAY * start_day + time);
        if schedule == "ONCE" && trigger.start < Some(now()) {
            say!("WARNING: The task may not run because /ST is earlier than current time.");
        }
        if let Some(text) = options.get("ri") {
            let minutes = text
                .parse::<i64>()
                .ok()
                .filter(|one| (1..=599_940).contains(one));
            repetition.interval = 60 * minutes.ok_or_else(|| invalid("ri"))?;
            repetition.duration = Some(3600);
        }
        if let Some(text) = options.get("du") {
            let (hours, minutes) = text.split_once(':').ok_or_else(|| invalid("du"))?;
            let both = (hours.parse::<u16>().ok(), minutes.parse::<u8>().ok());
            let (Some(hours), Some(minutes @ 0..60)) = both else {
                return Err(invalid("du"));
            };
            repetition.duration = Some(3600 * hours as i64 + 60 * minutes as i64);
        } else if let Some(text) = options.get("et") {
            let end = read_time(text).ok_or_else(|| invalid("et"))?;
            let duration = (end - time).rem_euclid(DAY);
            repetition.duration = Some(if duration == 0 { DAY } else { duration });
        }
        if repetition.duration.is_some() && repetition.interval == 0 {
            repetition.interval = 600;
        }
        repetition.stops_at_end = options.has("k");
        trigger.repetition = repetition;
    } else if let Some(text) = options.get("delay") {
        // `mmmm:ss`.
        let both = text.split_once(':');
        let both = both.and_then(|(a, b)| Some((a.parse::<u16>().ok()?, b.parse::<u8>().ok()?)));
        let (minutes, seconds) = both.ok_or_else(|| invalid("delay"))?;
        trigger.delay = 60 * minutes as i64 + seconds as i64;
    }
    if let Some(text) = options.get("ed") {
        let end = read_date(text).ok_or_else(|| invalid("ed"))?;
        trigger.end = Some(end + DAY - 1);
    }
    Ok(trigger)
}

/// Its program and its arguments. The program can have quotes, and spaces without them if it is
/// there.
fn action_of(line: &str) -> Action {
    let line = line.trim();
    let (program, arguments) = match line.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
        Some(parts) => parts,
        None => {
            let ends = line
                .match_indices(' ')
                .map(|(at, _)| at)
                .chain([line.len()]);
            let is_program = |at: &usize| {
                let path = &line[..*at];
                fs::metadata(path).is_ok_and(|data| data.is_file())
                    || fs::metadata(format!("{path}.exe")).is_ok_and(|data| data.is_file())
            };
            let first = line.find(' ').unwrap_or(line.len());
            line.split_at(ends.into_iter().find(is_program).unwrap_or(first))
        }
    };
    Action {
        program: program.into(),
        arguments: arguments.trim().into(),
        ..Action::default()
    }
}

// --- What it does ---

fn user_name() -> String {
    let name = |variable: &str| env::var(variable).unwrap_or_default();
    format!(r"{}\{}", name("COMPUTERNAME"), name("USERNAME"))
}

/// Who it runs as, from `/ru`.
fn set_user(task: &mut Task, user: &str) {
    match user.to_uppercase().as_str() {
        "" | "SYSTEM" | r"NT AUTHORITY\SYSTEM" => {
            task.user = SYSTEM_SID.into();
            task.logon.clear();
        }
        _ => {
            task.user = user.into();
            task.logon = "InteractiveToken".into();
        }
    }
}

fn set_level(task: &mut Task, options: &Options) -> Result {
    if let Some(level) = options.get("rl") {
        task.is_highest = match level.to_uppercase().as_str() {
            "HIGHEST" => true,
            "LIMITED" => false,
            _ => return Err(invalid("rl")),
        };
    }
    Ok(())
}

fn create(arguments: &[String]) -> Result<u8> {
    let options = Options::read(
        arguments,
        &[
            "s", "u", "ru", "sc", "mo", "d", "m", "i", "tn", "tr", "st", "ri", "et", "du", "sd",
            "ed", "ec", "rl", "delay", "xml",
        ],
        &["it", "np", "z", "f", "k", "v1", "hresult"],
        &["p", "rp"],
    )?;
    let path = full_path(options.need("tn")?);
    let exists = match tasks::get(&path) {
        Ok(_) => true,
        Err(FILE_NOT_FOUND) => false,
        Err(code) => return Err(by_code(code)),
    };
    let shown = options.need("tn")?;
    let mut task = if let Some(file) = options.get("xml") {
        let data = fs::read(file).map_err(|_| by_code(FILE_NOT_FOUND))?;
        let text = match data.as_slice() {
            [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(&ordenes::registry::units(rest)),
            data => String::from_utf8(data.to_vec())
                .unwrap_or_else(|_| pages::decode(data).into_owned()),
        };
        Task::parse(&text).map_err(by_code)?
    } else {
        let schedule = options.need("sc")?.to_uppercase();
        let action = action_of(options.need("tr")?);
        let mut trigger = trigger_of(&options, &schedule)?;
        let mut task = Task {
            author: user_name(),
            date: tasks::time::write_date(now()),
            user: user_sid().into(),
            logon: "InteractiveToken".into(),
            actions: vec![action],
            ..Task::default()
        };
        if trigger.event == Event::Idle {
            let minutes = options.get("i").and_then(|text| text.parse::<i64>().ok());
            let minutes = minutes.filter(|minutes| (1..=999).contains(minutes));
            task.settings.idle_duration = 60 * minutes.ok_or_else(|| invalid("i"))?;
            task.settings.only_if_idle = true;
        }
        if options.has("z") {
            if trigger.end.is_none()
                && trigger.event == Event::Time
                && trigger.repetition.interval == 0
            {
                trigger.end = trigger.start.map(|start| start + 60);
            }
            if trigger.end.is_none() {
                return Err(wrong("/ed"));
            }
            task.settings.delete_after = Some(0);
        }
        // Without rights, only for who creates it.
        if trigger.event == Event::Logon && !ordenes::elevation::is_elevated() {
            trigger.user = user_sid().into();
        }
        task.triggers.push(trigger);
        set_level(&mut task, &options)?;
        task
    };
    if let Some(user) = options.get("ru") {
        set_user(&mut task, user);
    }
    if exists && !options.has("f") {
        let question = format!(
            "WARNING: The task name \"{shown}\" already exists. Do you want to replace it (Y/N)? "
        );
        if !confirm(&question) {
            return Ok(1);
        }
    }
    tasks::register(&path, &task.write(), CREATE | UPDATE).map_err(by_code)?;
    say!("SUCCESS: The scheduled task \"{shown}\" has successfully been created.");
    Ok(0)
}

fn change(arguments: &[String]) -> Result<u8> {
    let options = Options::read(
        arguments,
        &[
            "s", "u", "tn", "ru", "tr", "st", "ri", "et", "du", "sd", "ed", "rl", "delay",
        ],
        &["it", "z", "k", "enable", "disable", "hresult"],
        &["p", "rp"],
    )?;
    let shown = options.need("tn")?;
    let (status, xml) = tasks::get(shown).map_err(by_code)?;
    let mut task = Task::parse(&xml).map_err(by_code)?;
    if options.0.len() < 2 {
        return Err(error(
            "Invalid syntax. At least one option must be specified along with /TN.",
        ));
    }
    if let Some(user) = options.get("ru") {
        set_user(&mut task, user);
    }
    if let Some(line) = options.get("tr") {
        task.actions = vec![action_of(line)];
    }
    set_level(&mut task, &options)?;
    if ["st", "sd", "ed", "ri", "et", "du", "k", "delay"]
        .iter()
        .any(|one| options.has(one))
    {
        // What it says is taken as if it were for a new one, and only that is changed.
        let is_timed = |one: &&mut Trigger| matches!(one.event, Event::Time | Event::Calendar(_));
        let own = match options.has("delay") {
            true => task.triggers.first_mut(),
            false => task.triggers.iter_mut().find(is_timed),
        };
        let own =
            own.ok_or_else(|| error("The option is not valid for the schedule of the task."))?;
        let new = trigger_of(
            &options,
            if options.has("delay") {
                "ONSTART"
            } else {
                "DAILY"
            },
        )?;
        let old = own.start.unwrap_or_default();
        let from = new.start.unwrap_or_default();
        let day = if options.has("sd") { from } else { old }.div_euclid(DAY);
        let time = if options.has("st") { from } else { old }.rem_euclid(DAY);
        if own.start.is_some() {
            own.start = Some(DAY * day + time);
        }
        if options.has("ed") {
            own.end = new.end;
        }
        if options.has("delay") {
            own.delay = new.delay;
        }
        if options.has("ri") {
            own.repetition.interval = new.repetition.interval;
        }
        if options.has("ri") || options.has("du") || options.has("et") {
            own.repetition.duration = match options.get("et") {
                Some(text) if !options.has("du") => {
                    let end = read_time(text).ok_or_else(|| invalid("et"))?;
                    Some((end - time).rem_euclid(DAY))
                        .filter(|one| *one > 0)
                        .or(Some(DAY))
                }
                _ => new.repetition.duration,
            };
            if own.repetition.interval == 0 {
                own.repetition.interval = new.repetition.interval;
            }
        }
        own.repetition.stops_at_end |= options.has("k");
    }
    if options.has("z") {
        if task.triggers.iter().any(|one| one.end.is_none()) {
            return Err(wrong("/ed"));
        }
        task.settings.delete_after = Some(0);
    }
    if options.has("enable") {
        task.settings.is_enabled = true;
    }
    let flags = if options.has("disable") {
        UPDATE | DISABLE
    } else {
        UPDATE
    };
    tasks::register(&status.path, &task.write(), flags).map_err(by_code)?;
    say!("SUCCESS: The parameters of scheduled task \"{shown}\" have been changed.");
    Ok(0)
}

fn delete(arguments: &[String]) -> Result<u8> {
    let options = Options::read(arguments, &["s", "u", "tn"], &["f", "hresult"], &["p"])?;
    let shown = options.need("tn")?;
    let paths: Vec<String> = if shown == "*" {
        let all = tasks::list("\\", false).map_err(by_code)?;
        all.into_iter().map(|one| one.path).collect()
    } else {
        vec![tasks::get(shown).map_err(by_code)?.0.path]
    };
    if !options.has("f") {
        let what = if shown == "*" {
            "all the tasks".into()
        } else {
            format!("the task \"{shown}\"")
        };
        if !confirm(&format!(
            "WARNING: Are you sure you want to remove {what} (Y/N)? "
        )) {
            return Ok(0);
        }
    }
    for path in paths {
        tasks::delete(&path).map_err(by_code)?;
        let name = if shown == "*" {
            path.trim_start_matches('\\')
        } else {
            shown
        };
        say!("SUCCESS: The scheduled task \"{name}\" was successfully deleted.");
    }
    Ok(0)
}

fn run_now(arguments: &[String]) -> Result<u8> {
    let options = Options::read(arguments, &["s", "u", "tn"], &["i", "hresult"], &["p"])?;
    let shown = options.need("tn")?;
    tasks::run(shown, &[]).map_err(by_code)?;
    say!("SUCCESS: Attempted to run the scheduled task \"{shown}\".");
    Ok(0)
}

fn end(arguments: &[String]) -> Result<u8> {
    let options = Options::read(arguments, &["s", "u", "tn"], &["hresult"], &["p"])?;
    let shown = options.need("tn")?;
    tasks::end(shown, 0).map_err(by_code)?;
    say!("SUCCESS: The scheduled task \"{shown}\" has been terminated successfully.");
    Ok(0)
}

// --- Showing them ---

fn state_name(state: u32) -> &'static str {
    match state {
        state::DISABLED => "Disabled",
        state::QUEUED => "Queued",
        state::READY => "Ready",
        state::RUNNING => "Running",
        _ => "Unknown",
    }
}

const SHORT: [&str; 3] = ["TaskName", "Next Run Time", "Status"];
const LONG: [&str; 28] = [
    "HostName",
    "TaskName",
    "Next Run Time",
    "Status",
    "Logon Mode",
    "Last Run Time",
    "Last Result",
    "Author",
    "Task To Run",
    "Start In",
    "Comment",
    "Scheduled Task State",
    "Idle Time",
    "Power Management",
    "Run As User",
    "Delete Task If Not Rescheduled",
    "Stop Task If Runs X Hours and X Mins",
    "Schedule",
    "Schedule Type",
    "Start Time",
    "Start Date",
    "End Date",
    "Days",
    "Months",
    "Repeat: Every",
    "Repeat: Until: Time",
    "Repeat: Until: Duration",
    "Repeat: Stop If Still Running",
];

fn chosen(mask: u32, names: &[&str]) -> String {
    let names = names
        .iter()
        .enumerate()
        .filter(|(at, _)| mask >> at & 1 != 0);
    let names: Vec<String> = names.map(|(_, name)| name[..3].to_uppercase()).collect();
    names.join(", ")
}

/// What there is about when: the last eleven fields of the long ones.
fn when(trigger: Option<&Trigger>) -> [String; 11] {
    const NONE: &str = "N/A";
    let none = || String::from(NONE);
    let Some(trigger) = trigger else {
        let mut all = [const { String::new() }; 11].map(|_| none());
        all[0] = "Scheduling data is not available in this format.".into();
        all[1] = "On demand only".into();
        return all;
    };
    let months = |months: u32| match months {
        0xFFF => "Every month".into(),
        months => chosen(months, &MONTHS),
    };
    let every = |count: i64, unit: &str| format!("Every {count} {unit}(s)");
    let (kind, days, own_months) = match &trigger.event {
        Event::Time if trigger.repetition.interval > 0 && trigger.repetition.duration.is_none() => {
            match trigger.repetition.interval % 3600 {
                0 => ("One Time Only, Hourly".into(), none(), none()),
                _ => ("One Time Only, Minute".into(), none(), none()),
            }
        }
        Event::Time => ("One Time Only".into(), none(), none()),
        Event::Boot => ("At system start up".into(), none(), none()),
        Event::Logon => ("At logon time".into(), none(), none()),
        Event::Idle => ("At idle time".into(), none(), none()),
        Event::Registration => ("When the task is created".into(), none(), none()),
        Event::Log { .. } => ("When an event occurs".into(), none(), none()),
        Event::Session(_) => ("When the session changes".into(), none(), none()),
        Event::Calendar(Days::Every(count)) => ("Daily ".into(), every(*count, "day"), none()),
        Event::Calendar(Days::Weeks { interval, days }) => (
            "Weekly".into(),
            chosen(*days, &WEEK),
            every(*interval, "week"),
        ),
        Event::Calendar(Days::Month { months: own, days }) => {
            let numbers = (0..32).filter(|at| days >> at & 1 != 0);
            let numbers: Vec<String> = numbers
                .map(|at| match at {
                    31 => "LAST".into(),
                    at => (at + 1).to_string(),
                })
                .collect();
            ("Monthly".into(), numbers.join(", "), months(*own))
        }
        Event::Calendar(Days::MonthWeek {
            months: own,
            weeks,
            days,
        }) => {
            let weeks = WEEK_NAMES
                .iter()
                .enumerate()
                .filter(|(at, _)| weeks >> at & 1 != 0);
            let weeks: Vec<&str> = weeks.map(|(_, name)| *name).collect();
            let days = format!("{} {}", weeks.join(", "), chosen(*days, &WEEK));
            ("Monthly".into(), days, months(*own))
        }
    };
    let span = |span: i64| format!("{} Hour(s), {} Minute(s)", span / 3600, span / 60 % 60);
    let disabled = || String::from("Disabled");
    let repeats = trigger.repetition.interval > 0;
    let duration = trigger.repetition.duration.map_or("None".into(), span);
    [
        "Scheduling data is not available in this format.".into(),
        kind,
        trigger.start.map_or_else(none, show_time),
        trigger.start.map_or_else(none, show_date),
        trigger.end.map_or_else(none, show_date),
        days,
        own_months,
        if repeats {
            span(trigger.repetition.interval)
        } else {
            disabled()
        },
        if repeats { "None".into() } else { disabled() },
        if repeats { duration } else { disabled() },
        match (repeats, trigger.repetition.stops_at_end) {
            (true, true) => "Enabled".into(),
            _ => disabled(),
        },
    ]
}

/// A row for each trigger.
fn long_rows(status: &Status, task: &Task) -> Vec<Vec<String>> {
    let settings = &task.settings;
    let not_empty = |text: &str| {
        if text.is_empty() {
            "N/A".into()
        } else {
            text.to_owned()
        }
    };
    let actions = task.actions.iter().map(|one| {
        let line = format!("{} {}", one.program, one.arguments);
        line.trim_end().to_owned()
    });
    let actions = actions.collect::<Vec<_>>().join(", ");
    let folder = task.actions.first().map_or("", |one| &one.folder);
    let user = match task.user.as_str() {
        SYSTEM_SID => "SYSTEM".into(),
        user if user == user_sid() => env::var("USERNAME").unwrap_or_default(),
        "" => task.group.clone(),
        user if user.starts_with("S-1-") => ordenes::registry::account(user),
        user => user.to_owned(),
    };
    let is_seen = task.logon == "InteractiveToken" || !task.group.is_empty();
    let mut power = Vec::new();
    if settings.stop_on_batteries {
        power.push("Stop On Battery Mode");
    }
    if settings.not_on_batteries {
        power.push("No Start On Batteries");
    }
    let first = vec![
        env::var("COMPUTERNAME").unwrap_or_default(),
        status.path.clone(),
        show_both(status.next, "N/A"),
        state_name(status.state).into(),
        if is_seen {
            "Interactive only"
        } else {
            "Interactive/Background"
        }
        .into(),
        show_both(status.last, "N/A"),
        (status.result as i32).to_string(),
        not_empty(&task.author),
        actions,
        not_empty(folder),
        not_empty(&task.description),
        if status.is_enabled {
            "Enabled"
        } else {
            "Disabled"
        }
        .into(),
        match settings.only_if_idle {
            true => format!(
                "Only Start If Idle for {} minutes",
                settings.idle_duration / 60
            ),
            false => "Disabled".into(),
        },
        power.join(", "),
        user,
        if settings.delete_after.is_some() {
            "Enabled"
        } else {
            "Disabled"
        }
        .into(),
        match settings.limit {
            0 => "Disabled".into(),
            limit => format!(
                "{:02}:{:02}:{:02}",
                limit / 3600,
                limit / 60 % 60,
                limit % 60
            ),
        },
    ];
    let row = |trigger| {
        let mut row = first.clone();
        row.extend(when(trigger));
        row
    };
    match task.triggers.as_slice() {
        [] => vec![row(None)],
        all => all.iter().map(|one| row(Some(one))).collect(),
    }
}

fn csv(row: &[String]) -> String {
    let cells: Vec<String> = row
        .iter()
        .map(|one| format!("\"{}\"", one.replace('"', "\"\"")))
        .collect();
    cells.join(",")
}

fn query(arguments: &[String]) -> Result<u8> {
    let options = Options::read(
        arguments,
        &["s", "u", "fo", "tn"],
        &["nh", "v", "hresult"],
        &["p", "xml"],
    )?;
    let of_task = |path: &str| -> Answer<(Status, Task)> {
        let (status, xml) = tasks::get(path)?;
        Ok((status, Task::parse(&xml)?))
    };
    let all: Vec<(Status, Task)> = match options.get("tn") {
        // A folder, with those that it has, or a task.
        Some(name) if !name.ends_with('\\') => vec![of_task(name).map_err(by_code)?],
        name => {
            let found = tasks::list(name.unwrap_or("\\"), name.is_none()).map_err(by_code)?;
            // It may have been deleted meanwhile.
            found
                .iter()
                .filter_map(|one| of_task(&one.path).ok())
                .collect()
        }
    };
    if options.has("xml") {
        if options.has("fo") || options.has("v") || options.has("nh") {
            return Err(error(
                "Invalid syntax. /XML cannot be used with /FO, /V or /NH.",
            ));
        }
        let is_one = all.len() == 1 && options.has("tn")
            || options
                .get("xml")
                .is_some_and(|one| one.eq_ignore_ascii_case("one"));
        if is_one {
            for (at, (_, task)) in all.iter().enumerate() {
                let xml = task.write();
                match at {
                    0 => say!("{}", xml.trim_end()),
                    _ => say!(
                        "{}",
                        xml.split_once("\r\n")
                            .map_or("", |parts| parts.1)
                            .trim_end()
                    ),
                }
            }
        } else {
            say!("<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n<Tasks>");
            for (status, task) in &all {
                let xml = task.write();
                let xml = xml
                    .split_once("\r\n")
                    .map_or("", |parts| parts.1)
                    .trim_end();
                say!("<!-- {} -->\r\n{xml}", status.path);
            }
            say!("</Tasks>");
        }
        return Ok(0);
    }
    let is_long = options.has("v");
    let names: &[&str] = if is_long { &LONG } else { &SHORT };
    let rows = |one: &(Status, Task), with_folder: bool| {
        let (status, task) = one;
        if is_long {
            return long_rows(status, task);
        }
        let name = status.path.rsplit('\\').next().unwrap_or_default();
        let next = show_both(status.next, "N/A");
        let name = if with_folder { &status.path } else { name };
        vec![vec![name.to_owned(), next, state_name(status.state).into()]]
    };
    let format = options.get("fo").unwrap_or("TABLE").to_uppercase();
    if format == "CSV" {
        for (at, one) in all.iter().enumerate() {
            if at == 0 && !options.has("nh") {
                say!(
                    "{}",
                    csv(&names
                        .iter()
                        .map(|name| name.to_string())
                        .collect::<Vec<_>>())
                );
            }
            for row in rows(one, true) {
                say!("{}", csv(&row));
            }
        }
        return Ok(0);
    }
    if format != "TABLE" && format != "LIST" {
        return Err(invalid("fo"));
    }
    if format == "LIST" && options.has("nh") {
        return Err(error(
            "Invalid syntax. /NH option is allowed only for \"TABLE\" and \"CSV\" formats.",
        ));
    }
    let mut last = None;
    let widths: Vec<usize> = match is_long {
        false => vec![40, 22, 15],
        true => names.iter().map(|name| name.len().max(22)).collect(),
    };
    let mut ordered: Vec<_> = all
        .iter()
        .map(|one| {
            let folder = one.0.path.rsplit_once('\\').map_or("", |parts| parts.0);
            (if folder.is_empty() { "\\" } else { folder }, one)
        })
        .collect();
    ordered.sort_by_key(|(folder, one)| (folder.to_lowercase(), one.0.path.to_lowercase()));
    if ordered.is_empty() {
        say!(
            "\r\nFolder: \\\r\nINFO: There are no scheduled tasks presently available at your access level."
        );
    }
    for (folder, one) in ordered {
        if last != Some(folder) {
            say!("\r\nFolder: {folder}");
            if format == "TABLE" && !options.has("nh") {
                let line = |cell: &dyn Fn(usize) -> String| {
                    (0..names.len()).map(cell).collect::<Vec<_>>().join(" ")
                };
                say!("{}", line(&|at| format!("{:<1$}", names[at], widths[at])));
                say!("{}", line(&|at| "=".repeat(widths[at])));
            }
            last = Some(folder);
        }
        for row in rows(one, format == "LIST") {
            if format == "LIST" {
                let width = names.iter().map(|name| name.len()).max().unwrap_or(0) + 2;
                if !is_long {
                    say!(
                        "{:<width$}{}",
                        "HostName:",
                        env::var("COMPUTERNAME").unwrap_or_default()
                    );
                }
                for (name, value) in names.iter().zip(&row) {
                    say!("{:<width$}{value}", format!("{name}:"));
                }
                say!("");
            } else {
                let cells = row.iter().zip(&widths).map(|(cell, &width)| {
                    let cell: String = cell.chars().take(width).collect();
                    format!("{cell:<width$}")
                });
                say!("{}", cells.collect::<Vec<_>>().join(" "));
            }
        }
    }
    Ok(0)
}

pub fn run(arguments: &[String]) -> Result<u8> {
    if arguments.iter().any(|one| one == "/?" || one == "-?") {
        help::show("schtasks");
        return Ok(0);
    }
    let Some((order, rest)) = arguments.split_first() else {
        return query(&[]);
    };
    match order.trim_start_matches(['/', '-']).to_lowercase().as_str() {
        "create" => create(rest),
        "change" => change(rest),
        "delete" => delete(rest),
        "run" => run_now(rest),
        "end" => end(rest),
        "query" => query(rest),
        _ => Err(error(format!(
            "Invalid argument/option - '{order}'.\r\nType \"SCHTASKS /?\" for usage."
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ordenes::tasks::time::day_number;

    fn trigger(schedule: &str, options: &[(&str, &str)]) -> Option<Trigger> {
        let options = options
            .iter()
            .map(|(name, value)| (name.to_string(), Some(value.to_string())));
        trigger_of(&Options(options.collect()), schedule).ok()
    }

    #[test]
    fn schedules_are_understood() {
        let start = |options: &[(&str, &str)]| trigger("ONCE", options).and_then(|one| one.start);
        let day = DAY * day_number(2030, 5, 6);
        assert_eq!(
            start(&[("st", "09:30"), ("sd", "2030/05/06")]),
            Some(day + 34_200)
        );
        assert_eq!(start(&[]), None);
        assert_eq!(start(&[("st", "25:00")]), None);
        let days = |schedule, options: &[(&str, &str)]| match trigger(schedule, options)?.event {
            Event::Calendar(days) => Some(days),
            _ => None,
        };
        let date = ("sd", "2030/05/06");
        let weeks = days("WEEKLY", &[("d", "MON,fri"), ("mo", "2")]);
        assert_eq!(
            weeks,
            Some(Days::Weeks {
                interval: 2,
                days: 0b100010
            })
        );
        let last = days("MONTHLY", &[("mo", "LASTDAY"), ("m", "JAN,DEC")]);
        assert_eq!(
            last,
            Some(Days::Month {
                months: 0b100000000001,
                days: 1 << 31
            })
        );
        let every = days("MONTHLY", &[("mo", "3"), date, ("d", "31")]);
        assert_eq!(
            every,
            Some(Days::Month {
                months: 0b10010010010,
                days: 1 << 30
            })
        );
        let second = days("MONTHLY", &[("mo", "second"), ("d", "SUN")]);
        assert_eq!(
            second,
            Some(Days::MonthWeek {
                months: 0xFFF,
                weeks: 2,
                days: 1
            })
        );
        for wrong in [("mo", "0"), ("d", "XXX"), ("mo", "53")] {
            assert_eq!(days("WEEKLY", &[wrong]), None);
        }
        let minutes = trigger("MINUTE", &[("mo", "5"), ("st", "10:00"), ("et", "09:00")]).unwrap();
        assert_eq!(minutes.repetition.interval, 300);
        assert_eq!(minutes.repetition.duration, Some(23 * 3600));
        assert_eq!(trigger("ONEVENT", &[]), None);
        assert_eq!(
            trigger("ONSTART", &[("delay", "0001:30")]).unwrap().delay,
            90
        );
    }

    #[test]
    fn programs_are_separated() {
        let both = |line| {
            let action = action_of(line);
            (action.program, action.arguments)
        };
        let expected = (r"C:\a b\c.exe".to_owned(), "/x \"y\"".to_owned());
        assert_eq!(both("\"C:\\a b\\c.exe\" /x \"y\""), expected);
        assert_eq!(both("notepad a.txt"), ("notepad".into(), "a.txt".into()));
    }
}
