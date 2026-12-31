//! `tasklist`, `taskkill` and the system version.

use crate::folders::grouped;
use crate::words::matches;
use crate::{Failure, Result, failure, say};
use std::ffi::c_void;
use std::mem::size_of;
use std::process;

type Handle = *mut c_void;

const TERMINATE: u32 = 1;
const QUERY_LIMITED: u32 = 0x1000;

/// `PROCESSENTRY32W`.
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

/// `MODULEENTRY32W`.
#[repr(C)]
struct ModuleEntry {
    size: u32,
    id: u32,
    process: u32,
    global_usage: u32,
    process_usage: u32,
    base: usize,
    base_size: u32,
    handle: usize,
    name: [u16; 256],
    path: [u16; 260],
}

/// `PROCESS_MEMORY_COUNTERS`.
#[repr(C)]
#[derive(Default)]
struct MemoryCounters {
    size: u32,
    faults: u32,
    peak_working_set: usize,
    working_set: usize,
    others: [usize; 6],
}

/// `OSVERSIONINFOW`.
#[repr(C)]
struct Version {
    size: u32,
    numbers: [u32; 3],
    platform: u32,
    service_pack: [u16; 128],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, id: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Module32FirstW(snapshot: Handle, entry: *mut ModuleEntry) -> i32;
    fn Module32NextW(snapshot: Handle, entry: *mut ModuleEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> Handle;
    fn TerminateProcess(process: Handle, code: u32) -> i32;
    fn K32GetProcessMemoryInfo(process: Handle, info: *mut MemoryCounters, size: u32) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlGetVersion(version: *mut Version) -> i32;
}

struct Process {
    id: u32,
    parent: u32,
    name: String,
}

fn processes() -> Result<Vec<Process>> {
    const PROCESSES: u32 = 2;
    let mut found = Vec::new();
    // SAFETY: the structure carries its size, and the snapshot is closed at the end.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(PROCESSES, 0);
        if snapshot.addr() == usize::MAX {
            return Err("no se puede leer la lista de procesos".into());
        }
        let mut entry: ProcessEntry = std::mem::zeroed();
        entry.size = size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            found.push(Process {
                id: entry.id,
                parent: entry.parent,
                name: until_null(&entry.name),
            });
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    Ok(found)
}

fn until_null(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

/// The DLLs a process has loaded, in load order, or `None` if it does not let them be read.
fn modules(id: u32) -> Option<Vec<String>> {
    const MODULES: u32 = 8;
    if id == 0 {
        // For `CreateToolhelp32Snapshot`, zero is whoever calls it.
        return None;
    }
    let mut found = Vec::new();
    // SAFETY: the structure carries its size, and the snapshot is closed at the end.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(MODULES, id);
        if snapshot.addr() == usize::MAX {
            return None;
        }
        let mut entry: ModuleEntry = std::mem::zeroed();
        entry.size = size_of::<ModuleEntry>() as u32;
        let mut more = Module32FirstW(snapshot, &mut entry);
        while more != 0 {
            found.push(until_null(&entry.name));
            more = Module32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    // The first one is the program itself, which Windows does not show.
    (!found.is_empty()).then(|| found.split_off(1))
}

/// Memory a process takes up, in KB.
fn memory(id: u32) -> u64 {
    let mut counters = MemoryCounters::default();
    let size = size_of::<MemoryCounters>() as u32;
    // SAFETY: the handle is closed at the end, and the structure is valid.
    unsafe {
        let process = OpenProcess(QUERY_LIMITED, 0, id);
        if !process.is_null() {
            K32GetProcessMemoryInfo(process, &mut counters, size);
            CloseHandle(process);
        }
    }
    counters.working_set as u64 / 1024
}

/// Filter of `/fi`, such as `IMAGENAME eq hola.exe` or `PID gt 100`.
struct Filter {
    field: String,
    operator: String,
    value: String,
}

impl Filter {
    fn parse(text: &str) -> Result<Self> {
        let mut parts = text.splitn(3, ' ').map(|part| part.trim().to_lowercase());
        let mut next = || parts.next().unwrap_or_default();
        let filter = Self {
            field: next(),
            operator: next(),
            value: next(),
        };
        let valid = match &filter.field[..] {
            "imagename" => ["eq", "ne"].contains(&&filter.operator[..]),
            "pid" => {
                let known = ["eq", "ne", "gt", "lt", "ge", "le"];
                known.contains(&&filter.operator[..]) && filter.value.parse::<u32>().is_ok()
            }
            _ => false,
        };
        match valid {
            true => Ok(filter),
            false => Err(bad(&format!("no se reconoce el filtro «{text}»"))),
        }
    }

    fn accepts(&self, process: &Process) -> bool {
        if self.field == "imagename" {
            return matches(&self.value, &process.name) == (self.operator == "eq");
        }
        let (id, value) = (process.id, self.value.parse().unwrap_or(0));
        match &self.operator[..] {
            "eq" => id == value,
            "ne" => id != value,
            "gt" => id > value,
            "lt" => id < value,
            "ge" => id >= value,
            _ => id <= value,
        }
    }
}

fn bad(text: &str) -> Failure {
    failure(1, format!("ERROR: {text}."))
}

/// The options are as in Windows: `/fi "pid eq 8"`, and also with a hyphen.
fn option(word: &str) -> Option<String> {
    word.strip_prefix(['/', '-']).map(str::to_lowercase)
}

const NO_TASKS: &str = "INFORMACIÓN: no hay tareas ejecutándose que coincidan con los criterios.";

/// `tasklist /m`: the DLLs of each process or, with a pattern, only those that match it and the
/// processes that have one.
fn list_modules(
    processes: &[Process],
    pattern: Option<&str>,
    format: &str,
    header: bool,
) -> Result {
    /// Of the column, in a table.
    const WIDTH: usize = 45;
    let mut found = Vec::new();
    for process in processes {
        let mut names = modules(process.id);
        if let Some(pattern) = pattern {
            let names = names.get_or_insert_default();
            names.retain(|name| matches(pattern, name));
            if names.is_empty() {
                continue;
            }
        }
        let names = names.filter(|names| !names.is_empty());
        found.push((process, names.unwrap_or_else(|| vec!["N/D".into()])));
    }
    if found.is_empty() {
        say!("{NO_TASKS}");
        return Ok(());
    }
    if header && format == "csv" {
        say!("\"Nombre de imagen\",\"PID\",\"Módulos\"");
    } else if header && format == "table" {
        say!("");
        say!("{:<25} {:>8} Módulos", "Nombre de imagen", "PID");
        say!("{:=<25} {:=<8} {:=<WIDTH$}", "", "", "");
    }
    for (Process { id, name, .. }, names) in &found {
        match format {
            "csv" => say!("\"{name}\",\"{id}\",\"{}\"", names.join(",")),
            "list" => {
                say!("");
                say!("Nombre de imagen:   {name}");
                say!("PID:                {id}");
                for (index, module) in names.iter().enumerate() {
                    let title = if index == 0 { "Módulos:" } else { "" };
                    say!("{title:<19} {module}");
                }
            }
            _ => {
                let short: String = name.chars().take(25).collect();
                let mut start = format!("{short:<25} {id:>8}");
                for line in wrapped(names, WIDTH) {
                    say!("{start:<34} {line}");
                    start.clear();
                }
            }
        }
    }
    Ok(())
}

/// The names separated by commas, in lines shorter than `width`. One that does not fit has its own.
fn wrapped(names: &[String], width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for (index, name) in names.iter().enumerate() {
        let comma = if index + 1 < names.len() { "," } else { "" };
        let last = lines.last_mut().expect("there is always one");
        // With the space between them.
        let length = last.chars().count() + 1 + name.chars().count() + comma.len();
        if last.is_empty() {
            *last = format!("{name}{comma}");
        } else if length < width {
            *last += &format!(" {name}{comma}");
        } else {
            lines.push(format!("{name}{comma}"));
        }
    }
    lines
}

pub fn list(arguments: &[String]) -> Result {
    let mut format = "table".to_owned();
    let mut header = true;
    let mut filters = Vec::new();
    // With `/m`, which modules: all of them if it does not say.
    let mut wanted: Option<Option<&String>> = None;
    let mut words = arguments.iter().peekable();
    while let Some(word) = words.next() {
        let mut value = || {
            let missing = || bad(&format!("falta un valor tras «{word}»"));
            words.next().ok_or_else(missing)
        };
        match option(word).as_deref() {
            Some("m") => wanted = Some(words.next_if(|next| option(next).is_none())),
            Some("nh") => header = false,
            Some("fo") => format = value()?.to_lowercase(),
            Some("fi") => filters.push(Filter::parse(value()?)?),
            Some("?") => {
                say!(
                    "Uso: tasklist [/m [módulo.dll]] [/fo table|list|csv] [/nh] \
                     [/fi \"imagename eq hola.exe\"]"
                );
                return Ok(());
            }
            _ => return Err(bad(&format!("argumento u opción no válido: «{word}»"))),
        }
    }
    if !["table", "list", "csv"].contains(&&format[..]) {
        return Err(bad(&format!("formato no válido: «{format}»")));
    }
    let mut found = processes()?;
    found.retain(|process| filters.iter().all(|filter| filter.accepts(process)));
    if let Some(pattern) = wanted {
        return list_modules(&found, pattern.map(String::as_str), &format, header);
    }
    if found.is_empty() {
        say!("{NO_TASKS}");
        return Ok(());
    }
    if header && format == "csv" {
        say!(
            "\"Nombre de imagen\",\"PID\",\"Nombre de sesión\",\"Núm. de sesión\",\"Uso de memoria\""
        );
    } else if header && format == "table" {
        say!("");
        say!(
            "{:<25} {:>8} {:<16} {:>11} {:>12}",
            "Nombre de imagen",
            "PID",
            "Nombre de sesión",
            "Núm. de ses",
            "Uso de memor"
        );
        let line = |length| "=".repeat(length);
        say!(
            "{} {} {} {} {}",
            line(25),
            line(8),
            line(16),
            line(11),
            line(12)
        );
    }
    for Process { id, name, .. } in &found {
        // In windrost there is only one session.
        let memory = format!("{} KB", grouped(memory(*id)));
        match &format[..] {
            "csv" => say!("\"{name}\",\"{id}\",\"Console\",\"1\",\"{memory}\""),
            "list" => {
                say!("");
                say!("Nombre de imagen: {name}");
                say!("PID:              {id}");
                say!("Nombre de sesión: Console");
                say!("Núm. de sesión:   1");
                say!("Uso de memoria:   {memory}");
            }
            _ => {
                let short: String = name.chars().take(25).collect();
                say!(
                    "{short:<25} {id:>8} {:<16} {:>11} {memory:>12}",
                    "Console",
                    1
                );
            }
        }
    }
    Ok(())
}

pub fn kill(arguments: &[String]) -> Result {
    let mut names = Vec::new();
    let mut ids = Vec::new();
    let mut filters = Vec::new();
    let mut children = false;
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        let mut value = || {
            let missing = || bad(&format!("falta un valor tras «{word}»"));
            words.next().ok_or_else(missing)
        };
        match option(word).as_deref() {
            // Without `/f`, Windows asks the program's windows to do it. Here it is closed right
            // away.
            Some("f") => {}
            Some("t") => children = true,
            Some("im") => names.push(value()?.clone()),
            Some("pid") => {
                let text = value()?;
                let id = text.parse::<u32>();
                ids.push(id.map_err(|_| bad(&format!("«{text}» no es un PID")))?);
            }
            Some("fi") => filters.push(Filter::parse(value()?)?),
            Some("?") => {
                say!("Uso: taskkill [/f] [/t] /pid <número> | /im <programa.exe>");
                return Ok(());
            }
            _ => return Err(bad(&format!("argumento u opción no válido: «{word}»"))),
        }
    }
    if names.is_empty() && ids.is_empty() && filters.is_empty() {
        return Err(bad("falta /pid, /im o /fi"));
    }
    let all = processes()?;
    let mut missing = false;
    let mut chosen: Vec<&Process> = Vec::new();
    for id in &ids {
        match all.iter().find(|process| process.id == *id) {
            Some(process) => chosen.push(process),
            None => {
                eprintln!("ERROR: no se encontró el proceso \"{id}\".");
                missing = true;
            }
        }
    }
    for name in &names {
        let before = chosen.len();
        chosen.extend(all.iter().filter(|process| matches(name, &process.name)));
        if chosen.len() == before {
            eprintln!("ERROR: no se encontró el proceso \"{name}\".");
            missing = true;
        }
    }
    if names.is_empty() && ids.is_empty() {
        chosen.extend(&all);
    }
    chosen.retain(|process| filters.iter().all(|filter| filter.accepts(process)));
    if children {
        // The list grows as it is walked: that way grandchildren are included too.
        let mut index = 0;
        while let Some(parent) = chosen.get(index).map(|process| process.id) {
            index += 1;
            for process in all.iter().filter(|process| process.parent == parent) {
                if process.id != parent && chosen.iter().all(|other| other.id != process.id) {
                    chosen.push(process);
                }
            }
        }
    }
    // It does not count itself: with a wildcard it would close before finishing.
    chosen.retain(|process| process.id != process::id());
    let mut failed = false;
    for Process { id, name, .. } in chosen {
        // SAFETY: the handle is closed at the end.
        let done = unsafe {
            let process = OpenProcess(TERMINATE, 0, *id);
            let done = !process.is_null() && TerminateProcess(process, 1) != 0;
            if !process.is_null() {
                CloseHandle(process);
            }
            done
        };
        match done {
            true => say!("CORRECTO: se terminó el proceso \"{name}\" con PID {id}."),
            false => {
                eprintln!("ERROR: no se pudo terminar el proceso \"{name}\" con PID {id}.");
                failed = true;
            }
        }
    }
    match (missing, failed) {
        (true, _) => Err(failure(128, "")),
        (_, true) => Err(failure(1, "")),
        _ => Ok(()),
    }
}

pub fn version() -> (u32, u32, u32) {
    let mut version = Version {
        size: size_of::<Version>() as u32,
        numbers: [0; 3],
        platform: 0,
        service_pack: [0; 128],
    };
    // SAFETY: the structure carries its size.
    unsafe { RtlGetVersion(&mut version) };
    let [major, minor, build] = version.numbers;
    (major, minor, build)
}
