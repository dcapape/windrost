//! `services.exe`: the service manager, and the task scheduler. The kernel opens it when it turns
//! on, or the first time that a program asks for it, above all the others: they can only ask it for
//! things, and who can change something is said by each service. What `advapi32` does is in
//! `usuario/kernel32/src/services.rs`.

#![windows_subsystem = "windows"]

mod audit;
mod built_in;
mod devices;
mod drivers;
mod ending;
mod events;
mod manager;
mod names;
mod native;
mod session;
mod store;
mod superfetch;
mod task_rights;
mod tasks;

use comun::access;
use comun::nt::integrity;
use comun::service::{operation as what, right};
use ordenes::line::function;
use ordenes::manager::{Answer, Parts, Reader};
use ordenes::who::Who;
use std::ffi::c_void;
use std::thread;

const ACCESS_DENIED: u32 = 5;
const NOT_SUPPORTED: u32 = 50;
const INVALID_PARAMETER: u32 = 87;

/// Who asks.
struct Client {
    process: usize,
    level: u32,
    who: Who,
    /// The path of its program.
    program: String,
}

impl Client {
    fn need_administrator(&self) -> Answer {
        match self.level >= integrity::HIGH {
            true => Ok(()),
            false => Err(ACCESS_DENIED),
        }
    }
}

fn attend(client: &Client, request: &mut Reader) -> Answer<Parts> {
    let operation = request.number()?;
    let nothing = |()| Parts::default();
    match operation {
        what::LIST => return manager::list(&client.who, request),
        what::NEXT => {
            let (number, result) = (request.number()?, request.small()?);
            return manager::next(native::id_of(client.process), number, result);
        }
        what::LOCK_SESSION => {
            return session::lock(request.number()? != 0).map(nothing);
        }
        what::SESSION_WINDOW => {
            session::listen(request.number()? as usize, request.number()? != 0);
            return Ok(Parts::default());
        }
        what::SESSION_OWNER => {
            if client.level < integrity::SYSTEM {
                return Err(ACCESS_DENIED);
            }
            tasks::owner_changed(request.number()? != 0);
            return Ok(Parts::default());
        }
        what::SESSION_STATE => {
            let (is_locked, is_disconnected) = session::is_locked();
            return Ok(Parts::default().number(is_locked).number(is_disconnected));
        }
        _ => {}
    }
    if (what::TASKS..=what::SET_TASK_SECURITY).contains(&operation) {
        return tasks::attend(&client.who, operation, request);
    }
    if (what::CHANNELS..=what::WAIT_EVENTS).contains(&operation) {
        let process = native::id_of(client.process);
        return events::attend(client, process, operation, request);
    }
    let name = request.text()?;
    // What each thing needs, of who can use that service.
    let need = |right| manager::need(&name, &client.who, right);
    match operation {
        what::OPEN => return manager::own_name(&name, &client.who),
        what::DISPLAY_NAME => return manager::display_name(&name),
        what::KEY_NAME => return manager::key_name(&name),
        what::STATUS => need(right::QUERY_STATUS)?,
        what::CONFIGURATION | what::MORE => need(right::QUERY_CONFIG)?,
        what::DEPENDENTS => need(right::ENUMERATE_DEPENDENTS)?,
        what::SECURITY => need(right::READ_CONTROL)?,
        what::START => need(right::START)?,
        what::CHANGE | what::CHANGE_MORE => need(right::CHANGE_CONFIG)?,
        what::DELETE => need(right::DELETE)?,
        // It has its own program.
        what::REPORT => {}
        what::CONTROL | what::SET_SECURITY => {}
        _ => client.need_administrator()?,
    }
    match operation {
        what::STATUS => return manager::status(&name),
        what::CONFIGURATION => return manager::configuration(&name),
        what::MORE => return manager::more(&name, request.small()?),
        what::DEPENDENTS => return manager::dependents(&name, request.small()?),
        what::SECURITY => return manager::security(&name),
        what::REPORT => {
            let program = native::id_of(client.process);
            manager::report(program, &name, request.take()?)
        }
        what::CONTROL => {
            let code = request.small()?;
            need(right::of_order(code).ok_or(INVALID_PARAMETER)?)?;
            manager::control(&name, code)
        }
        what::SET_SECURITY => {
            let parts = request.small()?;
            if parts & access::LIST_PART != 0 {
                need(right::WRITE_DAC)?;
            }
            if parts & (access::OWNER_PART | access::GROUP_PART) != 0 {
                need(right::WRITE_OWNER)?;
            }
            manager::set_security(&name, &client.who, parts, request.take()?)
        }
        what::CREATE => manager::create(&name, request),
        what::DELETE => manager::delete(&name),
        what::START => {
            let count = request.number()?;
            let arguments: Answer<Vec<String>> = (0..count).map(|_| request.text()).collect();
            manager::start(&name, &arguments?)
        }
        what::CHANGE => manager::change(&name, request),
        what::CHANGE_MORE => manager::change_more(&name, request.small()?, request),
        what::AUDIT_POLICY => {
            let parts = Parts::default();
            return Ok(audit::policy()
                .iter()
                .fold(parts, |all, bits| all.number(*bits)));
        }
        what::SET_AUDIT_POLICY => {
            let mut new = comun::audit::Policy::default();
            for bits in &mut new {
                *bits = request.small()?;
            }
            audit::set_policy(new, client.level, native::id_of(client.process))
        }
        _ => Err(NOT_SUPPORTED),
    }
    .map(nothing)
}

type Give = unsafe extern "system" fn(*mut c_void, *const u8, usize);
type Serve =
    unsafe extern "system" fn(usize, u32, *const u16, *const u8, usize, Give, *mut c_void) -> u32;

/// What `kernel32.dll` calls with each request, each one in its own thread.
unsafe extern "system" fn serve(
    process: usize,
    level: u32,
    path: *const u16,
    request: *const u8,
    size: usize,
    give: Give,
    target: *mut c_void,
) -> u32 {
    // SAFETY: it is what `kernel32.dll` gives, and it lasts until this returns.
    let (request, program) = unsafe {
        let length = (0..).take_while(|&at| *path.add(at) != 0).count();
        let path = std::slice::from_raw_parts(path, length);
        let request = std::slice::from_raw_parts(request, size);
        (request, String::from_utf16_lossy(path))
    };
    let client = Client {
        process,
        level,
        who: Who::of_process(process, level),
        program,
    };
    // SAFETY: the same.
    unsafe { reply(attend(&client, &mut Reader(request)), give, target) }
}

/// # Safety
///
/// `give` and `target` are those of `kernel32.dll`.
unsafe fn reply(answer: Answer<Parts>, give: Give, target: *mut c_void) -> u32 {
    match answer {
        Ok(Parts(answer)) => {
            // SAFETY: the caller guarantees it.
            unsafe { give(target, answer.as_ptr(), answer.len()) };
            0
        }
        Err(error) => error,
    }
}

/// Says of which kind each network is, as the network list service does in Windows.
fn watch_networks() {
    if let Some(watch) = function(c"iphlpapi.dll", c"MiosWatchNetworks") {
        // SAFETY: it is of that type.
        unsafe { std::mem::transmute::<*const c_void, extern "system" fn()>(watch)() };
    }
}

fn main() {
    let Some(start) = function(c"kernel32.dll", c"MiosServeServices") else {
        return;
    };
    // The kernel asks here for what the drivers want: it goes before any of them.
    thread::spawn(drivers::serve);
    thread::spawn(audit::serve);
    thread::spawn(events::started);
    thread::spawn(devices::watch);
    thread::spawn(ending::watch);
    thread::spawn(manager::start_automatic);
    thread::spawn(tasks::watch);
    thread::spawn(tasks::listen);
    thread::spawn(session::watch);
    thread::spawn(names::serve);
    thread::spawn(superfetch::watch);
    thread::spawn(watch_networks);
    // SAFETY: it is of that type. It only returns if this is not the one that the kernel has opened.
    unsafe { std::mem::transmute::<*const c_void, extern "system" fn(Serve)>(start)(serve) };
}
