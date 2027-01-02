//! Test of the shared folders: `net use`, `net share` and `net view`, the functions of `mpr` and
//! `netapi32`, and the files of another computer, with a letter and with `\\computer\folder`. It
//! shares folders and changes the password of the user, so it is only for windrost: it must never be
//! among the ones that are compared with Windows.
//!
//! Without arguments, the computer uses its own folders. With `\\computer\folder user password`,
//! those of another one, which has to start empty.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use std::{env, thread};

const FOLDER: &str = r"C:\Users\usuario\network-folders";
const PASSWORD: &str = "A password with ñ";

#[link(name = "mpr", kind = "raw-dylib")]
unsafe extern "system" {
    fn WNetGetConnectionW(local: *const u16, remote: *mut u16, size: *mut u32) -> u32;
    fn WNetGetUniversalNameW(path: *const u16, level: u32, target: *mut u64, size: *mut u32)
    -> u32;
    fn WNetGetUserW(name: *const u16, user: *mut u16, size: *mut u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetVolumePathNameW(path: *const u16, target: *mut u16, size: u32) -> i32;
    fn GetDiskFreeSpaceExW(
        path: *const u16,
        available: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
}

#[link(name = "netapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn NetUserChangePassword(
        computer: *const u16,
        name: *const u16,
        old: *const u16,
        new: *const u16,
    ) -> u32;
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

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

/// What it says and how it ends.
fn net(arguments: &[&str]) -> (String, i32) {
    let done = Command::new("net").args(arguments).output();
    let done = done.expect("net");
    let text = [done.stdout, done.stderr].concat();
    let text = String::from_utf8_lossy(&text).into_owned();
    (text, done.status.code().unwrap_or(-1))
}

fn check_net(what: &str, arguments: &[&str], code: i32, says: &[&str]) {
    let start = Instant::now();
    let (text, found) = net(arguments);
    println!("  net {arguments:?}: {} ms", start.elapsed().as_millis());
    let is_right = found == code && says.iter().all(|part| text.contains(part));
    check(what, is_right, true);
    if !is_right {
        println!("  {found}: {text}");
    }
}

fn error_of<T>(result: std::io::Result<T>) -> i32 {
    result
        .err()
        .map_or(0, |error| error.raw_os_error().unwrap_or(-1))
}

/// What a program does with its files, in a folder that is empty.
fn files(root: &str) {
    let at = |name: &str| format!(r"{root}\{name}");
    println!("in {root}");
    check(
        "the folder is there",
        fs::metadata(root).is_ok_and(|data| data.is_dir()),
        true,
    );
    check(
        "a file that is missing",
        error_of(fs::read(at("missing.txt"))),
        2,
    );
    check("writing", error_of(fs::write(at("one.txt"), "hello")), 0);
    check(
        "reading",
        fs::read_to_string(at("one.txt")).unwrap_or_default(),
        "hello".into(),
    );
    let size = fs::metadata(at("one.txt")).map_or(0, |data| data.len());
    check("its size", size, 5);
    let new = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(at("one.txt"));
    check("a new one that already is", error_of(new), 80);

    // Large, so that it takes several requests, and unaligned.
    let large: Vec<u8> = (0..3_000_017_u32)
        .map(|at| (at * 7 + (at >> 8)) as u8)
        .collect();
    let start = Instant::now();
    check(
        "a large one",
        error_of(fs::write(at("large.bin"), &large)),
        0,
    );
    let wrote = start.elapsed();
    let read = fs::read(at("large.bin")).unwrap_or_default();
    check("the same comes back", read == large, true);
    println!(
        "  3 MB: {} ms and {} ms",
        wrote.as_millis(),
        (start.elapsed() - wrote).as_millis()
    );
    let middle = OpenOptions::new()
        .read(true)
        .write(true)
        .open(at("large.bin"));
    let middle = middle.and_then(|mut file| {
        file.seek(SeekFrom::Start(1_234_567))?;
        file.write_all(b"in the middle")?;
        file.seek(SeekFrom::Start(1_234_560))?;
        let mut part = [0; 27];
        file.read_exact(&mut part)?;
        file.set_len(2_000_000)?;
        file.sync_all()?;
        Ok((part[7..20].to_vec(), file.metadata()?.len()))
    });
    check(
        "changing the middle",
        middle.ok(),
        Some((b"in the middle".to_vec(), 2_000_000)),
    );

    check("a folder", error_of(fs::create_dir(at("Música"))), 0);
    check("again", error_of(fs::create_dir(at("Música"))), 183);
    check(
        "renaming",
        error_of(fs::rename(at("one.txt"), at(r"Música\canción.txt"))),
        0,
    );
    check("a full folder", error_of(fs::remove_dir(at("Música"))), 145);
    for number in 0..300 {
        _ = fs::write(at(&format!(r"Música\{number:03}.txt")), []);
    }
    let names = |folder: &str| {
        let list = fs::read_dir(folder).into_iter().flatten().flatten();
        let mut names: Vec<String> = list
            .map(|one| one.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    check("many files", names(&at("Música")).len(), 301);
    check(
        "the first ones",
        names(root),
        ["Música".to_owned(), "large.bin".into()].to_vec(),
    );
    let copied = fs::copy(at("large.bin"), format!(r"{FOLDER}\copy.bin"));
    check("copying to this disk", copied.ok(), Some(2_000_000));

    let date = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let file = OpenOptions::new().write(true).open(at("large.bin"));
    let changed = file.and_then(|file| file.set_modified(date));
    check("changing the date", error_of(changed), 0);
    let found = fs::metadata(at("large.bin")).and_then(|data| data.modified());
    check("the new date", found.ok(), Some(date));

    let listed = Command::new("cmd").args(["/c", "dir", "/b", root]).output();
    let listed = listed.map(|done| String::from_utf8_lossy(&done.stdout).into_owned());
    check(
        "dir",
        listed.is_ok_and(|text| text.contains("large.bin")),
        true,
    );
    // A program from there, which works in that folder.
    let system = env::var("SystemRoot").unwrap_or_default();
    let copied = fs::copy(format!(r"{system}\System32\tar.exe"), at("tar.exe"));
    check("copying a program", error_of(copied), 0);
    let ran = Command::new(at("tar.exe"))
        .arg("--version")
        .current_dir(root)
        .output();
    check(
        "running it",
        ran.map(|_| ()).err().map(|error| error.to_string()),
        None,
    );
    if root.starts_with(r"\\") {
        let line = format!(r"pushd {root}\Música & cd & popd & cd");
        let output = Command::new("cmd").args(["/c", &line]).output();
        let output = output.map(|done| String::from_utf8_lossy(&done.stdout).into_owned());
        let lines: Vec<String> = output
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect();
        println!("  {lines:?}");
        let inside = lines
            .first()
            .is_some_and(|line| line.get(1..3) == Some(":\\"));
        let after = lines.get(1).is_some_and(|line| line.starts_with("C:"));
        check("a letter for a while", (inside, after), (true, true));
    }
    check(
        "deleting it",
        retry(|| error_of(fs::remove_file(at("tar.exe")))),
        0,
    );

    let root_name = wide(&at(""));
    let (mut volume, mut total) = ([0; 260], 0);
    // SAFETY: the texts end in a null and the sizes are those of the blocks.
    unsafe {
        check("it is remote", GetDriveTypeW(root_name.as_ptr()), 4);
        let deep = wide(&at(r"Música\canción.txt"));
        GetVolumePathNameW(deep.as_ptr(), volume.as_mut_ptr(), 260);
        let none = std::ptr::null_mut();
        let done = GetDiskFreeSpaceExW(root_name.as_ptr(), none, &mut total, none);
        check("how much fits", (done != 0, total > 0), (true, true));
    }
    let start = root.trim_end_matches('\\');
    check(
        "its root",
        text(&volume).starts_with(&start[..start.len().min(2)]),
        true,
    );

    check(
        "deleting it all",
        error_of(fs::remove_dir_all(at("Música"))),
        0,
    );
    check(
        "the last one",
        error_of(fs::remove_file(at("large.bin"))),
        0,
    );
    check("nothing is left", names(root).is_empty(), true);
}

/// A program that has just ended may still be closing.
fn retry(mut action: impl FnMut() -> i32) -> i32 {
    let mut last = 0;
    for _ in 0..50 {
        last = action();
        if last == 0 {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    last
}

/// Using a folder of another computer.
fn using(remote: &str, user: &str, password: &str) {
    let server = remote.rsplit_once('\\').map_or(remote, |parts| parts.0);
    let account = format!("/user:{user}");
    check_net(
        "nothing is used",
        &["use"],
        0,
        &["There are no entries in the list."],
    );
    check_net(
        "a wrong password",
        &["use", "Z:", remote, "wrong", &account],
        2,
        &["1326"],
    );
    check_net(
        "connecting",
        &["use", "Z:", remote, password, &account],
        0,
        &["successfully"],
    );
    check_net("the list", &["use"], 0, &["OK", "Z:", remote]);
    check_net("one of them", &["use", "Z:"], 0, &[remote, user]);
    check_net("the letter is taken", &["use", "Z:", remote], 2, &["85"]);
    let other = ["use", "Y:", remote, password, "/user:somebody"];
    check_net("two users at once", &other, 2, &["1219"]);
    files("Z:");
    files(remote);
    check_net("what it shares", &["view", server], 0, &["Disk", "Z:"]);

    let mut name = [0; 260];
    let mut size = name.len() as u32;
    let mut block = [0_u64; 200];
    // SAFETY: the texts end in a null and the sizes are those of the blocks.
    unsafe {
        let error = WNetGetConnectionW(wide("Z:").as_ptr(), name.as_mut_ptr(), &mut size);
        check(
            "WNetGetConnection",
            (error, text(&name)),
            (0, remote.to_owned()),
        );
        let error = WNetGetConnectionW(wide("C:").as_ptr(), name.as_mut_ptr(), &mut size);
        check("that of the disk", error, 2250);
        size = name.len() as u32;
        let error = WNetGetUserW(wide("Z:").as_ptr(), name.as_mut_ptr(), &mut size);
        check("WNetGetUser", (error, text(&name)), (0, user.to_owned()));
        size = size_of_val(&block) as u32;
        let path = wide(r"Z:\a\b.txt");
        let error = WNetGetUniversalNameW(path.as_ptr(), 1, block.as_mut_ptr(), &mut size);
        let at = (block[0].wrapping_sub(block.as_ptr() as u64) / 2) as usize;
        let units: Vec<u16> = block
            .iter()
            .flat_map(|number| (0..4).map(move |part| (number >> (16 * part)) as u16))
            .collect();
        let found = units.get(at..).map(text).unwrap_or_default();
        check(
            "WNetGetUniversalName",
            (error, found),
            (0, format!(r"{remote}\a\b.txt")),
        );
    }

    let open = File::create(r"Z:\open.txt").expect("open.txt");
    let (said, _) = net(&["use", "Z:", "/delete"]);
    check(
        "with an open file",
        said.contains("There are open files"),
        true,
    );
    drop(open);
    check(
        "deleting the file",
        error_of(fs::remove_file(r"Z:\open.txt")),
        0,
    );
    check_net(
        "disconnecting",
        &["use", "Z:", "/delete"],
        0,
        &["Z: was deleted"],
    );
    check("the drive is gone", Path::new(r"Z:\").exists(), false);
    check_net(
        "any letter",
        &["use", "*", remote, password, &account],
        0,
        &["is now connected to"],
    );
    check_net(
        "all of them",
        &["use", "*", "/delete", "/y"],
        0,
        &["successfully"],
    );
    check_net(
        "nothing is left",
        &["use"],
        0,
        &["There are no entries in the list."],
    );
}

/// The folders of this computer, which it uses itself.
fn sharing() {
    let folder = format!(r"{FOLDER}\Public folder");
    fs::create_dir_all(&folder).expect("the folder");
    check_net("nothing is shared", &["share"], 0, &["Share name"]);
    let public = format!("Public={folder}");
    let grant = "/GRANT:Everyone,FULL";
    let line = ["share", &public, grant, "/REMARK:For everybody"];
    check_net("sharing", &line, 0, &["Public was shared", "NET USER"]);
    check_net("twice", &line, 2, &["2118"]);
    let missing = [r"share", r"Missing=C:\does-not-exist"];
    check_net("a folder that is missing", &missing, 2, &["2116"]);
    check_net(
        "the shares",
        &["share"],
        0,
        &["Public", &folder, "For everybody"],
    );
    let says = [folder.as_str(), "FULL", "No limit"];
    check_net("that one", &["share", "public"], 0, &says);
    let remote = r"\\localhost\Public";
    let empty = ["use", "Z:", remote, "", "/user:usuario"];
    check_net("without a password nobody comes in", &empty, 2, &["1326"]);
    check_net(
        "a password",
        &["user", "usuario", PASSWORD],
        0,
        &["successfully"],
    );
    using(remote, "usuario", PASSWORD);

    let read_only = ["share", "public", "/GRANT:Everyone,READ"];
    check_net("only for reading", &read_only, 0, &["successfully"]);
    fs::write(format!(r"{folder}\fixed.txt"), "fixed").expect("fixed.txt");
    let account = ["use", remote, PASSWORD, "/user:usuario"];
    check_net("without a letter", &account, 0, &["successfully"]);
    let fixed = format!(r"{remote}\fixed.txt");
    check(
        "it is read",
        fs::read_to_string(&fixed).unwrap_or_default(),
        "fixed".into(),
    );
    check("and not written", error_of(fs::write(&fixed, "other")), 5);

    // The permissions of the files count too, and the administrators are not that from outside.
    let system = format!(r"{}\System32", env::var("SystemRoot").unwrap_or_default());
    let whole = format!("Whole={system}");
    check_net("the system", &["share", &whole, grant], 0, &["was shared"]);
    let new = fs::write(r"\\localhost\Whole\new.txt", "");
    check("nobody writes there", error_of(new), 5);
    let secret = r"\\localhost\Whole\config\lanman\local";
    check("nor reads the passwords", error_of(fs::read(secret)), 5);
    let deleted = ["share", "Whole", "/DELETE"];
    check_net(
        "no longer",
        &deleted,
        0,
        &["Whole was deleted successfully."],
    );

    check_net(
        "the connections",
        &["use", "*", "/delete", "/y"],
        0,
        &["successfully"],
    );
    // The user changes its own: the one before does not open anything.
    const OTHER: &str = "Another-1";
    let (name, old, new) = (wide("usuario"), wide(PASSWORD), wide(OTHER));
    // SAFETY: the texts end in a null.
    let changed = unsafe {
        NetUserChangePassword(std::ptr::null(), name.as_ptr(), old.as_ptr(), new.as_ptr())
    };
    check("changing the password", changed, 0);
    check_net("the old one is no good", &account, 2, &["1326"]);
    let with_other = ["use", remote, OTHER, "/user:usuario"];
    check_net("the new one is", &with_other, 0, &["successfully"]);
    let end = ["use", "*", "/delete", "/y"];
    check_net("and it ends", &end, 0, &["successfully"]);
    check_net(
        "taking the password away",
        &["user", "usuario", ""],
        0,
        &["successfully"],
    );
    check_net("nobody comes in", &account, 2, &["1326"]);
    check_net(
        "the last one",
        &["share", &folder, "/DELETE"],
        0,
        &["was deleted"],
    );
    check_net(
        "one that is missing",
        &["share", "Public", "/DELETE"],
        2,
        &["2310"],
    );
}

fn main() -> ExitCode {
    _ = fs::remove_dir_all(FOLDER);
    fs::create_dir_all(FOLDER).expect("the folder of the test");
    let arguments: Vec<String> = env::args().skip(1).collect();
    match &arguments[..] {
        [remote, user, password] => using(remote, user, password),
        _ => {
            check_net("the network", &["view"], 2, &["6118"]);
            sharing();
        }
    }
    _ = fs::remove_dir_all(FOLDER);
    let wrong = WRONG.load(Relaxed);
    println!("network folders: {wrong} wrong");
    ExitCode::from((wrong > 0) as u8)
}
