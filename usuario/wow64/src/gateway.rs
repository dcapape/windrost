//! The doors between both kinds of code. 32-bit code calls a *gateway*, which goes into 64-bit mode and
//! arrives at `gate`; 64-bit code calls a *trampoline*, which arrives at `callback`. Both are made at run
//! time, one for each function, and only say which one it is.

use crate::com::{self, Hold};
use crate::convert::{Arguments, arguments_32};
use crate::signatures::{Code, Signature, callback as callback_signature};
use crate::{low, read, write};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::nt::{CURRENT_PROCESS, memory};
use comun::user::Lock;
use core::arch::{global_asm, naked_asm};

/// The registers of the 32-bit code that called, which are restored when returning to it. `gate_entry`
/// repeats the positions.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Where it was called from. Before returning, where it will be.
    pub esp: u32,
    pub ebp: u32,
    pub ebx: u32,
    pub esi: u32,
    pub edi: u32,
    pub record: u32,
    pub ecx: u32,
    pub edx: u32,
    /// Where it returns to.
    pub eip: u32,
    /// The result is `value`, and not a whole number.
    pub is_float: u32,
    pub value: f64,
}

/// Distance from the stack of `gate_entry`, when it calls, to its `Frame`.
const FRAME: u64 = 0x20;

/// A call from 32-bit code.
pub struct Call<'a> {
    pub frame: &'a mut Frame,
    /// Where its arguments start.
    at: u32,
    /// The function of the same name of a 64-bit DLL, or zero.
    pub target: u64,
    pub name: &'static str,
}

impl Call<'_> {
    pub fn argument(&self, index: usize) -> u32 {
        // SAFETY: the caller put them on its stack.
        unsafe { read(self.at + index as u32 * 4) }
    }

    /// With its sign.
    pub fn signed(&self, index: usize) -> u64 {
        self.argument(index) as i32 as u64
    }

    pub fn long(&self, index: usize) -> u64 {
        self.argument(index) as u64 | (self.argument(index + 1) as u64) << 32
    }

    /// Where the argument is.
    pub fn place(&self, index: usize) -> u32 {
        self.at + index as u32 * 4
    }
}

/// A function that is written here. The result goes in EAX and EDX.
pub type Own = unsafe fn(&mut Call) -> u64;

enum Kind {
    Function(&'static Signature),
    /// How many places it takes off the stack.
    Own(Own, usize),
    /// A method, by its place in the table of its object.
    Method(usize, &'static Signature),
}

struct Record {
    target: u64,
    kind: Kind,
    name: &'static str,
}

/// Memory that can be run, in pieces of 32 bytes.
pub fn piece(code: &[u8]) -> u32 {
    const SIZE: u32 = 32;
    const CHUNK: u32 = 0x1_0000;
    static FREE: Lock<(u32, u32)> = Lock::new((0, 0));
    let mut free = FREE.lock();
    if free.1 == 0 {
        let (mut base, mut size) = (0, CHUNK as u64);
        // SAFETY: the pointers are valid during the call.
        let status = unsafe {
            crate::NtAllocateVirtualMemory(
                CURRENT_PROCESS,
                &mut base,
                0,
                &mut size,
                memory::RESERVE | memory::COMMIT,
                memory::EXECUTE_READ_WRITE,
            )
        };
        assert!(status.is_success(), "sin memoria para las pasarelas");
        *free = (low(base), CHUNK);
    }
    let at = free.0;
    *free = (at + SIZE, free.1 - SIZE);
    // SAFETY: the piece is no one else's, and the code fits.
    unsafe { (at as u64 as *mut u8).copy_from_nonoverlapping(code.as_ptr(), code.len()) };
    at
}

/// The gateways by what they call, and what each one is.
struct Known {
    gateways: BTreeMap<(u64, &'static str), u32>,
    records: BTreeMap<u32, &'static Record>,
    /// The trampolines, by the 32-bit function and its signature, and the other way around.
    trampolines: BTreeMap<(u32, &'static str), u64>,
    originals: BTreeMap<u64, u32>,
}

static KNOWN: Lock<Known> = Lock::new(Known {
    gateways: BTreeMap::new(),
    records: BTreeMap::new(),
    trampolines: BTreeMap::new(),
    originals: BTreeMap::new(),
});

fn gateway(target: u64, name: &'static str, kind: Kind) -> u32 {
    if let Some(&at) = KNOWN.lock().gateways.get(&(target, name)) {
        return at;
    }
    let record: &'static Record = Box::leak(Box::new(Record { target, kind, name }));
    // mov eax, record; jmp far 0x33:gate_entry. The address of this DLL is below 4 GB, like all.
    let mut code = [0xB8, 0, 0, 0, 0, 0xEA, 0, 0, 0, 0, 0x33, 0];
    code[1..5].copy_from_slice(&low(record as *const Record as u64).to_le_bytes());
    code[6..10].copy_from_slice(&low(gate_entry as *const () as u64).to_le_bytes());
    let at = piece(&code);
    let mut known = KNOWN.lock();
    known.gateways.insert((target, name), at);
    known.records.insert(at, record);
    at
}

/// The address that 32-bit code can call for a 64-bit function.
pub fn to_function(target: u64, name: &'static str, signature: &'static Signature) -> u32 {
    gateway(target, name, Kind::Function(signature))
}

/// The same for a method of the objects of 64 bits.
pub fn to_method(index: usize, name: &'static str, signature: &'static Signature) -> u32 {
    gateway(0, name, Kind::Method(index, signature))
}

/// The same for one that is written here. `places` is how many it takes off the stack.
pub fn to_own(target: u64, name: &'static str, function: Own, places: usize) -> u32 {
    gateway(target, name, Kind::Own(function, places))
}

/// The address that 64-bit code can call for a 32-bit function with that signature.
pub fn trampoline(function: u32, name: &'static str) -> u64 {
    // Some take numbers that are not addresses, like `SIG_DFL` or the identifier of a string.
    if function < 0x1_0000 || function > i32::MAX as u32 {
        return function as i32 as u64;
    }
    {
        let known = KNOWN.lock();
        // A Windows function is called directly.
        if let Some(Record {
            target,
            kind: Kind::Function(_),
            ..
        }) = known.records.get(&function)
        {
            return *target;
        }
        if let Some(&at) = known.trampolines.get(&(function, name)) {
            return at;
        }
    }
    let Some(signature) = callback_signature(name) else {
        return function as u64;
    };
    let at = make_trampoline(Back {
        function: Place::At(function),
        name,
        signature,
    });
    let mut known = KNOWN.lock();
    known.trampolines.insert((function, name), at);
    known.originals.insert(at, function);
    at
}

/// The address that goes in the table of an object of 64 bits for a method of one of 32.
pub fn method_trampoline(index: usize, name: &'static str, signature: &'static Signature) -> u64 {
    make_trampoline(Back {
        function: Place::Method(index),
        name,
        signature,
    })
}

fn make_trampoline(back: Back) -> u64 {
    let record: &'static Back = Box::leak(Box::new(back));
    // mov r10, record; mov r11, callback_entry; jmp r11
    let mut code = [0; 23];
    code[..2].copy_from_slice(&[0x49, 0xBA]);
    code[2..10].copy_from_slice(&(record as *const Back as u64).to_le_bytes());
    code[10..12].copy_from_slice(&[0x49, 0xBB]);
    code[12..20].copy_from_slice(&(callback_entry as *const () as u64).to_le_bytes());
    code[20..].copy_from_slice(&[0x41, 0xFF, 0xE3]);
    piece(&code) as u64
}

/// The 32-bit function of a trampoline, if it is one.
pub fn behind(trampoline: u64) -> Option<u32> {
    KNOWN.lock().originals.get(&trampoline).copied()
}

/// What 32-bit code sees of a function that Windows gives it: its own, if it was, or a gateway.
pub fn original(function: u64, name: &'static str) -> u32 {
    if function < 0x1_0000 || function > i32::MAX as u64 {
        return function as u32;
    }
    if let Some(&own) = KNOWN.lock().originals.get(&function) {
        return own;
    }
    match callback_signature(name) {
        Some(signature) => to_function(function, name, signature),
        None => function as u32,
    }
}

unsafe extern "C" {
    /// The end of `gate_entry`.
    fn gate_end();
}

/// Where the code that calls `gate` is.
pub fn gate_range() -> [u64; 2] {
    [gate_entry as *const () as u64, gate_end as *const () as u64]
}

/// The registers of the 32-bit code that called, from the stack of `gate_entry`.
pub fn frame_at(stack: u64) -> *mut Frame {
    (stack + FRAME) as *mut Frame
}

// Going back to 32-bit code is a far jump and not a `retfq`: with SMAP, QEMU until 9.1 reads the stack of a
// `retfq` between two places of a program as if it were the kernel, and it never ends.
global_asm!(
    ".globl gate_entry",
    "gate_entry:",
    // The top half of the registers is not guaranteed when coming from 32-bit code.
    "mov esp, esp",
    "mov eax, eax",
    "mov r11, rsp",
    "and rsp, -16",
    "sub rsp, 0x60",
    "mov [rsp + 0x20], r11d",
    "mov [rsp + 0x24], ebp",
    "mov [rsp + 0x28], ebx",
    "mov [rsp + 0x2C], esi",
    "mov [rsp + 0x30], edi",
    "mov [rsp + 0x34], eax",
    "mov [rsp + 0x38], ecx",
    "mov [rsp + 0x3C], edx",
    "mov r11d, [r11]",
    "mov [rsp + 0x40], r11d",
    "mov dword ptr [rsp + 0x44], 0",
    "cld",
    "lea rcx, [rsp + 0x20]",
    "call {gate}",
    "cmp dword ptr [rsp + 0x44], 0",
    "je 2f",
    "fld qword ptr [rsp + 0x48]",
    "2:",
    "mov rdx, rax",
    "shr rdx, 32",
    "mov ebp, [rsp + 0x24]",
    "mov ebx, [rsp + 0x28]",
    "mov esi, [rsp + 0x2C]",
    "mov edi, [rsp + 0x30]",
    "mov ecx, [rsp + 0x38]",
    "mov r11d, [rsp + 0x40]",
    "mov r10d, [rsp + 0x20]",
    "mov rsp, r10",
    "mov [rsp - 8], r11d",
    "mov dword ptr [rsp - 4], 0x23",
    "jmp fword ptr [rsp - 8]",
    ".globl gate_end",
    "gate_end:",
    "int3",
    gate = sym gate,
);

unsafe extern "C" {
    fn gate_entry();
}

/// To see what a program does: with `WOW64_TRACE=1` when it is built it writes each call, and with
/// `WOW64_TRACE=last`, the last ones before an exception or the end.
pub const TRACED: bool = option_env!("WOW64_TRACE").is_some();

static LAST_CALLS: Lock<alloc::collections::VecDeque<alloc::string::String>> =
    Lock::new(alloc::collections::VecDeque::new());

/// Writes the last calls, and why.
pub fn show_last(why: &str) {
    if TRACED {
        let calls = core::mem::take(&mut *LAST_CALLS.lock());
        for call in calls {
            crate::report(&call);
        }
        crate::report(why);
    }
}

fn trace(name: &str, from: u32, at: u32) {
    /// Those that are called all the time and say little.
    const MANY: [&str; 34] = [
        "Fls",
        "getenv",
        "_get_output",
        "Enter",
        "Leave",
        "Tls",
        "Heap",
        "Interlocked",
        "malloc",
        "free",
        "calloc",
        "realloc",
        "mem",
        "str",
        "wcs",
        "_lock",
        "_unlock",
        "__dllonexit",
        "_errno",
        "GetLastError",
        "SetLastError",
        "tow",
        "tol",
        "is",
        "GetCurrent",
        "QueryPerf",
        "fput",
        "fget",
        "fread",
        "lstr",
        "MultiByte",
        "WideChar",
        "_wcs",
        "_str",
    ];
    const ENDS: [&str; 8] = [
        "MessageBoxA",
        "MessageBoxW",
        "exit",
        "_exit",
        "abort",
        "ExitProcess",
        "TerminateProcess",
        "FatalAppExitW",
    ];
    const MOST: usize = 500;
    if MANY.iter().any(|one| name.starts_with(one)) {
        return;
    }
    let arguments: [u32; 4] = unsafe { read(at) };
    let id = crate::thread::id();
    let mut text = alloc::format!("#{id} {name} {arguments:x?} {from:x}");
    for one in arguments.iter().filter_map(|&at| text_at(at)) {
        text += &alloc::format!(" {one:?}");
    }
    if option_env!("WOW64_TRACE") != Some("last") {
        return crate::report(&text);
    }
    let mut calls = LAST_CALLS.lock();
    if calls.len() == MOST {
        calls.pop_front();
    }
    calls.push_back(text);
    drop(calls);
    let code = arguments[(name == "TerminateProcess") as usize];
    if ENDS.contains(&name) && (code != 0 || name.starts_with("Message")) {
        show_last(&returns_in(at - 4));
    }
}

/// What is at an address, if it looks like a text, of any of the two kinds.
fn text_at(at: u32) -> Option<alloc::string::String> {
    const LEAST: usize = 3;
    if at < 0x1_0000 {
        return None;
    }
    let mut units = [0u16; 60];
    let mut count = 0u64;
    // It may end in the middle, where what comes after is not there.
    for size in [size_of_val(&units), 16] {
        // SAFETY: the kernel checks where it reads.
        let status = unsafe {
            let to = units.as_mut_ptr() as u64;
            crate::NtReadVirtualMemory(CURRENT_PROCESS, at as u64, to, size as u64, &mut count)
        };
        if status.is_success() {
            break;
        }
    }
    let units = core::hint::black_box(units);
    let bytes: alloc::vec::Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    let is_seen = |unit: u16| (0x20..0x7F).contains(&unit);
    let wide = units.iter().take_while(|&&unit| is_seen(unit)).count();
    if wide >= LEAST {
        return Some(alloc::string::String::from_utf16_lossy(&units[..wide]));
    }
    let narrow = bytes
        .iter()
        .take_while(|&&byte| is_seen(byte as u16))
        .count();
    (narrow >= LEAST).then(|| alloc::string::String::from_utf8_lossy(&bytes[..narrow]).into())
}

/// The module of an address, and where in it.
pub fn place_name(at: u32) -> alloc::string::String {
    unsafe extern "system" {
        fn RtlPcToFileHeader(pc: u64, base: *mut u64) -> u64;
    }
    let mut base = 0;
    // SAFETY: a loaded module has its headers, and its export table says its name.
    unsafe {
        if RtlPcToFileHeader(at as u64, &mut base) == 0 {
            return alloc::format!("{at:x}");
        }
        let base = base as u32;
        let headers = base + read::<u32>(base + 0x3C);
        const IS_64: u16 = 0x20B;
        let more = if read::<u16>(headers + 24) == IS_64 {
            16
        } else {
            0
        };
        let exports: u32 = read(headers + 0x78 + more);
        let name = if exports == 0 {
            "el programa".into()
        } else {
            let name: u32 = read(base + exports + 12);
            alloc::string::String::from_utf8_lossy(crate::bytes(base + name)).into_owned()
        };
        alloc::format!("{name}+{:x}", at - base)
    }
}

/// What in a stack looks like a place of the program.
pub fn returns_in(at: u32) -> alloc::string::String {
    unsafe extern "system" {
        fn RtlPcToFileHeader(pc: u64, base: *mut u64) -> u64;
    }
    let mut text = alloc::string::String::from("pila:");
    let end = crate::thread::stack_top().min(at + 0x1000);
    for at in (at..end).step_by(4) {
        let mut base = 0;
        // SAFETY: the stack is mapped up to its end.
        let value = unsafe { read::<u32>(at) };
        if value > 0x1_0000 && unsafe { RtlPcToFileHeader(value as u64, &mut base) } != 0 {
            text += &alloc::format!(" {base:x}+{:x}", value - base as u32);
        }
    }
    text
}

/// 32-bit code calls a Windows function.
unsafe extern "system" fn gate(frame: &mut Frame) -> u64 {
    // SAFETY: the gateway put it there.
    let record = unsafe { &*(frame.record as u64 as *const Record) };
    let at = frame.esp + 4;
    if TRACED {
        trace(record.name, frame.eip, at);
    }
    let result = match record.kind {
        Kind::Own(function, places) => {
            frame.esp = at + places as u32 * 4;
            let mut call = Call {
                frame,
                at,
                target: record.target,
                name: record.name,
            };
            unsafe { function(&mut call) }
        }
        Kind::Function(signature) | Kind::Method(_, signature) => unsafe {
            let mut arguments = Arguments::new(signature, at, record.name);
            let taken = match signature.is_cdecl {
                true => 0,
                false => arguments.places,
            };
            frame.esp = at + taken as u32 * 4;
            match arguments.refusal {
                Some(result) => result as u64,
                None => {
                    let mut float = 0.0;
                    let values = &arguments.values;
                    let target = match record.kind {
                        Kind::Method(index, _) => crate::com::method_64(*values.as_ptr(), index),
                        _ => record.target,
                    };
                    let result = call_64(target, values.as_ptr(), values.len(), &mut float);
                    for (index, code) in signature.parameters.iter().enumerate() {
                        if let Code::File = code {
                            let value = *arguments.values.as_ptr().add(index);
                            crate::crt::file_used(value, record.name);
                        }
                    }
                    arguments.finish(result, signature.gives_hresult);
                    match signature.result {
                        Code::File => crate::crt::file_32(result) as u64,
                        Code::Double => {
                            frame.is_float = 1;
                            frame.value = float;
                            0
                        }
                        Code::Float => {
                            frame.is_float = 1;
                            frame.value = f32::from_bits(float.to_bits() as u32) as f64;
                            0
                        }
                        Code::Callback(name) => original(result, name) as u64,
                        Code::Interface(name) => {
                            com::to_32(result, name, Hold::Given, &mut Vec::new()) as u64
                        }
                        Code::Shadow(layout) => crate::convert::shadow(layout, result) as u64,
                        // EDX is not part of the others.
                        Code::Long => result,
                        _ => result as u32 as u64,
                    }
                }
            }
        },
    };
    crate::convert::show_results();
    crate::thread::show_error();
    result
}

/// Calls a 64-bit function with as many arguments as needed. They go in both kinds of registers, so that
/// it does not matter which are `double`.
#[unsafe(naked)]
pub unsafe extern "system" fn call_64(
    function: u64,
    arguments: *const u64,
    count: usize,
    float: *mut f64,
) -> u64 {
    naked_asm!(
        ".seh_proc {this}",
        "push rbp",
        ".seh_pushreg rbp",
        "push rsi",
        ".seh_pushreg rsi",
        "push rdi",
        ".seh_pushreg rdi",
        "push rbx",
        ".seh_pushreg rbx",
        "sub rsp, 8",
        ".seh_stackalloc 8",
        "mov rbp, rsp",
        ".seh_setframe rbp, 0",
        ".seh_endprologue",
        "mov rax, rcx",
        "mov rbx, r9",
        "mov rsi, rdx",
        "mov rcx, r8",
        // At least the four that go in registers, and an even number.
        "lea r8, [rcx + 5]",
        "and r8, -2",
        "shl r8, 3",
        "sub rsp, r8",
        "mov rdi, rsp",
        "rep movsq",
        "mov rcx, [rsp]",
        "mov rdx, [rsp + 8]",
        "mov r8, [rsp + 16]",
        "mov r9, [rsp + 24]",
        "movq xmm0, rcx",
        "movq xmm1, rdx",
        "movq xmm2, r8",
        "movq xmm3, r9",
        "call rax",
        "movsd qword ptr [rbx], xmm0",
        "lea rsp, [rbp + 8]",
        "pop rbx",
        "pop rdi",
        "pop rsi",
        "pop rbp",
        "ret",
        ".seh_endproc",
        this = sym call_64,
    )
}

enum Place {
    At(u32),
    /// In the table of its object, which is the first argument.
    Method(usize),
}

/// What a trampoline calls.
struct Back {
    function: Place,
    name: &'static str,
    signature: &'static Signature,
}

/// The function and its arguments.
#[unsafe(naked)]
unsafe extern "system" fn callback_entry() {
    naked_asm!(
        "mov [rsp + 8], rcx",
        "mov [rsp + 16], rdx",
        "mov [rsp + 24], r8",
        "mov [rsp + 32], r9",
        "sub rsp, 0x48",
        "movsd qword ptr [rsp + 0x20], xmm0",
        "movsd qword ptr [rsp + 0x28], xmm1",
        "movsd qword ptr [rsp + 0x30], xmm2",
        "movsd qword ptr [rsp + 0x38], xmm3",
        "mov rcx, r10",
        "lea rdx, [rsp + 0x50]",
        "lea r8, [rsp + 0x20]",
        "call {callback}",
        "add rsp, 0x48",
        "ret",
        callback = sym callback,
    )
}

/// Windows calls a function of the program.
unsafe extern "system" fn callback(back: &Back, values: *const u64, floats: *const u64) -> u64 {
    unsafe {
        let function = match back.function {
            Place::At(function) => function,
            Place::Method(index) => {
                let mut converted = arguments_32(back.signature, values, floats);
                let function = crate::com::method_32(converted.places[0], index);
                let result = call_32(function, &converted.places);
                converted.finish(result, back.signature.gives_hresult);
                return match back.signature.result {
                    Code::Long => result,
                    Code::Signed => result as i32 as u64,
                    _ => result as u32 as u64,
                };
            }
        };
        if back.name == "WNDPROC" || back.name == "DLGPROC" {
            let value = |index| *values.add(index);
            return crate::messages::to_program(
                function,
                value(0),
                value(1) as u32,
                value(2),
                value(3),
            );
        }
        if back.name.starts_with("HOOKPROC:") {
            let value = |index| *values.add(index);
            let code = value(0) as u32;
            return crate::messages::hook(back.name, function, code, value(1), value(2));
        }
        let mut converted = arguments_32(back.signature, values, floats);
        let result = call_32(function, &converted.places);
        converted.finish(result, back.signature.gives_hresult);
        match back.signature.result {
            Code::Long => result,
            Code::Signed => result as i32 as u64,
            Code::Callback(name) => trampoline(result as u32, name),
            Code::Interface(name) => com::to_64(result as u32, name, Hold::Given, &mut Vec::new()),
            Code::Shadow(_) => crate::convert::shadowed(result as u32),
            _ => result as u32 as u64,
        }
    }
}

/// Places of the code that returns from 32 to 64 bits.
struct Returns {
    /// For functions: whoever they are, they keep EBX.
    usual: u32,
    /// For the pieces of a function, which keep nothing but the stack.
    piece: u32,
}

static RETURNS: Lock<Option<&'static Returns>> = Lock::new(None);

fn returns() -> &'static Returns {
    if let Some(known) = *RETURNS.lock() {
        return known;
    }
    let jump = |to: u64| {
        let mut code = [0xEA, 0, 0, 0, 0, 0x33, 0];
        code[1..5].copy_from_slice(&low(to).to_le_bytes());
        piece(&code)
    };
    let new = Box::leak(Box::new(Returns {
        usual: jump(back_by_ebx as *const () as u64),
        piece: jump(back_by_esp as *const () as u64),
    }));
    *RETURNS.lock() = Some(new);
    new
}

unsafe extern "C" {
    fn back_by_ebx();
    fn back_by_esp();
}

global_asm!(
    // rcx: function; rdx: arguments; r8: how many; r9: where it returns; [rsp + 0x28]: its EBP, or zero.
    "enter_32:",
    "push rbp",
    "push rbx",
    "push rsi",
    "push rdi",
    "push r12",
    "push r13",
    "push r14",
    "push r15",
    "sub rsp, 0x28",
    "movaps [rsp], xmm6",
    "movaps [rsp + 0x10], xmm7",
    "mov eax, [rsp + 0x90]",
    "mov rbx, rsp",
    "mov r10, rcx",
    "mov r11, r9",
    "lea rcx, [r8 * 4]",
    "sub rsp, rcx",
    "and rsp, -16",
    // So that a piece of a function finds its own way back.
    "test rax, rax",
    "je 3f",
    "sub rsp, 16",
    "mov [rsp], rbx",
    "3:",
    "mov rsi, rdx",
    "mov rdi, rsp",
    "mov rcx, r8",
    "rep movsd",
    "sub rsp, 4",
    "mov [rsp], r11d",
    "mov ebp, eax",
    "xor eax, eax",
    "xor ecx, ecx",
    "xor edx, edx",
    "mov [rsp - 8], r10d",
    "mov dword ptr [rsp - 4], 0x23",
    "jmp fword ptr [rsp - 8]",
    ".globl back_by_esp",
    "back_by_esp:",
    "mov esp, esp",
    "mov rbx, [rsp]",
    ".globl back_by_ebx",
    "back_by_ebx:",
    "mov ebx, ebx",
    "mov rsp, rbx",
    "mov eax, eax",
    "shl rdx, 32",
    "or rax, rdx",
    "cld",
    "movaps xmm6, [rsp]",
    "movaps xmm7, [rsp + 0x10]",
    "add rsp, 0x28",
    "pop r15",
    "pop r14",
    "pop r13",
    "pop r12",
    "pop rdi",
    "pop rsi",
    "pop rbx",
    "pop rbp",
    "ret",
    // rcx: `Frame` with the registers. It does not return.
    "resume_32:",
    "mov ebp, [rcx + 4]",
    "mov ebx, [rcx + 8]",
    "mov esi, [rcx + 12]",
    "mov edi, [rcx + 16]",
    "mov rax, rdx",
    "mov r10d, [rcx]",
    "mov r11d, [rcx + 32]",
    "mov rsp, r10",
    "mov [rsp - 8], r11d",
    "mov dword ptr [rsp - 4], 0x23",
    "jmp fword ptr [rsp - 8]",
);

unsafe extern "system" {
    fn enter_32(function: u64, arguments: *const u32, count: usize, back: u32, ebp: u32) -> u64;
    /// Continues in 32-bit code with those registers and that EAX.
    fn resume_32(frame: *const Frame, eax: u64) -> !;
}

/// Calls a 32-bit function, which can be `stdcall` or `cdecl`. It returns EDX and EAX.
pub unsafe fn call_32(function: u32, arguments: &[u32]) -> u64 {
    let (start, count) = (arguments.as_ptr(), arguments.len());
    unsafe { enter_32(function as u64, start, count, returns().usual, 0) }
}

/// Calls a piece of a function, with the EBP of that function.
pub unsafe fn call_piece(function: u32, ebp: u32) -> u32 {
    let nothing = core::ptr::null();
    unsafe { enter_32(function as u64, nothing, 0, returns().piece, ebp) as u32 }
}

/// Leaves everything and continues in 32-bit code.
pub unsafe fn resume(frame: &Frame, eax: u32) -> ! {
    unsafe { resume_32(frame, eax as u64) }
}

/// Registers for `resume`.
pub fn place(eip: u32, esp: u32, ebp: u32) -> Frame {
    Frame {
        esp,
        ebp,
        ebx: 0,
        esi: 0,
        edi: 0,
        record: 0,
        ecx: 0,
        edx: 0,
        eip,
        is_float: 0,
        value: 0.0,
    }
}

/// Writes at a 32-bit address, if there is one.
pub unsafe fn give<T>(at: u32, value: T) {
    if at != 0 {
        unsafe { write(at, value) };
    }
}
