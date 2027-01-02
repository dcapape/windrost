//! `csrss.exe`: what the programs of a session ask of the system that is not for the kernel. There is
//! one for each session, and programs reach it through `CsrClientCallServer` (see `comun::csr`).
//!
//! Windows and consoles, which the one of Windows NT 3 drew, are in the kernel here, as Windows has had
//! them in `win32k.sys` and `conhost.exe` since. What is left is what Windows still leaves to it: when
//! each program is told that the computer is being turned off, the names of `DefineDosDevice`, and the
//! notices of errors, which are shown by this one because whoever has them may not have windows.

#![windows_subsystem = "windows"]

use comun::csr::{self, Device, HIGHEST_LEVEL, Notice, Order, base};
use comun::nt::{SESSION, Status, integrity};
use ordenes::line::wide;
use startup::native::{self, Owned};
use startup::port::{Request, Server};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
    fn ProcessIdToSessionId(process: u32, session: *mut u32) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn MessageBoxW(owner: *mut c_void, text: *const u16, title: *const u16, style: u32) -> i32;
    fn PostThreadMessageW(thread: u32, message: u32, wparam: usize, lparam: isize) -> i32;
}

type Answer = Result<(), Status>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a program can have. Those of the system have the levels above.
fn set_shutdown(request: &Request) -> Answer {
    let order: Order = request.arguments().ok_or(Status::INVALID_PARAMETER)?;
    if order.level > HIGHEST_LEVEL {
        return Err(Status::INVALID_PARAMETER);
    }
    let process = native::open_process(request.process()).map_err(|_| Status::ACCESS_DENIED)?;
    let done = native::set_shutdown(process.0, [order.level, order.options]);
    done.map_err(|_| Status::ACCESS_DENIED)
}

fn shutdown_of(request: &mut Request) -> Answer {
    let process = native::open_process(request.process()).map_err(|_| Status::ACCESS_DENIED)?;
    let order = native::shutdown_of(process.0).map_err(|_| Status::ACCESS_DENIED)?;
    let [level, options] = order;
    request.set_arguments(&Order { level, options });
    Ok(())
}

/// Only for who can do it on their own.
fn sign_out(request: &Request) -> Answer {
    const SIGN_OUT: u32 = 0;
    let level = request
        .as_client(native::level_of_thread)
        .and_then(|level| level);
    if level.map_err(|_| Status::ACCESS_DENIED)? < integrity::MEDIUM {
        return Err(Status::ACCESS_DENIED);
    }
    native::end(SIGN_OUT).map_err(|_| Status::ACCESS_DENIED)
}

// --- Names of devices ---

/// What a name leads to now. Whoever defines it again hides what there was, which comes back when the
/// new one is removed.
struct Target {
    path: String,
    /// The level of whoever defined it: those below cannot remove it.
    level: u32,
}

struct Defined {
    /// It exists as long as this is open.
    link: Option<Owned>,
    targets: Vec<Target>,
}

static DEVICES: Mutex<Option<HashMap<String, Defined>>> = Mutex::new(None);

impl Defined {
    /// Makes the name lead to the last one.
    fn apply(&mut self, name: &str) -> Answer {
        // Two cannot have the same name.
        self.link = None;
        if let Some(target) = self.targets.last() {
            let link = native::link(name, &target.path);
            // It is of a drive, or of something of the system.
            self.link = Some(link.map_err(|_| Status::OBJECT_NAME_COLLISION)?);
        }
        Ok(())
    }
}

fn define_device(request: &Request) -> Answer {
    const REMOVES: u32 = 2;
    const EXACT: u32 = 4;
    const NOT_THERE: Status = Status::OBJECT_NAME_NOT_FOUND;
    /// What paths start with that is not a folder.
    const TAKEN: [&str; 12] = [
        "GLOBAL",
        "GLOBALROOT",
        "PIPE",
        "MAILSLOT",
        "UNC",
        "NUL",
        "CON",
        "CONIN$",
        "CONOUT$",
        "AUX",
        "PRN",
        "C:",
    ];
    const MOST: usize = 256;
    let device: Device = request.arguments().ok_or(Status::INVALID_PARAMETER)?;
    let name = request
        .text(&device.name)
        .ok_or(Status::INVALID_PARAMETER)?;
    let target = request
        .text(&device.target)
        .ok_or(Status::INVALID_PARAMETER)?;
    let name = name.to_ascii_uppercase();
    if name.is_empty() || name.contains(['\\', '/', '\0']) || TAKEN.contains(&&name[..]) {
        return Err(Status::ACCESS_DENIED);
    }
    let level = request.as_client(native::level_of_thread);
    let level = level
        .and_then(|level| level)
        .map_err(|_| Status::ACCESS_DENIED)?;
    // A letter is like connecting a disk. The other names are those of the devices, which are of
    // everybody.
    let is_letter = matches!(name.as_bytes(), [b'A'..=b'Z', b':']);
    let needed = if is_letter {
        integrity::MEDIUM
    } else {
        integrity::HIGH
    };
    if level < needed {
        return Err(Status::ACCESS_DENIED);
    }
    let mut devices = lock(&DEVICES);
    let devices = devices.get_or_insert_default();
    if device.flags & REMOVES == 0 {
        if target.is_empty() {
            return Err(Status::INVALID_PARAMETER);
        }
        if devices.len() >= MOST && !devices.contains_key(&name) {
            return Err(Status::NO_MEMORY);
        }
        let one = devices.entry(name.clone()).or_insert_with(|| Defined {
            link: None,
            targets: Vec::new(),
        });
        if one.targets.len() >= MOST {
            return Err(Status::NO_MEMORY);
        }
        // Someone with fewer rights does not hide what an administrator has chosen.
        if one.targets.iter().any(|target| target.level > level) {
            return Err(Status::ACCESS_DENIED);
        }
        one.targets.push(Target {
            path: target,
            level,
        });
        let done = one.apply(&name);
        if done.is_err() {
            one.targets.pop();
            _ = one.apply(&name);
        }
        if one.targets.is_empty() {
            devices.remove(&name);
        }
        return done;
    }
    let one = devices.get_mut(&name).ok_or(NOT_THERE)?;
    // Without a path, the last one. Without asking for that one exactly, the first that starts so.
    let found = one.targets.iter().rposition(|one| {
        let start = one.path.get(..target.len());
        let starts = start.is_some_and(|start| start.eq_ignore_ascii_case(&target));
        starts && (device.flags & EXACT == 0 || one.path.len() == target.len())
    });
    let found = found.ok_or(NOT_THERE)?;
    if one.targets[found].level > level {
        return Err(Status::ACCESS_DENIED);
    }
    one.targets.remove(found);
    let done = one.apply(&name);
    if one.targets.is_empty() {
        devices.remove(&name);
    }
    done
}

// --- Notices ---

/// The threads that are showing one, and for which client.
static NOTICES: Mutex<Vec<(u64, u32)>> = Mutex::new(Vec::new());
static WAITING: AtomicU32 = AtomicU32::new(0);

/// Closes one as if nobody had answered it.
fn close(thread: u32) {
    const QUIT: u32 = 0x12;
    // SAFETY: if the thread is not there, it does nothing.
    unsafe { PostThreadMessageW(thread, QUIT, 0, 0) };
}

fn show_notice(mut request: Request) {
    /// Those that one cannot see the desktop behind.
    const MOST: u32 = 16;
    let notice = request.arguments::<Notice>().and_then(|notice| {
        let (text, title) = (request.text(&notice.text)?, request.text(&notice.title)?);
        Some((notice, wide(&text), wide(&title)))
    });
    let Some((mut notice, text, title)) = notice else {
        return request.finish(Err(Status::INVALID_PARAMETER));
    };
    if WAITING.fetch_add(1, SeqCst) >= MOST {
        WAITING.fetch_sub(1, SeqCst);
        return request.finish(Err(Status::NO_MEMORY));
    }
    thread::spawn(move || {
        // SAFETY: it has no requirements.
        let own = unsafe { GetCurrentThreadId() };
        lock(&NOTICES).push((request.client, own));
        let is_shown = move |at: &(u64, u32)| at.1 == own;
        if notice.limit_ms != 0 {
            let limit = Duration::from_millis(notice.limit_ms.into());
            thread::spawn(move || {
                thread::sleep(limit);
                if lock(&NOTICES).iter().any(is_shown) {
                    close(own);
                }
            });
        }
        /// In front of everything, because nobody has asked for it.
        const FOREGROUND: u32 = 0x1_0000;
        const TOPMOST: u32 = 0x4_0000;
        /// Those that say where it goes, which are not for this program.
        const PLACES: u32 = 0x20_0000 | 0x2_0000;
        let style = notice.style & !PLACES | FOREGROUND | TOPMOST;
        // SAFETY: the texts end in a null.
        let chosen =
            unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), style) };
        lock(&NOTICES).retain(|at| !is_shown(at));
        WAITING.fetch_sub(1, SeqCst);
        notice.style = chosen as u32;
        request.set_arguments(&notice);
        request.finish(Ok(()));
    });
}

/// Whoever waited for an answer is not there any more.
fn client_gone(client: u64) {
    for (_, thread) in lock(&NOTICES).iter().filter(|one| one.0 == client) {
        close(*thread);
    }
}

fn handle(mut request: Request) {
    let result = match request.number() {
        base::PING | base::NEW_THREAD => Ok(()),
        base::SET_SHUTDOWN => set_shutdown(&request),
        base::GET_SHUTDOWN => shutdown_of(&mut request),
        base::DEFINE_DEVICE => define_device(&request),
        base::SIGN_OUT => sign_out(&request),
        base::SHOW_NOTICE => return show_notice(request),
        _ => Err(Status::NOT_SUPPORTED),
    };
    request.finish(result);
}

fn session() -> u32 {
    let mut session = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) };
    session
}

fn main() {
    native::ignore_console();
    let port = match session() {
        SESSION => csr::PORT_OF_USER,
        _ => csr::PORT_OF_SERVICES,
    };
    match Server::new(port) {
        Ok(server) => println!("csrss: {}", server.serve(handle, client_gone)),
        Err(error) => println!("csrss: {port}: {error}"),
    }
    // Without its port, nobody could do anything here. Whoever opened it decides.
    std::process::exit(1);
}
