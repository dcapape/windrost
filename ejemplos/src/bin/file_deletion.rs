//! Test of who can delete, move, rename and overwrite a file: what counts is its own right to be
//! deleted or that of its folder to delete what is inside, as in Windows. What is expected is what
//! Windows 11 answered to this same program, except where it says otherwise. It changes permissions
//! in the disk of the system, so it is never compared with the Windows of whoever builds it.
//!
//! Without arguments it does everything. With `user` or `admin`, only the part of a program without
//! or with the rights of an administrator, which is how it is run in Windows.

#[path = "../limited.rs"]
mod limited;

use std::ffi::c_void;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::{env, fs, io};

const LOW: u32 = 0x1000;
const DENIED: i32 = 5;
const NOT_EMPTY: i32 = 145;
const DELETE: u32 = 0x1_0000;

/// What somebody can do with a file or a folder, as text. The `DC` of these texts is not the right to
/// delete what is inside a folder, which has to go as a number, `0x40`. Everything, without deleting it, without
/// deleting what is inside, and without either of them.
const ALL: &str = "D:P(A;;0x1f01ff;;;WD)";
const NO_DELETE: &str = "D:P(A;;0x1e01ff;;;WD)";
const NO_CHILD: &str = "D:P(A;;0x1f01bf;;;WD)";
const NEITHER: &str = "D:P(A;;0x1e01bf;;;WD)";
const DELETE_DENIED: &str = "D:P(D;;SD;;;WD)(A;;FA;;;WD)";
const CHILD_DENIED: &str = "D:P(D;;0x40;;;WD)(A;;FA;;;WD)";
const BOTH_DENIED: &str = "D:P(D;;0x10040;;;WD)(A;;FA;;;WD)";
const NOTHING: &str = "D:P";
/// Everything but putting files in it.
const NO_ADDING: &str = "D:P(A;;0x1f01fd;;;WD)";

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ImpersonateSelf(level: u32) -> i32;
    fn RevertToSelf() -> i32;
    fn OpenThreadToken(thread: usize, access: u32, own: i32, token: *mut usize) -> i32;
    fn OpenProcessToken(process: usize, access: u32, token: *mut usize) -> i32;
    fn SetThreadToken(thread: *const usize, token: usize) -> i32;
    fn DuplicateToken(token: usize, level: u32, copy: *mut usize) -> i32;
    fn SetTokenInformation(token: usize, class: u32, data: *const usize, size: u32) -> i32;
    fn SetFileSecurityW(name: *const u16, parts: u32, descriptor: *const c_void) -> i32;
    fn GetFileSecurityW(
        name: *const u16,
        parts: u32,
        descriptor: *mut c_void,
        size: u32,
        needed: *mut u32,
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
    fn ConvertStringSidToSidW(text: *const u16, sid: *mut *mut c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: usize) -> i32;
    fn GetFileAttributesW(path: *const u16) -> u32;
    fn SetFileInformationByHandle(handle: usize, class: u32, data: *const u8, size: u32) -> i32;
}

#[repr(C)]
struct ObjectAttributes {
    size: u64,
    root: u64,
    name: *const UnicodeString,
    flags: u64,
    security: u64,
    quality: u64,
}

#[repr(C)]
struct UnicodeString {
    size: u16,
    room: u16,
    text: *const u16,
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(
        handle: *mut usize,
        access: u32,
        attributes: *const ObjectAttributes,
        status: *mut [u64; 2],
        size: *const i64,
        file_attributes: u32,
        share: u32,
        disposition: u32,
        options: u32,
        extended: u64,
        extended_size: u32,
    ) -> u32;
    fn NtCreateLowBoxToken(
        token: *mut usize,
        from: usize,
        access: u32,
        attributes: u64,
        package: *const c_void,
        capability_count: u32,
        capabilities: u64,
        handle_count: u32,
        handles: u64,
    ) -> u32;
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

fn code<T>(result: io::Result<T>) -> i32 {
    result.map_or_else(|error| error.raw_os_error().unwrap_or(-1), |_| 0)
}

fn done(result: i32) -> i32 {
    match result {
        0 => code::<()>(Err(io::Error::last_os_error())),
        _ => 0,
    }
}

/// Does something with the rights of a program of low integrity.
fn low<T>(action: impl FnOnce() -> T) -> T {
    const INTEGRITY: u32 = 25;
    let mut token = 0;
    let mut sid = [1u8, 1, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0];
    sid[8..].copy_from_slice(&LOW.to_le_bytes());
    let label = [sid.as_ptr() as usize, 0x20];
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        assert!(ImpersonateSelf(2) != 0);
        assert!(OpenThreadToken(THIS_THREAD, 0x88, 1, &mut token) != 0);
        assert!(SetTokenInformation(token, INTEGRITY, label.as_ptr(), 16) != 0);
        CloseHandle(token);
    }
    let result = action();
    // SAFETY: it has no requirements.
    unsafe { RevertToSelf() };
    result
}

const THIS_THREAD: usize = usize::MAX - 1;
const PACKAGE: &str = "S-1-15-2-1-2-3-4-5-6-7";

/// Does something as a confined program, of that package.
fn confined<T>(action: impl FnOnce() -> T) -> T {
    let (mut own, mut token, mut copy, mut sid) = (0, 0, 0, null_mut());
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        assert!(OpenProcessToken(usize::MAX, 0xF_01FF, &mut own) != 0);
        assert!(ConvertStringSidToSidW(wide(PACKAGE).as_ptr(), &mut sid) != 0);
        let status = NtCreateLowBoxToken(&mut token, own, 0xF_01FF, 0, sid, 0, 0, 0, 0);
        assert_eq!(status, 0);
        assert!(DuplicateToken(token, 2, &mut copy) != 0);
        assert!(SetThreadToken(null(), copy) != 0);
        for token in [own, token, copy] {
            CloseHandle(token);
        }
    }
    let result = action();
    // SAFETY: it has no requirements.
    unsafe { RevertToSelf() };
    result
}

/// Changes the parts of the descriptor of something that are in a text.
fn protect(path: &str, text: &str) {
    const LIST: u32 = 4;
    const LABEL: u32 = 0x10;
    let mut descriptor = null_mut();
    let mut parts = 0;
    if text.contains("D:") {
        parts |= LIST;
    }
    if text.contains("S:") {
        parts |= LABEL;
    }
    // SAFETY: the pointers are valid during the calls.
    let error = unsafe {
        let text = wide(text);
        let target = &mut descriptor;
        ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), 1, target, null_mut());
        done(SetFileSecurityW(wide(path).as_ptr(), parts, descriptor))
    };
    if error != 0 {
        check(&format!("protecting {path} with {text}"), error, 0);
    }
}

fn rules(path: &str) -> String {
    let (mut data, mut needed, mut text) = ([0u64; 128], 0, null_mut());
    // SAFETY: the sizes are those of the blocks, and the text ends in a null.
    unsafe {
        let at = data.as_mut_ptr().cast();
        if GetFileSecurityW(wide(path).as_ptr(), 4, at, 1024, &mut needed) == 0 {
            return io::Error::last_os_error().to_string();
        }
        ConvertSecurityDescriptorToStringSecurityDescriptorW(at, 1, 4, &mut text, null_mut());
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

fn base() -> String {
    // The real case was there.
    format!("{}\\Desktop\\deletion", env::var("USERPROFILE").unwrap())
}

/// A file in a folder, and another folder where anything can be put.
struct Scene {
    folder: String,
    file: String,
    other: String,
}

/// Gives everything to everybody, and deletes it.
fn clean(path: &str) {
    if Path::new(path).is_dir() {
        protect(path, "D:P(A;OICI;FA;;;WD)");
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            clean(&entry.path().display().to_string());
        }
        let _ = fs::remove_dir(path);
    } else if Path::new(path).exists() {
        protect(path, ALL);
        let _ = fs::remove_file(path);
    }
}

fn scene(folder_rules: &str, file_rules: &str) -> Scene {
    let base = base();
    clean(&base);
    let (folder, other) = (format!("{base}\\folder"), format!("{base}\\other"));
    // Until the desktop opens, its folder may not be there.
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir(&other).unwrap();
    let file = format!("{folder}\\file.txt");
    fs::write(&file, "text").unwrap();
    protect(&file, file_rules);
    protect(&folder, folder_rules);
    Scene {
        folder,
        file,
        other,
    }
}

// --- The ways of deleting ---

fn delete(path: &str) -> i32 {
    code(fs::remove_file(path))
}

/// As Explorer does: to the Recycle Bin or for good.
fn explorer(path: &str, recycles: bool) -> bool {
    const DELETE_ACTION: u32 = 3;
    // Without windows nor questions.
    const QUIET: u16 = 4 | 0x10 | 0x400;
    const ALLOW_UNDO: u16 = 0x40;
    let from: Vec<u16> = path.encode_utf16().chain([0, 0]).collect();
    let mut operation = Operation {
        window: 0,
        action: DELETE_ACTION,
        from: from.as_ptr(),
        to: null(),
        flags: QUIET | if recycles { ALLOW_UNDO } else { 0 },
        aborted: 0,
        mappings: 0,
        title: null(),
    };
    // SAFETY: the texts end in two nulls.
    unsafe { SHFileOperationW(&mut operation) };
    !Path::new(path).exists()
}

/// With a command of `cmd`. `del` does not say with its code whether it has worked.
fn command(line: &str, path: &str) -> bool {
    let line = format!("/c {line} \"{path}\"");
    let _ = Command::new("cmd.exe").raw_arg(line).output();
    !Path::new(path).exists()
}

/// Opens it with everything that is possible, and deletes it with that.
fn with_maximum(path: &str) -> i32 {
    const MAXIMUM: u32 = 0x200_0000;
    const DISPOSITION: u32 = 4;
    let file = match fs::OpenOptions::new().access_mode(MAXIMUM).open(path) {
        Ok(file) => file,
        Err(error) => return code::<()>(Err(error)),
    };
    let handle = file.as_raw_handle() as usize;
    // SAFETY: the handle is open, and the data has that size.
    done(unsafe { SetFileInformationByHandle(handle, DISPOSITION, &1, 1) })
}

fn with_close(path: &str) -> i32 {
    const ON_CLOSE: u32 = 0x400_0000;
    let mut options = fs::OpenOptions::new();
    code(
        options
            .access_mode(DELETE)
            .custom_flags(ON_CLOSE)
            .open(path),
    )
}

/// Opens it with that disposition of `NtCreateFile`, and returns the status.
fn opened_with(path: &str, access: u32, disposition: u32) -> u32 {
    const SYNCHRONIZE: u32 = 0x10_0000;
    const SYNCHRONOUS: u32 = 0x20;
    let text = wide(&format!(r"\??\{path}"));
    let size = (text.len() * 2 - 2) as u16;
    let name = UnicodeString {
        size,
        room: size,
        text: text.as_ptr(),
    };
    let attributes = ObjectAttributes {
        size: 48,
        root: 0,
        name: &name,
        flags: 0x40,
        security: 0,
        quality: 0,
    };
    let (mut handle, mut information) = (0, [0; 2]);
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let status = NtCreateFile(
            &mut handle,
            access | SYNCHRONIZE,
            &attributes,
            &mut information,
            null(),
            0x80,
            7,
            disposition,
            SYNCHRONOUS,
            0,
            0,
        );
        if status == 0 {
            CloseHandle(handle);
        }
        status
    }
}

// --- The cases ---

/// The right of the file or that of its folder: one of them is enough.
fn deleting() {
    for (name, folder, file, can) in [
        ("both let it", ALL, ALL, true),
        ("removed from the file", ALL, NO_DELETE, true),
        ("denied in the file", ALL, DELETE_DENIED, true),
        ("removed from the folder", NO_CHILD, ALL, true),
        ("denied in the folder", CHILD_DENIED, ALL, true),
        ("removed from both", NO_CHILD, NO_DELETE, false),
        ("denied in both", CHILD_DENIED, DELETE_DENIED, false),
        ("the folder lets nothing", NOTHING, NO_DELETE, false),
    ] {
        let expected = if can { 0 } else { DENIED };
        let path = scene(folder, file).file;
        check(&format!("{name}, deleting"), delete(&path), expected);
        let path = scene(folder, file).file;
        check(
            &format!("{name}, with everything possible"),
            with_maximum(&path),
            // What opens it is not being able to delete it.
            expected,
        );
        let path = scene(folder, file).file;
        check(&format!("{name}, on closing"), with_close(&path), expected);
        let path = scene(folder, file).file;
        check(&format!("{name}, del"), command("del /q /f", &path), can);
        let path = scene(folder, file).file;
        check(&format!("{name}, recycling"), explorer(&path, true), can);
        let path = scene(folder, file).file;
        check(
            &format!("{name}, Explorer for good"),
            explorer(&path, false),
            can,
        );
    }
}

fn moving() {
    for (name, folder, file, can) in [
        ("removed from the file", ALL, NO_DELETE, true),
        ("denied in the file", ALL, DELETE_DENIED, true),
        ("removed from the folder", NO_CHILD, ALL, true),
        ("removed from both", NO_CHILD, NO_DELETE, false),
    ] {
        let expected = if can { 0 } else { DENIED };
        let Scene {
            folder: place,
            file: path,
            other,
        } = scene(folder, file);
        let renamed = fs::rename(&path, format!("{place}\\renamed.txt"));
        check(&format!("{name}, renaming"), code(renamed), expected);
        let Scene { file: path, .. } = scene(folder, file);
        let moved = fs::rename(&path, format!("{other}\\moved.txt"));
        check(&format!("{name}, moving"), code(moved), expected);

        // Another one on top of it.
        let Scene { file: path, .. } = scene(folder, file);
        let new = format!("{other}\\new.txt");
        fs::write(&new, "new").unwrap();
        check(
            &format!("{name}, moving another on top"),
            code(fs::rename(&new, &path)),
            expected,
        );
        let Scene { file: path, .. } = scene(folder, file);
        fs::write(&new, "new").unwrap();
        // That only changes what is inside.
        check(
            &format!("{name}, copying another on top"),
            code(fs::copy(&new, &path)),
            0,
        );
        check(
            &format!("{name}, what is inside"),
            fs::read_to_string(&path).ok().as_deref(),
            Some("new"),
        );
    }
    // Changing its name is taking it out and putting it in again.
    let Scene {
        folder,
        file,
        other,
    } = scene(NO_ADDING, ALL);
    let renamed = fs::rename(&file, format!("{folder}\\renamed.txt"));
    check("nothing can be added, renaming", code(renamed), DENIED);
    let moved = fs::rename(&file, format!("{other}\\moved.txt"));
    check("nothing can be added, moving out", code(moved), 0);
    let Scene { file, other, .. } = scene(NO_ADDING, ALL);
    let new = format!("{other}\\new.txt");
    fs::write(&new, "new").unwrap();
    let moved = fs::rename(&new, &file);
    check("nothing can be added, moving on top", code(moved), DENIED);
}

/// Emptying a file is changing what is inside, its attributes and its extended attributes.
fn overwriting() {
    const WRITE_DATA: u32 = 2;
    const READ_DATA: u32 = 1;
    const SUPERSEDE: u32 = 0;
    const OPEN: u32 = 1;
    const OVERWRITE: u32 = 4;
    const OVERWRITE_IF: u32 = 5;
    const DENIED: u32 = 0xC000_0022;
    const NO_ATTRIBUTES: &str = "D:P(A;;0x1f00ff;;;WD)";
    const NO_EXTENDED: &str = "D:P(A;;0x1f01ef;;;WD)";
    const NO_DATA: &str = "D:P(A;;0x1f01fd;;;WD)";
    for (name, folder, file, disposition, expected) in [
        ("without attributes, opening", ALL, NO_ATTRIBUTES, OPEN, 0),
        (
            "without attributes, emptying",
            ALL,
            NO_ATTRIBUTES,
            OVERWRITE,
            DENIED,
        ),
        (
            "without attributes, emptying if it is there",
            ALL,
            NO_ATTRIBUTES,
            OVERWRITE_IF,
            DENIED,
        ),
        (
            "without extended attributes, emptying",
            ALL,
            NO_EXTENDED,
            OVERWRITE,
            DENIED,
        ),
        (
            "without deleting, emptying",
            NO_CHILD,
            NO_DELETE,
            OVERWRITE,
            0,
        ),
        (
            "without deleting, replacing",
            NO_CHILD,
            NO_DELETE,
            SUPERSEDE,
            DENIED,
        ),
        (
            "the folder lets it, replacing",
            ALL,
            NO_DELETE,
            SUPERSEDE,
            0,
        ),
    ] {
        let path = scene(folder, file).file;
        check(name, opened_with(&path, WRITE_DATA, disposition), expected);
    }
    for (name, disposition, expected) in [
        ("without writing, emptying", OVERWRITE, DENIED),
        ("without writing, replacing", SUPERSEDE, 0),
    ] {
        let path = scene(ALL, NO_DATA).file;
        check(name, opened_with(&path, READ_DATA, disposition), expected);
    }
}

/// What is inside a folder counts for deleting it, but not for moving it.
fn folders() {
    // Inside `folder` there is another one, with a file that cannot be deleted.
    let nested = |outer: &str, inner: &str| {
        let Scene { folder, other, .. } = scene(ALL, ALL);
        let inside = format!("{folder}\\inside");
        fs::create_dir(&inside).unwrap();
        let file = format!("{inside}\\file.txt");
        fs::write(&file, "text").unwrap();
        protect(&file, NO_DELETE);
        protect(&inside, inner);
        protect(&folder, outer);
        (inside, file, other)
    };
    let (inside, file, _) = nested(ALL, NEITHER);
    check(
        "with something, rmdir",
        code(fs::remove_dir(&inside)),
        NOT_EMPTY,
    );
    check("with something, rd /s", command("rd /s /q", &inside), false);
    check("and what it has stays", Path::new(&file).exists(), true);
    let (inside, _, _) = nested(ALL, NEITHER);
    check(
        "with something, Explorer for good",
        explorer(&inside, false),
        false,
    );
    let (inside, _, other) = nested(ALL, NEITHER);
    let moved = fs::rename(&inside, format!("{other}\\moved"));
    check("with something, moving", code(moved), 0);
    let (inside, _, other) = nested(NO_CHILD, NEITHER);
    let moved = fs::rename(&inside, format!("{other}\\moved"));
    check("with something, closed, moving", code(moved), DENIED);
    let (inside, _, _) = nested(NO_CHILD, NO_DELETE);
    check("closed, rd /s", command("rd /s /q", &inside), false);
    check(
        "closed, its file is gone",
        Path::new(&format!("{inside}\\file.txt")).exists(),
        false,
    );
    for (name, outer, inner, expected) in [
        ("empty, its folder lets it", ALL, NEITHER, 0),
        ("empty, it lets it", NO_CHILD, NO_CHILD, 0),
        ("empty, nobody lets it", NO_CHILD, NEITHER, DENIED),
    ] {
        let Scene { folder, .. } = scene(ALL, ALL);
        let inside = format!("{folder}\\inside");
        fs::create_dir(&inside).unwrap();
        protect(&inside, inner);
        protect(&folder, outer);
        check(name, code(fs::remove_dir(&inside)), expected);
    }
}

/// Denying it in the folder for everything inside is what really protects it.
fn inheriting() {
    let create = |rules: &str| {
        let Scene { folder, other, .. } = scene(ALL, ALL);
        protect(&folder, rules);
        let file = format!("{folder}\\new.txt");
        fs::write(&file, "text").unwrap();
        (folder, file, other)
    };
    let (_, file, _) = create("D:P(D;OIIO;SD;;;WD)(A;OICI;FA;;;WD)");
    check("only denied inside", delete(&file), 0);
    let (_, file, _) = create("D:P(D;OICI;0x10040;;;WD)(A;OICI;FA;;;WD)");
    check("denied in the folder and inside", delete(&file), DENIED);
    check(
        "and can be changed",
        code(fs::OpenOptions::new().append(true).open(&file)),
        0,
    );
    let (folder, file, other) = create("D:P(A;OICI;FA;;;WD)(A;OICI;FR;;;BU)");
    let moved = format!("{other}\\moved.txt");
    protect(&other, "D:P(A;OICI;FA;;;WD)(A;OICI;FX;;;BU)");
    fs::rename(&file, &moved).unwrap();
    println!(
        "moved from {}, in {}: {}",
        rules(&folder),
        rules(&other),
        rules(&moved)
    );
}

/// What the user's guide says: first what is not enough, and then what is.
fn guide() {
    let icacls = |arguments: &[&str]| {
        let done = Command::new("icacls").args(arguments).output();
        let is_fine = done.is_ok_and(|done| done.status.success());
        check(
            &format!("icacls {}", arguments[1..].join(" ")),
            is_fine,
            true,
        );
    };
    let user = env::var("USERNAME").unwrap();
    // As anything that is made there, without touching its permissions.
    let base = base();
    clean(&base);
    let file = format!("{base}\\file.txt");
    let create = || {
        fs::create_dir_all(&base).unwrap();
        fs::write(&file, "text").unwrap();
    };
    create();
    icacls(&[&file, "/deny", &format!("{user}:(DE)")]);
    check("guide, denied only in the file", delete(&file), 0);
    create();
    icacls(&[&file, "/inheritance:d"]);
    icacls(&[&file, "/grant:r", &format!("{user}:(RX,W)")]);
    check("guide, removed from the file", delete(&file), 0);

    // The simple right also denies waiting for it, and then it cannot be opened at all.
    for (rights, expected) in [("(DE)", 0), ("D", DENIED), ("W", DENIED)] {
        create();
        icacls(&[&file, "/deny", &format!("{user}:{rights}")]);
        check(
            &format!("guide, {rights} denied, reading"),
            code(fs::read(&file)),
            expected,
        );
        check(
            &format!("guide, {rights} denied, deleting"),
            delete(&file),
            0,
        );
    }

    create();
    let folder = format!("{base}\\Protected");
    let (old, new) = (format!("{folder}\\old.txt"), format!("{folder}\\new.txt"));
    fs::create_dir(&folder).unwrap();
    fs::write(&old, "text").unwrap();
    icacls(&[&folder, "/deny", &format!("{user}:(OI)(CI)(DE,DC)")]);
    fs::write(&new, "text").unwrap();
    for path in [&old, &new] {
        check("guide, protected, deleting", delete(path), DENIED);
        check("guide, protected, del", command("del /q /f", path), false);
        check("guide, protected, recycling", explorer(path, true), false);
        let renamed = fs::rename(path, format!("{base}\\renamed.txt"));
        check("guide, protected, moving", code(renamed), DENIED);
        let written = fs::OpenOptions::new().append(true).open(path);
        check("guide, protected, writing", code(written), 0);
    }
    check(
        "guide, protected, rd /s",
        command("rd /s /q", &folder),
        false,
    );
    check(
        "guide, both stay",
        fs::read_dir(&folder).unwrap().count(),
        2,
    );
    let moved = format!("{base}\\Moved");
    check(
        "guide, the folder moves",
        code(fs::rename(&folder, &moved)),
        0,
    );
    let _ = fs::rename(&moved, &folder);
    icacls(&[&folder, "/remove:d", &user]);
    check("guide, no longer protected", delete(&old), 0);
}

/// The name that is deleted is that of a folder, whatever the others are in.
fn links() {
    for (name, folder, expected) in [
        ("linked, by the open folder", "other", 0),
        ("linked, by the closed folder", "folder", DENIED),
    ] {
        let Scene { file, other, .. } = scene(ALL, ALL);
        fs::hard_link(&file, format!("{other}\\file.txt")).unwrap();
        protect(&file, NO_DELETE);
        protect(&format!("{}\\folder", base()), NO_CHILD);
        let path = format!("{}\\{folder}\\file.txt", base());
        check(name, delete(&path), expected);
    }
}

/// With an empty list, what the folder lets is all that can be done: deleting it and seeing its
/// attributes. Opening it with `CreateFile` and deleting a folder also ask for waiting for it
/// (`SYNCHRONIZE`), and that is not let.
fn emptied() {
    const NO_LIST: &str = "D:P(A;;0x1f01fe;;;WD)";
    const NO_WAITING: &str = "D:P(A;;0x0f01ff;;;WD)";
    const SEEING: u32 = 0x80;
    for (name, rules) in [("empty list", NOTHING), ("without waiting", NO_WAITING)] {
        let new = || scene(ALL, rules).file;
        check(&format!("{name}, deleting"), delete(&new()), 0);
        check(&format!("{name}, del"), command("del /q /f", &new()), true);
        let gone = explorer(&new(), false);
        check(&format!("{name}, Explorer for good"), gone, true);
        check(&format!("{name}, on closing"), with_close(&new()), DENIED);
        check(
            &format!("{name}, with everything possible"),
            with_maximum(&new()),
            DENIED,
        );
        check(&format!("{name}, recycling"), explorer(&new(), true), false);
        let Scene { file, other, .. } = scene(ALL, rules);
        let moved = code(fs::rename(&file, format!("{other}\\moved.txt")));
        check(&format!("{name}, moving"), moved, DENIED);
        let Scene { file, other, .. } = scene(ALL, rules);
        let new_one = format!("{other}\\new.txt");
        fs::write(&new_one, "new").unwrap();
        check(
            &format!("{name}, moving another on top"),
            code(fs::rename(&new_one, &file)),
            0,
        );
        check(&format!("{name}, its attributes"), attributes(&new()), 0);
        check(
            &format!("{name}, opening"),
            opened_as(&new(), SEEING),
            DENIED,
        );
        let folder = || {
            let inside = format!("{}\\inside", scene(ALL, ALL).folder);
            fs::create_dir(&inside).unwrap();
            protect(&inside, rules);
            inside
        };
        check(
            &format!("{name}, a folder, deleting"),
            code(fs::remove_dir(folder())),
            DENIED,
        );
        check(&format!("{name}, rd"), command("rd", &folder()), false);
    }
    check(
        "the folder is not listed, its attributes",
        attributes(&scene(NO_LIST, NOTHING).file),
        DENIED,
    );
}

fn attributes(path: &str) -> i32 {
    // SAFETY: the text ends in a null.
    match unsafe { GetFileAttributesW(wide(path).as_ptr()) } {
        u32::MAX => done(0),
        _ => 0,
    }
}

fn opened_as(path: &str, access: u32) -> i32 {
    code(fs::OpenOptions::new().access_mode(access).open(path))
}

/// The level of the file and that of its folder.
fn levels() {
    const LABEL: &str = "S:(ML;;NW;;;LW)";
    let with = |rules: &str| format!("{rules}{LABEL}");
    for (name, folder, file, expected) in [
        ("low, both medium", ALL.into(), ALL.into(), DENIED),
        ("low, low file", ALL.into(), with(ALL), 0),
        (
            "low, low file without deleting",
            ALL.into(),
            with(NO_DELETE),
            DENIED,
        ),
        ("low, low folder", with(ALL), ALL.into(), 0),
        ("low, both low", with(ALL), with(NO_DELETE), 0),
        (
            "low, low folder that is closed",
            with(NO_CHILD),
            ALL.into(),
            DENIED,
        ),
    ] {
        let path = scene(&folder, &file).file;
        check(name, low(|| delete(&path)), expected);
    }
}

/// Both the user and the program have to be let, in the file or in the folder.
fn packages() {
    const LABEL: &str = "S:(ML;;NW;;;LW)";
    let let_in = |rules: &str, rights: &str| format!("{rules}(A;;{rights};;;{PACKAGE}){LABEL}");
    for (name, folder, file, expected) in [
        ("confined, nobody lets it", with(ALL), with(ALL), DENIED),
        ("confined, the file", with(ALL), let_in(ALL, "FA"), 0),
        ("confined, the folder", let_in(ALL, "FA"), with(ALL), 0),
        (
            "confined, the folder only reading",
            let_in(ALL, "FR"),
            with(ALL),
            DENIED,
        ),
        (
            "confined, the user cannot",
            let_in(NO_CHILD, "FA"),
            let_in(NO_DELETE, "FA"),
            DENIED,
        ),
        (
            "confined, one in each place",
            let_in(NO_CHILD, "FA"),
            with(ALL),
            DENIED,
        ),
    ] {
        let path = scene(&folder, &file).file;
        check(name, confined(|| delete(&path)), expected);
    }
    fn with(rules: &str) -> String {
        format!("{rules}{LABEL}")
    }
}

/// What only the administrators can do.
const ONLY_ADMINISTRATORS: &str = "D:P(A;;FA;;;BA)";

fn of_user() {
    for test in [
        deleting,
        moving,
        overwriting,
        folders,
        inheriting,
        guide,
        links,
        emptied,
        levels,
        packages,
    ] {
        test();
    }
    let path = scene(ONLY_ADMINISTRATORS, ONLY_ADMINISTRATORS).file;
    check("only the administrators", delete(&path), DENIED);
    clean(&base());
}

/// An administrator has no right to delete more: it has that of giving it to itself.
fn of_administrator() {
    let path = scene(ONLY_ADMINISTRATORS, ONLY_ADMINISTRATORS).file;
    check("administrator, only them", delete(&path), 0);
    for (name, folder, file, expected) in [
        ("administrator, denied in the file", ALL, DELETE_DENIED, 0),
        (
            "administrator, denied in both",
            BOTH_DENIED,
            BOTH_DENIED,
            DENIED,
        ),
        ("administrator, nothing in any", NOTHING, NOTHING, DENIED),
    ] {
        let path = scene(folder, file).file;
        check(name, delete(&path), expected);
    }
    let path = scene(BOTH_DENIED, BOTH_DENIED).file;
    let taken = Command::new("takeown").args(["/f", &path]).output();
    check(
        "taking it",
        taken.is_ok_and(|taken| taken.status.success()),
        true,
    );
    check("taken, and not yet", delete(&path), DENIED);
    protect(&path, ALL);
    check("and then letting it", delete(&path), 0);
    clean(&base());
}

fn main() -> ExitCode {
    let part = env::args().nth(1);
    match part.as_deref() {
        Some("user") => of_user(),
        Some("admin") => of_administrator(),
        _ => {
            of_administrator();
            WRONG.fetch_add(limited::run_as_user(), Relaxed);
        }
    }
    let wrong = WRONG.load(Relaxed);
    println!(
        "file deletion{}: {wrong} wrong",
        part.map_or(String::new(), |part| format!(", {part}"))
    );
    ExitCode::from(wrong.min(99) as u8)
}
