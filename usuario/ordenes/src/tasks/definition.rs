//! What a scheduled task is, and how it is written in XML, which is the format of Windows.

use super::time::{Days, Repetition, next, parse_date, parse_span, write_date, write_span};
use super::xml::Node;
use super::{MALFORMED, NOT_SUPPORTED, UNEXPECTED, now, offset};
use crate::events::query::{self, Query};
use crate::manager::Answer;

const NAMESPACE: &str = "http://schemas.microsoft.com/windows/2004/02/mit/task";

pub const MONTHS: [&str; 12] = [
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
    "December",
];
pub const WEEK: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// What makes a task start. What is seconds is a span of time.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Time,
    Calendar(Days),
    Boot,
    Logon,
    Idle,
    Registration,
    /// One of the event log.
    Log {
        /// The query, as `ordenes::events::query` reads it.
        query: String,
        /// Names, and the paths of what they are in the event: they go in the arguments.
        values: Vec<(String, String)>,
    },
    Session(Change),
}

/// What can happen with a session. The numbers are those of Windows, for the programs too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Connect = 1,
    Disconnect = 2,
    RemoteConnect = 3,
    RemoteDisconnect = 4,
    Lock = 7,
    Unlock = 8,
}

pub const CHANGES: [(Change, &str); 6] = [
    (Change::Connect, "ConsoleConnect"),
    (Change::Disconnect, "ConsoleDisconnect"),
    (Change::RemoteConnect, "RemoteConnect"),
    (Change::RemoteDisconnect, "RemoteDisconnect"),
    (Change::Lock, "SessionLock"),
    (Change::Unlock, "SessionUnlock"),
];

/// A query for the events of a log with that source and that number, if they are given.
pub fn log_query(log: &str, source: &str, id: &str) -> String {
    let mut conditions = Vec::new();
    if !source.is_empty() {
        let quote = if source.contains('\'') { '"' } else { '\'' };
        conditions.push(format!("Provider[@Name={quote}{source}{quote}]"));
    }
    if !id.is_empty() {
        conditions.push(format!("EventID={id}"));
    }
    let path = match conditions.is_empty() {
        true => "*".to_owned(),
        false => format!("*[System[{}]]", conditions.join(" and ")),
    };
    let mut list = Node::new("QueryList");
    let mut query = Node::new("Query");
    query.attributes = vec![("Id".into(), "0".into()), ("Path".into(), log.into())];
    let mut select = Node::with_text("Select", path);
    select.attributes = vec![("Path".into(), log.into())];
    query.children = vec![select];
    list.children = vec![query];
    list.write_flat()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trigger {
    pub event: Event,
    pub id: String,
    pub is_enabled: bool,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub repetition: Repetition,
    /// How long after the event, or how much later at random.
    pub delay: i64,
    pub limit: Option<i64>,
    pub user: String,
}

impl Trigger {
    pub fn new(event: Event) -> Self {
        Self {
            event,
            id: String::new(),
            is_enabled: true,
            start: None,
            end: None,
            repetition: Repetition::default(),
            delay: 0,
            limit: None,
            user: String::new(),
        }
    }

    /// Whether one that is not of a time can fire now.
    pub fn is_active(&self, now: i64) -> bool {
        self.is_enabled
            && self.start.is_none_or(|start| start <= now)
            && self.end.is_none_or(|end| now <= end)
    }

    /// When it fires after `after`. `event` is when what it waits for happened, for those that do
    /// not wait for a time.
    pub fn next(&self, event: Option<i64>, after: i64) -> Option<i64> {
        if !self.is_enabled {
            return None;
        }
        let (start, days) = match &self.event {
            Event::Time => (self.start?, None),
            Event::Calendar(days) => (self.start?, Some(days)),
            _ => {
                let event = event?;
                if self.start.is_some_and(|start| event < start) {
                    return None;
                }
                (event + self.delay, None)
            }
        };
        next(start, self.end, days, &self.repetition, after)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Action {
    pub id: String,
    pub program: String,
    pub arguments: String,
    pub folder: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Instances {
    Parallel,
    Queue,
    IgnoreNew,
    StopExisting,
}

pub const INSTANCES: [(Instances, &str); 4] = [
    (Instances::Parallel, "Parallel"),
    (Instances::Queue, "Queue"),
    (Instances::IgnoreNew, "IgnoreNew"),
    (Instances::StopExisting, "StopExisting"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub instances: Instances,
    pub not_on_batteries: bool,
    pub stop_on_batteries: bool,
    pub allows_hard_terminate: bool,
    pub start_when_available: bool,
    pub needs_network: bool,
    pub idle_duration: i64,
    pub idle_wait: i64,
    pub stop_on_idle_end: bool,
    pub restart_on_idle: bool,
    pub on_demand: bool,
    pub is_enabled: bool,
    pub is_hidden: bool,
    pub only_if_idle: bool,
    pub wakes: bool,
    /// Zero if there is none.
    pub limit: i64,
    pub priority: i64,
    pub restart_interval: i64,
    pub restart_count: i64,
    pub delete_after: Option<i64>,
}

impl Default for Settings {
    /// Those of a definition that says nothing.
    fn default() -> Self {
        Self {
            instances: Instances::IgnoreNew,
            not_on_batteries: true,
            stop_on_batteries: true,
            allows_hard_terminate: true,
            start_when_available: false,
            needs_network: false,
            idle_duration: 600,
            idle_wait: 3600,
            stop_on_idle_end: true,
            restart_on_idle: false,
            on_demand: true,
            is_enabled: true,
            is_hidden: false,
            only_if_idle: false,
            wakes: false,
            limit: 72 * 3600,
            priority: 7,
            restart_interval: 0,
            restart_count: 0,
            delete_after: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    /// The second number of the version of the format.
    pub schema: Option<i64>,
    /// What a program keeps in it for itself.
    pub data: String,
    /// How the definition calls who it runs as, for itself and for the user.
    pub principal: String,
    pub display_name: String,
    pub author: String,
    pub description: String,
    pub date: String,
    pub source: String,
    pub documentation: String,
    pub version: String,
    pub uri: String,
    /// Who can use it, as text (SDDL). Empty if nobody has decided it.
    pub security: String,
    pub triggers: Vec<Trigger>,
    pub user: String,
    pub group: String,
    /// How the user is there: `InteractiveToken`, `S4U`, `Password`…
    pub logon: String,
    pub is_highest: bool,
    pub settings: Settings,
    pub actions: Vec<Action>,
}

fn flag(node: &Node, name: &str, usual: bool) -> Answer<bool> {
    match node.text_of(name) {
        None => Ok(usual),
        Some("true" | "1") => Ok(true),
        Some("false" | "0") => Ok(false),
        Some(_) => Err(MALFORMED),
    }
}

fn read<T>(node: &Node, name: &str, read: impl Fn(&str) -> Option<T>) -> Answer<Option<T>> {
    let text = node.text_of(name);
    text.map(|text| read(text).ok_or(MALFORMED)).transpose()
}

fn span(node: &Node, name: &str, usual: i64) -> Answer<i64> {
    Ok(read(node, name, parse_span)?.unwrap_or(usual))
}

/// The bits of those of a list that are there as elements.
fn mask(node: Option<&Node>, names: &[&str]) -> Answer<u32> {
    let mut found = 0;
    for child in node.map_or(&[][..], |node| &node.children) {
        let at = names.iter().position(|name| *name == child.name);
        found |= 1 << at.ok_or(MALFORMED)?;
    }
    Ok(found)
}

const ALL_MONTHS: u32 = 0xFFF;

fn read_days(node: &Node) -> Answer<Days> {
    let number = |node: &Node, name| {
        let number = read(node, name, |text| text.parse::<i64>().ok())?.unwrap_or(1);
        if number < 1 {
            Err(MALFORMED)
        } else {
            Ok(number)
        }
    };
    let months = |node: &Node| match node.child("Months") {
        None => Ok(ALL_MONTHS),
        months => mask(months, &MONTHS),
    };
    for child in &node.children {
        return Ok(match child.name.as_str() {
            "ScheduleByDay" => Days::Every(number(child, "DaysInterval")?),
            "ScheduleByWeek" => Days::Weeks {
                interval: number(child, "WeeksInterval")?,
                days: mask(child.child("DaysOfWeek"), &WEEK)?,
            },
            "ScheduleByMonth" => {
                let mut days = 0;
                for day in child
                    .child("DaysOfMonth")
                    .map_or(&[][..], |node| &node.children)
                {
                    days |= match day.text.trim() {
                        "Last" => 1 << 31,
                        day => match day.parse() {
                            Ok(day @ 1..=31) => 1_u32 << (day - 1),
                            _ => return Err(MALFORMED),
                        },
                    };
                }
                Days::Month {
                    months: months(child)?,
                    days,
                }
            }
            "ScheduleByMonthDayOfWeek" => {
                let mut weeks = 0;
                for week in child.child("Weeks").map_or(&[][..], |node| &node.children) {
                    weeks |= match week.text.trim() {
                        "Last" => 1 << 4,
                        week => match week.parse() {
                            Ok(week @ 1..=4) => 1_u32 << (week - 1),
                            _ => return Err(MALFORMED),
                        },
                    };
                }
                Days::MonthWeek {
                    months: months(child)?,
                    weeks: if weeks == 0 { 0xF } else { weeks },
                    days: mask(child.child("DaysOfWeek"), &WEEK)?,
                }
            }
            _ => continue,
        });
    }
    Err(MALFORMED)
}

/// Those of a mask, as elements, inside another one.
fn write_mask(name: &str, mask: u32, names: &[&str]) -> Node {
    let mut node = Node::new(name);
    let chosen = names
        .iter()
        .enumerate()
        .filter(|(at, _)| mask >> at & 1 != 0);
    node.children = chosen.map(|(_, name)| Node::new(name)).collect();
    node
}

fn write_days(days: &Days) -> Node {
    let number = |name: &str, number: i64| Node::with_text(name, number.to_string());
    let list = |name: &str, one: &str, mask: u32, last: u32| {
        let mut node = Node::new(name);
        for at in (0..=last).filter(|at| mask >> at & 1 != 0) {
            let text = if at == last {
                "Last".into()
            } else {
                (at + 1).to_string()
            };
            node.children.push(Node::with_text(one, text));
        }
        node
    };
    let (name, children) = match *days {
        Days::Every(interval) => ("ScheduleByDay", vec![number("DaysInterval", interval)]),
        Days::Weeks { interval, days } => (
            "ScheduleByWeek",
            vec![
                write_mask("DaysOfWeek", days, &WEEK),
                number("WeeksInterval", interval),
            ],
        ),
        Days::Month { months, days } => (
            "ScheduleByMonth",
            vec![
                list("DaysOfMonth", "Day", days, 31),
                write_mask("Months", months, &MONTHS),
            ],
        ),
        Days::MonthWeek {
            months,
            weeks,
            days,
        } => (
            "ScheduleByMonthDayOfWeek",
            vec![
                list("Weeks", "Week", weeks, 4),
                write_mask("DaysOfWeek", days, &WEEK),
                write_mask("Months", months, &MONTHS),
            ],
        ),
    };
    Node {
        children,
        ..Node::new(name)
    }
}

fn read_log(node: &Node) -> Answer<Event> {
    let query = node.text_of("Subscription").unwrap_or_default().to_owned();
    if Query::parse("", &query).is_none_or(|query| query.channels().iter().any(String::is_empty)) {
        return Err(MALFORMED);
    }
    let mut values = Vec::new();
    for one in node
        .child("ValueQueries")
        .map_or(&[][..], |node| &node.children)
    {
        let name = one.attribute("name").ok_or(MALFORMED)?;
        let path = one.text.trim().to_owned();
        query::Path::parse(&path).ok_or(MALFORMED)?;
        values.push((name.to_owned(), path));
    }
    Ok(Event::Log { query, values })
}

fn read_trigger(node: &Node) -> Answer<Trigger> {
    let event = match node.name.as_str() {
        "TimeTrigger" => Event::Time,
        "CalendarTrigger" => Event::Calendar(read_days(node)?),
        "BootTrigger" => Event::Boot,
        "LogonTrigger" => Event::Logon,
        "IdleTrigger" => Event::Idle,
        "RegistrationTrigger" => Event::Registration,
        "EventTrigger" => read_log(node)?,
        "SessionStateChangeTrigger" => {
            let change = read(node, "StateChange", |text| {
                CHANGES.iter().find(|one| one.1 == text).map(|one| one.0)
            })?;
            Event::Session(change.ok_or(MALFORMED)?)
        }
        // Something of Windows inside, which is not documented.
        "WnfStateChangeTrigger" => return Err(NOT_SUPPORTED),
        _ => return Err(UNEXPECTED),
    };
    let date = |text: &str| parse_date(text, offset());
    let mut trigger = Trigger::new(event);
    trigger.id = node.attribute("id").unwrap_or_default().into();
    trigger.is_enabled = flag(node, "Enabled", true)?;
    trigger.start = read(node, "StartBoundary", date)?;
    trigger.end = read(node, "EndBoundary", date)?;
    trigger.limit = read(node, "ExecutionTimeLimit", parse_span)?;
    let delay = if trigger.event == Event::Time || matches!(trigger.event, Event::Calendar(_)) {
        if trigger.start.is_none() {
            return Err(MALFORMED);
        }
        "RandomDelay"
    } else {
        "Delay"
    };
    trigger.delay = span(node, delay, 0)?;
    trigger.user = node.text_of("UserId").unwrap_or_default().into();
    if let Some(node) = node.child("Repetition") {
        trigger.repetition = Repetition {
            interval: span(node, "Interval", 0)?,
            duration: read(node, "Duration", parse_span)?.filter(|duration| *duration > 0),
            stops_at_end: flag(node, "StopAtDurationEnd", false)?,
        };
        if (1..60).contains(&trigger.repetition.interval) {
            return Err(MALFORMED);
        }
    }
    Ok(trigger)
}

fn write_trigger(trigger: &Trigger) -> Node {
    let (name, delay) = match trigger.event {
        Event::Time => ("TimeTrigger", "RandomDelay"),
        Event::Calendar(_) => ("CalendarTrigger", "RandomDelay"),
        Event::Boot => ("BootTrigger", "Delay"),
        Event::Logon => ("LogonTrigger", "Delay"),
        Event::Idle => ("IdleTrigger", "Delay"),
        Event::Registration => ("RegistrationTrigger", "Delay"),
        Event::Log { .. } => ("EventTrigger", "Delay"),
        Event::Session(_) => ("SessionStateChangeTrigger", "Delay"),
    };
    let mut node = Node::new(name);
    if !trigger.id.is_empty() {
        node.attributes.push(("id".into(), trigger.id.clone()));
    }
    if trigger.repetition.interval > 0 {
        let repetition = &trigger.repetition;
        let mut inside = Node::new("Repetition");
        inside.children = vec![Node::with_text("Interval", write_span(repetition.interval))];
        if let Some(duration) = repetition.duration {
            inside
                .children
                .push(Node::with_text("Duration", write_span(duration)));
        }
        let stops = repetition.stops_at_end.to_string();
        inside
            .children
            .push(Node::with_text("StopAtDurationEnd", stops));
        node.children.push(inside);
    }
    let mut add = |name: &str, text: String| node.children.push(Node::with_text(name, text));
    if let Some(start) = trigger.start {
        add("StartBoundary", write_date(start));
    }
    if let Some(end) = trigger.end {
        add("EndBoundary", write_date(end));
    }
    if let Some(limit) = trigger.limit {
        add("ExecutionTimeLimit", write_span(limit));
    }
    add("Enabled", trigger.is_enabled.to_string());
    if let Event::Log { query, .. } = &trigger.event {
        add("Subscription", query.clone());
    }
    if trigger.delay > 0 {
        add(delay, write_span(trigger.delay));
    }
    if !trigger.user.is_empty() {
        add("UserId", trigger.user.clone());
    }
    match &trigger.event {
        Event::Calendar(days) => node.children.push(write_days(days)),
        Event::Session(change) => {
            let name = CHANGES.iter().find(|one| one.0 == *change);
            add("StateChange", name.map_or("", |one| one.1).into());
        }
        Event::Log { values, .. } if !values.is_empty() => {
            let mut inside = Node::new("ValueQueries");
            let one = |(name, path): &(String, String)| Node {
                attributes: vec![("name".into(), name.clone())],
                ..Node::with_text("Value", path)
            };
            inside.children = values.iter().map(one).collect();
            node.children.push(inside);
        }
        _ => {}
    }
    node
}

fn read_settings(node: &Node) -> Answer<Settings> {
    let usual = Settings::default();
    let empty = Node::default();
    let idle = node.child("IdleSettings").unwrap_or(&empty);
    let restart = node.child("RestartOnFailure").unwrap_or(&empty);
    let number = |node, name, usual| {
        let found = read(node, name, |text| text.parse::<i64>().ok())?;
        Ok::<i64, u32>(found.unwrap_or(usual))
    };
    let instances = read(node, "MultipleInstancesPolicy", |text| {
        INSTANCES.iter().find(|one| one.1 == text).map(|one| one.0)
    })?;
    Ok(Settings {
        instances: instances.unwrap_or(usual.instances),
        not_on_batteries: flag(node, "DisallowStartIfOnBatteries", true)?,
        stop_on_batteries: flag(node, "StopIfGoingOnBatteries", true)?,
        allows_hard_terminate: flag(node, "AllowHardTerminate", true)?,
        start_when_available: flag(node, "StartWhenAvailable", false)?,
        needs_network: flag(node, "RunOnlyIfNetworkAvailable", false)?,
        idle_duration: span(idle, "Duration", usual.idle_duration)?,
        idle_wait: span(idle, "WaitTimeout", usual.idle_wait)?,
        stop_on_idle_end: flag(idle, "StopOnIdleEnd", true)?,
        restart_on_idle: flag(idle, "RestartOnIdle", false)?,
        on_demand: flag(node, "AllowStartOnDemand", true)?,
        is_enabled: flag(node, "Enabled", true)?,
        is_hidden: flag(node, "Hidden", false)?,
        only_if_idle: flag(node, "RunOnlyIfIdle", false)?,
        wakes: flag(node, "WakeToRun", false)?,
        limit: span(node, "ExecutionTimeLimit", usual.limit)?,
        priority: number(node, "Priority", usual.priority)?,
        restart_interval: span(restart, "Interval", 0)?,
        restart_count: number(restart, "Count", 0)?,
        delete_after: read(node, "DeleteExpiredTaskAfter", parse_span)?,
    })
}

fn write_settings(settings: &Settings) -> Node {
    let one = settings;
    let name = INSTANCES.iter().find(|name| name.0 == one.instances);
    let flag = |name: &str, value: bool| Node::with_text(name, value.to_string());
    let mut node = Node::new("Settings");
    node.children = vec![
        Node::with_text("MultipleInstancesPolicy", name.map_or("", |name| name.1)),
        flag("DisallowStartIfOnBatteries", one.not_on_batteries),
        flag("StopIfGoingOnBatteries", one.stop_on_batteries),
        flag("AllowHardTerminate", one.allows_hard_terminate),
        flag("StartWhenAvailable", one.start_when_available),
        flag("RunOnlyIfNetworkAvailable", one.needs_network),
        Node {
            children: vec![
                Node::with_text("Duration", write_span(one.idle_duration)),
                Node::with_text("WaitTimeout", write_span(one.idle_wait)),
                flag("StopOnIdleEnd", one.stop_on_idle_end),
                flag("RestartOnIdle", one.restart_on_idle),
            ],
            ..Node::new("IdleSettings")
        },
        flag("AllowStartOnDemand", one.on_demand),
        flag("Enabled", one.is_enabled),
        flag("Hidden", one.is_hidden),
        flag("RunOnlyIfIdle", one.only_if_idle),
        flag("WakeToRun", one.wakes),
        Node::with_text("ExecutionTimeLimit", write_span(one.limit)),
        Node::with_text("Priority", one.priority.to_string()),
    ];
    if let Some(span) = one.delete_after {
        let text = write_span(span);
        node.children
            .push(Node::with_text("DeleteExpiredTaskAfter", text));
    }
    if one.restart_interval > 0 && one.restart_count > 0 {
        let mut restart = Node::new("RestartOnFailure");
        restart.children = vec![
            Node::with_text("Interval", write_span(one.restart_interval)),
            Node::with_text("Count", one.restart_count.to_string()),
        ];
        node.children.push(restart);
    }
    node
}

impl Task {
    pub fn parse(text: &str) -> Answer<Self> {
        let root = Node::parse(text).ok_or(MALFORMED)?;
        if root.name != "Task" {
            return Err(MALFORMED);
        }
        let mut task = Self::default();
        let version = root
            .attribute("version")
            .and_then(|text| text.strip_prefix("1."));
        task.schema = version.and_then(|text| text.parse().ok());
        for node in &root.children {
            let text = |name| node.text_of(name).unwrap_or_default().to_owned();
            match node.name.as_str() {
                "RegistrationInfo" => {
                    task.author = text("Author");
                    task.description = text("Description");
                    task.date = text("Date");
                    task.source = text("Source");
                    task.documentation = text("Documentation");
                    task.version = text("Version");
                    task.uri = text("URI");
                    task.security = text("SecurityDescriptor");
                }
                "Triggers" => {
                    let all = node.children.iter().map(read_trigger);
                    task.triggers = all.collect::<Answer<_>>()?;
                }
                "Principals" => {
                    // There is only one.
                    if let Some(node) = node.child("Principal") {
                        let text = |name| node.text_of(name).unwrap_or_default().to_owned();
                        task.principal = node.attribute("id").unwrap_or_default().into();
                        task.display_name = text("DisplayName");
                        task.user = text("UserId");
                        task.group = text("GroupId");
                        task.logon = text("LogonType");
                        task.is_highest = match node.text_of("RunLevel") {
                            None | Some("LeastPrivilege") => false,
                            Some("HighestAvailable") => true,
                            Some(_) => return Err(MALFORMED),
                        };
                    }
                }
                "Settings" => task.settings = read_settings(node)?,
                "Actions" => {
                    for node in &node.children {
                        match node.name.as_str() {
                            "Exec" => {}
                            // Objects, mails and messages: Windows no longer does the last two.
                            "ComHandler" | "SendEmail" | "ShowMessage" => {
                                return Err(NOT_SUPPORTED);
                            }
                            _ => return Err(UNEXPECTED),
                        }
                        let text = |name| node.text_of(name).unwrap_or_default().to_owned();
                        task.actions.push(Action {
                            id: node.attribute("id").unwrap_or_default().into(),
                            program: text("Command"),
                            arguments: text("Arguments"),
                            folder: text("WorkingDirectory"),
                        });
                    }
                }
                "Data" => task.data = node.text.clone(),
                _ => return Err(UNEXPECTED),
            }
        }
        Ok(task)
    }

    /// Whether it can be saved: it has to do something, and with a program.
    pub fn check(&self) -> Answer {
        match self.actions.is_empty() || self.actions.iter().any(|one| one.program.is_empty()) {
            true => Err(MALFORMED),
            false => Ok(()),
        }
    }

    pub fn write(&self) -> String {
        let mut root = Node::new("Task");
        root.attributes = vec![
            ("version".into(), format!("1.{}", self.schema.unwrap_or(2))),
            ("xmlns".into(), NAMESPACE.into()),
        ];
        let texts = |name: &str, all: &[(&str, &String)]| {
            let mut node = Node::new(name);
            let all = all.iter().filter(|(_, text)| !text.is_empty());
            node.children = all
                .map(|(name, text)| Node::with_text(name, *text))
                .collect();
            node
        };
        root.children.push(texts(
            "RegistrationInfo",
            &[
                ("Date", &self.date),
                ("Author", &self.author),
                ("Version", &self.version),
                ("Description", &self.description),
                ("URI", &self.uri),
                ("Source", &self.source),
                ("Documentation", &self.documentation),
                ("SecurityDescriptor", &self.security),
            ],
        ));
        let mut triggers = Node::new("Triggers");
        triggers.children = self.triggers.iter().map(write_trigger).collect();
        root.children.push(triggers);
        let mut principal = texts(
            "Principal",
            &[
                ("DisplayName", &self.display_name),
                ("UserId", &self.user),
                ("GroupId", &self.group),
                ("LogonType", &self.logon),
            ],
        );
        let id = match self.principal.as_str() {
            "" => "Author",
            id => id,
        };
        principal.attributes = vec![("id".into(), id.into())];
        let level = if self.is_highest {
            "HighestAvailable"
        } else {
            "LeastPrivilege"
        };
        principal.children.push(Node::with_text("RunLevel", level));
        root.children.push(Node {
            children: vec![principal],
            ..Node::new("Principals")
        });
        root.children.push(write_settings(&self.settings));
        if !self.data.is_empty() {
            root.children.push(Node::with_text("Data", &self.data));
        }
        let mut actions = Node::new("Actions");
        actions.attributes = vec![("Context".into(), id.into())];
        for action in &self.actions {
            let mut node = texts(
                "Exec",
                &[
                    ("Command", &action.program),
                    ("Arguments", &action.arguments),
                    ("WorkingDirectory", &action.folder),
                ],
            );
            if !action.id.is_empty() {
                node.attributes = vec![("id".into(), action.id.clone())];
            }
            actions.children.push(node);
        }
        root.children.push(actions);
        root.write()
    }

    /// When it starts because of the time, from now on.
    pub fn next_time(&self) -> Option<i64> {
        let now = now();
        let all = self.triggers.iter().filter_map(|one| one.next(None, now));
        all.min().filter(|_| self.settings.is_enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_goes_and_comes_back() {
        let calendar = |days| Trigger {
            start: parse_date("2026-12-31T09:30:00", 0),
            ..Trigger::new(Event::Calendar(days))
        };
        let task = Task {
            schema: Some(4),
            data: "own".into(),
            principal: "Who".into(),
            author: "a & b".into(),
            description: "<what it does>".into(),
            triggers: vec![
                Trigger {
                    delay: 90,
                    ..Trigger::new(Event::Boot)
                },
                Trigger {
                    end: parse_date("2030-01-01T00:00:00", 0),
                    repetition: Repetition {
                        interval: 300,
                        duration: Some(3600),
                        stops_at_end: true,
                    },
                    ..calendar(Days::Every(3))
                },
                calendar(Days::Weeks {
                    interval: 2,
                    days: 0b1000001,
                }),
                calendar(Days::Month {
                    months: 0b100000000001,
                    days: 1 << 31 | 1 << 30 | 1,
                }),
                Trigger {
                    delay: 5,
                    ..Trigger::new(Event::Log {
                        query: log_query("System", "It's", "7036"),
                        values: vec![("one".into(), "Event/System/EventID".into())],
                    })
                },
                Trigger {
                    user: "usuario".into(),
                    ..Trigger::new(Event::Session(Change::Unlock))
                },
                calendar(Days::MonthWeek {
                    months: ALL_MONTHS,
                    weeks: 0b10010,
                    days: 0b10,
                }),
            ],
            user: "S-1-5-18".into(),
            is_highest: true,
            settings: Settings {
                delete_after: Some(0),
                restart_interval: 60,
                restart_count: 3,
                instances: Instances::Queue,
                ..Settings::default()
            },
            actions: vec![Action {
                program: r"C:\a b.exe".into(),
                arguments: "\"x\" <y>".into(),
                ..Action::default()
            }],
            ..Task::default()
        };
        assert_eq!(Task::parse(&task.write()), Ok(task));
    }

    #[test]
    fn what_is_not_done_is_said() {
        let with = |inside: &str| Task::parse(&format!("<Task>{inside}</Task>")).err();
        assert_eq!(
            with("<Triggers><WnfStateChangeTrigger/></Triggers>"),
            Some(NOT_SUPPORTED)
        );
        let of = |query: &str| {
            let query = format!("<Subscription>{query}</Subscription>");
            with(&format!(
                "<Triggers><EventTrigger>{query}</EventTrigger></Triggers>"
            ))
        };
        assert_eq!(of("*[System"), Some(MALFORMED));
        assert_eq!(of("&lt;QueryList/&gt;"), Some(MALFORMED));
        assert_eq!(
            with("<Actions><ComHandler/></Actions>"),
            Some(NOT_SUPPORTED)
        );
        assert_eq!(with("<Triggers><TimeTrigger/></Triggers>"), Some(MALFORMED));
        assert_eq!(with("<Nothing/>"), Some(UNEXPECTED));
        assert_eq!(
            with("<Settings><Enabled>x</Enabled></Settings>"),
            Some(MALFORMED)
        );
        assert_eq!(with(""), None);
    }
}
