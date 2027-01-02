//! `logon.exe`: lets someone in and opens the desktop as them, and again each time that they sign
//! out. The kernel opens it above all the others when the computer is turned on. If there is only one
//! account that can sign in and it has no password, it goes in without asking anything.
//!
//! It only ends if the desktop closes right after opening and there is no password to go around: what
//! the kernel opens then can do everything.

use comun::keeper::WITHOUT_DESKTOP;
use comun::nt::{Status, power};
use comun::service::{operation, right};
use ordenes::line::{function, wide};
use ordenes::manager::{self, Parts};
use ordenes::services::{self, Manager};
use ordenes::sign_in::{self, Answer, Person, Token, Why};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

const DESKTOP: &str = r"C:\Windows\RustShell\rust-shell.exe";

type Handle = *mut c_void;

/// `STARTUPINFOW`.
#[repr(C)]
struct Startup {
    size: u32,
    texts: [usize; 3],
    place: [u32; 7],
    flags: u32,
    show: [u16; 2],
    more: usize,
    handles: [usize; 3],
}

#[repr(C)]
struct Created {
    process: Handle,
    thread: Handle,
    ids: [u32; 2],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: Handle) -> i32;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn CreateProcessAsUserW(
        token: usize,
        program: *const u16,
        line: *mut u16,
        process_security: *const c_void,
        thread_security: *const c_void,
        inherit: i32,
        flags: u32,
        environment: *const u16,
        folder: *const u16,
        startup: *const Startup,
        created: *mut Created,
    ) -> i32;
}

#[link(name = "userenv")]
unsafe extern "system" {
    fn CreateEnvironmentBlock(target: *mut *mut u16, token: usize, inherit: i32) -> i32;
    fn DestroyEnvironmentBlock(block: *mut u16) -> i32;
}

/// Whose the desktop is: the programs of the system that have windows speak its language, and the tasks
/// for when someone comes in start.
fn set_session(token: usize) {
    if let Some(set) = function(c"kernel32.dll", c"MiosSetSession") {
        // SAFETY: it is of that type.
        unsafe {
            let set: unsafe extern "system" fn(u64) -> i32 = std::mem::transmute(set);
            set(token as u64);
        }
    }
    let parts = Parts::default().number(token != 0);
    if let Err(error) = manager::ask(operation::SESSION_OWNER, parts) {
        println!("logon: services: error {error}");
    }
}

/// Opens the desktop and waits until it ends. Returns its exit code.
fn run_desktop(token: &Token) -> std::io::Result<u32> {
    const UNICODE: u32 = 0x400;
    const FOREVER: u32 = u32::MAX;
    let startup = Startup {
        size: size_of::<Startup>() as u32,
        texts: [0; 3],
        place: [0; 7],
        flags: 0,
        show: [0; 2],
        more: 0,
        handles: [0; 3],
    };
    let mut created = Created {
        process: null_mut(),
        thread: null_mut(),
        ids: [0; 2],
    };
    let (program, mut line, folder) = (wide(DESKTOP), wide(DESKTOP), wide(r"C:\"));
    let (mut block, mut code) = (null_mut(), 0);
    // Whoever reads the serial port wants to know it.
    println!("> {DESKTOP}");
    // SAFETY: the texts end in a null, the variables in two, and everything lasts until the end.
    unsafe {
        if CreateEnvironmentBlock(&mut block, token.0, 0) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let is_open = CreateProcessAsUserW(
            token.0,
            program.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            UNICODE,
            block,
            folder.as_ptr(),
            &startup,
            &mut created,
        );
        let error = std::io::Error::last_os_error();
        DestroyEnvironmentBlock(block);
        if is_open == 0 {
            return Err(error);
        }
        CloseHandle(created.thread);
        WaitForSingleObject(created.process, FOREVER);
        GetExitCodeProcess(created.process, &mut code);
        CloseHandle(created.process);
    }
    Ok(code)
}

/// What is connected in other computers, and the passwords with which it was, are of whoever has left.
fn change_network() {
    const SERVICE: &str = "LanmanWorkstation";
    const LIMIT: Duration = Duration::from_secs(30);
    const NOT_RUNNING: u32 = 1062;
    let change = || {
        let manager = Manager::open(right::CONNECT)?;
        match services::stop(&manager, SERVICE, LIMIT) {
            // It starts on its own when someone needs it.
            Err(NOT_RUNNING) => return Ok(()),
            stopped => stopped?,
        };
        manager.service(SERVICE, right::START)?.start(&[])
    };
    if let Err(error) = change() {
        println!("logon: {SERVICE}: error {error}");
    }
}

/// The only one that can sign in, if it does not need a password.
fn only_one(people: &[Person]) -> Option<&Person> {
    match people {
        [one] if !one.has_password => Some(one),
        _ => None,
    }
}

/// Someone who has signed in.
fn let_in(is_start: bool, last: &str) -> (Person, Token) {
    const AGAIN: Duration = Duration::from_secs(2);
    let mut is_said = false;
    loop {
        let people = sign_in::people();
        if let Some(one) = only_one(&people).filter(|_| is_start) {
            match sign_in::sign_in(&one.name, "") {
                Ok(token) => return (one.clone(), token),
                Err(error) => println!("logon: {error}"),
            }
        }
        if people.is_empty() {
            // Going on without knowing who there is would be letting anyone in.
            if !std::mem::replace(&mut is_said, true) {
                println!("logon: nobody can sign in");
            }
            std::thread::sleep(AGAIN);
            continue;
        }
        println!("logon: who is it?");
        match sign_in::ask(Why::Start, people, last) {
            Some(Answer::Signed(person, token)) => return (person, token),
            Some(Answer::TurnOff) => sign_in::turn(power::OFF),
            Some(Answer::Restart) => sign_in::turn(power::REBOOT),
            Some(Answer::Cancelled | Answer::Left) => {}
            None => std::thread::sleep(AGAIN),
        }
    }
}

/// The desktop does not work. Whoever has signed in goes out, unless anyone could come in as the
/// only one that there is.
fn give_up() {
    if only_one(&sign_in::people()).is_some() {
        std::process::exit(WITHOUT_DESKTOP as i32);
    }
    sign_in::sign_out();
}

fn main() {
    const TOO_SOON: Duration = Duration::from_secs(10);
    let (mut is_start, mut last, mut has_changed) = (true, String::new(), false);
    loop {
        ordenes::language::follow_user();
        let (person, token) = let_in(is_start, &last);
        is_start = false;
        set_session(token.0);
        if !person.name.eq_ignore_ascii_case(&last) && has_changed {
            change_network();
        }
        has_changed = true;
        println!("logon: {}", person.name);
        last = person.name;
        loop {
            let start = Instant::now();
            match run_desktop(&token) {
                Ok(code) if code == Status::SIGNED_OUT.0 => break,
                // It is opened again, unless it would do the same.
                Ok(_) if start.elapsed() >= TOO_SOON => {}
                result => {
                    if let Err(error) = result {
                        println!("logon: {error}");
                    }
                    give_up();
                    break;
                }
            }
        }
        set_session(0);
        println!("logon: signed out");
    }
}
