//! Threads, synchronization, thread-local storage and structured exceptions. As with `pruebas.exe`,
//! the result must be the same on Windows and on windrost.

#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::cell::UnsafeCell;
use core::ptr;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering::SeqCst};
use programas::{GetLastError, say, show, show_valid, w};

programas::comun::crt!();

const INFINITE: u32 = u32::MAX;
const SUSPENDED: u32 = 4;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn AcquireSRWLockExclusive(lock: *mut u64);
    fn AcquireSRWLockShared(lock: *mut u64);
    fn AddVectoredExceptionHandler(first: u32, handler: Handler) -> u64;
    fn ConvertFiberToThread() -> i32;
    fn ConvertThreadToFiberEx(data: u64, flags: u32) -> u64;
    fn CreateFiberEx(commit: usize, reserve: usize, flags: u32, f: FiberStart, data: u64) -> u64;
    fn DeleteFiber(fiber: u64);
    fn IsThreadAFiber() -> i32;
    fn SwitchToFiber(fiber: u64);
    fn CloseHandle(handle: u64) -> i32;
    fn CreateEventW(security: u64, manual: i32, signaled: i32, name: *const u16) -> u64;
    fn CreateMutexW(security: u64, owned: i32, name: *const u16) -> u64;
    fn CreateSemaphoreW(security: u64, count: i32, maximum: i32, name: *const u16) -> u64;
    fn CreateThread(sec: u64, stack: usize, f: Start, arg: u64, flags: u32, id: *mut u32) -> u64;
    fn DeleteCriticalSection(section: *mut Section);
    fn DuplicateHandle(p: u64, s: u64, t: u64, new: *mut u64, a: u32, i: i32, o: u32) -> i32;
    fn EnterCriticalSection(section: *mut Section);
    fn ExitThread(code: u32) -> !;
    fn FlsAlloc(callback: extern "system" fn(u64)) -> u32;
    fn FlsFree(index: u32) -> i32;
    fn FlsGetValue(index: u32) -> u64;
    fn FlsSetValue(index: u32, value: u64) -> i32;
    fn GetCurrentProcess() -> u64;
    fn GetCurrentThreadId() -> u32;
    fn GetExitCodeThread(thread: u64, code: *mut u32) -> i32;
    fn GetTickCount64() -> u64;
    fn InitOnceExecuteOnce(once: *mut u64, f: Once, arg: u64, context: *mut u64) -> i32;
    fn InitializeCriticalSection(section: *mut Section);
    fn LeaveCriticalSection(section: *mut Section);
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> u64;
    fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const u64);
    fn ReleaseMutex(mutex: u64) -> i32;
    fn ReleaseSRWLockExclusive(lock: *mut u64);
    fn ReleaseSRWLockShared(lock: *mut u64);
    fn ReleaseSemaphore(semaphore: u64, count: i32, before: *mut i32) -> i32;
    fn RemoveVectoredExceptionHandler(handler: u64) -> u32;
    fn ResetEvent(event: u64) -> i32;
    fn ResumeThread(thread: u64) -> u32;
    fn SetErrorMode(mode: u32) -> u32;
    fn SetEvent(event: u64) -> i32;
    fn SetUnhandledExceptionFilter(filter: Option<Handler>) -> u64;
    fn Sleep(ms: u32);
    fn SleepConditionVariableCS(variable: *mut u64, section: *mut Section, ms: u32) -> i32;
    fn SleepConditionVariableSRW(variable: *mut u64, lock: *mut u64, ms: u32, f: u32) -> i32;
    fn TlsAlloc() -> u32;
    fn TlsFree(index: u32) -> i32;
    fn TlsGetValue(index: u32) -> u64;
    fn TlsSetValue(index: u32, value: u64) -> i32;
    fn TryEnterCriticalSection(section: *mut Section) -> i32;
    fn VirtualAlloc(address: u64, size: u64, kind: u32, protection: u32) -> u64;
    fn VirtualFree(address: u64, size: u64, kind: u32) -> i32;
    fn VirtualProtect(address: u64, size: u64, protection: u32, old: *mut u32) -> i32;
    fn WaitForMultipleObjects(count: u32, objects: *const u64, all: i32, ms: u32) -> u32;
    fn WaitForSingleObject(object: u64, ms: u32) -> u32;
    fn WakeAllConditionVariable(variable: *mut u64);
    fn WakeConditionVariable(variable: *mut u64);
}

type Start = extern "system" fn(u64) -> u32;
type FiberStart = extern "system" fn(u64);
type Once = extern "system" fn(*mut u64, u64, *mut u64) -> i32;
type Handler = extern "system" fn(*mut Pointers) -> i32;

#[repr(C)]
struct Pointers {
    record: *mut Record,
    context: *mut u8,
}

#[repr(C)]
struct Record {
    code: u32,
    flags: u32,
    next: u64,
    address: u64,
    count: u32,
    arguments: [u64; 15],
}

/// Position of RIP in `CONTEXT`.
const RIP: usize = 0xF8;

/// Data that the threads share with their own locks.
struct Shared<T>(UnsafeCell<T>);

// SAFETY: each test takes care not to use them at the same time.
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }

    fn get(&self) -> *mut T {
        self.0.get()
    }
}

#[repr(C, align(8))]
struct Section([u8; 40]);

static SECTION: Shared<Section> = Shared::new(Section([0; 40]));
static LOCK: Shared<u64> = Shared::new(0);
static VARIABLE: Shared<u64> = Shared::new(0);
static OTHER: Shared<u64> = Shared::new(0);
static COUNTER: Shared<u64> = Shared::new(0);
static ATOMIC: AtomicU64 = AtomicU64::new(0);
static OBJECT: AtomicU64 = AtomicU64::new(0);

unsafe fn spawn(function: Start, argument: u64) -> u64 {
    unsafe { CreateThread(0, 0, function, argument, 0, ptr::null_mut()) }
}

/// Waits for the threads to end and returns their codes.
unsafe fn join<const N: usize>(threads: [u64; N]) -> [u32; N] {
    unsafe {
        let waited = WaitForMultipleObjects(N as u32, threads.as_ptr(), 1, 20_000);
        assert!(waited == 0);
        threads.map(|thread| {
            let mut code = 0;
            GetExitCodeThread(thread, &mut code);
            CloseHandle(thread);
            code
        })
    }
}

extern "system" fn double(value: u64) -> u32 {
    value as u32 * 2
}

extern "system" fn exits(value: u64) -> u32 {
    // SAFETY: it has no requirements.
    unsafe { ExitThread(value as u32 + 1) }
}

extern "system" fn aligned(_: u64) -> u32 {
    let rsp: u64;
    // SAFETY: it only reads a register.
    unsafe { asm!("mov {}, rsp", out(reg) rsp) };
    (rsp % 16) as u32
}

unsafe fn threads() {
    unsafe {
        say!("-- Hilos");
        let started = [1, 2, 3, 4].map(|i| spawn(double, i));
        say!("códigos: {:?}", join(started));
        say!("ExitThread: {:?}", join([spawn(exits, 6)]));
        say!("pila alineada: {:?}", join([spawn(aligned, 0)]));
        let mut id = 0;
        let thread = CreateThread(0, 0, double, 21, SUSPENDED, &mut id);
        say!("otro número: {}", id != 0 && id != GetCurrentThreadId());
        show!("parado", WaitForSingleObject(thread, 30));
        let mut code = 0;
        GetExitCodeThread(thread, &mut code);
        say!("sigue vivo: {code}");
        show!("arrancar", ResumeThread(thread));
        show!("esperar", WaitForSingleObject(thread, INFINITE));
        show!("esperar otra vez", WaitForSingleObject(thread, INFINITE));
        GetExitCodeThread(thread, &mut code);
        say!("código: {code}");
        show!("arrancar acabado", ResumeThread(thread));
        CloseHandle(thread);
        show!("esperar cerrado", WaitForSingleObject(thread, 0));
        // Many threads, one after another, so that their stacks are reused.
        let total: u32 = (0..60)
            .map(|i| {
                join([spawn(double, i), spawn(double, 1)])
                    .iter()
                    .sum::<u32>()
            })
            .sum();
        say!("muchos: {total}");
    }
}

extern "system" fn wait_object(value: u64) -> u32 {
    // SAFETY: the handle is valid while the test lasts.
    unsafe { WaitForSingleObject(OBJECT.load(SeqCst), value as u32) }
}

extern "system" fn abandon(mutex: u64) -> u32 {
    // SAFETY: the handle is valid while the test lasts.
    unsafe { WaitForSingleObject(mutex, INFINITE) }
}

extern "system" fn release(mutex: u64) -> u32 {
    // SAFETY: same as above.
    unsafe {
        let released = ReleaseMutex(mutex);
        released as u32 * 1000 + GetLastError()
    }
}

unsafe fn objects() {
    unsafe {
        say!("-- Sucesos, exclusión mutua y semáforos");
        let none = ptr::null();
        let event = CreateEventW(0, 0, 0, none);
        show!("sin señal", WaitForSingleObject(event, 0));
        show!("señalar", SetEvent(event));
        show!("automático", WaitForSingleObject(event, 0));
        show!("se apaga solo", WaitForSingleObject(event, 0));
        let manual = CreateEventW(0, 1, 1, none);
        show!("manual", WaitForSingleObject(manual, 0));
        show!("sigue", WaitForSingleObject(manual, 0));
        let both = [event, manual];
        show!("cualquiera", WaitForMultipleObjects(2, both.as_ptr(), 0, 0));
        show!("todos", WaitForMultipleObjects(2, both.as_ptr(), 1, 20));
        SetEvent(event);
        show!("todos", WaitForMultipleObjects(2, both.as_ptr(), 1, 20));
        show!("apagar", ResetEvent(manual));
        show!("apagado", WaitForSingleObject(manual, 0));
        let start = GetTickCount64();
        WaitForSingleObject(manual, 80);
        say!(
            "plazo: {}",
            (60..5000).contains(&(GetTickCount64() - start))
        );

        OBJECT.store(event, SeqCst);
        let waiting = [0; 3].map(|_| spawn(wait_object, 20_000));
        for _ in 0..3 {
            SetEvent(event);
            Sleep(30);
        }
        say!("uno cada vez: {:?}", join(waiting));
        OBJECT.store(manual, SeqCst);
        let waiting = [0; 3].map(|_| spawn(wait_object, 20_000));
        SetEvent(manual);
        say!("todos a la vez: {:?}", join(waiting));

        let mutex = CreateMutexW(0, 1, none);
        show!("propio", WaitForSingleObject(mutex, 0));
        OBJECT.store(mutex, SeqCst);
        say!("ajeno: {:?}", join([spawn(wait_object, 20)]));
        say!("soltarlo sin tenerlo: {:?}", join([spawn(release, mutex)]));
        show!("soltar", ReleaseMutex(mutex));
        show!("soltar", ReleaseMutex(mutex));
        show!("soltar de más", ReleaseMutex(mutex));
        say!("abandonarlo: {:?}", join([spawn(abandon, mutex)]));
        show!("abandonado", WaitForSingleObject(mutex, 1000));
        show!("soltar", ReleaseMutex(mutex));

        let semaphore = CreateSemaphoreW(0, 1, 3, none);
        show!("semáforo", WaitForSingleObject(semaphore, 0));
        show!("vacío", WaitForSingleObject(semaphore, 0));
        let mut before = 9;
        show!("dar 2", ReleaseSemaphore(semaphore, 2, &mut before));
        show!("dar 2 más", ReleaseSemaphore(semaphore, 2, &mut before));
        say!("había {before}");
        show_valid!("mal hecho", CreateSemaphoreW(0, 4, 3, none));

        let name = w("Local\\mi-os-prueba");
        let first = show_valid!("con nombre", CreateEventW(0, 1, 0, name.ptr()));
        let second = show_valid!("el mismo", CreateEventW(0, 1, 0, name.ptr()));
        SetEvent(second);
        show!("señal compartida", WaitForSingleObject(first, 0));
        show_valid!("de otra clase", CreateMutexW(0, 0, name.ptr()));
        let third = show_valid!("abrir", OpenEventW(0x1F_0003, 0, name.ptr()));
        for handle in [first, second, third] {
            CloseHandle(handle);
        }
        show_valid!("ya no existe", OpenEventW(0x1F_0003, 0, name.ptr()));

        let mut copy = 0;
        let own = GetCurrentProcess();
        show!(
            "duplicar",
            DuplicateHandle(own, event, own, &mut copy, 0, 0, 2)
        );
        SetEvent(copy);
        show!("es el mismo", WaitForSingleObject(event, 0));
        show!("cerrar", CloseHandle(event));
        show!("la copia vale", SetEvent(copy));
        show!("no es un suceso", SetEvent(mutex));
        for handle in [copy, manual, mutex, semaphore] {
            CloseHandle(handle);
        }
    }
}

const ROUNDS: u64 = 20_000;

extern "system" fn with_section(_: u64) -> u32 {
    for _ in 0..ROUNDS {
        // SAFETY: the section protects the counter.
        unsafe {
            EnterCriticalSection(SECTION.get());
            EnterCriticalSection(SECTION.get());
            *COUNTER.get() += 1;
            LeaveCriticalSection(SECTION.get());
            LeaveCriticalSection(SECTION.get());
        }
    }
    0
}

extern "system" fn try_section(_: u64) -> u32 {
    // SAFETY: the section is initialized.
    unsafe { TryEnterCriticalSection(SECTION.get()) as u32 }
}

extern "system" fn with_lock(index: u64) -> u32 {
    let mut mismatches = 0;
    for round in 0..ROUNDS {
        // SAFETY: the lock protects the two variables.
        unsafe {
            if (round + index).is_multiple_of(4) {
                AcquireSRWLockExclusive(LOCK.get());
                *COUNTER.get() += 1;
                *OTHER.get() += 1;
                ReleaseSRWLockExclusive(LOCK.get());
            } else {
                AcquireSRWLockShared(LOCK.get());
                let equal = COUNTER.get().read_volatile() == OTHER.get().read_volatile();
                mismatches += !equal as u32;
                ReleaseSRWLockShared(LOCK.get());
            }
        }
    }
    mismatches
}

/// Passes numbers one by one through `COUNTER`; zero means it is empty.
extern "system" fn consume(_: u64) -> u32 {
    let mut total = 0;
    loop {
        // SAFETY: the lock protects the variable.
        let value = unsafe {
            AcquireSRWLockExclusive(LOCK.get());
            while *COUNTER.get() == 0 {
                SleepConditionVariableSRW(VARIABLE.get(), LOCK.get(), INFINITE, 0);
            }
            let value = core::mem::take(&mut *COUNTER.get());
            ReleaseSRWLockExclusive(LOCK.get());
            WakeAllConditionVariable(OTHER.get());
            value
        };
        if value == u64::MAX {
            return total;
        }
        total += value as u32;
    }
}

extern "system" fn once(_: *mut u64, argument: u64, context: *mut u64) -> i32 {
    ATOMIC.fetch_add(1, SeqCst);
    // SAFETY: `InitOnceExecuteOnce` passes a valid pointer.
    unsafe { *context = argument * 16 };
    1
}

unsafe fn locks() {
    unsafe {
        say!("-- Cerrojos");
        InitializeCriticalSection(SECTION.get());
        join([0; 4].map(|_| spawn(with_section, 0)));
        say!("sección crítica: {}", *COUNTER.get());
        EnterCriticalSection(SECTION.get());
        say!("propia: {}", TryEnterCriticalSection(SECTION.get()));
        say!("ajena: {:?}", join([spawn(try_section, 0)]));
        show!(
            "condición sin aviso",
            SleepConditionVariableCS(VARIABLE.get(), SECTION.get(), 30)
        );
        LeaveCriticalSection(SECTION.get());
        LeaveCriticalSection(SECTION.get());
        DeleteCriticalSection(SECTION.get());

        *COUNTER.get() = 0;
        let mismatches = join([0, 1, 2, 3].map(|i| spawn(with_lock, i)));
        say!("lectores y escritores: {mismatches:?} {}", *COUNTER.get());

        (*COUNTER.get(), *OTHER.get()) = (0, 0);
        let consumers = [0; 2].map(|_| spawn(consume, 0));
        for value in (1..=2000).chain([u64::MAX; 2]) {
            AcquireSRWLockExclusive(LOCK.get());
            while *COUNTER.get() != 0 {
                SleepConditionVariableSRW(OTHER.get(), LOCK.get(), INFINITE, 0);
            }
            *COUNTER.get() = value;
            ReleaseSRWLockExclusive(LOCK.get());
            WakeConditionVariable(VARIABLE.get());
        }
        say!("condiciones: {}", join(consumers).iter().sum::<u32>());

        let (mut state, mut context) = (0, 0);
        for argument in 1..4 {
            InitOnceExecuteOnce(&mut state, once, argument, &mut context);
            say!("una vez: {} {}", context, ATOMIC.load(SeqCst));
        }
    }
}

static INDEX: AtomicU32 = AtomicU32::new(0);

extern "system" fn uses_tls(value: u64) -> u32 {
    let index = INDEX.load(SeqCst);
    // SAFETY: it has no requirements.
    unsafe {
        let before = TlsGetValue(index);
        TlsSetValue(index, value);
        Sleep(20);
        (before * 1000 + TlsGetValue(index)) as u32
    }
}

extern "system" fn fls_callback(value: u64) {
    ATOMIC.fetch_add(value, SeqCst);
}

extern "system" fn uses_fls(value: u64) -> u32 {
    // SAFETY: it has no requirements.
    unsafe {
        FlsSetValue(INDEX.load(SeqCst), value);
        FlsGetValue(INDEX.load(SeqCst)) as u32
    }
}

unsafe fn storage() {
    unsafe {
        say!("-- Memoria por hilo");
        let index = TlsAlloc();
        INDEX.store(index, SeqCst);
        TlsSetValue(index, 77);
        say!(
            "cada uno la suya: {:?}",
            join([5, 6, 7].map(|i| spawn(uses_tls, i)))
        );
        show!("la de este", TlsGetValue(index));
        show!("liberar", TlsFree(index));
        show!("fuera de rango", TlsSetValue(5000, 1));
        // More than 64 use the additional table.
        let mut indices = [0; 200];
        for (i, slot) in indices.iter_mut().enumerate() {
            *slot = TlsAlloc();
            TlsSetValue(*slot, i as u64 + 1);
        }
        let sum: u64 = indices.iter().map(|&i| TlsGetValue(i)).sum();
        say!("doscientas: {sum}");
        INDEX.store(indices[150], SeqCst);
        say!("en otro hilo: {:?}", join([spawn(uses_tls, 9)]));
        for index in indices {
            TlsFree(index);
        }

        ATOMIC.store(0, SeqCst);
        let index = FlsAlloc(fls_callback);
        INDEX.store(index, SeqCst);
        FlsSetValue(index, 1000);
        say!("con aviso: {:?}", join([30, 4].map(|i| spawn(uses_fls, i))));
        say!("avisos: {}", ATOMIC.load(SeqCst));
        show!("liberar", FlsFree(index));
        say!("avisos: {}", ATOMIC.load(SeqCst));
    }
}

static MAIN: AtomicU64 = AtomicU64::new(0);

/// The running fiber and its data, as read by the macros in `winnt.h`.
fn fiber() -> (u64, u64) {
    let (fiber, data): (u64, u64);
    // SAFETY: it is only called from a fiber.
    unsafe {
        asm!("mov {0}, gs:[0x20]", "mov {1}, [{0}]", out(reg) fiber, out(reg) data);
    }
    (fiber, data)
}

/// Really uses up stack, so that it has to grow.
#[inline(never)]
fn deep(level: u64) -> u64 {
    let mut space = [level; 256];
    core::hint::black_box(&mut space);
    if level == 0 {
        return 0;
    }
    deep(level - 1) + space[level as usize]
}

extern "system" fn counts(data: u64) {
    let (mut total, mut round) = (0.5, 0);
    loop {
        round += 1;
        // SAFETY: the main fiber waits in `SwitchToFiber`.
        unsafe {
            let index = INDEX.load(SeqCst);
            let before = FlsGetValue(index);
            FlsSetValue(index, before + data);
            // A floating-point number that crosses the switch in a register that must be preserved.
            total += data as f64;
            let (rsp, low, high): (u64, u64, u64);
            asm!(
                "mov {}, rsp", "mov {}, gs:[0x10]", "mov {}, gs:[8]",
                out(reg) rsp, out(reg) low, out(reg) high
            );
            say!(
                "fibra {data}, vuelta {round}: {before} {total} {} {} {} {}",
                fiber().1,
                rsp % 16,
                (low..high).contains(&rsp),
                deep(200)
            );
            SwitchToFiber(MAIN.load(SeqCst));
        }
    }
}

extern "system" fn catches(_: u64) {
    // SAFETY: same as above.
    unsafe {
        say!("excepción en una fibra: {:#x}", guarded(raise, 0xE000_0001));
        SwitchToFiber(MAIN.load(SeqCst));
    }
}

extern "system" fn returns(_: u64) {}

/// A thread that switches to a fiber whose function returns: it ends with it.
extern "system" fn ends_in_fiber(_: u64) -> u32 {
    // SAFETY: it has no requirements.
    unsafe {
        ConvertThreadToFiberEx(0, 0);
        SwitchToFiber(CreateFiberEx(0, 0, 0, returns, 0));
    }
    99
}

unsafe fn fibers() {
    unsafe {
        say!("-- Fibras");
        show!("es una fibra", IsThreadAFiber());
        show!("no lo es", ConvertFiberToThread());
        ATOMIC.store(0, SeqCst);
        let index = FlsAlloc(fls_callback);
        INDEX.store(index, SeqCst);
        FlsSetValue(index, 1_000_000);
        let main = show_valid!("convertir", ConvertThreadToFiberEx(55, 1));
        show_valid!("otra vez", ConvertThreadToFiberEx(55, 1));
        MAIN.store(main, SeqCst);
        show!("es una fibra", IsThreadAFiber());
        say!("la principal: {} {}", fiber().0 == main, fiber().1);
        let all = [3, 4].map(|data| CreateFiberEx(0x1000, 0x10_0000, 1, counts, data));
        for _ in 0..3 {
            all.into_iter().for_each(|fiber| SwitchToFiber(fiber));
        }
        show!("la de la principal", FlsGetValue(index));
        say!("avisos: {}", ATOMIC.load(SeqCst));
        DeleteFiber(all[0]);
        say!("avisos: {}", ATOMIC.load(SeqCst));
        show!("liberar", FlsFree(index));
        say!("avisos: {}", ATOMIC.load(SeqCst));
        DeleteFiber(all[1]);
        let other = CreateFiberEx(0, 0, 0, catches, 0);
        SwitchToFiber(other);
        DeleteFiber(other);
        // Many at once: memory is given as it is used.
        let many = [0; 200].map(|_| CreateFiberEx(0, 0x20_0000, 0, returns, 0));
        say!("muchas: {}", many.iter().all(|&fiber| fiber != 0));
        many.into_iter().for_each(|fiber| DeleteFiber(fiber));
        show!("volver a hilo", ConvertFiberToThread());
        show!("es una fibra", IsThreadAFiber());
        say!("acaba en otra: {:?}", join([spawn(ends_in_fiber, 0)]));
    }
}

// Functions with `__try`, `__except` and `__finally`, written the way a C compiler generates them.
global_asm!(
    // u64 guarded(u64 (*f)(u64), u64 x): x protected with `filter`.
    ".globl guarded",
    ".seh_proc guarded",
    "guarded:",
    "push rbx",
    ".seh_pushreg rbx",
    "sub rsp, 32",
    ".seh_stackalloc 32",
    ".seh_endprologue",
    "mov rbx, rdx",
    "mov rax, rcx",
    "mov rcx, rdx",
    "guarded_try:",
    "call rax",
    "nop",
    "guarded_end:",
    "jmp 5f",
    // After the exception, RAX holds its code, and RBX must remain as it was.
    "guarded_except:",
    "mov eax, eax",
    "shl rbx, 32",
    "or rax, rbx",
    "5:",
    "add rsp, 32",
    "pop rbx",
    "ret",
    ".seh_handler __C_specific_handler, @except",
    ".seh_handlerdata",
    ".long 1",
    ".rva guarded_try, guarded_end, filter, guarded_except",
    ".text",
    ".seh_endproc",
    // u64 with_finally(u64 (*f)(u64), u64 x): on exit it calls `finally`.
    ".globl with_finally",
    ".seh_proc with_finally",
    "with_finally:",
    "push rsi",
    ".seh_pushreg rsi",
    "sub rsp, 32",
    ".seh_stackalloc 32",
    ".seh_endprologue",
    "mov rsi, 99",
    "mov rax, rcx",
    "mov rcx, rdx",
    "finally_try:",
    "call rax",
    "nop",
    "finally_end:",
    "add rsp, 32",
    "pop rsi",
    "ret",
    ".seh_handler __C_specific_handler, @except, @unwind",
    ".seh_handlerdata",
    ".long 1",
    ".rva finally_try, finally_end, finally",
    ".long 0",
    ".text",
    ".seh_endproc",
);

unsafe extern "system" {
    fn guarded(function: extern "system" fn(u64) -> u64, argument: u64) -> u64;
    fn with_finally(function: extern "system" fn(u64) -> u64, argument: u64) -> u64;
}

/// Decides according to the code: 1 handles it here, 0 lets the search go on.
#[unsafe(no_mangle)]
extern "system" fn filter(pointers: *mut Pointers, _frame: u64) -> i32 {
    // SAFETY: the system passes valid pointers.
    let record = unsafe { &*(*pointers).record };
    // When the stack runs out, the address changes from one time to the next.
    let count = if record.code == 0xC000_00FD {
        0
    } else {
        record.count.min(2) as usize
    };
    say!(
        "  filtro: {:#x}, marcas {}, {:x?}",
        record.code,
        record.flags & 1,
        &record.arguments[..count]
    );
    (record.code != 0xE000_0002) as i32
}

#[unsafe(no_mangle)]
extern "system" fn finally(abnormal: u8, _frame: u64) {
    say!("  finally: {}", abnormal != 0);
}

extern "system" fn raise(code: u64) -> u64 {
    // SAFETY: the arguments are valid during the call.
    unsafe { RaiseException(code as u32, 0, 2, [7, 8].as_ptr()) };
    code & 0xFF
}

extern "system" fn write_to(address: u64) -> u64 {
    // SAFETY: the exception there may be is what is being tested.
    unsafe { asm!("mov byte ptr [{}], 1", in(reg) address) };
    5
}

extern "system" fn divide(by: u64) -> u64 {
    let result: u64;
    // SAFETY: same as above.
    unsafe { asm!("div {}", in(reg) by, inout("rax") 100_u64 => result, inout("rdx") 0_u64 => _) };
    result
}

extern "system" fn nested(code: u64) -> u64 {
    // SAFETY: all the functions meet what these expect.
    unsafe { with_finally(raise, code) }
}

extern "system" fn nested_twice(code: u64) -> u64 {
    // SAFETY: same as above.
    unsafe { guarded(nested, code) + 1 }
}

/// Skips a three-byte `div` instruction, or fixes a protected page.
extern "system" fn vectored(pointers: *mut Pointers) -> i32 {
    // SAFETY: the system passes valid pointers.
    unsafe {
        let record = &*(*pointers).record;
        say!("  primero: {:#x}", record.code);
        match record.code {
            0xC000_0094 => {
                let rip = (*pointers).context.add(RIP).cast::<u64>();
                *rip += 3;
                -1
            }
            0xC000_0005 if record.arguments[1] > 0x1_0000 => {
                let mut old = 0;
                VirtualProtect(record.arguments[1], 1, 4, &mut old);
                -1
            }
            _ => 0,
        }
    }
}

extern "system" fn in_thread(code: u64) -> u32 {
    // SAFETY: same as in `nested`.
    unsafe { guarded(raise, code) as u32 }
}

#[inline(never)]
extern "system" fn recurse(depth: u64) -> u64 {
    let mut space = [depth; 64];
    core::hint::black_box(&mut space);
    if depth == u64::MAX {
        0
    } else {
        recurse(depth + 1) + space[(depth % 64) as usize]
    }
}

unsafe fn exceptions() {
    unsafe {
        say!("-- Excepciones");
        say!("sin fallo: {:#x}", guarded(divide, 7));
        say!("dividir: {:#x}", guarded(divide, 0));
        say!("escribir: {:#x}", guarded(write_to, 0x10));
        say!("lanzada: {:#x}", guarded(raise, 0xE000_0001));
        say!("con finally: {:#x}", guarded(nested, 0xE000_0001));
        say!("finally sin fallo: {:#x}", with_finally(divide, 5));
        // The inner filter rejects it the first time; there is no other that accepts it until the
        // outer one, which does not either, so another code is used.
        say!("dos niveles: {:#x}", guarded(nested_twice, 0xE000_0001));
        say!("en otro hilo: {:x?}", join([spawn(in_thread, 0xE000_0001)]));

        let handler = AddVectoredExceptionHandler(1, vectored);
        say!("div saltada: {}", guarded(divide, 0));
        let page = VirtualAlloc(0, 0x1000, 0x3000, 2);
        say!("página arreglada: {}", guarded(write_to, page + 8));
        say!("valor: {}", *((page + 8) as *const u8));
        say!("pasa al filtro: {:#x}", guarded(raise, 0xE000_0001));
        VirtualFree(page, 0, 0x8000);
        show!("quitar", RemoveVectoredExceptionHandler(handler));
        show!("quitar otra vez", RemoveVectoredExceptionHandler(handler));
        // Without the noncontinuable flag, it is possible to go on after raising it.
        for _ in 0..200 {
            assert!(guarded(silent, 3) == 3);
        }
        say!("muchas seguidas");
        say!("pila agotada: {:#x}", guarded(recurse, 1) as u32);
    }
}

extern "system" fn silent(value: u64) -> u64 {
    value
}

extern "system" fn last_filter(pointers: *mut Pointers) -> i32 {
    // SAFETY: the system passes valid pointers.
    say!("  último filtro: {:#x}", unsafe {
        (*(*pointers).record).code
    });
    1
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> u32 {
    // SAFETY: each test meets what each function requires.
    unsafe {
        SetErrorMode(3);
        threads();
        objects();
        locks();
        storage();
        fibers();
        exceptions();
        // Ends the process with the exception's code.
        SetUnhandledExceptionFilter(Some(last_filter));
        raise(0xE123_4567);
    }
    0
}
