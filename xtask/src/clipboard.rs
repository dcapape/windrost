//! A clipboard for the tests, apart from that of the user: each window station of Windows has its
//! own. A copy of this program moves to a new one, starts the machine there, so that VirtualBox
//! shares that one, and copies and pastes when it is told to.

use crate::{Result, vbox};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::ptr;
use std::sync::Mutex;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

/// The argument with which this program is that copy.
pub const COMMAND: &str = "clipboard-station";

const TEXT: u32 = 13;

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowStationW(
        name: *const u16,
        flags: u32,
        access: u32,
        security: *const u8,
    ) -> isize;
    fn SetProcessWindowStation(station: isize) -> i32;
    fn CreateDesktopW(
        name: *const u16,
        device: *const u16,
        mode: *const u8,
        flags: u32,
        access: u32,
        security: *const u8,
    ) -> isize;
    fn SetThreadDesktop(desktop: isize) -> i32;
    fn GetUserObjectInformationW(
        object: isize,
        what: i32,
        target: *mut u16,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn EnumWindows(each: extern "system" fn(isize, *mut bool) -> i32, found: *mut bool) -> i32;
    fn GetClassNameW(window: isize, name: *mut u16, size: i32) -> i32;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        place: i32,
        top: i32,
        width: i32,
        height: i32,
        parent: isize,
        menu: isize,
        instance: isize,
        parameter: *const u8,
    ) -> isize;
    fn PeekMessageW(
        message: *mut [usize; 6],
        window: isize,
        first: u32,
        last: u32,
        remove: u32,
    ) -> i32;
    fn DispatchMessageW(message: *const [usize; 6]) -> isize;
    fn OpenClipboard(owner: isize) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, data: *mut u8) -> *mut u8;
    fn GetClipboardData(format: u32) -> *mut u8;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> *mut u8;
    fn GlobalLock(memory: *mut u8) -> *mut u8;
    fn GlobalUnlock(memory: *mut u8) -> i32;
    fn GlobalSize(memory: *mut u8) -> usize;
    fn CreateProcessW(
        program: *const u16,
        line: *mut u16,
        security: *const u8,
        thread_security: *const u8,
        inherits: i32,
        flags: u32,
        environment: *const u8,
        folder: *const u16,
        startup: *const Startup,
        process: *mut Process,
    ) -> i32;
    fn WaitForSingleObject(object: isize, ms: u32) -> u32;
}

/// `STARTUPINFOW`.
#[repr(C)]
struct Startup {
    size: u32,
    reserved: *const u16,
    desktop: *const u16,
    title: *const u16,
    rest: [u32; 8],
    more: [u16; 2],
    others: [usize; 4],
}

/// `PROCESS_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct Process {
    process: isize,
    thread: isize,
    ids: [u32; 2],
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn check(is_right: bool, what: &str) -> Result {
    match is_right {
        true => Ok(()),
        false => Err(format!("{what}: {}", std::io::Error::last_os_error()).into()),
    }
}

const DESKTOP: &str = "default";

/// Moves this program to a window station of its own. Returns its name.
fn move_away() -> Result<String> {
    const ALL_OF_STATION: u32 = 0x37F;
    const ALL_OF_DESKTOP: u32 = 0x1FF;
    const NAME: i32 = 2;
    let mut station_name = [0; 256];
    // SAFETY: the names last during the calls, and the rest are nulls that are allowed.
    unsafe {
        // Only an administrator can choose the name.
        let station = CreateWindowStationW(ptr::null(), 0, ALL_OF_STATION, ptr::null());
        check(station != 0, "window station")?;
        check(SetProcessWindowStation(station) != 0, "move to the station")?;
        let name = wide(DESKTOP);
        let (none, plain) = (ptr::null(), ptr::null());
        let desktop = CreateDesktopW(name.as_ptr(), none, plain, 0, ALL_OF_DESKTOP, plain);
        check(desktop != 0, "desktop")?;
        check(SetThreadDesktop(desktop) != 0, "move to the desktop")?;
        let (target, size) = (station_name.as_mut_ptr(), size_of_val(&station_name) as u32);
        let is_named = GetUserObjectInformationW(station, NAME, target, size, &mut 0) != 0;
        check(is_named, "name of the station")?;
    }
    let end = station_name.iter().position(|&unit| unit == 0);
    Ok(String::from_utf16_lossy(
        &station_name[..end.unwrap_or_default()],
    ))
}

/// Starts the machine in that station, and returns the handle of its process. It has to be said by
/// name: VirtualBox opens itself again when it starts, and only the name is passed on.
fn start_machine(machine: &str, station: &str) -> Result<isize> {
    const NO_WINDOW: u32 = 0x0800_0000;
    let program = vbox::program("VBoxHeadless.exe");
    let program = program.to_str().ok_or("invalid path")?;
    let line = format!("\"{program}\" --startvm \"{machine}\" --vrde off");
    let (program, mut line) = (wide(program), wide(&line));
    let desktop = wide(&format!("{station}\\{DESKTOP}"));
    let startup = Startup {
        size: size_of::<Startup>() as u32,
        reserved: ptr::null(),
        desktop: desktop.as_ptr(),
        title: ptr::null(),
        rest: [0; 8],
        more: [0; 2],
        others: [0; 4],
    };
    let mut process = Process::default();
    // SAFETY: the texts and the structures last during the call, and the nulls are allowed.
    let is_started = unsafe {
        CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            NO_WINDOW,
            ptr::null(),
            ptr::null(),
            &startup,
            &mut process,
        )
    };
    check(is_started != 0, "start the machine")?;
    Ok(process.process)
}

/// VirtualBox does not pass on what is copied without a window that owns it.
fn owner() -> Result<isize> {
    const ONLY_MESSAGES: isize = -3;
    let class = wide("STATIC");
    // SAFETY: the name lasts during the call, and the nulls are allowed.
    let window = unsafe {
        let (name, title, none) = (class.as_ptr(), ptr::null(), ptr::null());
        CreateWindowExW(0, name, title, 0, 0, 0, 0, 0, ONLY_MESSAGES, 0, 0, none)
    };
    check(window != 0, "window")?;
    Ok(window)
}

/// Whoever copies next waits for that window to find out.
fn attend_window() {
    const REMOVE: u32 = 1;
    let mut message = [0; 6];
    // SAFETY: the message has the size of `MSG`.
    unsafe {
        while PeekMessageW(&mut message, 0, 0, 0, REMOVE) != 0 {
            DispatchMessageW(&message);
        }
    }
}

/// Another program may have it open for a moment.
fn open(owner: isize) -> Result {
    for _ in 0..50 {
        // SAFETY: it has no requirements.
        if unsafe { OpenClipboard(owner) } != 0 {
            return Ok(());
        }
        sleep(Duration::from_millis(20));
    }
    Err("the clipboard is busy".into())
}

fn set(owner: isize, text: &str) -> Result {
    const MOVABLE: u32 = 2;
    let units = wide(text);
    open(owner)?;
    // SAFETY: the clipboard is open, and the memory has room for the units.
    unsafe {
        EmptyClipboard();
        let memory = GlobalAlloc(MOVABLE, units.len() * 2);
        let place = GlobalLock(memory);
        ptr::copy_nonoverlapping(units.as_ptr().cast(), place, units.len() * 2);
        GlobalUnlock(memory);
        let is_set = check(!SetClipboardData(TEXT, memory).is_null(), "copy");
        CloseClipboard();
        is_set
    }
}

fn get(owner: isize) -> Result<String> {
    open(owner)?;
    // SAFETY: the clipboard is open, and the memory is only read up to its size.
    unsafe {
        let memory = GetClipboardData(TEXT);
        let mut units = Vec::new();
        if !memory.is_null() {
            let place = GlobalLock(memory);
            units.resize(GlobalSize(memory) / 2, 0_u16);
            ptr::copy_nonoverlapping(place, units.as_mut_ptr().cast(), units.len() * 2);
            GlobalUnlock(memory);
        }
        CloseClipboard();
        let length = units.iter().position(|&unit| unit == 0);
        Ok(String::from_utf16_lossy(
            &units[..length.unwrap_or(units.len())],
        ))
    }
}

/// Notes whether it is the window with which VirtualBox follows the clipboard.
extern "system" fn is_follower(window: isize, found: *mut bool) -> i32 {
    let mut name = [0; 128];
    // SAFETY: the name has that size, and whoever enumerates passes a valid pointer.
    unsafe {
        let length = GetClassNameW(window, name.as_mut_ptr(), name.len() as i32);
        // It ends in a number.
        let name = String::from_utf16_lossy(&name[..length.max(0) as usize]);
        *found |= name.starts_with("VBoxSharedClipboardClass");
    }
    1
}

/// Waits for that window. If it is not on this desktop, the machine would share the clipboard of the
/// user, and nothing must be copied.
fn wait_for_machine() -> Result {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        let mut found = false;
        // SAFETY: the pointer is valid during the call.
        unsafe { EnumWindows(is_follower, &mut found) };
        if found {
            return Ok(());
        }
        sleep(Duration::from_millis(200));
    }
    Err("the machine does not share the clipboard of the test".into())
}

/// What the copy of this program does. The machine must have its clipboard turned off, and
/// `vbox::Vm::turn_clipboard_on` comes after this is ready: until then it is not known whether it is
/// that of the user. It reads what it has to do, a line for each thing: `=` and a
/// text to copy it, or nothing to say what there is.
pub fn serve(machine: &str) -> Result {
    let station = move_away()?;
    let machine = start_machine(machine, &station)?;
    // Whoever has asked for the machine switches it off if this fails.
    wait_for_machine()?;
    println!("ready");
    let owner = owner()?;
    let (sender, orders) = mpsc::channel();
    thread::spawn(move || {
        std::io::stdin()
            .lines()
            .try_for_each(|line| sender.send(line))
    });
    loop {
        attend_window();
        let line = match orders.recv_timeout(Duration::from_millis(10)) {
            Ok(line) => line?,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match line.strip_prefix('=') {
            Some(text) => {
                set(owner, &unescape(text))?;
                println!("copied");
            }
            None => println!("{}", escape(&get(owner)?)),
        }
    }
    // SAFETY: the handle is that of the machine.
    unsafe { WaitForSingleObject(machine, u32::MAX) };
    Ok(())
}

/// In a single line.
fn escape(text: &str) -> String {
    text.replace('\\', r"\\")
        .replace('\r', r"\r")
        .replace('\n', r"\n")
}

fn unescape(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        plain.push(match c {
            '\\' => match rest.next() {
                Some('r') => '\r',
                Some('n') => '\n',
                _ => '\\',
            },
            _ => c,
        });
    }
    plain
}

struct Station {
    process: Child,
    orders: ChildStdin,
    answers: BufReader<ChildStdout>,
}

/// The one of the test in progress: only one uses it.
static STATION: Mutex<Option<Station>> = Mutex::new(None);

impl Station {
    fn answer(&mut self) -> Result<String> {
        let mut line = String::new();
        if self.answers.read_line(&mut line)? == 0 {
            return Err("the clipboard of the test has closed".into());
        }
        Ok(line.trim_end_matches(['\r', '\n']).to_owned())
    }

    fn ask(&mut self, order: &str) -> Result<String> {
        writeln!(self.orders, "{order}")?;
        self.answer()
    }
}

/// Starts a machine with a clipboard of its own.
pub fn start(machine: &str) -> Result {
    let mut process = Command::new(std::env::current_exe()?)
        .args([COMMAND, machine])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut station = Station {
        orders: process.stdin.take().ok_or("no input")?,
        answers: BufReader::new(process.stdout.take().ok_or("no output")?),
        process,
    };
    station.answer()?;
    *STATION.lock().unwrap() = Some(station);
    Ok(())
}

/// After switching off the machine.
pub fn stop() {
    if let Some(mut station) = STATION.lock().unwrap().take() {
        drop(station.orders);
        let _ = station.process.wait();
    }
}

fn with<T>(work: impl FnOnce(&mut Station) -> Result<T>) -> Result<T> {
    let mut station = STATION.lock().unwrap();
    work(station.as_mut().ok_or("this test has no clipboard")?)
}

pub fn copy(text: &str) -> Result {
    with(|station| station.ask(&format!("={}", escape(text)))).map(drop)
}

/// Waits for a text to arrive from the machine.
pub fn wait_for(text: &str) -> Result {
    let start = Instant::now();
    loop {
        let found = unescape(&with(|station| station.ask(""))?);
        if found == text {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err(format!("the clipboard has another text, of {} bytes", found.len()).into());
        }
        sleep(Duration::from_millis(200));
    }
}
