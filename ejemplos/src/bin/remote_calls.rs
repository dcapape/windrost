//! Test of the remote procedure calls: a program offers an interface and others call it, with the
//! tables that MIDL would write. It opens itself with other arguments for the other programs.

use std::arch::global_asm;
use std::ffi::c_void;
use std::process::{Child, Command, ExitCode};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use std::{env, thread};

const ENDPOINT: &str = "windrost-remote-calls";

// --- What `rpcrt4.dll` has ---

type Id = [u8; 16];
type Function = unsafe extern "C-unwind" fn(*mut c_void);

/// `RPC_SYNTAX_IDENTIFIER`
#[repr(C)]
#[derive(Clone, Copy)]
struct Syntax(Id, u16, u16);

const INTERFACE: Syntax = Syntax(*b"windrost remote1", 1, 0);
/// Nobody can use it.
const CLOSED: Syntax = Syntax(*b"windrost remote2", 1, 0);
/// It is not there.
const MISSING: Syntax = Syntax(*b"windrost remote3", 1, 0);
const NDR: Syntax = Syntax(
    [
        0x04, 0x5D, 0x88, 0x8A, 0xEB, 0x1C, 0xC9, 0x11, 0x9F, 0xE8, 0x08, 0x00, 0x2B, 0x10, 0x48,
        0x60,
    ],
    2,
    0,
);

#[repr(C)]
struct Dispatch {
    count: u32,
    functions: *const Function,
    reserved: u64,
}

/// `RPC_SERVER_INTERFACE`
#[repr(C)]
struct Interface {
    size: u32,
    id: Syntax,
    format: Syntax,
    dispatch: *const Dispatch,
    endpoint_count: u32,
    endpoints: *const c_void,
    entries: *const c_void,
    interpreter: *const c_void,
    flags: u32,
}

/// `MIDL_STUB_DESC`
#[repr(C)]
struct Description {
    interface: *const Interface,
    allocate: unsafe extern "system" fn(usize) -> *mut u8,
    free: unsafe extern "system" fn(*mut u8),
    implicit: u64,
    rundown: *const unsafe extern "system" fn(u64),
    pairs: u64,
    expressions: u64,
    xmit: u64,
    types: *const u8,
    checks: i32,
    version: u32,
    malloc: u64,
    midl: i32,
    faults: *const [i16; 2],
    rest: [u64; 6],
}

const _: () = assert!(size_of::<Description>() == 0x98);

// SAFETY: nobody changes it, nor what it points at.
unsafe impl Sync for Description {}

/// `MIDL_SERVER_INFO`
#[repr(C)]
struct ServerInfo {
    description: *const Description,
    functions: *const usize,
    procedures: *const u8,
    offsets: *const u16,
    rest: [u64; 4],
}

/// `RPC_ASYNC_STATE`
#[repr(C)]
struct State {
    head: [u32; 6],
    user: u64,
    runtime: u64,
    event: u32,
    how: u32,
    told: [u64; 4],
    rest: [u64; 4],
}

type Security = unsafe extern "system" fn(*const c_void, usize) -> i32;

#[link(name = "rpcrt4")]
unsafe extern "C-unwind" {
    fn NdrClientCall2(description: *const Description, format: *const u8, ...) -> u64;
    fn NdrAsyncClientCall(description: *const Description, format: *const u8, ...) -> u64;
    fn NdrServerCall2(message: *mut c_void);
    fn NdrAsyncServerCall(message: *mut c_void);
    fn RpcRaiseException(error: i32);
}

#[repr(C)]
struct Vector {
    count: u32,
    first: usize,
}

#[link(name = "rpcrt4")]
unsafe extern "system" {
    fn RpcServerRegisterIfEx(
        interface: *const Interface,
        kind: *const Id,
        entries: *const c_void,
        flags: u32,
        most: u32,
        security: Option<Security>,
    ) -> i32;
    fn RpcServerUseProtseqEpW(
        protocol: *const u16,
        most: u32,
        endpoint: *const u16,
        security: *const c_void,
    ) -> i32;
    fn RpcServerUseProtseqW(protocol: *const u16, most: u32, security: *const c_void) -> i32;
    fn RpcServerInqBindings(list: *mut *mut Vector) -> i32;
    fn RpcBindingVectorFree(list: *mut *mut Vector) -> i32;
    fn RpcEpRegisterW(
        interface: *const Interface,
        list: *const Vector,
        objects: *const c_void,
        text: *const u16,
    ) -> i32;
    fn RpcEpResolveBinding(handle: usize, interface: *const Interface) -> i32;
    fn RpcServerListen(least: u32, most: u32, does_not_wait: u32) -> i32;
    fn RpcMgmtStopServerListening(handle: usize) -> i32;
    fn RpcMgmtIsServerListening(handle: usize) -> i32;
    fn RpcBindingFromStringBindingW(text: *const u16, handle: *mut usize) -> i32;
    fn RpcBindingToStringBindingW(handle: usize, text: *mut *mut u16) -> i32;
    fn RpcStringFreeW(text: *mut *mut u16) -> i32;
    fn RpcBindingFree(handle: *mut usize) -> i32;
    fn RpcImpersonateClient(handle: usize) -> i32;
    fn RpcRevertToSelf() -> i32;
    fn I_RpcBindingInqLocalClientPID(handle: usize, id: *mut u32) -> i32;
    fn RpcAsyncInitializeHandle(state: *mut State, size: u32) -> i32;
    fn RpcAsyncGetCallStatus(state: *mut State) -> i32;
    fn RpcAsyncCompleteCall(state: *mut State, answer: *mut i32) -> i32;
    fn RpcAsyncAbortCall(state: *mut State, code: u32) -> i32;
    fn RpcAsyncCancelCall(state: *mut State, is_abrupt: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: usize, flags: u32, block: *mut u8) -> i32;
    fn CreateEventW(security: usize, is_manual: i32, is_set: i32, name: usize) -> u64;
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
    fn CloseHandle(handle: u64) -> i32;
}

unsafe extern "system" fn allocate(size: usize) -> *mut u8 {
    unsafe { HeapAlloc(GetProcessHeap(), 0, size) }
}

unsafe extern "system" fn free(block: *mut u8) {
    unsafe { HeapFree(GetProcessHeap(), 0, block) };
}

// --- An exception as a number ---

global_asm!(
    ".globl guard_call",
    ".seh_proc guard_call",
    "guard_call:",
    "sub rsp, 40",
    ".seh_stackalloc 40",
    ".seh_endprologue",
    "mov rax, rcx",
    "mov rcx, rdx",
    "guard_start:",
    "call rax",
    // Inside the range: the address that the call returns to is the one that is looked for.
    "nop",
    "guard_end:",
    "xor eax, eax",
    "guard_out:",
    "add rsp, 40",
    "ret",
    ".seh_handler __C_specific_handler, @except",
    ".seh_handlerdata",
    ".long 1",
    ".long guard_start@IMGREL",
    ".long guard_end@IMGREL",
    ".long 1",
    ".long guard_out@IMGREL",
    ".text",
    ".seh_endproc",
);

#[link(name = "ntdll")]
unsafe extern "system" {
    /// Only so that it is there for the table.
    fn __C_specific_handler(record: u64, frame: u64, context: u64, dispatcher: u64) -> i32;
}

unsafe extern "C-unwind" {
    fn guard_call(work: unsafe extern "C-unwind" fn(*mut c_void), data: *mut c_void) -> u32;
}

/// What a call gives, or its exception. Nothing that has to be released can be in `work`.
fn guard<T, F: FnMut() -> T>(mut work: F) -> Result<T, u32> {
    struct Data<'a, T, F>(&'a mut F, Option<T>);
    unsafe extern "C-unwind" fn run<T, F: FnMut() -> T>(data: *mut c_void) {
        let data = unsafe { &mut *data.cast::<Data<T, F>>() };
        data.1 = Some((data.0)());
    }
    let mut data = Data(&mut work, None);
    match unsafe { guard_call(run::<T, F>, (&raw mut data).cast()) } {
        0 => Ok(data.1.unwrap()),
        code => Err(code),
    }
}

// --- The tables ---

const IN: u16 = 8;
const OUT: u16 = 0x10;
const RETURN: u16 = 0x70;
const BASE: u16 = 0x40;
const REFERENCE: u16 = 0x100;
const LONG: u16 = 8;

/// Who a procedure calls.
enum Who {
    Handle(u16),
    /// What the server keeps, and how it is given.
    Context(u8),
}

struct Table {
    description: Description,
    procedures: Vec<u8>,
    offsets: Vec<u16>,
}

mod number {
    pub const ADD: usize = 0;
    pub const TEXT: usize = 1;
    pub const OPEN: usize = 2;
    pub const USE: usize = 3;
    pub const CLOSE: usize = 4;
    pub const FAIL: usize = 5;
    pub const WHO: usize = 6;
    pub const LATER: usize = 7;
    pub const SUM: usize = 8;
    pub const FAIL_QUIETLY: usize = 9;
    pub const LEFT: usize = 10;
    pub const STOP: usize = 11;
}

impl Table {
    fn new(id: Syntax) -> &'static Self {
        // A text, a list of bytes whose size is the second argument, a pointer to a text, and the
        // three ways of giving a context.
        let types: &'static [u8] = &[
            0, 0, //
            0x25, 0x5C, // 2
            0x1B, 0, 1, 0, 0x28, 0, 8, 0, 1, 0, 1, 0x5B, // 4
            0x11, 0x14, 2, 0, 0x12, 8, 0x25, 0x5C, // 16
            0x30, 0xA0, 0, 0, // 24
            0x30, 0x41, 0, 0, // 28
            0x30, 0xE0, 0, 0, // 32
        ];
        let mut procedures = Vec::new();
        let mut offsets = Vec::new();
        let mut add = |who: Who, first: u16, more: u8, arguments: &[(u16, u16)]| {
            offsets.push(procedures.len() as u16);
            let mut short = |bytes: &[u16]| {
                procedures.extend(bytes.iter().flat_map(|one| one.to_le_bytes()));
            };
            // One of the calls gives its errors in what it returns.
            let flags = if more & 1 != 0 { 0x20 } else { 0 };
            short(&[flags << 8, offsets.len() as u16 - 1]);
            short(&[8 * (first + arguments.len() as u16)]);
            match who {
                Who::Handle(at) => short(&[0x32, 8 * at]),
                Who::Context(flags) => short(&[0x30 | u16::from(flags) << 8, 0, 0]),
            }
            short(&[0, 0]);
            let more = u16::from(0x20 | more & 0x40);
            short(&[more | (arguments.len() as u16) << 8]);
            short(&[0x010A, 0, 0, 0, 0]);
            for (at, (attributes, kind)) in arguments.iter().enumerate() {
                short(&[*attributes, 8 * (first + at as u16), *kind]);
            }
        };
        let own = || Who::Handle(0);
        let result = (RETURN, LONG);
        let number = (IN | BASE, LONG);
        add(
            own(),
            1,
            0,
            &[number, number, (OUT | BASE | REFERENCE, LONG), result],
        );
        add(own(), 1, 0, &[(IN | REFERENCE, 2), (OUT | 2, 16)]);
        add(own(), 1, 0, &[(OUT, 24)]);
        add(Who::Context(0x41), 0, 0, &[(IN, 28), number, result]);
        add(Who::Context(0xE0), 0, 0, &[(IN | OUT, 32), result]);
        add(own(), 1, 0, &[number, result]);
        add(own(), 1, 0, &[result]);
        add(
            Who::Handle(1),
            2,
            0x40,
            &[number, (OUT | BASE | REFERENCE, LONG), result],
        );
        add(own(), 1, 0, &[number, (IN, 4), result]);
        add(own(), 1, 1, &[number, (RETURN, 0x10)]);
        add(own(), 1, 0, &[result]);
        add(own(), 1, 0, &[result]);
        // The functions, as the program that calls sees them.
        let functions: [usize; 12] = [
            add_up as *const () as usize,
            text as *const () as usize,
            open as *const () as usize,
            use_it as *const () as usize,
            close as *const () as usize,
            fail as *const () as usize,
            who as *const () as usize,
            later as *const () as usize,
            sum as *const () as usize,
            fail as *const () as usize,
            left as *const () as usize,
            stop as *const () as usize,
        ];
        let mut entries: Vec<Function> = vec![NdrServerCall2; functions.len()];
        entries[number::LATER] = NdrAsyncServerCall;
        let dispatch = Box::leak(Box::new(Dispatch {
            count: entries.len() as u32,
            functions: Vec::leak(entries).as_ptr(),
            reserved: 0,
        }));
        let info = Box::leak(Box::new(ServerInfo {
            description: null(),
            functions: Box::leak(Box::new(functions)).as_ptr(),
            procedures: null(),
            offsets: null(),
            rest: [0; 4],
        }));
        let interface = Box::leak(Box::new(Interface {
            size: size_of::<Interface>() as u32,
            id,
            format: NDR,
            dispatch,
            endpoint_count: 0,
            endpoints: null(),
            entries: null(),
            interpreter: null(),
            flags: 0x400_0000,
        }));
        let faults: &'static mut [[i16; 2]; 12] = Box::leak(Box::new([[-2; 2]; 12]));
        faults[number::FAIL_QUIETLY] = [-1; 2];
        static RUNDOWN: unsafe extern "system" fn(u64) = run_down;
        let table = Box::leak(Box::new(Self {
            description: Description {
                interface,
                allocate,
                free,
                implicit: 0,
                rundown: &RUNDOWN,
                pairs: 0,
                expressions: 0,
                xmit: 0,
                types: types.as_ptr(),
                checks: 1,
                version: 0x5_0002,
                malloc: 0,
                midl: 0x801_0272,
                faults: faults.as_ptr(),
                rest: [0; 6],
            },
            procedures,
            offsets,
        }));
        info.description = &table.description;
        info.procedures = table.procedures.as_ptr();
        info.offsets = table.offsets.as_ptr();
        interface.interpreter = (&raw const *info).cast();
        table
    }

    fn of(&self, number: usize) -> (*const Description, *const u8) {
        let offset = usize::from(self.offsets[number]);
        (&self.description, self.procedures[offset..].as_ptr())
    }
}

// --- The server ---

static RUN_DOWN: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn run_down(context: u64) {
    if context == 100 {
        RUN_DOWN.fetch_add(1, Relaxed);
    }
}

unsafe extern "C-unwind" fn add_up(_: usize, a: i32, b: i32, c: *mut i32) -> i32 {
    unsafe { *c = a * b };
    a + b
}

unsafe extern "C-unwind" fn text(_: usize, given: *const u16, back: *mut *mut u16) {
    unsafe {
        let text = read(given).to_uppercase();
        let text = wide(&text);
        let block = allocate(2 * text.len()).cast::<u16>();
        block.copy_from_nonoverlapping(text.as_ptr(), text.len());
        *back = block;
    }
}

unsafe extern "C-unwind" fn open(_: usize, context: *mut u64) {
    unsafe { *context = 100 };
}

/// The one of this interface is a number.
unsafe extern "C-unwind" fn use_it(context: u64, more: i32) -> i32 {
    context as i32 + more
}

unsafe extern "C-unwind" fn close(context: *mut u64) -> i32 {
    unsafe { context.replace(0) as i32 }
}

unsafe extern "C-unwind" fn fail(_: usize, kind: i32) -> i32 {
    unsafe {
        match kind {
            0 => 0,
            1 => null_mut::<i32>().wrapping_add(4).read_volatile(),
            code => {
                RpcRaiseException(code);
                0
            }
        }
    }
}

unsafe extern "C-unwind" fn who(handle: usize) -> i32 {
    let mut id = 0;
    unsafe {
        if RpcImpersonateClient(handle) != 0 || RpcRevertToSelf() != 0 {
            return -1;
        }
        if I_RpcBindingInqLocalClientPID(handle, &mut id) != 0 {
            return -2;
        }
    }
    id as i32
}

/// It answers from another thread, when the function has already ended.
unsafe extern "C-unwind" fn later(state: *mut State, _: usize, ms: i32, back: *mut i32) {
    let (state, back) = (state as usize, back as usize);
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(ms as u64));
        let state = state as *mut State;
        unsafe {
            if ms == 7 {
                RpcAsyncAbortCall(state, 1234);
                return;
            }
            *(back as *mut i32) = ms * 2;
            RpcAsyncCompleteCall(state, &mut { ms * 3 });
        }
    });
}

unsafe extern "C-unwind" fn sum(_: usize, size: i32, bytes: *const u8) -> i32 {
    let bytes = unsafe { std::slice::from_raw_parts(bytes, size as usize) };
    bytes.iter().map(|&byte| i32::from(byte)).sum()
}

unsafe extern "C-unwind" fn left(_: usize) -> i32 {
    RUN_DOWN.load(Relaxed) as i32
}

unsafe extern "C-unwind" fn stop(_: usize) -> i32 {
    unsafe { RpcMgmtStopServerListening(0) }
}

unsafe extern "system" fn nobody(_: *const c_void, _: usize) -> i32 {
    5
}

fn serve() -> ExitCode {
    let (table, closed) = (Table::new(INTERFACE), Table::new(CLOSED));
    let interface = table.description.interface;
    let own = wide(ENDPOINT);
    let mut list = null_mut();
    unsafe {
        let results = [
            // From other computers too, without proving who they are.
            RpcServerRegisterIfEx(interface, null(), null(), 0x10, 1234, None),
            RpcServerRegisterIfEx(
                closed.description.interface,
                null(),
                null(),
                0x10,
                1234,
                Some(nobody),
            ),
            RpcServerUseProtseqEpW(wide("ncalrpc").as_ptr(), 10, own.as_ptr(), null()),
            RpcServerUseProtseqW(wide("ncalrpc").as_ptr(), 10, null()),
            RpcServerUseProtseqW(wide("ncacn_np").as_ptr(), 10, null()),
            RpcServerUseProtseqW(wide("ncacn_ip_tcp").as_ptr(), 10, null()),
            RpcServerInqBindings(&mut list),
            RpcEpRegisterW(interface, list, null(), wide("Prueba").as_ptr()),
            RpcBindingVectorFree(&mut list),
        ];
        println!("server: {results:?}");
        println!("server: it ends with {}", RpcServerListen(1, 1234, 0));
    }
    ExitCode::SUCCESS
}

// --- The client ---

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("  {what}: ok");
    } else {
        println!("  {what}: WRONG, {found:?} and not {expected:?}");
        WRONG.fetch_add(1, Relaxed);
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe fn read(text: *const u16) -> String {
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

struct Binding(usize);

impl Binding {
    fn new(text: &str) -> Self {
        let mut handle = 0;
        let error = unsafe { RpcBindingFromStringBindingW(wide(text).as_ptr(), &mut handle) };
        assert_eq!(error, 0, "{text}");
        Self(handle)
    }

    fn own() -> Self {
        Self::new(&format!("ncalrpc:[{ENDPOINT}]"))
    }

    fn text(&self) -> String {
        let mut text = null_mut();
        unsafe {
            RpcBindingToStringBindingW(self.0, &mut text);
            let found = read(text);
            RpcStringFreeW(&mut text);
            found
        }
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        unsafe { RpcBindingFree(&mut self.0) };
    }
}

fn add_there(table: &Table, binding: &Binding, a: i32, b: i32) -> Result<(i32, i32), u32> {
    let (description, format) = table.of(number::ADD);
    let (handle, mut c) = (binding.0, 0);
    let place = &raw mut c;
    let sum = guard(|| unsafe { NdrClientCall2(description, format, handle, a, b, place) as i32 });
    sum.map(|sum| (sum, c))
}

/// Of one of those that only have numbers.
fn simple(table: &Table, binding: &Binding, number: usize, argument: i32) -> Result<i32, u32> {
    let (description, format) = table.of(number);
    let handle = binding.0;
    guard(|| unsafe { NdrClientCall2(description, format, handle, argument) as i32 })
}

fn open_there(table: &Table, binding: &Binding) -> Result<u64, u32> {
    let (description, format) = table.of(number::OPEN);
    let (handle, mut context) = (binding.0, 0u64);
    let place = &raw mut context;
    guard(|| unsafe { NdrClientCall2(description, format, handle, place) }).map(|_| context)
}

fn itself(argument: &str) -> Child {
    let own = env::current_exe().unwrap();
    Command::new(own).arg(argument).spawn().unwrap()
}

fn usual(table: &Table) {
    println!("calls:");
    let binding = Binding::own();
    check("numbers", add_there(table, &binding, 6, 7), Ok((13, 42)));
    let (description, format) = table.of(number::TEXT);
    let (given, handle) = (wide("señal"), binding.0);
    let (given, mut back) = (given.as_ptr(), null_mut::<u16>());
    let place = &raw mut back;
    let done = guard(|| unsafe { NdrClientCall2(description, format, handle, given, place) });
    check("texts", done.is_ok(), true);
    if !back.is_null() {
        unsafe {
            check("the text", read(back), "SEÑAL".into());
            free(back.cast());
        }
    }
    let bytes = vec![3u8; 200_000];
    let (description, format) = table.of(number::SUM);
    let (size, place) = (bytes.len() as i32, bytes.as_ptr());
    let done = guard(|| unsafe { NdrClientCall2(description, format, handle, size, place) as i32 });
    check("in many pieces", done, Ok(600_000));
    let own = std::process::id() as i32;
    check(
        "who calls",
        simple(table, &binding, number::WHO, 0),
        Ok(own),
    );
    let start = Instant::now();
    let good = (0..1000).filter(|&n| add_there(table, &binding, n, 1) == Ok((n + 1, n)));
    check("a thousand", good.count(), 1000);
    println!("  each one in {:?}", start.elapsed() / 1000);
    let bad = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                let binding = Binding::own();
                for n in 0..100 {
                    if add_there(table, &binding, n, 2) != Ok((n + 2, 2 * n)) {
                        bad.fetch_add(1, Relaxed);
                    }
                }
            });
        }
    });
    check("from eight threads", bad.load(Relaxed), 0);
}

fn errors(table: &Table) {
    const DIVIDE_BY_ZERO: u32 = 0xC000_0094;
    println!("errors:");
    let binding = Binding::own();
    check("none", simple(table, &binding, number::FAIL, 0), Ok(0));
    check(
        "its own",
        simple(table, &binding, number::FAIL, 1753),
        Err(1753),
    );
    check(
        "one of the system",
        simple(table, &binding, number::FAIL, DIVIDE_BY_ZERO as i32),
        Err(DIVIDE_BY_ZERO),
    );
    check(
        "instead of what it returns",
        simple(table, &binding, number::FAIL_QUIETLY, 1234),
        Ok(1234),
    );
    let (closed, missing) = (Table::new(CLOSED), Table::new(MISSING));
    check("not allowed", add_there(closed, &binding, 1, 1), Err(5));
    check("not there", add_there(missing, &binding, 1, 1), Err(1717));
    check("it goes on", add_there(table, &binding, 1, 1), Ok((2, 1)));
    let nobody = Binding::new("ncalrpc:[windrost-nobody]");
    check("no server", add_there(table, &nobody, 1, 1), Err(1722));
}

fn contexts(table: &Table) {
    println!("contexts:");
    let binding = Binding::own();
    let mut context = open_there(table, &binding).unwrap_or(0);
    check("opened", context != 0, true);
    let (description, format) = table.of(number::USE);
    let add =
        |context: u64| guard(|| unsafe { NdrClientCall2(description, format, context, 11) as i32 });
    check("used", add(context), Ok(111));
    let (description, format) = table.of(number::CLOSE);
    let place = &raw mut context;
    let done = guard(|| unsafe { NdrClientCall2(description, format, place) as i32 });
    check("closed", (done, context), (Ok(100), 0));
    check("without one", add(0), Err(1775));
    check("not lost", simple(table, &binding, number::LEFT, 0), Ok(0));
    let status = itself("leaves").wait().unwrap();
    check("somebody that leaves", status.success(), true);
    let limit = Instant::now() + Duration::from_secs(10);
    while simple(table, &binding, number::LEFT, 0) != Ok(1) && Instant::now() < limit {
        thread::sleep(Duration::from_millis(50));
    }
    check(
        "the server knows",
        simple(table, &binding, number::LEFT, 0),
        Ok(1),
    );
}

static TOLD: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn told(_: *mut State, _: usize, _: u32) {
    TOLD.fetch_add(1, Relaxed);
}

fn that_end_later(table: &Table) {
    println!("calls that end later:");
    const BY_EVENT: u32 = 1;
    const BY_FUNCTION: u32 = 5;
    let binding = Binding::own();
    let (description, format) = table.of(number::LATER);
    let handle = binding.0;
    let event = unsafe { CreateEventW(0, 1, 0, 0) };
    let begin = |how: u32, target: u64, ms: i32, back: *mut i32| {
        let mut state: Box<State> = Box::new(unsafe { std::mem::zeroed() });
        unsafe { RpcAsyncInitializeHandle(&mut *state, size_of::<State>() as u32) };
        state.how = how;
        state.told[0] = target;
        let place = &raw mut *state;
        let begun =
            guard(|| unsafe { NdrAsyncClientCall(description, format, place, handle, ms, back) });
        check("begun", begun.is_ok(), true);
        state
    };
    let end = |state: &mut State| {
        let mut returned = 0;
        (
            unsafe { RpcAsyncCompleteCall(state, &mut returned) },
            returned,
        )
    };
    let mut back = 0;
    let mut state = begin(BY_EVENT, event, 300, &mut back);
    check(
        "not yet",
        unsafe { RpcAsyncGetCallStatus(&mut *state) },
        997,
    );
    check("told", unsafe { WaitForSingleObject(event, 10_000) }, 0);
    check("ended", end(&mut state), (0, 900));
    check("what it leaves", back, 600);
    let mut state = begin(BY_FUNCTION, told as *const () as u64, 7, &mut back);
    let limit = Instant::now() + Duration::from_secs(10);
    while TOLD.load(Relaxed) == 0 && Instant::now() < limit {
        thread::sleep(Duration::from_millis(10));
    }
    check("told with a function", TOLD.load(Relaxed), 1);
    check("the server gives up", end(&mut state).0, 1234);
    let mut state = begin(0, 0, 200, &mut back);
    check(
        "cancelled",
        unsafe { RpcAsyncCancelCall(&mut *state, 1) },
        0,
    );
    check("its error", end(&mut state).0, 1818);
    unsafe { CloseHandle(event) };
}

fn through_the_mapper(table: &Table) {
    println!("without knowing where it is:");
    for text in ["ncalrpc:", "ncacn_np:", "ncacn_ip_tcp:127.0.0.1"] {
        let binding = Binding::new(text);
        let found = unsafe { RpcEpResolveBinding(binding.0, table.description.interface) };
        check(text, found, 0);
        if found != 0 {
            // So that it is known whether it is the service that is missing.
            let asked = Command::new("sc").args(["query", "RpcEptMapper"]).status();
            println!("  {asked:?}");
        }
        println!("  it is {}", binding.text());
        check("it answers", add_there(table, &binding, 2, 3), Ok((5, 6)));
    }
    let missing = Table::new(MISSING);
    let binding = Binding::new("ncalrpc:");
    let found = unsafe { RpcEpResolveBinding(binding.0, missing.description.interface) };
    check("one that is not there", found, 1753);
}

fn wait_for_server() {
    let limit = Instant::now() + Duration::from_secs(20);
    let binding = Binding::own();
    while unsafe { RpcMgmtIsServerListening(binding.0) } != 0 && Instant::now() < limit {
        thread::sleep(Duration::from_millis(20));
    }
    let found = unsafe { RpcMgmtIsServerListening(binding.0) };
    check("the server listens", found, 0);
}

fn without_server(table: &Table) {
    println!("the server ends:");
    let mut server = itself("server");
    wait_for_server();
    let binding = Binding::own();
    check("it answers", add_there(table, &binding, 1, 2), Ok((3, 2)));
    server.kill().unwrap();
    server.wait().unwrap();
    let found = add_there(table, &binding, 1, 2);
    check("it does not", found, Err(1722));
    let other = Binding::new("ncalrpc:");
    let found = unsafe { RpcEpResolveBinding(other.0, table.description.interface) };
    check("and it has been forgotten", found, 1753);
    let mut server = itself("server");
    wait_for_server();
    // The same binding is good for the new one.
    check("another one", add_there(table, &binding, 1, 2), Ok((3, 2)));
    check("it stops", simple(table, &binding, number::STOP, 0), Ok(0));
    check("and ends well", server.wait().unwrap().success(), true);
    // A bad address is a failure of the server, which the library does not hide.
    let mut server = itself("server");
    wait_for_server();
    let found = simple(table, &binding, number::FAIL, 1);
    check("a bad address", found, Err(1726));
    check("ends the server", server.wait().unwrap().success(), false);
}

fn main() -> ExitCode {
    // So that it is linked.
    std::hint::black_box(__C_specific_handler as *const ());
    match env::args().nth(1).as_deref() {
        Some("server") => return serve(),
        Some("leaves") => {
            let (table, binding) = (Table::new(INTERFACE), Binding::own());
            let is_good = open_there(table, &binding).is_ok_and(|context| context != 0);
            // Without closing anything.
            std::process::exit(if is_good { 0 } else { 1 });
        }
        _ => {}
    }
    let table = Table::new(INTERFACE);
    let mut server = itself("server");
    wait_for_server();
    usual(table);
    errors(table);
    contexts(table);
    that_end_later(table);
    through_the_mapper(table);
    let stopped = simple(table, &Binding::own(), number::STOP, 0);
    check("the server stops", stopped, Ok(0));
    check("and ends well", server.wait().unwrap().success(), true);
    without_server(table);
    println!("remote calls: {} wrong", WRONG.load(Relaxed));
    ExitCode::SUCCESS
}
