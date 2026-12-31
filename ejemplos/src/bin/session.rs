//! Test of what happens when the computer is locked: a window, a service and two tasks have to
//! know it. Somebody has to press a key to unlock it: programs cannot. It creates a service and
//! tasks, so it is only for windrost: it must never be among the ones that are compared with Windows.

use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::SeqCst};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

const FOLDER: &str = r"C:\Users\usuario\session";
const SERVICE: &str = "SessionTest";
const LIMIT: Duration = Duration::from_secs(60);
const LOCKED: usize = 7;
const UNLOCKED: usize = 8;

#[repr(C)]
struct Entry {
    name: *const u16,
    main: Option<unsafe extern "system" fn(u32, *mut *mut u16)>,
}

type Handler = unsafe extern "system" fn(u32, u32, *const [u32; 2], usize) -> u32;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn StartServiceCtrlDispatcherW(table: *const Entry) -> i32;
    fn RegisterServiceCtrlHandlerExW(name: *const u16, handler: Handler, context: usize) -> usize;
    fn SetServiceStatus(service: usize, status: *const [u32; 7]) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        owner: usize,
        menu: usize,
        instance: usize,
        parameter: usize,
    ) -> usize;
    fn DispatchMessageW(message: *const [usize; 6]) -> isize;
    fn LockWorkStation() -> i32;
    fn PeekMessageW(message: *mut [usize; 6], window: usize, from: u32, to: u32, how: u32) -> i32;
}

#[link(name = "wtsapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WTSRegisterSessionNotification(window: usize, flags: u32) -> i32;
    fn WTSUnRegisterSessionNotification(window: usize) -> i32;
    fn WTSQuerySessionInformationW(
        server: usize,
        session: u32,
        kind: u32,
        data: *mut *mut u8,
        size: *mut u32,
    ) -> i32;
    fn WTSFreeMemory(data: *mut u8);
}

static WRONG: AtomicU32 = AtomicU32::new(0);
static STATUS: AtomicUsize = AtomicUsize::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, SeqCst);
        println!("{what}: WRONG, {found:?} and not {expected:?}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn write(name: &str) {
    _ = fs::write(format!(r"{FOLDER}\{name}"), "");
}

fn is_there(name: &str) -> bool {
    let start = Instant::now();
    while start.elapsed() < LIMIT {
        if fs::exists(format!(r"{FOLDER}\{name}")).unwrap_or(false) {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

// --- The service ---

fn say(state: u32) {
    const STOP: u32 = 1;
    const SESSION_CHANGE: u32 = 0x80;
    let status = [0x10, state, STOP | SESSION_CHANGE, 0, 0, 0, 0];
    // SAFETY: the pointer is valid during the call.
    unsafe { SetServiceStatus(STATUS.load(SeqCst), &status) };
}

unsafe extern "system" fn handle(
    code: u32,
    event: u32,
    data: *const [u32; 2],
    context: usize,
) -> u32 {
    match code {
        1 => say(1),
        // SAFETY: with this code there is that structure.
        14 => unsafe {
            let [size, session] = *data;
            write(&format!("service-{event}-{size}-{session}-{context}"));
        },
        4 => {}
        _ => return 120,
    }
    0
}

unsafe extern "system" fn main_of_service(_count: u32, _arguments: *mut *mut u16) {
    // SAFETY: the text lasts as long as the call.
    let status = unsafe { RegisterServiceCtrlHandlerExW(wide(SERVICE).as_ptr(), handle, 5) };
    STATUS.store(status, SeqCst);
    say(4);
}

// --- The test ---

fn run(program: &str, arguments: &[&str]) -> i32 {
    let output = Command::new(program).args(arguments).output();
    output.map_or(-1, |output| {
        if !output.status.success() {
            println!("{}", String::from_utf8_lossy(&output.stdout).trim());
            println!("{}", String::from_utf8_lossy(&output.stderr).trim());
        }
        output.status.code().unwrap_or(-1)
    })
}

/// `WTSINFOEXW`: the state of the session and whether it is locked, which is a zero.
fn state() -> (u32, u32) {
    let (mut data, mut size) = (null_mut(), 0);
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        if WTSQuerySessionInformationW(0, u32::MAX, 25, &mut data, &mut size) == 0 {
            return (99, 99);
        }
        let at = |at: usize| data.add(at).cast::<u32>().read_unaligned();
        let found = (at(12), at(16));
        WTSFreeMemory(data);
        found
    }
}

/// Waits for the window to be told.
fn told(window: usize, what: usize) -> bool {
    let start = Instant::now();
    let mut message = [0; 6];
    while start.elapsed() < LIMIT {
        // SAFETY: the pointers are valid during the calls.
        unsafe {
            while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
                if message[0] == window && message[1] as u32 == 0x2B1 && message[2] == what {
                    return message[3] == 1;
                }
                DispatchMessageW(&message);
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

fn task(name: &str, change: &str, own: &str) {
    let xml = format!(
        "<Task version=\"1.2\"><Triggers><SessionStateChangeTrigger><StateChange>{change}\
         </StateChange></SessionStateChangeTrigger></Triggers><Actions><Exec><Command>{own}\
         </Command><Arguments>note {name}</Arguments></Exec></Actions></Task>"
    );
    let file = format!(r"{FOLDER}\{name}.xml");
    _ = fs::write(&file, xml);
    let made = run("schtasks", &["/create", "/f", "/tn", name, "/xml", &file]);
    check("a task for the session", made, 0);
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    match arguments.first().map(String::as_str) {
        Some("note") => {
            write(&arguments[1]);
            return ExitCode::SUCCESS;
        }
        Some("service") => {
            let name = wide(SERVICE);
            let table = [
                Entry {
                    name: name.as_ptr(),
                    main: Some(main_of_service),
                },
                Entry {
                    name: null(),
                    main: None,
                },
            ];
            // SAFETY: the table lasts as long as the call.
            unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    _ = fs::remove_dir_all(FOLDER);
    fs::create_dir_all(FOLDER).expect("the folder");
    let own = env::current_exe().expect("its path").display().to_string();
    let line = format!("{own} service");
    check(
        "a service",
        run("sc", &["create", SERVICE, "binPath=", &line]),
        0,
    );
    check("it starts", run("net", &["start", SERVICE]), 0);
    task("locked", "SessionLock", &own);
    task("unlocked", "SessionUnlock", &own);
    let (class, title) = (wide("STATIC"), wide("session"));
    // SAFETY: the texts last as long as the calls.
    unsafe {
        let (class, title) = (class.as_ptr(), title.as_ptr());
        let window = CreateWindowExW(0, class, title, 0, 0, 0, 9, 9, 0, 0, 0, 0);
        check(
            "a window listens",
            WTSRegisterSessionNotification(window, 0),
            1,
        );
        check("it is unlocked", state(), (0, 1));
        check("locking", LockWorkStation(), 1);
        check("the window knows it", told(window, LOCKED), true);
        check("and so it says", state(), (0, 0));
        check("the service knows it", is_there("service-7-8-1-5"), true);
        check("the task starts", is_there("locked"), true);
        println!("session: locked");
        check("the window knows again", told(window, UNLOCKED), true);
        check("it is unlocked again", state(), (0, 1));
        check("the service too", is_there("service-8-8-1-5"), true);
        check("the other task starts", is_there("unlocked"), true);
        check(
            "it no longer listens",
            WTSUnRegisterSessionNotification(window),
            1,
        );
    }
    for name in ["locked", "unlocked"] {
        let deleted = run("schtasks", &["/delete", "/f", "/tn", name]);
        check("deleting the task", deleted, 0);
    }
    check("the service stops", run("net", &["stop", SERVICE]), 0);
    check("deleting it", run("sc", &["delete", SERVICE]), 0);
    println!("session: {} wrong", WRONG.load(SeqCst));
    ExitCode::SUCCESS
}
