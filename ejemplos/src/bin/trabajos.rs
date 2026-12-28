//! Jobs (`CreateJobObject`): limits, notifications, jobs inside others and accounting. It runs
//! itself as a child program, and can be compared with Windows.

use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

type Handle = u64;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Basic {
    process_time: i64,
    job_time: i64,
    flags: u32,
    minimum: usize,
    maximum: usize,
    active: u32,
    affinity: usize,
    priority: u32,
    scheduling: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Extended {
    basic: Basic,
    io: [u64; 6],
    process_memory: usize,
    job_memory: usize,
    peak_process: usize,
    peak_job: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Accounting {
    user: i64,
    kernel: i64,
    period_user: i64,
    period_kernel: i64,
    faults: u32,
    total: u32,
    active: u32,
    terminated: u32,
    io: [u64; 6],
}

#[repr(C)]
struct List {
    assigned: u32,
    listed: u32,
    processes: [usize; 8],
}

#[repr(C)]
struct Port {
    key: u64,
    port: Handle,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateIoCompletionPort(file: u64, port: Handle, key: u64, threads: u32) -> Handle;
    fn CreateJobObjectW(security: u64, name: *const u16) -> Handle;
    fn GetCurrentProcess() -> Handle;
    fn GetLastError() -> u32;
    fn GetPriorityClass(process: Handle) -> u32;
    fn GetProcessAffinityMask(process: Handle, own: *mut usize, system: *mut usize) -> i32;
    fn GetQueuedCompletionStatus(
        port: Handle,
        bytes: *mut u32,
        key: *mut u64,
        overlapped: *mut u64,
        wait: u32,
    ) -> i32;
    fn IsProcessInJob(process: Handle, job: Handle, result: *mut i32) -> i32;
    fn OpenJobObjectW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn QueryInformationJobObject(
        job: Handle,
        class: u32,
        target: *mut u8,
        size: u32,
        written: *mut u32,
    ) -> i32;
    fn SetInformationJobObject(job: Handle, class: u32, source: *const u8, size: u32) -> i32;
    fn SetPriorityClass(process: Handle, class: u32) -> i32;
    fn TerminateJobObject(job: Handle, code: u32) -> i32;
    fn VirtualAlloc(at: u64, size: usize, kind: u32, protection: u32) -> u64;
    fn WaitForSingleObject(handle: Handle, wait: u32) -> u32;
}

const BASIC_LIMIT: u32 = 2;
const EXTENDED_LIMIT: u32 = 9;
const BREAKAWAY: u32 = 0x0100_0000;

/// Fine, or why not.
fn outcome(result: i32) -> String {
    match result {
        0 => format!("error {}", unsafe { GetLastError() }),
        _ => "bien".into(),
    }
}

struct Job(Handle);

impl Job {
    fn new() -> Self {
        let job = unsafe { CreateJobObjectW(0, null()) };
        assert_ne!(job, 0);
        Self(job)
    }

    fn set<T>(&self, class: u32, value: &T) -> String {
        let size = size_of::<T>() as u32;
        outcome(unsafe { SetInformationJobObject(self.0, class, (&raw const *value).cast(), size) })
    }

    fn get<T>(&self, class: u32) -> Option<T> {
        let mut value = std::mem::MaybeUninit::<T>::zeroed();
        let size = size_of::<T>() as u32;
        let target = value.as_mut_ptr().cast();
        unsafe {
            let result = QueryInformationJobObject(self.0, class, target, size, null_mut());
            (result != 0).then(|| value.assume_init())
        }
    }

    fn limit(&self, flags: u32, change: impl Fn(&mut Extended)) -> String {
        let mut limits = Extended::default();
        limits.basic.flags = flags;
        change(&mut limits);
        self.set(EXTENDED_LIMIT, &limits)
    }

    fn add(&self, child: &Child) -> String {
        outcome(unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle() as u64) })
    }

    fn has(&self, child: &Child) -> bool {
        is_inside(child.as_raw_handle() as u64, self.0)
    }

    /// Those it has had, those it has and those that have ended for exceeding a limit.
    fn counts(&self) -> (u32, u32, u32) {
        let all: Accounting = self.get(8).unwrap();
        (all.total, all.active, all.terminated)
    }

    fn port(&self) -> Handle {
        unsafe {
            let port = CreateIoCompletionPort(u64::MAX, 0, 0, 1);
            println!("puerto: {}", self.set(7, &Port { key: 77, port }));
            port
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn is_inside(process: Handle, job: Handle) -> bool {
    let mut result = 0;
    unsafe { IsProcessInJob(process, job, &mut result) };
    result != 0
}

fn own(arguments: &[&str]) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(arguments).stdin(Stdio::piped());
    command
}

/// One that waits for its input to be closed.
fn waiting() -> Child {
    own(&["wait"]).stdout(Stdio::null()).spawn().unwrap()
}

fn code(mut child: Child) -> String {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return format!("{:#x}", status.code().unwrap());
        }
        if start.elapsed() > Duration::from_secs(20) {
            child.kill().unwrap();
            return "no acaba".into();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The notifications there are, and whether they are from any of those processes.
fn messages(port: Handle, children: &[u32]) {
    loop {
        let (mut message, mut key, mut value) = (0, 0, 0);
        let got =
            unsafe { GetQueuedCompletionStatus(port, &mut message, &mut key, &mut value, 500) };
        if got == 0 {
            return;
        }
        let who = children.iter().position(|id| *id as u64 == value);
        println!("  aviso {message} clave {key} de {who:?}");
    }
}

fn basics() {
    println!("--- lo básico");
    let job = Job::new();
    println!("{:?}", job.counts());
    let mut child = waiting();
    println!("dentro: {} {}", job.has(&child), job.add(&child));
    println!(
        "dentro: {} {}",
        job.has(&child),
        is_inside(child.as_raw_handle() as u64, 0)
    );
    println!("otra vez: {}", job.add(&child));
    let list: List = job.get(3).unwrap();
    println!(
        "lista: {} {} {}",
        list.assigned,
        list.listed,
        list.processes[0] == child.id() as usize
    );
    let small: Option<[u64; 1]> = job.get(3);
    println!("no cabe: {} {}", small.is_none(), unsafe { GetLastError() });
    println!("{:?}", job.counts());
    println!(
        "acabar: {}",
        outcome(unsafe { TerminateJobObject(job.0, 33) })
    );
    println!("{}", code(child));
    println!("{:?}", job.counts());
    child = waiting();
    drop(child.stdin.take());
    println!("{}", code(child));
    let ended = waiting();
    let _ = job.add(&ended);
    println!("vacío: {}", unsafe { WaitForSingleObject(job.0, 0) });
    drop(job);
    let mut ended = ended;
    drop(ended.stdin.take());
    println!("sin el trabajo sigue: {}", code(ended));

    let job = Job::new();
    println!("clase rara: {}", job.set(99, &0u32));
    println!("tamaño raro: {}", job.set(BASIC_LIMIT, &0u32));
    println!("límite raro: {}", job.limit(0x8000_0000, |_| {}));
    println!(
        "no es un trabajo: {}",
        outcome(unsafe { TerminateJobObject(GetCurrentProcess(), 1) })
    );
}

fn closing() {
    const KILL_ON_CLOSE: u32 = 0x2000;
    println!("--- al cerrarlo");
    let name: Vec<u16> = "mi-os trabajo de prueba\0".encode_utf16().collect();
    unsafe {
        let job = Job(CreateJobObjectW(0, name.as_ptr()));
        println!("{}", job.limit(KILL_ON_CLOSE, |_| {}));
        let child = waiting();
        println!("{}", job.add(&child));
        const ALL: u32 = 0x1F_001F;
        let other = Job(OpenJobObjectW(ALL, 0, name.as_ptr()));
        println!("abierto: {} {}", other.0 != 0, other.has(&child));
        let again = Job(CreateJobObjectW(0, name.as_ptr()));
        println!("ya existe: {} {}", GetLastError(), again.has(&child));
        drop(again);
        drop(job);
        std::thread::sleep(Duration::from_millis(200));
        println!("queda otro: {:?}", other.counts());
        drop(other);
        println!("{}", code(child));
        println!(
            "ya no está: {} {}",
            OpenJobObjectW(ALL, 0, name.as_ptr()),
            GetLastError()
        );
    }
}

fn notices() {
    const ACTIVE: u32 = 8;
    println!("--- avisos");
    let job = Job::new();
    let first = waiting();
    println!("{}", job.add(&first));
    let port = job.port();
    let ids = [first.id()];
    messages(port, &ids);
    println!("{}", job.limit(ACTIVE, |limits| limits.basic.active = 2));
    let mut second = waiting();
    let third = waiting();
    let ids = [first.id(), second.id(), third.id()];
    println!("{} {}", job.add(&second), job.add(&third));
    println!("{}", code(third));
    messages(port, &ids);
    drop(second.stdin.take());
    println!("{}", code(second));
    messages(port, &ids);
    println!("{:?}", job.counts());
    unsafe { TerminateJobObject(job.0, 5) };
    println!("{}", code(first));
    messages(port, &ids);

    // A failure, and a child of a child.
    let crash = own(&["fail"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    println!("{}", job.add(&crash));
    let ids = [crash.id()];
    let mut crash = crash;
    drop(crash.stdin.take());
    println!("{}", code(crash));
    messages(port, &ids);
    let mut parent = own(&["open", "0"]).spawn().unwrap();
    println!("{}", job.limit(ACTIVE, |limits| limits.basic.active = 1));
    println!("{}", job.add(&parent));
    let ids = [parent.id()];
    drop(parent.stdin.take());
    println!("{}", code(parent));
    messages(port, &ids);
}

fn limits() {
    const PROCESS_TIME: u32 = 2;
    const JOB_TIME: u32 = 4;
    const AFFINITY: u32 = 0x10;
    const PRIORITY: u32 = 0x20;
    const PROCESS_MEMORY: u32 = 0x100;
    const JOB_MEMORY: u32 = 0x200;
    println!("--- límites");
    let job = Job::new();
    println!(
        "{}",
        job.limit(AFFINITY | PRIORITY, |limits| {
            limits.basic.affinity = 1;
            limits.basic.priority = 0x4000;
        })
    );
    let child = waiting();
    println!("{}", job.add(&child));
    unsafe {
        let handle = child.as_raw_handle() as u64;
        let (mut own, mut system) = (0, 0);
        GetProcessAffinityMask(handle, &mut own, &mut system);
        println!("{own} {:#x}", GetPriorityClass(handle));
        println!("cambiarla: {}", outcome(SetPriorityClass(handle, 0x20)));
        println!("{:#x}", GetPriorityClass(handle));
        TerminateJobObject(job.0, 1);
    }
    code(child);
    let read: Extended = job.get(EXTENDED_LIMIT).unwrap();
    println!(
        "{:#x} {} {:#x}",
        read.basic.flags, read.basic.affinity, read.basic.priority
    );
    println!(
        "clase mala: {}",
        job.limit(PRIORITY, |limits| limits.basic.priority = 3)
    );
    println!("ninguna CPU: {}", job.limit(AFFINITY, |_| {}));

    for (flag, all) in [(PROCESS_MEMORY, false), (JOB_MEMORY, true)] {
        let job = Job::new();
        let port = job.port();
        let set = |limits: &mut Extended| match all {
            true => limits.job_memory = 64 << 20,
            false => limits.process_memory = 64 << 20,
        };
        println!("{}", job.limit(flag, set));
        let mut child = own(&["memory"]).spawn().unwrap();
        println!("{}", job.add(&child));
        let ids = [child.id()];
        drop(child.stdin.take());
        println!("{}", code(child));
        messages(port, &ids);
        let read: Extended = job.get(EXTENDED_LIMIT).unwrap();
        println!(
            "{:#x} {}",
            read.basic.flags,
            read.process_memory + read.job_memory
        );
        println!(
            "máximos: {} {}",
            read.peak_process >> 24 >= 3,
            read.peak_job >> 24 >= 3
        );
    }

    for flag in [PROCESS_TIME, JOB_TIME] {
        let job = Job::new();
        let port = job.port();
        let set = |limits: &mut Extended| {
            limits.basic.process_time = 3_000_000;
            limits.basic.job_time = 3_000_000;
        };
        println!("{}", job.limit(flag, set));
        let child = own(&["spend"]).spawn().unwrap();
        println!("{}", job.add(&child));
        let ids = [child.id()];
        println!("{}", code(child));
        messages(port, &ids);
        let all: Accounting = job.get(8).unwrap();
        println!("{} {:?}", all.user >= 2_000_000, job.counts());
        println!("activo: {}", unsafe { WaitForSingleObject(job.0, 0) });
    }

    // A quarter of a CPU.
    let job = Job::new();
    let cores = std::thread::available_parallelism().unwrap().get() as u32;
    println!("{}", job.set(15, &[5u32, 10_000 / cores / 4]));
    let child = own(&["spend"]).spawn().unwrap();
    println!("{}", job.add(&child));
    std::thread::sleep(Duration::from_secs(1));
    let before: Accounting = job.get(8).unwrap();
    std::thread::sleep(Duration::from_secs(4));
    let after: Accounting = job.get(8).unwrap();
    let used = (after.user + after.kernel - before.user - before.kernel) as f64 / 4e7;
    println!("frenado: {}", (0.12..0.38).contains(&used));
    if !(0.12..0.38).contains(&used) {
        eprintln!("ha gastado {used}");
    }
    unsafe { TerminateJobObject(job.0, 1) };
    code(child);
}

fn nested() {
    const BREAKAWAY_OK: u32 = 0x800;
    const SILENT_BREAKAWAY: u32 = 0x1000;
    println!("--- unos dentro de otros");
    let (outer, inner, stranger) = (Job::new(), Job::new(), Job::new());
    let (one, two) = (waiting(), waiting());
    println!("{} {}", outer.add(&one), inner.add(&one));
    println!("{} {}", outer.has(&one), inner.has(&one));
    // The inner one already has the outer one.
    println!(
        "{} {} {}",
        inner.add(&two),
        outer.has(&two),
        inner.has(&two)
    );
    println!("otro ajeno: {} {}", stranger.add(&one), stranger.has(&one));
    println!(
        "{:?} {:?} {:?}",
        outer.counts(),
        inner.counts(),
        stranger.counts()
    );
    let three = waiting();
    let used = Job::new();
    println!("{}", used.add(&three));
    println!("con uno que ya tiene otros: {}", used.add(&two));
    unsafe { TerminateJobObject(outer.0, 9) };
    println!("{} {} ", code(one), code(two));
    println!("{:?} {:?}", outer.counts(), inner.counts());
    unsafe { TerminateJobObject(used.0, 1) };
    code(three);

    for flags in [0, BREAKAWAY_OK, SILENT_BREAKAWAY] {
        for leave in ["0", "1"] {
            let job = Job::new();
            let _ = job.limit(flags, |_| {});
            let mut child = own(&["open", leave]).spawn().unwrap();
            println!("con {flags:#x} y {leave}: {}", job.add(&child));
            drop(child.stdin.take());
            println!("{} {:?}", code(child), job.counts());
        }
    }
}

fn wait_for_input() {
    let _ = std::io::stdin().read_line(&mut String::new());
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match &arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {
            basics();
            closing();
            notices();
            limits();
            nested();
        }
        ["wait"] => {
            wait_for_input();
            std::process::exit(7);
        }
        ["spend"] => {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(10) {
                // In between, calculations: looking at the time does not count as program time.
                (0..10_000_000_u32).for_each(|one| _ = std::hint::black_box(one));
            }
        }
        ["fail"] => {
            wait_for_input();
            // As if it had touched memory that is not its own.
            std::process::exit(0xC000_0005_u32 as i32);
        }
        ["memory"] => {
            wait_for_input();
            let mut count = 0;
            unsafe {
                while VirtualAlloc(0, 8 << 20, 0x3000, 4) != 0 {
                    count += 1;
                }
                println!("  caben {count}: error {}", GetLastError());
            }
        }
        ["open", leave] => {
            wait_for_input();
            let flags = if *leave == "1" { BREAKAWAY } else { 0 };
            match own(&["wait"]).creation_flags(flags).spawn() {
                Ok(mut child) => {
                    drop(child.stdin.take());
                    println!("  {}", code(child));
                }
                Err(error) => println!("  sin hijo: {:?}", error.raw_os_error()),
            }
        }
        _ => println!("Uso: trabajos.exe"),
    }
}
