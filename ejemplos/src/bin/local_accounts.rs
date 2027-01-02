//! Test of the accounts of the computer: creating and changing them, signing in as another one, and
//! what one cannot do with what belongs to another one. It changes accounts, so it is only for
//! windrost: it must never be among the ones that are compared with Windows.

use std::ffi::c_void;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::{env, fs, io};

const PASSWORD: &str = "Correct-Horse-7";
const SECRET: &str = r"C:\Users\usuario\accounts-secret.txt";
const TEMPORARY: &str = r"C:\Temp\accounts-secret.txt";
const RESULT: &str = r"C:\Users\ana\result.txt";
const SIGNED_IN: &str = r"C:\Users\ana\signed-in.txt";
const ACCESS_DENIED: u32 = 5;
const LOGON_FAILURE: u32 = 1326;

type Handle = *mut c_void;

#[repr(C)]
struct Created {
    process: Handle,
    thread: Handle,
    process_id: u32,
    thread_id: u32,
}

/// `UNICODE_STRING`.
#[repr(C)]
struct Units {
    length: u16,
    room: u16,
    text: *const u16,
}

/// `OBJECT_ATTRIBUTES`.
#[repr(C)]
struct Attributes {
    size: u32,
    root: Handle,
    name: *const Units,
    flags: u32,
    security: usize,
    quality: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateEventW(security: usize, manual: i32, initial: i32, name: *const u16) -> Handle;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> Handle;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtOpenFile(
        file: *mut Handle,
        access: u32,
        attributes: *const Attributes,
        status: *mut [usize; 2],
        share: u32,
        options: u32,
    ) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn CreateProcessWithLogonW(
        name: *const u16,
        domain: *const u16,
        password: *const u16,
        logon: u32,
        program: *const u16,
        line: *mut u16,
        flags: u32,
        environment: usize,
        folder: *const u16,
        startup: *const [usize; 13],
        created: *mut Created,
    ) -> i32;
    fn GetUserNameW(name: *mut u16, size: *mut u32) -> i32;
    fn LogonUserW(
        name: *const u16,
        domain: *const u16,
        password: *const u16,
        kind: u32,
        provider: u32,
        token: *mut Handle,
    ) -> i32;
    fn RegNotifyChangeKeyValue(
        key: Handle,
        subtree: i32,
        filter: u32,
        event: Handle,
        asynchronous: i32,
    ) -> i32;
    fn RegOpenKeyExW(
        root: Handle,
        name: *const u16,
        options: u32,
        access: u32,
        key: *mut Handle,
    ) -> i32;
    fn LookupAccountNameW(
        system: *const u16,
        name: *const u16,
        sid: *mut u8,
        size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CountClipboardFormats() -> i32;
}

#[link(name = "netapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn NetUserChangePassword(
        computer: *const u16,
        name: *const u16,
        old: *const u16,
        new: *const u16,
    ) -> u32;
    fn NetUserSetInfo(
        computer: *const u16,
        name: *const u16,
        level: u32,
        one: *const *const u16,
        wrong: *mut u32,
    ) -> u32;
}

#[link(name = "ncrypt", kind = "raw-dylib")]
unsafe extern "system" {
    fn NCryptOpenStorageProvider(target: *mut u64, name: *const u16, flags: u32) -> u32;
    fn NCryptCreatePersistedKey(
        provider: u64,
        target: *mut u64,
        kind: *const u16,
        name: *const u16,
        legacy: u32,
        flags: u32,
    ) -> u32;
    fn NCryptOpenKey(p: u64, target: *mut u64, name: *const u16, kind: u32, flags: u32) -> u32;
    fn NCryptFinalizeKey(key: u64, flags: u32) -> u32;
    fn NCryptDeleteKey(key: u64, flags: u32) -> u32;
}

/// What the keeper of the keys says of one of whoever asks: creating it, or finding it.
fn saved_key(creates: bool) -> Result<u64, u32> {
    let (mut provider, mut key) = (0, 0);
    let (kind, name) = (wide("ECDSA_P256"), wide("accounts-test"));
    // SAFETY: the texts end in a null, and the pointers are valid.
    let error = unsafe {
        NCryptOpenStorageProvider(&mut provider, null(), 0);
        match creates {
            true => {
                let (kind, name) = (kind.as_ptr(), name.as_ptr());
                match NCryptCreatePersistedKey(provider, &mut key, kind, name, 0, 0) {
                    0 => NCryptFinalizeKey(key, 0),
                    error => error,
                }
            }
            false => NCryptOpenKey(provider, &mut key, name.as_ptr(), 0, 0),
        }
    };
    if error == 0 { Ok(key) } else { Err(error) }
}

/// Waits for changes in the part of the registry that all share. Returns what the wait says after a
/// moment in which there is none, and it goes on until the program ends. Someone may change something
/// meanwhile, but not each time.
fn watch_registry() -> u32 {
    let mut tries = (0..5).map(|_| watch_once());
    let last = tries.find(|said| *said != 0);
    last.unwrap_or(0)
}

fn watch_once() -> u32 {
    const MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    const NOTIFY: u32 = 0x10;
    const MOMENT_MS: u32 = 500;
    let name = wide("SOFTWARE");
    let mut key = null_mut();
    // SAFETY: the text ends in a null, and the handles stay open.
    unsafe {
        let event = CreateEventW(0, 1, 0, null());
        let error = RegOpenKeyExW(MACHINE as Handle, name.as_ptr(), 0, NOTIFY, &mut key);
        let error = match error {
            0 => RegNotifyChangeKeyValue(key, 1, 4, event, 1),
            error => error,
        };
        match error {
            0 => WaitForSingleObject(event, MOMENT_MS),
            error => error as u32,
        }
    }
}

/// What `WaitForSingleObject` says when nothing has happened.
const TIMEOUT: u32 = 258;

const TASK: &str = "accounts-test";

fn schtasks(arguments: &[&str]) -> bool {
    let output = Command::new("schtasks").args(arguments).output();
    output.expect("schtasks does not open").status.success()
}

fn create_task(name: &str) -> bool {
    schtasks(&[
        "/create",
        "/tn",
        name,
        "/tr",
        "cmd /c ver",
        "/sc",
        "daily",
        "/st",
        "21:00",
        "/rl",
        "limited",
    ])
}

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) -> String {
    let line = if found == expected {
        format!("{what}: ok")
    } else {
        WRONG.fetch_add(1, SeqCst);
        format!("{what}: WRONG, {found:?} and not {expected:?}")
    };
    println!("{line}");
    line + "\r\n"
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn last_error() -> u32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32
}

/// Runs `net` and gives its code and what it says.
fn net(arguments: &[&str]) -> (i32, String) {
    let output = Command::new("net").args(arguments).output();
    let output = output.expect("net does not open");
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&text).into_owned();
    (output.status.code().unwrap_or(-1), text)
}

fn expect(arguments: &[&str], code: i32, words: &[&str]) {
    let (found, text) = net(arguments);
    let what = format!("net {}", arguments.join(" "));
    let missing: Vec<&&str> = words.iter().filter(|one| !text.contains(**one)).collect();
    if found != code || !missing.is_empty() {
        println!("{text}");
    }
    check(&what, (found, missing), (code, Vec::new()));
}

/// The error of signing in, or zero.
fn sign_in(name: &str, password: &str) -> u32 {
    const NETWORK: u32 = 3;
    let (name, domain, password) = (wide(name), wide("."), wide(password));
    let mut token = null_mut();
    // SAFETY: the texts end in a null, and the handle is closed here.
    unsafe {
        let (name, domain, password) = (name.as_ptr(), domain.as_ptr(), password.as_ptr());
        if LogonUserW(name, domain, password, NETWORK, 0, &mut token) == 0 {
            return last_error();
        }
        CloseHandle(token);
    }
    0
}

/// Runs this same program as another user, and gives its exit code.
fn run_as(name: &str, password: &str, argument: &str) -> Result<u32, u32> {
    const LIMIT_MS: u32 = 120_000;
    let program = env::current_exe().unwrap();
    let line = format!("\"{}\" {argument}", program.display());
    let (name, domain, password) = (wide(name), wide("."), wide(password));
    let mut line = wide(&line);
    let mut startup = [0; 13];
    startup[0] = 104;
    let (mut created, mut code) = (
        Created {
            process: null_mut(),
            thread: null_mut(),
            process_id: 0,
            thread_id: 0,
        },
        0,
    );
    // SAFETY: the texts end in a null, and everything lasts until the end of the calls.
    unsafe {
        if CreateProcessWithLogonW(
            name.as_ptr(),
            domain.as_ptr(),
            password.as_ptr(),
            0,
            null(),
            line.as_mut_ptr(),
            0,
            0,
            null(),
            &startup,
            &mut created,
        ) == 0
        {
            return Err(last_error());
        }
        WaitForSingleObject(created.process, LIMIT_MS);
        GetExitCodeProcess(created.process, &mut code);
        CloseHandle(created.thread);
        CloseHandle(created.process);
    }
    Ok(code)
}

fn identifier(name: &str) -> Result<Vec<u8>, u32> {
    let (mut sid, mut size) = (vec![0; 68], 68);
    let (mut domain, mut domain_size, mut kind) = ([0; 64], 64, 0);
    // SAFETY: the sizes are those of the blocks.
    let found = unsafe {
        LookupAccountNameW(
            null(),
            wide(name).as_ptr(),
            sid.as_mut_ptr(),
            &mut size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        )
    };
    if found == 0 {
        return Err(last_error());
    }
    sid.truncate(size as usize);
    Ok(sid)
}

fn user_name() -> String {
    let (mut name, mut size) = ([0; 64], 64);
    // SAFETY: the size is that of the block.
    unsafe { GetUserNameW(name.as_mut_ptr(), &mut size) };
    String::from_utf16_lossy(&name[..(size as usize).saturating_sub(1)])
}

fn change_password(name: &str, old: &str, new: &str) -> u32 {
    let (name, old, new) = (wide(name), wide(old), wide(new));
    // SAFETY: the texts end in a null.
    unsafe { NetUserChangePassword(null(), name.as_ptr(), old.as_ptr(), new.as_ptr()) }
}

/// Everything that an administrator does with the accounts.
fn accounts() {
    const DONE: &str = "The command completed successfully.";
    check("own name", user_name(), "usuario".into());
    expect(&["user"], 0, &["usuario", DONE]);
    expect(
        &["user", "usuario"],
        0,
        &["*Administrators", "*Users", DONE],
    );
    expect(&["localgroup"], 0, &["*Administrators", "*Users"]);

    expect(
        &[
            "user",
            "ana",
            PASSWORD,
            "/add",
            "/fullname:Ana Gil",
            "/comment:the other one",
        ],
        0,
        &[DONE],
    );
    expect(&["user", "ana", PASSWORD, "/add"], 2, &["already exists"]);
    expect(&["user", "Users", PASSWORD, "/add"], 2, &[]);
    expect(&["user", "a/b", PASSWORD, "/add"], 2, &[]);
    expect(&["user"], 0, &["ana", "usuario"]);
    let (_, shown) = net(&["user", "ana"]);
    for words in ["Ana Gil", "the other one", "*Users"] {
        check(&format!("ana has {words}"), shown.contains(words), true);
    }
    check(
        "ana is no administrator",
        shown.contains("*Administrators"),
        false,
    );
    let sid = identifier("ana");
    check(
        "identifier",
        sid.as_ref()
            .is_ok_and(|sid| sid.ends_with(&1001u32.to_le_bytes())),
        true,
    );
    check("nobody has that name", identifier("nobody"), Err(1332));

    check("right password", sign_in("ana", PASSWORD), 0);
    check("whatever the case", sign_in("ANA", PASSWORD), 0);
    check(
        "wrong password",
        sign_in("ana", "correct-horse-7"),
        LOGON_FAILURE,
    );
    check("nobody", sign_in("nobody", PASSWORD), LOGON_FAILURE);
    check(
        "without a password, not from here",
        sign_in("usuario", ""),
        1327,
    );

    expect(&["user", "ana", "/active:no"], 0, &[DONE]);
    check("disabled", sign_in("ana", PASSWORD), 1331);
    expect(&["user", "ana", "/active:yes"], 0, &[DONE]);
    // It would never come in again.
    let stuck = ["user", "ana", "/passwordchg:no", "/logonpasswordchg:yes"];
    expect(&stuck, 2, &[]);
    check("it still comes in", sign_in("ana", PASSWORD), 0);
    expect(&["user", "ana", "/logonpasswordchg:yes"], 0, &[DONE]);
    check("it has to change it", sign_in("ana", PASSWORD), 1907);
    check(
        "with the wrong old one",
        change_password("ana", "no", "Another-1"),
        86,
    );
    check(
        "with the right old one",
        change_password("ana", PASSWORD, "Another-1"),
        0,
    );
    check("the new one", sign_in("ana", "Another-1"), 0);
    check("not the old one", sign_in("ana", PASSWORD), LOGON_FAILURE);

    let mut task = vec!["/create", "/tn", TASK, "/tr", "cmd /c ver", "/ru", "ana"];
    task.extend(["/sc", "daily", "/st", "21:00"]);
    check("a task of hers", schtasks(&task), true);

    let new = wide("anna");
    // SAFETY: `USER_INFO_0` is a pointer to a text.
    let renamed =
        unsafe { NetUserSetInfo(null(), wide("ana").as_ptr(), 0, &new.as_ptr(), null_mut()) };
    check("renaming", renamed, 0);
    check("it is the same one", identifier("anna").ok(), sid.ok());
    check("the old name is nobody's", identifier("ana"), Err(1332));
    let query = ["/query", "/tn", TASK, "/v", "/fo", "list"];
    let output = Command::new("schtasks").args(query).output();
    let shown = String::from_utf8_lossy(&output.expect("schtasks").stdout).into_owned();
    check("her task goes with her", shown.contains("anna"), true);
    check(
        "deleting it",
        schtasks(&["/delete", "/tn", TASK, "/f"]),
        true,
    );

    expect(
        &["localgroup", "readers", "/add", "/comment:those who read"],
        0,
        &[DONE],
    );
    expect(&["localgroup", "readers", "anna", "/add"], 0, &[DONE]);
    expect(
        &["localgroup", "readers", "anna", "/add"],
        2,
        &["already a member"],
    );
    expect(&["localgroup", "readers"], 0, &["those who read", "anna"]);
    expect(&["user", "anna"], 0, &["*readers"]);
    expect(&["localgroup", "readers", "anna", "/delete"], 0, &[DONE]);
    expect(
        &["localgroup", "readers", "anna", "/delete"],
        2,
        &["not a member"],
    );
    expect(&["localgroup", "readers", "/delete"], 0, &[DONE]);
    expect(&["localgroup", "readers"], 2, &["1376"]);
    expect(&["localgroup", "Users", "/delete"], 2, &[]);

    // There is always one left that can undo it.
    expect(
        &["localgroup", "Administrators", "usuario", "/delete"],
        2,
        &[],
    );
    expect(&["user", "usuario", "/active:no"], 2, &[]);
    expect(&["user", "usuario", "/delete"], 2, &[]);
    expect(
        &["localgroup", "Administrators", "anna", "/add"],
        0,
        &[DONE],
    );
    expect(
        &["localgroup", "Administrators", "usuario", "/delete"],
        0,
        &[DONE],
    );
    expect(&["localgroup", "Administrators", "anna", "/delete"], 2, &[]);
    expect(
        &["localgroup", "Administrators", "usuario", "/add"],
        0,
        &[DONE],
    );

    // Whoever tries many has to wait, even with the right one.
    let tries: Vec<u32> = (0..8)
        .map(|at| sign_in("anna", &format!("wrong {at}")))
        .collect();
    check("it ends up closed", tries.last().copied(), Some(1909));
    check("for the right one too", sign_in("anna", "Another-1"), 1909);

    expect(&["user", "anna", "/delete"], 0, &[DONE]);
    check(
        "there is none left",
        sign_in("anna", "Another-1"),
        LOGON_FAILURE,
    );
    expect(&["user", "ana", PASSWORD, "/add"], 0, &[DONE]);
    let again = identifier("ana");
    // The group took one too.
    let is_new = again.is_ok_and(|sid| sid.ends_with(&1003u32.to_le_bytes()));
    check("identifiers are never used again", is_new, true);
    println!("accounts: {} wrong", WRONG.load(SeqCst));
}

/// `reg.exe`: whether it has worked, and what it says.
fn reg(arguments: &[&str]) -> (bool, String) {
    let output = Command::new("reg.exe").args(arguments).output();
    output.map_or((false, String::new()), |output| {
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        (output.status.success(), said)
    })
}

const KEY: &str = r"HKCU\Software\AccountsTest";
/// The same one for the others.
const KEY_BY_NAME: &str = r"HKU\S-1-5-21-0-0-0-1000\Software\AccountsTest";

fn isolation() {
    fs::write(SECRET, "secret").unwrap();
    fs::write(TEMPORARY, "secret").unwrap();
    // SAFETY: the name ends in a null. It stays open until the end.
    let event = unsafe { CreateEventW(0, 0, 0, wide("accounts-test").as_ptr()) };
    check("an event", event.is_null(), false);
    expect(&["user", "ana", PASSWORD, "/add"], 0, &[]);
    expect(&["user", "luis", PASSWORD, "/add"], 0, &[]);
    let (is_written, _) = reg(&["add", KEY, "/v", "whose", "/d", "usuario", "/f"]);
    check("writing in the registry", is_written, true);
    let key = saved_key(true);
    check("a key", key.is_ok(), true);
    check("a task", create_task(TASK), true);
    // The first one to wait is who creates what the rest wait for.
    check("the registry is quiet", watch_registry(), TIMEOUT);
    let code = run_as("ana", PASSWORD, &format!("other {}", std::process::id()));
    let result = fs::read_to_string(RESULT);
    print!("{}", result.as_deref().unwrap_or("it says nothing\r\n"));
    check("what the other one tried", code, Ok(0));
    check(
        "it did not change it",
        fs::read_to_string(SECRET).ok(),
        Some("secret".into()),
    );
    let (is_read, said) = reg(&["query", KEY, "/v", "whose"]);
    check(
        "its registry is the same",
        is_read && said.contains("usuario") && !said.contains("mine"),
        true,
    );
    check("and is deleted", reg(&["delete", KEY, "/f"]).0, true);
    check(
        "its task is there",
        schtasks(&["/query", "/tn", TASK]),
        true,
    );
    check(
        "deleting it",
        schtasks(&["/delete", "/tn", TASK, "/f"]),
        true,
    );
    // SAFETY: it is the one that it has just created.
    let deleted = key.map(|key| unsafe { NCryptDeleteKey(key, 0) });
    check("its key is there", deleted, Ok(0));
    // Two that are not administrators.
    check(
        "nor can a third one",
        run_as("luis", PASSWORD, "third"),
        Ok(0),
    );
    check(
        "another one's password is asked",
        run_as("ana", "no", "third"),
        Err(LOGON_FAILURE),
    );
    check(
        "an administrator can",
        fs::read_dir(r"C:\Users\ana").is_ok(),
        true,
    );
    println!("isolation: {} wrong", WRONG.load(SeqCst));
}

/// What the task of ana does each time that she signs in: the second one, it closes the desktop as soon
/// as it is there.
fn at_sign_in() {
    let times = fs::read_to_string(SIGNED_IN).unwrap_or_default() + "x";
    fs::write(SIGNED_IN, &times).expect("the file of the task");
    if times.len() == 2 {
        // It may not be there yet.
        for _ in 0..50 {
            let close = ["/f", "/im", "rust-shell.exe"];
            let done = Command::new("taskkill").args(close).output();
            if done.is_ok_and(|done| done.status.success()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
}

/// Before ana signs in, what there is that has to be there, or not, when she does.
fn leave() {
    const MINE: &str = r"C:\Pruebas\local_accounts.exe at-sign-in";
    expect(&["user", "ana", "Horse-7", "/add"], 0, &[]);
    expect(&["user", "usuario", "Horse-7"], 0, &[]);
    let task = ["/create", "/tn", TASK, "/tr", MINE, "/ru", "ana"];
    let task = [&task[..], &["/sc", "onlogon"]].concat();
    check("the task of ana", schtasks(&task), true);
    check("the service", is_running("LanmanServer"), true);
    _ = Command::new("cmd")
        .args(["/c", "echo secret| clip"])
        .status();
    // SAFETY: it takes nothing.
    let count = unsafe { CountClipboardFormats() };
    check("something is copied", count > 0, true);
    println!("leaving: {} wrong", WRONG.load(SeqCst));
}

fn is_running(service: &str) -> bool {
    let output = Command::new("sc").args(["query", service]).output();
    String::from_utf8_lossy(&output.expect("sc").stdout).contains("RUNNING")
}

/// What ana finds when she signs in.
fn arrive() {
    println!("arriving");
    // SAFETY: it takes nothing.
    let count = unsafe { CountClipboardFormats() };
    check("nothing is copied", count, 0);
    check("the service goes on", is_running("LanmanServer"), true);
    let times = || fs::read_to_string(SIGNED_IN).unwrap_or_default();
    for _ in 0..100 {
        if !times().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    check("her task has run once", times(), "x".into());
    if WRONG.load(SeqCst) != 0 {
        for (program, arguments) in [
            ("sc", &["query", "LanmanServer"][..]),
            ("schtasks", &["/query", "/tn", TASK, "/v", "/fo", "list"]),
            ("tasklist", &[]),
        ] {
            let output = Command::new(program).args(arguments).output();
            let output = output.expect("it does not open");
            let text = [output.stdout, output.stderr].concat();
            println!("{program}:\n{}", String::from_utf8_lossy(&text));
        }
    }
    println!("arriving: {} wrong", WRONG.load(SeqCst));
}

fn error_of<T>(result: io::Result<T>) -> u32 {
    result.map_or_else(|error| error.raw_os_error().unwrap_or(0) as u32, |_| 0)
}

/// The same without `kernel32.dll`.
fn open_directly(path: &str, access: u32) -> u32 {
    const SYNCHRONIZE: u32 = 0x10_0000;
    const WAITS: u32 = 0x20;
    const ANY_CASE: u32 = 0x40;
    let path: Vec<u16> = format!(r"\??\{path}").encode_utf16().collect();
    let name = Units {
        length: path.len() as u16 * 2,
        room: path.len() as u16 * 2,
        text: path.as_ptr(),
    };
    let attributes = Attributes {
        size: size_of::<Attributes>() as u32,
        root: null_mut(),
        name: &name,
        flags: ANY_CASE,
        security: 0,
        quality: 0,
    };
    let (mut file, mut status) = (null_mut(), [0; 2]);
    // SAFETY: everything lasts until the end of the call.
    unsafe {
        NtOpenFile(
            &mut file,
            access | SYNCHRONIZE,
            &attributes,
            &mut status,
            7,
            WAITS,
        )
    }
}

/// What a program of another user, without the rights of an administrator, cannot do.
fn other(owner: u32) {
    const STATUS_ACCESS_DENIED: u32 = 0xC000_0022;
    const READ_DATA: u32 = 1;
    const WRITE_DATA: u32 = 2;
    const DELETE: u32 = 0x1_0000;
    const WRITE_PERMISSIONS: u32 = 0x4_0000;
    let mut said = String::new();
    let mut denied = |what: &str, error: u32| said += &check(what, error, ACCESS_DENIED);
    denied("reading", error_of(fs::read(SECRET)));
    denied("writing", error_of(fs::write(SECRET, "changed")));
    denied("deleting", error_of(fs::remove_file(SECRET)));
    denied(
        "moving",
        error_of(fs::rename(SECRET, r"C:\Users\ana\stolen.txt")),
    );
    denied(
        "linking",
        error_of(fs::hard_link(SECRET, r"C:\Users\ana\linked.txt")),
    );
    denied("listing", error_of(fs::read_dir(r"C:\Users\usuario")));
    denied(
        "creating",
        error_of(fs::write(r"C:\Users\usuario\new.txt", "")),
    );
    denied(
        "a folder",
        error_of(fs::create_dir(r"C:\Users\usuario\new")),
    );
    denied("the temporary one", error_of(fs::read(TEMPORARY)));
    denied(
        "moving the folder",
        error_of(fs::rename(r"C:\Users\usuario", r"C:\Users\other")),
    );
    denied(
        "the accounts",
        error_of(fs::read(r"C:\Windows\keeper\accounts")),
    );
    denied(
        "the system",
        error_of(fs::write(r"C:\Windows\System32\new.dll", "")),
    );
    for (what, access) in [
        ("its memory", 0x10),
        ("writing in it", 0x28),
        ("a thread in it", 2),
        ("ending it", 1),
        ("its handles", 0x40),
    ] {
        // SAFETY: it only takes numbers.
        let process = unsafe { OpenProcess(access, 0, owner) };
        denied(what, if process.is_null() { last_error() } else { 0 });
    }
    // SAFETY: the name ends in a null.
    let event = unsafe { OpenEventW(2, 0, wide("accounts-test").as_ptr()) };
    denied("its event", if event.is_null() { last_error() } else { 0 });
    let (name, password) = (wide("usuario"), wide("x"));
    // SAFETY: `USER_INFO_1003` is a pointer to a text.
    let set =
        unsafe { NetUserSetInfo(null(), name.as_ptr(), 1003, &password.as_ptr(), null_mut()) };
    denied("the password of another one", set);

    let mut same = |what: &str, found: u32, expected: u32| said += &check(what, found, expected);
    for (what, path, access) in [
        ("directly, reading", SECRET, READ_DATA),
        ("directly, writing", SECRET, WRITE_DATA),
        ("directly, deleting", SECRET, DELETE),
        ("directly, its permissions", SECRET, WRITE_PERMISSIONS),
        ("directly, listing", r"C:\Users\usuario", READ_DATA),
        (
            "directly, the accounts",
            r"C:\Windows\keeper\accounts",
            READ_DATA,
        ),
    ] {
        same(what, open_directly(path, access), STATUS_ACCESS_DENIED);
    }
    same(
        "its own folder",
        error_of(fs::write(r"C:\Users\ana\mine.txt", "mine")),
        0,
    );
    same("the folder of all", error_of(fs::read_dir(r"C:\Users")), 0);
    same(
        "the programs",
        error_of(fs::read(r"C:\Windows\System32\cmd.exe")),
        0,
    );
    same(
        "its password",
        change_password("ana", PASSWORD, "Another-1"),
        0,
    );
    same("and back", change_password("ana", "Another-1", PASSWORD), 0);
    let mut registry = |what: &str, arguments: &[&str], expected: bool| {
        said += &check(what, reg(arguments).0, expected);
    };
    registry("not its registry", &["query", KEY], false);
    registry("nor by its name", &["query", KEY_BY_NAME], false);
    let add = ["add", KEY_BY_NAME, "/v", "whose", "/d", "mine", "/f"];
    registry("nor writing in it", &add, false);
    let add = ["add", KEY, "/v", "whose", "/d", "mine", "/f"];
    registry("its own registry", &add, true);
    registry("and reading it", &["query", KEY, "/v", "whose"], true);
    for file in ["registro.0", "registro.1"] {
        let path = format!(r"C:\Windows\System32\config\users\1000\{file}");
        // One of the two may not be there.
        let error = error_of(fs::read(path));
        said += &check(file, [2, ACCESS_DENIED].contains(&error), true);
    }
    const BAD_KEYSET: u32 = 0x8009_0016;
    said += &check("its key", saved_key(false).err(), Some(BAD_KEYSET));
    said += &check("its own with that name", saved_key(true).is_ok(), true);
    let mut task = |what: &str, is_done: bool, expected: bool| {
        said += &check(what, is_done, expected);
    };
    task(
        "deleting its task",
        schtasks(&["/delete", "/tn", TASK, "/f"]),
        false,
    );
    let change = ["/change", "/tn", TASK, "/tr", "cmd /c echo"];
    task("changing it", schtasks(&change), false);
    task("running it", schtasks(&["/run", "/tn", TASK]), false);
    task("a task of its own", create_task("accounts-ana"), true);
    let mut of_another = vec!["/create", "/tn", "accounts-other", "/tr", "cmd /c ver"];
    of_another.extend(["/sc", "daily", "/st", "21:00", "/ru", "usuario"]);
    task("one that runs as another", schtasks(&of_another), false);
    of_another.pop();
    of_another.push("SYSTEM");
    task("or as the system", schtasks(&of_another), false);
    task(
        "and it is deleted",
        schtasks(&["/delete", "/tn", "accounts-ana", "/f"]),
        true,
    );
    let (share, _) = net(&["use", r"\\10.0.2.2\files", "x", "/user:y"]);
    task("the connections are not its own", share == 0, false);
    said += &check("the registry is quiet", watch_registry(), TIMEOUT);
    let variable = |name: &str| env::var(name).unwrap_or_default();
    said += &check("its name", user_name(), "ana".into());
    said += &check("USERNAME", variable("USERNAME"), "ana".into());
    said += &check(
        "USERPROFILE",
        variable("USERPROFILE"),
        r"C:\Users\ana".into(),
    );
    let temporary = env::temp_dir().join("one.txt");
    said += &check("TEMP", fs::write(temporary, "").is_ok(), true);
    fs::write(RESULT, said).unwrap();
}

/// Opens `lusrmgr.msc`, as whoever writes its name in `cmd`, and waits until it is closed. What is done
/// in it comes from outside, with the keyboard: an account and a group that has it, which gets another
/// name; then, the account is disabled, and the one that windrost comes with is not deleted.
fn window() {
    let mut cmd = Command::new("cmd")
        .args(["/c", "lusrmgr.msc"])
        .spawn()
        .unwrap();
    wait_window(true);
    println!("users window: open");
    // The keys that follow each change wait for it: how long it takes depends on the computer.
    for (said, command, word) in [
        ("there is a user", ["user", "eva"], "Eva Prueba"),
        ("there is a group", ["localgroup", "readers"], "eva"),
        ("it has another name", ["localgroup", "lectores"], "eva"),
        (
            "it is disabled",
            ["user", "eva"],
            "Account active               No",
        ),
    ] {
        const TRIES: u32 = 300;
        for _ in 0..TRIES {
            if net(&command).1.contains(word) {
                println!("users window: {said}");
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
    wait_window(false);
    let _ = cmd.wait();
    let words = [
        "Eva Prueba",
        "Writes",
        "Account active               No",
        "Password required            Yes",
        "*Users",
        "*lectores",
    ];
    expect(&["user", "eva"], 0, &words);
    expect(&["localgroup", "lectores"], 0, &["All who read", "eva"]);
    expect(&["localgroup", "readers"], 2, &[]);
    expect(&["user", "usuario"], 0, &["*Administrators"]);
    println!("users window: {} wrong", WRONG.load(SeqCst));
}

/// The registry as windrost 0.3.0 left it, with what belongs to the user among the rest.
mod old {
    const CONFIG: &str = r"C:\Windows\System32\config";
    /// The fixed keys `HKCU\Software` and `HKLM\SOFTWARE`, and the first ones of the programs.
    const USER_SOFTWARE: u64 = 5;
    const MACHINE_SOFTWARE: u64 = 4;
    const FIRST: u64 = 16;

    fn sum(start: u64, data: &[u8]) -> u64 {
        data.iter().fold(start, |sum, &byte| {
            (sum ^ byte as u64).wrapping_mul(0x0100_0000_01B3)
        })
    }

    fn put(target: &mut Vec<u8>, text: &str, end: &[u8]) {
        let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let size = (units.len() + end.len()) as u32;
        target.extend(size.to_le_bytes());
        target.extend(units);
        target.extend(end);
    }

    fn create(target: &mut Vec<u8>, id: u64, parent: u64, name: &str) {
        target.push(2);
        target.extend(id.to_le_bytes());
        target.extend(parent.to_le_bytes());
        target.push(0);
        target.extend(0i64.to_le_bytes());
        put(target, name, &[]);
        put(target, "", &[]);
    }

    fn set(target: &mut Vec<u8>, id: u64, name: &str, text: &str) {
        const SZ: u32 = 1;
        target.push(4);
        target.extend(id.to_le_bytes());
        target.extend(SZ.to_le_bytes());
        put(target, name, &[]);
        put(target, text, &[0; 2]);
    }

    /// Which of the two files there is.
    pub fn file() -> String {
        let paths = [0, 1].map(|at| format!(r"{CONFIG}\registro.{at}"));
        let found = paths
            .iter()
            .find(|path| std::fs::exists(path).unwrap_or(false));
        found.unwrap_or(&paths[0]).clone()
    }

    /// Puts it in the place of the one that there is.
    pub fn write(value: &str) -> std::io::Result<()> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        // Higher than that of any other one: they start from the time, since 1601.
        let generation = 0x0300_0000_0000_0000 + now.unwrap().as_nanos() as u64 / 100;
        let mut data = b"mi-os registro 2".to_vec();
        data.extend(generation.to_le_bytes());
        let mut check = sum(0xCBF2_9CE4_8422_2325, &data);
        data.extend(check.to_le_bytes());
        // Two blocks, as the copy and a change of later.
        let (mut first, mut second) = (Vec::new(), Vec::new());
        create(&mut first, FIRST, USER_SOFTWARE, "OldUser");
        set(&mut first, FIRST, "value", "first");
        create(&mut first, FIRST + 1, MACHINE_SOFTWARE, "OldMachine");
        set(&mut first, FIRST + 1, "value", value);
        create(&mut second, FIRST + 2, FIRST, "Inside");
        set(&mut second, FIRST + 2, "value", value);
        set(&mut second, FIRST, "value", value);
        for block in [first, second] {
            let size = (block.len() as u32).to_le_bytes();
            check = sum(sum(check, &size), &block);
            data.extend(size);
            data.extend(check.to_le_bytes());
            data.extend(block);
        }
        data.resize(64 << 10, 0);
        std::fs::write(file(), data)
    }

    /// Whether the shared journal says this text, and its version.
    pub fn look(text: &str) -> (bool, u8) {
        let data = std::fs::read(file()).unwrap_or_default();
        let text: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let version = data.get(15).copied().unwrap_or(0);
        (data.windows(text.len()).any(|one| one == text), version)
    }
}

/// What an update from a version with a single user does with the registry. It restarts the machine
/// in the middle.
fn upgrade() {
    const STEP: &str = r"C:\Temp\accounts-upgrade.txt";
    let value_of = |key: &str| {
        let (_, text) = reg(&["query", key, "/v", "value"]);
        let last = text.lines().find(|line| line.contains("REG_SZ"));
        let last = last.and_then(|line| line.split_whitespace().last());
        last.unwrap_or("nothing").to_owned()
    };
    let check_all = |when: &str, value: &str| {
        for key in [
            r"HKCU\Software\OldUser",
            r"HKCU\Software\OldUser\Inside",
            r"HKLM\SOFTWARE\OldMachine",
            r"HKU\S-1-5-21-0-0-0-1000\Software\OldUser",
        ] {
            check(&format!("{when}, {key}"), value_of(key), value.into());
        }
    };
    if fs::exists(STEP).unwrap_or(false) {
        check_all("after restarting", "second");
        let new = value_of(r"HKCU\Software\NewUser");
        check("what was added", new, "added".into());
        check("the shared one", old::look("OldUser"), (false, b'3'));
        println!("upgrade: {} wrong", WRONG.load(SeqCst));
        let _ = Command::new("shutdown").args(["/s", "/t", "0"]).status();
        return;
    }
    let add = || {
        let key = r"HKCU\Software\NewUser";
        reg(&["add", key, "/v", "value", "/d", "added", "/f"]).0
    };
    for value in ["first-time", "second"] {
        // The second time there already is one of the user: it is as if the power had been cut before
        // the shared one was written. What counts is still the old one.
        check("putting the old one", old::write(value).is_ok(), true);
        check("it is the old one", old::look("OldUser"), (true, b'2'));
        check_all("the old one", value);
        // Nobody else can read it from then on, before anything is written.
        check("reading is enough", old::look("OldUser"), (false, b'3'));
        check("adding to it", add(), true);
        check("apart", old::look("OldUser"), (false, b'3'));
        check("the machine is in it", old::look("OldMachine").0, true);
        check_all("apart", value);
    }
    fs::write(STEP, "").unwrap();
    if WRONG.load(SeqCst) == 0 {
        let _ = Command::new("shutdown").args(["/r", "/t", "0"]).status();
    }
}

fn wait_window(is_open: bool) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    }
    let class = wide("MMCMainFrame");
    // SAFETY: the name ends in a null.
    while (unsafe { FindWindowW(class.as_ptr(), null()) } != 0) != is_open {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Looks at a file that Windows does not have, and not at the registry.
fn is_mios() -> bool {
    cfg!(windows) && fs::exists(r"C:\Windows\System32\zonas.txt").unwrap_or(false)
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    // Before anything else: the accounts of Windows are not touched.
    if !is_mios() {
        println!("This test can only be done in windrost.");
        return ExitCode::from(2);
    }
    match arguments[..] {
        [] => accounts(),
        ["isolation"] => isolation(),
        ["window"] => window(),
        ["upgrade"] => upgrade(),
        ["leave"] => leave(),
        ["arrive"] => arrive(),
        ["at-sign-in"] => at_sign_in(),
        ["other", owner] => other(owner.parse().unwrap()),
        ["third"] => {
            check("another one's", error_of(fs::read(RESULT)), ACCESS_DENIED);
            check(
                "the list of another one",
                error_of(fs::read_dir(r"C:\Users\ana")),
                ACCESS_DENIED,
            );
        }
        _ => return ExitCode::from(2),
    }
    ExitCode::from(WRONG.load(SeqCst).min(255) as u8)
}
