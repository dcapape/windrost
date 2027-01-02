//! The scheduled tasks: when each one has to start, and running it.
//!
//! Each one is an XML file in `C:\Windows\System32\Tasks`, as in Windows. What is known about how it
//! went is in the registry.

use crate::ending::is_on_battery;
use crate::events;
use crate::native::Readers;
use crate::native::{self, Console, Process, expand};
use crate::task_rights;
use comun::access;
use comun::nt::file;
use comun::nt::integrity::{HIGH, MEDIUM};
use ordenes::descriptor::Descriptor;
use ordenes::events::messages::SCHEDULER;
use ordenes::events::query::{Path as ValuePath, Query};
use ordenes::events::{self as log, TASKS, level};
use ordenes::manager::{Answer, Parts, Reader};
use ordenes::registry::{self, Path as Key, READ, WRITE};
use ordenes::sign_in::is_nobody_in;
use ordenes::tasks::definition::{Change, Event, Instances, Trigger};
use ordenes::tasks::{
    ALREADY_RUNNING, CREATE, DISABLE, HAS_NOT_RUN, IGNORE_REGISTRATION, IS_DISABLED, IS_RUNNING,
    NOT_RUNNING, Status, Task, UPDATE, VALIDATE, full_path, now, state,
};
use ordenes::who::sid_text;
use ordenes::who::{Who, is_account, session_user};
use std::collections::BTreeMap;
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{fs, io, thread};

const FOLDER: &str = r"C:\Windows\System32\Tasks";
const KEPT: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Schedule\TaskCache\Tree";

const FILE_NOT_FOUND: u32 = 2;
const PATH_NOT_FOUND: u32 = 3;
const ACCESS_DENIED: u32 = 5;
const INVALID_NAME: u32 = 123;
const NOT_EMPTY: u32 = 145;
const EXISTS: u32 = 183;
const NONE_MAPPED: u32 = 1332;
/// `SCHED_S_TASK_TERMINATED`.
const TERMINATED: u32 = 0x0004_1306;

/// One of its history: `Microsoft-Windows-TaskScheduler/Operational`.
fn note(id: u16, level: u8, data: &[(&str, &str)]) {
    events::log(TASKS, SCHEDULER, id, level, data);
}

/// How the instances are called in it. The number starts again when the machine does.
fn name_of(boot: i64, number: u64) -> String {
    format!("{{{:08x}-0000-0000-0000-{number:012x}}}", boot as u32)
}

/// What makes a task start, by the number that it has in the history.
#[derive(Clone, Default)]
struct Why {
    id: u16,
    /// What goes in the arguments of the actions.
    values: Vec<(String, String)>,
}

impl Why {
    const MISSED: u16 = 0;
    const TIME: u16 = 107;
    const LOG: u16 = 108;
    const REGISTRATION: u16 = 109;
    const USER: u16 = 110;
    const IDLE: u16 = 117;
    const BOOT: u16 = 118;
    const LOGON: u16 = 119;

    fn new(id: u16) -> Self {
        Self {
            id,
            values: Vec::new(),
        }
    }

    fn of(event: &Event) -> Self {
        Self::new(match event {
            Event::Time | Event::Calendar(_) => Self::TIME,
            Event::Log { .. } => Self::LOG,
            Event::Registration => Self::REGISTRATION,
            Event::Idle => Self::IDLE,
            Event::Boot => Self::BOOT,
            Event::Logon => Self::LOGON,
            Event::Session(change) => match change {
                Change::Connect => 120,
                Change::Disconnect => 121,
                Change::RemoteConnect => 122,
                Change::RemoteDisconnect => 123,
                Change::Lock => 124,
                Change::Unlock => 125,
            },
        })
    }
}

/// A start that is already decided.
#[derive(Clone)]
struct Due {
    time: i64,
    /// How long it can last.
    limit: Option<i64>,
    why: Why,
}

/// One that has started.
struct Run {
    number: u64,
    /// The program of the action that it is at.
    process: Option<Arc<Process>>,
    action: String,
    is_stopped: bool,
}

struct Entry {
    path: String,
    task: Task,
    last: Option<i64>,
    result: u32,
    missed: u32,
    /// Up to when the triggers have been looked at.
    checked: i64,
    /// When it was registered, if it was since this program is open.
    registered: Option<i64>,
    /// When the computer was left alone, while it is.
    idle: Option<i64>,
    pending: Vec<Due>,
    /// When something that is not a time last happened, for those of its triggers that repeat.
    fired: BTreeMap<usize, i64>,
    runs: Vec<Run>,
    queued: Vec<Due>,
    restarts: i64,
}

#[derive(Default)]
struct All {
    /// By their paths in lowercase.
    tasks: BTreeMap<String, Entry>,
    next: u64,
    /// When this started, which is when the machine did.
    boot: i64,
    is_closing: bool,
    /// Nobody has signed in yet since then. What a user's tasks had to do waits for it.
    waits: bool,
    /// Those for when someone comes in have started for whoever is in now.
    is_told: bool,
}

static ALL: Mutex<Option<All>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();

type Guard = MutexGuard<'static, Option<All>>;

fn lock() -> Guard {
    let mut guard = ALL.lock().unwrap_or_else(PoisonError::into_inner);
    guard.get_or_insert_with(load);
    guard
}

/// Does something with what there is, and lets the one that watches know.
fn with<T>(act: impl FnOnce(&mut All) -> T) -> T {
    let result = act(lock().as_mut().expect("`lock` fills it"));
    CHANGED.notify_all();
    result
}

fn code(error: &io::Error) -> u32 {
    error
        .raw_os_error()
        .map_or(ACCESS_DENIED, |code| code as u32)
}

// --- What is kept ---

fn file_of(path: &str) -> PathBuf {
    Path::new(FOLDER).join(path.trim_start_matches('\\'))
}

/// With its slash in front, if it is one that can be used.
fn check_path(path: &str) -> Answer<String> {
    const LONGEST: usize = 238;
    let path = full_path(path);
    let is_wrong = |part: &str| {
        part.chars().all(|c| c == '.' || c == ' ')
            || part.ends_with(['.', ' '])
            || part.contains(|c: char| c < ' ' || "<>:\"|?*".contains(c))
    };
    match path.len() > LONGEST || path != "\\" && path[1..].split('\\').any(is_wrong) {
        true => Err(INVALID_NAME),
        false => Ok(path),
    }
}

fn decode(data: &[u8]) -> String {
    match data {
        [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(&registry::units(rest)),
        _ => String::from_utf8_lossy(data).into_owned(),
    }
}

fn key_of(path: &str) -> Option<Key> {
    Key::parse(&format!("{KEPT}{path}"))
}

fn kept(path: &str, name: &str) -> Option<i64> {
    let value = key_of(path)?.open(READ).ok()?.value(name).ok()?;
    registry::number(value.kind, &value.data).map(|number| number as i64)
}

/// Without it, it is only not known afterwards.
fn keep(path: &str, name: &str, number: i64) {
    if let Some(Ok((key, _))) = key_of(path).map(|key| key.create(WRITE)) {
        _ = key.set(name, registry::QWORD, &number.to_le_bytes());
    }
}

fn load() -> All {
    fn walk(folder: &Path, path: &str, all: &mut All) {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let path = format!("{path}\\{name}");
            if entry.path().is_dir() {
                walk(&entry.path(), &path, all);
                continue;
            }
            // Those that are not understood are left alone.
            let task = fs::read(entry.path())
                .ok()
                .map(|data| Task::parse(&decode(&data)));
            if let Some(Ok(task)) = task {
                all.tasks
                    .insert(path.to_lowercase(), Entry::load(path, task, all.boot));
            }
        }
    }
    let mut all = All {
        boot: now(),
        waits: is_nobody_in(),
        ..All::default()
    };
    walk(Path::new(FOLDER), "", &mut all);
    all
}

impl Entry {
    /// It looks at what happens from `now` on, and also at that same second.
    fn new(path: String, task: Task, now: i64) -> Self {
        Self {
            path,
            task,
            last: None,
            result: HAS_NOT_RUN,
            missed: 0,
            checked: now - 1,
            registered: None,
            idle: None,
            pending: Vec::new(),
            fired: BTreeMap::new(),
            runs: Vec::new(),
            queued: Vec::new(),
            restarts: 0,
        }
    }

    fn load(path: String, task: Task, boot: i64) -> Self {
        /// So as not to get in the way of turning on.
        const LATER: i64 = 60;
        let mut new = Self::new(path, task, boot);
        new.last = kept(&new.path, "LastRun");
        new.result = kept(&new.path, "LastResult").map_or(HAS_NOT_RUN, |result| result as u32);
        // While it was off it may have been its time.
        let since = new.last.max(kept(&new.path, "Registered"));
        let is_late = since.is_some_and(|since| {
            let times = new
                .task
                .triggers
                .iter()
                .filter_map(|one| one.next(None, since));
            times.min().is_some_and(|time| time <= new.checked)
        });
        if is_late && new.task.settings.start_when_available {
            new.pending.push(Due {
                time: new.checked + LATER,
                limit: None,
                why: Why::new(Why::MISSED),
            });
        } else {
            new.missed = is_late as u32;
        }
        new
    }

    /// When what a trigger waits for happened, if it is not a time.
    fn event_of(&self, trigger: &Trigger, boot: i64) -> Option<i64> {
        match trigger.event {
            Event::Boot => Some(boot),
            Event::Registration => self.registered,
            Event::Idle => self.idle,
            _ => None,
        }
    }

    /// When one of its triggers fires next.
    fn next_of(&self, at: usize, trigger: &Trigger, boot: i64) -> Option<i64> {
        if let Event::Log { .. } | Event::Session(_) | Event::Logon = trigger.event {
            // The first time was when it happened.
            let first = *self.fired.get(&at)?;
            let after = self.checked.max(first + trigger.delay);
            return trigger.next(Some(first), after);
        }
        trigger.next(self.event_of(trigger, boot), self.checked)
    }

    /// Something has happened that one of its triggers waited for.
    fn fire(&mut self, at: usize, now: i64, values: Vec<(String, String)>) {
        let trigger = &self.task.triggers[at];
        if trigger.repetition.interval > 0 {
            self.fired.insert(at, now);
        }
        let mut why = Why::of(&trigger.event);
        why.values = values;
        self.pending.push(Due {
            time: now + trigger.delay,
            limit: limit_of(trigger),
            why,
        });
    }

    /// Who it runs as, as the history has it.
    fn user(&self) -> String {
        user_of(&self.task)
    }

    fn next(&self, boot: i64) -> Option<i64> {
        if !self.task.settings.is_enabled {
            return None;
        }
        let triggers = self.task.triggers.iter().enumerate();
        let times = triggers.filter_map(|(at, one)| self.next_of(at, one, boot));
        times.chain(self.pending.iter().map(|one| one.time)).min()
    }

    fn status(&self, boot: i64) -> Status {
        let is_enabled = self.task.settings.is_enabled;
        let is_running = !self.runs.is_empty();
        Status {
            path: self.path.clone(),
            is_enabled,
            state: match () {
                _ if is_running => state::RUNNING,
                _ if !is_enabled => state::DISABLED,
                _ if !self.queued.is_empty() => state::QUEUED,
                _ => state::READY,
            },
            last: self.last,
            result: if is_running { IS_RUNNING } else { self.result },
            next: self.next(boot),
            missed: self.missed,
        }
    }

    /// Nothing else will start it, and the time that it is kept for has gone by.
    fn has_expired(&self, now: i64) -> bool {
        let Some(after) = self.task.settings.delete_after else {
            return false;
        };
        let ends = self.task.triggers.iter().map(|one| one.end);
        let last = ends
            .collect::<Option<Vec<i64>>>()
            .and_then(|ends| ends.into_iter().max());
        self.runs.is_empty() && last.is_some_and(|last| last + after < now)
    }
}

/// How long what a trigger starts can last.
fn limit_of(trigger: &Trigger) -> Option<i64> {
    let repeats = Some(&trigger.repetition).filter(|one| one.stops_at_end && one.interval > 0);
    let limit = [trigger.limit, repeats.and_then(|one| one.duration)];
    limit.into_iter().flatten().min().filter(|limit| *limit > 0)
}

// --- Who it runs as ---

fn user_of(task: &Task) -> String {
    let who = match task.user.is_empty() {
        true => &task.group,
        false => &task.user,
    };
    match who.as_str() {
        "" => registry::account(&sid_text(access::USER)),
        who if who.starts_with("S-1-") => registry::account(who),
        who => who.to_owned(),
    }
}

/// What the programs of a task can do, and the user that they are of and that sees them, if it is not
/// the system.
fn rights_of(task: &Task) -> Answer<(u32, Option<Vec<u8>>)> {
    // That of a user may be written by any program, without anyone having allowed it to do more.
    let owner = task_rights::user_of(&task.security);
    let level = match task.is_highest && owner.is_none() {
        true => HIGH,
        false => MEDIUM,
    };
    let who = if task.user.is_empty() {
        &task.group
    } else {
        &task.user
    };
    let who = who.to_lowercase();
    let is_system = |name: &str| {
        let known = ["nt authority", "autoridad nt"];
        let (domain, own) = who.split_once('\\').unwrap_or(("nt authority", &who));
        known.contains(&domain) && own == name
    };
    if who == "s-1-5-18" || who == "localsystem" || is_system("system") {
        return Ok((HIGH, None));
    }
    let services = [
        "localservice",
        "local service",
        "networkservice",
        "network service",
    ];
    if ["s-1-5-19", "s-1-5-20"].contains(&who.as_str()) || services.iter().any(|one| is_system(one))
    {
        return Ok((MEDIUM, None));
    }
    let own = who
        .strip_prefix(r"windrost\")
        // What the system was called before.
        .or(who.strip_prefix(r"mi-os\"))
        .or(who.strip_prefix(r".\"))
        .unwrap_or(&who);
    let groups = [
        "s-1-5-32-544",
        "s-1-5-32-545",
        "s-1-5-4",
        "s-1-1-0",
        "s-1-5-11",
        "administrators",
        r"builtin\administrators",
        "users",
        r"builtin\users",
        "interactive",
        "everyone",
    ];
    if own.is_empty() {
        return Ok((level, Some(owner.unwrap_or_else(|| access::USER.to_vec()))));
    }
    if groups.contains(&own) {
        // Whoever is there, but a user only decides what it does itself.
        let usual = || match task.security.is_empty() {
            true => access::USER.to_vec(),
            false => session_user(),
        };
        return Ok((level, Some(owner.unwrap_or_else(usual))));
    }
    // An identifier as text is written with an asterisk there.
    let name = match own.starts_with("s-1-") {
        true => format!("*{}", own.to_uppercase()),
        false => own.to_owned(),
    };
    let sid = ordenes::accounts::account(&name).filter(|sid| is_account(sid));
    Ok((level, Some(sid.ok_or(NONE_MAPPED)?)))
}

/// The same account by its identifier, if it is one of this computer: its name may be another tomorrow,
/// or that of another one.
fn fixed(name: &str) -> String {
    if name.is_empty() || name.to_uppercase().starts_with("S-1-") {
        return name.to_owned();
    }
    let sid = ordenes::accounts::account(name).filter(|sid| is_account(sid));
    sid.map_or_else(|| name.to_owned(), |sid| sid_text(&sid))
}

/// Whoever writes down what one does needs at least the rights that it runs with, and to be the one
/// that it runs as.
fn need(client: &Who, task: &Task) -> Answer {
    if client.level >= HIGH {
        return Ok(());
    }
    match rights_of(task) {
        Ok((level, Some(user))) if client.level >= level && client.user == user => Ok(()),
        _ => Err(ACCESS_DENIED),
    }
}

/// Who can use a task.
fn security_of(task: &Task) -> Descriptor {
    let (level, user) = rights_of(task).unwrap_or((HIGH, None));
    let creator = match &user {
        _ if level >= HIGH => access::ADMINISTRATORS,
        Some(user) => user,
        None => access::USER,
    };
    task_rights::of_task(&task.security, creator, user.as_deref())
}

fn may(client: &Who, task: &Task, rights: u32) -> Answer {
    // As in Windows, whoever it runs as only needs to see it to run it.
    let is_own = matches!(rights_of(task), Ok((_, Some(user))) if user == client.user);
    let rights = match rights {
        task_rights::RUN if is_own => task_rights::READ,
        rights => rights,
    };
    task_rights::need(&security_of(task), client, rights)
}

/// The user has not signed in.
const NO_SUCH_LOGON_SESSION: u32 = 1312;

/// The value of the registry with who can use a folder.
const FOLDER_SECURITY: &str = "Security";

fn security_of_folder(path: &str) -> Descriptor {
    let key = key_of(path).and_then(|key| key.open(READ).ok());
    let value = key.and_then(|key| key.value(FOLDER_SECURITY).ok());
    let text = value.map(|value| {
        let units = registry::units(&value.data);
        String::from_utf16_lossy(units.split(|&c| c == 0).next().unwrap_or_default())
    });
    task_rights::of_folder(&text.unwrap_or_default(), path)
}

fn keep_security(path: &str, own: &Descriptor) -> Answer {
    let key = key_of(path).ok_or(INVALID_NAME)?.create(WRITE)?.0;
    let data = registry::text_data(&task_rights::text_of(own));
    key.set(FOLDER_SECURITY, registry::SZ, &data)
}

fn folder_of(path: &str) -> &str {
    match path.rsplit_once('\\') {
        None | Some(("", _)) => "\\",
        Some((folder, _)) => folder,
    }
}

/// The closest folder that exists, and who can use it.
fn closest(path: &str) -> Descriptor {
    let mut folder = folder_of(path);
    while folder != "\\" && !file_of(folder).is_dir() {
        folder = folder_of(folder);
    }
    security_of_folder(folder)
}

// --- What is asked for ---

pub fn list(client: &Who, folder: &str, with_inside: bool) -> Answer<Parts> {
    let folder = check_path(folder)?.to_lowercase();
    if !file_of(&folder).is_dir() && folder != "\\" {
        return Err(PATH_NOT_FOUND);
    }
    let start = format!("{}\\", folder.trim_end_matches('\\'));
    Ok(with(|all| {
        let is_in = |path: &str| {
            let rest = path.strip_prefix(&start);
            rest.is_some_and(|rest| with_inside || !rest.contains('\\'))
        };
        let found: Vec<&Entry> = all
            .tasks
            .iter()
            .filter(|(path, one)| is_in(path) && may(client, &one.task, task_rights::READ).is_ok())
            .map(|one| one.1)
            .collect();
        let parts = Parts::default().number(found.len() as u64);
        found
            .iter()
            .fold(parts, |parts, one| one.status(all.boot).write(parts))
    }))
}

fn find<'a>(all: &'a mut All, path: &str) -> Answer<&'a mut Entry> {
    let path = check_path(path)?.to_lowercase();
    all.tasks.get_mut(&path).ok_or(FILE_NOT_FOUND)
}

pub fn get(client: &Who, path: &str) -> Answer<Parts> {
    with(|all| {
        let boot = all.boot;
        let entry = find(all, path)?;
        may(client, &entry.task, task_rights::READ)?;
        Ok(entry
            .status(boot)
            .write(Parts::default())
            .text(&entry.task.write()))
    })
}

fn save(path: &str, task: &Task) -> Answer {
    let file = file_of(path);
    let units = task.write();
    let units = [0xFEFF].into_iter().chain(units.encode_utf16());
    let data: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
    let folder = file.parent().unwrap_or(Path::new(FOLDER));
    let saved = fs::create_dir_all(folder).and_then(|()| {
        if !file.exists() {
            fs::write(&file, [])?;
        }
        // Whoever cannot see the task cannot read its file either.
        let is_seen = |by: &Who| may(by, task, task_rights::READ).is_ok();
        let user = rights_of(task).ok().and_then(|rights| rights.1);
        let user = user.unwrap_or_else(|| access::USER.to_vec());
        let owner = Who {
            level: MEDIUM,
            groups: access::USERS.to_vec(),
            user,
        };
        let who = match () {
            () if is_seen(&Who::anyone()) => Readers::All,
            () if is_seen(&owner) => Readers::Only(&owner.user),
            () => Readers::Nobody,
        };
        native::protect_file(&file, who)?;
        fs::write(&file, data)
    });
    saved.map_err(|error| code(&error))
}

pub fn register(client: &Who, path: &str, xml: &str, flags: u32) -> Answer {
    let path = check_path(path)?;
    let mut task = Task::parse(xml)?;
    task.check()?;
    // Those of the user are looked at later, once it is known whose the task is.
    if rights_of(&task)?.1.is_none() {
        need(client, &task)?;
    }
    // As in Windows: those for turning on are not for a normal user, nor are those for when any user
    // comes in.
    let is_for_all = |one: &Trigger| {
        let is_for_anyone = matches!(one.event, Event::Logon | Event::Session(_));
        let is_secret = match &one.event {
            Event::Log { query, .. } => Query::parse("", query).is_none_or(|query| {
                let channels = query.channels();
                channels
                    .iter()
                    .any(|one| one.eq_ignore_ascii_case(log::SECURITY))
            }),
            _ => false,
        };
        one.event == Event::Boot || is_for_anyone && one.user.is_empty() || is_secret
    };
    if client.level < HIGH && task.triggers.iter().any(is_for_all) {
        return Err(ACCESS_DENIED);
    }
    if flags & VALIDATE != 0 {
        return Ok(());
    }
    if path == "\\" {
        return Err(INVALID_NAME);
    }
    if flags & DISABLE != 0 {
        task.settings.is_enabled = false;
    }
    task.uri = path.clone();
    task.user = fixed(&task.user);
    for trigger in &mut task.triggers {
        trigger.user = fixed(&trigger.user);
    }
    if client.level < HIGH && !client.is_usual() && task.user.is_empty() && task.group.is_empty() {
        // Without saying it, it is of the one that windrost comes with.
        task.user = sid_text(&client.user);
    }
    with(|all| {
        let old = all.tasks.get(&path.to_lowercase());
        match old {
            Some(old) => {
                may(client, &old.task, task_rights::WRITE)?;
                if flags & UPDATE == 0 {
                    return Err(EXISTS);
                }
            }
            None if flags & CREATE == 0 => return Err(FILE_NOT_FOUND),
            // There may be one that is not understood, or a folder.
            None if client.level < HIGH && file_of(&path).exists() => return Err(ACCESS_DENIED),
            None => task_rights::need(&closest(&path), client, task_rights::ADD)?,
        }
        let old_security = old.map(|old| old.task.security.clone());
        let says_owner = task.security.contains("O:");
        // It has to be written down whose it is.
        let is_risky = client.level < HIGH && (task.is_highest || !client.is_usual());
        let principal = principal_of(&task, flags);
        if task.security.is_empty() {
            let folder = closest(&path);
            let usual_of = |client: &Who| {
                let own = task_rights::of_task("", client.creator(), principal.as_deref());
                task_rights::text_of(&own)
            };
            task.security = match (old_security, old) {
                (Some(text), Some(old)) if text.is_empty() && is_risky => {
                    task_rights::text_of(&security_of(&old.task))
                }
                (Some(text), _) => text,
                (None, _) => {
                    let given = task_rights::inherited(&folder, false, client);
                    let text = given.map(|mut given| {
                        if let (Some(rules), Some(who)) = (&mut given.list, principal.as_deref()) {
                            rules.push(task_rights::rule(0, task_rights::READ, who));
                        }
                        task_rights::text_of(&given)
                    });
                    let usual = || match is_risky {
                        true => usual_of(client),
                        false => String::new(),
                    };
                    text.unwrap_or_else(usual)
                }
            };
        } else if old_security.as_ref() != Some(&task.security) {
            let old = old.map(|old| security_of(&old.task));
            let above = task_rights::given_by(&closest(&path), client);
            let given = &task.security;
            let new =
                task_rights::change(old.as_ref(), given, client, principal.as_deref(), &above)?;
            task.security = task_rights::text_of(&new);
        }
        if client.level >= HIGH && task.is_highest && !says_owner {
            // It is now what an administrator has written.
            if task_rights::user_of(&task.security).is_some() {
                task.security = task_rights::taken(&task.security);
            }
        }
        need(client, &task)?;
        save(&path, &task)?;
        let now = now();
        keep(&path, "Registered", now);
        let mut is_new = true;
        let mut entry = Entry::new(path.clone(), task, now);
        entry.registered = (flags & IGNORE_REGISTRATION == 0).then_some(now);
        if let Some(old) = all.tasks.remove(&path.to_lowercase()) {
            // Those that are running go on.
            (entry.last, entry.result, entry.runs) = (old.last, old.result, old.runs);
            is_new = false;
        }
        let id = if is_new { 106 } else { 140 };
        let user = registry::account(&sid_text(&client.user));
        let name = if is_new { "UserContext" } else { "UserName" };
        note(
            id,
            level::INFORMATION,
            &[("TaskName", &path), (name, &user)],
        );
        all.tasks.insert(path.to_lowercase(), entry);
        Ok(())
    })
}

/// Who a task runs as, if whoever gives its permissions has not said that it is not to be added.
fn principal_of(task: &Task, flags: u32) -> Option<Vec<u8>> {
    const DO_NOT_ADD: u32 = 0x10;
    if flags & DO_NOT_ADD != 0 {
        return None;
    }
    match rights_of(task) {
        Ok((_, Some(user))) => Some(user),
        Ok((HIGH, None)) => Some(access::SYSTEM.to_vec()),
        _ => None,
    }
}

/// The permissions of a task or of a folder, as text.
pub fn security(client: &Who, path: &str, is_folder: bool) -> Answer<Parts> {
    let own = match is_folder {
        true => {
            let path = check_path(path)?;
            if path != "\\" && !file_of(&path).is_dir() {
                return Err(PATH_NOT_FOUND);
            }
            security_of_folder(&path)
        }
        false => with(|all| find(all, path).map(|one| security_of(&one.task)))?,
    };
    task_rights::need(&own, client, file::READ_CONTROL)?;
    Ok(Parts::default().text(&task_rights::text_of(&own)))
}

pub fn set_security(client: &Who, path: &str, is_folder: bool, given: &str, flags: u32) -> Answer {
    if is_folder {
        let path = check_path(path)?;
        if path != "\\" && !file_of(&path).is_dir() {
            return Err(PATH_NOT_FOUND);
        }
        let old = security_of_folder(&path);
        let new = task_rights::change(Some(&old), given, client, None, &[])?;
        return keep_security(&path, &new);
    }
    with(|all| {
        let entry = find(all, path)?;
        let old = security_of(&entry.task);
        let mut task = entry.task.clone();
        let principal = principal_of(&task, flags);
        let new = task_rights::change(Some(&old), given, client, principal.as_deref(), &[])?;
        task.security = task_rights::text_of(&new);
        save(&entry.path, &task)?;
        entry.task = task;
        Ok(())
    })
}

fn remove(all: &mut All, path: &str) -> Answer {
    match fs::remove_file(file_of(path)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(code(&error)),
        _ => {}
    }
    if let Some(key) = key_of(path) {
        _ = registry::delete(&key, 0);
    }
    all.tasks.remove(&path.to_lowercase());
    Ok(())
}

pub fn delete(client: &Who, path: &str) -> Answer {
    with(|all| {
        let entry = find(all, path)?;
        may(client, &entry.task, task_rights::DELETE)?;
        let path = entry.path.clone();
        remove(all, &path)?;
        let user = registry::account(&sid_text(&client.user));
        note(
            141,
            level::INFORMATION,
            &[("TaskName", &path), ("UserName", &user)],
        );
        Ok(())
    })
}

pub fn enable(client: &Who, path: &str, is_enabled: bool) -> Answer {
    with(|all| {
        let entry = find(all, path)?;
        may(client, &entry.task, task_rights::WRITE)?;
        let mut task = entry.task.clone();
        task.settings.is_enabled = is_enabled;
        save(&entry.path, &task)?;
        entry.task = task;
        // What happened while it was disabled does not count.
        entry.checked = now();
        entry.pending.clear();
        entry.fired.clear();
        if !is_enabled {
            let user = registry::account(&sid_text(&client.user));
            let data = [("TaskName", entry.path.as_str()), ("UserName", &user)];
            note(142, level::INFORMATION, &data);
        }
        Ok(())
    })
}

pub fn run(client: &Who, path: &str, arguments: Vec<String>) -> Answer<Parts> {
    with(|all| {
        let entry = find(all, path)?;
        may(client, &entry.task, task_rights::RUN)?;
        if !entry.task.settings.is_enabled {
            return Err(IS_DISABLED);
        }
        if !entry.task.settings.on_demand {
            return Err(ACCESS_DENIED);
        }
        let path = entry.path.clone();
        start(all, &path, arguments, None, Why::new(Why::USER))
            .map(|number| Parts::default().number(number))
    })
}

pub fn end(client: &Who, path: &str, number: u64) -> Answer {
    with(|all| {
        let boot = all.boot;
        let entry = find(all, path)?;
        may(client, &entry.task, task_rights::RUN)?;
        entry.queued.clear();
        stop(entry, number, 111, boot)
    })
}

/// One of its instances, or all of them if it is zero. `id` is why, in the history.
fn stop(entry: &mut Entry, number: u64, id: u16, boot: i64) -> Answer {
    let mut is_one = false;
    for run in &mut entry.runs {
        if number == 0 || run.number == number {
            if !run.is_stopped {
                let name = name_of(boot, run.number);
                let data = [("TaskName", entry.path.as_str()), ("TaskInstanceId", &name)];
                note(id, level::INFORMATION, &data);
            }
            run.is_stopped = true;
            is_one = true;
            if let Some(process) = &run.process {
                process.kill(TERMINATED);
            }
        }
    }
    is_one.then_some(()).ok_or(NOT_RUNNING)
}

pub fn running(client: &Who, path: &str) -> Answer<Parts> {
    let path = if path.is_empty() {
        None
    } else {
        Some(check_path(path)?.to_lowercase())
    };
    Ok(with(|all| {
        let all = all.tasks.iter();
        let found = all.filter(|(own, one)| {
            path.as_ref().is_none_or(|path| path == *own)
                && may(client, &one.task, task_rights::READ).is_ok()
        });
        let found = found.flat_map(|(_, one)| one.runs.iter().map(move |run| (&one.path, run)));
        let found: Vec<_> = found.collect();
        let parts = Parts::default().number(found.len() as u64);
        found.iter().fold(parts, |parts, (path, run)| {
            let program = run.process.as_ref().map_or(0, |process| process.id);
            let parts = parts.number(run.number).text(path);
            parts.number(program).text(&run.action)
        })
    }))
}

pub fn folders(client: &Who, path: &str) -> Answer<Parts> {
    let path = check_path(path)?;
    let entries = match fs::read_dir(file_of(&path)) {
        Ok(entries) => entries,
        // The first one that is created makes it.
        Err(_) if path == "\\" => return Ok(Parts::default().list(&[])),
        Err(_) => return Err(PATH_NOT_FOUND),
    };
    task_rights::need(&security_of_folder(&path), client, file::READ_DATA)?;
    let folders = entries.flatten().filter(|entry| entry.path().is_dir());
    let mut names: Vec<String> = folders
        .filter_map(|one| one.file_name().into_string().ok())
        .collect();
    names.sort();
    Ok(Parts::default().list(&names))
}

pub fn create_folder(client: &Who, path: &str, given: &str) -> Answer {
    let path = check_path(path)?;
    let folder = file_of(&path);
    if folder.exists() {
        return Err(EXISTS);
    }
    let above = closest(&path);
    task_rights::need(&above, client, task_rights::ADD)?;
    let from_above = task_rights::inherited(&above, true, client);
    let own = match given {
        "" => from_above,
        given => Some(task_rights::change(None, given, client, None, &[])?),
    };
    fs::create_dir_all(folder).map_err(|error| code(&error))?;
    own.map_or(Ok(()), |own| keep_security(&path, &own))
}

pub fn delete_folder(client: &Who, path: &str) -> Answer {
    let path = check_path(path)?;
    if path == "\\" {
        return Err(ACCESS_DENIED);
    }
    let folder = file_of(&path);
    let count = fs::read_dir(&folder).map(Iterator::count);
    let count = count.map_err(|_| PATH_NOT_FOUND)?;
    task_rights::need(&security_of_folder(&path), client, task_rights::DELETE)?;
    if count != 0 {
        return Err(NOT_EMPTY);
    }
    fs::remove_dir(folder).map_err(|error| code(&error))?;
    if let Some(key) = key_of(&path) {
        _ = registry::delete(&key, 0);
    }
    Ok(())
}

// --- Running them ---

/// Starts one, or does what it says for when it is already running. Returns the number of the
/// instance, or zero.
fn start(
    all: &mut All,
    path: &str,
    arguments: Vec<String>,
    limit: Option<i64>,
    why: Why,
) -> Answer<u64> {
    if all.is_closing {
        return Ok(0);
    }
    all.next += 1;
    let (number, boot) = (all.next, all.boot);
    let instance = name_of(boot, number);
    let entry = find(all, path)?;
    let settings = entry.task.settings.clone();
    let user = entry.user();
    if why.id != Why::MISSED {
        let own = ("TaskName", entry.path.as_str());
        let id = ("InstanceId", instance.as_str());
        // Those that say of whom have it in the middle.
        match why.id {
            Why::LOGON | 120..=125 => {
                note(why.id, level::INFORMATION, &[own, ("UserName", &user), id]);
            }
            Why::USER => note(
                why.id,
                level::INFORMATION,
                &[own, id, ("UserContext", &user)],
            ),
            _ => note(why.id, level::INFORMATION, &[own, id]),
        }
    }
    if !entry.runs.is_empty() {
        let running = name_of(boot, entry.runs[0].number);
        let own = ("TaskName", entry.path.as_str());
        let (one, new) = (
            ("TaskInstanceId", running.as_str()),
            ("NewInstanceId", instance.as_str()),
        );
        match settings.instances {
            Instances::Parallel => {}
            Instances::IgnoreNew => note(322, level::WARNING, &[own, one]),
            Instances::Queue => {
                let one = ("RunningTaskInstanceId", running.as_str());
                note(
                    324,
                    level::WARNING,
                    &[own, ("QueuedTaskInstanceId", &instance), one],
                );
            }
            Instances::StopExisting => note(323, level::INFORMATION, &[own, one, new]),
        }
        match settings.instances {
            Instances::Parallel => {}
            Instances::IgnoreNew => {
                entry.result = ALREADY_RUNNING;
                return Ok(0);
            }
            Instances::Queue => {
                let time = now();
                entry.queued.push(Due { time, limit, why });
                return Ok(0);
            }
            Instances::StopExisting => _ = stop(entry, 0, 111, boot),
        }
    }
    let own = Some(settings.limit).filter(|limit| *limit > 0);
    let limit = match (own, limit) {
        (Some(own), Some(limit)) => Some(own.min(limit)),
        (own, limit) => own.or(limit),
    };
    // Those of a user only run while it is the one that has signed in.
    let is_there = |user: &Vec<u8>| !is_nobody_in() && *user == session_user();
    let rights = rights_of(&entry.task).and_then(|rights| match &rights.1 {
        Some(user) if !is_there(user) => Err(NO_SUCH_LOGON_SESSION),
        _ => Ok(rights),
    });
    let rights = match rights {
        Ok(rights) => rights,
        Err(error) => {
            let data = [("TaskName", entry.path.as_str()), ("UserContext", &user)];
            let code = (0x8007_0000 | error).to_string();
            note(
                101,
                level::ERROR,
                &[&data[..], &[("ResultCode", &code)]].concat(),
            );
            return Err(error);
        }
    };
    let data = [
        ("TaskName", entry.path.as_str()),
        ("UserContext", &user),
        ("InstanceId", &instance),
    ];
    note(100, level::INFORMATION, &data);
    entry.runs.push(Run {
        number,
        process: None,
        action: String::new(),
        is_stopped: false,
    });
    let now = now();
    entry.last = Some(now);
    keep(&entry.path, "LastRun", now);
    let (path, task) = (entry.path.clone(), entry.task.clone());
    let limit = limit.map(|limit| Instant::now() + Duration::from_secs(limit as u64));
    thread::spawn(move || {
        let run = Started {
            path: &path,
            task: &task,
            number,
            instance,
            arguments: &arguments,
            values: &why.values,
        };
        let result = run.carry_out(&rights, limit);
        if !matches!(result, Err(_) | Ok(TERMINATED)) {
            let user = user_of(&task);
            let data = [("TaskName", path.as_str()), ("UserContext", &user)];
            note(
                102,
                level::INFORMATION,
                &[&data[..], &[("InstanceId", &run.instance)]].concat(),
            );
        }
        with(|all| finish(all, &path, number, result));
    });
    Ok(number)
}

/// An instance, while it does what it has to.
struct Started<'a> {
    path: &'a str,
    task: &'a Task,
    number: u64,
    instance: String,
    arguments: &'a [String],
    values: &'a [(String, String)],
}

impl Started<'_> {
    /// One about its action.
    fn note(&self, id: u16, level: u8, program: &str, code: Option<u32>) {
        let own = ("TaskName", self.path);
        let instance = ("TaskInstanceId", self.instance.as_str());
        let action = ("ActionName", program);
        let code = code.map(|code| code.to_string());
        let mut data = match id {
            // It says it in another order.
            203 => vec![own, instance, action],
            _ => vec![own, action, instance],
        };
        if let Some(code) = &code {
            data.push(("ResultCode", code));
        }
        note(id, level, &data);
    }

    /// Its actions, one after another. An error is one that could not even start.
    fn carry_out(
        &self,
        (level, user): &(u32, Option<Vec<u8>>),
        limit: Option<Instant>,
    ) -> Result<u32, u32> {
        let mut last = 0;
        for action in &self.task.actions {
            let mut own = action.arguments.clone();
            for at in 0..32 {
                let value = self.arguments.get(at).map_or("", String::as_str);
                own = own.replace(&format!("$(Arg{at})"), value);
            }
            for (name, value) in self.values {
                // A quote would end the argument that it is in.
                own = own.replace(&format!("$({name})"), &value.replace('"', "'"));
            }
            let program = expand(action.program.trim_matches('"'));
            let line = format!("\"{program}\" {}", expand(&own));
            let folder = Some(expand(action.folder.trim_matches('"')));
            let folder = folder.filter(|folder| !folder.is_empty());
            let folder = folder.unwrap_or_else(|| expand(r"%SystemRoot%\System32"));
            let console = match user {
                Some(_) => Console::New,
                None => Console::None,
            };
            let user = user.as_deref();
            let process = Process::open_as(user, line.trim_end(), Some(&folder), *level, console);
            let process = process.map_err(|error| {
                let error = 0x8007_0000 | error;
                self.note(203, level::ERROR, &program, Some(error));
                error
            })?;
            let process = Arc::new(process);
            let goes_on = with(|all| {
                let run = find(all, self.path).ok().and_then(|entry| {
                    let mut runs = entry.runs.iter_mut();
                    runs.find(|run| run.number == self.number)
                });
                // If the task has been deleted in between, it goes on.
                let Some(run) = run else { return true };
                run.process = Some(process.clone());
                run.action = program.clone();
                !run.is_stopped
            });
            if !goes_on {
                process.kill(TERMINATED);
                return Ok(TERMINATED);
            }
            process.go();
            let id = process.id.to_string();
            let data = [
                ("TaskName", self.path),
                ("Path", &program),
                ("ProcessID", &id),
            ];
            note(129, level::INFORMATION, &data);
            self.note(200, level::INFORMATION, &program, None);
            let left = limit.map(|limit| limit.saturating_duration_since(Instant::now()));
            if !process.wait(left) {
                process.kill(TERMINATED);
                let data = [("TaskName", self.path), ("TaskInstanceId", &self.instance)];
                note(329, level::WARNING, &data);
                return Ok(TERMINATED);
            }
            last = process.code();
            if last == TERMINATED {
                break;
            }
            self.note(201, level::INFORMATION, &program, Some(last));
        }
        Ok(last)
    }
}

fn finish(all: &mut All, path: &str, number: u64, result: Result<u32, u32>) {
    let Ok(entry) = find(all, path) else { return };
    entry.runs.retain(|run| run.number != number);
    entry.result = result.unwrap_or_else(|error| error);
    keep(&entry.path, "LastResult", entry.result as i64);
    let settings = &entry.task.settings;
    match result {
        Err(_) if settings.restart_interval > 0 && entry.restarts < settings.restart_count => {
            entry.restarts += 1;
            entry.pending.push(Due {
                time: now() + settings.restart_interval,
                limit: None,
                why: Why::default(),
            });
        }
        _ => entry.restarts = 0,
    }
    if entry.runs.is_empty() && !entry.queued.is_empty() {
        let one = entry.queued.remove(0);
        // Why it is there has already been written.
        let why = Why {
            id: Why::MISSED,
            ..one.why
        };
        _ = start(all, path, Vec::new(), one.limit, why);
    }
}

/// Whether there is a way out. Nothing is sent.
fn has_network() -> bool {
    let socket = UdpSocket::bind("0.0.0.0:0");
    socket.is_ok_and(|socket| socket.connect("192.0.2.1:9").is_ok())
}

/// Starts those whose time it is.
fn look(all: &mut All, idle: i64) {
    /// Later than this, it has been missed: the clock has been changed, or the machine was asleep.
    const LATE: i64 = 120;
    let (now, boot) = (now(), all.boot);
    let mut ready = Vec::new();
    let mut expired = Vec::new();
    for entry in all.tasks.values_mut() {
        let settings = entry.task.settings.clone();
        let was_idle = entry.idle.is_some();
        match idle >= settings.idle_duration.max(60) {
            true if !was_idle => entry.idle = Some(now),
            true => {}
            false => {
                entry.idle = None;
                if was_idle && settings.only_if_idle && settings.stop_on_idle_end {
                    _ = stop(entry, 0, 328, boot);
                }
            }
        }
        if settings.stop_on_batteries && !entry.runs.is_empty() && is_on_battery() {
            _ = stop(entry, 0, 327, boot);
        }
        if entry.has_expired(now) {
            expired.push(entry.path.clone());
            continue;
        }
        if settings.is_enabled {
            for (at, trigger) in entry.task.triggers.clone().iter().enumerate() {
                let time = entry.next_of(at, trigger, boot);
                let Some(time) = time.filter(|time| *time <= now) else {
                    continue;
                };
                if now - time > LATE && !settings.start_when_available {
                    entry.missed += 1;
                    note(153, level::WARNING, &[("TaskName", &entry.path)]);
                    continue;
                }
                let delay = match trigger.event {
                    Event::Time | Event::Calendar(_) if trigger.delay > 0 => now
                        .wrapping_mul(2_654_435_761)
                        .rem_euclid(trigger.delay + 1),
                    _ => 0,
                };
                entry.pending.push(Due {
                    time: now + delay,
                    limit: limit_of(trigger),
                    why: Why::of(&trigger.event),
                });
            }
        }
        entry.checked = now;
        let is_due = entry.pending.iter().any(|one| one.time <= now);
        if all.waits && is_due && matches!(rights_of(&entry.task), Ok((_, Some(_)))) {
            continue;
        }
        let due = entry
            .pending
            .extract_if(.., |one| one.time <= now)
            .collect::<Vec<_>>();
        for one in due {
            let is_powered = !(settings.not_on_batteries && is_on_battery());
            let can = is_powered
                && (!settings.only_if_idle || entry.idle.is_some())
                && (!settings.needs_network || has_network());
            match can {
                true => ready.push((entry.path.clone(), one)),
                false => {
                    entry.missed += 1;
                    let id = if is_powered { 332 } else { 326 };
                    note(id, level::WARNING, &[("TaskName", &entry.path)]);
                }
            }
        }
    }
    for path in expired {
        _ = remove(all, &path);
    }
    for (path, one) in ready {
        _ = start(all, &path, Vec::new(), one.limit, one.why);
    }
}

/// Those that wait for an event of the log. It does not end.
pub fn listen() {
    const PATIENCE: Duration = Duration::from_secs(60);
    let mut known = 0;
    loop {
        known = events::wait("", known, PATIENCE);
        let recent = events::take_recent();
        if recent.is_empty() {
            continue;
        }
        with(|all| {
            let now = now();
            for entry in all.tasks.values_mut() {
                if !entry.task.settings.is_enabled {
                    continue;
                }
                for (at, trigger) in entry.task.triggers.clone().iter().enumerate() {
                    let Event::Log { query, values } = &trigger.event else {
                        continue;
                    };
                    let Some(query) = Query::parse("", query) else {
                        continue;
                    };
                    if !trigger.is_active(now) {
                        continue;
                    }
                    for event in recent.iter().filter(|event| query.wants(event)) {
                        let value = |path: &String| ValuePath::parse(path)?.value(event);
                        let values = values
                            .iter()
                            .map(|(name, path)| (name.clone(), value(path).unwrap_or_default()));
                        entry.fire(at, now, values.collect());
                    }
                }
            }
        });
    }
}

/// Those that wait for something of the session.
pub fn session_changed(change: Change) {
    with(|all| fire_all(all, &Event::Session(change)));
}

/// Those that wait for that, of whoever has signed in or of anyone.
fn fire_all(all: &mut All, event: &Event) {
    let (now, user) = (now(), sid_text(&session_user()));
    for entry in all.tasks.values_mut() {
        if !entry.task.settings.is_enabled {
            continue;
        }
        for (at, trigger) in entry.task.triggers.clone().iter().enumerate() {
            let is_for = trigger.user.is_empty() || fixed(&trigger.user) == user;
            if trigger.event == *event && is_for && trigger.is_active(now) {
                entry.fire(at, now, Vec::new());
            }
        }
    }
}

/// Someone has signed in, or whoever had has left.
pub fn owner_changed(is_in: bool) {
    with(|all| match is_in {
        true => welcome(all),
        false => {
            all.is_told = false;
            // Those that repeat since then do not go on with the next one.
            for entry in all.tasks.values_mut() {
                let triggers: &[Trigger] = &entry.task.triggers;
                let is_logon = |at: usize| {
                    triggers
                        .get(at)
                        .is_some_and(|one| one.event == Event::Logon)
                };
                entry.fired.retain(|at, _| !is_logon(*at));
            }
        }
    });
}

fn welcome(all: &mut All) {
    all.waits = false;
    if !std::mem::replace(&mut all.is_told, true) {
        fire_all(all, &Event::Logon);
    }
}

/// Does not end.
pub fn watch() {
    /// How often it looks whether the computer is idle, and whether the clock has been changed.
    const EVERY: Duration = Duration::from_secs(20);
    const JUMP: i64 = 5;
    /// What waits for someone to sign in is not looked at all the time.
    const SEEN: Duration = Duration::from_secs(1);
    let mut guard = lock();
    if let Some(all) = guard.as_mut()
        && !all.waits
        && ordenes::sign_in::session_sid().is_empty()
    {
        // Without a desktop nobody signs in: it is as if the user had when turning on.
        welcome(all);
    }
    let mut before = (Instant::now(), now());
    loop {
        let Some(all) = guard.as_mut() else { return };
        let time = now();
        let jump = time - before.1 - before.0.elapsed().as_secs() as i64;
        before = (Instant::now(), time);
        if jump.abs() > JUMP {
            // What has happened since a while ago still has.
            all.boot += jump;
            for entry in all.tasks.values_mut() {
                for event in [&mut entry.registered, &mut entry.idle]
                    .into_iter()
                    .flatten()
                {
                    *event += jump;
                }
                entry.pending.iter_mut().for_each(|one| one.time += jump);
                entry.fired.values_mut().for_each(|one| *one += jump);
                entry.checked = if jump < 0 { time } else { entry.checked };
            }
        }
        if all.waits && !is_nobody_in() {
            // Whoever had to say it may not have been able to.
            welcome(all);
        }
        look(all, crate::ending::idle_seconds());
        let boot = all.boot;
        let next = all
            .tasks
            .values()
            .filter_map(|entry| entry.next(boot))
            .min();
        // Those of this same second have already been looked at.
        let wait = next.map_or(EVERY, |next| {
            Duration::from_secs((next - now()).max(0) as u64).max(Duration::from_millis(200))
        });
        let wait = if all.waits { wait.max(SEEN) } else { wait };
        let result = CHANGED.wait_timeout(guard, wait.min(EVERY));
        guard = result.unwrap_or_else(PoisonError::into_inner).0;
    }
}

/// The machine is turning off: no more are started.
pub fn close() {
    with(|all| all.is_closing = true);
}

/// What a request has after its operation, when it is one of tasks.
pub fn attend(client: &Who, operation: u64, request: &mut Reader) -> Answer<Parts> {
    use comun::service::operation as what;
    let nothing = |()| Parts::default();
    let path = request.text()?;
    match operation {
        what::TASKS => list(client, &path, request.number()? != 0),
        what::TASK => get(client, &path),
        what::REGISTER_TASK => {
            let (xml, flags) = (request.text()?, request.small()?);
            register(client, &path, &xml, flags).map(nothing)
        }
        what::DELETE_TASK => delete(client, &path).map(nothing),
        what::RUN_TASK => run(client, &path, request.list()?),
        what::END_TASK => end(client, &path, request.number()?).map(nothing),
        what::ENABLE_TASK => enable(client, &path, request.number()? != 0).map(nothing),
        what::TASK_FOLDERS => folders(client, &path),
        what::CREATE_TASK_FOLDER => create_folder(client, &path, &request.text()?).map(nothing),
        what::DELETE_TASK_FOLDER => delete_folder(client, &path).map(nothing),
        what::RUNNING_TASKS => running(client, &path),
        what::TASK_SECURITY => security(client, &path, request.number()? != 0),
        what::SET_TASK_SECURITY => {
            let (is_folder, flags) = (request.number()? != 0, request.small()?);
            set_security(client, &path, is_folder, &request.text()?, flags).map(nothing)
        }
        _ => Err(50),
    }
}
