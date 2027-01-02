//! `winlogon.exe`: lets someone in and opens the desktop as them, and again each time that they sign
//! out. The kernel opens it above all the others when the computer is turned on. If there is only one
//! account that can sign in and it has no password, it goes in without asking anything. It also shows
//! what there is with Ctrl+Alt+Del (`attention.rs`).
//!
//! It only ends if the desktop closes right after opening and there is no password to go around: what
//! the kernel opens then can do everything.

mod attention;

use comun::keeper::WITHOUT_DESKTOP;
use comun::nt::{Status, power};
use comun::service::{operation, right};
use ordenes::line::{function, wide};
use ordenes::manager::{self, Parts};
use ordenes::services::{self, Manager};
use ordenes::sign_in::{self, Answer, Person, Token, Why};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, PoisonError};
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
        println!("winlogon: services: error {error}");
    }
}

/// A process, whose handle is closed when it is dropped.
struct Process(Handle);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: it belongs to this object.
        unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    /// Waits until it ends. Returns its exit code.
    fn wait(&self) -> u32 {
        const FOREVER: u32 = u32::MAX;
        let mut code = 0;
        // SAFETY: the handle is valid while this object is.
        unsafe {
            WaitForSingleObject(self.0, FOREVER);
            GetExitCodeProcess(self.0, &mut code);
        }
        code
    }
}

/// Opens a program as someone, with its variables.
fn launch(token: &Token, path: &str) -> std::io::Result<Process> {
    const UNICODE: u32 = 0x400;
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
    let (program, mut line, folder) = (wide(path), wide(path), wide(r"C:\"));
    let mut block = null_mut();
    // Whoever reads the serial port wants to know it.
    println!("> {path}");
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
    }
    Ok(Process(created.process))
}

/// Who has signed in, for the thread of Ctrl+Alt+Del.
static WHO: Mutex<Option<(Person, Arc<Token>)>> = Mutex::new(None);

fn who_is_in() -> Option<(Person, Arc<Token>)> {
    WHO.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn note_who(who: Option<(Person, Arc<Token>)>) {
    *WHO.lock().unwrap_or_else(PoisonError::into_inner) = who;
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
        println!("winlogon: {SERVICE}: error {error}");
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
                Err(error) => println!("winlogon: {error}"),
            }
        }
        if people.is_empty() {
            // Going on without knowing who there is would be letting anyone in.
            if !std::mem::replace(&mut is_said, true) {
                println!("winlogon: nobody can sign in");
            }
            std::thread::sleep(AGAIN);
            continue;
        }
        println!("winlogon: who is it?");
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
    std::thread::spawn(attention::watch);
    loop {
        ordenes::language::follow_user();
        let (person, token) = let_in(is_start, &last);
        is_start = false;
        let token = Arc::new(token);
        set_session(token.0);
        note_who(Some((person.clone(), token.clone())));
        if !person.name.eq_ignore_ascii_case(&last) && has_changed {
            change_network();
        }
        has_changed = true;
        println!("winlogon: {}", person.name);
        last = person.name;
        loop {
            let start = Instant::now();
            match launch(&token, DESKTOP).map(|desktop| desktop.wait()) {
                Ok(code) if code == Status::SIGNED_OUT.0 => break,
                // It is opened again, unless it would do the same.
                Ok(_) if start.elapsed() >= TOO_SOON => {}
                result => {
                    if let Err(error) = result {
                        println!("winlogon: {error}");
                    }
                    give_up();
                    break;
                }
            }
        }
        note_who(None);
        set_session(0);
        println!("winlogon: signed out");
    }
}
