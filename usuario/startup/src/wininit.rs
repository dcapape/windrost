//! `wininit.exe`: turns session 0 on. It opens the programs of the system that are always there,
//! `services.exe` and `lsass.exe`, opens them again if they end, and keeps the time of the shutdowns
//! that are for later (`InitiateSystemShutdown`), which it can also cancel.

#![windows_subsystem = "windows"]

use comun::csr::{self, Timed, base};
use comun::nt::{Status, boot, power};
use comun::privilege;
use startup::native::{self, Opening, Program};
use startup::port::{Request, Server};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

/// Opens one and, if it ends, opens it again.
fn keep(name: &'static str) {
    const AGAIN: Duration = Duration::from_secs(1);
    const FOREVER: u32 = u32::MAX;
    let how = Opening {
        session: 0,
        // Programs wait until it is there again.
        is_critical: false,
        has_console: false,
    };
    loop {
        match Program::open(name, "", how) {
            Ok(program) => {
                program.wait(FOREVER);
                println!("{name}: {:#x}", program.code());
            }
            Err(error) => println!("wininit: {name}: {error}"),
        }
        thread::sleep(AGAIN);
    }
}

// --- Shutdowns with a time ---

struct Pending {
    when: Instant,
    /// Those of `ExitWindowsEx`.
    options: u32,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();

fn pending() -> MutexGuard<'static, Option<Pending>> {
    PENDING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Only who can turn the computer off.
fn may_shut_down(request: &Request) -> Result<(), Status> {
    let may = request.as_client(|| native::has_privilege(privilege::SHUTDOWN));
    match may {
        Ok(true) => Ok(()),
        _ => Err(Status::PRIVILEGE_NOT_HELD),
    }
}

fn start(request: &Request) -> Result<(), Status> {
    const LONGEST: u32 = 10 * 365 * 24 * 60 * 60;
    may_shut_down(request)?;
    let timed: Timed = request.arguments().ok_or(Status::INVALID_PARAMETER)?;
    let message = request
        .text(&timed.message)
        .ok_or(Status::INVALID_PARAMETER)?;
    if timed.seconds > LONGEST || ![power::OFF, power::REBOOT].contains(&timed.action) {
        return Err(Status::INVALID_PARAMETER);
    }
    const RESTARTS: u32 = 2;
    const TURNS_OFF: u32 = 8;
    const FORCES: u32 = 4;
    let options = match timed.action {
        power::REBOOT => RESTARTS,
        _ => TURNS_OFF,
    };
    let options = options | if timed.is_forced != 0 { FORCES } else { 0 };
    let mut pending = pending();
    if pending.is_some() {
        return Err(Status::DEVICE_BUSY);
    }
    let after = Duration::from_secs(timed.seconds.into());
    *pending = Some(Pending {
        when: Instant::now() + after,
        options,
    });
    CHANGED.notify_all();
    drop(pending);
    if timed.seconds > 0 {
        tell(&message, timed.seconds);
    }
    Ok(())
}

fn abort(request: &Request) -> Result<(), Status> {
    may_shut_down(request)?;
    let was = pending().take();
    CHANGED.notify_all();
    // There is nothing to cancel.
    was.map(drop).ok_or(Status::INVALID_DEVICE_STATE)
}

/// Shows whoever uses the computer why it is going to be turned off, until then.
fn tell(message: &str, seconds: u32) {
    const INFORMATION: u32 = 0x40;
    if message.is_empty() {
        return;
    }
    let (text, title) = (message.to_owned(), String::from("windrost"));
    let limit_ms = seconds.saturating_mul(1000);
    thread::spawn(move || {
        if let Err(error) = startup::port::show(&text, &title, INFORMATION, limit_ms) {
            println!("wininit: {error}");
        }
    });
}

/// Waits for the one that there is, and does it.
fn watch() {
    let mut now = pending();
    loop {
        let Some(one) = &*now else {
            now = CHANGED.wait(now).unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        let left = one.when.saturating_duration_since(Instant::now());
        if !left.is_zero() {
            let waited = CHANGED.wait_timeout(now, left);
            now = waited.unwrap_or_else(PoisonError::into_inner).0;
            continue;
        }
        let options = one.options;
        *now = None;
        drop(now);
        if let Err(error) = native::end(options) {
            println!("wininit: {error}");
        }
        now = pending();
    }
}

fn handle(request: Request) {
    let result = match request.number() {
        base::PING => Ok(()),
        base::START_SHUTDOWN => start(&request),
        base::ABORT_SHUTDOWN => abort(&request),
        _ => Err(Status::NOT_SUPPORTED),
    };
    request.finish(result);
}

fn main() {
    native::ignore_console();
    // Before opening them: the kernel no longer does.
    native::say(boot::KEEPS, boot::KEPT_BY_WININIT);
    thread::spawn(|| keep("services.exe"));
    thread::spawn(|| keep("lsass.exe"));
    thread::spawn(watch);
    match Server::new(csr::SHUTDOWN_PORT) {
        Ok(server) => println!("wininit: {}", server.serve(handle, |_| {})),
        Err(error) => println!("wininit: {error}"),
    }
    loop {
        thread::park();
    }
}
