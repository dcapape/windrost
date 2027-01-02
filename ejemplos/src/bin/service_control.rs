//! Test of the services: creating them, starting and stopping them, what they need and what happens
//! when they fail. It writes in the registry, so it is only for windrost: it must never be among the
//! ones that are compared with Windows.
//!
//! The services that it creates are also this program, with other arguments.

#[path = "../limited.rs"]
mod limited;

use ordenes::registry::{Path, READ, WRITE, multi_data, text_data};
use ordenes::services::{Change, Entry, Failures, Manager, Service, stop};
use std::ffi::c_void;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode, Output};
use std::ptr::null;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

const STOPPED: u32 = 1;
const STOPPING: u32 = 3;
const RUNNING: u32 = 4;
const PAUSED: u32 = 7;
const LIMIT: Duration = Duration::from_secs(60);
/// Where the services write.
const FOLDER: &str = r"C:\Users\usuario\service-control";

type Main = unsafe extern "system" fn(u32, *const *const u16);

#[repr(C)]
struct Entrance {
    name: *const u16,
    main: Option<Main>,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetTokenInformation(
        token: usize,
        class: u32,
        data: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn OpenProcessToken(process: usize, access: u32, token: *mut usize) -> i32;
    fn RegisterServiceCtrlHandlerExW(
        name: *const u16,
        handler: unsafe extern "system" fn(u32, u32, usize, usize) -> u32,
        context: usize,
    ) -> usize;
    fn SetServiceStatus(service: usize, status: *const [u32; 7]) -> i32;
    fn StartServiceCtrlDispatcherW(table: *const Entrance) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The integrity level of this program.
fn level() -> u32 {
    let (mut token, mut data, mut needed) = (0, [0u64; 8], 0);
    // SAFETY: the pointers are valid during the calls. The number is the last thing that there is.
    unsafe {
        OpenProcessToken(usize::MAX, 8, &mut token);
        GetTokenInformation(token, 25, data.as_mut_ptr().cast(), 64, &mut needed);
        *data.as_ptr().cast::<u32>().add(needed as usize / 4 - 1)
    }
}

// --- The services ---

/// One for each service that this program can have at once.
static HANDLES: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static STATES: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
static CHANGED: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

fn note(name: &str, text: &str) {
    let path = format!(r"{FOLDER}\{name}.txt");
    let old = fs::read_to_string(&path).unwrap_or_default();
    // Whoever looks for it says that it is missing.
    let _ = fs::write(path, format!("{old}{text}\n"));
}

fn tell(which: usize, state: u32) {
    const ACCEPTS: u32 = 7;
    let accepts = if state == RUNNING || state == PAUSED {
        ACCEPTS
    } else {
        0
    };
    let status = [0x10, state, accepts, 0, 0, 0, 3000];
    // SAFETY: the pointer is valid during the call.
    unsafe { SetServiceStatus(HANDLES[which].load(Relaxed), &status) };
}

unsafe extern "system" fn handle(code: u32, _: u32, _: usize, which: usize) -> u32 {
    let new = match code {
        1 | 5 => STOPPING,
        2 => PAUSED,
        3 => RUNNING,
        4 => return 0,
        200 => {
            note("codes", "200");
            return 0;
        }
        _ => return 120,
    };
    STATES[which].store(new, Relaxed);
    tell(which, new);
    drop(CHANGED.0.lock());
    CHANGED.1.notify_all();
    0
}

unsafe fn serve(which: usize, count: u32, arguments: *const *const u16) {
    let arguments: Vec<String> = (0..count as usize)
        .map(|at| {
            // SAFETY: they are those that the system gives.
            unsafe {
                let text = *arguments.add(at);
                let length = (0..).take_while(|&at| *text.add(at) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
            }
        })
        .collect();
    let name = wide(&arguments[0]);
    // SAFETY: the name ends in a null.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), handle, which) };
    HANDLES[which].store(handle, Relaxed);
    tell(which, 2);
    note(
        &arguments[0],
        &format!("{:#x} {}", level(), arguments[1..].join(",")),
    );
    if env::args().nth(1).as_deref() == Some("weak") {
        // It fails the first time, and the second one it does not.
        let path = PathBuf::from(format!(r"{FOLDER}\failed"));
        if !path.exists() {
            let _ = fs::write(path, "");
            tell(which, RUNNING);
            thread::sleep(Duration::from_millis(300));
            std::process::exit(9);
        }
    }
    tell(which, RUNNING);
    let mut guard = CHANGED.0.lock().unwrap();
    while STATES[which].load(Relaxed) != STOPPING {
        guard = CHANGED.1.wait(guard).unwrap();
    }
    drop(guard);
    // The one who asks has to wait for a while.
    thread::sleep(Duration::from_millis(200));
    note(&arguments[0], "stopped");
    tell(which, STOPPED);
}

unsafe extern "system" fn first(count: u32, arguments: *const *const u16) {
    // SAFETY: they are those that the system gives.
    unsafe { serve(0, count, arguments) }
}

unsafe extern "system" fn second(count: u32, arguments: *const *const u16) {
    // SAFETY: the same.
    unsafe { serve(1, count, arguments) }
}

fn be_service() -> i32 {
    let names = ["mi-os-shared-1", "mi-os-shared-2"].map(wide);
    let entrance = |at: usize, main: Main| Entrance {
        name: names[at].as_ptr(),
        main: Some(main),
    };
    let end = Entrance {
        name: null(),
        main: None,
    };
    let table = [entrance(0, first), entrance(1, second), end];
    // SAFETY: the table ends in an empty entry.
    match unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } {
        0 => std::io::Error::last_os_error().raw_os_error().unwrap_or(-1),
        _ => 0,
    }
}

// --- The test ---

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, Relaxed);
        println!("WRONG: {what}: {found:?}, and not {expected:?}");
    }
}

fn check_text(what: &str, output: &Output, expected: &[&str], code: i32) {
    let text = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);
    let missing: Vec<_> = expected
        .iter()
        .filter(|one| !text.contains(**one))
        .collect();
    if missing.is_empty() && output.status.code() == Some(code) {
        println!("{what}: ok");
        return;
    }
    WRONG.fetch_add(1, Relaxed);
    let code = output.status.code();
    println!("WRONG: {what}: it lacks {missing:?}, code {code:?}:\n{text}");
}

fn error<T>(result: Result<T, u32>) -> u32 {
    result.err().unwrap_or(0)
}

fn line(mode: &str) -> String {
    format!("\"{}\" {mode}", env::current_exe().unwrap().display())
}

fn new(mode: &str) -> Change {
    Change {
        path: Some(line(mode)),
        ..Change::default()
    }
}

/// Waits until it is like that.
fn wait_for(service: &Service, state: u32) -> u32 {
    let start = Instant::now();
    loop {
        let now = service.status().map_or(0, |status| status.state);
        if now == state || start.elapsed() > LIMIT {
            return now;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn noted(name: &str) -> String {
    let text = fs::read_to_string(format!(r"{FOLDER}\{name}.txt")).unwrap_or_default();
    text.lines().collect::<Vec<_>>().join("|")
}

fn run(order: &str, arguments: &[&str]) -> Output {
    Command::new(order).args(arguments).output().unwrap()
}

const EVERYTHING: u32 = 0xF_01FF;
const ALL_MANAGER: u32 = 0xF_003F;

fn one_service(manager: &Manager) {
    let name = "mi-os-one";
    let service = manager.create(name, &new("own"));
    let Ok(service) = service else {
        check("creating it", error(service), 0);
        return;
    };
    let status = service.status().unwrap();
    check("a new one", (status.state, status.code), (STOPPED, 1077));
    check(
        "the same name",
        error(manager.create("MI-OS-One", &new("own"))),
        1073,
    );
    let words = ["a b".to_owned(), "c".to_owned()];
    check("starting it", error(service.start(&words)), 0);
    check("it runs", wait_for(&service, RUNNING), RUNNING);
    check(
        "its level and what it is told",
        noted(name),
        "0x3000 a b,c".into(),
    );
    check("starting it again", error(service.start(&[])), 1056);
    check(
        "it has a program",
        service.status().unwrap().process != 0,
        true,
    );
    check("asking it", error(service.control(4)), 0);
    check("a code of its own", error(service.control(200)), 0);
    check("which arrives", noted("codes"), "200".into());
    check(
        "one that it does not know",
        error(service.control(201)),
        120,
    );
    check(
        "one that it does not accept",
        error(service.control(6)),
        1052,
    );
    check("pausing it", error(service.control(2)), 0);
    check("it is paused", wait_for(&service, PAUSED), PAUSED);
    check("continuing", error(service.control(3)), 0);
    check("it runs again", wait_for(&service, RUNNING), RUNNING);
    check("deleting it while it runs", error(service.delete()), 0);
    check("and again", error(service.delete()), 1072);
    check("stopping it", error(service.control(1)), 0);
    check("while it stops", error(service.control(1)), 1061);
    let start = Instant::now();
    while manager.service(name, 4).is_ok() && start.elapsed() < LIMIT {
        thread::sleep(Duration::from_millis(50));
    }
    check(
        "then it is not there",
        error(manager.service(name, 4)),
        1060,
    );
    check(
        "and it has stopped well",
        noted(name).ends_with("|stopped"),
        true,
    );
}

fn what_it_keeps(manager: &Manager) {
    let name = "mi-os-kept";
    let change = Change {
        start: Some(2),
        severity: Some(0),
        path: Some(line("own")),
        group: Some("mi-os-group".into()),
        dependencies: Some(vec!["RpcSs".into(), "+mi-os-others".into()]),
        account: Some(r"NT AUTHORITY\LocalService".into()),
        display: Some("A service with áccents".into()),
        kind: Some(0x10),
    };
    let service = manager.create(name, &change).unwrap();
    check(
        "its description",
        error(service.set_description("What it does")),
        0,
    );
    let failures = Failures {
        reset: 60,
        message: String::new(),
        command: "cmd /c rem".into(),
        actions: vec![[1, 100], [3, 200], [0, 0]],
    };
    check("when it fails", error(service.set_failures(&failures)), 0);
    check("starting it later", error(service.set_number(3, 1)), 0);
    let found = service.configuration().unwrap();
    check(
        "its numbers",
        (found.kind, found.start, found.severity),
        (0x10, 2, 0),
    );
    check("its path", found.path, line("own"));
    check("its group", found.group, "mi-os-group".into());
    check(
        "what it needs",
        found.dependencies,
        change.dependencies.unwrap(),
    );
    check(
        "its account",
        found.account,
        r"NT AUTHORITY\LocalService".into(),
    );
    check(
        "its other name",
        found.display,
        "A service with áccents".into(),
    );
    check(
        "the description",
        service.description().unwrap(),
        "What it does".into(),
    );
    check("the actions", service.failures().unwrap() == failures, true);
    check("later", service.number(3).unwrap(), 1);
    check(
        "from one name to the other",
        manager.key_name("a service with ÁCCENTS"),
        Ok(name.into()),
    );
    let list = manager.list(0x30, 3, None).unwrap();
    let is_there = |list: &[Entry]| list.iter().any(|one| one.name == name);
    check("it is in the list", is_there(&list), true);
    check(
        "not among those that run",
        is_there(&manager.list(0x30, 1, None).unwrap()),
        false,
    );
    let group = manager.list(0x30, 3, Some("mi-os-group")).unwrap();
    check(
        "it is the only one of its group",
        (group.len(), is_there(&group)),
        (1, true),
    );
    let in_registry = run(
        "reg",
        &[
            "query",
            r"HKLM\SYSTEM\CurrentControlSet\Services\mi-os-kept",
        ],
    );
    let expected = [
        "ImagePath",
        "REG_EXPAND_SZ",
        "DelayedAutostart",
        "FailureActions",
        "DependOnGroup",
    ];
    check_text("and in the registry", &in_registry, &expected, 0);
    check("starting it", error(service.start(&[])), 0);
    check("it runs", wait_for(&service, RUNNING), RUNNING);
    check("with fewer rights", noted(name), "0x2000 ".into());
    check("it is stopped", error(stop(manager, name, LIMIT)), 0);
    let disabled = Change {
        start: Some(4),
        ..Change::default()
    };
    check("disabling it", error(service.change(&disabled)), 0);
    check("it does not start", error(service.start(&[])), 1058);
    check(
        "the rest is the same",
        service.configuration().unwrap().path,
        line("own"),
    );
    check("deleting it", error(service.delete()), 0);
}

fn those_that_need_others(manager: &Manager) {
    let shared = |kind| Change {
        kind: Some(kind),
        ..new("shared")
    };
    let base = manager.create("mi-os-shared-1", &shared(0x20)).unwrap();
    let second = manager.create(
        "mi-os-shared-2",
        &Change {
            dependencies: Some(vec!["mi-os-shared-1".into()]),
            ..shared(0x20)
        },
    );
    let second = second.unwrap();
    check("the one that needs the other", error(second.start(&[])), 0);
    check("it runs", wait_for(&second, RUNNING), RUNNING);
    let (one, other) = (base.status().unwrap(), second.status().unwrap());
    check("the other too", one.state, RUNNING);
    check("in the same program", one.process == other.process, true);
    check("the other cannot be stopped", error(base.control(1)), 1051);
    let names: Vec<String> = base
        .dependents(1)
        .unwrap()
        .into_iter()
        .map(|one| one.name)
        .collect();
    check(
        "because of this one",
        names,
        vec!["mi-os-shared-2".to_owned()],
    );
    check(
        "both are stopped",
        error(stop(manager, "mi-os-shared-1", LIMIT)),
        0,
    );
    let circle = Change {
        dependencies: Some(vec!["mi-os-shared-2".into()]),
        ..Change::default()
    };
    base.change(&circle).unwrap();
    check("a circle", error(base.start(&[])), 1059);
    let missing = Change {
        dependencies: Some(vec!["mi-os-nothing".into()]),
        ..Change::default()
    };
    base.change(&missing).unwrap();
    check("one that is not there", error(base.start(&[])), 1075);
    check("and whoever needs it", error(second.start(&[])), 1068);
    check(
        "they are deleted",
        (error(base.delete()), error(second.delete())),
        (0, 0),
    );
}

/// Those that windrost does by itself. They are in the list as the others, and always run.
fn those_of_the_system(manager: &Manager) {
    let services = manager.list(0x30, 1, None).unwrap();
    let drivers = manager.list(3, 1, None).unwrap();
    for (name, display, is_driver) in [
        ("RpcSs", "Remote Procedure Call (RPC)", false),
        ("Dnscache", "DNS Client", false),
        ("Tcpip", "TCP/IP Protocol Driver", true),
        ("NDIS", "NDIS System Driver", true),
        ("AFD", "Ancillary Function Driver for Winsock", true),
    ] {
        println!("{name}:");
        let (own, other) = match is_driver {
            true => (&drivers, &services),
            false => (&services, &drivers),
        };
        let is_there = |list: &[Entry]| list.iter().any(|one| one.name == name);
        check(
            "only in its list",
            (is_there(own), is_there(other)),
            (true, false),
        );
        // The letters do not matter.
        let service = manager.service(&name.to_lowercase(), 0x8000_0000).unwrap();
        let status = service.status().unwrap();
        check(
            "it runs, and only services have a program",
            (status.state, status.accepted, status.process != 0),
            (RUNNING, 0, !is_driver),
        );
        let found = service.configuration().unwrap();
        check("its name", found.display, display.into());
        check("its account", found.account.is_empty(), is_driver);
        let service = manager.service(name, EVERYTHING).unwrap();
        check("starting it", error(service.start(&[])), 1056);
        check("stopping it", error(service.control(1)), 1052);
        check("changing it", error(service.change(&new("own"))), 5);
        check("deleting it", error(service.delete()), 5);
        check(
            "another with its name",
            error(manager.create(name, &new("own"))),
            1073,
        );
    }
    let name = "mi-os-network";
    let needs = ["RpcSs", "Tcpip", "NDIS", "AFD"].map(str::to_owned);
    let change = Change {
        dependencies: Some(needs.into()),
        ..new("own")
    };
    let service = manager.create(name, &change).unwrap();
    check("one that needs them", error(service.start(&[])), 0);
    check("it runs", wait_for(&service, RUNNING), RUNNING);
    let ndis = manager.service("NDIS", EVERYTHING).unwrap();
    let names = ndis.dependents(3).unwrap().into_iter().map(|one| one.name);
    check("who needs it", names.collect(), vec![name.to_owned()]);
    check("it stops", error(stop(manager, name, LIMIT)), 0);
    check("it is deleted", error(service.delete()), 0);
}

fn those_that_fail(manager: &Manager) {
    let service = manager.create("mi-os-weak", &new("weak")).unwrap();
    let failures = Failures {
        reset: 60,
        actions: vec![[1, 500]],
        ..Failures::default()
    };
    service.set_failures(&failures).unwrap();
    check("one that fails", error(service.start(&[])), 0);
    check("it ends on its own", wait_for(&service, STOPPED), STOPPED);
    check("which is known", service.status().unwrap().code, 1067);
    check(
        "and it is opened again",
        wait_for(&service, RUNNING),
        RUNNING,
    );
    check(
        "it is stopped",
        error(stop(manager, "mi-os-weak", LIMIT)),
        0,
    );
    check("it is deleted", error(service.delete()), 0);

    let not_one = Change {
        path: Some(r"C:\Windows\System32\where.exe /?".into()),
        ..Change::default()
    };
    let service = manager.create("mi-os-not-one", &not_one).unwrap();
    check("what is not a service", error(service.start(&[])), 1053);
    let nothing = Change {
        path: Some(r"C:\nothing.exe".into()),
        ..Change::default()
    };
    service.change(&nothing).unwrap();
    check("a program that is not there", error(service.start(&[])), 2);
    check("it is deleted", error(service.delete()), 0);
    let driver = Change {
        kind: Some(3),
        ..new("own")
    };
    check(
        "a driver of two kinds",
        error(manager.create("mi-os-driver", &driver)),
        87,
    );
    let account = Change {
        account: Some(r".\somebody".into()),
        ..new("own")
    };
    check(
        "an account that is not there",
        error(manager.create("mi-os-who", &account)),
        1057,
    );
    check("being one without being opened by it", be_service(), 1063);
}

fn commands() {
    let name = "mi-os-command";
    let path = line("own");
    let sc = |arguments: &[&str]| run("sc", arguments);
    let net = |arguments: &[&str]| run("net", arguments);
    let created = sc(&[
        "create",
        name,
        "binPath=",
        &path,
        "start=",
        "demand",
        "DisplayName=",
        "A command",
    ]);
    check_text("sc create", &created, &["[SC] CreateService SUCCESS"], 0);
    let text = [
        "BINARY_PATH_NAME   : ",
        "DEMAND_START",
        "WIN32_OWN_PROCESS",
        "LocalSystem",
    ];
    check_text("sc qc", &sc(&["qc", name]), &text, 0);
    check_text(
        "sc start",
        &sc(&["start", name]),
        &["SERVICE_NAME: mi-os-command", "PID"],
        0,
    );
    thread::sleep(Duration::from_secs(1));
    let text = [
        "STATE              : 4  RUNNING",
        "STOPPABLE, PAUSABLE, ACCEPTS_SHUTDOWN",
    ];
    check_text("sc query", &sc(&["query", name]), &text, 0);
    check_text(
        "sc query, all",
        &sc(&["query"]),
        &["SERVICE_NAME: Schedule", "A command"],
        0,
    );
    check_text(
        "net start",
        &net(&["start"]),
        &["These Windows services are started", "   A command"],
        0,
    );
    let again = [
        "The requested service has already been started.",
        "NET HELPMSG 2182",
    ];
    check_text("net start, again", &net(&["start", name]), &again, 2);
    let stopped = ["The A command service was stopped successfully."];
    check_text("net stop", &net(&["stop", "a command"]), &stopped, 0);
    let stopped = ["The A command service is not started.", "3521"];
    check_text("net stop, again", &net(&["stop", name]), &stopped, 2);
    let started = ["The A command service was started successfully."];
    check_text("net start of one", &net(&["start", name]), &started, 0);
    check_text(
        "sc stop",
        &sc(&["stop", name]),
        &["SERVICE_NAME: mi-os-command"],
        0,
    );
    thread::sleep(Duration::from_secs(1));
    check_text(
        "sc stop, again",
        &sc(&["stop", name]),
        &["ControlService FAILED 1062"],
        1062,
    );
    let failure = sc(&[
        "failure",
        name,
        "reset=",
        "86400",
        "actions=",
        "restart/5000/run/1000//",
    ]);
    check_text("sc failure", &failure, &["ChangeServiceConfig2 SUCCESS"], 0);
    let text = [
        "86400",
        "RESTART -- Delay = 5000",
        "RUN PROCESS -- Delay = 1000",
    ];
    check_text("sc qfailure", &sc(&["qfailure", name]), &text, 0);
    let config = sc(&["config", name, "start=", "delayed-auto"]);
    check_text("sc config", &config, &["ChangeServiceConfig SUCCESS"], 0);
    check_text(
        "sc qc, later",
        &sc(&["qc", name]),
        &["AUTO_START  (DELAYED)"],
        0,
    );
    check_text(
        "sc delete",
        &sc(&["delete", name]),
        &["[SC] DeleteService SUCCESS"],
        0,
    );
    let gone = [
        "OpenService FAILED 1060",
        "does not exist as an installed service",
    ];
    check_text("sc query of nothing", &sc(&["query", name]), &gone, 1060);
    let nothing = net(&["start", "nothing"]);
    check_text(
        "net start of nothing",
        &nothing,
        &["The service name is invalid."],
        2,
    );
    check_text(
        "net session",
        &net(&["session"]),
        &["There are no entries in the list."],
        0,
    );
    check_text("net user", &net(&["user"]), &["usuario"], 0);
    check_text("the scheduler", &sc(&["stop", "Schedule"]), &["1052"], 1052);
}

/// Who can do what with each one. The rest of it is in `as_user`.
fn who(manager: &Manager) {
    const USUAL: &str = "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)\
        (A;;CCLCSWLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)";
    let name = "mi-os-user-2";
    let service = manager.create(name, &new("own")).unwrap();
    let list = |service: &Service| service.security(4).unwrap();
    check("who can use it", list(&service), USUAL.into());
    check("its owner", service.security(1).unwrap(), "O:SY".into());
    check(
        "one that makes no sense",
        service.set_security("D:x").is_err(),
        true,
    );
    let audit = error(service.set_security("S:(AU;SA;RP;;;WD)"));
    check("an audit list", audit, 50);
    // Without the administrators, only taking it is left to them.
    check(
        "only looking",
        error(service.set_security("D:(A;;LCRC;;;BA)")),
        0,
    );
    let service = manager.service(name, 0x2_0004).unwrap();
    check("the new list", list(&service), "D:(A;;LCRC;;;BA)".into());
    check("starting it", error(manager.service(name, 0x10)), 5);
    let parts = ordenes::manager::Parts::default().text(name).number(0u64);
    check("nor directly", error(ordenes::manager::ask(5, parts)), 5);
    let service = manager.service(name, 0x8_0000).unwrap();
    check("taking it", error(service.set_security("O:BA")), 0);
    // It has changed since it was opened.
    let service = manager.service(name, 0x4_0000).unwrap();
    // The user can start and stop it, but not look at how it is.
    let mine = "D:(A;;GA;;;BA)(D;;CC;;;IU)(A;;LCSWRPWPRC;;;IU)";
    let output = run("sc", &["sdset", name, mine]);
    check_text(
        "sc sdset",
        &output,
        &["[SC] SetServiceObjectSecurity SUCCESS"],
        0,
    );
    let shown = "D:(A;;GA;;;BA)(D;;CC;;;IU)(A;;LCSWRPWPRC;;;IU)";
    check_text("sc sdshow", &run("sc", &["sdshow", name]), &[shown], 0);
    drop(service);
}

/// Those that are a DLL, which `svchost.exe` opens.
fn dlls(manager: &Manager) {
    const GROUP: &str = "mi-os-dlls";
    const GROUPS: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Svchost";
    const SERVICES: &str = r"HKLM\SYSTEM\CurrentControlSet\Services";
    const EXPANDED: u32 = 2;
    const MANY: u32 = 7;
    let names = ["mi-os-dll-1", "mi-os-dll-2", "mi-os-dll-3", "mi-os-dll-4"];
    let key = |path: &str| Path::parse(path).unwrap().create(READ | WRITE).unwrap().0;
    let groups = key(GROUPS);
    groups.set(GROUP, MANY, &multi_data(names)).unwrap();
    let line = format!(r"%SystemRoot%\System32\svchost.exe -k {GROUP}");
    let services = names.map(|name| {
        let change = Change {
            path: Some(line.clone()),
            kind: Some(0x20),
            account: (name == names[3]).then(|| r"NT AUTHORITY\LocalService".into()),
            ..Change::default()
        };
        manager.create(name, &change).unwrap()
    });
    for name in [names[0], names[1], names[3]] {
        let parameters = key(&format!(r"{SERVICES}\{name}\Parameters"));
        let dll = text_data(r"%SystemDrive%\Pruebas\dll_service.dll");
        parameters.set("ServiceDll", EXPANDED, &dll).unwrap();
        if name == names[1] {
            let main = text_data("AnotherMain");
            parameters.set("ServiceMain", 1, &main).unwrap();
        }
    }
    for at in [0, 1] {
        check("starting a DLL", error(services[at].start(&[])), 0);
        check("a DLL runs", wait_for(&services[at], RUNNING), RUNNING);
    }
    let said = [0, 1].map(|at| {
        let path = format!(r"{FOLDER}\{}.dll.txt", names[at]);
        fs::read_to_string(path).unwrap_or_default()
    });
    let words = said
        .each_ref()
        .map(|one| one.split(' ').collect::<Vec<_>>());
    println!("{said:?}");
    check(
        "its function",
        (words[0][0], words[1][0]),
        ("ServiceMain", "AnotherMain"),
    );
    check("in the same program", words[0].get(1), words[1].get(1));
    // It says so on its own, after having started.
    let _ = services[2].start(&[]);
    check("without a DLL", wait_for(&services[2], STOPPED), STOPPED);
    check("why", services[2].status().unwrap().code, 2);
    check("with another account", error(services[3].start(&[])), 1079);
    for at in [0, 1] {
        check("stopping a DLL", error(stop(manager, names[at], LIMIT)), 0);
    }
    for service in &services {
        check("deleting a DLL", error(service.delete()), 0);
    }
    groups.delete_value(GROUP).unwrap();
}

const UPDATE: &str = "wuauserv";

/// Asks Windrost Update for something, and says how that line of its answer is.
fn ask_update(request: &str, line: &str) -> String {
    const PIPE: &str = r"\\.\pipe\protectedprefix\mi-os\windrost-update";
    let start = Instant::now();
    let mut pipe = loop {
        match fs::OpenOptions::new().read(true).write(true).open(PIPE) {
            Ok(pipe) => break pipe,
            Err(error) if start.elapsed() > Duration::from_secs(5) => return error.to_string(),
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    };
    let mut answer = vec![0; 256 * 1024];
    let count = pipe
        .write_all(request.as_bytes())
        .and_then(|()| pipe.read(&mut answer));
    let answer = match count {
        Ok(count) => String::from_utf8_lossy(&answer[..count]).into_owned(),
        Err(error) => return error.to_string(),
    };
    let mut lines = answer.lines();
    let found = lines.find_map(|one| one.strip_prefix(line)?.strip_prefix('\t'));
    found.map_or_else(|| format!("no {line}: {answer}"), str::to_owned)
}

/// Windrost Update, which comes with windrost.
fn updates(manager: &Manager) {
    let service = match manager.service(UPDATE, EVERYTHING) {
        Ok(service) => service,
        Err(error) => return check("windrost update is there", error, 0),
    };
    let now = wait_for(&service, RUNNING);
    check("windrost update starts on its own", now, RUNNING);
    let name = manager.display_name(UPDATE);
    check("its name", name, Ok("Windrost Update".into()));
    let mut failures = service.failures().unwrap();
    let again = failures.actions.clone();
    check("if it fails", again.clone(), vec![[1, 60_000]]);
    check("it answers", ask_update("status", "paused"), "0".into());
    let on = ask_update("automatic\t1", "automatic");
    check("an administrator turns it on", on, "1".into());

    // Without waiting for a whole minute.
    failures.actions = vec![[1, 1000]];
    check("changing that", error(service.set_failures(&failures)), 0);
    let old = service.status().unwrap().process;
    run("taskkill", &["/f", "/pid", &old.to_string()]);
    let start = Instant::now();
    let is_new = || {
        let now = service.status().unwrap();
        now.state == RUNNING && now.process != old
    };
    while !is_new() && start.elapsed() < LIMIT {
        thread::sleep(Duration::from_millis(50));
    }
    check("it is opened again", is_new(), true);
    let on = ask_update("status", "automatic");
    check("it remembers what was chosen", on, "1".into());
    failures.actions = again;
    check("as it was", error(service.set_failures(&failures)), 0);
}

/// After the user has tried it.
fn updates_after(manager: &Manager) {
    let Ok(service) = manager.service(UPDATE, EVERYTHING) else {
        return;
    };
    let on = ask_update("status", "automatic");
    check("the user has not turned it off", on, "1".into());
    let is_paused = ask_update("pause\t1", "paused") != "0";
    check("an administrator pauses it", is_paused, true);
    let paused = ask_update("pause\t0", "paused");
    check("and lets it go on", paused, "0".into());
    let off = ask_update("automatic\t0", "automatic");
    check("and turns it off", off, "0".into());
    let stopped = stop(manager, UPDATE, LIMIT).map(|status| (status.state, status.code));
    check("it stops", stopped, Ok((STOPPED, 0)));
    check("starting it", error(service.start(&[])), 0);
    check("it runs", wait_for(&service, RUNNING), RUNNING);
    check("and answers", ask_update("status", "paused"), "0".into());
}

/// What a program without the rights of an administrator can do.
fn as_user() -> ExitCode {
    check("the user looks", Manager::open(5).is_ok(), true);
    check(
        "the user does not create",
        error(Manager::open(ALL_MANAGER)),
        5,
    );
    let manager = Manager::open(1).unwrap();
    check(
        "the user sees one",
        error(manager.service("mi-os-user", 4)),
        0,
    );
    check(
        "the user does not start it",
        error(manager.service("mi-os-user", 0x10)),
        5,
    );
    // The rights that `advapi32` looks at are only a courtesy: `services.exe` does it too.
    let parts = ordenes::manager::Parts::default()
        .text("mi-os-user")
        .number(0u64);
    check(
        "nor asking for it directly",
        error(ordenes::manager::ask(5, parts)),
        5,
    );
    let given = manager.service("mi-os-user-2", 0x34).unwrap();
    check(
        "the user starts the one that is given",
        error(given.start(&[])),
        0,
    );
    check("it runs", wait_for(&given, RUNNING), RUNNING);
    check(
        "and stops it",
        error(stop(&manager, "mi-os-user-2", LIMIT)),
        0,
    );
    let hidden = error(manager.service("mi-os-user-2", 1));
    check("but does not look at how it is", hidden, 5);
    let off = ask_update("automatic\t0", "automatic");
    check("the user does not turn the updates off", off, "1".into());
    let paused = ask_update("pause\t1", "paused");
    check("nor pauses them", paused, "0".into());
    let output = run("net", &["session"]);
    check_text(
        "net session, for the user",
        &output,
        &["System error 5", "Access is denied."],
        2,
    );
    let output = run("sc", &["start", "mi-os-user"]);
    check_text(
        "sc start, for the user",
        &output,
        &["OpenService FAILED 5"],
        5,
    );
    ExitCode::from(WRONG.load(Relaxed).min(200) as u8)
}

/// The first time it leaves one that starts on its own and restarts the machine, and the second one
/// it looks at how it is.
fn restart(manager: &Manager) -> ExitCode {
    const KEPT: &str = "D:(A;;GA;;;BA)(A;;LCRPWP;;;IU)";
    let name = "mi-os-automatic";
    let change = Change {
        start: Some(2),
        ..new("own")
    };
    match manager.create(name, &change) {
        Ok(service) => {
            let _ = fs::remove_dir_all(FOLDER);
            fs::create_dir_all(FOLDER).unwrap();
            check("starting it", error(service.start(&["by hand".into()])), 0);
            check("it runs", wait_for(&service, RUNNING), RUNNING);
            check("its list", error(service.set_security(KEPT)), 0);
            run("shutdown", &["/r", "/t", "0"]);
            thread::sleep(LIMIT);
            println!("WRONG: it does not restart");
        }
        Err(1073) => {
            let service = manager.service(name, EVERYTHING).unwrap();
            check("it runs on its own", wait_for(&service, RUNNING), RUNNING);
            check(
                "its list is kept",
                service.security(4).unwrap(),
                KEPT.into(),
            );
            let expected = "0x3000 by hand|stopped|0x3000 ";
            check("it was told of the end", noted(name), expected.into());
            check("it is stopped", error(stop(manager, name, LIMIT)), 0);
            check("it is deleted", error(service.delete()), 0);
            println!("services: {} wrong", WRONG.load(Relaxed));
            run("shutdown", &["/s", "/t", "0"]);
            thread::sleep(LIMIT);
        }
        Err(error) => check("creating it", error, 0),
    }
    ExitCode::SUCCESS
}

/// Opens `services.msc`, as whoever writes its name in `cmd`, and waits until it is closed. What is
/// done in it comes from outside, with the keyboard: starting the one that others need, and leaving
/// it disabled.
fn window(manager: &Manager) {
    let names = ["mi-os-window", "mi-os-window-2"];
    // The list is sorted by these: they go before those of the system.
    let displays = ["(mi-os) ventana", "(mi-os) otro"];
    let _ = fs::remove_dir_all(FOLDER);
    fs::create_dir_all(FOLDER).unwrap();
    let services = [0, 1].map(|at| {
        let change = Change {
            display: Some(displays[at].into()),
            dependencies: (at == 1).then(|| vec![names[0].into()]),
            ..new("own")
        };
        manager.create(names[at], &change).unwrap()
    });
    let text = "Lo usa la prueba de la ventana de los servicios.";
    services[0].set_description(text).unwrap();
    let mut cmd = Command::new("cmd")
        .args(["/c", "services.msc"])
        .spawn()
        .unwrap();
    wait_window(true);
    println!("services window: open");
    wait_window(false);
    let _ = cmd.wait();
    check(
        "started from the window",
        wait_for(&services[0], RUNNING),
        RUNNING,
    );
    let start = services[0].configuration().unwrap().start;
    check("disabled from the window", start, 4);
    check("stopping it", error(stop(manager, names[0], LIMIT)), 0);
    for service in services {
        check("deleting it", error(service.delete()), 0);
    }
    println!("services window: {} wrong", WRONG.load(Relaxed));
}

fn wait_window(is_open: bool) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    }
    let class = wide("MMCMainFrame");
    // SAFETY: the name ends in a null.
    while (unsafe { FindWindowW(class.as_ptr(), null()) } != 0) != is_open {
        thread::sleep(Duration::from_millis(50));
    }
    thread::sleep(Duration::from_millis(500));
}

fn main() -> ExitCode {
    match env::args().nth(1).as_deref() {
        Some("window") => {
            window(&Manager::open(ALL_MANAGER).unwrap());
            return ExitCode::SUCCESS;
        }
        Some("user") => return as_user(),
        Some("restart") => return restart(&Manager::open(ALL_MANAGER).unwrap()),
        Some(_) => return ExitCode::from(be_service().min(200) as u8),
        None => {}
    }
    let _ = fs::remove_dir_all(FOLDER);
    fs::create_dir_all(FOLDER).unwrap();
    let manager = match Manager::open(ALL_MANAGER) {
        Ok(manager) => manager,
        Err(error) => {
            println!("WRONG: the manager does not open: {error}");
            return ExitCode::FAILURE;
        }
    };
    let start = Instant::now();
    one_service(&manager);
    what_it_keeps(&manager);
    those_that_need_others(&manager);
    those_of_the_system(&manager);
    those_that_fail(&manager);
    commands();
    dlls(&manager);
    who(&manager);
    updates(&manager);
    let service = manager.create("mi-os-user", &new("own")).unwrap();
    WRONG.fetch_add(limited::run_as_user(), Relaxed);
    check("it is deleted", error(service.delete()), 0);
    let _ = manager.service("mi-os-user", EVERYTHING);
    updates_after(&manager);
    let service = manager.service("mi-os-user-2", EVERYTHING).unwrap();
    check("it is deleted", error(service.delete()), 0);
    println!("in {} s", start.elapsed().as_secs());
    println!("services: {} wrong", WRONG.load(Relaxed));
    ExitCode::SUCCESS
}
