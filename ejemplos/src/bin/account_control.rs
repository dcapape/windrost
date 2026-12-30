//! Test of User Account Control: what a program without the rights of an administrator can do, how
//! it asks for them and what it gets. It changes the registry, so it is only for mi-os: it must
//! never be among the ones that are compared with Windows. Whoever runs it answers the questions
//! with the keyboard.

#[path = "../question.rs"]
mod question;

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode};
use std::ptr::null;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::{env, fs, io, thread};

const SETTINGS: &str = r"C:\Windows\System32\UserAccountControlSettings.exe";
const USER: usize = 0x8000_0001;
const MACHINE: usize = 0x8000_0002;
const POLICY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
const OWN: &str = r"Software\mi-os-account-control";
const ACCESS_DENIED: i32 = 5;
const ELEVATION_REQUIRED: i32 = 740;
const CANCELLED: i32 = 1223;

/// `SHELLEXECUTEINFOW`.
#[repr(C)]
struct Information {
    size: u32,
    mask: u32,
    window: usize,
    verb: *const u16,
    file: *const u16,
    arguments: *const u16,
    folder: *const u16,
    show: i32,
    instance: usize,
    others: [usize; 5],
    process: usize,
}

const _: () = assert!(size_of::<Information>() == 112);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: usize) -> i32;
    fn GetExitCodeProcess(process: usize, code: *mut u32) -> i32;
    fn GetProcAddress(library: usize, name: *const i8) -> *const c_void;
    fn LoadLibraryW(name: *const u16) -> usize;
    fn TerminateProcess(process: usize, code: u32) -> i32;
    fn WaitForSingleObject(handle: usize, ms: u32) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn CreateProcessAsUserW(
        token: usize,
        program: *const u16,
        line: *mut u16,
        process_security: usize,
        thread_security: usize,
        inherit: i32,
        flags: u32,
        environment: usize,
        folder: *const u16,
        startup: *const [usize; 13],
        created: *mut [usize; 3],
    ) -> i32;
    fn DuplicateTokenEx(
        token: usize,
        access: u32,
        security: usize,
        level: u32,
        kind: u32,
        copy: *mut usize,
    ) -> i32;
    fn GetTokenInformation(
        token: usize,
        class: u32,
        data: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn ImpersonateLoggedOnUser(token: usize) -> i32;
    fn OpenProcessToken(process: usize, access: u32, token: *mut usize) -> i32;
    fn RegCloseKey(key: usize) -> u32;
    fn RegCreateKeyExW(
        key: usize,
        path: *const u16,
        reserved: u32,
        class: usize,
        options: u32,
        access: u32,
        security: usize,
        result: *mut usize,
        disposition: usize,
    ) -> u32;
    fn RegDeleteTreeW(key: usize, path: *const u16) -> u32;
    fn RegDeleteKeyValueW(key: usize, path: *const u16, name: *const u16) -> u32;
    fn RegFlushKey(key: usize) -> u32;
    fn RegGetValueW(
        key: usize,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: usize,
        data: *mut u32,
        size: *mut u32,
    ) -> u32;
    fn RegOpenKeyExW(
        key: usize,
        path: *const u16,
        options: u32,
        access: u32,
        new: *mut usize,
    ) -> u32;
    fn RegRenameKey(key: usize, path: *const u16, name: *const u16) -> u32;
    fn RegSetKeyValueW(
        key: usize,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const c_void,
        size: u32,
    ) -> u32;
    fn SetTokenInformation(token: usize, class: u32, data: *const usize, size: u32) -> i32;
}

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, Relaxed);
        println!("WRONG: {what}: {found:?}, and not {expected:?}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn last_error() -> i32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(-1)
}

fn code<T>(result: io::Result<T>) -> i32 {
    result.map_or_else(|error| error.raw_os_error().unwrap_or(-1), |_| 0)
}

// --- Credentials ---

fn own_token() -> usize {
    const EVERYTHING: u32 = 0xF_01FF;
    let mut token = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { OpenProcessToken(usize::MAX, EVERYTHING, &mut token) };
    token
}

fn about<const SIZE: usize>(token: usize, class: u32) -> Option<[u8; SIZE]> {
    let (mut data, mut needed) = ([0; SIZE], 0);
    // SAFETY: what fits is stated.
    let done = unsafe {
        let data = data.as_mut_ptr().cast();
        GetTokenInformation(token, class, data, SIZE as u32, &mut needed)
    };
    (done != 0).then_some(data)
}

fn elevation(token: usize) -> (Option<u32>, Option<u32>) {
    const TYPE: u32 = 18;
    const IS_ELEVATED: u32 = 20;
    let get = |class| about(token, class).map(u32::from_le_bytes);
    (get(TYPE), get(IS_ELEVATED))
}

/// Opens this same program as the desktop opens the others, and waits for it.
fn run_as_user() -> u32 {
    const MEDIUM: u32 = 0x2000;
    const INTEGRITY: u32 = 25;
    let mut sid = [1u8, 1, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0];
    sid[8..].copy_from_slice(&MEDIUM.to_le_bytes());
    let label = [sid.as_ptr() as usize, 0x20];
    let program = env::current_exe().unwrap();
    let mut line = wide(&format!("\"{}\" user", program.display()));
    let (mut token, mut created, mut code) = (0, [0; 3], 99);
    let mut startup = [0; 13];
    startup[0] = 104;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        DuplicateTokenEx(own_token(), 0xF_01FF, 0, 2, 1, &mut token);
        SetTokenInformation(token, INTEGRITY, label.as_ptr(), 16);
        let line = line.as_mut_ptr();
        let none = null();
        if CreateProcessAsUserW(
            token,
            none,
            line,
            0,
            0,
            1,
            0,
            0,
            none,
            &startup,
            &mut created,
        ) == 0
        {
            println!("WRONG: it does not open: {}", last_error());
            return code;
        }
        WaitForSingleObject(created[0], u32::MAX);
        GetExitCodeProcess(created[0], &mut code);
    }
    code
}

fn credentials() {
    const LINKED: u32 = 19;
    let own = own_token();
    check("own credentials", elevation(own), (Some(3), Some(0)));
    let linked = about(own, LINKED).map_or(0, usize::from_le_bytes);
    check(
        "those of the administrator",
        elevation(linked),
        (Some(2), Some(1)),
    );
    let mut copy = 0;
    // SAFETY: the pointer is valid during the calls.
    unsafe {
        let acts = ImpersonateLoggedOnUser(linked) != 0;
        check(
            "acting with them",
            acts && elevation(own_token()).0 == Some(2),
            false,
        );
        let copies = DuplicateTokenEx(linked, 0xF_01FF, 0, 2, 1, &mut copy) != 0;
        check("copying them", copies, false);
    }
}

// --- The registry ---

fn set(root: usize, path: &str, name: &str, value: u32) -> i32 {
    const DWORD: u32 = 4;
    let (path, name) = (wide(path), wide(name));
    // SAFETY: the texts end in a null and the size is that of the number.
    unsafe {
        let data = (&raw const value).cast();
        RegSetKeyValueW(root, path.as_ptr(), name.as_ptr(), DWORD, data, 4) as i32
    }
}

fn get(root: usize, path: &str, name: &str) -> Option<u32> {
    const ONLY_DWORD: u32 = 0x10;
    let (path, name, mut value, mut size) = (wide(path), wide(name), 0, 4);
    // SAFETY: the texts end in a null and what fits is stated.
    let status = unsafe {
        let (path, name) = (path.as_ptr(), name.as_ptr());
        RegGetValueW(root, path, name, ONLY_DWORD, 0, &mut value, &mut size)
    };
    (status == 0).then_some(value)
}

fn open(root: usize, path: &str, access: u32) -> Result<usize, u32> {
    let (path, mut key) = (wide(path), 0);
    // SAFETY: the text ends in a null.
    match unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, access, &mut key) } {
        0 => Ok(key),
        error => Err(error),
    }
}

fn registry() {
    const READ: u32 = 0x2_0019;
    const WRITE: u32 = 0x2_0006;
    const MAXIMUM: u32 = 0x200_0000;
    check("writing for the user", set(USER, OWN, "first", 1), 0);
    check("reading it", get(USER, OWN, "first"), Some(1));
    // All at once, as many programs would.
    let threads: Vec<_> = (0..4)
        .map(|thread| {
            thread::spawn(move || {
                (0..50).all(|at| set(USER, &format!(r"{OWN}\{thread}\{at}"), "value", at) == 0)
            })
        })
        .collect();
    let all = threads.into_iter().all(|thread| thread.join().unwrap());
    check("several at the same time", all, true);
    let whole = (0..4).all(|thread| {
        (0..50).all(|at| get(USER, &format!(r"{OWN}\{thread}\{at}"), "value") == Some(at))
    });
    check("and it is all there", whole, true);
    let [parent, old, new] = [OWN, "1", "renamed"].map(wide);
    let name = wide("first");
    // SAFETY: the texts end in a null.
    unsafe {
        let mut key = 0;
        RegOpenKeyExW(USER, parent.as_ptr(), 0, READ | WRITE | 0x1_0000, &mut key);
        check("renaming", RegRenameKey(key, old.as_ptr(), new.as_ptr()), 0);
        let renamed = get(USER, &format!(r"{OWN}\renamed\49"), "value");
        check("with what it had", renamed, Some(49));
        check("saving to the disk", RegFlushKey(key), 0);
        let deleted = RegDeleteKeyValueW(USER, parent.as_ptr(), name.as_ptr());
        check("deleting a value", deleted, 0);
        check("it is not there", get(USER, OWN, "first"), None);
        RegCloseKey(key);
        check("deleting it all", RegDeleteTreeW(USER, parent.as_ptr()), 0);
        check("nothing is left", open(USER, OWN, READ), Err(2));

        check(
            "reading what belongs to the computer",
            get(MACHINE, POLICY, "EnableLUA"),
            Some(1),
        );
        check(
            "writing it",
            set(MACHINE, POLICY, "EnableLUA", 0),
            ACCESS_DENIED,
        );
        check(
            "opening it for writing",
            open(MACHINE, POLICY, WRITE),
            Err(5),
        );
        let key = open(MACHINE, POLICY, MAXIMUM);
        check("opening it for what there is", key.is_ok(), true);
        let empty = wide("");
        let data = (&raw const WRONG).cast();
        let status = RegSetKeyValueW(key.unwrap_or(0), empty.as_ptr(), name.as_ptr(), 4, data, 4);
        check("which is not writing", status, 5);
        let (path, mut key) = (wide(r"SOFTWARE\mi-os-account-control"), 0);
        let created = RegCreateKeyExW(MACHINE, path.as_ptr(), 0, 0, 0, READ, 0, &mut key, 0) as i32;
        check("creating a key in it", created, ACCESS_DENIED);
        let classes = wide(r"Software\Classes\.mi-os-account-control");
        let created =
            RegCreateKeyExW(USER, classes.as_ptr(), 0, 0, 0, WRITE, 0, &mut key, 0) as i32;
        check("a type of file for the user", created, 0);
        RegCloseKey(key);
        RegDeleteTreeW(USER, classes.as_ptr());
    }
    check("still the same", get(MACHINE, POLICY, "EnableLUA"), Some(1));
}

// --- Files ---

fn files() {
    let write = |path: &str| {
        let result = code(fs::write(path, "account control"));
        let _ = fs::remove_file(path);
        result
    };
    for path in [
        r"C:\Windows\account-control.txt",
        r"C:\Windows\System32\consent.exe",
        r"C:\Program Files\account-control.txt",
        r"C:\account-control.txt",
        r"C:\ProgramData\Microsoft\Windows\Start Menu\account-control.txt",
    ] {
        check(path, write(path), ACCESS_DENIED);
    }
    let profile = env::var("USERPROFILE").unwrap();
    check(
        "in the user's folder",
        write(&format!(r"{profile}\account-control.txt")),
        0,
    );
    let _ = fs::create_dir(r"C:\account-control");
    check(
        "in its own folder",
        write(r"C:\account-control\file.txt"),
        0,
    );
    check(
        "deleting it",
        code(fs::remove_dir(r"C:\account-control")),
        0,
    );
    check(
        "moving the user's folder",
        code(fs::rename(profile, r"C:\Users\another")),
        ACCESS_DENIED,
    );
}

// --- Asking ---

struct Process(usize);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: it belongs to this object.
        unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    fn wait(&self) -> u32 {
        let mut code = 99;
        // SAFETY: the handle is valid.
        unsafe {
            WaitForSingleObject(self.0, 60_000);
            GetExitCodeProcess(self.0, &mut code);
        }
        code
    }
}

fn function(library: &str, name: &std::ffi::CStr) -> *const c_void {
    let library = wide(library);
    // SAFETY: the texts end in a null.
    unsafe { GetProcAddress(LoadLibraryW(library.as_ptr()), name.as_ptr().cast()) }
}

fn shell(verb: &str, file: &str, arguments: &str) -> Result<Process, i32> {
    type Execute = unsafe extern "system" fn(*mut Information) -> i32;
    const KEEP_PROCESS: u32 = 0x40;
    let [verb, file, arguments] = [verb, file, arguments].map(wide);
    let mut information = Information {
        size: size_of::<Information>() as u32,
        mask: KEEP_PROCESS,
        window: 0,
        verb: verb.as_ptr(),
        file: file.as_ptr(),
        arguments: arguments.as_ptr(),
        folder: null(),
        show: 1,
        instance: 0,
        others: [0; 5],
        process: 0,
    };
    // SAFETY: it is the signature of that function, and the texts end in a null.
    unsafe {
        let execute = function("shell32.dll", c"ShellExecuteExW");
        match std::mem::transmute::<*const c_void, Execute>(execute)(&mut information) {
            0 => Err(last_error()),
            _ => Ok(Process(information.process)),
        }
    }
}

fn report_path() -> String {
    format!(
        r"{}\account-control-report.txt",
        env::var("USERPROFILE").unwrap()
    )
}

/// What this program says when it has the rights of an administrator.
fn elevated() -> ExitCode {
    let mut report = Vec::new();
    report.push(format!("{:?}", elevation(own_token())));
    report.push(format!(
        "computer {}",
        set(MACHINE, POLICY, "account-control", 7)
    ));
    let file = r"C:\Windows\account-control.txt";
    report.push(format!("file {}", code(fs::write(file, "x"))));
    let _ = fs::remove_file(file);
    report.push(format!("variable {:?}", env::var("ACCOUNT_CONTROL").ok()));
    let folder = env::current_dir().unwrap_or_default();
    report.push(format!("folder {}", folder.display()));
    fs::write(report_path(), report.join("\n")).unwrap();
    ExitCode::from(42)
}

fn asking() {
    let own = env::current_exe().unwrap().display().to_string();
    check(
        "one that needs them",
        code(Command::new(SETTINGS).spawn()),
        ELEVATION_REQUIRED,
    );
    const SUSPENDED: u32 = 4;
    let layered = Command::new(SETTINGS)
        .env("__COMPAT_LAYER", "RunAsInvoker")
        .creation_flags(SUSPENDED)
        .spawn();
    // The variable that counts is that of whoever opens it.
    check(
        "saying it to the new one",
        code(layered),
        ELEVATION_REQUIRED,
    );
    // SAFETY: there are no other threads looking at them.
    unsafe { env::set_var("__COMPAT_LAYER", "RunAsInvoker") };
    let mut layered = Command::new(SETTINGS).creation_flags(SUSPENDED).spawn();
    unsafe { env::remove_var("__COMPAT_LAYER") };
    check("one that is said not to", layered.is_ok(), true);
    if let Ok(child) = &mut layered {
        let _ = child.kill();
    }
    let layers = r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";
    let (path, name, value) = (wide(layers), wide(&own), wide("~ RUNASADMIN"));
    // SAFETY: the texts end in a null.
    unsafe {
        let size = value.len() as u32 * 2;
        RegSetKeyValueW(
            USER,
            path.as_ptr(),
            name.as_ptr(),
            1,
            value.as_ptr().cast(),
            size,
        );
        let asked = code(Command::new(&own).arg("nothing").spawn());
        check("one that the user wants so", asked, ELEVATION_REQUIRED);
        RegDeleteTreeW(USER, path.as_ptr());
    }

    // SAFETY: as before.
    unsafe { env::set_var("ACCOUNT_CONTROL", "from the program") };
    let _ = fs::remove_file(report_path());
    let refused = shell("runas", &own, "elevated").map(drop);
    check("the user says no", refused, Err(CANCELLED));
    check(
        "it has not been opened",
        fs::exists(report_path()).unwrap(),
        false,
    );
    match shell("runas", &own, "elevated") {
        Err(error) => check("the user says yes", error, 0),
        Ok(process) => {
            // SAFETY: the handle is valid.
            let ends = unsafe { TerminateProcess(process.0, 1) } != 0;
            check("ending it", ends, false);
            check("it has been opened", process.wait(), 42);
            let folder = env::current_dir().unwrap();
            let expected = format!(
                "(Some(2), Some(1))\ncomputer 0\nfile 0\nvariable None\nfolder {}",
                folder.display()
            );
            check(
                "with everything",
                fs::read_to_string(report_path()).unwrap(),
                expected,
            );
            let _ = fs::remove_file(report_path());
        }
    }
    check(
        "what it wrote",
        get(MACHINE, POLICY, "account-control"),
        Some(7),
    );
    // In this console, but without reading from it.
    let output = Command::new("sudo")
        .args(["-D", &own, "say", "two words"])
        .output();
    let output = output.unwrap();
    print!("{}", String::from_utf8_lossy(&output.stderr));
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    check("sudo", text.trim(), "elevated: Some(2) two words, input 0");
    check("its code", output.status.code(), Some(3));
    let output = Command::new("sudo")
        .args(["-D", &own, "policy", "0"])
        .status();
    check("no longer asking", code(output), 0);
    let asked = question::asked();
    let output = Command::new("sudo")
        .args(["-D", &own, "policy", "5"])
        .status();
    check("without a question", code(output), 0);
    check("none has come up", question::asked(), asked);
    check(
        "asking again",
        get(MACHINE, POLICY, "ConsentPromptBehaviorAdmin"),
        Some(5),
    );
}

fn user() -> ExitCode {
    question::watch();
    credentials();
    registry();
    files();
    asking();
    check("nobody else has answered", question::is_broken(), false);
    check("questions", question::asked(), 4);
    ExitCode::from(WRONG.load(Relaxed).min(98) as u8)
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["user"] => user(),
        ["elevated"] => elevated(),
        ["say", what] => {
            let mut text = String::new();
            let read = io::stdin().read_line(&mut text).unwrap_or(99);
            println!(
                "elevated: {:?} {what}, input {read}",
                elevation(own_token()).0
            );
            ExitCode::from(3)
        }
        ["policy", value] => {
            let value = value.parse().unwrap();
            ExitCode::from(set(MACHINE, POLICY, "ConsentPromptBehaviorAdmin", value) as u8)
        }
        [] => {
            check(
                "credentials of the test",
                elevation(own_token()),
                (Some(2), Some(1)),
            );
            let wrong = run_as_user() + WRONG.load(Relaxed);
            println!("account control: {wrong} wrong");
            ExitCode::SUCCESS
        }
        _ => ExitCode::FAILURE,
    }
}
