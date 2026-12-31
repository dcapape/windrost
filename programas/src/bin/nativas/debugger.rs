//! Debuggers, and threads in other programs.

use super::*;
use core::ptr;
use programas::comun::nt::Context;

#[repr(C)]
#[derive(Default)]
pub struct Started {
    process: u64,
    thread: u64,
    pub process_id: u32,
    thread_id: u32,
}

type Event = [u64; 22];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateProcessW(
        program: *const u16,
        line: *mut u16,
        process_security: u64,
        thread_security: u64,
        inherit: i32,
        flags: u32,
        variables: u64,
        directory: u64,
        startup: *const u32,
        started: *mut Started,
    ) -> i32;
    fn GetModuleFileNameW(module: u64, name: *mut u16, room: u32) -> u32;
    fn WaitForDebugEvent(event: *mut Event, ms: u32) -> i32;
    fn ContinueDebugEvent(process: u32, thread: u32, status: u32) -> i32;
    fn DebugActiveProcess(id: u32) -> i32;
    fn DebugActiveProcessStop(id: u32) -> i32;
    fn DebugSetProcessKillOnExit(ends: i32) -> i32;
    fn CheckRemoteDebuggerPresent(process: u64, is_debugged: *mut i32) -> i32;
    fn IsDebuggerPresent() -> i32;
    fn OutputDebugStringA(text: *const u8);
    fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const u64);
    fn GetThreadContext(thread: u64, context: *mut Context) -> i32;
    fn SetThreadContext(thread: u64, context: *const Context) -> i32;
    fn ReadProcessMemory(p: u64, from: u64, to: *mut u8, size: usize, read: *mut usize) -> i32;
    fn CreateThread(s: u64, stack: usize, f: u64, a: u64, flags: u32, id: *mut u32) -> u64;
    fn CreateRemoteThread(
        process: u64,
        security: u64,
        stack: usize,
        start: u64,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn ResumeThread(thread: u64) -> u32;
    fn GetExitCodeProcess(process: u64, code: *mut u32) -> i32;
    fn TerminateProcess(process: u64, code: u32) -> i32;
    fn Sleep(ms: u32);
    fn LoadLibraryW(name: *const u16) -> u64;
    fn GetLastError() -> u32;
}

const DEBUG_ONLY_THIS: u32 = 2;
const SUSPENDED: u32 = 4;
const CONTINUE: u32 = 0x1_0002;
const NOT_HANDLED: u32 = 0x8001_0001;
const BREAKPOINT: u32 = 0x8000_0003;
const STEP: u32 = 0x8000_0004;
const OWN: u32 = 0xE000_0001;
const FOREVER: u32 = u32::MAX;
const LONG: u32 = 20_000;

pub fn start(argument: &str, flags: u32) -> Started {
    let mut path = [0_u16; 260];
    // SAFETY: there is room.
    unsafe { GetModuleFileNameW(0, path.as_mut_ptr(), 260) };
    let mut line: Vec<u16> = format!("nativas.exe {argument}\0").encode_utf16().collect();
    let mut startup = [0_u32; 26];
    startup[0] = 104;
    let mut started = Started::default();
    // SAFETY: the pointers are valid during the call.
    let is_started = unsafe {
        CreateProcessW(
            path.as_ptr(),
            line.as_mut_ptr(),
            0,
            0,
            0,
            flags,
            0,
            0,
            startup.as_ptr(),
            &mut started,
        )
    };
    check!(is_started, 1);
    started
}

pub fn end_of(started: &Started) -> u32 {
    let mut code = 0;
    // SAFETY: the handles are those of `start`.
    unsafe {
        check!(WaitForSingleObject(started.process, LONG), 0);
        GetExitCodeProcess(started.process, &mut code);
        CloseHandle(started.process);
        CloseHandle(started.thread);
    }
    code
}

// --- What is debugged ---

static WATCHED: AtomicU32 = AtomicU32::new(0);

extern "system" fn brief(_argument: u64) -> u32 {
    5
}

/// It ends with what the debugger leaves in a register.
pub fn be_debugged() -> ! {
    // SAFETY: the pointers are valid during each call.
    unsafe {
        LoadLibraryW(w("version.dll").0.as_ptr());
        // DLLs stay once they are loaded: this one comes and goes.
        let path = w(r"C:\Windows\System32\ntdll.dll");
        let file = CreateFileW(path.0.as_ptr(), 0xA000_0000, 5, 0, 3, 0, 0);
        let (mut section, mut base, mut size) = (0_u64, 0_u64, 0_u64);
        const IMAGE: u32 = 0x100_0000;
        check!(file != u64::MAX, true);
        let made = number!(
            NtCreateSection,
            at(&mut section),
            0xD,
            0,
            0,
            0x20,
            IMAGE,
            file
        );
        let place = at(&mut base);
        check!(made, 0);
        let mapped = number!(
            NtMapViewOfSection,
            section,
            u64::MAX,
            place,
            0,
            0,
            0,
            at(&mut size),
            1,
            0,
            0x20
        );
        check!(mapped & !0x4000_0003, 0);
        check!(number!(NtUnmapViewOfSection, u64::MAX, base), 0);
        OutputDebugStringA(c"hola".as_ptr().cast());
        let thread = CreateThread(0, 0, brief as *const () as u64, 0, 0, ptr::null_mut());
        WaitForSingleObject(thread, FOREVER);
        CloseHandle(thread);
        WATCHED.store(1, Relaxed);
        RaiseException(OWN, 0, 1, &7);
        let mut value = 1_u64;
        core::arch::asm!("int3", inout("rax") value);
        ExitProcess(value as u32 + IsDebuggerPresent() as u32);
    }
}

pub fn wait_forever() -> ! {
    loop {
        // SAFETY: it has no requirements.
        unsafe { Sleep(20) };
    }
}

// --- The debugger ---

struct Happened {
    code: u32,
    process: u32,
    thread: u32,
    data: [u64; 20],
}

fn next() -> Option<Happened> {
    let mut event = [0; 22];
    // SAFETY: the pointer is valid during the call.
    if unsafe { WaitForDebugEvent(&mut event, LONG) } == 0 {
        return None;
    }
    let mut data = [0; 20];
    data.copy_from_slice(&event[2..]);
    Some(Happened {
        code: event[0] as u32,
        process: (event[0] >> 32) as u32,
        thread: event[1] as u32,
        data,
    })
}

fn go_on(happened: &Happened, answer: u32) {
    // SAFETY: it has no requirements.
    let is_done = unsafe { ContinueDebugEvent(happened.process, happened.thread, answer) };
    check!(is_done, 1);
}

fn context_of(thread: u64) -> Context {
    // SAFETY: it is a structure of integers.
    let mut context: Context = unsafe { core::mem::zeroed() };
    context.flags = Context::FULL | Context::DEBUG;
    // SAFETY: the pointer is valid during the call.
    check!(unsafe { GetThreadContext(thread, &mut context) }, 1);
    context
}

fn change(thread: u64, context: &Context) {
    // SAFETY: likewise.
    check!(unsafe { SetThreadContext(thread, context) }, 1);
}

pub fn whole() {
    let started = start("depurado", DEBUG_ONLY_THIS);
    let mut is_debugged = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { CheckRemoteDebuggerPresent(started.process, &mut is_debugged) };
    check!(is_debugged, 1);

    let own = WATCHED.as_ptr() as u64;
    // SAFETY: a null name is this program.
    let own_base = unsafe { GetModuleHandleW(ptr::null()) };
    let mut base = 0;
    let (mut loaded, mut left, mut stops, mut steps) = (0, 0, 0, 0);
    let (mut threads, mut last) = (0, 0);
    let mut code = None;
    while let Some(happened) = next() {
        check!(happened.process, started.process_id);
        let data = &happened.data;
        let mut answer = CONTINUE;
        match happened.code {
            // CREATE_PROCESS_DEBUG_EVENT
            3 => {
                check!(happened.thread, started.thread_id);
                check!(data[0] != 0 && data[1] != 0 && data[2] != 0, true);
                check!(data[6] != 0, true);
                base = data[3];
                // SAFETY: it is the only one that is not closed by itself.
                unsafe { CloseHandle(data[0]) };
            }
            // CREATE_THREAD_DEBUG_EVENT
            2 => {
                threads += 1;
                last = happened.thread;
            }
            // EXIT_THREAD_DEBUG_EVENT
            4 => check!((happened.thread, data[0]), (last, 5)),
            // LOAD_DLL_DEBUG_EVENT
            6 => {
                loaded += 1;
                check!(data[0] != 0 && data[1] != 0, true);
                // SAFETY: likewise.
                unsafe { CloseHandle(data[0]) };
            }
            7 => left += 1,
            // OUTPUT_DEBUG_STRING_EVENT
            8 => {
                let mut text = [0; 5];
                let read = &mut 0;
                // SAFETY: there is room.
                unsafe { ReadProcessMemory(started.process, data[0], text.as_mut_ptr(), 5, read) };
                check!((&text, data[1] >> 16), (b"hola\0", 5));
            }
            // EXCEPTION_DEBUG_EVENT
            1 => {
                let (exception, is_first) = (data[0] as u32, data[19] as u32);
                let mut context = context_of(started.thread);
                match exception {
                    // The one of the loader: from here on, someone watches a variable.
                    BREAKPOINT if stops == 0 => {
                        stops = 1;
                        context.debug[0] = own - own_base + base;
                        context.debug[5] = 0xD_0001;
                        context.flags = Context::DEBUG;
                        change(started.thread, &context);
                        check!(context_of(started.thread).debug[5], 0xD_0001);
                    }
                    BREAKPOINT => {
                        stops += 1;
                        // Past the instruction.
                        check!(context.rip, data[2] + 1);
                        check!(context.registers[0], 1);
                        context.registers[0] = 41;
                        change(started.thread, &context);
                    }
                    STEP if steps == 0 => {
                        steps = 1;
                        check!(context.debug[4] & 1, 1);
                        // Nothing is watched any more, and it goes on by one instruction.
                        context.debug[5] = 0;
                        context.rflags |= 1 << 8;
                        change(started.thread, &context);
                    }
                    STEP => {
                        steps += 1;
                        check!(context.debug[4] >> 14 & 1, 1);
                    }
                    // Nobody handles it: it comes back.
                    OWN if is_first == 1 => {
                        check!((data[3] as u32, data[4]), (1, 7));
                        stops += 100;
                        answer = NOT_HANDLED;
                    }
                    OWN => stops += 1000,
                    other => check!(other, 0),
                }
            }
            // EXIT_PROCESS_DEBUG_EVENT
            5 => {
                code = Some(data[0]);
                go_on(&happened, CONTINUE);
                break;
            }
            other => check!(other, 0),
        }
        go_on(&happened, answer);
    }
    check!((stops, steps, threads), (1102, 2, 1));
    check!((loaded >= 3, left), (true, 1));
    check!(code, Some(42));
    check!(end_of(&started), 42);
}

pub fn running() {
    let started = start("espera", 0);
    let id = started.process_id;
    // SAFETY: it has no requirements.
    unsafe { Sleep(200) };
    // SAFETY: likewise.
    check!(unsafe { DebugActiveProcess(id) }, 1);
    check!(unsafe { DebugActiveProcess(id) }, 0);
    let mut seen = [0; 10];
    while let Some(happened) = next() {
        seen[happened.code as usize] += 1;
        let is_stop = happened.code == 1;
        if is_stop {
            check!(happened.data[0] as u32, BREAKPOINT);
        }
        go_on(&happened, CONTINUE);
        if is_stop {
            break;
        }
    }
    check!((seen[3], seen[2], seen[6] >= 2), (1, 1, true));
    // SAFETY: likewise.
    unsafe {
        check!(DebugSetProcessKillOnExit(0), 1);
        check!(DebugActiveProcessStop(id), 1);
        check!(DebugActiveProcessStop(id), 0);
        // It goes on without anyone.
        check!(WaitForSingleObject(started.process, 100), 0x102);
        TerminateProcess(started.process, 9);
    }
    check!(end_of(&started), 9);

    // The program ends with its debugger.
    let started = start("espera", 0);
    let id = started.process_id;
    extern "system" fn debug(id: u64) -> u32 {
        // SAFETY: it has no requirements.
        unsafe { DebugActiveProcess(id as u32) as u32 }
    }
    // SAFETY: the function has the form of those of threads.
    unsafe {
        Sleep(200);
        let start = debug as *const () as u64;
        let thread = CreateThread(0, 0, start, id as u64, 0, ptr::null_mut());
        check!(WaitForSingleObject(thread, LONG), 0);
        CloseHandle(thread);
    }
    check!(end_of(&started), 0xC000_0354);
}

// --- Threads ---

static REACHED: AtomicU64 = AtomicU64::new(0);

/// Someone sends another thread here from where it was, and it goes back.
unsafe extern "system" fn detour(context: *mut Context, value: u64) {
    REACHED.store(value, Relaxed);
    number!(NtContinue, context as u64, 0);
}

extern "system" fn sleeper(_argument: u64) -> u32 {
    let mut forever = i64::MIN;
    number!(NtDelayExecution, 1, at(&mut forever))
}

/// It does something until it is told that it has been somewhere else.
extern "system" fn busy(_argument: u64) -> u32 {
    let mut turns = 0_u64;
    while REACHED.load(Relaxed) == 0 {
        turns += 1;
        core::hint::spin_loop();
    }
    (turns > 0) as u32
}

unsafe extern "system" fn bare(value: u64) -> ! {
    unsafe extern "system" {
        fn ExitThread(code: u32) -> !;
    }
    // SAFETY: it has no requirements.
    unsafe { ExitThread(value as u32) }
}

pub fn threads() {
    // SAFETY: the functions have the form of those of threads, and the pointers are valid.
    unsafe {
        let mut code = 0;
        let exit = |thread: u64, code: &mut u32| {
            check!(WaitForSingleObject(thread, LONG), 0);
            GetExitCodeThread(thread, code);
            CloseHandle(thread);
        };
        let thread = CreateThread(0, 0, sleeper as *const () as u64, 0, 0, ptr::null_mut());
        Sleep(50);
        check!(number!(NtAlertThread, thread), 0);
        exit(thread, &mut code);
        check!(code, 0x101);

        let thread = CreateThread(0, 0, busy as *const () as u64, 0, 0, ptr::null_mut());
        Sleep(50);
        let arguments = [1234_u64];
        check!(
            number!(
                RtlRemoteCall,
                u64::MAX,
                thread,
                detour as *const () as u64,
                1,
                arguments.as_ptr() as u64,
                1,
                0
            ),
            0
        );
        exit(thread, &mut code);
        check!((code, REACHED.load(Relaxed)), (1, 1234));
        check!(number!(NtTestAlert), 0);
        check!(number!(NtAlertThread, u64::MAX - 1), 0);
        check!(number!(NtTestAlert), 0x101);

        // With its registers and its stack already made.
        let mut stack = vec![0_u64; 0x4000];
        let top = stack.as_mut_ptr().add(stack.len()) as u64 & !63;
        let mut context: Context = core::mem::zeroed();
        context.flags = Context::CONTROL | Context::INTEGER;
        context.rip = bare as *const () as u64;
        context.registers[Context::RSP] = top - 0x28;
        context.registers[1] = 66;
        let initial = [0, 0, top, stack.as_ptr() as u64, stack.as_ptr() as u64];
        let (mut thread, mut who) = (0_u64, [0_u64; 2]);
        check!(
            number!(
                NtCreateThread,
                at(&mut thread),
                0x1F_FFFF,
                0,
                u64::MAX,
                at(&mut who),
                &raw const context as u64,
                initial.as_ptr() as u64,
                0
            ),
            0
        );
        exit(thread, &mut code);
        check!((code, who[1] != 0), (66, true));

        // In another program, which has not even started.
        let kernel = GetModuleHandleW(w("kernel32.dll").0.as_ptr());
        let exit_thread = GetProcAddress(kernel, c"ExitThread".as_ptr().cast());
        let started = start("hija", SUSPENDED);
        let mut id = 0;
        let thread = CreateRemoteThread(started.process, 0, 0, exit_thread, 33, 0, &mut id);
        check!((thread != 0, GetLastError()), (true, GetLastError()));
        exit(thread, &mut code);
        check!((code, id != 0), (33, true));
        check!(WaitForSingleObject(started.process, 50), 0x102);
        ResumeThread(started.thread);
        check!(end_of(&started), CHILD);
    }
}

/// The modules and the heaps of a program, this one or another.
fn inspect(process: u32) {
    const MODULES: u32 = 1;
    const HEAPS: u32 = 4;
    const BLOCKS: u32 = 0x10;
    let buffer = call!(RtlCreateQueryDebugBuffer, 0, 0);
    check!(buffer != 0, true);
    let flags = MODULES | HEAPS | BLOCKS;
    check!(
        number!(RtlQueryProcessDebugInformation, process, flags, buffer),
        0
    );
    let word = |place: u64| {
        // SAFETY: they are inside of the buffer.
        unsafe { (place as *const u64).read_unaligned() }
    };
    let (modules, heaps) = (word(buffer + 0x60), word(buffer + 0x70));
    check!(word(modules) as u32 >= 3, true);
    // The path of the first one: where its name starts, and the name.
    let entry = modules + 8;
    let name = entry + 0x28 + (word(entry + 0x20) >> 48);
    check!(&word(name).to_le_bytes(), b"nativas.");
    check!(word(heaps) >= 1, true);
    let heap = heaps + 8;
    let (allocated, committed) = (word(heap + 0x10), word(heap + 0x18));
    check!(allocated > 0 && allocated <= committed, true);
    let (count, blocks) = (word(heap + 0x20) >> 32, word(heap + 0x50));
    let mut busy = 0;
    for at in 0..count {
        let block = blocks + at * 0x20;
        if word(block + 8) & 1 != 0 {
            busy += word(block);
        }
    }
    check!(count > 1 && busy > 0, true);
    check!(number!(RtlDestroyQueryDebugBuffer, buffer), 0);
}

pub fn inspection() {
    unsafe extern "system" {
        fn GetCurrentProcessId() -> u32;
    }
    // SAFETY: it has no requirements.
    inspect(unsafe { GetCurrentProcessId() });
    let started = start("espera", 0);
    // SAFETY: likewise.
    unsafe { Sleep(200) };
    inspect(started.process_id);
    // SAFETY: the handle is that of `start`.
    unsafe { TerminateProcess(started.process, 3) };
    check!(end_of(&started), 3);
}

/// Processes that are born without threads.
pub fn empty() {
    const ALL: u32 = 0x1F_FFFF;
    const IMAGE: u32 = 0x100_0000;
    const OWN: u64 = u64::MAX;
    let path = w(r"C:\Pruebas\nativas.exe");
    let (mut section, mut data) = (0_u64, 0_u64);
    // SAFETY: the pointers are valid during each call, and the handles belong to the program.
    unsafe {
        let file = CreateFileW(path.0.as_ptr(), 0xA000_0000, 5, 0, 3, 0, 0);
        let to = at(&mut section);
        check!(
            number!(NtCreateSection, to, 0xF, 0, 0, 0x10, IMAGE, file),
            0
        );
        let to = at(&mut data);
        check!(
            number!(NtCreateSection, to, 0xF, 0, 0, 2, 0x800_0000, file),
            0
        );
        CloseHandle(file);
        let mut process = 0_u64;
        let to = at(&mut process);
        let mut create =
            |section: u64| number!(NtCreateProcessEx, to, ALL, 0, OWN, 0, section, 0, 0, 0);
        // Not a program, and nothing at all: a copy of this one is not possible.
        check!(create(data), 0xC000_0049);
        check!(create(0), 0xC000_00BB);

        // One that never has a thread can be ended all the same.
        check!(create(section), 0);
        let first = process;
        let mut basic = [0_u64; 6];
        check!(
            number!(NtQueryInformationProcess, first, 0, at(&mut basic), 48, 0),
            0
        );
        check!((basic[0] as u32, basic[1] != 0), (0x103, true));
        let mut base = 0_u64;
        let status = number!(
            NtReadVirtualMemory,
            first,
            basic[1] + 0x10,
            at(&mut base),
            8,
            0
        );
        check!((status, base != 0), (0, true));
        check!(WaitForSingleObject(first, 50), 0x102);
        check!(number!(NtTerminateProcess, first, 33), 0);
        check!(WaitForSingleObject(first, 2000), 0);
        check!(
            number!(NtQueryInformationProcess, first, 0, at(&mut basic), 48, 0),
            0
        );
        check!(basic[0] as u32, 33);
        CloseHandle(first);

        // With a thread of someone else, it prepares itself and does what it is told.
        let to = at(&mut process);
        check!(
            number!(NtCreateProcess, to, ALL, 0, OWN, 0, section, 0, 0),
            0
        );
        let end = GetProcAddress(
            GetModuleHandleW(w("ntdll.dll").0.as_ptr()),
            c"RtlExitUserThread".as_ptr().cast(),
        );
        let mut thread = 0_u64;
        let status = number!(
            RtlCreateUserThread,
            process,
            0,
            0,
            0,
            0,
            0,
            end,
            77,
            at(&mut thread),
            0
        );
        check!(status, 0);
        check!(WaitForSingleObject(process, 5000), 0);
        check!(
            number!(NtQueryInformationProcess, process, 0, at(&mut basic), 48, 0),
            0
        );
        check!(basic[0] as u32, 77);
        CloseHandle(thread);
        CloseHandle(process);
        CloseHandle(data);
        CloseHandle(section);
    }
}
