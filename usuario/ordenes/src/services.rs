//! The services, through the functions of `advapi32`: what `sc`, `net`, the services window and
//! the installers use.

use crate::descriptor;
use crate::line::wide;
use comun::access;
use comun::service::{self as wire, NO_CHANGE, right, state};
use std::io::Error;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

/// A Win32 error.
pub type Answer<T = ()> = Result<T, u32>;

type Handle = usize;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ChangeServiceConfig2W(service: Handle, what: u32, data: *const u8) -> i32;
    fn ChangeServiceConfigW(
        service: Handle,
        kind: u32,
        start: u32,
        severity: u32,
        path: *const u16,
        group: *const u16,
        tag: *mut u32,
        dependencies: *const u16,
        account: *const u16,
        password: *const u16,
        display: *const u16,
    ) -> i32;
    fn CloseServiceHandle(handle: Handle) -> i32;
    fn ControlService(service: Handle, code: u32, status: *mut [u32; 7]) -> i32;
    fn CreateServiceW(
        manager: Handle,
        name: *const u16,
        display: *const u16,
        access: u32,
        kind: u32,
        start: u32,
        severity: u32,
        path: *const u16,
        group: *const u16,
        tag: *mut u32,
        dependencies: *const u16,
        account: *const u16,
        password: *const u16,
    ) -> Handle;
    fn DeleteService(service: Handle) -> i32;
    fn EnumDependentServicesW(
        service: Handle,
        state: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
        count: *mut u32,
    ) -> i32;
    fn EnumServicesStatusExW(
        manager: Handle,
        information: u32,
        kind: u32,
        state: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
        count: *mut u32,
        resume: *mut u32,
        group: *const u16,
    ) -> i32;
    fn GetServiceDisplayNameW(
        manager: Handle,
        name: *const u16,
        target: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn GetServiceKeyNameW(
        manager: Handle,
        name: *const u16,
        target: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn OpenSCManagerW(machine: *const u16, database: *const u16, access: u32) -> Handle;
    fn OpenServiceW(manager: Handle, name: *const u16, access: u32) -> Handle;
    fn QueryServiceConfig2W(
        service: Handle,
        what: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn QueryServiceConfigW(service: Handle, target: *mut u8, size: u32, needed: *mut u32) -> i32;
    fn QueryServiceObjectSecurity(
        service: Handle,
        parts: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetServiceObjectSecurity(service: Handle, parts: u32, descriptor: *const u8) -> i32;
    fn QueryServiceStatusEx(
        service: Handle,
        information: u32,
        target: *mut [u32; 9],
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn StartServiceW(service: Handle, count: u32, arguments: *const *const u16) -> i32;
}

fn last_error() -> u32 {
    Error::last_os_error().raw_os_error().unwrap_or(0) as u32
}

fn check(done: i32) -> Answer {
    match done {
        0 => Err(last_error()),
        _ => Ok(()),
    }
}

/// `SERVICE_STATUS_PROCESS`.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Status {
    pub kind: u32,
    pub state: u32,
    pub accepted: u32,
    pub code: u32,
    pub specific: u32,
    pub checkpoint: u32,
    pub hint: u32,
    pub process: u32,
    pub flags: u32,
}

impl From<[u32; 9]> for Status {
    fn from(all: [u32; 9]) -> Self {
        let [
            kind,
            state,
            accepted,
            code,
            specific,
            checkpoint,
            hint,
            process,
            flags,
        ] = all;
        Self {
            kind,
            state,
            accepted,
            code,
            specific,
            checkpoint,
            hint,
            process,
            flags,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub display: String,
    pub status: Status,
}

#[derive(Clone, Default)]
pub struct Configuration {
    pub kind: u32,
    pub start: u32,
    pub severity: u32,
    pub path: String,
    pub group: String,
    pub dependencies: Vec<String>,
    pub account: String,
    pub display: String,
}

/// What is changed, or what it is created with: `None` is what there is, or the usual thing.
#[derive(Default)]
pub struct Change {
    pub kind: Option<u32>,
    pub start: Option<u32>,
    pub severity: Option<u32>,
    pub path: Option<String>,
    pub group: Option<String>,
    pub dependencies: Option<Vec<String>>,
    pub account: Option<String>,
    pub display: Option<String>,
}

/// A text as Windows wants it, or null.
struct Text(Option<Vec<u16>>);

impl Text {
    fn new(text: &Option<String>) -> Self {
        Self(text.as_deref().map(wide))
    }

    fn list(texts: &Option<Vec<String>>) -> Self {
        let join = |texts: &Vec<String>| {
            let all: String = texts.iter().flat_map(|text| [text, "\0"]).collect();
            // An empty one also has its two nulls.
            wide(&format!("{all}\0"))
        };
        Self(texts.as_ref().map(join))
    }

    fn pointer(&self) -> *const u16 {
        self.0.as_ref().map_or(null(), |text| text.as_ptr())
    }
}

/// What happens when it fails: the time after which it starts counting again, in seconds, and what
/// is done each time, with how long it waits, in milliseconds.
#[derive(Clone, Default, PartialEq)]
pub struct Failures {
    pub reset: u32,
    pub message: String,
    pub command: String,
    pub actions: Vec<[u32; 2]>,
}

pub struct Manager(Handle);

impl Drop for Manager {
    fn drop(&mut self) {
        // SAFETY: `open` has opened it.
        unsafe { CloseServiceHandle(self.0) };
    }
}

pub struct Service(Handle);

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: the manager has opened it.
        unsafe { CloseServiceHandle(self.0) };
    }
}

/// Room for structures, aligned for them.
struct Room(Vec<u64>);

impl Room {
    fn new(size: u32) -> Self {
        Self(vec![0; (size as usize).div_ceil(8)])
    }

    fn pointer(&mut self) -> *mut u8 {
        self.0.as_mut_ptr().cast()
    }

    fn size(&self) -> u32 {
        8 * self.0.len() as u32
    }

    fn number(&self, at: usize) -> u32 {
        (self.0[at / 8] >> (8 * (at % 8))) as u32
    }

    /// The text that a pointer of the structure points to.
    ///
    /// # Safety
    /// There is a pointer there, and what it points to ends in a null.
    unsafe fn text(&self, at: usize) -> String {
        let start = self.0[at / 8] as *const u16;
        if start.is_null() {
            return String::new();
        }
        // SAFETY: whoever calls says so.
        unsafe {
            let length = (0..).take_while(|&at| *start.add(at) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(start, length))
        }
    }
}

impl Manager {
    pub fn open(access: u32) -> Answer<Self> {
        // SAFETY: null is this computer and the usual database.
        match unsafe { OpenSCManagerW(null(), null(), access) } {
            0 => Err(last_error()),
            handle => Ok(Self(handle)),
        }
    }

    pub fn service(&self, name: &str, access: u32) -> Answer<Service> {
        // SAFETY: the name ends in a null.
        match unsafe { OpenServiceW(self.0, wide(name).as_ptr(), access) } {
            0 => Err(last_error()),
            handle => Ok(Service(handle)),
        }
    }

    /// `state` is 1 for those that are running, 2 for those that are not, and 3 for all.
    pub fn list(&self, kind: u32, state: u32, group: Option<&str>) -> Answer<Vec<Entry>> {
        const ENTRY: usize = 56;
        const MORE_DATA: u32 = 234;
        let group = group.map(wide);
        let mut room = Room::new(0);
        loop {
            let (mut needed, mut count) = (0, 0);
            // SAFETY: the size is that of the room, and the group ends in a null.
            let done = check(unsafe {
                let group = group.as_ref().map_or(null(), |group| group.as_ptr());
                let (size, target) = (room.size(), room.pointer());
                let (needed, count) = (&mut needed, &mut count);
                EnumServicesStatusExW(
                    self.0,
                    0,
                    kind,
                    state,
                    target,
                    size,
                    needed,
                    count,
                    null_mut(),
                    group,
                )
            });
            match done {
                Ok(()) => return Ok(entries(&room, count, ENTRY)),
                // There may be more by the next time.
                Err(MORE_DATA) => room = Room::new(room.size() + needed + 1024),
                Err(error) => return Err(error),
            }
        }
    }

    pub fn create(&self, name: &str, new: &Change) -> Answer<Service> {
        const EVERYTHING: u32 = 0xF_01FF;
        let texts = Texts::new(new);
        // SAFETY: the texts end in a null.
        let handle = unsafe {
            CreateServiceW(
                self.0,
                wide(name).as_ptr(),
                texts.display.pointer(),
                EVERYTHING,
                new.kind.unwrap_or(wire::kind::OWN),
                new.start.unwrap_or(wire::start::DEMAND),
                new.severity.unwrap_or(1),
                texts.path.pointer(),
                texts.group.pointer(),
                null_mut(),
                texts.dependencies.pointer(),
                texts.account.pointer(),
                null(),
            )
        };
        match handle {
            0 => Err(last_error()),
            handle => Ok(Service(handle)),
        }
    }

    pub fn display_name(&self, name: &str) -> Answer<String> {
        self.other_name(name, GetServiceDisplayNameW)
    }

    pub fn key_name(&self, name: &str) -> Answer<String> {
        self.other_name(name, GetServiceKeyNameW)
    }

    fn other_name(
        &self,
        name: &str,
        get: unsafe extern "system" fn(Handle, *const u16, *mut u16, *mut u32) -> i32,
    ) -> Answer<String> {
        let mut target = [0; 1024];
        let mut size = target.len() as u32;
        // SAFETY: the size is that of the target, and the name ends in a null.
        check(unsafe { get(self.0, wide(name).as_ptr(), target.as_mut_ptr(), &mut size) })?;
        Ok(String::from_utf16_lossy(&target[..size as usize]))
    }
}

/// Those of a list with entries of that size: two texts and the status.
fn entries(room: &Room, count: u32, size: usize) -> Vec<Entry> {
    let one = |at: usize| {
        let start = at * size;
        let numbers = if size == 56 { 9 } else { 7 };
        let mut status = [0; 9];
        for (at, number) in status.iter_mut().take(numbers).enumerate() {
            *number = room.number(start + 16 + 4 * at);
        }
        // SAFETY: `advapi32` has left them there.
        let (name, display) = unsafe { (room.text(start), room.text(start + 8)) };
        Entry {
            name,
            display,
            status: status.into(),
        }
    };
    (0..count as usize).map(one).collect()
}

struct Texts {
    display: Text,
    path: Text,
    group: Text,
    dependencies: Text,
    account: Text,
}

impl Texts {
    fn new(change: &Change) -> Self {
        Self {
            display: Text::new(&change.display),
            path: Text::new(&change.path),
            group: Text::new(&change.group),
            dependencies: Text::list(&change.dependencies),
            account: Text::new(&change.account),
        }
    }
}

fn code(error: std::io::Error) -> u32 {
    error.raw_os_error().unwrap_or(0) as u32
}

impl Service {
    pub fn status(&self) -> Answer<Status> {
        let (mut status, mut needed) = ([0; 9], 0);
        let size = size_of_val(&status) as u32;
        // SAFETY: the size is that of the status.
        check(unsafe { QueryServiceStatusEx(self.0, 0, &mut status, size, &mut needed) })?;
        Ok(status.into())
    }

    /// Calls until it fits.
    fn read(&self, get: impl Fn(*mut u8, u32, *mut u32) -> i32) -> Answer<Room> {
        const INSUFFICIENT_BUFFER: u32 = 122;
        let mut room = Room::new(1024);
        loop {
            let mut needed = 0;
            match check(get(room.pointer(), room.size(), &mut needed)) {
                Ok(()) => return Ok(room),
                Err(INSUFFICIENT_BUFFER) if needed > room.size() => room = Room::new(needed),
                Err(error) => return Err(error),
            }
        }
    }

    pub fn configuration(&self) -> Answer<Configuration> {
        // SAFETY: the size is that of the room.
        let room = self.read(|target, size, needed| unsafe {
            QueryServiceConfigW(self.0, target, size, needed)
        })?;
        // SAFETY: `advapi32` has left the texts there. The list ends in two nulls.
        unsafe {
            let mut dependencies = Vec::new();
            let mut next = room.0[5] as *const u16;
            while !next.is_null() && *next != 0 {
                let length = (0..).take_while(|&at| *next.add(at) != 0).count();
                let one = std::slice::from_raw_parts(next, length);
                dependencies.push(String::from_utf16_lossy(one));
                next = next.add(length + 1);
            }
            Ok(Configuration {
                kind: room.number(0),
                start: room.number(4),
                severity: room.number(8),
                path: room.text(16),
                group: room.text(24),
                dependencies,
                account: room.text(48),
                display: room.text(56),
            })
        }
    }

    fn more(&self, what: u32) -> Answer<Room> {
        // SAFETY: the size is that of the room.
        self.read(|target, size, needed| unsafe {
            QueryServiceConfig2W(self.0, what, target, size, needed)
        })
    }

    pub fn description(&self) -> Answer<String> {
        // SAFETY: that structure is only a pointer to a text.
        Ok(unsafe { self.more(wire::DESCRIPTION)?.text(0) })
    }

    /// One of those that are only a number.
    pub fn number(&self, what: u32) -> Answer<u32> {
        Ok(self.more(what)?.number(0))
    }

    pub fn failures(&self) -> Answer<Failures> {
        let room = self.more(wire::FAILURE_ACTIONS)?;
        let (count, actions) = (room.number(24) as usize, room.0[4] as *const [u32; 2]);
        // SAFETY: `advapi32` has left the texts and the list there.
        unsafe {
            Ok(Failures {
                reset: room.number(0),
                message: room.text(8),
                command: room.text(16),
                actions: match actions.is_null() {
                    true => Vec::new(),
                    false => std::slice::from_raw_parts(actions, count).to_vec(),
                },
            })
        }
    }

    pub fn change(&self, new: &Change) -> Answer {
        let texts = Texts::new(new);
        // SAFETY: the texts end in a null.
        check(unsafe {
            ChangeServiceConfigW(
                self.0,
                new.kind.unwrap_or(NO_CHANGE),
                new.start.unwrap_or(NO_CHANGE),
                new.severity.unwrap_or(NO_CHANGE),
                texts.path.pointer(),
                texts.group.pointer(),
                null_mut(),
                texts.dependencies.pointer(),
                texts.account.pointer(),
                null(),
                texts.display.pointer(),
            )
        })
    }

    /// Who can do what with it, written as text.
    pub fn security(&self, parts: u32) -> Answer<String> {
        // SAFETY: the size is that of the room.
        let mut room = self.read(|target, size, needed| unsafe {
            QueryServiceObjectSecurity(self.0, parts, target, size, needed)
        })?;
        // SAFETY: the room is that big.
        let data = unsafe { std::slice::from_raw_parts(room.pointer(), room.size() as usize) };
        descriptor::to_text(data, parts).map_err(code)
    }

    /// Changes the parts that the text has.
    pub fn set_security(&self, text: &str) -> Answer {
        let data = descriptor::from_text(text).map_err(code)?;
        let present = |at: usize| data[at..at + 4] != [0; 4];
        let control = u16::from_le_bytes([data[2], data[3]]);
        let parts = [
            (present(4), access::OWNER_PART),
            (present(8), access::GROUP_PART),
            (control & access::LIST_PRESENT != 0, access::LIST_PART),
            (control & access::AUDIT_PRESENT != 0, access::AUDIT_PART),
        ];
        let parts = parts.iter().filter(|(is_there, _)| *is_there);
        let parts = parts.fold(0, |all, (_, part)| all | part);
        // SAFETY: the descriptor is whole.
        check(unsafe { SetServiceObjectSecurity(self.0, parts, data.as_ptr()) })
    }

    pub fn set_description(&self, text: &str) -> Answer {
        let text = wide(text);
        let data = text.as_ptr();
        // SAFETY: that structure is only a pointer to a text.
        check(unsafe { ChangeServiceConfig2W(self.0, wire::DESCRIPTION, (&raw const data).cast()) })
    }

    pub fn set_number(&self, what: u32, number: u32) -> Answer {
        // SAFETY: those structures are only a number.
        check(unsafe { ChangeServiceConfig2W(self.0, what, (&raw const number).cast()) })
    }

    /// Those that it needs. Without any, it has all those of its account.
    pub fn set_privileges(&self, names: &[&str]) -> Answer {
        let list: String = names.iter().map(|name| format!("{name}\0")).collect();
        let list = wide(&list);
        let data = list.as_ptr();
        // SAFETY: it is only the list, which ends in two nulls and lasts until the end of the call.
        check(unsafe { ChangeServiceConfig2W(self.0, wire::PRIVILEGES, (&raw const data).cast()) })
    }

    pub fn set_failures(&self, new: &Failures) -> Answer {
        #[repr(C)]
        struct Raw {
            reset: u32,
            message: *const u16,
            command: *const u16,
            count: u32,
            actions: *const [u32; 2],
        }
        let (message, command) = (wide(&new.message), wide(&new.command));
        let data = Raw {
            reset: new.reset,
            message: message.as_ptr(),
            command: command.as_ptr(),
            count: new.actions.len() as u32,
            actions: new.actions.as_ptr(),
        };
        let data = (&raw const data).cast();
        // SAFETY: it is `SERVICE_FAILURE_ACTIONSW`, and all of it lasts until the end of the call.
        check(unsafe { ChangeServiceConfig2W(self.0, wire::FAILURE_ACTIONS, data) })
    }

    pub fn start(&self, arguments: &[String]) -> Answer {
        let arguments: Vec<Vec<u16>> = arguments.iter().map(|one| wide(one)).collect();
        let pointers: Vec<*const u16> = arguments.iter().map(|one| one.as_ptr()).collect();
        // SAFETY: the pointers are to texts that end in a null.
        check(unsafe { StartServiceW(self.0, pointers.len() as u32, pointers.as_ptr()) })
    }

    pub fn control(&self, code: u32) -> Answer {
        let mut status = [0; 7];
        // SAFETY: the pointer is valid during the call.
        check(unsafe { ControlService(self.0, code, &mut status) })
    }

    pub fn delete(&self) -> Answer {
        // SAFETY: the handle is its own.
        check(unsafe { DeleteService(self.0) })
    }

    /// Those that need it, in the order in which they have to be stopped.
    pub fn dependents(&self, state: u32) -> Answer<Vec<Entry>> {
        const ENTRY: usize = 48;
        const MORE_DATA: u32 = 234;
        let mut room = Room::new(0);
        loop {
            let (mut needed, mut count) = (0, 0);
            // SAFETY: the size is that of the room.
            let done = check(unsafe {
                let (size, target) = (room.size(), room.pointer());
                EnumDependentServicesW(self.0, state, target, size, &mut needed, &mut count)
            });
            match done {
                Ok(()) => return Ok(entries(&room, count, ENTRY)),
                Err(MORE_DATA) => room = Room::new(room.size() + needed + 1024),
                Err(error) => return Err(error),
            }
        }
    }

    /// Waits while it is in one of the states that are only for a while, and returns the last one.
    /// `tell` is called every little while.
    pub fn settle(&self, limit: Duration, mut tell: impl FnMut()) -> Answer<Status> {
        const EVERY: Duration = Duration::from_millis(100);
        let start = Instant::now();
        let mut ticks = 0;
        loop {
            let status = self.status()?;
            let is_changing = matches!(
                status.state,
                state::STARTING | state::STOPPING | state::CONTINUING | state::PAUSING
            );
            if !is_changing || start.elapsed() > limit {
                return Ok(status);
            }
            std::thread::sleep(EVERY);
            ticks += 1;
            if ticks % 20 == 0 {
                tell();
            }
        }
    }
}

/// Stops it, and before it those that need it. They all have that time.
pub fn stop(manager: &Manager, name: &str, limit: Duration) -> Answer<Status> {
    let access = right::STOP | right::QUERY_STATUS | right::ENUMERATE_DEPENDENTS;
    let service = manager.service(name, access)?;
    for other in service.dependents(1)? {
        let other = manager.service(&other.name, access)?;
        other.control(wire::STOP)?;
        other.settle(limit, || ())?;
    }
    service.control(wire::STOP)?;
    service.settle(limit, || ())
}
