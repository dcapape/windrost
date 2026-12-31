//! `ps`: the programs that are running.

use crate::args::{self, Known, Takes};

const OPTIONS: &[Known] = &[
    ('a', "all", Takes::Nothing),
    ('e', "everyone", Takes::Nothing),
    ('f', "full", Takes::Nothing),
    ('l', "long", Takes::Nothing),
    ('p', "process", Takes::Value),
    ('s', "summary", Takes::Nothing),
    ('u', "user", Takes::Optional),
    ('W', "windows", Takes::Nothing),
    ('x', "x", Takes::Nothing),
    ('h', "help", Takes::Nothing),
];

pub struct Process {
    id: u32,
    parent: u32,
    /// In seconds since 1970, if it can be known.
    start: Option<i64>,
    program: String,
}

pub fn main(_: &str, args: Vec<String>) -> i32 {
    // `ps aux`, without the hyphen.
    let args = args.into_iter().map(|arg| {
        let is_old = arg.chars().all(|c| "auxef".contains(c)) && !arg.is_empty();
        if is_old {
            format!("-{}", arg.replace('u', "f"))
        } else {
            arg
        }
    });
    let parsed = match args::parse(OPTIONS, args.collect()) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("ps: {error}");
            return 1;
        }
    };
    if parsed.has('h') {
        crate::say(
            "Usage: ps [-aefW] [-p number]\n\
             \x20 -a, -e, -W  those of all the consoles, and not only of this one\n\
             \x20 -f          also who has opened them\n\
             \x20 -p number   only that one\n",
        );
        return 0;
    }
    let only: Option<u32> = parsed.value('p').and_then(|number| number.parse().ok());
    let is_all = only.is_some()
        || ['a', 'e', 'W', 'x']
            .iter()
            .any(|option| parsed.has(*option));
    let mut processes = system::processes();
    if !is_all {
        let here = system::here();
        processes.retain(|process| here.contains(&process.id));
    }
    if parsed.has('p') {
        processes.retain(|process| Some(process.id) == only);
    }
    processes.sort_by_key(|process| process.id);
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "?".into());
    let is_full = parsed.has('f');
    let mut output = String::new();
    if is_full {
        output.push_str("     UID     PID    PPID  TTY        STIME COMMAND\n");
    } else {
        output.push_str("      PID    PPID  TTY        STIME COMMAND\n");
    }
    for Process {
        id,
        parent,
        start,
        program,
    } in &processes
    {
        let time = start.map_or("?".into(), system::shown);
        if is_full {
            output.push_str(&format!(
                "{user:>8} {id:7} {parent:7}  cons0 {time:>10} {program}\n"
            ));
        } else {
            output.push_str(&format!("{id:9} {parent:7}  cons0 {time:>10} {program}\n"));
        }
    }
    crate::say(&output);
    i32::from(processes.is_empty())
}

#[cfg(windows)]
mod system {
    use super::Process;
    use std::ffi::c_void;

    const LENGTH: usize = 260;
    const TO_1970: i64 = 116_444_736_000_000_000;

    #[repr(C)]
    struct Entry {
        size: u32,
        uses: u32,
        id: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        name: [u16; LENGTH],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(what: u32, process: u32) -> *mut c_void;
        fn Process32FirstW(snapshot: *mut c_void, entry: *mut Entry) -> i32;
        fn Process32NextW(snapshot: *mut c_void, entry: *mut Entry) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn OpenProcess(access: u32, inherits: i32, process: u32) -> *mut c_void;
        fn GetProcessTimes(
            process: *mut c_void,
            start: *mut i64,
            end: *mut i64,
            kernel: *mut i64,
            user: *mut i64,
        ) -> i32;
        fn QueryFullProcessImageNameW(
            process: *mut c_void,
            flags: u32,
            name: *mut u16,
            length: *mut u32,
        ) -> i32;
        fn GetConsoleProcessList(list: *mut u32, length: u32) -> u32;
    }

    /// Those of this console.
    pub fn here() -> Vec<u32> {
        let mut list = vec![0; 1024];
        // SAFETY: there is room for all that it is told.
        let count = unsafe { GetConsoleProcessList(list.as_mut_ptr(), list.len() as u32) };
        list.truncate(count as usize);
        list
    }

    pub fn processes() -> Vec<Process> {
        const PROCESSES: u32 = 2;
        const LIMITED: u32 = 0x1000;
        let mut all = vec![];
        // SAFETY: the structures are those of the functions, with their size, the handles are closed
        // once and the pointers are valid during the calls.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(PROCESSES, 0);
            if snapshot.addr() == usize::MAX {
                return all;
            }
            let mut entry: Entry = std::mem::zeroed();
            entry.size = size_of::<Entry>() as u32;
            let mut is_some = Process32FirstW(snapshot, &mut entry) != 0;
            while is_some {
                let end = entry
                    .name
                    .iter()
                    .position(|unit| *unit == 0)
                    .unwrap_or(LENGTH);
                let mut program = String::from_utf16_lossy(&entry.name[..end]);
                let mut start = None;
                let process = OpenProcess(LIMITED, 0, entry.id);
                if !process.is_null() {
                    let mut times = [0i64; 4];
                    let [first, last, kernel, user] = &mut times;
                    if GetProcessTimes(process, first, last, kernel, user) != 0 {
                        start = Some((times[0] - TO_1970).div_euclid(10_000_000));
                    }
                    let mut name = [0u16; 1024];
                    let mut length = name.len() as u32;
                    if QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut length) != 0 {
                        program = String::from_utf16_lossy(&name[..length as usize]);
                    }
                    CloseHandle(process);
                }
                all.push(Process {
                    id: entry.id,
                    parent: entry.parent,
                    start,
                    program,
                });
                is_some = Process32NextW(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
        }
        all
    }

    /// The hour, or the day if it is not today.
    pub fn shown(start: i64) -> String {
        crate::awk::moment(start)
    }
}

/// To test the programs where they are written.
#[cfg(not(windows))]
mod system {
    use super::Process;

    pub fn here() -> Vec<u32> {
        vec![std::process::id()]
    }

    pub fn processes() -> Vec<Process> {
        vec![Process {
            id: std::process::id(),
            parent: 0,
            start: Some(0),
            program: "unix".into(),
        }]
    }

    pub fn shown(start: i64) -> String {
        crate::awk::moment(start)
    }
}
