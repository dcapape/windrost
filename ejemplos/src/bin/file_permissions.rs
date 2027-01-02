//! Test of the permissions of files: with `icacls` and `takeown`, with the functions of `advapi32`
//! and trying to use the files with fewer rights. It changes permissions in the disk of the system,
//! so it is only for windrost: it must never be among the ones that are compared with Windows.

#[path = "../limited.rs"]
mod limited;

use std::ffi::c_void;
use std::io::Write;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

const FOLDER: &str = r"C:\Users\usuario\permissions";
const SYSTEM_FOLDER: &str = r"C:\Program Files\Permissions";
const OTHER: &str = r"C:\Windows\System32\where.exe";
const KEPT: &str = r"C:\Users\usuario\permissions-kept";
/// What the folders of the system have until someone decides otherwise.
const OF_INSTALLER: &str = r"NT SERVICE\TrustedInstaller:(F) NT SERVICE\TrustedInstaller:(CI)(IO)(F) NT AUTHORITY\SYSTEM:(M) NT AUTHORITY\SYSTEM:(OI)(CI)(IO)(F) BUILTIN\Administrators:(M) BUILTIN\Administrators:(OI)(CI)(IO)(F) BUILTIN\Users:(OI)(CI)(RX) APPLICATION PACKAGE AUTHORITY\ALL APPLICATION PACKAGES:(OI)(CI)(RX) APPLICATION PACKAGE AUTHORITY\ALL RESTRICTED APPLICATION PACKAGES:(OI)(CI)(RX)";
const INSTALLER: &str = "O:S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
const HIGH: u32 = 0x3000;
const MEDIUM: u32 = 0x2000;
const LOW: u32 = 0x1000;
const DENIED: i32 = 5;

#[link(name = "sfc", kind = "raw-dylib")]
unsafe extern "system" {
    fn SfcIsFileProtected(rpc: usize, name: *const u16) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ImpersonateSelf(level: u32) -> i32;
    fn RevertToSelf() -> i32;
    fn OpenThreadToken(thread: isize, access: u32, own: i32, token: *mut isize) -> i32;
    fn SetTokenInformation(token: isize, class: u32, data: *const c_void, size: u32) -> i32;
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
    fn SetFileSecurityW(name: *const u16, parts: u32, descriptor: *const c_void) -> i32;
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
    fn AccessCheck(
        descriptor: *const c_void,
        token: isize,
        wanted: u32,
        mapping: *const [u32; 4],
        privileges: *mut c_void,
        privileges_size: *mut u32,
        granted: *mut u32,
        result: *mut i32,
    ) -> i32;
}

#[repr(C)]
struct Attributes {
    size: u32,
    descriptor: *mut c_void,
    inherit: i32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: isize) -> i32;
    fn CreateDirectoryW(path: *const u16, security: *const Attributes) -> i32;
    fn ReplaceFileW(
        old: *const u16,
        new: *const u16,
        backup: *const u16,
        flags: u32,
        exclude: *const c_void,
        reserved: *const c_void,
    ) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn FindWindowExW(parent: usize, after: usize, class: *const u16, title: *const u16) -> usize;
    fn GetDlgItem(dialog: usize, id: i32) -> usize;
    fn IsWindowEnabled(window: usize) -> i32;
    fn SendMessageW(window: usize, message: u32, w: usize, l: isize) -> isize;
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHObjectProperties(window: usize, kind: u32, name: *const u16, page: *const u16) -> i32;
    fn ILCreateFromPathW(path: *const u16) -> *const u8;
    fn ILFindLastID(list: *const u8) -> *const u8;
    fn SHCreateDataObject(
        folder: *const u8,
        count: u32,
        children: *const *const u8,
        inner: usize,
        id: *const [u8; 16],
        target: *mut usize,
    ) -> i32;
    fn SHMultiFileProperties(data: usize, flags: u32) -> i32;
}

#[link(name = "authz", kind = "raw-dylib")]
unsafe extern "system" {
    fn AuthzInitializeResourceManager(
        flags: u32,
        check: usize,
        groups: usize,
        free: usize,
        name: *const u16,
        manager: *mut usize,
    ) -> i32;
    fn AuthzInitializeContextFromToken(
        flags: u32,
        token: isize,
        manager: usize,
        expiration: *const i64,
        identifier: u64,
        arguments: usize,
        context: *mut usize,
    ) -> i32;
    fn AuthzAccessCheck(
        flags: u32,
        context: usize,
        request: *const [u64; 5],
        audit: usize,
        descriptor: *const c_void,
        more: usize,
        more_count: u32,
        reply: *mut [u64; 4],
        results: *mut usize,
    ) -> i32;
    fn AuthzFreeContext(context: usize) -> i32;
    fn AuthzFreeResourceManager(manager: usize) -> i32;
    fn AuthzFreeHandle(results: usize) -> i32;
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

fn code<T>(result: io::Result<T>) -> i32 {
    result.map_or_else(|error| error.raw_os_error().unwrap_or(-1), |_| 0)
}

fn write(level: u32, path: &str) -> i32 {
    with(level, || {
        code(fs::OpenOptions::new().append(true).open(path))
    })
}

fn read(level: u32, path: &str) -> i32 {
    with(level, || code(fs::read(path)))
}

fn create(level: u32, path: &str) -> i32 {
    with(level, || code(fs::write(path, "text")))
}

fn delete(level: u32, path: &str) -> i32 {
    with(level, || code(fs::remove_file(path)))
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

/// Changes something with `icacls`, which must work.
fn icacls(arguments: &[&str]) {
    let (code, text) = run("icacls", arguments);
    if code != 0 {
        check(
            &format!("icacls {arguments:?}"),
            (code, text),
            (0, String::new()),
        );
    }
}

/// What `icacls` shows of a file, without its name and with the rules one after another.
fn shown(path: &str) -> String {
    let (_, text) = run("icacls", &[path]);
    let lines = text.lines().take_while(|line| !line.is_empty());
    let lines: Vec<_> = lines
        .map(|line| line.strip_prefix(path).unwrap_or(line).trim())
        .collect();
    lines.join(" ")
}

/// The descriptor as text.
fn text(path: &str, parts: u32) -> String {
    let (none, mut descriptor, mut text) = (null_mut(), null_mut(), null_mut());
    // SAFETY: the pointers are valid during the calls, and the text ends in a null.
    unsafe {
        let name = wide(path);
        let name = name.as_ptr();
        let result = GetNamedSecurityInfoW(name, 1, parts, none, none, none, none, &mut descriptor);
        if result != 0 {
            return format!("error {result}");
        }
        let size = null_mut();
        ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor, 1, parts, &mut text, size);
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

fn descriptor(text: &str) -> *mut c_void {
    let mut descriptor = null_mut();
    // SAFETY: the pointers are valid during the call.
    unsafe {
        let size = null_mut();
        let text = wide(text);
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            1,
            &mut descriptor,
            size,
        )
    };
    descriptor
}

fn at(name: &str) -> String {
    format!("{FOLDER}\\{name}")
}

fn defaults() {
    let own = at("own.txt");
    check("own, creating", create(MEDIUM, &own), 0);
    check("own, writing", write(MEDIUM, &own), 0);
    check("own, writing from low", write(LOW, &own), DENIED);
    check("own, reading from low", read(LOW, &own), 0);
    let system = format!("{SYSTEM_FOLDER}\\system.txt");
    check(
        "system, creating as administrator",
        create(HIGH, &system),
        0,
    );
    check("system, writing", write(MEDIUM, &system), DENIED);
    check("system, reading", read(MEDIUM, &system), 0);
    check(
        "root, a file",
        create(MEDIUM, r"C:\permissions.txt"),
        DENIED,
    );
    let expected =
        r"NT AUTHORITY\SYSTEM:(I)(F) BUILTIN\Administrators:(I)(F) WINDROST\usuario:(I)(F)";
    check("own, shown", shown(&own), expected.into());
    let expected = r"NT AUTHORITY\SYSTEM:(I)(F) BUILTIN\Administrators:(I)(F) BUILTIN\Users:(I)(RX) APPLICATION PACKAGE AUTHORITY\ALL APPLICATION PACKAGES:(I)(RX) APPLICATION PACKAGE AUTHORITY\ALL RESTRICTED APPLICATION PACKAGES:(I)(RX)";
    check("system, shown", shown(&system), expected.into());
    check("own, owner", text(&own, 1), "O:S-1-5-21-0-0-0-1000".into());
    check("system, owner", text(&system, 1), "O:BA".into());
    check("windows, shown", shown(r"C:\Windows"), OF_INSTALLER.into());
}

fn grants() {
    let shared = format!("{SYSTEM_FOLDER}\\shared");
    let (first, deep) = (
        format!("{shared}\\first.txt"),
        format!("{shared}\\in\\deep.txt"),
    );
    fs::create_dir_all(format!("{shared}\\in")).unwrap();
    fs::write(&first, "text").unwrap();
    icacls(&[&shared, "/grant", "Users:(OI)(CI)M"]);
    check("granted, writing", write(MEDIUM, &first), 0);
    check("granted, creating deep", create(MEDIUM, &deep), 0);
    check("granted, deleting", delete(MEDIUM, &deep), 0);
    let beside = format!("{SYSTEM_FOLDER}\\system.txt");
    check("beside it, writing", write(MEDIUM, &beside), DENIED);
    check(
        "granted, inherited",
        shown(&first).contains(r"BUILTIN\Users:(I)(M)"),
        true,
    );
    icacls(&[&shared, "/remove", "*S-1-5-32-545"]);
    check("no longer granted", write(MEDIUM, &first), DENIED);
}

fn denies() {
    let file = at("denied.txt");
    fs::write(&file, "text").unwrap();
    icacls(&[&file, "/deny", "usuario:R"]);
    check("denied, reading", read(MEDIUM, &file), DENIED);
    check(
        "denied, reading as administrator",
        read(HIGH, &file),
        DENIED,
    );
    check(
        "denied, attributes",
        with(MEDIUM, || fs::metadata(&file).is_ok()),
        true,
    );
    icacls(&[&file, "/remove:d", "usuario"]);
    check("no longer denied", read(MEDIUM, &file), 0);

    icacls(&[&file, "/deny", "Everyone:(DE)"]);
    // The folder gives the right to delete what is in it.
    check("its folder lets it be deleted", delete(MEDIUM, &file), 0);
    fs::write(&file, "text").unwrap();
    check(
        "new with the same name",
        shown(&file).contains("DENY"),
        false,
    );

    let program = at("program.exe");
    fs::copy(env::current_exe().unwrap(), &program).unwrap();
    icacls(&[&program, "/deny", "Everyone:(X)"]);
    let opened = Command::new(&program).arg("nothing").output();
    check("denied, running", code(opened), DENIED);
    icacls(&[&program, "/reset"]);
    let opened = Command::new(&program).arg("nothing").output();
    check("running", code(opened), 0);
}

fn locked_out() {
    let folder = at("locked");
    let file = format!("{folder}\\file.txt");
    fs::create_dir(&folder).unwrap();
    fs::write(&file, "text").unwrap();
    icacls(&[&folder, "/setowner", "SYSTEM"]);
    icacls(&[&folder, "/inheritance:r"]);
    check("locked, reading", read(HIGH, &file), DENIED);
    check("locked, listing", code(fs::read_dir(&folder)), DENIED);
    check(
        "locked, changing",
        run("icacls", &[&folder, "/reset"]).0,
        DENIED,
    );
    let (code, text) = run("takeown", &["/f", &folder, "/r", "/d", "y"]);
    check("takeown", code, 0);
    println!("{text}");
    check("taken, reading", read(HIGH, &file), 0);
    check(
        "taken, shown",
        shown(&folder),
        r"WINDROST\usuario:(OI)(CI)(F)".into(),
    );
    icacls(&[&folder, "/reset", "/t"]);
    check("reset", shown(&folder).contains("(I)"), true);

    let theirs = at("theirs.txt");
    fs::write(&theirs, "text").unwrap();
    check("takeown /a", run("takeown", &["/f", &theirs, "/a"]).0, 0);
    icacls(&[&theirs, "/inheritance:r", "/grant", "Users:R"]);
    check("of the administrators, reading", read(MEDIUM, &theirs), 0);
    check(
        "of the administrators, writing",
        write(MEDIUM, &theirs),
        DENIED,
    );
    let name = wide(&theirs);
    let set = with(MEDIUM, || unsafe {
        SetNamedSecurityInfoW(name.as_ptr(), 1, 4, null(), null(), null(), null())
    });
    check("of the administrators, permissions", set, 5);
}

fn moves() {
    let (from, to) = (at("from"), at("to"));
    fs::create_dir(&from).unwrap();
    fs::create_dir(&to).unwrap();
    icacls(&[&to, "/grant", "Users:(OI)(CI)R"]);
    let file = format!("{from}\\file.txt");
    fs::write(&file, "text").unwrap();
    icacls(&[&file, "/grant", "Everyone:W"]);
    let moved = format!("{to}\\file.txt");
    fs::rename(&file, &moved).unwrap();
    let now = shown(&moved);
    check("moved, its own", now.contains("Everyone:(W)"), true);
    check(
        "moved, not those of the new folder",
        now.contains(r"BUILTIN\Users"),
        false,
    );
    let copy = at("copy.txt");
    fs::copy(&moved, &copy).unwrap();
    check(
        "copied, not its own",
        shown(&copy).contains("Everyone"),
        false,
    );
    let renamed = at("to-renamed");
    fs::rename(&to, &renamed).unwrap();
    let inside = shown(&format!("{renamed}\\file.txt"));
    check("folder moved", inside, now.clone());
    // Another one takes its place.
    let (old, new) = (format!("{renamed}\\file.txt"), at("new.txt"));
    fs::write(&new, "new").unwrap();
    let replaced = unsafe {
        ReplaceFileW(
            wide(&old).as_ptr(),
            wide(&new).as_ptr(),
            null(),
            0,
            null(),
            null(),
        )
    };
    check(
        "replaced",
        (replaced, fs::read_to_string(&old).ok()),
        (1, Some("new".into())),
    );
    check("replaced, the permissions stay", shown(&old), now);
}

fn levels() {
    let file = at("level.txt");
    fs::write(&file, "text").unwrap();
    icacls(&[&file, "/setintegritylevel", "H"]);
    check("high, writing from medium", write(MEDIUM, &file), DENIED);
    check("high, reading from medium", read(MEDIUM, &file), 0);
    check("high, writing", write(HIGH, &file), 0);
    let said = shown(&file).contains(r"Mandatory Label\High Mandatory Level:(NW)");
    check("high, shown", said, true);
    // Its folder is medium, and it lets it: its level does not count there. The same as Windows.
    check("high, deleting from medium", delete(MEDIUM, &file), 0);
    let folder = at("low");
    fs::create_dir(&folder).unwrap();
    icacls(&[&folder, "/setintegritylevel", "(OI)(CI)L"]);
    check(
        "low, creating",
        create(LOW, &format!("{folder}\\file.txt")),
        0,
    );
    let label = descriptor("S:(ML;;NW;;;HI)");
    let name = wide(&format!("{folder}\\file.txt"));
    let set = with(MEDIUM, || unsafe {
        SetFileSecurityW(name.as_ptr(), 0x10, label)
    });
    let error = io::Error::last_os_error().raw_os_error();
    check("a level above one's own", (set, error), (0, Some(1314)));
}

/// What `authz` lets a program of that level do with something, and the error.
fn authorized(level: u32, descriptor: *const c_void, wanted: u32) -> (u32, u32) {
    let (mut granted, mut error) = (u32::MAX, u32::MAX);
    let (mut manager, mut context, mut results) = (0, 0, 0);
    let request = [wanted as u64, 0, 0, 0, 0];
    let mut reply = [1, &raw mut granted as u64, 0, &raw mut error as u64];
    with(level, || {
        let mut token = 0;
        // SAFETY: the pointers are valid during the calls, and each thing is freed once.
        unsafe {
            assert!(OpenThreadToken(-2, 8, 1, &mut token) != 0);
            assert!(AuthzInitializeResourceManager(1, 0, 0, 0, null(), &mut manager) != 0);
            let made =
                AuthzInitializeContextFromToken(0, token, manager, null(), 0, 0, &mut context);
            assert!(made != 0);
            let done = AuthzAccessCheck(
                0,
                context,
                &request,
                0,
                descriptor,
                0,
                0,
                &mut reply,
                &mut results,
            );
            assert!(done != 0);
            AuthzFreeHandle(results);
            AuthzFreeContext(context);
            AuthzFreeResourceManager(manager);
            CloseHandle(token);
        }
    });
    (granted, error)
}

fn functions() {
    // The descriptor with which something is created.
    let folder = at("created");
    let wanted = descriptor("D:P(A;OICI;FA;;;BA)(A;OICI;FR;;;BU)");
    let security = Attributes {
        size: size_of::<Attributes>() as u32,
        descriptor: wanted,
        inherit: 0,
    };
    let made = unsafe { CreateDirectoryW(wide(&folder).as_ptr(), &security) };
    check("created with permissions", made, 1);
    let expected = "D:PAI(A;OICI;FA;;;BA)(A;OICI;FR;;;BU)";
    check("created, shown", text(&folder, 4), expected.into());
    check(
        "created, from medium",
        create(MEDIUM, &format!("{folder}\\a.txt")),
        DENIED,
    );
    check(
        "created, as administrator",
        create(HIGH, &format!("{folder}\\a.txt")),
        0,
    );

    // Without saying anything of what is inherited, it is not inherited.
    let file = at("exact.txt");
    fs::write(&file, "text").unwrap();
    let exact = descriptor("D:(A;;FR;;;WD)");
    let done = unsafe { SetFileSecurityW(wide(&file).as_ptr(), 4, exact) };
    check(
        "exact",
        (done, text(&file, 4)),
        (1, "D:(A;;FR;;;WD)".into()),
    );
    check("exact, writing", write(HIGH, &file), DENIED);

    let mapping = [0x12_0089, 0x12_0116, 0x12_00A0, 0x1F_01FF];
    let only = descriptor("O:BAG:BAD:(A;;FA;;;BA)(A;;FR;;;WD)");
    for (level, wanted, expected) in [
        (MEDIUM, mapping[0], (mapping[0], 0)),
        (MEDIUM, mapping[1], (0, DENIED as u32)),
        (HIGH, mapping[1], (mapping[1], 0)),
        (MEDIUM, 0x200_0000, (mapping[0], 0)),
        (HIGH, 0x200_0000, (mapping[3], 0)),
    ] {
        let what = format!("authz, {wanted:#x} from {level:#x}");
        check(&what, authorized(level, only, wanted), expected);
    }
    let allowed = |level, wanted| {
        with(level, || {
            let (mut token, mut granted, mut result, mut size) = (0, 0, 0, 0);
            unsafe {
                OpenThreadToken(-2, 8, 1, &mut token);
                let size = &mut size;
                let (granted_at, result_at) = (&mut granted, &mut result);
                AccessCheck(
                    only,
                    token,
                    wanted,
                    &mapping,
                    null_mut(),
                    size,
                    granted_at,
                    result_at,
                );
                CloseHandle(token);
            }
            (granted, result)
        })
    };
    check(
        "AccessCheck, reading",
        allowed(MEDIUM, 1 << 31),
        (0x12_0089, 1),
    );
    check("AccessCheck, writing", allowed(MEDIUM, 1 << 30), (0, 0));
    check(
        "AccessCheck, administrator",
        allowed(HIGH, 1 << 30),
        (0x12_0116, 1),
    );

    let guarded = read(HIGH, r"C:\Windows\keeper\permissions");
    check("where they are is not read", guarded, DENIED);
    let (code, said) = run("icacls", &[FOLDER, "/grant", "nobody:F"]);
    let expected = "nobody: No mapping between account names and security IDs was done.";
    check(
        "unknown account",
        (code, said.starts_with(expected)),
        (1332, true),
    );
}

/// The folders of the system belong to whoever installs it. An administrator can take them, change
/// them and leave them as they were.
fn system_folders() {
    const WINDOWS: &str = r"C:\Windows";
    const SYSTEM32: &str = r"C:\Windows\System32";
    const KERNEL: &str = r"C:\Windows\System32\kernel32.dll";
    let grant = |path| run("icacls", &[path, "/grant", "Users:(OI)(CI)M"]).0;
    for path in [WINDOWS, SYSTEM32, r"C:\Program Files"] {
        check(path, text(path, 1), INSTALLER.into());
        check(path, shown(path), OF_INSTALLER.into());
        check(&format!("{path}, without taking it"), grant(path), DENIED);
    }
    let new = |folder| format!("{folder}\\permissions.txt");
    check("of the installer, creating", create(HIGH, &new(WINDOWS)), 0);
    fs::remove_file(new(WINDOWS)).unwrap();

    check("taking it", run("takeown", &["/f", WINDOWS, "/a"]).0, 0);
    check("whose it is now", text(WINDOWS, 1), "O:BA".into());
    check("and then changing it", grant(WINDOWS), 0);
    check("the users can write", create(MEDIUM, &new(WINDOWS)), 0);
    fs::remove_file(new(WINDOWS)).unwrap();
    // It inherits nothing, as in Windows, and the guardian has its own protection.
    check("not in System32", create(MEDIUM, &new(SYSTEM32)), DENIED);
    check("nor what the guardian uses", write(HIGH, KERNEL), DENIED);
    for path in [KERNEL, r"C:\Windows\Keeper"] {
        run("takeown", &["/f", path, "/a"]);
        check(&format!("{path} is not changed"), grant(path), DENIED);
    }

    icacls(&[WINDOWS, "/reset"]);
    icacls(&[WINDOWS, "/setowner", r"NT SERVICE\TrustedInstaller"]);
    check("as it was", shown(WINDOWS), OF_INSTALLER.into());
    check("whose it was", text(WINDOWS, 1), INSTALLER.into());
    check("the users cannot", create(MEDIUM, &new(WINDOWS)), DENIED);
    check("nor change it again", grant(WINDOWS), DENIED);

    system_files();

    let profile = r"C:\Users\usuario";
    let before = shown(profile);
    check("the folder of the user", grant(profile), 0);
    let has_changed = shown(profile).contains(r"BUILTIN\Users:(OI)(CI)(M)");
    check("is changed", has_changed, true);
    icacls(&[profile, "/reset"]);
    check("and is as it was", shown(profile), before);
}

/// One that nothing needs while the test is running.
const VICTIM: &str = r"C:\Windows\System32\forfiles.exe";
const VICTIM_RULES: &str = r"NT SERVICE\TrustedInstaller:(F) BUILTIN\Administrators:(RX) NT AUTHORITY\SYSTEM:(RX) BUILTIN\Users:(RX) APPLICATION PACKAGE AUTHORITY\ALL APPLICATION PACKAGES:(RX) APPLICATION PACKAGE AUTHORITY\ALL RESTRICTED APPLICATION PACKAGES:(RX)";

/// Takes the file of the system and adds something at the end of it.
fn spoil() {
    check("taking a file", run("takeown", &["/f", VICTIM, "/a"]).0, 0);
    icacls(&[VICTIM, "/grant", "Administrators:F"]);
    let mut file = fs::OpenOptions::new().append(true).open(VICTIM).unwrap();
    file.write_all(b"spoilt").unwrap();
}

/// The files that windrost brings are also of the installer. `sfc` sees which have changed, and
/// `secedit` gives them their permissions back.
fn system_files() {
    let sfc = |option: &str| run("sfc", &[option]);
    let says = |(code, text): (i32, String), words: &str| (code, text.contains(words));
    const FINE: &str = "did not find any integrity violations";
    check("a file, whose", text(VICTIM, 1), INSTALLER.into());
    check("a file", shown(VICTIM), VICTIM_RULES.into());
    check("a file, reading", read(MEDIUM, VICTIM), 0);
    check("a file, writing", write(HIGH, VICTIM), DENIED);
    let moved = fs::rename(VICTIM, format!("{VICTIM}.old"));
    check("a file, renaming", moved.is_err(), true);
    check("a file, deleting", fs::remove_file(VICTIM).is_err(), true);
    check(
        "a file, on top",
        fs::copy(r"C:\Windows\System32\where.exe", VICTIM).is_err(),
        true,
    );
    check("sfc, all", says(sfc("/verifyonly"), FINE), (0, true));
    check(
        "sfc, one",
        says(sfc(&format!("/scanfile={VICTIM}")), FINE),
        (0, true),
    );
    let other = sfc(r"/verifyfile=C:\Windows\nothing.txt");
    check(
        "sfc, not of the system",
        says(other, "could not perform"),
        (1, true),
    );

    // SAFETY: the names end in a null.
    let is_protected = |path: &str| unsafe { SfcIsFileProtected(0, wide(path).as_ptr()) };
    check("SfcIsFileProtected", is_protected(VICTIM), 1);
    check(
        "with a variable",
        is_protected(r"%windir%\system32\FORFILES.exe"),
        1,
    );
    check("not another", is_protected(r"C:\Windows\other.exe"), 0);

    spoil();
    let found = sfc("/scannow");
    let line = format!("{VICTIM} (changed)");
    check("sfc, spoilt", (found.0, found.1.contains(&line)), (1, true));
    check(
        "and says when",
        found.1.contains("after the next reboot"),
        true,
    );
    const INSIDE: &str = r"C:\Windows\permissions-test";
    fs::create_dir(INSIDE).unwrap();
    let before = shown(INSIDE);
    icacls(&[INSIDE, "/grant", "Users:(OI)(CI)F"]);
    icacls(&[INSIDE, "/setintegritylevel", "H"]);

    const TEMPLATE: &str = r"C:\Windows\inf\defltbase.inf";
    let start = Instant::now();
    let given = run(
        "secedit",
        &["/configure", "/cfg", TEMPLATE, "/db", "defltbase.sdb"],
    );
    println!("secedit: {} ms", start.elapsed().as_millis());
    check("secedit", says(given, "completed successfully"), (0, true));
    check("a file, whose again", text(VICTIM, 1), INSTALLER.into());
    check("a file again", shown(VICTIM), VICTIM_RULES.into());
    check("and closed again", write(HIGH, VICTIM), DENIED);
    check("a folder again", shown(INSIDE), before);
    fs::remove_dir(INSIDE).unwrap();
    let other = run("secedit", &["/configure", "/cfg", "other.inf"]).0;
    check("secedit, another template", other, 1);
}

fn saves() {
    let folder = at("saved");
    fs::create_dir(&folder).unwrap();
    for name in ["a.txt", "b.txt"] {
        fs::write(format!("{folder}\\{name}"), "text").unwrap();
    }
    let (first, list) = (format!("{folder}\\a.txt"), at("list.txt"));
    icacls(&[&first, "/grant", "Everyone:(RX,W)"]);
    let before = shown(&first);
    icacls(&[&folder, "/save", &list, "/t"]);
    icacls(&[&folder, "/reset", "/t", "/q"]);
    check("before restoring", shown(&first) == before, false);
    icacls(&[FOLDER, "/restore", &list]);
    check("restored", shown(&first), before);
}

fn many() {
    const COUNT: usize = 250;
    let folder = at("many");
    fs::create_dir(&folder).unwrap();
    let names: Vec<_> = (0..COUNT)
        .map(|n| format!("{folder}\\a rather long name {n}.txt"))
        .collect();
    names
        .iter()
        .for_each(|name| fs::write(name, "text").unwrap());
    let measure = || {
        let start = Instant::now();
        names
            .iter()
            .for_each(|name| drop(fs::File::open(name).unwrap()));
        start.elapsed().as_micros() as usize / COUNT
    };
    let before = measure();
    let start = Instant::now();
    icacls(&[&folder, "/grant", "Everyone:(OI)(CI)R", "/t", "/q"]);
    println!("changing {COUNT}: {} ms", start.elapsed().as_millis());
    println!(
        "opening each: {before} us before and {} us after",
        measure()
    );
    let last = shown(names.last().unwrap());
    check("the last of many", last.contains("Everyone:(R)"), true);
    let start = Instant::now();
    fs::remove_dir_all(&folder).unwrap();
    println!("deleting {COUNT}: {} ms", start.elapsed().as_millis());
}

fn clean() {
    for folder in [FOLDER, SYSTEM_FOLDER] {
        if Path::new(folder).exists() {
            run("takeown", &["/f", folder, "/r", "/d", "y"]);
            run("icacls", &[folder, "/reset", "/t", "/c", "/q"]);
            let _ = fs::remove_dir_all(folder);
        }
    }
}

/// Before restarting it leaves some permissions, and afterwards it looks at them.
/// What one of the names of a file closes, another one does not open.
fn links() {
    let (first, second) = (at("first.txt"), at("second.txt"));
    fs::write(&first, "text").unwrap();
    if let Err(error) = fs::hard_link(&first, &second) {
        // A disk that is still FAT32 has none.
        check("linked", error.raw_os_error(), Some(50));
        return;
    }
    // With `R`, adding another name would not be let either.
    icacls(&[&first, "/deny", "usuario:(RD)"]);
    check("linked, denied by the other", read(MEDIUM, &second), DENIED);
    check(
        "linked, shown by the other",
        shown(&second).contains("(DENY)"),
        true,
    );
    let third = at("third.txt");
    fs::hard_link(&second, &third).unwrap();
    check("linked later, denied", read(MEDIUM, &third), DENIED);
    fs::remove_file(&first).unwrap();
    check("linked, without the first", read(MEDIUM, &third), DENIED);
    icacls(&[&second, "/reset"]);
    check("linked, reset by the other", read(MEDIUM, &third), 0);

    let closed = at("closed");
    let (inside, outside) = (format!("{closed}\\file.txt"), at("outside.txt"));
    fs::create_dir(&closed).unwrap();
    fs::write(&inside, "text").unwrap();
    fs::hard_link(&inside, &outside).unwrap();
    check("linked outside", read(MEDIUM, &outside), 0);
    icacls(&[&closed, "/deny", "Everyone:(OI)(CI)R"]);
    check("linked outside, closed", read(MEDIUM, &outside), DENIED);
    icacls(&[&closed, "/reset"]);

    let system = format!("{SYSTEM_FOLDER}\\linked.txt");
    let (theirs, ours) = (at("not-theirs.txt"), at("ours.txt"));
    fs::write(&system, "text").unwrap();
    let link = with(MEDIUM, || code(fs::hard_link(&system, &theirs)));
    check("linking what is of the system", link, DENIED);
    fs::hard_link(&system, &ours).unwrap();
    check("of the system, reading", read(MEDIUM, &ours), 0);
    check("of the system, writing", write(MEDIUM, &ours), DENIED);
    check("of the system, as administrator", write(HIGH, &ours), 0);
}

fn restart() -> bool {
    let (file, moved) = (format!("{KEPT}\\file.txt"), format!("{KEPT}\\moved.txt"));
    if !Path::new(KEPT).exists() {
        fs::create_dir(KEPT).unwrap();
        fs::write(&file, "text").unwrap();
        icacls(&[KEPT, "/grant", "Users:(OI)(CI)RX"]);
        icacls(&[&file, "/deny", "Everyone:(WD,AD)"]);
        icacls(&[&file, "/setintegritylevel", "H"]);
        // And another one comes from a folder that gives something else.
        let from = format!("{KEPT}-from");
        fs::create_dir(&from).unwrap();
        icacls(&[&from, "/grant", "Everyone:(OI)(CI)RX"]);
        fs::write(format!("{from}\\moved.txt"), "text").unwrap();
        fs::rename(format!("{from}\\moved.txt"), &moved).unwrap();
        // The user is left without the programs, and gets them back when it starts.
        run("takeown", &["/f", r"C:\Program Files", "/a"]);
        icacls(&[r"C:\Program Files", "/deny", "Users:(OI)(CI)RX"]);
        // One is spoilt, and nobody can read it or another one.
        spoil();
        icacls(&[VICTIM, "/deny", "Everyone:RX"]);
        run("takeown", &["/f", OTHER, "/a"]);
        icacls(&[OTHER, "/inheritance:r"]);
        let _ = Command::new("shutdown").args(["/r", "/t", "0"]).status();
        return false;
    }
    let programs = shown(r"C:\Program Files");
    for path in [VICTIM, OTHER] {
        check("a file is back", shown(path), VICTIM_RULES.into());
        check("for the user", read(MEDIUM, path), 0);
    }
    let (code, said) = run("sfc", &["/verifyonly"]);
    check(
        "and nothing is spoilt",
        (code, said.contains("did not")),
        (0, true),
    );
    check("the programs are back", programs, OF_INSTALLER.into());
    println!("{}", shown(&file));
    check("kept, what is denied", write(HIGH, &file), DENIED);
    check("kept, reading", read(MEDIUM, &file), 0);
    let now = shown(&file);
    check(
        "kept, inherited",
        now.contains(r"BUILTIN\Users:(I)(RX)"),
        true,
    );
    let brought = shown(&moved);
    check(
        "moved, what it inherited there",
        (
            brought.contains("Everyone:(I)(RX)"),
            brought.contains("Users:"),
        ),
        (true, false),
    );
    check(
        "kept, level",
        now.contains("High Mandatory Level:(NW)"),
        true,
    );
    true
}

/// The page "Seguridad" of the properties of something, which this program has opened.
struct Page {
    sheet: usize,
    page: usize,
}

impl Page {
    const GROUPS: i32 = 203;

    fn open(path: &str) -> Self {
        const PATH: u32 = 2;
        let name = path.rsplit('\\').next().unwrap_or(path);
        // SAFETY: the text ends in a null.
        unsafe { SHObjectProperties(0, PATH, wide(path).as_ptr(), null()) };
        Self::find(name, 3)
    }

    /// That of several things in the folder of the test.
    fn open_several(names: &[&str]) -> Self {
        const DATA_OBJECT: [u8; 16] = [0xE, 1, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
        // SAFETY: the texts end in a null, and the lists are not freed.
        unsafe {
            let list = |path: &str| ILCreateFromPathW(wide(path).as_ptr());
            let children = names.iter().map(|name| ILFindLastID(list(&at(name))));
            let children: Vec<_> = children.collect();
            let (count, mut data) = (children.len() as u32, 0);
            let from = children.as_ptr();
            SHCreateDataObject(list(FOLDER), count, from, 0, &DATA_OBJECT, &mut data);
            check("several at once", SHMultiFileProperties(data, 0), 0);
        }
        Self::find(&format!("{}, …", names[0]), 2)
    }

    fn find(name: &str, tab_count: isize) -> Self {
        const GET_TABS: u32 = 0x474;
        const COUNT_TABS: u32 = 0x1304;
        let title = wide(&format!("Propiedades: {name}"));
        // SAFETY: the texts end in a null, and the windows are of this program.
        unsafe {
            let find = || FindWindowW(null(), title.as_ptr());
            check("the properties open", wait(|| find() != 0), true);
            let sheet = find();
            let tabs = SendMessageW(sheet, GET_TABS, 0, 0) as usize;
            check("its tabs", SendMessageW(tabs, COUNT_TABS, 0, 0), tab_count);
            let own = Self { sheet, page: 0 };
            own.turn(1, Self::GROUPS)
        }
    }

    /// Goes to another page, which has that control.
    fn turn(&self, to: usize, control: i32) -> Self {
        const SET_CURRENT: u32 = 0x465;
        // SAFETY: the windows are of this program.
        unsafe {
            SendMessageW(self.sheet, SET_CURRENT, to, 0);
            let mut page = 0;
            loop {
                page = FindWindowExW(self.sheet, page, null(), null());
                if page == 0 || GetDlgItem(page, control) != 0 {
                    return Self {
                        sheet: self.sheet,
                        page,
                    };
                }
            }
        }
    }

    /// What the page "Acceso efectivo" says that somebody can do, one letter for each right after
    /// the one of everything.
    fn effective(&self, who: &str) -> String {
        const SET_TEXT: u32 = 0xC;
        const COMMAND: u32 = 0x111;
        const GET_CHECK: u32 = 0xF0;
        const WHO: i32 = 301;
        const SEE: usize = 302;
        let page = self.turn(2, WHO).page;
        // SAFETY: the text ends in a null.
        unsafe {
            let name = wide(who);
            SendMessageW(GetDlgItem(page, WHO), SET_TEXT, 0, name.as_ptr() as isize);
            SendMessageW(page, COMMAND, SEE, 0);
            let is_marked = |id| SendMessageW(GetDlgItem(page, id), GET_CHECK, 0, 0) == 1;
            let marks = (310..324).map(|id| if is_marked(id) { '+' } else { '.' });
            marks.collect()
        }
    }

    fn text(&self, message: u32, control: i32, at: usize) -> String {
        let mut text = [0u16; 512];
        // SAFETY: what is read is shorter.
        let length = unsafe {
            let control = GetDlgItem(self.page, control);
            SendMessageW(control, message, at, text.as_mut_ptr() as isize)
        };
        String::from_utf16_lossy(&text[..length.max(0) as usize])
    }

    fn owner(&self) -> String {
        const GET_TEXT: u32 = 0xD;
        self.text(GET_TEXT, 202, 512)
    }

    /// Those that have some rule.
    fn groups(&self) -> Vec<String> {
        const COUNT: u32 = 0x18B;
        const GET_TEXT: u32 = 0x189;
        // SAFETY: it carries no pointers.
        let count = unsafe { SendMessageW(GetDlgItem(self.page, Self::GROUPS), COUNT, 0, 0) };
        let count = count.max(0) as usize;
        (0..count)
            .map(|at| self.text(GET_TEXT, Self::GROUPS, at))
            .collect()
    }

    /// Chooses one, and says what is marked: each row allowed (`+`), denied (`-`) or not (`.`).
    fn marks(&self, who: &str) -> String {
        const CHOOSE: u32 = 0x186;
        const COMMAND: u32 = 0x111;
        const GET_CHECK: u32 = 0xF0;
        let Some(at) = self.groups().iter().position(|one| one == who) else {
            return "missing".into();
        };
        // SAFETY: they carry no pointers.
        unsafe {
            let list = GetDlgItem(self.page, Self::GROUPS);
            SendMessageW(list, CHOOSE, at, 0);
            let changed = 1 << 16 | Self::GROUPS as usize;
            SendMessageW(self.page, COMMAND, changed, list as isize);
            let is_marked = |id| SendMessageW(GetDlgItem(self.page, id), GET_CHECK, 0, 0) == 1;
            let mark = |row| match (is_marked(210 + 2 * row), is_marked(211 + 2 * row)) {
                (false, false) => '.',
                (true, false) => '+',
                (false, true) => '-',
                (true, true) => '*',
            };
            (0..6).map(mark).collect()
        }
    }

    /// Waits while whoever has the keyboard changes them.
    fn wait_for_change(&self, step: u32) {
        // SAFETY: it carries no pointers.
        let is_free = || unsafe { IsWindowEnabled(self.sheet) != 0 };
        println!("security page {step}: open");
        check("the editor opens", wait(|| !is_free()), true);
        check("and is closed", wait(is_free), true);
        // It reads them again right after.
        thread::sleep(Duration::from_millis(500));
    }

    fn close(self) {
        const CLOSE: u32 = 0x10;
        // SAFETY: it carries no pointers.
        unsafe { SendMessageW(self.sheet, CLOSE, 0, 0) };
    }
}

fn wait(is_done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !is_done() {
        if start.elapsed() > Duration::from_secs(90) {
            return false;
        }
        thread::sleep(Duration::from_millis(100));
    }
    true
}

/// The page of the properties, and the dialog that changes them with the keyboard. It runs without
/// the rights of an administrator, like the desktop.
fn pages() {
    let page = Page::open(FOLDER);
    check(
        "whose the folder is",
        page.owner(),
        r"WINDROST\usuario".into(),
    );
    let shown = [r"WINDROST\usuario", r"BUILTIN\Users"].map(|who| page.marks(who));
    println!("{:?} {shown:?}", page.groups());
    check("the user can do everything", &shown[0][..5], "+++++");
    check(
        "effective, the user",
        page.effective("usuario"),
        "+".repeat(14),
    );
    check(
        "effective, a group",
        page.effective("Users"),
        ".".repeat(14),
    );
    check("effective, nobody", page.effective("nadie"), ".".repeat(14));
    page.turn(1, Page::GROUPS);
    page.wait_for_change(1);
    check(
        "everyone can modify",
        page.marks("Everyone"),
        ".++++.".into(),
    );
    page.close();

    let page = Page::open(&at("note"));
    check(
        "the file inherits it",
        page.marks("Everyone"),
        ".++++.".into(),
    );
    page.wait_for_change(2);
    let marks = page.marks(r"BUILTIN\Users");
    check("the users cannot read", marks.get(3..4), Some("-"));
    check("nor more than that", marks.get(4..), Some(".."));
    // What is denied to its group is denied to the user, except what the owner always can. It can
    // be asked for by its identifier too.
    for who in ["usuario", "S-1-5-21-0-0-0-1000"] {
        check(
            "effective, denied",
            page.effective(who),
            ".+...+++++++++".into(),
        );
    }
    // Waiting for the file is not denied.
    let note = text(&at("note"), 4);
    let denies = note.contains("(D;;CCSWLORC;;;BU)");
    check("the one that denies", denies, true);
    check("and is seen", code(fs::read(at("note"))), DENIED);
    page.close();

    // Without the rights of an administrator it can be seen, and to change it they are asked for.
    let page = Page::open(SYSTEM_FOLDER);
    check("not yet", page.marks("Everyone"), "missing".into());
    page.wait_for_change(3);
    check("everyone can read", page.marks("Everyone"), "...+..".into());
    page.close();
    deleted_by_folder();
    several();
}

/// What says that the folder is enough to delete something.
fn deleted_by_folder() {
    const GET_TEXT: u32 = 0xD;
    const NOTICE: i32 = 206;
    const DELETE_ROW: i32 = 10;
    let folder = at("protected");
    fs::create_dir(&folder).unwrap();
    icacls(&[&folder, "/deny", "usuario:(OI)(CI)(DE,DC)"]);
    let (loose, kept) = (at("loose.txt"), format!("{folder}\\kept.txt"));
    for path in [&loose, &kept] {
        fs::write(path, "text").unwrap();
    }
    icacls(&[&loose, "/deny", "usuario:(DE)"]);
    for (path, notice, row) in [
        (
            &loose,
            "Puedes eliminarlo aunque aquí no se permita: lo permite su carpeta.",
            "Eliminar (lo permite su carpeta)",
        ),
        (
            &kept,
            "Para cambiar los permisos, pulsa Editar.",
            "Eliminar",
        ),
    ] {
        let page = Page::open(path);
        let said = page.text(GET_TEXT, NOTICE, 512);
        check("whether its folder lets it", said, notice.into());
        // Time for the pictures.
        println!("deletion page of {path}: open");
        thread::sleep(Duration::from_secs(4));
        let marks = page.effective("usuario");
        // As in Windows, only its own rules are marked.
        check(
            "effective, deleting",
            marks.chars().nth(DELETE_ROW as usize),
            Some('.'),
        );
        let effective = page.turn(2, 330 + DELETE_ROW);
        let said = effective.text(GET_TEXT, 330 + DELETE_ROW, 512);
        check("effective, why", said, row.into());
        println!("effective page of {path}: open");
        thread::sleep(Duration::from_secs(4));
        page.close();
    }
    check("kept", delete(MEDIUM, &kept), DENIED);
    check("loose", delete(MEDIUM, &loose), 0);
}

/// Those of several things at once: two files and a folder.
fn several() {
    const GET_TEXT: u32 = 0xD;
    const GET_CHECK: u32 = 0xF0;
    const SET_CHECK: u32 = 0xF1;
    const PRESS: u32 = 0x471;
    const ACCEPT: usize = 3;
    const HIDDEN: i32 = 112;
    let hide = |name| Command::new("attrib").args(["+h", &at(name)]).status();
    check("hidden", hide("b.txt").unwrap().success(), true);
    let page = Page::open_several(&["a.txt", "b.txt", "sub"]);
    let general = page.turn(0, HIDDEN);
    let count = || general.text(GET_TEXT, 102, 512);
    let is_counted = wait(|| count() == "3 archivos, 1 carpeta");
    check(
        "what there is",
        (is_counted, count()),
        (true, "3 archivos, 1 carpeta".into()),
    );
    check(
        "its size",
        general.text(GET_TEXT, 105, 512),
        "12 bytes".into(),
    );
    check(
        "of what kind",
        general.text(GET_TEXT, 103, 512),
        "Varios tipos".into(),
    );
    let place = format!("Todos en {FOLDER}");
    check("where", general.text(GET_TEXT, 104, 512), place);
    // SAFETY: they carry no pointers.
    let hidden = |message, value| unsafe {
        SendMessageW(GetDlgItem(general.page, HIDDEN), message, value, 0)
    };
    check("only one is hidden", hidden(GET_CHECK, 0), 2);
    let page = page.turn(1, Page::GROUPS);
    check("all the same", page.marks("Everyone"), ".++++.".into());
    page.wait_for_change(4);
    check("one more", page.marks(r"BUILTIN\Users"), "..++..".into());
    hidden(SET_CHECK, 1);
    // SAFETY: it carries no pointers.
    unsafe { SendMessageW(page.sheet, PRESS, ACCEPT, 0) };
    let is_hidden = |name| {
        const HIDDEN: u32 = 2;
        fs::metadata(at(name)).unwrap().file_attributes() & HIDDEN != 0
    };
    let are_hidden = || ["a.txt", "b.txt", "sub"].iter().all(|name| is_hidden(name));
    check("all are hidden", wait(are_hidden), true);

    let page = Page::open_several(&["sub", "note"]);
    check(
        "they differ",
        (page.owner(), page.groups().len()),
        ("(varios)".into(), 0),
    );
    page.wait_for_change(5);
    check("no longer", page.marks(r"BUILTIN\Users"), "..++..".into());
    page.close();
}

fn window() {
    const LIST: u32 = 4;
    clean();
    fs::create_dir(FOLDER).unwrap();
    fs::create_dir(SYSTEM_FOLDER).unwrap();
    fs::create_dir(at("sub")).unwrap();
    for name in ["note", "a.txt", "b.txt", r"sub\c.txt"] {
        fs::write(at(name), "text").unwrap();
    }
    WRONG.fetch_add(limited::run_as_user(), Relaxed);
    let folder = text(FOLDER, LIST);
    check(
        "the folder no longer inherits",
        folder.starts_with("D:P"),
        true,
    );
    let rule = "(A;OICI;0x1301bf;;;WD)";
    check("its new rule", folder.contains(rule), true);
    println!("{folder}");
    // Each one inherits as before, and has the rule that all of them have been given.
    let rule = "(A;OICI;0x1200a9;;;BU)";
    for (name, rule) in [
        ("a.txt", "(A;;0x1200a9;;;BU)"),
        ("b.txt", "(A;;0x1200a9;;;BU)"),
        ("sub", rule),
        ("note", "(A;;0x1200a9;;;BU)"),
    ] {
        let own = text(&at(name), LIST);
        println!("{name}: {own}");
        let is_so = own.contains(rule) && own.contains("ID;0x1301bf;;;WD)");
        check(name, is_so, true);
    }
    check("what denied is gone", read(MEDIUM, &at("note")), 0);
    let system = text(SYSTEM_FOLDER, LIST);
    check(
        "as an administrator",
        system.contains("(A;OICI;FR;;;WD)"),
        true,
    );
    println!("{system}");
    clean();
}

fn main() -> ExitCode {
    let first = env::args().nth(1);
    match first.as_deref() {
        Some("user") => {
            pages();
            return ExitCode::from(WRONG.load(Relaxed).min(99) as u8);
        }
        Some("window") => {
            window();
            println!("file permissions window: {} wrong", WRONG.load(Relaxed));
            return ExitCode::SUCCESS;
        }
        Some("restart") => {
            if !restart() {
                return ExitCode::SUCCESS;
            }
        }
        Some(_) => return ExitCode::SUCCESS,
        None => {
            clean();
            fs::create_dir(FOLDER).unwrap();
            fs::create_dir(SYSTEM_FOLDER).unwrap();
            for test in [
                defaults,
                grants,
                denies,
                locked_out,
                moves,
                links,
                levels,
                functions,
                system_folders,
                saves,
                many,
            ] {
                test();
            }
            clean();
            check("everything is deleted", Path::new(FOLDER).exists(), false);
        }
    }
    println!("permissions: {} wrong", WRONG.load(Relaxed));
    if first.is_some() {
        let _ = Command::new("shutdown").args(["/s", "/t", "0"]).status();
    }
    ExitCode::from(WRONG.load(Relaxed).min(1) as u8)
}
