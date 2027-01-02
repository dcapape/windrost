//! Turning on the part of the system that is made of programs. The kernel only opens `smss.exe`,
//! which opens the rest (see `usuario/startup`): `csrss.exe` and `wininit.exe` in session 0, which
//! opens `services.exe` and `lsass.exe`, and `csrss.exe` and `winlogon.exe` in that of whoever uses the
//! computer.

use crate::process::{self, Creation, Process};
use crate::security::Token;
use crate::sync::Mutex;
use crate::{fs, limine, memory, power, println, scheduler, time};
use alloc::format;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::keeper;
use comun::nt::{Status, boot, integrity, power as action};
use core::sync::atomic::{AtomicU32, Ordering::SeqCst};

const MANAGER: &str = r"C:\Windows\System32\smss.exe";

/// What it has said so far, a bit for each one of `boot`.
static SAID: AtomicU32 = AtomicU32::new(0);

fn key() -> usize {
    SAID.as_ptr() as usize
}

static OPEN: Mutex<Option<Arc<Process>>> = Mutex::new(None);

/// Who opens some of those in `keeper::SERVICES`, a bit for each one, so that the kernel does not.
static KEEPER: Mutex<(Weak<Process>, u32)> = Mutex::new((Weak::new(), 0));

/// Opens it. With `is_whole` it opens everything that the computer has when it is turned on; if not,
/// only what any program needs, because whoever turns it on has chosen what to run.
pub fn start(is_whole: bool) -> Result<(), Status> {
    let mut line = format!("\"{MANAGER}\"");
    if !is_whole {
        line += " /programs";
    }
    // There is no page file in the memory, nor without a disk.
    if limine::has(limine::IN_MEMORY) || fs::flush().is_err() {
        line += " /nopaging";
    }
    let line: Vec<u16> = line.encode_utf16().collect();
    let environment: Vec<u16> = process::DEFAULT_ENVIRONMENT.encode_utf16().collect();
    let (new, _) = process::create(Creation {
        path: MANAGER,
        command_line: &line,
        directory: r"C:\Windows\System32",
        environment: &environment,
        // What it opens for whoever uses the computer reads from the keyboard.
        handles: crate::object::HandleTable::with_console(true),
        standard: crate::object::STANDARD,
        suspended: true,
        parent: None,
        flags: 0,
        console: None,
        jobs: Vec::new(),
        token: Token::new(integrity::SYSTEM),
        debugger: None,
        image: None,
        asks: None,
    })?;
    if is_whole {
        // Until `wininit.exe` says so itself.
        *KEEPER.lock() = (Arc::downgrade(&new), boot::KEPT_BY_WININIT);
    }
    *OPEN.lock() = Some(new.clone());
    for thread in scheduler::threads_of(&new) {
        thread.resume();
    }
    Ok(())
}

/// Whether it is `smss.exe`.
pub fn is_manager(process: &Process) -> bool {
    OPEN.lock().as_ref().is_some_and(|one| one.id == process.id)
}

/// Waits until it says one of those things. Returns `false` if it ends before, or takes too long.
pub fn wait(what: u32, limit_ms: Option<u64>) -> bool {
    const LOOK_EVERY_MS: u64 = 500;
    let limit = limit_ms.map(scheduler::deadline);
    let is_said = || SAID.load(SeqCst) & what != 0;
    loop {
        if is_said() {
            return true;
        }
        let open = OPEN.lock().clone();
        let is_late = limit.is_some_and(|limit| scheduler::ticks() >= limit);
        if is_late || open.is_none_or(|one| one.has_ended()) {
            return is_said();
        }
        let until = Some(scheduler::deadline(LOOK_EVERY_MS));
        scheduler::block(scheduler::WaitFor::Key(key()), until, || !is_said());
    }
}

/// What the programs of the system say while the computer is being turned on.
pub fn say(process: &Arc<Process>, what: u32, value: u64) -> Result<(), Status> {
    match what {
        boot::READY | boot::WITHOUT_DESKTOP => {
            SAID.fetch_or(what, SeqCst);
            scheduler::wake(key());
        }
        boot::KEEPS => *KEEPER.lock() = (Arc::downgrade(process), value as u32),
        _ => return Err(Status::INVALID_PARAMETER),
    }
    Ok(())
}

/// Whether one of those in `keeper::SERVICES` is opened by another program, which is there.
pub fn is_kept(which: usize) -> bool {
    let (keeper, kept) = {
        let keeper = KEEPER.lock();
        (keeper.0.upgrade(), keeper.1)
    };
    kept >> which & 1 != 0 && keeper.is_some_and(|keeper| !keeper.has_ended())
}

/// One of those without which the computer cannot go on has ended. It is restarted, as Windows does
/// after its blue screen, but saving the disk. If it fails right after turning on, restarting would
/// do the same again, for ever: it goes on with what is left.
pub fn critical_ended(process: &Process, status: Status) {
    const TOO_SOON: i64 = 60 * 10_000_000;
    if power::is_ending() {
        return;
    }
    println!(
        "*** CRITICAL_PROCESS_DIED: {} ({:#x}) ***",
        process.name, status.0
    );
    if time::uptime() < TOO_SOON {
        println!("Acaba de encenderse: se sigue sin él.");
    } else if let Err(error) = power::order(action::REBOOT, true) {
        println!("No se puede reiniciar: {:#x}", error.0);
    }
}

/// Without `smss.exe`, the page file is the one that the system chooses.
pub fn without_manager(why: Status) {
    println!("smss.exe no se puede abrir: {:#x}", why.0);
    if limine::has(limine::IN_MEMORY) || fs::flush().is_err() {
        return;
    }
    if let Err(error) = memory::swap::create(r"\??\C:\pagefile.sys", 0, 0) {
        println!("Archivo de paginación: no hay ({:#x})", error.0);
    }
    _ = process::start_service(keeper::MANAGER_INDEX);
}
