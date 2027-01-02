//! The services that there are, how each one is, and the programs that they run in.
//!
//! The program of a service connects when it calls `StartServiceCtrlDispatcher`, and asks again and
//! again what it has to do (see `usuario/kernel32/src/services.rs`). Each thing asked of it has a
//! number, and how it went comes with that number the next time that it asks.

use crate::drivers;
use crate::events::log;
use crate::native::{Console, Process, expand};
use crate::store::{self, Action, Settings, changed};
use comun::service::{self as wire, accepts, kind, order, right, state};
use ordenes::events::messages::SERVICES;
use ordenes::events::{SYSTEM, level};
use ordenes::manager::{Answer, Parts, Reader};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

const ACCESS_DENIED: u32 = 5;
const INVALID_HANDLE: u32 = 6;
const INVALID_PARAMETER: u32 = 87;
const INVALID_NAME: u32 = 123;
const DEPENDENTS_RUNNING: u32 = 1051;
const INVALID_CONTROL: u32 = 1052;
const NO_ANSWER: u32 = 1053;
const ALREADY_RUNNING: u32 = 1056;
const DISABLED: u32 = 1058;
const CIRCULAR: u32 = 1059;
const DOES_NOT_EXIST: u32 = 1060;
const CANNOT_ACCEPT: u32 = 1061;
const NOT_ACTIVE: u32 = 1062;
const PROCESS_ABORTED: u32 = 1067;
const SPECIFIC: u32 = 1066;
const DEPENDENCY_FAILED: u32 = 1068;
const MARKED_FOR_DELETE: u32 = 1072;
const EXISTS: u32 = 1073;
const DEPENDENCY_DELETED: u32 = 1075;
const NEVER_STARTED: u32 = 1077;
const DUPLICATE_NAME: u32 = 1078;
const DIFFERENT_ACCOUNT: u32 = 1079;
const SHUTTING_DOWN: u32 = 1115;

/// What a program has to connect, and to attend to each order.
const PATIENCE: Duration = Duration::from_secs(30);

/// What windrost does without a service: whoever needs them can start.
const ALWAYS_THERE: [&str; 21] = [
    "afd",
    "audioendpointbuilder",
    "audiosrv",
    "bfe",
    "cryptsvc",
    "dcomlaunch",
    "dhcp",
    "dnscache",
    "eventsystem",
    "keyiso",
    "mpssvc",
    "netbt",
    "nlasvc",
    "nsi",
    "plugplay",
    "power",
    "profsvc",
    "rpceptmapper",
    "rpcss",
    "samss",
    "tcpip",
];

/// The one for tasks, which `services.exe` is itself. It cannot be stopped nor changed.
pub const SCHEDULE: &str = "Schedule";

#[derive(Clone, Copy)]
struct Status {
    kind: u32,
    state: u32,
    accepted: u32,
    code: u32,
    specific: u32,
    checkpoint: u32,
    hint: u32,
}

impl Status {
    fn new(kind: u32) -> Self {
        Self {
            kind,
            state: state::STOPPED,
            accepted: 0,
            code: NEVER_STARTED,
            specific: 0,
            checkpoint: 0,
            hint: 0,
        }
    }

    fn stopped(self, code: u32) -> Self {
        Self {
            code,
            ..Self::new(self.kind)
        }
    }
}

struct Service {
    settings: Settings,
    status: Status,
    /// Its program, while it is not stopped.
    program: Option<u32>,
    is_deleted: bool,
    /// How many times it has failed, and when the last one was.
    failures: (usize, Option<Instant>),
}

impl Service {
    fn new(settings: Settings) -> Self {
        Self {
            status: Status::new(settings.kind),
            settings,
            program: None,
            is_deleted: false,
            failures: (0, None),
        }
    }

    /// What it is called for a person.
    fn shown(&self) -> &str {
        match self.settings.display.is_empty() {
            true => &self.settings.name,
            false => &self.settings.display,
        }
    }

    fn is_stopped(&self) -> bool {
        self.status.state == state::STOPPED
    }

    /// It is a driver, and it is loaded.
    fn set_loaded(&mut self, bits: u32) {
        let is_ending = drivers::is_ending(bits);
        self.status = Status {
            state: match is_ending {
                true => state::STOPPING,
                false => state::RUNNING,
            },
            accepted: match drivers::can_unload(bits) && !is_ending {
                true => accepts::STOP,
                false => 0,
            },
            code: 0,
            ..Status::new(self.settings.kind)
        };
    }

    fn is_built_in(&self) -> bool {
        self.settings.name == SCHEDULE
    }

    /// `SERVICE_STATUS_PROCESS`.
    fn bytes(&self) -> Vec<u8> {
        const RUNS_IN_SYSTEM_PROCESS: u32 = 1;
        let status = self.status;
        let program = match self.is_built_in() {
            true => std::process::id(),
            false => self.program.unwrap_or(0),
        };
        let numbers = [
            status.kind,
            status.state,
            status.accepted,
            status.code,
            status.specific,
            status.checkpoint,
            status.hint,
            program,
            self.is_built_in() as u32 * RUNS_IN_SYSTEM_PROCESS,
        ];
        numbers.into_iter().flat_map(u32::to_le_bytes).collect()
    }
}

struct Program {
    process: Arc<Process>,
    line: String,
    is_shared: bool,
    /// That of its account.
    level: u32,
    /// What it has not been told yet, with its number.
    orders: VecDeque<(u64, Parts)>,
    /// It has been told to end.
    is_ending: bool,
}

#[derive(Default)]
struct State {
    /// By their names in lowercase.
    services: BTreeMap<String, Service>,
    programs: HashMap<u32, Program>,
    /// What is waited for, and what it has returned.
    results: HashMap<u64, Option<u32>>,
    next: u64,
    is_closing: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();

/// Writes one of the events that Windows does about its services.
fn note(id: u16, level: u8, data: &[&str]) {
    let names = ["param1", "param2", "param3", "param4", "param5"];
    let data: Vec<_> = names.into_iter().zip(data.iter().copied()).collect();
    log(SYSTEM, SERVICES, id, level, &data);
}

/// As the events have it: a number of Windows, with two marks.
fn error_text(code: u32) -> String {
    let error = std::io::Error::from_raw_os_error(code as i32).to_string();
    match error.rsplit_once(" (os error") {
        Some((text, _)) => format!("{} ({code})", text.trim_end()),
        None => format!("%%{code}"),
    }
}

/// The state while nobody else can change it.
struct Locked(MutexGuard<'static, Option<State>>);

impl std::ops::Deref for Locked {
    type Target = State;
    fn deref(&self) -> &State {
        self.0.as_ref().expect("`lock` fills it")
    }
}

impl std::ops::DerefMut for Locked {
    fn deref_mut(&mut self) -> &mut State {
        self.0.as_mut().expect("`lock` fills it")
    }
}

fn lock() -> Locked {
    let mut guard = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    guard.get_or_insert_with(State::load);
    Locked(guard)
}

impl Locked {
    /// Lets the others change it until this finds what it wants, or until then.
    fn wait<T>(
        self,
        until: Option<Instant>,
        mut look: impl FnMut(&mut State) -> Option<T>,
    ) -> (Self, Option<T>) {
        let mut locked = self;
        loop {
            if let Some(found) = look(&mut locked) {
                return (locked, Some(found));
            }
            let guard = match until {
                None => CHANGED
                    .wait(locked.0)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(until) => {
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return (locked, None);
                    }
                    let result = CHANGED.wait_timeout(locked.0, left);
                    result.unwrap_or_else(PoisonError::into_inner).0
                }
            };
            locked = Self(guard);
        }
    }
}

impl State {
    fn load() -> Self {
        let mut all = Self::default();
        store::install_own();
        for settings in store::load() {
            let key = settings.name.to_lowercase();
            all.services.insert(key, Service::new(settings));
        }
        let mut settings = Settings::new(SCHEDULE);
        settings.display = "Task Scheduler".into();
        settings.description = "Runs programs at the times and in the cases that the scheduled \
            tasks say. It is part of the service manager and cannot be stopped."
            .into();
        settings.path = r"%SystemRoot%\System32\services.exe".into();
        settings.start = wire::start::AUTOMATIC;
        settings.kind = kind::SHARED;
        let mut service = Service::new(settings);
        service.status.state = state::RUNNING;
        service.status.code = 0;
        all.services.insert(SCHEDULE.to_lowercase(), service);
        all
    }

    fn find(&mut self, name: &str) -> Answer<&mut Service> {
        let service = self.services.get_mut(&name.to_lowercase());
        service.ok_or(DOES_NOT_EXIST)
    }

    /// The one that can be changed.
    fn find_own(&mut self, name: &str) -> Answer<&mut Service> {
        let service = self.find(name)?;
        match (service.is_deleted, service.is_built_in()) {
            (true, _) => Err(MARKED_FOR_DELETE),
            (_, true) => Err(ACCESS_DENIED),
            _ => Ok(service),
        }
    }

    /// Finds out how the drivers are: the programs can load and unload them without asking here.
    fn look_at_drivers(&mut self) {
        let drivers = self.services.values_mut();
        let drivers =
            drivers.filter(|one| one.settings.is_driver() && one.status.state != state::STARTING);
        let mut stopped = Vec::new();
        for service in drivers {
            let bits = drivers::state(&service.settings.name);
            if drivers::is_loaded(bits) {
                service.set_loaded(bits);
            } else if !service.is_stopped() {
                stopped.push((service.settings.name.clone(), service.status.stopped(0)));
            }
        }
        for (name, status) in stopped {
            self.stopped(&name, status, false);
        }
    }

    fn order(&mut self, program: u32, what: impl FnOnce(u64) -> Parts) -> Answer<u64> {
        self.next += 1;
        let number = self.next;
        let program = self.programs.get_mut(&program).ok_or(NOT_ACTIVE)?;
        program.orders.push_back((number, what(number)));
        self.results.insert(number, None);
        CHANGED.notify_all();
        Ok(number)
    }

    /// Those that need it and are not stopped, or all of them.
    fn dependents(&self, name: &str, only_active: bool) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        for service in self.services.values() {
            let own = &service.settings.name;
            if !service.settings.depends_on(name) || only_active && service.is_stopped() {
                continue;
            }
            // Those that need this one stop before.
            for other in self.dependents(own, only_active) {
                if !found.contains(&other) {
                    found.push(other);
                }
            }
            if !found.contains(own) {
                found.push(own.clone());
            }
        }
        found
    }

    /// A service has stopped, or its program has ended.
    fn stopped(&mut self, name: &str, status: Status, is_failure: bool) {
        let is_closing = self.is_closing;
        let Ok(service) = self.find(name) else {
            return;
        };
        let shown = service.shown().to_owned();
        let times = service.failures.0 + 1;
        let is_driver = service.settings.is_driver();
        service.status = status;
        service.program = None;
        match status.code {
            // Windows says nothing of them.
            0 if is_driver => {}
            0 => note(7036, level::INFORMATION, &[&shown, "stopped"]),
            PROCESS_ABORTED => note(7034, level::ERROR, &[&shown, &times.to_string()]),
            SPECIFIC => {
                let own = status.specific.to_string();
                note(7023, level::ERROR, &[&shown, &own]);
            }
            code => note(7023, level::ERROR, &[&shown, &error_text(code)]),
        }
        let Ok(service) = self.find(name) else { return };
        if service.is_deleted {
            // If it cannot be deleted now, it will be when the machine is turned on.
            _ = store::delete(name);
            self.services.remove(&name.to_lowercase());
        } else if is_failure && !is_closing {
            service.failed();
        }
        CHANGED.notify_all();
    }
}

impl Service {
    /// Does what it says for when it fails, after the time that it says.
    fn failed(&mut self) {
        let failures = &self.settings.failures;
        let (count, last) = &mut self.failures;
        const NEVER: u32 = u32::MAX;
        let reset = Duration::from_secs(failures.reset as u64);
        if failures.reset != NEVER && last.is_some_and(|last| last.elapsed() > reset) {
            *count = 0;
        }
        // From the last one on, always the same.
        let action = failures.actions.get(*count).or(failures.actions.last());
        *count += 1;
        *last = Some(Instant::now());
        let Some(&action) = action else {
            return;
        };
        let (name, command) = (self.settings.name.clone(), failures.command.clone());
        let level = store::level_of(&self.settings.account);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(action.delay as u64));
            // Nobody is waiting to know how it goes.
            match action.kind {
                Action::RESTART => _ = start(&name, &[]),
                Action::REBOOT => open("shutdown.exe /r /t 0", level),
                Action::RUN if !command.is_empty() => open(&command, level),
                _ => {}
            }
        });
    }
}

fn open(line: &str, level: Option<u32>) {
    let level = level.unwrap_or(comun::nt::integrity::MEDIUM);
    if let Ok(process) = Process::open(line, None, level, Console::None) {
        process.go();
    }
}

/// The path of a service can start in several ways that only it understands.
fn command_line(path: &str) -> String {
    let path = path.trim();
    let is = |prefix: &str| {
        let start = path.get(..prefix.len());
        start.is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    let root = r"%SystemRoot%\";
    let whole = match () {
        _ if is(r"\SystemRoot\") => format!("{root}{}", &path[12..]),
        _ if is(r"system32\") => format!("{root}{path}"),
        _ if is(r"\??\") => path[4..].to_owned(),
        _ => path.to_owned(),
    };
    expand(&whole)
}

/// Watches a program until it ends.
fn watch(id: u32, process: Arc<Process>) {
    thread::spawn(move || {
        process.wait(None);
        let mut all = lock();
        all.programs.remove(&id);
        let own = all.services.values();
        let own = own.filter(|one| one.program == Some(id));
        let own: Vec<_> = own
            .map(|one| (one.settings.name.clone(), one.status))
            .collect();
        for (name, status) in own {
            all.stopped(&name, status.stopped(PROCESS_ABORTED), true);
        }
        CHANGED.notify_all();
    });
}

pub fn start(name: &str, arguments: &[String]) -> Answer {
    let result = start_with(name, arguments, &mut Vec::new());
    // Those that are because of how it is asked for say nothing of the service.
    const NOT_OF_IT: [u32; 4] = [ALREADY_RUNNING, DOES_NOT_EXIST, DISABLED, SHUTTING_DOWN];
    if let Err(error) = result
        && !NOT_OF_IT.contains(&error)
    {
        let shown = lock().find(name).map(|one| one.shown().to_owned());
        let shown = shown.unwrap_or_else(|_| name.into());
        if error == NO_ANSWER {
            let limit = PATIENCE.as_millis().to_string();
            note(7009, level::ERROR, &[&limit, &shown]);
        }
        note(7000, level::ERROR, &[&shown, &error_text(error)]);
    }
    result
}

/// `waiting` are those that need this one, which is started because of them.
fn start_with(name: &str, arguments: &[String], waiting: &mut Vec<String>) -> Answer {
    let mut all = lock();
    all.look_at_drivers();
    if all.is_closing {
        return Err(SHUTTING_DOWN);
    }
    let service = all.find(name)?;
    if service.is_deleted {
        return Err(MARKED_FOR_DELETE);
    }
    if !service.is_stopped() {
        return Err(ALREADY_RUNNING);
    }
    if service.settings.start == wire::start::DISABLED {
        return Err(DISABLED);
    }
    let settings = service.settings.clone();
    drop(all);
    waiting.push(name.to_lowercase());
    let result = start_dependencies(&settings, waiting);
    waiting.pop();
    result?;

    let mut all = lock();
    // Someone may have changed it in the meantime.
    let service = all.find(name)?;
    if !service.is_stopped() {
        return Err(ALREADY_RUNNING);
    }
    if settings.is_driver() {
        service.status = Status {
            state: state::STARTING,
            code: 0,
            ..Status::new(settings.kind)
        };
        // It may ask for things while it starts.
        drop(all);
        let result = drivers::load(&settings.name);
        let mut all = lock();
        let bits = drivers::state(&settings.name);
        if let Ok(service) = all.find(name) {
            match drivers::is_loaded(bits) {
                true => service.set_loaded(bits),
                false => service.status = service.status.stopped(result.err().unwrap_or(0)),
            }
        }
        CHANGED.notify_all();
        return result;
    }
    let line = command_line(&settings.path);
    let is_shared = settings.kind & kind::SHARED != 0;
    let running = all.programs.iter().find(|(_, program)| {
        is_shared && program.is_shared && !program.is_ending && program.line == line
    });
    let level = store::level_of(&settings.account).ok_or(INVALID_PARAMETER)?;
    // What the fingers do comes from a device, as what the mouse does: it also has to reach the windows
    // of the administrators and the question of whether a program can be one. Nobody else can change
    // that file, and with it nothing else can be asked for.
    let level = match line.eq_ignore_ascii_case(comun::keeper::TOUCH_SCREENS) {
        true => comun::nt::integrity::SYSTEM,
        false => level,
    };
    let id = match running.map(|(id, program)| (*id, program.level)) {
        // One with fewer rights would have those of the others.
        Some((_, other)) if other != level => return Err(DIFFERENT_ACCOUNT),
        Some((id, _)) => id,
        None => {
            let folder = expand(r"%SystemRoot%\System32");
            let process = Process::open(&line, Some(&folder), level, Console::None);
            let process = match process {
                Ok(process) => Arc::new(process),
                Err(error) => {
                    let service = all.find(name)?;
                    service.status = service.status.stopped(error);
                    return Err(error);
                }
            };
            let id = process.id;
            let program = Program {
                process: process.clone(),
                line,
                is_shared,
                level,
                orders: VecDeque::new(),
                is_ending: false,
            };
            all.programs.insert(id, program);
            process.go();
            watch(id, process);
            id
        }
    };
    let service = all.find(name)?;
    service.program = Some(id);
    service.status = Status {
        state: state::STARTING,
        code: 0,
        hint: 2000,
        ..Status::new(settings.kind)
    };
    let number = all.order(id, |number| {
        let parts = Parts::default().number(order::START).number(number);
        let parts = parts.text(&settings.name).number(!is_shared);
        let parts = parts.number(arguments.len() as u64);
        arguments.iter().fold(parts, |parts, one| parts.text(one))
    })?;
    let (mut all, result) = answer_of(all, number, id);
    let error = match result {
        Some(0) => return Ok(()),
        Some(error) => error,
        None => {
            // It is not a service, or something has stopped it.
            if let Some(program) = all.programs.get(&id) {
                program.process.kill(NO_ANSWER);
            }
            NO_ANSWER
        }
    };
    if let Ok(service) = all.find(name)
        && service.program == Some(id)
    {
        let status = service.status.stopped(error);
        all.stopped(name, status, false);
    }
    Err(error)
}

/// What a program says about something asked of it. `None` if it says nothing, or if it ends.
fn answer_of(all: Locked, number: u64, program: u32) -> (Locked, Option<u32>) {
    let until = Some(Instant::now() + PATIENCE);
    let (mut all, result) = all.wait(until, |all| {
        let result = all.results.get(&number).copied().flatten();
        match all.programs.contains_key(&program) {
            true => result.map(Some),
            false => Some(result),
        }
    });
    all.results.remove(&number);
    (all, result.flatten())
}

fn start_dependencies(settings: &Settings, waiting: &mut Vec<String>) -> Answer {
    for name in &settings.dependencies {
        let key = name.to_lowercase();
        if ALWAYS_THERE.contains(&key.as_str()) {
            continue;
        }
        let Some(group) = key.strip_prefix('+') else {
            if waiting.contains(&key) {
                return Err(CIRCULAR);
            }
            start_dependency(name, waiting)?;
            continue;
        };
        // One of the group is enough.
        let all = lock();
        let members = all.services.values();
        let members = members.filter(|one| one.settings.group.to_lowercase() == group);
        let members: Vec<String> = members.map(|one| one.settings.name.clone()).collect();
        drop(all);
        let mut start = |name: &String| {
            !waiting.contains(&name.to_lowercase()) && start_dependency(name, waiting).is_ok()
        };
        if !members.is_empty() && !members.iter().any(&mut start) {
            return Err(DEPENDENCY_FAILED);
        }
    }
    Ok(())
}

/// And waits until it is running.
fn start_dependency(name: &str, waiting: &mut Vec<String>) -> Answer {
    match start_with(name, &[], waiting) {
        Ok(()) | Err(ALREADY_RUNNING) => {}
        Err(DOES_NOT_EXIST) => return Err(DEPENDENCY_DELETED),
        Err(CIRCULAR) => return Err(CIRCULAR),
        Err(_) => return Err(DEPENDENCY_FAILED),
    }
    let until = Some(Instant::now() + PATIENCE);
    let (_, state) = lock().wait(until, |all| {
        let state = all
            .find(name)
            .map_or(state::STOPPED, |one| one.status.state);
        (state != state::STARTING).then_some(state)
    });
    match state {
        Some(state::STOPPED | state::STOPPING) | None => Err(DEPENDENCY_FAILED),
        Some(_) => Ok(()),
    }
}

/// Unloads a driver. If something still uses it, it stays stopping until that ends.
fn stop_driver(name: &str) -> Answer {
    const EVERY: Duration = Duration::from_millis(250);
    drivers::unload(name)?;
    lock().look_at_drivers();
    if status_of(name) == Some(state::STOPPING) {
        let name = name.to_owned();
        thread::spawn(move || {
            while status_of(&name) == Some(state::STOPPING) {
                thread::sleep(EVERY);
                lock().look_at_drivers();
            }
        });
    }
    Ok(())
}

pub fn control(name: &str, code: u32) -> Answer {
    let mut all = lock();
    all.look_at_drivers();
    let service = all.find(name)?;
    let status = service.status;
    let needed = match code {
        wire::STOP => accepts::STOP,
        wire::PAUSE | wire::CONTINUE => accepts::PAUSE,
        6 => accepts::PARAMETERS,
        7..=10 => accepts::NETWORK,
        wire::INTERROGATE | 128..=255 => 0,
        _ => return Err(INVALID_PARAMETER),
    };
    match status.state {
        state::STOPPED => return Err(NOT_ACTIVE),
        _ if service.is_built_in() => {
            return match code {
                wire::INTERROGATE => Ok(()),
                _ => Err(INVALID_CONTROL),
            };
        }
        state::STARTING | state::STOPPING if code != wire::INTERROGATE => {
            return Err(CANNOT_ACCEPT);
        }
        _ if status.accepted & needed != needed => return Err(INVALID_CONTROL),
        _ => {}
    }
    let (name, program) = (service.settings.name.clone(), service.program);
    let is_driver = service.settings.is_driver();
    if code == wire::STOP && !all.dependents(&name, true).is_empty() {
        return Err(DEPENDENTS_RUNNING);
    }
    if is_driver {
        drop(all);
        return match code {
            wire::STOP => stop_driver(&name),
            wire::INTERROGATE => Ok(()),
            _ => Err(INVALID_CONTROL),
        };
    }
    let program = program.ok_or(NOT_ACTIVE)?;
    let number = tell(&mut all, program, &name, code)?;
    match answer_of(all, number, program).1 {
        Some(0) => Ok(()),
        Some(error) => Err(error),
        None if code == wire::STOP && status_of(&name) == Some(state::STOPPED) => Ok(()),
        None => Err(NO_ANSWER),
    }
}

fn status_of(name: &str) -> Option<u32> {
    lock().find(name).ok().map(|service| service.status.state)
}

fn tell(all: &mut State, program: u32, name: &str, code: u32) -> Answer<u64> {
    tell_event(all, program, name, code, 0)
}

/// `event` says more of some of the codes.
fn tell_event(all: &mut State, program: u32, name: &str, code: u32, event: u32) -> Answer<u64> {
    all.order(program, |number| {
        let parts = Parts::default().number(order::CONTROL).number(number);
        parts.text(name).number(code).number(event)
    })
}

/// Tells those that want to know. Nobody waits for them.
pub fn session_changed(change: u32) {
    let mut all = lock();
    let found = all.services.values().filter_map(|one| {
        let is_told = one.status.accepted & accepts::SESSION != 0;
        Some((one.settings.name.clone(), one.program.filter(|_| is_told)?))
    });
    for (name, program) in found.collect::<Vec<_>>() {
        if let Ok(number) = tell_event(&mut all, program, &name, wire::SESSION_CHANGE, change) {
            all.results.remove(&number);
        }
    }
}

/// What the program with that number has to do. `number` and `result` are those of the last thing.
pub fn next(program: u32, number: u64, result: u32) -> Answer<Parts> {
    let mut all = lock();
    if !all.programs.contains_key(&program) {
        return Err(ACCESS_DENIED);
    }
    if let Some(waiting) = all.results.get_mut(&number) {
        *waiting = Some(result);
        CHANGED.notify_all();
    }
    let found = all.wait(None, |all| {
        let is_active = all
            .services
            .values()
            .any(|one| one.program == Some(program));
        let Some(own) = all.programs.get_mut(&program) else {
            return Some(Err(ACCESS_DENIED));
        };
        if let Some((_, order)) = own.orders.pop_front() {
            return Some(Ok(order));
        }
        if is_active {
            return None;
        }
        own.is_ending = true;
        Some(Ok(Parts::default().number(order::END).number(0u64)))
    });
    found.1.unwrap_or(Err(ACCESS_DENIED))
}

/// A service says how it is.
pub fn report(program: u32, name: &str, status: &[u8]) -> Answer {
    let numbers = status
        .as_chunks()
        .0
        .iter()
        .map(|one| u32::from_le_bytes(*one));
    let numbers: Vec<u32> = numbers.collect();
    let [_, state, accepted, code, specific, checkpoint, hint] = numbers[..] else {
        return Err(INVALID_PARAMETER);
    };
    if !(state::STOPPED..=state::PAUSED).contains(&state) {
        return Err(INVALID_PARAMETER);
    }
    let mut all = lock();
    let service = all.find(name)?;
    if service.program != Some(program) {
        return Err(INVALID_HANDLE);
    }
    let status = Status {
        kind: service.settings.kind,
        state,
        accepted,
        code,
        specific,
        checkpoint,
        hint,
    };
    if state == state::STOPPED {
        let is_failure = code != 0 && service.settings.acts_on_errors;
        all.stopped(name, status, is_failure);
    } else {
        let before = std::mem::replace(&mut service.status, status).state;
        let word = match state {
            state::RUNNING => "running",
            state::PAUSED => "paused",
            _ => "",
        };
        if before != state && !word.is_empty() {
            note(7036, level::INFORMATION, &[service.shown(), word]);
        }
        CHANGED.notify_all();
    }
    Ok(())
}

// --- What there is ---

fn parts_of<'a>(services: impl Iterator<Item = &'a Service>) -> Parts {
    let services: Vec<&Service> = services.collect();
    let parts = Parts::default().number(services.len() as u64);
    services.iter().fold(parts, |parts, one| {
        let parts = parts.text(&one.settings.name).text(&one.settings.display);
        parts.put(&one.bytes())
    })
}

fn is_in_state(service: &Service, which: u32) -> bool {
    const ACTIVE: u32 = 1;
    const INACTIVE: u32 = 2;
    which
        & if service.is_stopped() {
            INACTIVE
        } else {
            ACTIVE
        }
        != 0
}

/// Only those that whoever asks can look at.
pub fn list(level: u32, request: &mut Reader) -> Answer<Parts> {
    let (kinds, states) = (request.small()?, request.small()?);
    let group = match request.is_empty() {
        true => None,
        false => Some(request.text()?),
    };
    if kinds == 0 || !(1..=3).contains(&states) {
        return Err(INVALID_PARAMETER);
    }
    let mut all = lock();
    all.look_at_drivers();
    Ok(parts_of(all.services.values().filter(|one| {
        one.settings.kind & kinds & !kind::INTERACTIVE != 0
            && is_in_state(one, states)
            && one.settings.rights(level) & right::QUERY_STATUS != 0
            && group
                .as_ref()
                .is_none_or(|group| one.settings.group.eq_ignore_ascii_case(group))
    })))
}

pub fn dependents(name: &str, states: u32) -> Answer<Parts> {
    let mut all = lock();
    all.look_at_drivers();
    let name = all.find(name)?.settings.name.clone();
    let found = all.dependents(&name, false);
    let found = found
        .iter()
        .filter_map(|name| all.services.get(&name.to_lowercase()));
    Ok(parts_of(found.filter(|one| is_in_state(one, states))))
}

pub fn status(name: &str) -> Answer<Parts> {
    let mut all = lock();
    all.look_at_drivers();
    Ok(Parts::default().put(&all.find(name)?.bytes()))
}

/// With the letters that it was created with, and what whoever asks can do with it.
pub fn own_name(name: &str, level: u32) -> Answer<Parts> {
    let mut all = lock();
    let settings = &all.find(name)?.settings;
    let parts = Parts::default().text(&settings.name);
    Ok(parts.number(settings.rights(level)))
}

/// Whether a program of that level can do that with it.
pub fn need(name: &str, level: u32, right: u32) -> Answer {
    match lock().find(name)?.settings.rights(level) & right == right {
        true => Ok(()),
        false => Err(ACCESS_DENIED),
    }
}

pub fn security(name: &str) -> Answer<Parts> {
    let descriptor = lock().find(name)?.settings.descriptor();
    Ok(Parts::default().put(&descriptor.bytes(0)))
}

pub fn set_security(name: &str, level: u32, parts: u32, new: &[u8]) -> Answer {
    let mut all = lock();
    let service = all.find_own(name)?;
    let mut settings = service.settings.clone();
    settings.protect(level, parts, new)?;
    settings.save()?;
    service.settings = settings;
    Ok(())
}

pub fn display_name(name: &str) -> Answer<Parts> {
    Ok(Parts::default().text(&lock().find(name)?.settings.display))
}

pub fn key_name(display: &str) -> Answer<Parts> {
    let all = lock();
    let found = all
        .services
        .values()
        .find(|one| is_same(&one.settings.display, display));
    // Its own name is also good.
    let found = found.or(all.services.get(&display.to_lowercase()));
    Ok(Parts::default().text(&found.ok_or(DOES_NOT_EXIST)?.settings.name))
}

fn is_same(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

pub fn configuration(name: &str) -> Answer<Parts> {
    let mut all = lock();
    let settings = &all.find(name)?.settings;
    let parts = Parts::default()
        .number(settings.kind)
        .number(settings.start);
    let parts = parts
        .number(settings.severity)
        .text(&settings.path)
        .text(&settings.group);
    let parts = parts.list(&settings.dependencies).text(&settings.account);
    Ok(parts.text(&settings.display))
}

pub fn more(name: &str, what: u32) -> Answer<Parts> {
    /// Three minutes, which is what Windows says.
    const LAST_TIMEOUT: u32 = 180_000;
    let mut all = lock();
    let settings = &all.find(name)?.settings;
    let parts = Parts::default();
    Ok(match what {
        wire::DESCRIPTION => parts.text(&settings.description),
        wire::FAILURE_ACTIONS => {
            let failures = &settings.failures;
            let actions = failures.actions.iter();
            let actions = actions.flat_map(|one| [one.kind, one.delay]);
            let actions: Vec<u8> = actions.flat_map(u32::to_le_bytes).collect();
            let parts = parts.number(failures.reset).text(&failures.message);
            parts.text(&failures.command).put(&actions)
        }
        wire::DELAYED => parts.number(settings.is_delayed),
        wire::FAILURE_FLAG => parts.number(settings.acts_on_errors),
        wire::OWN_SID => parts.number(settings.own_sid),
        wire::PRIVILEGES => match settings.privileges.is_empty() {
            true => parts.text(""),
            false => parts.list(&settings.privileges),
        },
        wire::LAST_TIMEOUT => parts.number(LAST_TIMEOUT),
        _ => return Err(INVALID_PARAMETER),
    })
}

// --- What is changed ---

/// What `CreateService` and `ChangeServiceConfig` say, over what there is.
fn apply(settings: &mut Settings, request: &mut Reader) -> Answer {
    settings.kind = changed(request.small()?, settings.kind);
    settings.start = changed(request.small()?, settings.start);
    settings.severity = changed(request.small()?, settings.severity);
    for text in [
        &mut settings.display,
        &mut settings.path,
        &mut settings.group,
    ] {
        if let Some(new) = request.optional(Reader::text)? {
            *text = new;
        }
    }
    if let Some(new) = request.optional(Reader::list)? {
        settings.dependencies = new;
    }
    if let Some(new) = request
        .optional(Reader::text)?
        .filter(|new| !new.is_empty())
    {
        settings.account = new;
    }
    if settings.display.is_empty() {
        settings.display = settings.name.clone();
    }
    settings.adapt();
    settings.check()
}

fn is_repeated(all: &State, settings: &Settings) -> bool {
    all.services.values().any(|one| {
        let other = &one.settings;
        !is_same(&other.name, &settings.name)
            && [&other.name, &other.display]
                .iter()
                .any(|one| is_same(one, &settings.display))
    })
}

fn start_text(start: u32) -> &'static str {
    match start {
        wire::start::BOOT => "boot start",
        wire::start::SYSTEM => "system start",
        wire::start::AUTOMATIC => "auto start",
        wire::start::DISABLED => "disabled",
        _ => "demand start",
    }
}

pub fn create(name: &str, request: &mut Reader) -> Answer {
    const LONGEST: usize = 256;
    if name.is_empty() || name.encode_utf16().count() > LONGEST || name.contains(['/', '\\']) {
        return Err(INVALID_NAME);
    }
    let mut settings = Settings::new(name);
    let mut all = lock();
    match all.find(name) {
        Ok(service) if service.is_deleted => return Err(MARKED_FOR_DELETE),
        Ok(_) => return Err(EXISTS),
        Err(_) => apply(&mut settings, request)?,
    }
    if is_repeated(&all, &settings) {
        return Err(DUPLICATE_NAME);
    }
    // There may be something there that is not a service.
    if let Err(error) = settings.save() {
        _ = store::delete(name);
        return Err(error);
    }
    let own_kind = match settings.kind {
        kind::KERNEL => "kernel mode driver",
        kind::FILE_SYSTEM => "file system driver",
        _ => "user mode service",
    };
    let account = match settings.account.as_str() {
        "" if settings.is_driver() => "",
        "" => "LocalSystem",
        account => account,
    };
    let (path, start) = (&settings.path, start_text(settings.start));
    let data = [settings.name.as_str(), path, own_kind, start, account];
    note(7045, level::INFORMATION, &data);
    all.services
        .insert(name.to_lowercase(), Service::new(settings));
    CHANGED.notify_all();
    Ok(())
}

pub fn change(name: &str, request: &mut Reader) -> Answer {
    let mut all = lock();
    let mut settings = all.find_own(name)?.settings.clone();
    apply(&mut settings, request)?;
    if is_repeated(&all, &settings) {
        return Err(DUPLICATE_NAME);
    }
    settings.save()?;
    let service = all.find(name)?;
    let (before, new) = (service.settings.start, settings.start);
    service.settings = settings;
    if before != new {
        let (before, new) = (start_text(before), start_text(new));
        note(7040, level::INFORMATION, &[service.shown(), before, new]);
    }
    CHANGED.notify_all();
    Ok(())
}

pub fn change_more(name: &str, what: u32, request: &mut Reader) -> Answer {
    let mut all = lock();
    let mut settings = all.find_own(name)?.settings.clone();
    match what {
        wire::DESCRIPTION => settings.description = request.text()?,
        wire::FAILURE_ACTIONS => {
            let failures = &mut settings.failures;
            let reset = request.small()?;
            for text in [&mut failures.message, &mut failures.command] {
                if let Some(new) = request.optional(Reader::text)? {
                    *text = new;
                }
            }
            if let Some(actions) = request.optional(|request| request.take().map(<[u8]>::to_vec))? {
                let numbers = actions
                    .as_chunks()
                    .0
                    .iter()
                    .map(|one| u32::from_le_bytes(*one));
                let numbers: Vec<u32> = numbers.collect();
                let actions = numbers.as_chunks().0.iter();
                let actions = actions.map(|&[kind, delay]| Action { kind, delay });
                failures.actions = actions.collect();
                failures.reset = reset;
                if failures
                    .actions
                    .iter()
                    .any(|action| action.kind > Action::RUN)
                {
                    return Err(INVALID_PARAMETER);
                }
            }
        }
        wire::DELAYED => settings.is_delayed = request.number()? != 0,
        wire::FAILURE_FLAG => settings.acts_on_errors = request.number()? != 0,
        wire::OWN_SID => settings.own_sid = request.small()?,
        wire::PRIVILEGES => settings.privileges = request.list()?,
        // How long it is waited for when turning off is always the same.
        _ => return Err(50),
    }
    settings.save()?;
    all.find(name)?.settings = settings;
    CHANGED.notify_all();
    Ok(())
}

pub fn delete(name: &str) -> Answer {
    let mut all = lock();
    all.look_at_drivers();
    let service = all.find_own(name)?;
    let name = service.settings.name.clone();
    if service.is_stopped() {
        store::delete(&name)?;
        all.services.remove(&name.to_lowercase());
    } else {
        store::mark_deleted(&name)?;
        service.is_deleted = true;
    }
    CHANGED.notify_all();
    Ok(())
}

// --- Turning on and off ---

/// Starts those that have to start on their own. Nobody is told of those that cannot: `sc query`
/// says why.
pub fn start_automatic() {
    /// So that they do not get in the way of turning on, as Windows does.
    const DELAY: Duration = Duration::from_secs(120);
    let find = |is_delayed: bool| {
        let all = lock();
        let found = all.services.values().filter(|one| {
            !one.settings.is_driver()
                && one.settings.start == wire::start::AUTOMATIC
                && one.settings.is_delayed == is_delayed
        });
        found
            .map(|one| one.settings.name.clone())
            .collect::<Vec<_>>()
    };
    // The drivers go first, in the order that Windows has.
    for start_at in [
        wire::start::BOOT,
        wire::start::SYSTEM,
        wire::start::AUTOMATIC,
    ] {
        let names: Vec<String> = {
            let all = lock();
            let drivers = all.services.values();
            let drivers =
                drivers.filter(|one| one.settings.is_driver() && one.settings.start == start_at);
            drivers.map(|one| one.settings.name.clone()).collect()
        };
        for name in names {
            _ = start(&name, &[]);
        }
    }
    for name in find(false) {
        _ = start(&name, &[]);
    }
    thread::sleep(DELAY);
    for name in find(true) {
        _ = start(&name, &[]);
    }
}

/// Tells those that want to know that the machine is turning off, and waits for them for a while.
pub fn close() {
    /// The windows have ten seconds among all of them.
    const PATIENCE: Duration = Duration::from_secs(6);
    let mut all = lock();
    all.is_closing = true;
    let mut told = Vec::new();
    let found = all.services.values().filter_map(|one| {
        let code = match one.status.accepted {
            accepted if accepted & accepts::PRESHUTDOWN != 0 => wire::PRESHUTDOWN,
            accepted if accepted & accepts::SHUTDOWN != 0 => wire::SHUTDOWN,
            _ => return None,
        };
        Some((one.settings.name.clone(), one.program?, code))
    });
    for (name, program, code) in found.collect::<Vec<_>>() {
        if tell(&mut all, program, &name, code).is_ok() {
            told.push(name);
        }
    }
    let until = Some(Instant::now() + PATIENCE);
    _ = all.wait(until, |all| {
        let is_done = |name: &String| all.services[&name.to_lowercase()].is_stopped();
        told.retain(|name| all.services.contains_key(&name.to_lowercase()));
        told.iter().all(is_done).then_some(())
    });
}
