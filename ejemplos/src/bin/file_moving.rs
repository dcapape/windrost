//! Test of the permissions of what is moved inside the same disk: it keeps those it had, also the
//! inherited ones, until someone changes those of the folder where it is now. What is expected is
//! what Windows 11 answered to this same program. It changes permissions in the disk of the system,
//! so it is never compared with the Windows of whoever builds it.

use std::ffi::c_void;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::{env, fs, io};

const LIST: u32 = 4;
const LABEL: u32 = 0x10;
/// The folder where things are made, and the one where they go.
const FROM: &str = "D:P(A;OICI;FA;;;WD)(A;OICI;FR;;;BU)";
const TO: &str = "D:P(A;OICI;FA;;;WD)(A;OICI;FX;;;BU)";

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetFileSecurityW(
        name: *const u16,
        parts: u32,
        descriptor: *mut c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetNamedSecurityInfoW(
        name: *const u16,
        kind: u32,
        parts: u32,
        owner: *const c_void,
        group: *const c_void,
        list: *const c_void,
        audit: *const c_void,
    ) -> u32;
    fn GetSecurityDescriptorDacl(
        descriptor: *const c_void,
        is_present: *mut i32,
        list: *mut *const c_void,
        is_default: *mut i32,
    ) -> i32;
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

/// `SHFILEOPSTRUCTW`.
#[repr(C)]
struct Operation {
    window: usize,
    action: u32,
    from: *const u16,
    to: *const u16,
    flags: u16,
    aborted: i32,
    mappings: usize,
    title: *const u16,
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHFileOperationW(operation: *mut Operation) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn descriptor(text: &str) -> *mut c_void {
    let mut descriptor = null_mut();
    // SAFETY: the text ends in a null. It is not freed.
    let done = unsafe {
        let (text, target) = (wide(text), &mut descriptor);
        ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), 1, target, null_mut())
    };
    assert!(done != 0, "{text}: {}", io::Error::last_os_error());
    descriptor
}

/// It and what inherits from it, which is what the programs of the system do. `kept` is
/// `PROTECTED_DACL_SECURITY_INFORMATION` or its opposite.
fn all(path: &str, text: &str, kept: u32) {
    const FILE: u32 = 1;
    let (mut is_present, mut list, mut is_default) = (0, null(), 0);
    // SAFETY: the pointers are valid during the calls.
    let error = unsafe {
        let from = descriptor(text);
        GetSecurityDescriptorDacl(from, &mut is_present, &mut list, &mut is_default);
        let name = wide(path);
        SetNamedSecurityInfoW(
            name.as_ptr(),
            FILE,
            LIST | kept,
            null(),
            null(),
            list,
            null(),
        )
    };
    assert_eq!(error, 0, "{path}");
}

const PROTECT: u32 = 0x8000_0000;

fn shown(path: &str, parts: u32) -> String {
    let (mut data, mut needed, mut text) = ([0u64; 128], 0, null_mut());
    // SAFETY: the sizes are those of the blocks, and the text ends in a null.
    unsafe {
        let at = data.as_mut_ptr().cast();
        if GetFileSecurityW(wide(path).as_ptr(), parts, at, 1024, &mut needed) == 0 {
            return io::Error::last_os_error().to_string();
        }
        ConvertSecurityDescriptorToStringSecurityDescriptorW(at, 1, parts, &mut text, null_mut());
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

fn icacls(path: &str, arguments: &[&str]) {
    let done = Command::new("icacls").arg(path).args(arguments).output();
    let is_fine = done.as_ref().is_ok_and(|done| done.status.success());
    assert!(is_fine, "icacls {path} {arguments:?}: {done:?}");
}

/// As Explorer does.
fn explorer(from: &str, to: &str) {
    const MOVE: u32 = 1;
    // Without windows nor questions.
    const QUIET: u16 = 4 | 0x10 | 0x400;
    let twice = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0, 0]).collect() };
    let (from, to) = (twice(from), twice(to));
    let mut operation = Operation {
        window: 0,
        action: MOVE,
        from: from.as_ptr(),
        to: to.as_ptr(),
        flags: QUIET,
        aborted: 0,
        mappings: 0,
        title: null(),
    };
    // SAFETY: the texts end in two nulls.
    assert_eq!(unsafe { SHFileOperationW(&mut operation) }, 0);
}

fn base() -> String {
    format!("{}\\Desktop\\moving", env::var("USERPROFILE").unwrap())
}

fn clean() {
    if Path::new(&base()).exists() {
        icacls(&base(), &["/reset", "/t", "/q"]);
        fs::remove_dir_all(base()).unwrap();
    }
}

/// Two empty folders with their rules.
fn folders() -> (String, String) {
    clean();
    let (from, to) = (format!("{}\\from", base()), format!("{}\\to", base()));
    for (path, rules) in [(&from, FROM), (&to, TO)] {
        fs::create_dir_all(path).unwrap();
        all(path, rules, PROTECT);
    }
    (from, to)
}

/// A file made in the first one, in the other one.
fn moved() -> (String, String) {
    let (from, to) = folders();
    let (old, new) = (format!("{from}\\file.txt"), format!("{to}\\file.txt"));
    fs::write(&old, "text").unwrap();
    fs::rename(old, &new).unwrap();
    (to, new)
}

/// And a folder with something inside.
fn moved_folder(with: fn(&str, &str)) -> (String, String) {
    let (from, to) = folders();
    let (old, new) = (format!("{from}\\sub"), format!("{to}\\sub"));
    fs::create_dir(&old).unwrap();
    fs::write(format!("{old}\\file.txt"), "text").unwrap();
    with(&old, &new);
    (to, new)
}

fn rename(from: &str, to: &str) {
    fs::rename(from, to).unwrap();
}

fn answers() -> Vec<(&'static str, String)> {
    let mut found = Vec::new();
    let mut say = |what, path: &str| found.push((what, shown(path, LIST)));

    let (from, _) = folders();
    let file = format!("{from}\\file.txt");
    fs::write(&file, "text").unwrap();
    say("made there", &file);
    fs::rename(&file, format!("{from}\\other.txt")).unwrap();
    say("renamed", &format!("{from}\\other.txt"));

    let (to, file) = moved();
    say("moved", &file);
    fs::rename(&file, format!("{to}\\again.txt")).unwrap();
    say("moved and renamed", &format!("{to}\\again.txt"));
    let back = format!("{}\\from\\back.txt", base());
    fs::rename(format!("{to}\\again.txt"), &back).unwrap();
    say("moved back", &back);

    let (from, to) = folders();
    let (old, new) = (format!("{from}\\own.txt"), format!("{to}\\own.txt"));
    fs::write(&old, "text").unwrap();
    icacls(&old, &["/grant", "*S-1-5-32-546:R"]);
    fs::rename(old, &new).unwrap();
    say("with one of its own, moved", &new);

    let (to, folder) = moved_folder(rename);
    say("a folder, moved", &folder);
    say("what is inside", &format!("{folder}\\file.txt"));
    fs::write(format!("{folder}\\new.txt"), "text").unwrap();
    say("new inside", &format!("{folder}\\new.txt"));
    icacls(&to, &["/grant", "*S-1-5-32-546:(OI)(CI)R"]);
    say("a folder, its new folder changes", &folder);
    say("and what is inside", &format!("{folder}\\file.txt"));

    let (_, folder) = moved_folder(rename);
    let inside = format!("{folder}\\file.txt");
    icacls(&inside, &["/grant", "*S-1-5-32-546:R"]);
    say("something inside changes", &inside);
    say("and not its folder", &folder);

    let (to, file) = moved();
    icacls(&to, &["/grant", "*S-1-5-32-546:(OI)(CI)R"]);
    say("its new folder changes", &file);
    let (to, file) = moved();
    fs::write(format!("{to}\\another.txt"), "text").unwrap();
    say("nothing changes", &file);

    let (_, file) = moved();
    icacls(&file, &["/grant", "*S-1-5-32-546:R"]);
    say("it changes", &file);
    let (_, file) = moved();
    icacls(&file, &["/reset"]);
    say("it is reset", &file);
    let (_, file) = moved();
    icacls(&file, &["/inheritance:d"]);
    say("it stops inheriting, with a copy", &file);
    icacls(&file, &["/inheritance:e"]);
    say("and inherits again", &file);

    let (from, to) = folders();
    let (old, new) = (format!("{from}\\shell.txt"), format!("{to}\\shell.txt"));
    fs::write(&old, "text").unwrap();
    explorer(&old, &new);
    say("Explorer, moved", &new);
    let (_, folder) = moved_folder(explorer);
    say("Explorer, a folder", &folder);
    say("Explorer, what is inside", &format!("{folder}\\file.txt"));
    let (from, to) = folders();
    let (old, new) = (format!("{from}\\own.txt"), format!("{to}\\own.txt"));
    fs::write(&old, "text").unwrap();
    icacls(&old, &["/grant", "*S-1-5-32-546:R"]);
    explorer(&old, &new);
    say("Explorer, with one of its own", &new);

    let (from, to) = folders();
    let (old, new) = (format!("{from}\\move.txt"), format!("{to}\\move.txt"));
    fs::write(&old, "text").unwrap();
    let line = ["/c", "move", "/y", &old, &new];
    assert!(
        Command::new("cmd")
            .args(line)
            .output()
            .unwrap()
            .status
            .success()
    );
    say("move", &new);

    let (from, to) = folders();
    icacls(&from, &["/setintegritylevel", "(OI)(CI)L"]);
    let (old, new) = (format!("{from}\\low.txt"), format!("{to}\\low.txt"));
    fs::write(&old, "text").unwrap();
    fs::rename(old, &new).unwrap();
    found.push(("its level, moved", shown(&new, LABEL)));
    icacls(&to, &["/grant", "*S-1-5-32-546:(OI)(CI)R"]);
    found.push(("its level, its new folder changes", shown(&new, LABEL)));
    clean();
    found
}

/// What Windows 11 answered.
const EXPECTED: [(&str, &str); 26] = [
    ("made there", "D:AI(A;ID;FA;;;WD)(A;ID;FR;;;BU)"),
    ("renamed", "D:AI(A;ID;FA;;;WD)(A;ID;FR;;;BU)"),
    ("moved", "D:AI(A;ID;FA;;;WD)(A;ID;FR;;;BU)"),
    ("moved and renamed", "D:AI(A;ID;FA;;;WD)(A;ID;FR;;;BU)"),
    ("moved back", "D:AI(A;ID;FA;;;WD)(A;ID;FR;;;BU)"),
    (
        "with one of its own, moved",
        "D:AI(A;;FR;;;BG)(A;ID;FA;;;WD)(A;ID;FR;;;BU)",
    ),
    (
        "a folder, moved",
        "D:AI(A;OICIID;FA;;;WD)(A;OICIID;FR;;;BU)",
    ),
    ("what is inside", "D:AI(A;ID;FA;;;WD)(A;ID;FR;;;BU)"),
    ("new inside", "D:AI(A;ID;FA;;;WD)(A;ID;FR;;;BU)"),
    (
        "a folder, its new folder changes",
        "D:AI(A;OICIID;FR;;;BG)(A;OICIID;FA;;;WD)(A;OICIID;FX;;;BU)",
    ),
    (
        "and what is inside",
        "D:AI(A;ID;FR;;;BG)(A;ID;FA;;;WD)(A;ID;FX;;;BU)",
    ),
    (
        "something inside changes",
        "D:AI(A;;FR;;;BG)(A;ID;FA;;;WD)(A;ID;FR;;;BU)",
    ),
    (
        "and not its folder",
        "D:AI(A;OICIID;FA;;;WD)(A;OICIID;FR;;;BU)",
    ),
    (
        "its new folder changes",
        "D:AI(A;ID;FR;;;BG)(A;ID;FA;;;WD)(A;ID;FX;;;BU)",
    ),
    ("nothing changes", "D:AI(A;ID;FA;;;WD)(A;ID;FR;;;BU)"),
    ("it changes", "D:AI(A;;FR;;;BG)(A;ID;FA;;;WD)(A;ID;FX;;;BU)"),
    ("it is reset", "D:AI(A;ID;FA;;;WD)(A;ID;FX;;;BU)"),
    (
        "it stops inheriting, with a copy",
        "D:PAI(A;;FA;;;WD)(A;;FR;;;BU)",
    ),
    (
        "and inherits again",
        "D:AI(A;;FA;;;WD)(A;;FR;;;BU)(A;ID;FA;;;WD)(A;ID;FX;;;BU)",
    ),
    ("Explorer, moved", "D:AI(A;ID;FA;;;WD)(A;ID;FX;;;BU)"),
    (
        "Explorer, a folder",
        "D:AI(A;OICIID;FA;;;WD)(A;OICIID;FX;;;BU)",
    ),
    (
        "Explorer, what is inside",
        "D:AI(A;ID;FA;;;WD)(A;ID;FX;;;BU)",
    ),
    (
        "Explorer, with one of its own",
        "D:AI(A;;FR;;;BG)(A;ID;FA;;;WD)(A;ID;FX;;;BU)",
    ),
    ("move", "D:AI(A;ID;FA;;;WD)(A;ID;FR;;;BU)"),
    ("its level, moved", "S:AI(ML;ID;NW;;;LW)"),
    ("its level, its new folder changes", "S:AI(ML;ID;NW;;;LW)"),
];

/// The order does not count, because `icacls` puts the new ones in another place, nor whether the
/// list of the level says that it is inherited.
fn is_same(found: &str, expected: &str) -> bool {
    let parts = |text: &str| {
        let text = text.replace("S:AI", "S:");
        let mut parts: Vec<String> = text.split('(').map(String::from).collect();
        parts.sort();
        parts
    };
    parts(found) == parts(expected)
}

fn main() -> ExitCode {
    let found = answers();
    let mut wrong = 0;
    for (at, (what, found)) in found.iter().enumerate() {
        match EXPECTED.get(at) {
            Some((name, expected)) if name == what && is_same(found, expected) => {
                println!("{what}: ok")
            }
            expected => {
                wrong += 1;
                println!("{what}: WRONG, {found} and not {expected:?}");
            }
        }
    }
    println!("file moving: {wrong} wrong");
    ExitCode::from(u8::from(wrong != 0))
}
