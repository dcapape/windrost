//! The list of the tasks.

use crate::item::Item;
use crate::*;
use ordenes::tasks::{self, Task};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use windows::Win32::Foundation::ERROR_INVALID_NAME;
use windows::Win32::Foundation::{E_NOINTERFACE, S_OK, SCHED_E_TASK_NOT_V1_COMPAT};
use windows::Win32::Foundation::{ERROR_BAD_NETPATH, ERROR_FILE_EXISTS, ERROR_FILE_NOT_FOUND};

/// What the names end in, as when each task was a file with it.
const ENDING: &str = ".job";

/// The path of the task with that name, which may have it or not.
pub fn path_of(name: &str) -> Result<String> {
    let start = name.len().saturating_sub(ENDING.len());
    let has_ending = name.is_char_boundary(start) && name[start..].eq_ignore_ascii_case(ENDING);
    let name = if has_ending { &name[..start] } else { name };
    match name.is_empty() || name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
        true => Err(error(ERROR_INVALID_NAME.0)),
        false => Ok(format!(r"\{name}")),
    }
}

/// Whether these objects can say all that it does.
fn is_old(task: &Task) -> bool {
    task.actions.len() == 1 && task.triggers.iter().all(trigger::can_be_said)
}

fn load(path: &str) -> Result<Task> {
    let (_, xml) = tasks::get(path).map_err(error)?;
    let task = Task::parse(&xml).map_err(error)?;
    match is_old(&task) {
        true => Ok(task),
        false => fail(SCHED_E_TASK_NOT_V1_COMPAT),
    }
}

#[implement(ITaskScheduler)]
pub struct Scheduler;

impl ITaskScheduler_Impl for Scheduler_Impl {
    fn SetTargetComputer(&self, name: &PCWSTR) -> Result<()> {
        if name.is_null() {
            return Ok(());
        }
        let name = read_text(name)?;
        let name = name.trim_start_matches('\\');
        let own = std::env::var("COMPUTERNAME").unwrap_or_default();
        match name.is_empty() || name.eq_ignore_ascii_case(&own) {
            true => Ok(()),
            // Only those of this one.
            false => Err(error(ERROR_BAD_NETPATH.0)),
        }
    }
    fn GetTargetComputer(&self) -> Result<PWSTR> {
        let own = std::env::var("COMPUTERNAME").unwrap_or_default();
        give_text(&format!(r"\\{own}"))
    }
    fn Enum(&self) -> Result<IEnumWorkItems> {
        let all = tasks::list("\\", false).map_err(error)?;
        let paths = all.into_iter().map(|one| one.path);
        let names = paths
            .filter(|path| load(path).is_ok())
            .map(|path| format!("{}{ENDING}", path.trim_start_matches('\\')));
        Ok(List {
            names: names.collect(),
            at: AtomicUsize::new(0),
        }
        .into())
    }
    fn Activate(&self, name: &PCWSTR, id: *const GUID) -> Result<IUnknown> {
        let path = path_of(&read_text(name)?)?;
        let task = load(&path)?;
        as_asked(item::new(Some(path), task), id)
    }
    fn Delete(&self, name: &PCWSTR) -> Result<()> {
        tasks::delete(&path_of(&read_text(name)?)?).map_err(error)
    }
    fn NewWorkItem(&self, name: &PCWSTR, class: *const GUID, id: *const GUID) -> Result<IUnknown> {
        // SAFETY: the caller guarantees it, if it is there.
        if unsafe { class.as_ref() } != Some(&CLSID_CTask) {
            return fail(CLASS_E_CLASSNOTAVAILABLE);
        }
        let path = path_of(&read_text(name)?)?;
        if tasks::get(&path).is_ok() {
            return Err(error(ERROR_FILE_EXISTS.0));
        }
        as_asked(item::new(Some(path), Task::default()), id)
    }
    fn AddWorkItem(&self, name: &PCWSTR, item: Ref<IScheduledWorkItem>) -> Result<()> {
        let path = path_of(&read_text(name)?)?;
        if tasks::get(&path).is_ok() {
            return Err(error(ERROR_FILE_EXISTS.0));
        }
        let item = item.ok()?.cast::<ITask>()?;
        item.cast_object_ref::<Item>()?.save(Some(path))
    }
    fn IsOfType(&self, name: &PCWSTR, id: *const GUID) -> Result<()> {
        let path = path_of(&read_text(name)?)?;
        if tasks::get(&path).is_err() {
            return Err(error(ERROR_FILE_NOT_FOUND.0));
        }
        // SAFETY: the caller guarantees it, if it is there.
        match unsafe { id.as_ref() } {
            Some(&ITask::IID | &IScheduledWorkItem::IID) => Ok(()),
            _ => fail(S_FALSE),
        }
    }
}

/// With the interface that was asked for, although it is said to be another one.
fn as_asked(item: ITask, id: *const GUID) -> Result<IUnknown> {
    if id.is_null() {
        return fail(E_POINTER);
    }
    let mut found = std::ptr::null_mut();
    // SAFETY: the pointers are valid, and what it leaves already counts whoever receives it.
    unsafe {
        item.query(id, &mut found).ok()?;
        match found.is_null() {
            true => fail(E_NOINTERFACE),
            false => Ok(IUnknown::from_raw(found)),
        }
    }
}

#[implement(IEnumWorkItems)]
struct List {
    names: Vec<String>,
    at: AtomicUsize,
}

impl IEnumWorkItems_Impl for List_Impl {
    fn Next(&self, count: u32, target: *mut *mut PWSTR, fetched: *mut u32) -> HRESULT {
        if target.is_null() || fetched.is_null() && count != 1 {
            return E_POINTER;
        }
        let at = self.at.load(SeqCst).min(self.names.len());
        let left = &self.names[at..];
        let some = &left[..left.len().min(count as usize)];
        let names: Result<Vec<PWSTR>> = some.iter().map(|name| give_text(name)).collect();
        let block = names.and_then(|names| match names.is_empty() {
            true => Ok(std::ptr::null_mut()),
            false => give(&names),
        });
        let block = match block {
            Ok(block) => block,
            Err(error) => return error.code(),
        };
        self.at.store(at + some.len(), SeqCst);
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            target.write(block);
            if !fetched.is_null() {
                fetched.write(some.len() as u32);
            }
        }
        if some.len() == count as usize {
            S_OK
        } else {
            S_FALSE
        }
    }
    fn Skip(&self, count: u32) -> HRESULT {
        let at = self.at.load(SeqCst).saturating_add(count as usize);
        self.at.store(at.min(self.names.len()), SeqCst);
        if at <= self.names.len() {
            S_OK
        } else {
            S_FALSE
        }
    }
    fn Reset(&self) -> Result<()> {
        self.at.store(0, SeqCst);
        Ok(())
    }
    fn Clone(&self) -> Result<IEnumWorkItems> {
        Ok(List {
            names: self.names.clone(),
            at: AtomicUsize::new(self.at.load(SeqCst)),
        }
        .into())
    }
}
