//! Installs an app and opens it, and says what has happened, for `cargo xtask survey`. Only for
//! windrost, in a virtual machine.
//!
//! `survey script <file>` does what each line of a file says:
//!
//! - `install <command>` runs an installer, and waits for it and for those that it leaves open.
//! - `copy <folder> <folder>` puts in its place an app that is not installed.
//! - `open <program.exe> | [arguments]` looks for the program where apps are installed, opens it and
//!   says which windows it shows, or how it ended.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// For an installer, and for what it leaves open.
const INSTALLATION: Duration = Duration::from_secs(420);
/// For a program with a window to finish opening, and for one of the console to answer.
const OPENING: Duration = Duration::from_secs(80);
/// What it has to go on without closing, once its window is there.
const STEADY: Duration = Duration::from_secs(12);
/// What is waited for the picture.
const PICTURE: Duration = Duration::from_secs(4);

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    name: [u16; 260],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> isize;
    fn Process32FirstW(snapshot: isize, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: isize, entry: *mut ProcessEntry) -> i32;
    fn CloseHandle(handle: isize) -> i32;
}

type Each = unsafe extern "system" fn(isize, *mut Vec<isize>) -> i32;

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(each: Each, data: *mut Vec<isize>) -> i32;
    fn EnumChildWindows(window: isize, each: Each, data: *mut Vec<isize>) -> i32;
    fn IsWindowVisible(window: isize) -> i32;
    fn GetWindowTextW(window: isize, text: *mut u16, size: i32) -> i32;
    fn GetClassNameW(window: isize, text: *mut u16, size: i32) -> i32;
    fn GetWindowRect(window: isize, rect: *mut [i32; 4]) -> i32;
    fn GetWindowThreadProcessId(window: isize, process: *mut u32) -> u32;
}

/// The processes that there are: number, who opened it and name.
fn processes() -> Vec<(u32, u32, String)> {
    const SNAP_PROCESS: u32 = 2;
    let mut found = Vec::new();
    // SAFETY: the entry has the size that it says, and the handle is closed once.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(SNAP_PROCESS, 0);
        let mut entry: ProcessEntry = std::mem::zeroed();
        entry.size = size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            let end = entry.name.iter().position(|&unit| unit == 0);
            let name = String::from_utf16_lossy(&entry.name[..end.unwrap_or(260)]);
            found.push((entry.id, entry.parent, name));
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    found
}

/// The names of those that were not there.
fn new_processes(before: &[u32]) -> Vec<String> {
    let mine = std::process::id();
    let all = processes().into_iter();
    all.filter(|(id, ..)| *id != mine && !before.contains(id))
        .map(|(_, _, name)| name)
        .collect()
}

unsafe extern "system" fn note(window: isize, found: *mut Vec<isize>) -> i32 {
    // SAFETY: it is the list of whoever asks.
    unsafe { (*found).push(window) };
    1
}

fn text(window: isize, get: unsafe extern "system" fn(isize, *mut u16, i32) -> i32) -> String {
    let mut units = [0; 400];
    // SAFETY: it fits.
    let length = unsafe { get(window, units.as_mut_ptr(), units.len() as i32) };
    String::from_utf16_lossy(&units[..length.max(0) as usize])
        .replace(['\r', '\n'], " ")
        .trim()
        .to_owned()
}

fn visible() -> Vec<isize> {
    let mut all = Vec::new();
    // SAFETY: the list lives longer than the calls.
    unsafe {
        EnumWindows(note, &mut all);
        all.retain(|&window| IsWindowVisible(window) != 0);
    }
    all
}

/// Says the new windows, with the texts inside them, which is where the errors are.
fn describe(before: &[isize]) -> usize {
    let mut count = 0;
    for window in visible() {
        if before.contains(&window) {
            continue;
        }
        let (mut rect, mut process) = ([0; 4], 0);
        // SAFETY: the pointers are valid during the calls.
        unsafe {
            GetWindowRect(window, &mut rect);
            GetWindowThreadProcessId(window, &mut process);
        }
        let (width, height) = (rect[2] - rect[0], rect[3] - rect[1]);
        if width < 20 || height < 20 {
            continue;
        }
        count += 1;
        let (title, class) = (text(window, GetWindowTextW), text(window, GetClassNameW));
        let owner = processes().into_iter().find(|(id, ..)| *id == process);
        let owner = owner.map(|(_, _, name)| name).unwrap_or_default();
        println!("[survey] window {width}x{height} «{title}» class «{class}» of {owner}");
        let mut inside = Vec::new();
        // SAFETY: as above.
        unsafe { EnumChildWindows(window, note, &mut inside) };
        let texts = inside
            .into_iter()
            .map(|window| text(window, GetWindowTextW));
        let mut texts: Vec<String> = texts.filter(|text| !text.is_empty()).collect();
        texts.dedup();
        texts.truncate(12);
        if !texts.is_empty() {
            println!("[survey]   inside: {}", texts.join(" | "));
        }
    }
    count
}

fn look(name: &str) {
    println!("[survey] picture {name}");
    sleep(PICTURE);
}

/// Where apps are left.
fn places() -> Vec<PathBuf> {
    let folders = [
        r"C:\Program Files",
        r"C:\Program Files (x86)",
        r"C:\ProgramData",
        r"C:\Users",
        r"C:\App",
    ];
    let mut places: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
    let system = ["windows", "pruebas", "program files", "program files (x86)"];
    for entry in fs::read_dir("C:\\").into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if path.is_dir() && !places.contains(&path) && !system.contains(&name.as_str()) {
            places.push(path);
        }
    }
    places
}

fn walk(folder: &Path, each: &mut dyn FnMut(&Path)) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        match kind.is_dir() {
            true if !kind.is_symlink() => walk(&entry.path(), each),
            true => {}
            false => each(&entry.path()),
        }
    }
}

fn programs() -> Vec<PathBuf> {
    let mut found = Vec::new();
    for place in places() {
        walk(&place, &mut |path| {
            let end = path.extension().unwrap_or_default().to_ascii_lowercase();
            if ["exe", "bat", "cmd"].iter().any(|wanted| end == *wanted) {
                found.push(path.to_owned());
            }
        });
    }
    found
}

fn start(program: &Path, rest: &str) -> std::io::Result<Child> {
    let is_batch = ["bat", "cmd"].iter().any(|end| {
        program
            .extension()
            .is_some_and(|it| it.eq_ignore_ascii_case(end))
    });
    let mut command = match is_batch {
        true => Command::new(r"C:\Windows\System32\cmd.exe"),
        false => Command::new(program),
    };
    if let Some(folder) = program.parent().filter(|folder| folder.is_dir()) {
        command.current_dir(folder);
    }
    match is_batch {
        true => command.raw_arg(format!("/c \"\"{}\" {rest}\"", program.display())),
        false => command.raw_arg(rest),
    }
    .spawn()
}

fn code(child: &mut Child) -> Option<u32> {
    let status = child.try_wait().ok().flatten()?;
    Some(status.code().unwrap_or_default() as u32)
}

/// What the installers that are asked to leave a log write at the end of it.
const LOG: &str = r"C:\survey.log";

fn install(program: &str, rest: &str) {
    let (windows, running) = (visible(), processes());
    let running: Vec<u32> = running.into_iter().map(|(id, ..)| id).collect();
    let before = programs();
    let begin = Instant::now();
    let mut child = match start(Path::new(program), rest) {
        Ok(child) => child,
        Err(error) => return println!("[survey] installer does not start: {error}"),
    };
    let mut ended = None;
    let mut pictures = 0;
    while begin.elapsed() < INSTALLATION {
        sleep(Duration::from_millis(500));
        ended = ended.or_else(|| code(&mut child));
        // Some of them go on in another program, and others open the app when they finish.
        if ended.is_some() && new_processes(&running).is_empty() {
            break;
        }
        if ended.is_some() && begin.elapsed() > Duration::from_secs(90) {
            break;
        }
        if begin.elapsed() > Duration::from_secs([40, 150, 400, 9999][pictures]) {
            describe(&windows);
            pictures += 1;
            look(&format!("install-{pictures}"));
        }
    }
    let seconds = begin.elapsed().as_secs();
    match ended {
        Some(code) => println!("[survey] installer ended with {code:#x} in {seconds} s"),
        None => println!("[survey] installer does not end in {seconds} s"),
    }
    let left = new_processes(&running);
    if !left.is_empty() {
        println!("[survey] still open: {}", left.join(", "));
        describe(&windows);
        look("installed");
    }
    let new: Vec<PathBuf> = programs()
        .into_iter()
        .filter(|path| !before.contains(path))
        .collect();
    println!("[survey] programs installed: {}", new.len());
    if new.is_empty() {
        let log = fs::read(LOG).unwrap_or_default();
        let log = match log.starts_with(&[0xFF, 0xFE]) {
            true => {
                let pairs = log[2..].chunks_exact(2);
                let units: Vec<u16> = pairs
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            }
            false => String::from_utf8_lossy(&log).into_owned(),
        };
        let lines: Vec<&str> = log.lines().collect();
        for line in &lines[lines.len().saturating_sub(25)..] {
            println!("[survey]   log: {line}");
        }
    }
    for path in new.iter().take(25) {
        println!("[survey]   {}", path.display());
    }
}

/// `own` are those that windrost already had, which may have the name of the app, such as `git.exe`.
fn open(name: &str, rest: &str, own: &[PathBuf]) {
    let wanted = name.to_lowercase();
    let found = if name.contains(':') {
        Some(PathBuf::from(name))
    } else {
        let all = programs().into_iter().filter(|path| !own.contains(path));
        let same = all.filter(|path| {
            path.to_string_lossy()
                .to_lowercase()
                .ends_with(&format!("\\{wanted}"))
        });
        same.min_by_key(|path| path.as_os_str().len())
    };
    let Some(program) = found else {
        return println!("[survey] not found: {name}");
    };
    println!("[survey] opening {} {rest}", program.display());
    let (windows, running) = (visible(), processes());
    let running: Vec<u32> = running.into_iter().map(|(id, ..)| id).collect();
    let begin = Instant::now();
    let mut child = match start(&program, rest) {
        Ok(child) => child,
        Err(error) => return println!("[survey] does not open: {error}"),
    };
    let (mut ended, mut shown) = (None, None::<Instant>);
    while begin.elapsed() < OPENING {
        sleep(Duration::from_millis(300));
        ended = ended.or_else(|| code(&mut child));
        let any = visible().iter().any(|window| !windows.contains(window));
        if any {
            shown.get_or_insert_with(Instant::now);
        }
        if shown.is_some_and(|since| since.elapsed() > STEADY) {
            break;
        }
        // It may have been left to another copy of itself.
        if ended.is_some() && !any && new_processes(&running).is_empty() {
            break;
        }
    }
    let count = describe(&windows);
    look("open");
    let left = new_processes(&running);
    match ended.or_else(|| code(&mut child)) {
        Some(code) => println!(
            "[survey] program ended with {code:#x} in {} s",
            begin.elapsed().as_secs()
        ),
        None => println!("[survey] program goes on"),
    }
    println!(
        "[survey] result: {count} windows, {} programs open: {}",
        left.len(),
        left.join(", ")
    );
}

/// Leaves the installer in `C:`, as whoever downloads it does, and says its order with its new place.
fn download(program: &str, rest: &str) -> std::io::Result<(String, String)> {
    const SHARED: &str = r"E:\";
    const DOWNLOADS: &str = r"C:\Downloads\";
    let words = [program].into_iter().chain(rest.split(' '));
    let Some(path) = words.into_iter().find(|word| word.starts_with(SHARED)) else {
        return Ok((program.to_owned(), rest.to_owned()));
    };
    fs::create_dir_all(DOWNLOADS)?;
    fs::copy(path, path.replace(SHARED, DOWNLOADS))?;
    Ok((
        program.replace(SHARED, DOWNLOADS),
        rest.replace(SHARED, DOWNLOADS),
    ))
}

fn copy(from: &Path, to: &Path) -> std::io::Result<(u64, u64)> {
    let (mut files, mut bytes) = (0, 0);
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            let inside = copy(&entry.path(), &target)?;
            (files, bytes) = (files + inside.0, bytes + inside.1);
        } else {
            bytes += fs::copy(entry.path(), &target)?;
            files += 1;
        }
    }
    Ok((files, bytes))
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [order, script] = &arguments[..] else {
        return println!("survey script <file>");
    };
    assert_eq!(order, "script");
    // The drive is there a moment after starting.
    let begin = Instant::now();
    let script = loop {
        match fs::read_to_string(script) {
            Ok(script) => break script,
            Err(error) if begin.elapsed() > Duration::from_secs(30) => {
                return println!("[survey] no script: {error}");
            }
            Err(_) => sleep(Duration::from_millis(500)),
        }
    };
    // So that it does not count as a fault of the app.
    let is_online = || std::net::TcpStream::connect(("github.com", 443)).is_ok();
    while !is_online() {
        if begin.elapsed() > Duration::from_secs(45) {
            println!("[survey] there is no network");
            break;
        }
        sleep(Duration::from_millis(500));
    }
    println!("[survey] ready in {} s", begin.elapsed().as_secs());
    let own = programs();
    for line in script.lines().filter(|line| !line.is_empty()) {
        println!("[survey] order {line}");
        let (order, rest) = line.split_once(' ').unwrap_or((line, ""));
        // Everything after the bar are arguments, and go as they are.
        let (program, rest) = rest.split_once(" | ").unwrap_or((rest, ""));
        let rest = rest.replace('\'', "\"");
        match order {
            "install" => match download(program, &rest) {
                Ok((program, rest)) => install(&program, &rest),
                Err(error) => println!("[survey] not downloaded: {error}"),
            },
            "open" => open(program, &rest, &own),
            "copy" => {
                let begin = Instant::now();
                match copy(Path::new(program), Path::new(&rest)) {
                    Ok((files, bytes)) => println!(
                        "[survey] copied {files} files, {} MB in {} s",
                        bytes >> 20,
                        begin.elapsed().as_secs()
                    ),
                    Err(error) => println!("[survey] not copied: {error}"),
                }
            }
            _ => println!("[survey] unknown order"),
        }
    }
}
