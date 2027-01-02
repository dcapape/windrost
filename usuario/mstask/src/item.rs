//! A task. What is changed is not there until it is saved.

use crate::trigger::{self, Shared};
use crate::*;
use ordenes::tasks::definition::{Action, Event};
use ordenes::tasks::words::trigger_text;
use ordenes::tasks::{self, HAS_NOT_RUN, Task, state};
use std::sync::Arc;
use windows::Win32::Foundation::{
    E_FAIL, E_NOTIMPL, HWND, S_OK, SCHED_E_CANNOT_OPEN_TASK, SCHED_E_TRIGGER_NOT_FOUND,
    SCHED_S_EVENT_TRIGGER, SCHED_S_TASK_DISABLED, SCHED_S_TASK_HAS_NOT_RUN,
    SCHED_S_TASK_NO_MORE_RUNS, SCHED_S_TASK_NO_VALID_TRIGGERS, SCHED_S_TASK_NOT_SCHEDULED,
    SCHED_S_TASK_READY, SCHED_S_TASK_RUNNING,
};
use windows::Win32::System::Com::{IPersist_Impl, IPersistFile, IPersistFile_Impl, STGM};
use windows::core::OutRef;

const SYSTEM_SID: &str = "S-1-5-18";

struct State {
    path: Option<String>,
    /// Without its triggers.
    task: Task,
    triggers: Vec<Shared>,
    is_changed: bool,
}

#[implement(ITask, IPersistFile)]
pub struct Item(Mutex<State>);

pub fn new(path: Option<String>, mut task: Task) -> ITask {
    let triggers = std::mem::take(&mut task.triggers);
    if task.actions.is_empty() {
        task.actions.push(Action::default());
        task.schema = Some(1);
        task.user = tasks::user_sid().into();
        task.logon = "InteractiveToken".into();
        let name = |name| std::env::var(name).unwrap_or_default();
        task.author = format!(r"{}\{}", name("COMPUTERNAME"), name("USERNAME"));
    }
    let triggers = triggers.into_iter().map(|one| Arc::new(Mutex::new(one)));
    Item(Mutex::new(State {
        path,
        task,
        triggers: triggers.collect(),
        is_changed: false,
    }))
    .into()
}

/// The flags, and what each one is here.
fn read_flags(task: &Task) -> u32 {
    let one = &task.settings;
    let all = [
        (TASK_FLAG_DISABLED, !one.is_enabled),
        (TASK_FLAG_DELETE_WHEN_DONE, one.delete_after.is_some()),
        (TASK_FLAG_START_ONLY_IF_IDLE, one.only_if_idle),
        (TASK_FLAG_KILL_ON_IDLE_END, one.stop_on_idle_end),
        (TASK_FLAG_RESTART_ON_IDLE_RESUME, one.restart_on_idle),
        (TASK_FLAG_DONT_START_IF_ON_BATTERIES, one.not_on_batteries),
        (TASK_FLAG_KILL_IF_GOING_ON_BATTERIES, one.stop_on_batteries),
        (TASK_FLAG_HIDDEN, one.is_hidden),
        (TASK_FLAG_RUN_IF_CONNECTED_TO_INTERNET, one.needs_network),
        (TASK_FLAG_SYSTEM_REQUIRED, one.wakes),
        (
            TASK_FLAG_RUN_ONLY_IF_LOGGED_ON,
            task.logon == "InteractiveToken",
        ),
    ];
    let set = all.into_iter().filter(|one| one.1);
    set.fold(0, |flags, one| flags | one.0)
}

/// The class that a program would have, and the priority from 0 to 10 that says the same.
const PRIORITIES: [(u32, std::ops::RangeInclusive<i64>, i64); 6] = [
    (0x100, 0..=0, 0),
    (0x80, 1..=1, 1),
    (0x8000, 2..=3, 3),
    (0x20, 4..=6, 5),
    (0x4000, 7..=8, 7),
    (0x40, 9..=10, 9),
];

impl Item {
    fn change<T>(&self, what: impl FnOnce(&mut Task) -> T) -> Result<T> {
        let mut state = lock(&self.0);
        state.is_changed = true;
        Ok(what(&mut state.task))
    }

    fn read<T>(&self, what: impl FnOnce(&Task) -> T) -> T {
        what(&lock(&self.0).task)
    }

    fn trigger(&self, at: u16) -> Result<Shared> {
        let state = lock(&self.0);
        let found = state.triggers.get(at as usize).cloned();
        found.ok_or(Error::from_hresult(SCHED_E_TRIGGER_NOT_FOUND))
    }

    /// As it would be saved.
    fn whole(&self) -> Task {
        let state = lock(&self.0);
        let triggers = state.triggers.iter().map(|one| lock(one).clone());
        Task {
            triggers: triggers.collect(),
            ..state.task.clone()
        }
    }

    pub fn save(&self, path: Option<String>) -> Result<()> {
        let own = lock(&self.0).path.clone();
        let Some(path) = path.or(own) else {
            return fail(E_FAIL);
        };
        let xml = self.whole().write();
        tasks::register(&path, &xml, tasks::CREATE | tasks::UPDATE).map_err(error)?;
        let mut state = lock(&self.0);
        (state.path, state.is_changed) = (Some(path), false);
        Ok(())
    }

    fn path(&self) -> Result<String> {
        let path = lock(&self.0).path.clone();
        path.ok_or(Error::from_hresult(SCHED_E_CANNOT_OPEN_TASK))
    }

    /// How it is. `None` if it has not been saved yet.
    fn status(&self) -> Option<tasks::Status> {
        tasks::get(&self.path().ok()?).ok().map(|found| found.0)
    }
}

/// Encodes what the program keeps with the task, which here is text.
fn to_base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let of = |three: &[u8]| {
        let bits = (0..3).fold(0u32, |bits, at| {
            bits << 8 | *three.get(at).unwrap_or(&0) as u32
        });
        let length = three.len();
        (0..4).map(move |at| match at <= length {
            true => LETTERS[(bits >> (18 - 6 * at) & 63) as usize] as char,
            false => '=',
        })
    };
    data.chunks(3).flat_map(of).collect()
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let (mut bits, mut count) = (0u32, 0);
    for letter in text.trim_end_matches('=').bytes() {
        let value = match letter {
            b'A'..=b'Z' => letter - b'A',
            b'a'..=b'z' => letter - b'a' + 26,
            b'0'..=b'9' => letter - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | value as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            data.push((bits >> count) as u8);
        }
    }
    Some(data)
}

fn seconds(time: &SYSTEMTIME) -> i64 {
    use ordenes::tasks::time::{DAY, day_number};
    let [year, month, day] = [time.wYear, time.wMonth, time.wDay].map(i64::from);
    let of_day = time.wHour as i64 * 3600 + time.wMinute as i64 * 60 + time.wSecond as i64;
    day_number(year, month, day) * DAY + of_day
}

impl IScheduledWorkItem_Impl for Item_Impl {
    fn CreateTrigger(&self, at: *mut u16, target: OutRef<ITaskTrigger>) -> Result<()> {
        let new = Arc::new(Mutex::new(trigger::new()));
        let mut state = lock(&self.0);
        put(at, state.triggers.len() as u16)?;
        target.write(Some(trigger::Object(new.clone()).into()))?;
        state.triggers.push(new);
        state.is_changed = true;
        Ok(())
    }
    fn DeleteTrigger(&self, at: u16) -> Result<()> {
        self.trigger(at)?;
        let mut state = lock(&self.0);
        state.triggers.remove(at as usize);
        state.is_changed = true;
        Ok(())
    }
    fn GetTriggerCount(&self) -> Result<u16> {
        Ok(lock(&self.0).triggers.len() as u16)
    }
    fn GetTrigger(&self, at: u16) -> Result<ITaskTrigger> {
        Ok(trigger::Object(self.trigger(at)?).into())
    }
    fn GetTriggerString(&self, at: u16) -> Result<PWSTR> {
        let trigger = self.trigger(at)?;
        give_text(&trigger_text(&lock(&trigger)))
    }
    fn GetRunTimes(
        &self,
        begin: *const SYSTEMTIME,
        end: *const SYSTEMTIME,
        count: *mut u16,
        target: *mut *mut SYSTEMTIME,
    ) -> Result<()> {
        const MOST: u16 = 1440;
        // SAFETY: the caller guarantees them, if they are there.
        let (begin, end) = unsafe { (begin.as_ref(), end.as_ref()) };
        let Some(begin) = begin.filter(|_| !count.is_null() && !target.is_null()) else {
            return fail(E_INVALIDARG);
        };
        // SAFETY: it has just been checked.
        let wanted = unsafe { count.read() };
        put(count, 0)?;
        put(target, std::ptr::null_mut())?;
        if !(1..=MOST).contains(&wanted) {
            return fail(E_INVALIDARG);
        }
        let task = self.whole();
        if !task.settings.is_enabled {
            return fail(SCHED_S_TASK_DISABLED);
        }
        let (end, mut after) = (end.map(seconds), seconds(begin) - 1);
        let mut times = Vec::new();
        while times.len() < wanted as usize {
            let next = task.triggers.iter().filter_map(|one| one.next(None, after));
            let next = next.min().filter(|next| end.is_none_or(|end| *next < end));
            let Some(next) = next else { break };
            times.push(system_time(next));
            after = next;
        }
        if times.is_empty() {
            return fail(match task.triggers.is_empty() {
                true => SCHED_S_TASK_NO_VALID_TRIGGERS,
                false => SCHED_S_TASK_NO_MORE_RUNS,
            });
        }
        put(target, give(&times)?)?;
        put(count, times.len() as u16)?;
        match times.len() == wanted as usize {
            true => Ok(()),
            false => fail(S_FALSE),
        }
    }
    fn GetNextRunTime(&self, target: *mut SYSTEMTIME) -> Result<()> {
        let task = self.whole();
        put(target, SYSTEMTIME::default())?;
        if !task.settings.is_enabled {
            return fail(SCHED_S_TASK_DISABLED);
        }
        if let Some(next) = task.next_time() {
            return put(target, system_time(next));
        }
        let mut enabled = task.triggers.iter().filter(|one| one.is_enabled);
        fail(match enabled.next() {
            None => SCHED_S_TASK_NO_VALID_TRIGGERS,
            Some(_)
                if task
                    .triggers
                    .iter()
                    .any(|one| !matches!(one.event, Event::Time | Event::Calendar(_))) =>
            {
                SCHED_S_EVENT_TRIGGER
            }
            Some(_) => SCHED_S_TASK_NO_MORE_RUNS,
        })
    }
    fn SetIdleWait(&self, idle: u16, deadline: u16) -> Result<()> {
        self.change(|task| {
            task.settings.idle_duration = idle as i64 * 60;
            task.settings.idle_wait = deadline as i64 * 60;
        })
    }
    fn GetIdleWait(&self, idle: *mut u16, deadline: *mut u16) -> Result<()> {
        let of = |task: &Task| (task.settings.idle_duration, task.settings.idle_wait);
        let (duration, wait) = self.read(of);
        put(idle, (duration / 60) as u16)?;
        put(deadline, (wait / 60) as u16)
    }
    fn Run(&self) -> Result<()> {
        tasks::run(&self.path()?, &[]).map(drop).map_err(error)
    }
    fn Terminate(&self) -> Result<()> {
        tasks::end(&self.path()?, 0).map_err(error)
    }
    fn EditWorkItem(&self, _parent: HWND, _: u32) -> Result<()> {
        // What it edits is what has been saved.
        let path = self.path()?;
        if lock(&self.0).is_changed {
            self.save(None)?;
        }
        let line = format!("/properties:{path}");
        let edited = std::process::Command::new("mmc.exe")
            .args(["taskschd.msc", &line])
            .status();
        edited.map_err(|_| Error::from_hresult(E_FAIL))?;
        let (_, xml) = tasks::get(&path).map_err(error)?;
        let mut task = Task::parse(&xml).map_err(error)?;
        let triggers = std::mem::take(&mut task.triggers);
        let triggers = triggers.into_iter().map(|one| Arc::new(Mutex::new(one)));
        let mut state = lock(&self.0);
        (state.task, state.triggers) = (task, triggers.collect());
        Ok(())
    }
    fn GetMostRecentRunTime(&self) -> Result<SYSTEMTIME> {
        match self.status().and_then(|status| status.last) {
            Some(last) => Ok(system_time(last)),
            None => fail(SCHED_S_TASK_HAS_NOT_RUN),
        }
    }
    fn GetStatus(&self) -> Result<HRESULT> {
        let Some(status) = self.status() else {
            return Ok(SCHED_S_TASK_NOT_SCHEDULED);
        };
        Ok(match status.state {
            state::RUNNING => SCHED_S_TASK_RUNNING,
            state::DISABLED => SCHED_S_TASK_DISABLED,
            _ if lock(&self.0).triggers.is_empty() => SCHED_S_TASK_NO_VALID_TRIGGERS,
            _ if status.last.is_none() => SCHED_S_TASK_HAS_NOT_RUN,
            _ => SCHED_S_TASK_READY,
        })
    }
    fn GetExitCode(&self) -> Result<u32> {
        match self.status().map(|status| status.result) {
            None | Some(HAS_NOT_RUN) => fail(SCHED_S_TASK_HAS_NOT_RUN),
            Some(result) => Ok(result),
        }
    }
    fn SetComment(&self, text: &PCWSTR) -> Result<()> {
        let text = read_text(text)?;
        self.change(|task| task.description = text)
    }
    fn GetComment(&self) -> Result<PWSTR> {
        give_text(&self.read(|task| task.description.clone()))
    }
    fn SetCreator(&self, text: &PCWSTR) -> Result<()> {
        let text = read_text(text)?;
        self.change(|task| task.author = text)
    }
    fn GetCreator(&self) -> Result<PWSTR> {
        give_text(&self.read(|task| task.author.clone()))
    }
    fn SetWorkItemData(&self, size: u16, data: *const u8) -> Result<()> {
        let data = match (size, data.is_null()) {
            (0, true) => &[],
            (0, false) | (_, true) => return fail(E_INVALIDARG),
            // SAFETY: the caller guarantees that there are as many.
            _ => unsafe { std::slice::from_raw_parts(data, size as usize) },
        };
        self.change(|task| task.data = to_base64(data))
    }
    fn GetWorkItemData(&self, size: *mut u16, target: *mut *mut u8) -> Result<()> {
        let data = self
            .read(|task| from_base64(&task.data))
            .unwrap_or_default();
        put(size, data.len() as u16)?;
        put(
            target,
            match data.is_empty() {
                true => std::ptr::null_mut(),
                false => give(&data)?,
            },
        )
    }
    // Windows does not have these four either.
    fn SetErrorRetryCount(&self, _count: u16) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn GetErrorRetryCount(&self) -> Result<u16> {
        fail(E_NOTIMPL)
    }
    fn SetErrorRetryInterval(&self, _interval: u16) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn GetErrorRetryInterval(&self) -> Result<u16> {
        fail(E_NOTIMPL)
    }
    fn SetFlags(&self, flags: u32) -> Result<()> {
        let is = |flag: u32| flags & flag != 0;
        self.change(|task| {
            if is(TASK_FLAG_RUN_ONLY_IF_LOGGED_ON) && task.user != SYSTEM_SID {
                task.logon = "InteractiveToken".into();
            }
            let one = &mut task.settings;
            one.is_enabled = !is(TASK_FLAG_DISABLED);
            one.delete_after = is(TASK_FLAG_DELETE_WHEN_DONE).then_some(0);
            one.only_if_idle = is(TASK_FLAG_START_ONLY_IF_IDLE);
            one.stop_on_idle_end = is(TASK_FLAG_KILL_ON_IDLE_END);
            one.restart_on_idle = is(TASK_FLAG_RESTART_ON_IDLE_RESUME);
            one.not_on_batteries = is(TASK_FLAG_DONT_START_IF_ON_BATTERIES);
            one.stop_on_batteries = is(TASK_FLAG_KILL_IF_GOING_ON_BATTERIES);
            one.is_hidden = is(TASK_FLAG_HIDDEN);
            one.needs_network = is(TASK_FLAG_RUN_IF_CONNECTED_TO_INTERNET);
            one.wakes = is(TASK_FLAG_SYSTEM_REQUIRED);
        })
    }
    fn GetFlags(&self) -> Result<u32> {
        Ok(self.read(read_flags))
    }
    fn SetAccountInformation(&self, name: &PCWSTR, _password: &PCWSTR) -> Result<()> {
        // Tasks run while the user is signed in, and no password is needed for it.
        let name = read_text(name)?;
        self.change(|task| match name.as_str() {
            "" => {
                task.user = SYSTEM_SID.into();
                task.logon.clear();
            }
            _ => {
                task.user = name;
                task.logon = "InteractiveToken".into();
            }
        })
    }
    fn GetAccountInformation(&self) -> Result<PWSTR> {
        let user = self.read(|task| task.user.clone());
        give_text(&match user.as_str() {
            SYSTEM_SID => String::new(),
            sid if sid.starts_with("S-1-") => ordenes::registry::account(sid),
            _ => user,
        })
    }
}

macro_rules! texts {
    ($($get:ident $set:ident $field:ident;)*) => { $(
        fn $set(&self, text: &PCWSTR) -> Result<()> {
            let text = read_text(text)?;
            self.change(|task| task.actions[0].$field = text)
        }
        fn $get(&self) -> Result<PWSTR> {
            give_text(&self.read(|task| task.actions[0].$field.clone()))
        }
    )* };
}

impl ITask_Impl for Item_Impl {
    texts! {
        GetApplicationName SetApplicationName program;
        GetParameters SetParameters arguments;
        GetWorkingDirectory SetWorkingDirectory folder;
    }
    fn SetPriority(&self, class: u32) -> Result<()> {
        match PRIORITIES.iter().find(|one| one.0 == class) {
            Some((_, _, own)) => self.change(|task| task.settings.priority = *own),
            None => fail(E_INVALIDARG),
        }
    }
    fn GetPriority(&self) -> Result<u32> {
        let own = self.read(|task| task.settings.priority);
        let found = PRIORITIES.iter().find(|one| one.1.contains(&own));
        Ok(found.map_or(0x20, |one| one.0))
    }
    // It has none.
    fn SetTaskFlags(&self, _flags: u32) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn GetTaskFlags(&self) -> Result<u32> {
        fail(E_NOTIMPL)
    }
    fn SetMaxRunTime(&self, limit: u32) -> Result<()> {
        let limit = match limit {
            u32::MAX => 0,
            limit => limit.div_ceil(1000) as i64,
        };
        self.change(|task| task.settings.limit = limit)
    }
    fn GetMaxRunTime(&self) -> Result<u32> {
        Ok(match self.read(|task| task.settings.limit) {
            ..=0 => u32::MAX,
            limit => u32::try_from(limit * 1000).unwrap_or(u32::MAX),
        })
    }
}

impl IPersist_Impl for Item_Impl {
    fn GetClassID(&self) -> Result<GUID> {
        Ok(CLSID_CTask)
    }
}

impl IPersistFile_Impl for Item_Impl {
    fn IsDirty(&self) -> HRESULT {
        if lock(&self.0).is_changed {
            S_OK
        } else {
            S_FALSE
        }
    }
    /// The files are of the scheduler: they are only opened with their name.
    fn Load(&self, _file: &PCWSTR, _mode: STGM) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn Save(&self, file: &PCWSTR, _remember: BOOL) -> Result<()> {
        match file.is_null() {
            true => self.save(None),
            false => fail(E_NOTIMPL),
        }
    }
    fn SaveCompleted(&self, _file: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn GetCurFile(&self) -> Result<PWSTR> {
        let path = self.path()?;
        give_text(&format!(r"C:\Windows\System32\Tasks{path}"))
    }
}
