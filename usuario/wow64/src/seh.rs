//! Exceptions in 32-bit code. There, each function that wants them puts itself on a list that starts at
//! `fs:[0]`, and not in a table of the image.

use crate::gateway::{self, Call, Frame, call_32, call_piece, frame_at, place, resume};
use crate::thread::{NOBODY, teb, teb_32, teb_64};
use crate::{NtContinue, NtRaiseException, low, read, write};
use alloc::vec::Vec;
use comun::nt::{Context, ExceptionRecord, Status};
use comun::user::Lock;
use comun::wow64::CODE_32;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const SCRATCH: u32 = ExceptionRecord::UNWINDING | ExceptionRecord::EXIT_UNWIND;

// Answers of a handler.
pub const CONTINUE_EXECUTION: u32 = 0;
pub const CONTINUE_SEARCH: u32 = 1;
const COLLIDED: u32 = 3;
// Answers of a filter.
const FILTER_CONTINUES: i32 = -1;
const FILTER_HANDLES: i32 = 1;

/// `EXCEPTION_RECORD` in 32 bits.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Record {
    pub code: u32,
    pub flags: u32,
    pub next: u32,
    pub address: u32,
    pub count: u32,
    pub parameters: [u32; 15],
}

impl Record {
    fn new(own: &ExceptionRecord) -> Self {
        Self {
            code: own.code,
            flags: own.flags,
            next: 0,
            address: own.address as u32,
            count: own.parameter_count.min(15),
            parameters: own.parameters.map(|one| one as u32),
        }
    }

    fn widen(&self) -> ExceptionRecord {
        ExceptionRecord {
            code: self.code,
            flags: self.flags,
            next: 0,
            address: self.address as u64,
            parameter_count: self.count.min(15),
            reserved: 0,
            parameters: self.parameters.map(|one| one as u64),
        }
    }
}

/// `CONTEXT` in 32 bits.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Registers {
    pub flags: u32,
    debug: [u32; 6],
    /// `FLOATING_SAVE_AREA`: control, status, tags, where the last one was, and the registers.
    float: [u32; 7],
    float_registers: [u8; 80],
    float_state: u32,
    /// GS, FS, ES and DS.
    segments: [u32; 4],
    pub edi: u32,
    pub esi: u32,
    pub ebx: u32,
    pub edx: u32,
    pub ecx: u32,
    pub eax: u32,
    pub ebp: u32,
    pub eip: u32,
    cs: u32,
    eflags: u32,
    pub esp: u32,
    ss: u32,
    /// In the format of `fxsave`.
    extended: [u8; 512],
}

const _: () = assert!(size_of::<Registers>() == 716);
const _: () = assert!(size_of::<Record>() == 80);

impl Registers {
    const ALL: u32 = 0x1_003F;
    /// The ones that `fxsave` has after the eight of x87 and SSE are not of this mode.
    const LEGACY: usize = 160 + 8 * 16;

    pub fn new(own: &Context) -> Self {
        let register = |index: usize| own.registers[index] as u32;
        let word = |at: usize| u16::from_le_bytes([own.float[at], own.float[at + 1]]);
        let mut extended = [0; 512];
        extended[..Self::LEGACY].copy_from_slice(&own.float[..Self::LEGACY]);
        extended[24..28].copy_from_slice(&own.mxcsr.to_le_bytes());
        let mut float_registers = [0; 80];
        for index in 0..8 {
            float_registers[index * 10..][..10]
                .copy_from_slice(&own.float[32 + index * 16..][..10]);
        }
        // `fxsave` only says which ones are in use: two bits for each one, all ones if it is empty.
        let tags = (0..8)
            .filter(|bit| own.float[4] & 1 << bit == 0)
            .fold(0u32, |tags, bit| tags | 3 << (bit * 2));
        Self {
            flags: Self::ALL,
            debug: own.debug.map(|one| one as u32),
            float: [
                0xFFFF_0000 | word(0) as u32,
                0xFFFF_0000 | word(2) as u32,
                0xFFFF_0000 | tags,
                0,
                0,
                0,
                0,
            ],
            float_registers,
            float_state: 0,
            segments: [0x2B, 0x5B, 0x2B, 0x2B],
            edi: register(7),
            esi: register(6),
            ebx: register(3),
            edx: register(2),
            ecx: register(1),
            eax: register(0),
            ebp: register(5),
            eip: own.rip as u32,
            cs: CODE_32 as u32,
            eflags: own.rflags,
            esp: register(Context::RSP),
            ss: 0x2B,
            extended,
        }
    }

    /// Changes what it has in the 64-bit one.
    pub fn apply(&self, own: &mut Context) {
        const CONTROL: u32 = 1;
        const INTEGER: u32 = 2;
        const FLOAT: u32 = 8;
        const DEBUG: u32 = 0x10;
        const EXTENDED: u32 = 0x20;
        let mut set = |index: usize, value: u32| own.registers[index] = value as u64;
        if self.flags & INTEGER != 0 {
            set(0, self.eax);
            set(1, self.ecx);
            set(2, self.edx);
            set(3, self.ebx);
            set(6, self.esi);
            set(7, self.edi);
        }
        if self.flags & CONTROL != 0 {
            set(5, self.ebp);
            set(Context::RSP, self.esp);
            own.rip = self.eip as u64;
            own.cs = CODE_32;
            own.rflags = self.eflags;
        }
        if self.flags & EXTENDED != 0 {
            own.float[..Self::LEGACY].copy_from_slice(&self.extended[..Self::LEGACY]);
            own.mxcsr = u32::from_le_bytes([
                self.extended[24],
                self.extended[25],
                self.extended[26],
                self.extended[27],
            ]);
        }
        if self.flags & FLOAT != 0 {
            // What changes here is almost always the control, to continue.
            own.float[..2].copy_from_slice(&(self.float[0] as u16).to_le_bytes());
            own.float[2..4].copy_from_slice(&(self.float[1] as u16).to_le_bytes());
        }
        if self.flags & DEBUG != 0 {
            own.debug = self.debug.map(|one| one as u64);
        }
    }

    /// Those of the code that has called, as they will be when returning.
    fn of_caller(frame: &Frame) -> Context {
        let mut own = empty();
        let registers = [
            0, frame.ecx, frame.edx, frame.ebx, frame.esp, frame.ebp, frame.esi,
        ];
        for (to, from) in own.registers.iter_mut().zip(registers) {
            *to = from as u64;
        }
        own.registers[7] = frame.edi as u64;
        own.rip = frame.eip as u64;
        own
    }
}

/// A `CONTEXT` of 32-bit code with the current floating point.
fn empty() -> Context {
    // SAFETY: everything in it is a number.
    let mut own: Context = unsafe { core::mem::zeroed() };
    own.flags = Context::FULL;
    own.cs = CODE_32;
    (own.ds, own.es, own.ss) = (0x2B, 0x2B, 0x2B);
    own.rflags = 0x202;
    // SAFETY: the field has the size and the alignment.
    unsafe {
        core::arch::asm!(
            "fxsave64 [{}]",
            "stmxcsr [{}]",
            in(reg) own.float.as_mut_ptr(),
            in(reg) &raw mut own.mxcsr,
            options(nostack)
        );
    }
    own
}

/// The handlers that do not depend on the stack, by the order in which they are asked.
static VECTORED: Lock<Vec<u32>> = Lock::new(Vec::new());
/// Those that are told when someone decides that the program continues.
static CONTINUING: Lock<Vec<u32>> = Lock::new(Vec::new());
static UNHANDLED: AtomicU32 = AtomicU32::new(0);

/// `first` and the function. It returns with what it is removed.
unsafe fn add(list: &Lock<Vec<u32>>, call: &Call) -> u64 {
    let (first, function) = (call.argument(0), call.argument(1));
    let mut list = list.lock();
    let at = if first != 0 { 0 } else { list.len() };
    list.insert(at, function);
    function as u64
}

unsafe fn remove(list: &Lock<Vec<u32>>, call: &Call) -> u64 {
    let mut list = list.lock();
    let found = list.iter().position(|&one| one == call.argument(0));
    found.map(|at| list.remove(at)).is_some() as u64
}

pub unsafe fn add_vectored(call: &mut Call) -> u64 {
    unsafe { add(&VECTORED, call) }
}

pub unsafe fn remove_vectored(call: &mut Call) -> u64 {
    unsafe { remove(&VECTORED, call) }
}

pub unsafe fn add_continuing(call: &mut Call) -> u64 {
    unsafe { add(&CONTINUING, call) }
}

pub unsafe fn remove_continuing(call: &mut Call) -> u64 {
    unsafe { remove(&CONTINUING, call) }
}

pub unsafe fn set_unhandled(call: &mut Call) -> u64 {
    UNHANDLED.swap(call.argument(0), Relaxed) as u64
}

/// It ends the program, as if nobody had said anything.
pub unsafe fn unhandled(_call: &mut Call) -> u64 {
    FILTER_HANDLES as u64
}

/// The address of something that is on the stack, which is below 4 GB.
pub fn of<T>(value: &T) -> u32 {
    low(value as *const T as u64)
}

fn is_on_stack(at: u32) -> bool {
    // SAFETY: the block is always valid.
    let (limit, base) = unsafe { ((*teb_64()).stack_limit, (*teb_64()).stack_base) };
    at.is_multiple_of(4) && (limit..base - 7).contains(&(at as u64))
}

/// Looks for someone to handle an exception. `true` if it has to continue with those registers.
unsafe fn dispatch(record: &mut Record, registers: &mut Registers) -> bool {
    /// That of Delphi, which uses them for everything.
    const DELPHI: u32 = 0x0EED_FADE;
    if gateway::TRACED && record.code != DELPHI {
        unsafe { explain(record, registers) };
    }
    let pointers = [of(record), of(registers)];
    let asked = |list: &Lock<Vec<u32>>| {
        let all = list.lock().clone();
        all.into_iter().any(|one| {
            let answer = unsafe { call_32(one, &[of(&pointers)]) };
            answer as i32 == FILTER_CONTINUES
        })
    };
    let goes_on = asked(&VECTORED) || unsafe { search(record, registers) };
    if goes_on {
        asked(&CONTINUING);
    }
    goes_on
}

unsafe fn search(record: &mut Record, registers: &mut Registers) -> bool {
    unsafe {
        let mut one = read::<u32>(teb_32() + teb::EXCEPTIONS);
        while one != NOBODY && is_on_stack(one) {
            let (next, handler) = (read::<u32>(one), read::<u32>(one + 4));
            let other = 0u32;
            let answer = call_32(handler, &[of(record), one, of(registers), of(&other)]) as u32;
            if answer == CONTINUE_EXECUTION {
                return record.flags & ExceptionRecord::NONCONTINUABLE == 0;
            }
            one = next;
        }
        let filter = UNHANDLED.load(Relaxed);
        if filter == 0 {
            return false;
        }
        let pointers = [of(record), of(registers)];
        match call_32(filter, &[of(&pointers)]) as i32 {
            FILTER_CONTINUES => true,
            FILTER_HANDLES => crate::RtlExitUserProcess(record.code),
            _ => false,
        }
    }
}

/// From `ntdll.dll`.
pub unsafe extern "system" fn dispatch_hook(
    record: *mut ExceptionRecord,
    context: *mut Context,
    stack: u64,
) -> i32 {
    unsafe {
        let mut own = Record::new(&*record);
        if stack != 0 {
            // It is in 64-bit code, that 32-bit one has called.
            let caller = Registers::of_caller(&*frame_at(stack));
            let mut registers = Registers::new(&caller);
            return dispatch(&mut own, &mut registers) as i32;
        }
        let mut registers = Registers::new(&*context);
        // Those of data ones too, which go to the address where it is.
        const BREAKPOINT: u32 = 0x8000_0003;
        if own.code == BREAKPOINT {
            registers.eip = own.address;
        }
        let goes_on = dispatch(&mut own, &mut registers);
        registers.apply(&mut *context);
        goes_on as i32
    }
}

/// Raises an exception where the code that has called is.
unsafe fn raise(mut record: Record, mut context: Context) -> ! {
    unsafe {
        let mut registers = Registers::new(&context);
        if dispatch(&mut record, &mut registers) {
            registers.apply(&mut context);
            NtContinue(&context, 0);
        }
        NtRaiseException(&record.widen(), &context, 0);
        crate::RtlExitUserProcess(record.code)
    }
}

/// The same, where a function has been called.
pub unsafe fn raise_here(mut record: Record, call: &Call) -> ! {
    record.address = call.frame.eip;
    unsafe { raise(record, Registers::of_caller(call.frame)) }
}

/// `RaiseException(code, flags, count, arguments)`.
pub unsafe fn raise_exception(call: &mut Call) -> u64 {
    unsafe {
        let mut record = Record {
            code: call.argument(0) & !0x1000_0000,
            flags: call.argument(1) & ExceptionRecord::NONCONTINUABLE,
            address: call.frame.eip,
            ..Record::default()
        };
        let arguments = call.argument(3);
        if arguments != 0 {
            record.count = call.argument(2).min(15);
            for index in 0..record.count {
                record.parameters[index as usize] = read(arguments + index * 4);
            }
        }
        raise(record, Registers::of_caller(call.frame))
    }
}

/// `RtlRaiseException(record)`.
pub unsafe fn raise_record(call: &mut Call) -> u64 {
    unsafe {
        let mut record: Record = read(call.argument(0));
        record.address = call.frame.eip;
        raise(record, Registers::of_caller(call.frame))
    }
}

/// `RtlRaiseStatus(status)`.
pub unsafe fn raise_status(call: &mut Call) -> u64 {
    let record = Record {
        code: call.argument(0),
        flags: ExceptionRecord::NONCONTINUABLE,
        address: call.frame.eip,
        ..Record::default()
    };
    unsafe { raise(record, Registers::of_caller(call.frame)) }
}

/// `RtlCaptureContext(context)`.
pub unsafe fn capture(call: &mut Call) -> u64 {
    unsafe {
        write(
            call.argument(0),
            Registers::new(&Registers::of_caller(call.frame)),
        )
    };
    0
}

/// `GetThreadContext(thread, context)`. That of one that is in 64-bit code is the one that has there, and
/// not the one it had when calling.
pub unsafe fn get_context(call: &mut Call) -> u64 {
    unsafe {
        let mut own: Context = core::mem::zeroed();
        own.flags = Context::FULL | Context::DEBUG;
        let result = crate::call(call.target, &[call.signed(0), &raw mut own as u64]);
        if result as u32 != 0 {
            let flags = read::<u32>(call.argument(1));
            let mut registers = Registers::new(&own);
            registers.flags = flags;
            write(call.argument(1), registers);
        }
        result
    }
}

/// `SetThreadContext(thread, context)`.
pub unsafe fn set_context(call: &mut Call) -> u64 {
    unsafe {
        let mut own: Context = core::mem::zeroed();
        own.flags = Context::FULL | Context::DEBUG;
        let get = crate::function("kernel32.dll", "GetThreadContext");
        let address = &raw mut own as u64;
        if crate::call(get, &[call.signed(0), address]) as u32 == 0 {
            return 0;
        }
        let registers: Registers = read(call.argument(1));
        registers.apply(&mut own);
        crate::call(call.target, &[call.signed(0), address])
    }
}

/// Tells those on the list, up to `target`, that they will not be returned to, and takes them off it.
pub unsafe fn unwind(target: u32, record: Option<u32>, registers: &Registers) {
    const UNWIND: Status = Status(0xC000_0027);
    unsafe {
        let own = Record {
            code: UNWIND.0,
            address: registers.eip,
            ..Record::default()
        };
        let record = match record {
            Some(at) if at != 0 => at,
            _ => of(&own),
        };
        let mut flags = read::<u32>(record + 4) | ExceptionRecord::UNWINDING;
        if target == 0 {
            flags |= ExceptionRecord::EXIT_UNWIND;
        }
        write(record + 4, flags);
        let start = teb_32() + teb::EXCEPTIONS;
        loop {
            let one = read::<u32>(start);
            if one == target || one == NOBODY || !is_on_stack(one) {
                return;
            }
            let other = 0u32;
            let handler = read::<u32>(one + 4);
            let answer = call_32(handler, &[record, one, of(registers), of(&other)]) as u32;
            // Someone was already unwinding it: it continues from there.
            let last = match answer {
                COLLIDED if is_on_stack(read(of(&other))) => read(of(&other)),
                _ => one,
            };
            write(start, read::<u32>(last));
        }
    }
}

/// `RtlUnwind(frame, address, record, value)`. In 32 bits it returns to where it was called from.
pub unsafe fn rtl_unwind(call: &mut Call) -> u64 {
    unsafe {
        let value = call.argument(3);
        let mut registers = Registers::new(&Registers::of_caller(call.frame));
        registers.eax = value;
        unwind(call.argument(0), Some(call.argument(2)), &registers);
        value as u64
    }
}

// --- What the compiler of Microsoft uses for `__try` ---

/// A function with `__try` has this on the stack: its place on the list, where its table is and how many
/// levels inside it is. Right after it goes its EBP.
mod function {
    pub const TABLE: u32 = 8;
    pub const LEVEL: u32 = 12;
    pub const EBP: u32 = 16;
    /// Before it, its ESP and the information for the filters.
    pub const ESP: u32 = 8;
    pub const POINTERS: u32 = 4;
}

/// Each `__try`: the one that contains it, its filter, or zero if it is a `__finally`, and its code.
unsafe fn scope(table: u32, level: u32) -> [u32; 3] {
    unsafe { read(table + level * 12) }
}

/// Runs the `__finally` from the current level until `stop`.
unsafe fn local_unwind(frame: u32, table: u32, stop: u32) {
    unsafe {
        loop {
            let level = read::<u32>(frame + function::LEVEL);
            if level as i32 <= -1 || level == stop || stop as i32 >= 0 && level < stop {
                return;
            }
            let [outer, filter, code] = scope(table, level);
            write(frame + function::LEVEL, outer);
            if filter == 0 {
                call_piece(code, frame + function::EBP);
            }
        }
    }
}

/// The handler of all the functions with `__try`.
unsafe fn try_handler(record: u32, frame: u32, context: u32, table: u32) -> u32 {
    unsafe {
        if read::<u32>(record + 4) & SCRATCH != 0 {
            local_unwind(frame, table, u32::MAX);
            return CONTINUE_SEARCH;
        }
        let pointers = [record, context];
        write(frame - function::POINTERS, of(&pointers));
        let mut level = read::<u32>(frame + function::LEVEL);
        while level as i32 >= 0 {
            let [outer, filter, code] = scope(table, level);
            if filter != 0 {
                let answer = call_piece(filter, frame + function::EBP) as i32;
                if answer < 0 {
                    return CONTINUE_EXECUTION;
                }
                if answer > 0 {
                    unwind(frame, Some(record), &read::<Registers>(context));
                    local_unwind(frame, table, level);
                    write(frame + function::LEVEL, outer);
                    let esp = read(frame - function::ESP);
                    resume(&place(code, esp, frame + function::EBP), 0);
                }
            }
            level = outer;
        }
        CONTINUE_SEARCH
    }
}

/// `_except_handler3(record, frame, context, other)`.
pub unsafe fn except_handler3(call: &mut Call) -> u64 {
    unsafe {
        let frame = call.argument(1);
        let table = read(frame + function::TABLE);
        try_handler(call.argument(0), frame, call.argument(2), table) as u64
    }
}

/// `_except_handler4_common(cookie, check, record, frame, context, other)`. The table is hidden with a
/// number, and before its levels there are where the ones that protect the stack are.
pub unsafe fn except_handler4(call: &mut Call) -> u64 {
    const HEADER: u32 = 16;
    unsafe {
        let frame = call.argument(3);
        let table = read::<u32>(frame + function::TABLE) ^ read::<u32>(call.argument(0));
        try_handler(call.argument(2), frame, call.argument(4), table + HEADER) as u64
    }
}

/// `_global_unwind2(frame)`.
pub unsafe fn global_unwind(call: &mut Call) -> u64 {
    unsafe {
        let registers = Registers::new(&Registers::of_caller(call.frame));
        unwind(call.argument(0), None, &registers);
    }
    0
}

/// `_local_unwind2(frame, level)`.
pub unsafe fn local_unwind2(call: &mut Call) -> u64 {
    unsafe {
        let frame = call.argument(0);
        local_unwind(frame, read(frame + function::TABLE), call.argument(1));
    }
    0
}

/// `_local_unwind4(cookie, frame, level)`.
pub unsafe fn local_unwind4(call: &mut Call) -> u64 {
    unsafe {
        let frame = call.argument(1);
        let table = read::<u32>(frame + function::TABLE) ^ read::<u32>(call.argument(0));
        local_unwind(frame, table + 16, call.argument(2));
    }
    0
}

// --- `setjmp` and `longjmp` ---

/// Positions of `_JUMP_BUFFER`: EBP, EBX, EDI, ESI, ESP, EIP, the list and the level.
pub unsafe fn setjmp(call: &mut Call) -> u64 {
    unsafe {
        let buffer = call.argument(0);
        let frame = &*call.frame;
        let list = read::<u32>(teb_32() + teb::EXCEPTIONS);
        let level = match list {
            NOBODY => NOBODY,
            _ => read(list + function::LEVEL),
        };
        // The return address is still to be taken off the stack.
        let esp = frame.esp - 4;
        let values = [
            frame.ebp, frame.ebx, frame.edi, frame.esi, esp, frame.eip, list, level,
        ];
        write(buffer, values);
        0
    }
}

pub unsafe fn longjmp(call: &mut Call) -> u64 {
    unsafe {
        let [ebp, ebx, edi, esi, esp, eip, list, level] = read::<[u32; 8]>(call.argument(0));
        let value = call.argument(1).max(1);
        if read::<u32>(teb_32() + teb::EXCEPTIONS) != list {
            let registers = Registers::new(&Registers::of_caller(call.frame));
            unwind(list, None, &registers);
            write(teb_32() + teb::EXCEPTIONS, list);
        }
        if list != NOBODY && read::<u32>(list + function::LEVEL) != level {
            // The program says how with `_setjmp3`: only the old handler is always the same.
            let handler = read::<u32>(list + 4);
            if crate::crt::is_old_handler(handler) {
                local_unwind(list, read(list + function::TABLE), level);
            }
        }
        *call.frame = Frame {
            ebx,
            esi,
            edi,
            ..place(eip, esp + 4, ebp)
        };
        value as u64
    }
}

/// What has happened, for `WOW64_TRACE`.
unsafe fn explain(record: &Record, registers: &Registers) {
    const CPP: u32 = 0xE06D_7363;
    let mut kind = alloc::string::String::new();
    if record.code == CPP && record.count >= 3 && record.parameters[2] != 0 {
        unsafe {
            let kinds: u32 = read(record.parameters[2] + 12);
            let first: u32 = read(kinds + 4);
            let name = crate::bytes(read::<u32>(first + 4) + 8);
            kind = alloc::string::String::from_utf8_lossy(name).into_owned();
        }
    }
    let count = (record.count as usize).min(record.parameters.len());
    gateway::show_last(&alloc::format!(
        "excepción {:x} {kind} {:x?} de {} en {:x}, eax {:x} ecx {:x} edx {:x} ebx {:x} esi {:x} edi {:x}, {}",
        record.code,
        &record.parameters[..count],
        gateway::place_name(record.address),
        registers.eip,
        registers.eax,
        registers.ecx,
        registers.edx,
        registers.ebx,
        registers.esi,
        registers.edi,
        gateway::returns_in(registers.esp)
    ));
}
