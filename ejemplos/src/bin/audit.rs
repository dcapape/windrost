//! Test of the audit: what is noted in the security log about files and keys, with `auditpol`, the
//! rules of each one and the functions of `advapi32`. It changes the policy, permissions and the
//! registry, so it is only for windrost: it must never be among the ones that are compared with
//! Windows.

#[path = "../limited.rs"]
mod limited;

use std::ffi::c_void;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Duration;
use std::{env, fs, io, thread};

const FOLDER: &str = r"C:\Users\usuario\audited";
const KEPT: &str = r"C:\Users\usuario\audited-kept";
const KEY: &str = r"SOFTWARE\mi-os-audit";
const KEPT_KEY: &str = r"SOFTWARE\mi-os-audit-kept";
const HKLM: usize = 0xFFFF_FFFF_8000_0002;
const AUDIT: u32 = 8;
const PROTECT: u32 = 0x4000_0000;
const LOW: u32 = 0x1000;
const DENIED: u32 = 5;
const NO_PRIVILEGE: u32 = 1314;
const SYSTEM_SECURITY: u32 = 0x100_0000;
const FILE: u32 = 1;
const REGISTRY: u32 = 4;

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AdjustTokenPrivileges(
        token: isize,
        disable: i32,
        new: *const [u32; 4],
        size: u32,
        old: usize,
        needed: usize,
    ) -> i32;
    fn AuditFree(block: *mut c_void);
    fn AuditLookupSubCategoryNameW(guid: *const [u8; 16], name: *mut *mut u16) -> u8;
    fn AuditQuerySystemPolicy(all: *const [u8; 16], count: u32, found: *mut *mut Policy) -> u8;
    fn AuditSetSystemPolicy(all: *const Policy, count: u32) -> u8;
    fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
        descriptor: *const c_void,
        revision: u32,
        parts: u32,
        text: *mut *mut u16,
        size: *mut u32,
    ) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn GetNamedSecurityInfoW(
        name: *const u16,
        kind: u32,
        parts: u32,
        owner: usize,
        group: usize,
        list: usize,
        audit: usize,
        descriptor: *mut *mut c_void,
    ) -> u32;
    fn GetSecurityDescriptorSacl(
        descriptor: *const c_void,
        is_there: *mut i32,
        list: *mut *mut c_void,
        is_default: *mut i32,
    ) -> i32;
    fn ImpersonateSelf(level: u32) -> i32;
    fn LookupPrivilegeValueW(system: usize, name: *const u16, id: *mut u32) -> i32;
    fn OpenProcessToken(process: isize, access: u32, token: *mut isize) -> i32;
    fn OpenThreadToken(thread: isize, access: u32, own: i32, token: *mut isize) -> i32;
    fn RegCloseKey(key: usize) -> u32;
    fn RegCreateKeyExW(
        key: usize,
        name: *const u16,
        reserved: u32,
        class: usize,
        options: u32,
        access: u32,
        security: usize,
        target: *mut usize,
        done: usize,
    ) -> u32;
    fn RegDeleteTreeW(key: usize, name: *const u16) -> u32;
    fn RegDeleteValueW(key: usize, name: *const u16) -> u32;
    fn RegOpenKeyExW(
        key: usize,
        name: *const u16,
        options: u32,
        access: u32,
        target: *mut usize,
    ) -> u32;
    fn RegSetValueExW(
        key: usize,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn RevertToSelf() -> i32;
    fn SetNamedSecurityInfoW(
        name: *const u16,
        kind: u32,
        parts: u32,
        owner: usize,
        group: usize,
        list: usize,
        audit: *const c_void,
    ) -> u32;
    fn SetTokenInformation(token: isize, class: u32, data: *const c_void, size: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: isize) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Policy {
    subcategory: [u8; 16],
    setting: u32,
    category: [u8; 16],
}

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, Relaxed);
        println!("{what}: WRONG, {found:?} and not {expected:?}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn run(program: &str, arguments: &[&str]) -> (i32, String) {
    match Command::new(program).args(arguments).output() {
        Ok(output) => {
            let whole = [&output.stdout[..], &output.stderr[..]].concat();
            let text = String::from_utf8_lossy(&whole).trim().replace("\r\n", "\n");
            (output.status.code().unwrap_or(-1), text)
        }
        Err(error) => (-1, error.to_string()),
    }
}

/// Does something with the rights of a program of that level.
fn with<T>(level: u32, action: impl FnOnce() -> T) -> T {
    const LEVEL: u32 = 25;
    let mut token = 0;
    let sid = [1u8, 1, 0, 0, 0, 0, 0, 16, 0, (level >> 8) as u8, 0, 0];
    let label = [sid.as_ptr() as u64, 0x20];
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        assert!(ImpersonateSelf(2) != 0);
        assert!(OpenThreadToken(-2, 0x88, 1, &mut token) != 0);
        assert!(SetTokenInformation(token, LEVEL, label.as_ptr().cast(), 16) != 0);
        CloseHandle(token);
    }
    let result = action();
    // SAFETY: it has no requirements.
    unsafe { RevertToSelf() };
    result
}

/// Turns `SeSecurityPrivilege` on or off, which nobody has on at first.
fn privilege(is_on: bool) {
    let (mut token, mut new) = (0, [1, 0, 0, if is_on { 2 } else { 0 }]);
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        LookupPrivilegeValueW(0, wide("SeSecurityPrivilege").as_ptr(), &mut new[1]);
        // Being able to look at them is not needed.
        OpenProcessToken(-1, 0x20, &mut token);
        AdjustTokenPrivileges(token, 0, &new, 0, 0, 0);
        CloseHandle(token);
    }
}

/// The rules of the audit, as text.
fn rules(name: &str, kind: u32) -> String {
    let (mut descriptor, mut text) = (null_mut(), null_mut());
    // SAFETY: the pointers are valid during the calls, and the text ends in a null.
    unsafe {
        let name = wide(name);
        let error = GetNamedSecurityInfoW(name.as_ptr(), kind, AUDIT, 0, 0, 0, 0, &mut descriptor);
        if error != 0 {
            return format!("error {error}");
        }
        let none = null_mut();
        ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, 1, AUDIT, &mut text, none);
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

fn set_rules(name: &str, kind: u32, text: &str, more: u32) -> u32 {
    let (mut descriptor, mut list) = (null_mut(), null_mut());
    let (mut is_there, mut is_default) = (0, 0);
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(text).as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        );
        GetSecurityDescriptorSacl(descriptor, &mut is_there, &mut list, &mut is_default);
        SetNamedSecurityInfoW(wide(name).as_ptr(), kind, AUDIT | more, 0, 0, 0, list)
    }
}

/// The events with that number, as XML, the oldest one first.
fn events(id: u32) -> Vec<String> {
    let query = format!("/q:*[System[(EventID={id})]]");
    let (_, text) = run("wevtutil", &["qe", "Security", &query]);
    let all = text.split("<Event ").skip(1);
    all.map(str::to_owned).collect()
}

/// Those that say that, once there are as many or after a while: they are not written at once.
fn those_with(id: u32, texts: &[&str], count: usize) -> Vec<String> {
    let mut found = Vec::new();
    for _ in 0..20 {
        found = events(id);
        found.retain(|event| texts.iter().all(|text| event.contains(text)));
        if found.len() >= count {
            break;
        }
        thread::sleep(Duration::from_millis(200));
    }
    found
}

fn datum(event: &str, name: &str) -> String {
    let start = [format!("Name='{name}'>"), format!("Name=\"{name}\">")];
    let place = start
        .iter()
        .find_map(|start| Some(event.find(start)? + start.len()));
    let rest = place.map_or("", |place| &event[place..]);
    rest.split('<').next().unwrap_or_default().to_owned()
}

fn at(name: &str) -> String {
    format!(r"{FOLDER}\{name}")
}

fn policy() {
    let (code, text) = run("auditpol", &["/get", "/category:Object Access"]);
    let line = |name: &str| {
        let line = text.lines().find(|line| line.trim().starts_with(name));
        line.map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    check("get", code, 0);
    let nothing = "File System No Auditing".to_owned();
    check("nothing at first", line("File System"), Some(nothing));
    let set = |arguments: &[&str]| run("auditpol", &[&["/set"], arguments].concat()).0;
    let both = ["/success:enable", "/failure:enable"];
    let files = [&["/subcategory:File System"], &both[..]].concat();
    check("set", set(&files), 0);
    let guid = "/subcategory:{0CCE921E-69AE-11D9-BED3-505054503030}";
    check("by its number", set(&[&[guid], &both[..]].concat()), 0);
    let logon = ["/subcategory:Logon", "/success:enable"];
    check("what is not supported", set(&logon) != 0, true);
    check("something else", set(&["/subcategory:Nothing"]) != 0, true);
    let (_, text) = run("auditpol", &["/get", "/subcategory:Registry", "/r"]);
    let is_right =
        text.contains("Registry,{0CCE921E-69AE-11D9-BED3-505054503030},Success and Failure,");
    check("as CSV", is_right, true);
    check(
        "noted",
        those_with(4719, &["0cce921d", "%%8449, %%8451"], 1).len(),
        1,
    );

    let copy = at("copy.csv");
    let file = format!("/file:{copy}");
    check("backup", run("auditpol", &["/backup", &file]).0, 0);
    check("clear", run("auditpol", &["/clear", "/y"]).0, 0);
    let (_, text) = run("auditpol", &["/get", "/category:*"]);
    check("cleared", text.contains("Success and Failure"), true);
    check("restore", run("auditpol", &["/restore", &file]).0, 0);
    let (_, text) = run("auditpol", &["/get", "/subcategory:File System"]);
    check("restored", text.contains("Success and Failure"), true);
    fs::remove_file(copy).unwrap();
}

/// What could not be opened is only noted if the asking for handles is.
fn handles(is_noted: bool) {
    let state = if is_noted { "enable" } else { "disable" };
    let failure = format!("/failure:{state}");
    let arguments = [
        "/set",
        "/subcategory:Handle Manipulation",
        "/success:disable",
        &failure,
    ];
    check("the handles", run("auditpol", &arguments).0, 0);
}

/// With the functions of `advapi32`.
fn functions() {
    let mut guid = [
        0x1D, 0x92, 0xCE, 0x0C, 0xAE, 0x69, 0xD9, 0x11, 0xBE, 0xD3, 0x50, 0x50, 0x54, 0x50, 0x30,
        0x30,
    ];
    let error = || io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
    let (mut found, mut name) = (null_mut::<Policy>(), null_mut());
    // SAFETY: the pointers are valid during the calls, and what they give is released once.
    unsafe {
        privilege(false);
        let result = AuditQuerySystemPolicy(&guid, 1, &mut found);
        check(
            "without the privilege",
            (result, if result == 0 { error() } else { 0 }),
            (1, 0),
        );
        AuditFree(found.cast());
        let one = Policy {
            subcategory: guid,
            setting: 3,
            category: guid,
        };
        let result = AuditSetSystemPolicy(&one, 1);
        check(
            "changing it without the privilege",
            (result, error()),
            (0, NO_PRIVILEGE),
        );
        privilege(true);
        check(
            "the policy",
            AuditQuerySystemPolicy(&guid, 1, &mut found),
            1,
        );
        let mut one = *found;
        check("both", one.setting, 3);
        AuditFree(found.cast());
        check("its name", AuditLookupSubCategoryNameW(&guid, &mut name), 1);
        let text: Vec<u16> = (0..11).map(|at| *name.add(at)).collect();
        check(
            "which is",
            String::from_utf16_lossy(&text),
            "File System".into(),
        );
        AuditFree(name.cast());
        one.setting = 3;
        check("the same", AuditSetSystemPolicy(&one, 1), 1);
        one.subcategory[0] = 0x15;
        one.setting = 1;
        let result = AuditSetSystemPolicy(&one, 1);
        check("signing in", (result, error()), (0, 50));
        guid[0] = 0;
        let result = AuditQuerySystemPolicy(&guid, 1, &mut found);
        check("none", (result, error()), (0, 87));
    }
}

fn files() {
    let audited = at("audited");
    fs::create_dir(&audited).unwrap();
    let file = format!(r"{audited}\file.txt");
    fs::write(&file, "text").unwrap();
    privilege(false);
    check(
        "seeing it without the privilege",
        rules(&audited, FILE),
        format!("error {NO_PRIVILEGE}"),
    );
    // Reading goes well, and writing does not.
    const RULES: &str = "S:(AU;OICISA;0x1;;;WD)(AU;OICIFA;0x2;;;WD)";
    let set = set_rules(&audited, FILE, RULES, 0);
    check("changing it without the privilege", set, NO_PRIVILEGE);
    privilege(true);
    check("changing it", set_rules(&audited, FILE, RULES, 0), 0);
    let shown = rules(&audited, FILE);
    println!("{shown}");
    check("the rules", shown.matches("(AU;OICI").count(), 2);
    let shown = rules(&file, FILE);
    println!("{shown}");
    check("inherited", shown.matches("(AU;ID").count(), 2);

    fs::read(&file).unwrap();
    let used = those_with(4663, &["file.txt"], 1);
    check("reading", used.len(), 1);
    let used = used.first().cloned().unwrap_or_default();
    println!("{used}");
    check("the name", datum(&used, "ObjectName"), file.clone());
    check("the kind", datum(&used, "ObjectType"), "File".into());
    check("the rights", datum(&used, "AccessMask"), "0x1".into());
    check("as a list", datum(&used, "AccessList").trim_end(), "%%4416");
    check("who", datum(&used, "SubjectUserName"), "usuario".into());
    let program = env::current_exe().unwrap().display().to_string();
    check("the program", datum(&used, "ProcessName"), program);
    let id = format!("{:#x}", std::process::id());
    check("its number", datum(&used, "ProcessId"), id);

    let result = with(LOW, || fs::write(&file, "less"));
    check("writing with the handles off", result.is_err(), true);
    thread::sleep(Duration::from_millis(500));
    check("not noted", those_with(4656, &["file.txt"], 0).len(), 0);
    handles(true);
    // It goes well: only what does not is noted.
    fs::write(&file, "more").unwrap();
    let result = with(LOW, || fs::write(&file, "less"));
    let code = result.map_err(|error| error.raw_os_error());
    check("writing", code, Err(Some(DENIED as i32)));
    let denied = those_with(4656, &["file.txt"], 1);
    check("noted", denied.len(), 1);
    let denied = denied.first().cloned().unwrap_or_default();
    check(
        "which right",
        datum(&denied, "AccessMask"),
        "0x120196".into(),
    );
    let failure = denied.contains("0x8010000000000000") || denied.contains("0x10000000000000");
    check("as a failure", failure, true);
    check("writing well", those_with(4663, &["file.txt"], 1).len(), 1);

    let (_, text) = run(
        "wevtutil",
        &[
            "qe",
            "Security",
            "/q:*[System[(EventID=4663)]]",
            "/f:text",
            "/c:1",
        ],
    );
    println!("{text}");
    check("in words", text.contains("ReadData"), true);

    // The ones that are created also have them, and deleting is another right.
    check(
        "deleting",
        set_rules(&audited, FILE, "S:(AU;OICISA;SD;;;WD)", 0),
        0,
    );
    let other = format!(r"{audited}\other.txt");
    fs::write(&other, "text").unwrap();
    check(
        "a new one",
        rules(&other, FILE),
        "S:AI(AU;IDSA;SD;;;WD)".into(),
    );
    fs::remove_file(&other).unwrap();
    let asked = those_with(4663, &["other.txt"], 1);
    check("asked for", asked.len(), 1);
    let handle = asked.first().map(|one| datum(one, "HandleId"));
    let handle = handle.unwrap_or_default();
    check("deleted", those_with(4660, &[&handle], 1).len(), 1);

    // Without inheriting, nothing is noted.
    check("protecting", set_rules(&file, FILE, "S:P", PROTECT), 0);
    check("without rules", rules(&file, FILE).contains("(AU"), false);
    fs::remove_file(&file).unwrap();
    thread::sleep(Duration::from_millis(500));
    let left = those_with(4663, &["file.txt", "0x10000<"], 0);
    check("nothing else", left.len(), 0);
}

fn open(name: &str, access: u32) -> Result<usize, u32> {
    let mut key = 0;
    // SAFETY: the pointers are valid during the call.
    match unsafe { RegOpenKeyExW(HKLM, wide(name).as_ptr(), 0, access, &mut key) } {
        0 => Ok(key),
        error => Err(error),
    }
}

fn create(name: &str) {
    let mut key = 0;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let name = wide(name);
        let error = RegCreateKeyExW(HKLM, name.as_ptr(), 0, 0, 0, 0xF003F, 0, &mut key, 0);
        check("a key", error, 0);
        RegCloseKey(key);
    }
}

fn set(name: &str, value: &str, text: &str) -> u32 {
    let key = open(name, 2).unwrap();
    let text = wide(text);
    let size = text.len() as u32 * 2;
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let error = RegSetValueExW(key, wide(value).as_ptr(), 0, 1, text.as_ptr().cast(), size);
        RegCloseKey(key);
        error
    }
}

fn keys() {
    let machine = |name: &str| format!(r"MACHINE\{name}");
    create(KEY);
    let below = format!(r"{KEY}\below");
    create(&below);
    set(&below, "before", "text");
    let all = "S:(AU;CISAFA;0x2;;;WD)";
    privilege(false);
    check(
        "a key without the privilege",
        set_rules(&machine(KEY), REGISTRY, all, 0),
        DENIED,
    );
    let opened = open(KEY, SYSTEM_SECURITY);
    check("opening it for that", opened, Err(DENIED));
    privilege(true);
    check(
        "changing the key",
        set_rules(&machine(KEY), REGISTRY, all, 0),
        0,
    );
    let shown = rules(&machine(KEY), REGISTRY);
    check(
        "the rules of the key",
        shown,
        "S:AI(AU;CISAFA;DC;;;WD)".into(),
    );
    let shown = rules(&machine(&below), REGISTRY);
    let expected = "S:AI(AU;CIIDSAFA;DC;;;WD)";
    check("those of the one below", shown, expected.into());

    check("a value", set(&below, "value", "one"), 0);
    check("another", set(&below, "value", "two"), 0);
    let key = open(&below, 2).unwrap();
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        check(
            "without it",
            RegDeleteValueW(key, wide("value").as_ptr()),
            0,
        );
        RegCloseKey(key);
    }
    let changed = those_with(4657, &["mi-os-audit"], 3);
    check("three changes", changed.len(), 3);
    println!("{}", changed.first().map_or("", String::as_str));
    let data = |name: &str| -> Vec<String> { changed.iter().map(|one| datum(one, name)).collect() };
    let path = format!(r"\REGISTRY\MACHINE\{below}");
    check("which key", data("ObjectName"), vec![path.clone(); 3]);
    check(
        "which value",
        data("ObjectValueName"),
        vec!["value".to_owned(); 3],
    );
    let texts = |all: [&str; 3]| all.map(str::to_owned).to_vec();
    let done = texts(["%%1904", "%%1905", "%%1906"]);
    check("what", data("OperationType"), done);
    check("before", data("OldValue"), texts(["-", "one", "two"]));
    check("after", data("NewValue"), texts(["one", "two", "-"]));
    check("used", those_with(4663, &[&path, "%%4433"], 3).len(), 3);

    let result = with(LOW, || open(&below, 2));
    check("a program without rights", result, Err(DENIED));
    let denied = those_with(4656, &[&path], 1);
    check("noted too", denied.len(), 1);
    let kind = denied.first().map(|one| datum(one, "ObjectType"));
    check("it is a key", kind, Some("Key".into()));

    // Reading is not noted.
    // SAFETY: the key is open.
    unsafe { RegCloseKey(open(&below, 1).unwrap()) };
    thread::sleep(Duration::from_millis(300));
    check(
        "reading a key",
        events(4663).iter().any(|one| one.contains("%%4432")),
        false,
    );
}

/// What a program without the rights of an administrator can do.
fn user() {
    check(
        "auditpol",
        run("auditpol", &["/get", "/category:*"]).0 != 0,
        true,
    );
    let (code, _) = run("auditpol", &["/list", "/category"]);
    check("the list", code, 0);
    privilege(true);
    check(
        "the rules of a file",
        rules(&at("audited"), FILE),
        format!("error {NO_PRIVILEGE}"),
    );
    let key = format!(r"MACHINE\{KEY}");
    let expected = format!("error {DENIED}");
    check("those of a key", rules(&key, REGISTRY), expected);
}

fn clean() {
    // Whatever is not there is not needed.
    let _ = fs::remove_dir_all(FOLDER);
    // SAFETY: the name ends in a null.
    unsafe { RegDeleteTreeW(HKLM, wide(KEY).as_ptr()) };
}

/// The policy and the rules are still there after restarting.
fn restart() -> bool {
    const FILES: &str = "S:(AU;SA;0x1;;;WD)";
    let file = format!(r"{KEPT}\file.txt");
    let key = format!(r"MACHINE\{KEPT_KEY}");
    privilege(true);
    if !Path::new(KEPT).exists() {
        fs::create_dir(KEPT).unwrap();
        fs::write(&file, "text").unwrap();
        create(KEPT_KEY);
        check("a file", set_rules(&file, FILE, FILES, PROTECT), 0);
        check(
            "its key",
            set_rules(&key, REGISTRY, "S:(AU;FA;KA;;;WD)", 0),
            0,
        );
        run(
            "auditpol",
            &["/set", "/subcategory:File System", "/success:enable"],
        );
        let _ = Command::new("shutdown").args(["/r", "/t", "0"]).status();
        return false;
    }
    let (_, text) = run("auditpol", &["/get", "/subcategory:File System"]);
    let is_there = text.contains("Success") && !text.contains("Failure");
    check("the policy is kept", is_there, true);
    let shown = rules(&file, FILE);
    check("the rules of the file", shown, "S:P(AU;SA;CC;;;WD)".into());
    let shown = rules(&key, REGISTRY);
    check("and of the key", shown, "S:AI(AU;FA;KA;;;WD)".into());
    fs::read(&file).unwrap();
    check("it is noted", those_with(4663, &["file.txt"], 1).len(), 1);
    true
}

/// The dialog that the button of the permissions opens. What is done in it comes from outside, with
/// the keyboard: adding a rule for everybody and saving it.
fn window() {
    clean();
    fs::create_dir(FOLDER).unwrap();
    let program = Command::new("permissions").arg(FOLDER).spawn();
    println!("audit window: {}", program.is_ok());
    _ = program.expect("permissions").wait();
    privilege(true);
    let found = rules(FOLDER, FILE);
    println!("{found}");
    check("the rule of the window", found.contains("(AU;"), true);
    check("for everybody", found.contains(";;;WD)"), true);
    clean();
}

fn main() -> ExitCode {
    let first = env::args().nth(1);
    match first.as_deref() {
        Some("user") => {
            user();
            return ExitCode::from(WRONG.load(Relaxed).min(99) as u8);
        }
        Some("restart") => {
            if !restart() {
                return ExitCode::SUCCESS;
            }
        }
        Some("window") => window(),
        Some(_) => return ExitCode::SUCCESS,
        None => {
            clean();
            fs::create_dir(FOLDER).unwrap();
            for test in [policy, functions, files, keys] {
                test();
            }
            WRONG.fetch_add(limited::run_as_user(), Relaxed);
            clean();
            run("auditpol", &["/clear", "/y"]);
        }
    }
    println!("audit: {} wrong", WRONG.load(Relaxed));
    if first.as_deref() == Some("restart") {
        let _ = Command::new("shutdown").args(["/s", "/t", "0"]).status();
    }
    ExitCode::from(WRONG.load(Relaxed).min(1) as u8)
}
