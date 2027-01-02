//! `smss.exe`, the session manager: the first program, and the only one that the kernel opens. As in
//! Windows, it does what the registry says that has to be done before anything else has a file open,
//! opens the programs of each session and stays to look after them.
//!
//! With `/programs`, somebody has chosen what to run: it only prepares what any program needs.

use comun::keeper::WITHOUT_DESKTOP;
use comun::nt::{SESSION, boot};
use ordenes::registry::{MULTI_SZ, Path, READ, WRITE, multi_texts, units};
use startup::native::{self, Opening, Owned, Program};
use startup::{pages, pending, port};
use std::io::ErrorKind;
use std::time::Duration;
use std::{fs, thread};

const MANAGER: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager";

/// The texts of a list of the registry.
fn list(key: &str, value: &str) -> Option<Vec<String>> {
    let key = Path::parse(key)?.open(READ).ok()?;
    let value = key.value(value).ok()?;
    (value.kind == MULTI_SZ).then(|| multi_texts(&value.data))
}

/// The names for devices that the registry adds to those of the system.
fn name_devices() -> Vec<Owned> {
    let key = Path::parse(&format!(r"{MANAGER}\DOS Devices"));
    let key = key.and_then(|key| key.open(READ).ok());
    let values = key.and_then(|key| key.values().ok()).unwrap_or_default();
    let name = |value: ordenes::registry::Value| {
        let target = ordenes::registry::until_null(&units(&value.data));
        let link = native::link(&value.name, &target);
        link.inspect_err(|error| println!("smss: {}: {error}", value.name))
            .ok()
    };
    values.into_iter().filter_map(name).collect()
}

/// The programs that go before all the others.
fn run_first() {
    for line in list(MANAGER, "BootExecute").unwrap_or_default() {
        let Some(one) = pending::boot(&line) else {
            println!("smss: BootExecute: {line}");
            continue;
        };
        // windrost looks at its disk on its own: it has no `autochk.exe`.
        if !fs::exists(format!(r"C:\Windows\System32\{}", one.program)).unwrap_or(false) {
            continue;
        }
        let run = || {
            std::process::Command::new(&one.program)
                .args(one.arguments.split_whitespace())
                .spawn()
        };
        match native::as_administrator(run) {
            Ok(Ok(mut child)) if !one.is_apart => _ = child.wait(),
            Ok(Ok(_)) => {}
            Ok(Err(error)) | Err(error) => println!("smss: {}: {error}", one.program),
        }
    }
}

/// Moves and deletes what was in use before the restart.
fn move_files() {
    const VALUE: &str = "PendingFileRenameOperations";
    let key = Path::parse(MANAGER).and_then(|key| key.open(READ | WRITE).ok());
    let Some(key) = key else { return };
    let Ok(value) = key.value(VALUE) else { return };
    // Before doing anything: if something goes wrong in the middle, it is not tried for ever.
    if let Err(error) = key.delete_value(VALUE) {
        println!("smss: {VALUE}: {error}");
        return;
    }
    let all = pending::moves(&units(&value.data));
    let act = || {
        for one in &all {
            let result = match &one.to {
                // What is not there any more is already deleted.
                None => match delete(&one.from) {
                    Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                    result => result,
                },
                Some(to) if !one.replaces && fs::symlink_metadata(to).is_ok() => {
                    Err(ErrorKind::AlreadyExists.into())
                }
                Some(to) => fs::rename(&one.from, to),
            };
            if let Err(error) = result {
                println!("smss: {}: {error}", one.from);
            }
        }
    };
    if let Err(error) = native::as_administrator(act) {
        println!("smss: {VALUE}: {error}");
    }
}

fn delete(path: &str) -> std::io::Result<()> {
    match fs::symlink_metadata(path)?.is_dir() {
        true => fs::remove_dir(path),
        false => fs::remove_file(path),
    }
}

fn create_page_files() {
    let place = format!(r"{MANAGER}\Memory Management");
    let all = list(&place, "PagingFiles").unwrap_or_else(|| vec![pages::AUTOMATIC.into()]);
    let mut is_wanted = false;
    for file in all.iter().filter_map(|text| pages::parse(text)) {
        is_wanted = true;
        let create = |smallest, largest| native::create_page_file(&file.path, smallest, largest);
        let Err(error) = create(file.smallest, file.largest) else {
            continue;
        };
        println!("Archivo de paginación {}: {error}", file.path);
        // A size that makes no sense, or that no longer fits, does not leave the system without it.
        if (file.smallest, file.largest) != (0, 0) {
            _ = create(0, 0);
        }
    }
    if !is_wanted {
        // It would take up room for nothing. If it is in use, it cannot be deleted.
        _ = fs::remove_file(r"C:\pagefile.sys");
    }
}

const SYSTEM: Opening = Opening {
    session: 0,
    is_critical: true,
    has_console: false,
};
const OF_USER: Opening = Opening {
    session: SESSION,
    ..SYSTEM
};

/// Opens it, and says so if it is not possible: the rest may still work.
fn open(name: &str, arguments: &str, how: Opening) -> Option<Program> {
    let program = Program::open(name, arguments, how);
    program
        .inspect_err(|error| println!("smss: {name}: {error}"))
        .ok()
}

/// Lets people in, one after another, until the desktop does not work.
fn keep_signing_in() {
    const AGAIN: Duration = Duration::from_secs(2);
    const FOREVER: u32 = u32::MAX;
    let how = Opening {
        is_critical: false,
        has_console: true,
        ..OF_USER
    };
    loop {
        if let Some(logon) = open("winlogon.exe", "", how) {
            logon.wait(FOREVER);
            match logon.code() {
                WITHOUT_DESKTOP => return native::say(boot::WITHOUT_DESKTOP, 0),
                code => println!("winlogon.exe ha terminado: {code:#x}"),
            }
        }
        native::nobody_in();
        thread::sleep(AGAIN);
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| arguments.iter().any(|one| one.eq_ignore_ascii_case(name));
    let is_whole = !has("/programs");
    native::ignore_console();
    // What it opens is like what the kernel opens: what the registry has is added in each one.
    // SAFETY: there is only one thread.
    unsafe { std::env::set_var(comun::nt::FIRST_PROGRAM, "1") };
    let _names = name_devices();
    if !has("/nopaging") {
        move_files();
        create_page_files();
    }
    run_first();
    let of_user = open("csrss.exe", "", OF_USER);
    if of_user.is_some() && !port::wait_for(comun::csr::PORT_OF_USER) {
        println!("smss: csrss.exe does not answer");
    }
    let mut kept: Vec<Program> = of_user.into_iter().collect();
    if is_whole {
        if let Err(error) = native::set_critical(native::THIS_PROCESS) {
            println!("smss: {error}");
        }
        kept.extend(open("csrss.exe", "", SYSTEM));
        kept.extend(open("wininit.exe", "", SYSTEM));
    }
    native::say(boot::READY, 0);
    if is_whole && fs::exists(r"C:\Windows\RustShell\rust-shell.exe").unwrap_or(false) {
        thread::spawn(keep_signing_in);
    }
    // They are critical: if one ends, the kernel already knows what to do. This one only stays.
    while !kept.is_empty() {
        let which = native::first_to_end(&kept.iter().collect::<Vec<_>>());
        if which >= kept.len() {
            break;
        }
        println!("smss: {:#x}", kept.remove(which).code());
    }
    loop {
        thread::park();
    }
}
