//! What a system monitor sees of the other processes: which ones there are, what they consume, what
//! they have loaded and their memory. The result must be the same on Windows and on windrost.

use std::ffi::{CString, c_void};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::mem::{size_of, transmute, zeroed};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fs, ptr, thread};

type Handle = *mut c_void;

const QUERY_AND_READ: u32 = 0x0400 | 0x0010;
const TERMINATE: u32 = 1;
const SYSTEM_FOLDER: u32 = 0x800;
/// What the child has in its memory and the parent reads from outside.
static SECRET: [u8; 24] = *b"desde el proceso hijo...";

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

#[repr(C)]
struct ModuleEntry {
    size: u32,
    id: u32,
    process: u32,
    usage: [u32; 2],
    base: usize,
    base_size: u32,
    handle: usize,
    name: [u16; 256],
    path: [u16; 260],
}

#[repr(C)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    id: u32,
    process: u32,
    priority: [i32; 2],
    flags: u32,
}

#[repr(C)]
struct MemoryCounters {
    size: u32,
    faults: u32,
    peak_working_set: usize,
    working_set: usize,
    others: [usize; 6],
    private: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExA(name: *const u8, file: usize, flags: u32) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
    fn GetLastError() -> u32;
    fn CloseHandle(handle: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> Handle;
    fn TerminateProcess(process: Handle, code: u32) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, id: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Module32FirstW(snapshot: Handle, entry: *mut ModuleEntry) -> i32;
    fn Module32NextW(snapshot: Handle, entry: *mut ModuleEntry) -> i32;
    fn Thread32First(snapshot: Handle, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: Handle, entry: *mut ThreadEntry) -> i32;
    fn QueryFullProcessImageNameW(p: Handle, flags: u32, path: *mut u16, size: *mut u32) -> i32;
    fn ReadProcessMemory(p: Handle, at: usize, to: *mut u8, size: usize, read: *mut usize) -> i32;
    fn VirtualQueryEx(p: Handle, at: usize, to: *mut [u64; 6], size: usize) -> usize;
    fn GetProcessTimes(p: Handle, a: *mut i64, b: *mut i64, c: *mut i64, d: *mut i64) -> i32;
    fn GetProcessIoCounters(process: Handle, counters: *mut [u64; 6]) -> i32;
    fn GetSystemTimes(idle: *mut i64, kernel: *mut i64, user: *mut i64) -> i32;
    fn GlobalMemoryStatusEx(status: *mut [u64; 8]) -> i32;
}

/// A function of a DLL that only these programs use. Always the system's: next to this program are
/// those of windrost, and on Windows they do not work.
fn function(library: &str, name: &str) -> usize {
    let (library, text) = (CString::new(library).unwrap(), CString::new(name).unwrap());
    let found = unsafe {
        GetProcAddress(
            LoadLibraryExA(library.as_ptr().cast(), 0, SYSTEM_FOLDER),
            text.as_ptr().cast(),
        )
    };
    assert!(found != 0, "falta {name}");
    found
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&units[..end.unwrap_or(units.len())])
}

fn snapshot(flags: u32, id: u32) -> Handle {
    let snapshot = unsafe { CreateToolhelp32Snapshot(flags, id) };
    assert!(snapshot as isize != -1, "error {}", unsafe {
        GetLastError()
    });
    snapshot
}

fn processes() -> Vec<ProcessEntry> {
    let list = snapshot(2, 0);
    let mut found = Vec::new();
    unsafe {
        let new = || ProcessEntry {
            size: size_of::<ProcessEntry>() as u32,
            ..zeroed()
        };
        let mut entry = new();
        let mut more = Process32FirstW(list, &mut entry);
        while more != 0 {
            found.push(std::mem::replace(&mut entry, new()));
            more = Process32NextW(list, &mut entry);
        }
        assert_eq!(GetLastError(), 18);
        CloseHandle(list);
    }
    found
}

fn times(process: Handle) -> [i64; 4] {
    let mut t = [0; 4];
    let [a, b, c, d] = &mut t;
    assert!(unsafe { GetProcessTimes(process, a, b, c, d) } != 0);
    t
}

fn spend(time: Duration) {
    let start = Instant::now();
    while start.elapsed() < time {
        std::hint::black_box(start.elapsed());
    }
}

/// Launches this same program and waits for it to say where it has the text.
fn start_child(order: &str) -> io::Result<(Child, usize)> {
    let mut child = Command::new(env::current_exe()?)
        .args([order, "dos palabras"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut line)?;
    Ok((child, line.trim().parse().unwrap()))
}

fn main() -> io::Result<()> {
    match env::args().nth(1).as_deref() {
        Some("wait") => {
            println!("{}", SECRET.as_ptr() as usize);
            io::stdin().read_to_end(&mut Vec::new())?;
        }
        Some("spend") => {
            spend(Duration::from_millis(600));
            println!("{}", SECRET.as_ptr() as usize);
            io::stdin().read_to_end(&mut Vec::new())?;
        }
        _ => parent()?,
    }
    Ok(())
}

fn parent() -> io::Result<()> {
    let program = env::current_exe()?;
    let program_name = program
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_lowercase();
    let (mut child, secret) = start_child("wait")?;

    // The list of processes.
    let list = processes();
    println!("los dos primeros: {} {}", list[0].id, list[1].id);
    println!("{:?} {:?}", text(&list[0].name), text(&list[1].name));
    let found = list.iter().find(|p| p.id == child.id()).unwrap();
    println!(
        "hijo: {} {} {}",
        text(&found.name).to_lowercase() == program_name,
        found.parent == std::process::id(),
        found.threads >= 1
    );
    unsafe {
        let enumerate: unsafe extern "system" fn(*mut u32, u32, *mut u32) -> i32 =
            transmute(function("psapi.dll", "EnumProcesses"));
        let (mut ids, mut size) = (vec![0u32; 4096], 0);
        enumerate(ids.as_mut_ptr(), 4 * 4096, &mut size);
        ids.truncate(size as usize / 4);
        println!("en psapi: {}", ids.contains(&child.id()));
    }

    // Its threads.
    let list = snapshot(4, 0);
    let mut threads = 0;
    unsafe {
        let mut entry: ThreadEntry = zeroed();
        entry.size = size_of::<ThreadEntry>() as u32;
        let mut more = Thread32First(list, &mut entry);
        while more != 0 {
            threads += (entry.process == child.id()) as u32;
            more = Thread32Next(list, &mut entry);
        }
        CloseHandle(list);
    }
    println!("hilos: {}", threads >= 1);

    // Its modules.
    let list = snapshot(8, child.id());
    let mut modules = Vec::new();
    unsafe {
        let mut entry: ModuleEntry = zeroed();
        entry.size = size_of::<ModuleEntry>() as u32;
        let mut more = Module32FirstW(list, &mut entry);
        while more != 0 {
            let holds_text = (entry.base..entry.base + entry.base_size as usize).contains(&secret);
            modules.push((text(&entry.name).to_lowercase(), holds_text, entry.base));
            more = Module32NextW(list, &mut entry);
        }
        CloseHandle(list);
    }
    println!("primero: {} {}", modules[0].0 == program_name, modules[0].1);
    let has = |name: &str| modules.iter().any(|module| module.0 == name);
    println!(
        "ntdll {} kernel32 {}",
        has("ntdll.dll"),
        has("kernel32.dll")
    );

    // Its program and its memory.
    let process = unsafe { OpenProcess(QUERY_AND_READ | TERMINATE, 0, child.id()) };
    println!("abierto: {}", !process.is_null());
    unsafe {
        let mut path = [0; 600];
        let mut size = path.len() as u32;
        QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size);
        let expected = program.to_string_lossy().to_lowercase();
        println!(
            "ruta: {}",
            text(&path).to_lowercase() == expected && size as usize == expected.len()
        );
        println!(
            "no cabe: {} {}",
            QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut 3),
            GetLastError()
        );

        let name: unsafe extern "system" fn(Handle, usize, *mut u16, u32) -> u32 =
            transmute(function("psapi.dll", "GetModuleBaseNameW"));
        let mut buffer = [0; 100];
        name(process, 0, buffer.as_mut_ptr(), 100);
        println!("nombre: {}", text(&buffer).to_lowercase() == program_name);

        let (mut copy, mut read) = ([0; 24], 0);
        let done = ReadProcessMemory(process, secret, copy.as_mut_ptr(), 24, &mut read);
        println!("leído: {done} {read} {:?}", String::from_utf8_lossy(&copy));
        let done = ReadProcessMemory(process, 0x10, copy.as_mut_ptr(), 24, &mut read);
        println!("mala dirección: {done} {read} {}", GetLastError());

        let mut region = [0; 6];
        let size = VirtualQueryEx(process, secret, &mut region, 48);
        println!(
            "zona: {size} {} {:#x}",
            region[1] as usize == modules[0].2,
            region[5] as u32
        );

        let question: unsafe extern "system" fn(Handle, u32, *mut u64, u32, *mut u32) -> i32 =
            transmute(function("ntdll.dll", "NtQueryInformationProcess"));
        let (mut answer, mut size) = ([0u64; 300], 0);
        let status = question(process, 60, answer.as_mut_ptr(), 2400, &mut size);
        let units =
            std::slice::from_raw_parts(answer[1] as *const u16, (answer[0] & 0xFFFF) as usize / 2);
        println!(
            "órdenes: {status:#x} {}",
            text(units).ends_with(r#" wait "dos palabras""#)
        );
        let status = question(process, 60, answer.as_mut_ptr(), 4, &mut size);
        println!("no cabe: {status:#x} {}", size > 16);
    }

    // How much it consumes.
    let memory = |process| unsafe {
        let ask: unsafe extern "system" fn(Handle, *mut MemoryCounters, u32) -> i32 =
            transmute(function("psapi.dll", "GetProcessMemoryInfo"));
        let mut counters: MemoryCounters = zeroed();
        let size = size_of::<MemoryCounters>() as u32;
        assert!(ask(process, &mut counters, size) != 0 && counters.size == size);
        counters
    };
    let used = memory(process);
    println!(
        "memoria: {}",
        used.working_set > 0 && used.peak_working_set >= used.working_set
    );
    let before = memory(unsafe { GetCurrentProcess() }).private;
    let block = std::hint::black_box(vec![1u8; 20 << 20]);
    let after = memory(unsafe { GetCurrentProcess() }).private;
    println!("20 MB más: {}", after - before >= block.len());
    drop(block);

    let (mut busy, _) = start_child("spend")?;
    let spent = |id| unsafe {
        let process = OpenProcess(QUERY_AND_READ, 0, id);
        let [created, _, kernel, user] = times(process);
        CloseHandle(process);
        (created, (kernel + user) / 10_000)
    };
    let (idle_since, idle) = spent(child.id());
    let (busy_since, busy_time) = spent(busy.id());
    println!(
        "el que espera: {} ms",
        if idle < 200 {
            "pocos".into()
        } else {
            idle.to_string()
        }
    );
    println!(
        "el que gasta: {} ms",
        if busy_time >= 200 {
            "muchos".into()
        } else {
            busy_time.to_string()
        }
    );
    println!("orden: {}", idle_since < busy_since);
    busy.kill()?;
    busy.wait()?;

    let counters = || {
        let mut counters = [0; 6];
        assert!(unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut counters) } != 0);
        counters
    };
    let file = env::temp_dir().join("monitor.tmp");
    let before = counters();
    fs::write(&file, vec![7; 100_000])?;
    fs::read(&file)?;
    fs::remove_file(&file)?;
    let after = counters();
    println!(
        "leído y escrito: {} {}",
        after[3] - before[3] >= 100_000,
        after[4] - before[4] >= 100_000
    );

    // The whole system.
    let processor = || {
        let (mut idle, mut kernel, mut user) = (0, 0, 0);
        unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
        (idle, kernel, user)
    };
    let (idle, kernel, user) = processor();
    thread::sleep(Duration::from_millis(400));
    let (idle1, kernel1, user1) = processor();
    println!(
        "procesador: {} {}",
        idle1 > idle && kernel1 >= kernel && user1 >= user,
        kernel1 >= idle1
    );
    let mut status = [64u64, 0, 0, 0, 0, 0, 0, 0];
    unsafe { GlobalMemoryStatusEx(&mut status) };
    println!(
        "libre: {}",
        status[2] > 0 && status[2] < status[1] && status[0] >> 32 <= 100
    );
    performance()?;

    // Errores.
    for id in [0, 0xFFFF_FFF0] {
        let none = unsafe { OpenProcess(QUERY_AND_READ, 0, id) };
        println!("no existe: {} {}", none.is_null(), unsafe {
            GetLastError()
        });
    }
    let system = unsafe { OpenProcess(QUERY_AND_READ, 0, 4) };
    println!("System: {} {}", system.is_null(), unsafe { GetLastError() });
    unsafe {
        let list = snapshot(2, 0);
        let mut entry: ProcessEntry = zeroed();
        println!(
            "sin tamaño: {} {}",
            Process32FirstW(list, &mut entry),
            GetLastError()
        );
        CloseHandle(list);
    }

    // Terminarlo desde fuera.
    println!("terminado: {}", unsafe { TerminateProcess(process, 7) });
    println!("{:?}", child.wait()?.code());
    let exited = times(process)[1];
    println!("salida: {}", exited >= idle_since);
    unsafe { CloseHandle(process) };
    let id = child.id();
    drop(child);
    println!("sigue: {}", processes().iter().any(|p| p.id == id));
    io::stdout().flush()
}

/// The counters of `pdh.dll` and what other DLLs used by monitors say.
fn performance() -> io::Result<()> {
    unsafe {
        let open: unsafe extern "system" fn(usize, usize, *mut usize) -> u32 =
            transmute(function("pdh.dll", "PdhOpenQueryW"));
        let add: unsafe extern "system" fn(usize, *const u16, usize, *mut usize) -> u32 =
            transmute(function("pdh.dll", "PdhAddEnglishCounterW"));
        let collect: unsafe extern "system" fn(usize) -> u32 =
            transmute(function("pdh.dll", "PdhCollectQueryData"));
        let get: unsafe extern "system" fn(usize, u32, *mut u32, *mut [u64; 2]) -> u32 =
            transmute(function("pdh.dll", "PdhGetFormattedCounterValue"));
        let close: unsafe extern "system" fn(usize) -> u32 =
            transmute(function("pdh.dll", "PdhCloseQuery"));
        let (mut query, mut idle, mut none) = (0, 0, 0);
        println!("consulta: {:#x}", open(0, 0, &mut query));
        let wide = |path: &str| path.encode_utf16().chain([0]).collect::<Vec<_>>();
        let path = wide(r"\Processor(_Total)\% Idle Time");
        println!("contador: {:#x}", add(query, path.as_ptr(), 0, &mut idle));
        let path = wide(r"\Esto no existe\% Idle Time");
        println!("sin objeto: {:#x}", add(query, path.as_ptr(), 0, &mut none));
        let mut value = [0; 2];
        println!("primera: {:#x}", collect(query));
        println!(
            "un solo dato: {:#x}",
            get(idle, 0x200, ptr::null_mut(), &mut value)
        );
        thread::sleep(Duration::from_millis(400));
        collect(query);
        println!(
            "segunda: {:#x}",
            get(idle, 0x200, ptr::null_mut(), &mut value)
        );
        println!(
            "porcentaje: {}",
            (0.0..=100.0).contains(&f64::from_bits(value[1]))
        );
        println!("cerrada: {:#x}", close(query));

        let power: unsafe extern "system" fn(u32, usize, u32, *mut u32, u32) -> u32 =
            transmute(function("powrprof.dll", "CallNtPowerInformation"));
        let mut speeds = vec![0u32; 6 * 256];
        let status = power(11, 0, 0, speeds.as_mut_ptr(), 24 * 256);
        println!("velocidad: {status:#x} {}", speeds[1] > 0);

        let cards: unsafe extern "system" fn(*mut *mut u32) -> u32 =
            transmute(function("iphlpapi.dll", "GetIfTable2"));
        let free: unsafe extern "system" fn(*mut u32) =
            transmute(function("iphlpapi.dll", "FreeMibTable"));
        let mut table = ptr::null_mut();
        let status = cards(&mut table);
        // Type 24 is the card the machine uses to talk to itself.
        let kinds = (0..*table as usize).map(|i| *table.add((8 + 1352 * i + 1128) / 4));
        println!(
            "tarjetas: {status} {}",
            kinds.collect::<Vec<_>>().contains(&24)
        );
        free(table);
    }
    Ok(())
}
