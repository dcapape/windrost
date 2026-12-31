//! The scheduled tasks: when each one has to start, and running it.
//!
//! Each one is an XML file in `C:\Windows\System32\Tasks`, as in Windows. What is known about how it
//! went is in the registry.

use crate::ending::is_on_battery;
use crate::native::{Console, Process, expand};
use comun::nt::integrity::{HIGH, MEDIUM};
use ordenes::manager::{Answer, Parts, Reader};
use ordenes::registry::{self, Path as Key, READ, WRITE};
use ordenes::tasks::definition::{Event, Instances, Trigger};
use ordenes::tasks::{
    ALREADY_RUNNING, CREATE, DISABLE, HAS_NOT_RUN, IGNORE_REGISTRATION, IS_DISABLED, IS_RUNNING,
    NOT_RUNNING, Status, Task, UPDATE, VALIDATE, full_path, now, state, user_sid,
};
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
    /// Starts that are already decided, and how long each one can last.
    pending: Vec<(i64, Option<i64>)>,
    runs: Vec<Run>,
    queued: Vec<Option<i64>>,
    restarts: i64,
}

#[derive(Default)]
struct All {
    /// By their paths in lowercase.
    tasks: BTreeMap<String, Entry>,
    next: u64,
    /// When this started, which is when the machine did and when the user came in.
    boot: i64,
    is_closing: bool,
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
            new.pending.push((new.checked + LATER, None));
        } else {
            new.missed = is_late as u32;
        }
        new
    }

    /// When what a trigger waits for happened, if it is not a time.
    fn event_of(&self, trigger: &Trigger, boot: i64) -> Option<i64> {
        match trigger.event {
            Event::Boot | Event::Logon => Some(boot),
            Event::Registration => self.registered,
            Event::Idle => self.idle,
            Event::Time | Event::Calendar(_) => None,
        }
    }

    fn next(&self, boot: i64) -> Option<i64> {
        if !self.task.settings.is_enabled {
            return None;
        }
        let triggers = self.task.triggers.iter();
        let times = triggers.filter_map(|one| one.next(self.event_of(one, boot), self.checked));
        times.chain(self.pending.iter().map(|one| one.0)).min()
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

// --- Who it runs as ---

/// What the programs of a task can do, and whether they are for the user to see.
fn rights_of(task: &Task) -> Answer<(u32, bool)> {
    let level = if task.is_highest { HIGH } else { MEDIUM };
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
        return Ok((HIGH, false));
    }
    let services = [
        "localservice",
        "local service",
        "networkservice",
        "network service",
    ];
    if ["s-1-5-19", "s-1-5-20"].contains(&who.as_str()) || services.iter().any(|one| is_system(one))
    {
        return Ok((MEDIUM, false));
    }
    let own = who
        .strip_prefix(r"mi-os\")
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
    let is_known = own.is_empty()
        || own == "usuario"
        || own == user_sid().to_lowercase()
        || groups.contains(&own);
    is_known.then_some((level, true)).ok_or(NONE_MAPPED)
}

/// Whoever wants to touch one needs at least the rights that it runs with.
fn need(client: u32, task: &Task) -> Answer {
    match client >= rights_of(task).map_or(HIGH, |rights| rights.0) {
        true => Ok(()),
        false => Err(ACCESS_DENIED),
    }
}

// --- What is asked for ---

pub fn list(folder: &str, with_inside: bool) -> Answer<Parts> {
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
            .filter(|(path, _)| is_in(path))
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

pub fn get(path: &str) -> Answer<Parts> {
    with(|all| {
        let boot = all.boot;
        let entry = find(all, path)?;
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
    let saved = fs::create_dir_all(folder).and_then(|()| fs::write(&file, data));
    saved.map_err(|error| code(&error))
}

pub fn register(client: u32, path: &str, xml: &str, flags: u32) -> Answer {
    let path = check_path(path)?;
    let mut task = Task::parse(xml)?;
    task.check()?;
    rights_of(&task)?;
    need(client, &task)?;
    // As in Windows: those for turning on are not for a normal user, nor are those for when any user
    // comes in.
    let is_for_all = |one: &Trigger| {
        one.event == Event::Boot || one.event == Event::Logon && one.user.is_empty()
    };
    if client < HIGH && task.triggers.iter().any(is_for_all) {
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
    with(|all| {
        let old = all.tasks.get(&path.to_lowercase());
        match old {
            Some(old) => {
                need(client, &old.task)?;
                if flags & UPDATE == 0 {
                    return Err(EXISTS);
                }
            }
            None if flags & CREATE == 0 => return Err(FILE_NOT_FOUND),
            // There may be one that is not understood, or a folder.
            None if client < HIGH && file_of(&path).exists() => return Err(ACCESS_DENIED),
            None => {}
        }
        save(&path, &task)?;
        let now = now();
        keep(&path, "Registered", now);
        let mut entry = Entry::new(path.clone(), task, now);
        entry.registered = (flags & IGNORE_REGISTRATION == 0).then_some(now);
        if let Some(old) = all.tasks.remove(&path.to_lowercase()) {
            // Those that are running go on.
            (entry.last, entry.result, entry.runs) = (old.last, old.result, old.runs);
        }
        all.tasks.insert(path.to_lowercase(), entry);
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

pub fn delete(client: u32, path: &str) -> Answer {
    with(|all| {
        let entry = find(all, path)?;
        need(client, &entry.task)?;
        let path = entry.path.clone();
        remove(all, &path)
    })
}

pub fn enable(client: u32, path: &str, is_enabled: bool) -> Answer {
    with(|all| {
        let entry = find(all, path)?;
        need(client, &entry.task)?;
        let mut task = entry.task.clone();
        task.settings.is_enabled = is_enabled;
        save(&entry.path, &task)?;
        entry.task = task;
        // What happened while it was disabled does not count.
        entry.checked = now();
        entry.pending.clear();
        Ok(())
    })
}

pub fn run(client: u32, path: &str, arguments: Vec<String>) -> Answer<Parts> {
    with(|all| {
        let entry = find(all, path)?;
        need(client, &entry.task)?;
        if !entry.task.settings.is_enabled {
            return Err(IS_DISABLED);
        }
        if !entry.task.settings.on_demand {
            return Err(ACCESS_DENIED);
        }
        let path = entry.path.clone();
        start(all, &path, arguments, None).map(|number| Parts::default().number(number))
    })
}

pub fn end(client: u32, path: &str, number: u64) -> Answer {
    with(|all| {
        let entry = find(all, path)?;
        need(client, &entry.task)?;
        entry.queued.clear();
        stop(entry, number)
    })
}

/// One of its instances, or all of them if it is zero.
fn stop(entry: &mut Entry, number: u64) -> Answer {
    let mut is_one = false;
    for run in &mut entry.runs {
        if number == 0 || run.number == number {
            run.is_stopped = true;
            is_one = true;
            if let Some(process) = &run.process {
                process.kill(TERMINATED);
            }
        }
    }
    is_one.then_some(()).ok_or(NOT_RUNNING)
}

pub fn running(path: &str) -> Answer<Parts> {
    let path = if path.is_empty() {
        None
    } else {
        Some(check_path(path)?.to_lowercase())
    };
    Ok(with(|all| {
        let all = all.tasks.iter();
        let found = all.filter(|(own, _)| path.as_ref().is_none_or(|path| path == *own));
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

pub fn folders(path: &str) -> Answer<Parts> {
    let path = check_path(path)?;
    let entries = match fs::read_dir(file_of(&path)) {
        Ok(entries) => entries,
        // The first one that is created makes it.
        Err(_) if path == "\\" => return Ok(Parts::default().list(&[])),
        Err(_) => return Err(PATH_NOT_FOUND),
    };
    let folders = entries.flatten().filter(|entry| entry.path().is_dir());
    let mut names: Vec<String> = folders
        .filter_map(|one| one.file_name().into_string().ok())
        .collect();
    names.sort();
    Ok(Parts::default().list(&names))
}

pub fn create_folder(path: &str) -> Answer {
    let folder = file_of(&check_path(path)?);
    if folder.exists() {
        return Err(EXISTS);
    }
    fs::create_dir_all(folder).map_err(|error| code(&error))
}

pub fn delete_folder(client: u32, path: &str) -> Answer {
    let path = check_path(path)?;
    if path == "\\" || client < HIGH && path.to_lowercase().starts_with(r"\microsoft") {
        return Err(ACCESS_DENIED);
    }
    let folder = file_of(&path);
    match fs::read_dir(&folder) {
        Err(_) => Err(PATH_NOT_FOUND),
        Ok(entries) => match entries.count() {
            0 => fs::remove_dir(folder).map_err(|error| code(&error)),
            _ => Err(NOT_EMPTY),
        },
    }
}

// --- Running them ---

/// Starts one, or does what it says for when it is already running. Returns the number of the
/// instance, or zero.
fn start(all: &mut All, path: &str, arguments: Vec<String>, limit: Option<i64>) -> Answer<u64> {
    if all.is_closing {
        return Ok(0);
    }
    all.next += 1;
    let number = all.next;
    let entry = find(all, path)?;
    let settings = entry.task.settings.clone();
    if !entry.runs.is_empty() {
        match settings.instances {
            Instances::Parallel => {}
            Instances::IgnoreNew => {
                entry.result = ALREADY_RUNNING;
                return Ok(0);
            }
            Instances::Queue => {
                entry.queued.push(limit);
                return Ok(0);
            }
            Instances::StopExisting => _ = stop(entry, 0),
        }
    }
    let own = Some(settings.limit).filter(|limit| *limit > 0);
    let limit = match (own, limit) {
        (Some(own), Some(limit)) => Some(own.min(limit)),
        (own, limit) => own.or(limit),
    };
    let rights = rights_of(&entry.task)?;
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
        let result = carry_out(&path, &task, number, rights, &arguments, limit);
        with(|all| finish(all, &path, number, result));
    });
    Ok(number)
}

/// Its actions, one after another. An error is one that could not even start.
fn carry_out(
    path: &str,
    task: &Task,
    number: u64,
    (level, is_seen): (u32, bool),
    arguments: &[String],
    limit: Option<Instant>,
) -> Result<u32, u32> {
    let mut last = 0;
    for action in &task.actions {
        let mut own = action.arguments.clone();
        for at in 0..32 {
            let value = arguments.get(at).map_or("", String::as_str);
            own = own.replace(&format!("$(Arg{at})"), value);
        }
        let program = expand(action.program.trim_matches('"'));
        let line = format!("\"{program}\" {}", expand(&own));
        let folder = Some(expand(action.folder.trim_matches('"')));
        let folder = folder.filter(|folder| !folder.is_empty());
        let folder = folder.unwrap_or_else(|| expand(r"%SystemRoot%\System32"));
        let console = if is_seen { Console::New } else { Console::None };
        let process = Process::open(line.trim_end(), Some(&folder), level, console)
            .map_err(|error| 0x8007_0000 | error)?;
        let process = Arc::new(process);
        let goes_on = with(|all| {
            let run = find(all, path)
                .ok()
                .and_then(|entry| entry.runs.iter_mut().find(|run| run.number == number));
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
        let left = limit.map(|limit| limit.saturating_duration_since(Instant::now()));
        if !process.wait(left) {
            process.kill(TERMINATED);
            return Ok(TERMINATED);
        }
        last = process.code();
        if last == TERMINATED {
            break;
        }
    }
    Ok(last)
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
            entry
                .pending
                .push((now() + settings.restart_interval, None));
        }
        _ => entry.restarts = 0,
    }
    if entry.runs.is_empty() && !entry.queued.is_empty() {
        let limit = entry.queued.remove(0);
        _ = start(all, path, Vec::new(), limit);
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
                    _ = stop(entry, 0);
                }
            }
        }
        if settings.stop_on_batteries && !entry.runs.is_empty() && is_on_battery() {
            _ = stop(entry, 0);
        }
        if entry.has_expired(now) {
            expired.push(entry.path.clone());
            continue;
        }
        if settings.is_enabled {
            for trigger in entry.task.triggers.clone() {
                let event = entry.event_of(&trigger, boot);
                let time = trigger.next(event, entry.checked);
                let Some(time) = time.filter(|time| *time <= now) else {
                    continue;
                };
                if now - time > LATE && !settings.start_when_available {
                    entry.missed += 1;
                    continue;
                }
                let repeats = Some(&trigger.repetition).filter(|one| one.stops_at_end);
                let limit = [trigger.limit, repeats.and_then(|one| one.duration)];
                let limit = limit.into_iter().flatten().min().filter(|limit| *limit > 0);
                let delay = match trigger.event {
                    Event::Time | Event::Calendar(_) if trigger.delay > 0 => now
                        .wrapping_mul(2_654_435_761)
                        .rem_euclid(trigger.delay + 1),
                    _ => 0,
                };
                entry.pending.push((now + delay, limit));
            }
        }
        entry.checked = now;
        let due = entry
            .pending
            .extract_if(.., |one| one.0 <= now)
            .collect::<Vec<_>>();
        for (_, limit) in due {
            let can = !(settings.not_on_batteries && is_on_battery())
                && (!settings.only_if_idle || entry.idle.is_some())
                && (!settings.needs_network || has_network());
            match can {
                true => ready.push((entry.path.clone(), limit)),
                false => entry.missed += 1,
            }
        }
    }
    for path in expired {
        _ = remove(all, &path);
    }
    for (path, limit) in ready {
        _ = start(all, &path, Vec::new(), limit);
    }
}

/// Does not end.
pub fn watch() {
    /// How often it looks whether the computer is idle, and whether the clock has been changed.
    const EVERY: Duration = Duration::from_secs(20);
    const JUMP: i64 = 5;
    let mut guard = lock();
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
                entry.pending.iter_mut().for_each(|one| one.0 += jump);
                entry.checked = if jump < 0 { time } else { entry.checked };
            }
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
        let result = CHANGED.wait_timeout(guard, wait.min(EVERY));
        guard = result.unwrap_or_else(PoisonError::into_inner).0;
    }
}

/// The machine is turning off: no more are started.
pub fn close() {
    with(|all| all.is_closing = true);
}

/// What a request has after its operation, when it is one of tasks.
pub fn attend(client: u32, operation: u64, request: &mut Reader) -> Answer<Parts> {
    use comun::service::operation as what;
    let nothing = |()| Parts::default();
    let path = request.text()?;
    match operation {
        what::TASKS => list(&path, request.number()? != 0),
        what::TASK => get(&path),
        what::REGISTER_TASK => {
            let (xml, flags) = (request.text()?, request.small()?);
            register(client, &path, &xml, flags).map(nothing)
        }
        what::DELETE_TASK => delete(client, &path).map(nothing),
        what::RUN_TASK => run(client, &path, request.list()?),
        what::END_TASK => end(client, &path, request.number()?).map(nothing),
        what::ENABLE_TASK => enable(client, &path, request.number()? != 0).map(nothing),
        what::TASK_FOLDERS => folders(&path),
        what::CREATE_TASK_FOLDER => create_folder(&path).map(nothing),
        what::DELETE_TASK_FOLDER => delete_folder(client, &path).map(nothing),
        what::RUNNING_TASKS => running(&path),
        _ => Err(50),
    }
}
