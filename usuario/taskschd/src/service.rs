//! The folders and the tasks that there are, which `services.exe` has.

use crate::common::*;
use crate::definition::{Definition, State, logon_name};
use crate::lists;
use ordenes::descriptor;
use ordenes::tasks::time::{day_number, parts};
use ordenes::tasks::{
    self, IS_DISABLED, Instance, NOT_RUNNING, Task, VALIDATE, full_path, state, user_sid,
};
use std::env;
use std::hash::{BuildHasher, RandomState};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Foundation::{E_OUTOFMEMORY, SYSTEMTIME};
use windows::Win32::System::Com::CoTaskMemAlloc;

/// The owner, the group and the list of a descriptor.
const ALL_PARTS: u32 = 7;

/// `ERROR_ONLY_IF_CONNECTED`.
const NOT_CONNECTED: u32 = 1251;

#[implement(ITaskService)]
#[derive(Default)]
pub struct Service {
    is_connected: AtomicBool,
}
#[implement(ITaskFolder)]
struct Folder(String);
#[implement(ITaskFolderCollection)]
struct Folders(Vec<String>);
#[implement(IRegisteredTask)]
struct Registered(String);
#[implement(IRegisteredTaskCollection)]
struct AllRegistered(Vec<String>);
#[implement(IRunningTask)]
struct Running(Instance);
#[implement(IRunningTaskCollection)]
struct AllRunning(Vec<Instance>);

dispatch! {
    Service_Impl => ITaskService: [TASK_SERVICE];
    Folder_Impl => ITaskFolder: [TASK_FOLDER];
    Folders_Impl => ITaskFolderCollection: [TASK_FOLDER_COLLECTION];
    Registered_Impl => IRegisteredTask: [REGISTERED_TASK];
    AllRegistered_Impl => IRegisteredTaskCollection: [REGISTERED_TASK_COLLECTION];
    Running_Impl => IRunningTask: [RUNNING_TASK];
    AllRunning_Impl => IRunningTaskCollection: [RUNNING_TASK_COLLECTION];
}

fn environment(name: &str) -> String {
    env::var(name).unwrap_or_default()
}

fn name_of(path: &str) -> BSTR {
    match path.rsplit('\\').next() {
        None | Some("") => "\\".into(),
        Some(name) => name.into(),
    }
}

fn folder(path: String) -> Result<ITaskFolder> {
    answer(tasks::folders(&path))?;
    Ok(Folder(path).into())
}

fn registered(path: &str) -> Result<IRegisteredTask> {
    // The case that it has, and not the one that it is asked with.
    let (status, _) = answer(tasks::get(path))?;
    Ok(Registered(status.path).into())
}

impl Service_Impl {
    fn need(&self) -> Result<()> {
        match self.is_connected.load(Relaxed) {
            true => Ok(()),
            false => Err(error(NOT_CONNECTED)),
        }
    }
}

impl ITaskService_Impl for Service_Impl {
    fn GetFolder(&self, path: &BSTR) -> Result<ITaskFolder> {
        self.need()?;
        folder(full_path(&path.to_string()))
    }
    fn GetRunningTasks(&self, _flags: i32) -> Result<IRunningTaskCollection> {
        self.need()?;
        Ok(AllRunning(answer(tasks::running(""))?).into())
    }
    fn NewTask(&self, _flags: u32) -> Result<ITaskDefinition> {
        self.need()?;
        Ok(Definition(State::new(Task::default())).into())
    }
    /// Only to this computer.
    fn Connect(
        &self,
        server: &VARIANT,
        user: &VARIANT,
        domain: &VARIANT,
        password: &VARIANT,
    ) -> Result<()> {
        leave(domain);
        leave(password);
        let (server, user) = (text_of(server), text_of(user));
        let (server, user) = (server?, user?);
        let own = ["", ".", "localhost", &environment("COMPUTERNAME")];
        if !own.iter().any(|own| own.eq_ignore_ascii_case(&server)) || !user.is_empty() {
            return Err(error(NOT_SUPPORTED));
        }
        self.is_connected.store(true, Relaxed);
        Ok(())
    }
    fn Connected(&self) -> Result<VARIANT_BOOL> {
        Ok(self.is_connected.load(Relaxed).into())
    }
    fn TargetServer(&self) -> Result<BSTR> {
        self.need()?;
        Ok(environment("COMPUTERNAME").into())
    }
    fn ConnectedUser(&self) -> Result<BSTR> {
        self.need()?;
        Ok(environment("USERNAME").into())
    }
    fn ConnectedDomain(&self) -> Result<BSTR> {
        self.need()?;
        Ok(environment("COMPUTERNAME").into())
    }
    fn HighestVersion(&self) -> Result<u32> {
        const VERSION: u32 = 0x0001_0006;
        self.need()?;
        Ok(VERSION)
    }
}

impl Folder_Impl {
    fn join(&self, name: &BSTR) -> String {
        full_path(&format!("{}\\{name}", self.0))
    }

    fn register(
        &self,
        name: &BSTR,
        task: Result<Task>,
        flags: i32,
        (user, logon, descriptor): (&VARIANT, TASK_LOGON_TYPE, &VARIANT),
    ) -> Result<IRegisteredTask> {
        let (user, descriptor) = (text_of(user), text_of(descriptor));
        let (user, descriptor, mut task) = (user?, descriptor?, task?);
        if !descriptor.is_empty() {
            task.security = descriptor;
        }
        if !user.is_empty() {
            let is_group = logon == TASK_LOGON_GROUP;
            (task.user, task.group) = match is_group {
                true => (String::new(), user),
                false => (user, String::new()),
            };
        }
        if logon != TASK_LOGON_NONE {
            task.logon = logon_name(logon)?.into();
        }
        if task.user.is_empty() && task.group.is_empty() {
            task.user = user_sid().into();
            if task.logon.is_empty() {
                task.logon = "InteractiveToken".into();
            }
        }
        let path = if name.is_empty() {
            let number = RandomState::new().hash_one(0);
            self.join(&format!("{{{number:016X}}}").into())
        } else {
            self.join(name)
        };
        let flags = flags as u32;
        answer(tasks::register(&path, &task.write(), flags))?;
        match flags & VALIDATE {
            0 => registered(&path),
            // It went well, and there is nothing to give.
            _ => Err(Error::empty()),
        }
    }
}

/// The parts that are asked for of the permissions of a task or of a folder.
fn security(path: &str, is_folder: bool, wanted: i32) -> Result<BSTR> {
    let text = answer(tasks::security(path, is_folder))?;
    let own = descriptor::from_text(&text)
        .and_then(|whole| descriptor::to_text(&whole, wanted as u32 & ALL_PARTS));
    Ok(own.map_err(Error::from)?.into())
}

impl ITaskFolder_Impl for Folder_Impl {
    fn Name(&self) -> Result<BSTR> {
        Ok(name_of(&self.0))
    }
    fn Path(&self) -> Result<BSTR> {
        Ok(self.0.as_str().into())
    }
    fn GetFolder(&self, path: &BSTR) -> Result<ITaskFolder> {
        folder(self.join(path))
    }
    fn GetFolders(&self, _flags: i32) -> Result<ITaskFolderCollection> {
        let names = answer(tasks::folders(&self.0))?;
        let paths = names.iter().map(|name| self.join(&name.as_str().into()));
        Ok(Folders(paths.collect()).into())
    }
    fn CreateFolder(&self, name: &BSTR, descriptor: &VARIANT) -> Result<ITaskFolder> {
        let path = self.join(name);
        answer(tasks::create_folder(&path, &text_of(descriptor)?))?;
        Ok(Folder(path).into())
    }
    fn DeleteFolder(&self, name: &BSTR, _flags: i32) -> Result<()> {
        answer(tasks::delete_folder(&self.join(name)))
    }
    fn GetTask(&self, path: &BSTR) -> Result<IRegisteredTask> {
        registered(&self.join(path))
    }
    fn GetTasks(&self, flags: i32) -> Result<IRegisteredTaskCollection> {
        let all = answer(tasks::list(&self.0, false))?;
        let is_seen = |path: &str| {
            flags & TASK_ENUM_HIDDEN.0 != 0
                || tasks::get(path)
                    .and_then(|(_, xml)| Task::parse(&xml))
                    .is_ok_and(|task| !task.settings.is_hidden)
        };
        let paths = all
            .into_iter()
            .map(|one| one.path)
            .filter(|path| is_seen(path));
        Ok(AllRegistered(paths.collect()).into())
    }
    fn DeleteTask(&self, name: &BSTR, _flags: i32) -> Result<()> {
        answer(tasks::delete(&self.join(name)))
    }
    fn RegisterTask(
        &self,
        path: &BSTR,
        xml: &BSTR,
        flags: i32,
        user: &VARIANT,
        password: &VARIANT,
        logon: TASK_LOGON_TYPE,
        descriptor: &VARIANT,
    ) -> Result<IRegisteredTask> {
        leave(password);
        let task = answer(Task::parse(&xml.to_string()));
        self.register(path, task, flags, (user, logon, descriptor))
    }
    fn RegisterTaskDefinition(
        &self,
        path: &BSTR,
        definition: Ref<ITaskDefinition>,
        flags: i32,
        user: &VARIANT,
        password: &VARIANT,
        logon: TASK_LOGON_TYPE,
        descriptor: &VARIANT,
    ) -> Result<IRegisteredTask> {
        leave(password);
        let definition = definition
            .ok()
            .and_then(|one| one.cast_object_ref::<Definition>());
        let task = definition.map(|definition| definition.0.whole());
        self.register(path, task, flags, (user, logon, descriptor))
    }
    fn GetSecurityDescriptor(&self, wanted: i32) -> Result<BSTR> {
        security(&self.0, true, wanted)
    }
    fn SetSecurityDescriptor(&self, descriptor: &BSTR, flags: i32) -> Result<()> {
        let text = descriptor.to_string();
        answer(tasks::set_security(&self.0, true, &text, flags as u32))
    }
}

/// A list of the ones with a path.
macro_rules! collection {
    ($own:ident, $trait:ident, $one:ident, $make:expr) => {
        impl $trait for $own {
            fn Count(&self) -> Result<i32> {
                Ok(self.0.len() as i32)
            }
            fn get_Item(&self, index: &VARIANT) -> Result<$one> {
                let names = self.0.iter().map(|path| name_of(path).to_string());
                $make(&self.0[lists::find(index, names)?])
            }
            fn _NewEnum(&self) -> Result<IUnknown> {
                let all = self.0.iter().map(|path| $make(path)?.cast());
                lists::enumerate(all.collect::<Result<_>>()?)
            }
        }
    };
}

collection!(
    Folders_Impl,
    ITaskFolderCollection_Impl,
    ITaskFolder,
    |path: &String| { Ok::<ITaskFolder, Error>(Folder(path.clone()).into()) }
);
collection!(
    AllRegistered_Impl,
    IRegisteredTaskCollection_Impl,
    IRegisteredTask,
    |path: &String| { Ok::<IRegisteredTask, Error>(Registered(path.clone()).into()) }
);

impl IRunningTaskCollection_Impl for AllRunning_Impl {
    fn Count(&self) -> Result<i32> {
        Ok(self.0.len() as i32)
    }
    fn get_Item(&self, index: &VARIANT) -> Result<IRunningTask> {
        let at = lists::find(index, self.0.iter().map(|one| guid_of(one.number)))?;
        Ok(Running(self.0[at].clone()).into())
    }
    fn _NewEnum(&self) -> Result<IUnknown> {
        let all = self
            .0
            .iter()
            .map(|one| IRunningTask::from(Running(one.clone())).cast());
        lists::enumerate(all.collect::<Result<_>>()?)
    }
}

impl Registered_Impl {
    fn status(&self) -> Result<tasks::Status> {
        Ok(answer(tasks::get(&self.0))?.0)
    }

    fn task(&self) -> Result<Task> {
        answer(Task::parse(&answer(tasks::get(&self.0))?.1))
    }
}

fn date_of(system: &SYSTEMTIME) -> i64 {
    let day = day_number(
        system.wYear as i64,
        system.wMonth as i64,
        system.wDay as i64,
    );
    let time = 3600 * system.wHour as i64 + 60 * system.wMinute as i64 + system.wSecond as i64;
    86400 * day + time
}

fn system_of(date: i64) -> SYSTEMTIME {
    let [year, month, day, hour, minute, second] = parts(date).map(|part| part as u16);
    SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDayOfWeek: (date.div_euclid(86400) + 4).rem_euclid(7) as u16,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        wSecond: second,
        wMilliseconds: 0,
    }
}

impl IRegisteredTask_Impl for Registered_Impl {
    fn Name(&self) -> Result<BSTR> {
        Ok(name_of(&self.0))
    }
    fn Path(&self) -> Result<BSTR> {
        Ok(self.0.as_str().into())
    }
    fn State(&self) -> Result<TASK_STATE> {
        Ok(TASK_STATE(self.status()?.state as i32))
    }
    fn Enabled(&self) -> Result<VARIANT_BOOL> {
        Ok(self.status()?.is_enabled.into())
    }
    fn SetEnabled(&self, is_enabled: VARIANT_BOOL) -> Result<()> {
        answer(tasks::enable(&self.0, is_enabled.as_bool()))
    }
    fn Run(&self, parameters: &VARIANT) -> Result<IRunningTask> {
        let arguments = match value(parameters)? {
            Value::Nothing => Vec::new(),
            Value::Text(text) => vec![text],
            Value::Number(number) => vec![number.to_string()],
            Value::List(list) => list,
        };
        let number = match answer(tasks::run(&self.0, &arguments))? {
            0 => return Err(error(tasks::ALREADY_RUNNING)),
            number => number,
        };
        let found = answer(tasks::running(&self.0))?
            .into_iter()
            .find(|one| one.number == number);
        // It may have already ended.
        let found = found.unwrap_or_else(|| Instance {
            number,
            path: self.0.clone(),
            program: 0,
            action: String::new(),
        });
        Ok(Running(found).into())
    }
    fn RunEx(
        &self,
        parameters: &VARIANT,
        _flags: i32,
        _session: i32,
        user: &BSTR,
    ) -> Result<IRunningTask> {
        match user.is_empty() {
            true => self.Run(parameters),
            false => {
                leave(parameters);
                Err(error(NOT_SUPPORTED))
            }
        }
    }
    fn GetInstances(&self, _flags: i32) -> Result<IRunningTaskCollection> {
        Ok(AllRunning(answer(tasks::running(&self.0))?).into())
    }
    fn LastRunTime(&self) -> Result<f64> {
        Ok(ole_date(self.status()?.last))
    }
    fn LastTaskResult(&self) -> Result<i32> {
        Ok(self.status()?.result as i32)
    }
    fn NumberOfMissedRuns(&self) -> Result<i32> {
        Ok(self.status()?.missed as i32)
    }
    fn NextRunTime(&self) -> Result<f64> {
        Ok(ole_date(self.status()?.next))
    }
    fn Definition(&self) -> Result<ITaskDefinition> {
        Ok(Definition(State::new(self.task()?)).into())
    }
    fn Xml(&self) -> Result<BSTR> {
        Ok(answer(tasks::get(&self.0))?.1.into())
    }
    fn GetSecurityDescriptor(&self, wanted: i32) -> Result<BSTR> {
        security(&self.0, false, wanted)
    }
    fn SetSecurityDescriptor(&self, descriptor: &BSTR, flags: i32) -> Result<()> {
        let text = descriptor.to_string();
        answer(tasks::set_security(&self.0, false, &text, flags as u32))
    }
    fn Stop(&self, _flags: i32) -> Result<()> {
        match tasks::end(&self.0, 0) {
            Err(NOT_RUNNING) => Ok(()),
            result => answer(result),
        }
    }
    /// The times between two dates, in a block that the program releases. With a zero count, all of
    /// them up to a limit.
    fn GetRunTimes(
        &self,
        start: *const SYSTEMTIME,
        end: *const SYSTEMTIME,
        count: *mut u32,
        times: *mut *mut SYSTEMTIME,
    ) -> Result<()> {
        const MOST: usize = 1440;
        // SAFETY: the program guarantees the pointers. The block is as big as what goes in it.
        unsafe {
            let (Some(start), Some(end), Some(count), false) = (
                start.as_ref(),
                end.as_ref(),
                count.as_mut(),
                times.is_null(),
            ) else {
                return fail(E_POINTER);
            };
            let most = if *count == 0 {
                MOST
            } else {
                (*count as usize).min(MOST)
            };
            (*count, *times) = (0, std::ptr::null_mut());
            let task = self.task()?;
            if !task.settings.is_enabled {
                return Err(error(IS_DISABLED));
            }
            let (mut after, end) = (date_of(start) - 1, date_of(end));
            let mut found = Vec::new();
            while found.len() < most {
                let next = task
                    .triggers
                    .iter()
                    .filter_map(|one| one.next(None, after))
                    .min();
                let Some(next) = next.filter(|next| *next <= end) else {
                    break;
                };
                found.push(system_of(next));
                after = next;
            }
            if !found.is_empty() {
                let block = CoTaskMemAlloc(size_of_val(&found[..])).cast::<SYSTEMTIME>();
                if block.is_null() {
                    return fail(E_OUTOFMEMORY);
                }
                block.copy_from_nonoverlapping(found.as_ptr(), found.len());
                (*count, *times) = (found.len() as u32, block);
            }
        }
        Ok(())
    }
}

fn guid_of(number: u64) -> String {
    format!("{{00000000-0000-0000-0000-{number:012X}}}")
}

impl Running_Impl {
    fn is_there(&self) -> bool {
        let running = tasks::running(&self.0.path);
        running.is_ok_and(|all| all.iter().any(|one| one.number == self.0.number))
    }
}

impl IRunningTask_Impl for Running_Impl {
    fn Name(&self) -> Result<BSTR> {
        Ok(name_of(&self.0.path))
    }
    fn InstanceGuid(&self) -> Result<BSTR> {
        Ok(guid_of(self.0.number).into())
    }
    fn Path(&self) -> Result<BSTR> {
        Ok(self.0.path.as_str().into())
    }
    fn State(&self) -> Result<TASK_STATE> {
        let state = if self.is_there() {
            state::RUNNING
        } else {
            state::READY
        };
        Ok(TASK_STATE(state as i32))
    }
    fn CurrentAction(&self) -> Result<BSTR> {
        Ok(self.0.action.as_str().into())
    }
    fn Stop(&self) -> Result<()> {
        answer(tasks::end(&self.0.path, self.0.number))
    }
    fn Refresh(&self) -> Result<()> {
        match self.is_there() {
            true => Ok(()),
            false => Err(error(NOT_RUNNING)),
        }
    }
    fn EnginePID(&self) -> Result<u32> {
        Ok(self.0.program)
    }
}
