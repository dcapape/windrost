//! The scheduled tasks: what `services.exe`, which runs them, `schtasks`,
//! `taskschd.dll` and `mstask.dll` share.

pub mod definition;
pub mod time;
pub mod words;
pub mod xml;

use crate::manager::{Answer, Parts, Reader, ask};
use comun::service::operation as what;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};
pub use {definition::Task, xml::Node};

// The errors of the scheduler, which are of COM.
pub const MALFORMED: u32 = 0x8004_131A;
pub const UNEXPECTED: u32 = 0x8004_1316;
pub const NOT_RUNNING: u32 = 0x8004_130B;
pub const ALREADY_RUNNING: u32 = 0x8004_131F;
pub const IS_DISABLED: u32 = 0x8004_1326;
pub const NOT_SUPPORTED: u32 = 0x8007_0032;

/// What the last result says while there is none.
pub const HAS_NOT_RUN: u32 = 0x0004_1303;
pub const IS_RUNNING: u32 = 0x0004_1301;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToLocalFileTime(time: *const u64, local: *mut u64) -> i32;
}

/// Hundreds of nanoseconds from 1601 to 1970.
const EPOCH: u64 = 116_444_736_000_000_000;
const SECOND: u64 = 10_000_000;

/// How many seconds the clock of this place is ahead of the universal one.
pub fn offset() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = since.map_or(0, |since| since.as_secs()) * SECOND + EPOCH;
    let mut local = now;
    // SAFETY: the pointers are valid during the call.
    unsafe { FileTimeToLocalFileTime(&now, &mut local) };
    (local as i64 - now as i64) / SECOND as i64
}

/// The seconds of `time`, as they are here.
pub fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_secs()) as i64 + offset()
}

pub mod state {
    pub const DISABLED: u32 = 1;
    pub const QUEUED: u32 = 2;
    pub const READY: u32 = 3;
    pub const RUNNING: u32 = 4;
}

/// How a task is.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    /// `\Folder\Name`.
    pub path: String,
    pub is_enabled: bool,
    pub state: u32,
    pub last: Option<i64>,
    pub result: u32,
    pub next: Option<i64>,
    pub missed: u32,
}

impl Status {
    pub fn write(&self, parts: Parts) -> Parts {
        let parts = parts.text(&self.path).number(self.is_enabled);
        let parts = parts
            .number(self.state)
            .number(self.last.unwrap_or(0) as u64);
        let parts = parts
            .number(self.result)
            .number(self.next.unwrap_or(0) as u64);
        parts.number(self.missed)
    }

    pub fn read(reader: &mut Reader) -> Answer<Self> {
        Ok(Self {
            path: reader.text()?,
            is_enabled: reader.number()? != 0,
            state: reader.small()?,
            last: Some(reader.number()? as i64).filter(|time| *time != 0),
            result: reader.small()?,
            next: Some(reader.number()? as i64).filter(|time| *time != 0),
            missed: reader.small()?,
        })
    }
}

/// One that is running.
#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub number: u64,
    pub path: String,
    pub program: u32,
    pub action: String,
}

// How a task is registered: `TASK_CREATION`.
pub const VALIDATE: u32 = 1;
pub const CREATE: u32 = 2;
pub const UPDATE: u32 = 4;
pub const DISABLE: u32 = 8;
/// It does not run because of having been registered.
pub const IGNORE_REGISTRATION: u32 = 0x20;

/// With one slash in front and none at the end.
pub fn full_path(path: &str) -> String {
    let parts = path.split(['\\', '/']).filter(|part| !part.is_empty());
    let whole: String = parts.flat_map(|part| ["\\", part]).collect();
    if whole.is_empty() { "\\".into() } else { whole }
}

/// The tasks of a folder, and those of the ones inside if it is asked.
pub fn list(folder: &str, with_inside: bool) -> Answer<Vec<Status>> {
    let found = ask(
        what::TASKS,
        Parts::default().text(folder).number(with_inside),
    )?;
    let mut found = Reader(&found);
    let count = found.number()?;
    (0..count).map(|_| Status::read(&mut found)).collect()
}

/// How it is, and its definition.
pub fn get(path: &str) -> Answer<(Status, String)> {
    let found = ask(what::TASK, Parts::default().text(path))?;
    let mut found = Reader(&found);
    Ok((Status::read(&mut found)?, found.text()?))
}

pub fn register(path: &str, xml: &str, flags: u32) -> Answer {
    let parts = Parts::default().text(path).text(xml).number(flags);
    ask(what::REGISTER_TASK, parts).map(drop)
}

pub fn delete(path: &str) -> Answer {
    ask(what::DELETE_TASK, Parts::default().text(path)).map(drop)
}

/// Returns the number of the instance. It is zero if there is none, because of how it is told to
/// behave when it is already running.
pub fn run(path: &str, arguments: &[String]) -> Answer<u64> {
    let parts = Parts::default().text(path).list(arguments);
    Reader(&ask(what::RUN_TASK, parts)?).number()
}

/// Ends one instance, or all of those of the task if the number is zero.
pub fn end(path: &str, instance: u64) -> Answer {
    ask(what::END_TASK, Parts::default().text(path).number(instance)).map(drop)
}

pub fn enable(path: &str, is_enabled: bool) -> Answer {
    let parts = Parts::default().text(path).number(is_enabled);
    ask(what::ENABLE_TASK, parts).map(drop)
}

pub fn folders(path: &str) -> Answer<Vec<String>> {
    Reader(&ask(what::TASK_FOLDERS, Parts::default().text(path))?).list()
}

/// With those permissions, as text, or with the usual ones if it is empty.
pub fn create_folder(path: &str, security: &str) -> Answer {
    let parts = Parts::default().text(path).text(security);
    ask(what::CREATE_TASK_FOLDER, parts).map(drop)
}

/// The permissions of a task or of a folder, as text (SDDL).
pub fn security(path: &str, is_folder: bool) -> Answer<String> {
    let parts = Parts::default().text(path).number(is_folder);
    Reader(&ask(what::TASK_SECURITY, parts)?).text()
}

/// Changes the parts that the text has. `flags` are those of `register`.
pub fn set_security(path: &str, is_folder: bool, security: &str, flags: u32) -> Answer {
    let parts = Parts::default().text(path).number(is_folder);
    let parts = parts.number(flags).text(security);
    ask(what::SET_TASK_SECURITY, parts).map(drop)
}

pub fn delete_folder(path: &str) -> Answer {
    ask(what::DELETE_TASK_FOLDER, Parts::default().text(path)).map(drop)
}

/// All of those that are running, or only those of a task.
pub fn running(path: &str) -> Answer<Vec<Instance>> {
    let found = ask(what::RUNNING_TASKS, Parts::default().text(path))?;
    let mut found = Reader(&found);
    let count = found.number()?;
    let one = |_| {
        Ok(Instance {
            number: found.number()?,
            path: found.text()?,
            program: found.small()?,
            action: found.text()?,
        })
    };
    (0..count).map(one).collect()
}

/// The identifier of whoever uses this program.
pub fn user_sid() -> &'static str {
    static SID: OnceLock<String> = OnceLock::new();
    SID.get_or_init(|| {
        let output = own_sid();
        output.unwrap_or_else(|| "S-1-5-21-0-0-0-1000".into())
    })
}

fn own_sid() -> Option<String> {
    use std::ffi::c_void;
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertSidToStringSidW(sid: *const c_void, text: *mut *mut u16) -> i32;
        fn GetTokenInformation(
            token: *mut c_void,
            class: u32,
            data: *mut c_void,
            size: u32,
            needed: *mut u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(block: *mut c_void) -> *mut c_void;
    }
    /// `GetCurrentProcessToken`.
    const OWN_TOKEN: *mut c_void = -4_isize as *mut c_void;
    const TOKEN_USER: u32 = 1;
    let (mut data, mut needed) = ([0u64; 16], 0);
    let mut text = std::ptr::null_mut();
    // SAFETY: the size is that of the data, whose first part is a pointer to the identifier. The
    // text ends in a null, and is released.
    unsafe {
        let size = size_of_val(&data) as u32;
        let target = data.as_mut_ptr().cast();
        if GetTokenInformation(OWN_TOKEN, TOKEN_USER, target, size, &mut needed) == 0
            || ConvertSidToStringSidW(data[0] as *const c_void, &mut text) == 0
        {
            return None;
        }
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        let found = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        LocalFree(text.cast());
        Some(found)
    }
}
