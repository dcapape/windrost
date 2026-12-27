//! Parar hilos y procesos, y sus prioridades.

use crate::{
    CloseHandle, GetLastError, Handle, IDLE_CLASS, NORMAL_CLASS, check, child, finish, sleep,
};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::thread::{self, JoinHandle};

/// El principio de un `CONTEXT`, hasta donde va el programa.
#[repr(C, align(16))]
struct Context {
    home: [u64; 6],
    flags: u32,
    rest: [u8; 0x4D0 - 0x34],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn GetPriorityClass(process: Handle) -> u32;
    fn GetProcessTimes(
        process: Handle,
        created: *mut u64,
        exited: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
    fn GetThreadContext(thread: Handle, context: *mut Context) -> i32;
    fn GetThreadPriority(thread: Handle) -> i32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> Handle;
    fn ResumeThread(thread: Handle) -> u32;
    fn SetPriorityClass(process: Handle, class: u32) -> i32;
    fn SetThreadAffinityMask(thread: Handle, mask: usize) -> usize;
    fn SetThreadPriority(thread: Handle, priority: i32) -> i32;
    fn SuspendThread(thread: Handle) -> u32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtResumeProcess(process: Handle) -> i32;
    fn NtSuspendProcess(process: Handle) -> i32;
}

/// Un hilo que no para de contar.
struct Counter {
    thread: JoinHandle<()>,
    id: u32,
    count: Arc<AtomicU64>,
    done: Arc<AtomicBool>,
}

impl Counter {
    fn start() -> Self {
        let (count, done) = (
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let id = Arc::new(AtomicU64::new(0));
        let (counter, end, own) = (count.clone(), done.clone(), id.clone());
        let thread = thread::spawn(move || {
            // SAFETY: no tiene requisitos.
            own.store(unsafe { GetCurrentThreadId() } as u64, Relaxed);
            while !end.load(Relaxed) {
                counter.fetch_add(1, Relaxed);
            }
        });
        while id.load(Relaxed) == 0 {
            sleep(10);
        }
        let id = id.load(Relaxed) as u32;
        Self {
            thread,
            id,
            count,
            done,
        }
    }

    fn handle(&self) -> Handle {
        self.thread.as_raw_handle() as Handle
    }

    /// Cuánto cuenta en ese tiempo.
    fn advance(&self, ms: u64) -> u64 {
        let before = self.count.load(Relaxed);
        sleep(ms);
        self.count.load(Relaxed) - before
    }

    fn stop(self) {
        self.done.store(true, Relaxed);
        self.thread.join().unwrap();
    }
}

fn cpu_time(process: Handle) -> u64 {
    let mut times = [0; 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe { GetProcessTimes(process, created, exited, kernel, user) };
    times[2] + times[3]
}

fn suspend_threads() {
    const ALL: u32 = 0x1F_FFFF;
    let counter = Counter::start();
    // SAFETY: los identificadores son válidos hasta que se cierran.
    unsafe {
        let opened = OpenThread(ALL, 0, counter.id);
        check("abrir un hilo", opened != 0);
        println!(
            "parar: {} {}",
            SuspendThread(opened),
            SuspendThread(counter.handle())
        );
        sleep(50);
        check("hilo parado", counter.advance(200) == 0);

        let mut context: Context = std::mem::zeroed();
        context.flags = 0x10_000F;
        let read = GetThreadContext(opened, &mut context);
        // RIP está en 0xF8, y RSP, en 0x98.
        let word = |at: usize| {
            let at = at - 0x34;
            u64::from_le_bytes(context.rest[at..at + 8].try_into().unwrap())
        };
        let (code, stack) = (word(0xF8), word(0x98));
        let own = suspend_threads as fn() as usize as u64;
        check(
            "registros",
            read != 0 && code.abs_diff(own) < 1 << 24 && stack % 8 == 0,
        );

        println!("seguir: {}", ResumeThread(opened));
        check("sigue parado", counter.advance(100) == 0);
        println!("seguir: {}", ResumeThread(opened));
        check("vuelve a contar", counter.advance(200) > 0);
        println!("de más: {}", ResumeThread(opened));

        // Uno que espera dentro del núcleo.
        let sleeper = thread::spawn(|| sleep(100));
        let handle = sleeper.as_raw_handle() as Handle;
        sleep(30);
        SuspendThread(handle);
        sleep(200);
        check("parado mientras espera", !sleeper.is_finished());
        ResumeThread(handle);
        sleeper.join().unwrap();

        CloseHandle(opened);
        println!(
            "hilo que no existe: {} {}",
            OpenThread(ALL, 0, 3),
            GetLastError()
        );
    }
    counter.stop();
}

fn suspend_process() {
    let busy = child("trabaja").spawn().unwrap();
    let process = busy.as_raw_handle() as Handle;
    let advance = |ms| {
        let before = cpu_time(process);
        sleep(ms);
        cpu_time(process) - before
    };
    sleep(300);
    // SAFETY: el identificador es válido.
    unsafe {
        println!("parar un programa: {:#x}", NtSuspendProcess(process));
        sleep(50);
        check("programa parado", advance(300) == 0);
        println!("seguir con él: {:#x}", NtResumeProcess(process));
    }
    check("programa en marcha", advance(300) > 0);
    finish(busy);

    // También se puede terminar uno parado.
    let busy = child("trabaja").spawn().unwrap();
    // SAFETY: igual que arriba.
    unsafe { NtSuspendProcess(busy.as_raw_handle() as Handle) };
    finish(busy);
    println!("programa parado y terminado");
}

fn priorities() {
    const CURRENT: Handle = usize::MAX;
    let class = |process| {
        // SAFETY: el identificador es válido.
        unsafe { GetPriorityClass(process) }
    };
    // SAFETY: igual que arriba.
    unsafe {
        println!("clase propia: {:#x}", class(CURRENT));
        println!(
            "clase mala: {} {}",
            SetPriorityClass(CURRENT, 7),
            GetLastError()
        );
    }
    let idle = child("trabaja").creation_flags(IDLE_CLASS).spawn().unwrap();
    let process = idle.as_raw_handle() as Handle;
    println!("clase de otro: {:#x}", class(process));
    // SAFETY: igual que arriba.
    unsafe { SetPriorityClass(process, NORMAL_CLASS) };
    println!("cambiada: {:#x}", class(process));
    finish(idle);

    // Dos hilos en el mismo procesador: el de menos prioridad solo tiene las sobras.
    let (high, low) = (Counter::start(), Counter::start());
    // SAFETY: igual que arriba.
    unsafe {
        for counter in [&high, &low] {
            SetThreadAffinityMask(counter.handle(), 1);
        }
        sleep(100);
        let before = [&high, &low].map(|counter| counter.count.load(Relaxed));
        sleep(1000);
        let after = [&high, &low].map(|counter| counter.count.load(Relaxed));
        let (first, second) = (after[0] - before[0], after[1] - before[1]);
        check(
            "iguales, se turnan",
            first / 3 < second && second / 3 < first,
        );

        SetThreadPriority(low.handle(), -2);
        println!("prioridad: {}", GetThreadPriority(low.handle()));
        println!("prioridad mala: {}", SetThreadPriority(low.handle(), 9));
        let before = [&high, &low].map(|counter| counter.count.load(Relaxed));
        sleep(4000);
        let after = [&high, &low].map(|counter| counter.count.load(Relaxed));
        let (first, second) = (after[0] - before[0], after[1] - before[1]);
        check("uno por encima del otro", second < first / 10);
        check("pero el otro no se queda sin nada", second > 0);
        for priority in [15, -15, 0] {
            SetThreadPriority(low.handle(), priority);
            print!("{} ", GetThreadPriority(low.handle()));
        }
        println!();
    }
    high.stop();
    low.stop();
}

pub fn run() {
    suspend_threads();
    suspend_process();
    priorities();
}
