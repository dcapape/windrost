//! `SysMain`: brings the programs that are used the most to the memory that is free, before anybody
//! opens them. What it reads stays in the cache of the disk, which gives its memory to whoever asks
//! for it.
//!
//! It looks every so often at which programs there are and which libraries they have loaded, and keeps
//! it in `C:\Windows\Prefetch`. The file is its own: it is not one of the `.pf` of Windows.

use ordenes::registry::{Path as Key, READ};
use std::collections::HashSet;
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::Read;
use std::thread;
use std::time::Duration;

const FOLDER: &str = r"C:\Windows\Prefetch";
const LIST: &str = r"C:\Windows\Prefetch\programs.txt";
const PARAMETERS: &str =
    r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management\PrefetchParameters";
/// Only for administrators: it says which programs are used.
const SECURITY: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)\0";

/// What one use is worth. Each time that another program is used, it is worth one less.
const USE: u32 = 32;
const MOST: u32 = 1024;
/// Programs that are remembered, and files of each one.
const PROGRAMS: usize = 64;
const FILES: usize = 256;

#[repr(C)]
#[derive(Default)]
struct Cache {
    least: usize,
    most: usize,
    flags: u32,
}

/// `MEMORYSTATUSEX`.
#[repr(C)]
#[derive(Default)]
struct Memory {
    size: u32,
    load: u32,
    total: u64,
    free: u64,
    rest: [u64; 5],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetCurrentThread() -> usize;
    fn GetSystemFileCacheSize(least: *mut usize, most: *mut usize, flags: *mut u32) -> i32;
    fn GlobalMemoryStatusEx(memory: *mut Memory) -> i32;
    fn K32EnumProcesses(target: *mut u32, size: u32, needed: *mut u32) -> i32;
    fn K32EnumProcessModules(
        process: usize,
        target: *mut usize,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn K32GetModuleFileNameExW(process: usize, module: usize, target: *mut u16, size: u32) -> u32;
    fn LocalFree(memory: *mut u8) -> *mut u8;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> usize;
    fn SetThreadPriority(thread: usize, priority: i32) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        target: *mut *mut u8,
        size: *mut u32,
    ) -> i32;
    fn SetFileSecurityW(path: *const u16, what: u32, descriptor: *const u8) -> i32;
}

struct Program {
    worth: u32,
    /// Its own path goes first.
    files: Vec<String>,
}

fn parse(text: &str) -> Vec<Program> {
    let mut programs: Vec<Program> = Vec::new();
    for line in text.lines() {
        if let Some(path) = line.strip_prefix('\t') {
            if let Some(program) = programs.last_mut()
                && program.files.len() < FILES
            {
                program.files.push(path.into());
            }
        } else if let Ok(worth) = line.parse() {
            let files = Vec::new();
            programs.push(Program { worth, files });
        }
    }
    programs.retain(|program| !program.files.is_empty());
    programs.truncate(PROGRAMS);
    programs
}

fn write(programs: &[Program]) -> String {
    let mut text = String::new();
    for program in programs {
        text += &format!("{}\n", program.worth);
        for file in &program.files {
            text += &format!("\t{file}\n");
        }
    }
    text
}

/// A program has been used, with those files.
fn note(programs: &mut Vec<Program>, files: Vec<String>) {
    let Some(own) = files.first() else { return };
    let is_it = |one: &Program| one.files[0].eq_ignore_ascii_case(own);
    let found = programs.iter().position(is_it);
    let before = found.map_or(0, |at| programs.remove(at).worth);
    for other in programs.iter_mut() {
        other.worth = other.worth.saturating_sub(1);
    }
    let worth = (before + USE).min(MOST);
    programs.push(Program { worth, files });
    programs.sort_by_key(|one| std::cmp::Reverse(one.worth));
    programs.truncate(PROGRAMS);
}

/// The processes that there are.
fn processes() -> Vec<u32> {
    let mut all = vec![0; 4096];
    let (size, mut needed) = (size_of_val(&all[..]) as u32, 0);
    // SAFETY: the size is that of the room.
    if unsafe { K32EnumProcesses(all.as_mut_ptr(), size, &mut needed) } == 0 {
        return Vec::new();
    }
    all.truncate(needed as usize / 4);
    all
}

/// The program of a process and its libraries.
fn files_of(process: u32) -> Vec<String> {
    const QUERY_AND_READ: u32 = 0x410;
    let mut files = Vec::new();
    // SAFETY: the sizes are those of the rooms, and what is opened is closed.
    unsafe {
        let process = OpenProcess(QUERY_AND_READ, 0, process);
        if process == 0 {
            return files;
        }
        let (mut modules, mut needed) = ([0; FILES], 0);
        let size = size_of_val(&modules) as u32;
        if K32EnumProcessModules(process, modules.as_mut_ptr(), size, &mut needed) != 0 {
            let count = (needed as usize / size_of::<usize>()).min(FILES);
            for &module in &modules[..count] {
                let mut path = [0_u16; 1024];
                let room = path.len() as u32;
                let length = K32GetModuleFileNameExW(process, module, path.as_mut_ptr(), room);
                let path = String::from_utf16_lossy(&path[..length as usize]);
                // Those of the network or of a stick may not be there the next time.
                if path
                    .get(..3)
                    .is_some_and(|root| root.eq_ignore_ascii_case(r"C:\"))
                {
                    files.push(path);
                } else if files.is_empty() {
                    // The first one is the program itself: its libraries alone say nothing.
                    break;
                }
            }
        }
        CloseHandle(process as *mut c_void);
    }
    files
}

fn protect() {
    const REVISION: u32 = 1;
    const LIST: u32 = 4;
    let text: Vec<u16> = SECURITY.encode_utf16().collect();
    let path: Vec<u16> = FOLDER.encode_utf16().chain([0]).collect();
    let mut descriptor = std::ptr::null_mut();
    let none = std::ptr::null_mut();
    // SAFETY: the texts end in a null, and the descriptor is freed once.
    unsafe {
        let convert = ConvertStringSecurityDescriptorToSecurityDescriptorW;
        if convert(text.as_ptr(), REVISION, &mut descriptor, none) != 0 {
            SetFileSecurityW(path.as_ptr(), LIST, descriptor);
            LocalFree(descriptor);
        }
    }
}

fn save(programs: &[Program]) -> std::io::Result<()> {
    const NEW: &str = r"C:\Windows\Prefetch\programs.new";
    if !fs::exists(FOLDER)? {
        fs::create_dir(FOLDER)?;
        protect();
    }
    // So that there is always a whole one.
    fs::write(NEW, write(programs))?;
    fs::rename(NEW, LIST)
}

/// `EnableSuperfetch`, which in Windows is 3 if nobody has changed it.
fn is_wanted() -> bool {
    let value = Key::parse(PARAMETERS).and_then(|key| key.open(READ).ok());
    let value = value.and_then(|key| key.value("EnableSuperfetch").ok());
    value.is_none_or(|value| value.data.first() != Some(&0))
}

/// How much of the memory is free, in bytes, and how much there is.
fn memory() -> (u64, u64) {
    let mut memory = Memory {
        size: size_of::<Memory>() as u32,
        ..Memory::default()
    };
    // SAFETY: it has its size.
    unsafe { GlobalMemoryStatusEx(&mut memory) };
    (memory.free, memory.total)
}

/// Without a cache, as when `C:` is in the memory, there would be nowhere to bring anything to.
fn has_cache() -> bool {
    let mut cache = Cache::default();
    // SAFETY: they are valid pointers.
    let worked =
        unsafe { GetSystemFileCacheSize(&mut cache.least, &mut cache.most, &mut cache.flags) != 0 };
    worked && cache.most > 0
}

/// Reads the files of the programs that are used the most, until there is enough.
fn bring(programs: &[Program]) {
    /// Of the memory: what is read at most, and what has to be free.
    const PART: u64 = 4;
    const FREE: u64 = 2;
    const REST: Duration = Duration::from_millis(5);
    let mut left = memory().1 / PART;
    let mut done = HashSet::new();
    let mut room = vec![0; 128 << 10];
    for path in programs.iter().flat_map(|program| &program.files) {
        if !done.insert(path.to_ascii_lowercase()) {
            continue;
        }
        let Ok(mut file) = File::open(path) else {
            continue;
        };
        while let Ok(count @ 1..) = file.read(&mut room) {
            let (free, total) = memory();
            left = left.saturating_sub(count as u64);
            if left == 0 || free < total / FREE {
                return;
            }
            // Whoever wants the disk goes first.
            thread::sleep(REST);
        }
    }
}

pub fn watch() {
    /// What was needed to start has already been read.
    const START: Duration = Duration::from_secs(20);
    const EVERY: Duration = Duration::from_secs(10);
    const LOWEST: i32 = -2;
    if !is_wanted() || !has_cache() {
        return;
    }
    // SAFETY: it is the one of this thread.
    unsafe { SetThreadPriority(GetCurrentThread(), LOWEST) };
    let mut programs = parse(&fs::read_to_string(LIST).unwrap_or_default());
    thread::sleep(START);
    bring(&programs);
    // Those of the system itself are always there.
    let mut known: HashSet<u32> = HashSet::new();
    let mut before: HashSet<u32> = HashSet::new();
    loop {
        let now: HashSet<u32> = processes().into_iter().collect();
        known.retain(|id| now.contains(id));
        // Only those that were already there the last time: they have loaded what they need.
        let settled: Vec<u32> = now.intersection(&before).copied().collect();
        let mut has_new = false;
        for id in settled {
            if known.insert(id) {
                let files = files_of(id);
                has_new |= !files.is_empty();
                note(&mut programs, files);
            }
        }
        // If it cannot be written, there is nobody to tell.
        if has_new {
            _ = save(&programs);
        }
        before = now;
        thread::sleep(EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(name: &str) -> Vec<String> {
        vec![name.into(), r"C:\Windows\System32\a.dll".into()]
    }

    #[test]
    fn what_is_used_more_goes_first() {
        let mut programs = Vec::new();
        for name in ["a", "b", "b", "c"] {
            note(&mut programs, files(name));
        }
        let order: Vec<&str> = programs.iter().map(|one| one.files[0].as_str()).collect();
        assert_eq!(order, ["b", "c", "a"]);
        let again = parse(&write(&programs));
        assert_eq!(write(&again), write(&programs));
    }

    #[test]
    fn what_is_wrong_is_ignored() {
        assert!(parse("\tsin programa\nhola\n12\n").is_empty());
    }
}
