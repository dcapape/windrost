//! Test of the permissions of registry keys and of scheduled tasks: with the functions of
//! `advapi32` and the objects of `taskschd.dll`, and trying to use them from a program with fewer
//! rights. It writes in the registry, so it is only for windrost: it must never be among the ones that
//! are compared with Windows.
//!
//! With the argument `user` it is that program.

#[path = "../limited.rs"]
mod limited;

use std::ffi::c_void;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::{env, fs};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Result};

const MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
const USER: isize = 0x8000_0001_u32 as i32 as isize;
const KEY: &str = r"SOFTWARE\mi-os-permissions";
const DENIED: u32 = 5;
const READ: u32 = 0x2_0019;
const WRITE: u32 = 0x2_0006;
const ALL: u32 = 0xF_003F;
const MAXIMUM: u32 = 0x0200_0000;
const DELETE: u32 = 0x1_0000;
const LIST: u32 = 4;
const OWNER: u32 = 1;

/// `SECURITY_ATTRIBUTES`.
#[repr(C)]
struct Attributes {
    size: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegOpenKeyExW(key: isize, path: *const u16, o: u32, access: u32, result: *mut isize) -> u32;
    fn RegCreateKeyExW(
        key: isize,
        path: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        access: u32,
        security: *const Attributes,
        result: *mut isize,
        disposition: *mut u32,
    ) -> u32;
    fn RegSetValueExW(k: isize, name: *const u16, r: u32, kind: u32, d: *const u8, n: u32) -> u32;
    fn RegQueryValueExW(
        key: isize,
        name: *const u16,
        reserved: *const u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegDeleteTreeW(key: isize, path: *const u16) -> u32;
    fn RegDeleteKeyW(key: isize, path: *const u16) -> u32;
    fn RegRenameKey(key: isize, path: *const u16, name: *const u16) -> u32;
    fn RegCloseKey(key: isize) -> u32;
    fn RegGetKeySecurity(key: isize, parts: u32, target: *mut u8, size: *mut u32) -> u32;
    fn RegSetKeySecurity(key: isize, parts: u32, descriptor: *const c_void) -> u32;
    fn GetNamedSecurityInfoW(
        name: *const u16,
        kind: u32,
        parts: u32,
        owner: *mut *mut c_void,
        group: *mut *mut c_void,
        list: *mut *mut c_void,
        audit: *mut *mut c_void,
        descriptor: *mut *mut c_void,
    ) -> u32;
    fn SetNamedSecurityInfoW(
        name: *const u16,
        kind: u32,
        parts: u32,
        owner: *const c_void,
        group: *const c_void,
        list: *const c_void,
        audit: *const c_void,
    ) -> u32;
    fn GetSecurityDescriptorOwner(d: *const c_void, sid: *mut *mut c_void, x: *mut i32) -> i32;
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

fn descriptor(text: &str) -> *mut c_void {
    let mut descriptor = null_mut();
    // SAFETY: the pointers are valid during the call.
    let done = unsafe {
        let text = wide(text);
        let (text, size) = (text.as_ptr(), null_mut());
        ConvertStringSecurityDescriptorToSecurityDescriptorW(text, 1, &mut descriptor, size)
    };
    assert!(done != 0);
    descriptor
}

fn in_text(descriptor: *const c_void, parts: u32) -> String {
    let mut text = null_mut();
    // SAFETY: the descriptor is whole, and the text ends in a null.
    unsafe {
        let size = null_mut();
        ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, 1, parts, &mut text, size);
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

struct Key(isize);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: it is from here.
        unsafe { RegCloseKey(self.0) };
    }
}

fn open(root: isize, path: &str, access: u32) -> std::result::Result<Key, u32> {
    let mut key = 0;
    // SAFETY: the path ends in a null.
    match unsafe { RegOpenKeyExW(root, wide(path).as_ptr(), 0, access, &mut key) } {
        0 => Ok(Key(key)),
        code => Err(code),
    }
}

fn create(root: isize, path: &str, security: Option<&str>) -> std::result::Result<Key, u32> {
    let mut key = 0;
    let attributes = security.map(|text| Attributes {
        size: size_of::<Attributes>() as u32,
        descriptor: descriptor(text),
        inherit: 0,
    });
    let attributes = attributes.as_ref().map_or(null(), |one| one as *const _);
    let (path, none) = (wide(path), null_mut());
    // SAFETY: the pointers are valid during the call.
    let code = unsafe {
        let (path, class) = (path.as_ptr(), null());
        RegCreateKeyExW(root, path, 0, class, 0, MAXIMUM, attributes, &mut key, none)
    };
    match code {
        0 => Ok(Key(key)),
        code => Err(code),
    }
}

/// Turns on or off being able to give things to another and to take them.
fn owning(is_on: bool) {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(process: isize, access: u32, token: *mut isize) -> i32;
        fn AdjustTokenPrivileges(
            token: isize,
            disable_all: i32,
            new: *const [u32; 7],
            size: u32,
            old: *mut c_void,
            needed: *mut u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CloseHandle(handle: isize) -> i32;
    }
    const TAKE_OWNERSHIP: u32 = 9;
    const RESTORE: u32 = 18;
    let state = if is_on { 2 } else { 0 };
    let (mut token, new) = (0, [2, TAKE_OWNERSHIP, 0, state, RESTORE, 0, state]);
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        OpenProcessToken(-1, 0x28, &mut token);
        AdjustTokenPrivileges(token, 0, &new, 0, null_mut(), null_mut());
        CloseHandle(token);
    }
}

/// Changes the list by name, which also reaches what is inside.
fn pass_on(path: &str, text: &str) -> u32 {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn GetSecurityDescriptorDacl(
            descriptor: *const c_void,
            is_there: *mut i32,
            list: *mut *mut c_void,
            is_usual: *mut i32,
        ) -> i32;
    }
    let (mut is_there, mut list, mut is_usual) = (0, null_mut(), 0);
    let name = wide(&format!(r"MACHINE\{path}"));
    let none = null();
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let whole = descriptor(text);
        GetSecurityDescriptorDacl(whole, &mut is_there, &mut list, &mut is_usual);
        SetNamedSecurityInfoW(name.as_ptr(), 4, LIST, none, none, list, none)
    }
}

fn code<T>(result: std::result::Result<T, u32>) -> u32 {
    result.err().unwrap_or(0)
}

fn set(key: &Key, text: &str) -> u32 {
    let data: Vec<u8> = wide(text).iter().flat_map(|c| c.to_le_bytes()).collect();
    let name = wide("value");
    // SAFETY: the size is that of the data.
    unsafe { RegSetValueExW(key.0, name.as_ptr(), 0, 1, data.as_ptr(), data.len() as u32) }
}

fn get(key: &Key) -> u32 {
    let (mut data, mut size) = ([0u8; 256], 256);
    let name = wide("value");
    // SAFETY: the size is that of the data.
    unsafe {
        let none = (null(), null_mut());
        RegQueryValueExW(
            key.0,
            name.as_ptr(),
            none.0,
            none.1,
            data.as_mut_ptr(),
            &mut size,
        )
    }
}

/// The permissions of an open key, as text.
fn shown(key: &Key, parts: u32) -> String {
    let mut size = 0;
    // SAFETY: the size is that of the data.
    unsafe {
        let code = RegGetKeySecurity(key.0, parts, null_mut(), &mut size);
        if code != 122 {
            return format!("error {code}");
        }
        let mut data = vec![0u8; size as usize];
        match RegGetKeySecurity(key.0, parts, data.as_mut_ptr(), &mut size) {
            0 => in_text(data.as_ptr().cast(), parts),
            code => format!("error {code}"),
        }
    }
}

/// Changes them, through a handle that can.
fn protect(root: isize, path: &str, parts: u32, text: &str) -> u32 {
    let mut access = if parts & LIST != 0 { 0x4_0000 } else { 0 };
    if parts & OWNER != 0 {
        access |= 0x8_0000;
    }
    match open(root, path, access) {
        // SAFETY: the descriptor is whole.
        Ok(key) => unsafe { RegSetKeySecurity(key.0, parts, descriptor(text)) },
        Err(code) => code,
    }
}

fn below(path: &str) -> String {
    format!("{KEY}\\{path}")
}

/// What an administrator prepares.
fn prepare() {
    // SAFETY: the path ends in a null.
    unsafe {
        RegDeleteTreeW(MACHINE, wide(KEY).as_ptr());
        RegDeleteTreeW(USER, wide(KEY).as_ptr());
    }
    let key = create(MACHINE, KEY, None).unwrap();
    check("writing as administrator", set(&key, "text"), 0);
    check(
        "usual, of the machine",
        shown(&key, LIST),
        "D:AI(A;CIID;KR;;;BU)(A;CIID;KA;;;BA)(A;CIID;KA;;;SY)(A;CIIOID;KA;;;CO)\
         (A;CIID;KR;;;AC)(A;CIID;KR;;;S-1-15-3-1024-1065365936-1281604716-3511738428-\
         1654721687-432734479-3232135806-4053264122-3456934681)"
            .into(),
    );
    check("its owner", shown(&key, OWNER), "O:BA".into());
    for name in [
        "shared",
        "shared\\deep",
        "denied",
        "read",
        "moved",
        "locked",
    ] {
        let key = create(MACHINE, &below(name), None).unwrap();
        check("writing", set(&key, "text"), 0);
    }
    let shared = protect(MACHINE, &below("shared"), LIST, "D:AI(A;CI;KA;;;BU)");
    check("sharing one", shared, 0);
    let deep = open(MACHINE, &below("shared\\deep"), READ).unwrap();
    let reaches = || shown(&deep, LIST).contains("(A;CIID;KA;;;BU)");
    check("it does not reach what is inside", reaches(), false);
    let kept = shown(&deep, LIST).starts_with("D:AI(A;CIID;KR;;;BU)(A;CIID;KA;;;BA)");
    check("which keeps what it had", kept, true);
    let passed = pass_on(&below("shared"), "D:(A;CI;KA;;;BU)");
    check("sharing one by name", passed, 0);
    check("then it reaches what is inside", reaches(), true);
    let denied = protect(
        MACHINE,
        &below("denied"),
        LIST,
        "D:P(A;CI;KA;;;BA)(A;CI;KA;;;SY)",
    );
    check("closing one", denied, 0);
    let moved = protect(
        MACHINE,
        &below("moved"),
        LIST,
        "D:PAI(A;CI;KA;;;BA)(A;CI;KR;;;BU)",
    );
    check("for moving", moved, 0);

    // One that not even the administrators can use, until they take it.
    let locked = below("locked");
    let lock = || protect(MACHINE, &locked, LIST | OWNER, "O:SYD:P(A;;KA;;;SY)");
    check("giving one without the privilege", lock(), 1307);
    owning(true);
    check("locking one", lock(), 0);
    owning(false);
    check(
        "locked, reading",
        code(open(MACHINE, &locked, READ)),
        DENIED,
    );
    check(
        "locked, whatever there may be",
        code(open(MACHINE, &locked, MAXIMUM)),
        DENIED,
    );
    let list = protect(MACHINE, &locked, LIST, "D:(A;;KA;;;BA)");
    check("locked, permissions", list, DENIED);
    // SAFETY: the path ends in a null.
    let deleted = unsafe { RegDeleteTreeW(MACHINE, wide(&locked).as_ptr()) };
    check("locked, deleting", deleted, DENIED);
    let take = || protect(MACHINE, &locked, OWNER, "O:BA");
    check("taking it without the privilege", take(), DENIED);
    owning(true);
    check("taking it", take(), 0);
    owning(false);
    check(
        "then, its permissions",
        protect(MACHINE, &locked, LIST, "D:(A;;KA;;;BA)"),
        0,
    );
    check("then, writing", code(open(MACHINE, &locked, ALL)), 0);

    // Created with its own.
    let made = create(MACHINE, &below("made"), Some("D:(A;;KR;;;WD)(A;;KA;;;BA)")).unwrap();
    check(
        "created with permissions",
        shown(&made, LIST),
        "D:(A;;KR;;;WD)(A;;KA;;;BA)".into(),
    );

    // By name.
    let name = wide(&format!(r"MACHINE\{}", below("read")));
    let none = null_mut();
    let mut whole = null_mut();
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let code =
            GetNamedSecurityInfoW(name.as_ptr(), 4, OWNER, none, none, none, none, &mut whole);
        check("by name", (code, in_text(whole, OWNER)), (0, "O:BA".into()));
        let (mut owner, mut usual) = (null_mut(), 0);
        let user = descriptor("O:S-1-5-21-0-0-0-1000");
        GetSecurityDescriptorOwner(user, &mut owner, &mut usual);
        let none = null();
        owning(true);
        let code = SetNamedSecurityInfoW(name.as_ptr(), 4, OWNER, owner, none, none, none);
        owning(false);
        check("giving it by name", code, 0);
    }
    let read = open(MACHINE, &below("read"), READ).unwrap();
    check("given", shown(&read, OWNER), "O:S-1-5-21-0-0-0-1000".into());

    // It keeps them with another name.
    let renamed = unsafe {
        RegRenameKey(
            MACHINE,
            wide(&below("moved")).as_ptr(),
            wide("renamed").as_ptr(),
        )
    };
    check("changing its name", renamed, 0);
    let renamed = open(MACHINE, &below("renamed"), READ).unwrap();
    let expected = "D:P(A;CI;KA;;;BA)(A;CI;KR;;;BU)";
    check("with another name", shown(&renamed, LIST), expected.into());
}

/// What a program without the rights of an administrator can do with it.
fn registry_as_user() {
    check("user, reading", get(&open(MACHINE, KEY, READ).unwrap()), 0);
    check("user, writing", code(open(MACHINE, KEY, WRITE)), DENIED);
    check(
        "user, creating",
        code(create(MACHINE, &below("mine"), None)),
        DENIED,
    );
    let shared = open(MACHINE, &below("shared"), ALL);
    check("user, shared", code(shared), 0);
    let shared = open(MACHINE, &below("shared"), MAXIMUM).unwrap();
    check(
        "user, writing in the shared one",
        set(&shared, "changed"),
        0,
    );
    let mine = create(MACHINE, &below("shared\\mine"), None).unwrap();
    check("user, creating in it", set(&mine, "text"), 0);
    let owner = "O:S-1-5-21-0-0-0-1000";
    check("user, owner of it", shown(&mine, OWNER), owner.into());
    // SAFETY: the path ends in a null.
    let deleted = unsafe { RegDeleteKeyW(MACHINE, wide(&below("shared\\mine")).as_ptr()) };
    check("user, deleting in it", deleted, 0);
    check(
        "user, a closed one",
        code(open(MACHINE, &below("denied"), READ)),
        DENIED,
    );
    check(
        "user, whatever a closed one lets",
        code(open(MACHINE, &below("denied"), MAXIMUM)),
        DENIED,
    );
    let taken = protect(MACHINE, &below("denied"), OWNER, "O:S-1-5-21-0-0-0-1000");
    check("user, taking it", taken, DENIED);
    // The owner decides who uses it.
    let read = below("read");
    check(
        "user, its own, writing",
        code(open(MACHINE, &read, WRITE)),
        DENIED,
    );
    let list = protect(MACHINE, &read, LIST, "D:AI(A;;KA;;;S-1-5-21-0-0-0-1000)");
    check("user, its own, permissions", list, 0);
    check(
        "user, its own, writing then",
        code(open(MACHINE, &read, WRITE | DELETE)),
        0,
    );
    let given = protect(MACHINE, &read, OWNER, "O:BA");
    check("user, giving it", given, 1307);

    let own = create(USER, KEY, None).unwrap();
    check("user, in its part", set(&own, "text"), 0);
    let expected =
        "D:(A;OICI;KA;;;S-1-5-21-0-0-0-1000)(A;OICI;KA;;;SY)(A;OICI;KA;;;BA)(A;OICI;KR;;;RC)";
    check("usual, of the user", shown(&own, LIST), expected.into());
    let closed = protect(USER, KEY, LIST, "D:P(A;;KR;;;WD)");
    check("user, only for reading", closed, 0);
    check("user, writing in it", code(open(USER, KEY, WRITE)), DENIED);
    // What it inherited does not come back just by saying that it inherits.
    let again = protect(USER, KEY, LIST, "D:AI");
    check("user, with nothing", again, 0);
    check("user, writing again", code(open(USER, KEY, WRITE)), DENIED);
    let again = protect(USER, KEY, LIST, "D:(A;;KA;;;WD)");
    check("user, for everyone", again, 0);
    // SAFETY: the path ends in a null.
    let deleted = unsafe { RegDeleteKeyW(USER, wide(KEY).as_ptr()) };
    check("user, deleting it", deleted, 0);
}

fn hresult<T>(result: &Result<T>) -> u32 {
    result
        .as_ref()
        .err()
        .map_or(0, |error| error.code().0 as u32)
}

const TASK_DENIED: u32 = 0x8007_0005;

fn service() -> Result<ITaskService> {
    let empty = VARIANT::default();
    // SAFETY: they are the calls of COM.
    unsafe {
        _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_ALL)?;
        service.Connect(&empty, &empty, &empty, &empty)?;
        Ok(service)
    }
}

fn register(
    folder: &ITaskFolder,
    name: &str,
    is_highest: bool,
    security: &str,
) -> Result<IRegisteredTask> {
    let level = if is_highest {
        "<RunLevel>HighestAvailable</RunLevel>"
    } else {
        ""
    };
    let xml = format!(
        "<Task xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\"><Triggers/>\
         <Principals><Principal id=\"A\">{level}</Principal></Principals><Settings/>\
         <Actions Context=\"A\"><Exec><Command>cmd</Command><Arguments>/c exit</Arguments></Exec>\
         </Actions></Task>"
    );
    let empty = VARIANT::default();
    let security = VARIANT::from(BSTR::from(security));
    let (name, xml) = (BSTR::from(name), BSTR::from(xml));
    // SAFETY: they are the calls of COM.
    unsafe { folder.RegisterTask(&name, &xml, 6, &empty, &empty, TASK_LOGON_NONE, &security) }
}

fn task_file(name: &str) -> String {
    format!(r"C:\Windows\System32\Tasks\permissions\{name}")
}

fn tasks() -> Result<()> {
    let service = service()?;
    let empty = VARIANT::default();
    // SAFETY: they are the calls of COM.
    unsafe {
        let root = service.GetFolder(&"\\".into())?;
        let folder = root.CreateFolder(&"permissions".into(), &empty)?;
        let plain = register(&folder, "plain", true, "")?;
        check(
            "usual, of a task",
            plain.GetSecurityDescriptor(5)?.to_string(),
            "O:BAD:(A;ID;0x1f019f;;;BA)(A;ID;0x1f019f;;;SY)(A;ID;FA;;;BA)\
             (A;;FR;;;S-1-5-21-0-0-0-1000)"
                .into(),
        );
        let runs = register(&folder, "runs", true, "D:(A;;FA;;;BA)(A;;GRGX;;;BU)")?;
        let shown = runs.GetSecurityDescriptor(4)?.to_string();
        check(
            "whoever it runs as is added",
            shown.matches("(A;").count(),
            6,
        );
        register(&folder, "hidden", true, "D:P(A;;FA;;;BA)(A;;FA;;;SY)")?;
        let hidden = folder.GetTask(&"hidden".into())?;
        hidden.SetSecurityDescriptor(&"D:P(A;;FA;;;BA)(A;;FA;;;SY)".into(), 0x10)?;
        register(&folder, "given", false, "")?;
        let given = folder.GetTask(&"given".into())?;
        given.SetSecurityDescriptor(&"O:BAD:P(A;;FA;;;BA)(A;;GR;;;BU)".into(), 0x10)?;
        let wrong = given.SetSecurityDescriptor(&"nothing".into(), 0);
        check("a wrong one", hresult(&wrong) != 0, true);
        let closed = VARIANT::from(BSTR::from("D:P(A;OICI;FA;;;BA)(A;OICI;FR;;;BU)"));
        let closed = folder.CreateFolder(&"closed".into(), &closed)?;
        let inside = register(&closed, "inside", false, "")?;
        let shown = inside.GetSecurityDescriptor(4)?.to_string();
        check(
            "those of its folder",
            shown,
            "D:(A;ID;FA;;;BA)(A;ID;FR;;;BU)(A;;FR;;;S-1-5-21-0-0-0-1000)".into(),
        );
    }
    Ok(())
}

fn tasks_as_user() -> Result<()> {
    let service = service()?;
    // SAFETY: they are the calls of COM.
    unsafe {
        let folder = service.GetFolder(&r"\permissions".into())?;
        let plain = folder.GetTask(&"plain".into())?;
        let empty = VARIANT::default();
        // It runs as the same user, although with more rights.
        check("user, running one", hresult(&plain.Run(&empty)), 0);
        let runs = folder.GetTask(&"runs".into())?;
        check("user, running one it can", hresult(&runs.Run(&empty)), 0);
        let disabled = runs.SetEnabled(false.into());
        check("user, disabling it", hresult(&disabled), TASK_DENIED);
        let deleted = folder.DeleteTask(&"runs".into(), 0);
        check("user, deleting it", hresult(&deleted), TASK_DENIED);
        let hidden = folder.GetTask(&"hidden".into());
        check("user, one it cannot see", hresult(&hidden), TASK_DENIED);
        let all = folder.GetTasks(1)?;
        let count = all.Count()?;
        check("user, how many it sees", count, 3);
        let file = fs::read(task_file("hidden"));
        let code = file.err().and_then(|error| error.raw_os_error());
        check("user, its file", code, Some(DENIED as i32));
        check(
            "user, the file of another",
            fs::read(task_file("plain")).is_ok(),
            true,
        );
        let given = register(&folder, "given", false, "");
        check("user, changing one", hresult(&given), TASK_DENIED);
        let given = folder.GetTask(&"given".into())?;
        let open = given.SetSecurityDescriptor(&"D:(A;;FA;;;WD)".into(), 0);
        check("user, its permissions", hresult(&open), TASK_DENIED);
        let own = register(&folder, "own", false, "")?;
        check("user, its own", hresult(&own.SetEnabled(false.into())), 0);
        let highest = register(&folder, "own", true, "D:(A;;FA;;;WD)");
        // It can ask for them, and then it runs without them.
        check("user, with more rights", hresult(&highest), 0);
        let given = register(&folder, "runs", true, "");
        check("user, in one of another", hresult(&given), TASK_DENIED);
        let closed = service.GetFolder(&r"\permissions\closed".into())?;
        let new = register(&closed, "new", false, "");
        check("user, in a closed folder", hresult(&new), TASK_DENIED);
        let new = closed.CreateFolder(&"new".into(), &empty);
        check("user, a folder in it", hresult(&new), TASK_DENIED);
    }
    Ok(())
}

fn clean() -> Result<()> {
    let service = service()?;
    // SAFETY: they are the calls of COM.
    unsafe {
        let folder = service.GetFolder(&r"\permissions".into())?;
        for name in ["plain", "runs", "hidden", "given", "own", r"closed\inside"] {
            check(
                "deleting it",
                hresult(&folder.DeleteTask(&name.into(), 0)),
                0,
            );
        }
        folder.DeleteFolder(&"closed".into(), 0)?;
        service
            .GetFolder(&"\\".into())?
            .DeleteFolder(&"permissions".into(), 0)?;
    }
    Ok(())
}

/// The dialog of `regedit`, which whoever looks at the screen uses.
fn window() {
    drop(create(MACHINE, &below("window"), None).unwrap());
    let mut editor = Command::new("regedit").spawn().unwrap();
    println!("editor open");
    _ = editor.wait();
    let key = open(MACHINE, &below("window"), READ).unwrap();
    let list = shown(&key, LIST);
    println!("{list}");
    check("the new rule", list.contains("(A;CI;KA;;;WD)"), true);
    check(
        "the one that denies goes first",
        list.starts_with("D:PAI(D;CI;SD;;;BU)"),
        true,
    );
    check("it no longer inherits", list.contains("ID;"), false);
    check("the ones it had", list.contains("(A;CI;KR;;;BU)"), true);
    check("the new owner", shown(&key, OWNER), "O:SY".into());
    drop(key);
    // SAFETY: the path ends in a null.
    unsafe { RegDeleteTreeW(MACHINE, wide(KEY).as_ptr()) };
    println!("key permissions window: {} wrong", WRONG.load(Relaxed));
}

fn main() -> ExitCode {
    if env::args().nth(1).as_deref() == Some("window") {
        window();
        return ExitCode::SUCCESS;
    }
    if env::args().nth(1).as_deref() == Some("user") {
        registry_as_user();
        if let Err(error) = tasks_as_user() {
            check("the tasks of a user", error.to_string(), String::new());
        }
        return ExitCode::from(WRONG.load(Relaxed).min(99) as u8);
    }
    prepare();
    if let Err(error) = tasks() {
        check("the tasks", error.to_string(), String::new());
    }
    WRONG.fetch_add(limited::run_as_user(), Relaxed);
    if let Err(error) = clean() {
        check("cleaning", error.to_string(), String::new());
    }
    // `reg` finds what is left as it always did.
    let left = Command::new("reg")
        .args(["delete", &format!(r"HKLM\{KEY}"), "/f"])
        .output();
    check(
        "reg delete",
        left.is_ok_and(|one| one.status.success()),
        true,
    );
    println!("object permissions: {} wrong", WRONG.load(Relaxed));
    ExitCode::SUCCESS
}
