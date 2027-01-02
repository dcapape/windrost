//! The checks.

use crate::windows::*;
use core::arch::{asm, naked_asm};
use core::ffi::CStr;
use core::fmt::{self, Write};
use core::ptr::{self, null, null_mut};
use core::sync::atomic::{AtomicI32, AtomicU32, Ordering::Relaxed};

const FOREVER: u32 = u32::MAX;
static WRONG: AtomicU32 = AtomicU32::new(0);

struct Output;

impl Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut written = 0;
        // SAFETY: the text is valid during the call.
        unsafe {
            let output = GetStdHandle(-11);
            let size = text.len() as u32;
            WriteFile(output, text.as_ptr(), size, &mut written, null_mut());
        }
        Ok(())
    }
}

macro_rules! say {
    ($($part:tt)*) => { let _ = writeln!(Output, $($part)*); };
}

fn check(what: &str, is_right: bool) {
    if is_right {
        say!("  {what}: right");
    } else {
        WRONG.fetch_add(1, Relaxed);
        say!("  {what}: WRONG");
    }
}

#[panic_handler]
fn panic(information: &core::panic::PanicInfo) -> ! {
    say!("{information}");
    // SAFETY: it has no requirements.
    unsafe { ExitProcess(101) }
}

#[unsafe(no_mangle)]
extern "C" fn start() -> ! {
    // SAFETY: every call receives what its function expects.
    unsafe {
        let line = CStr::from_ptr(GetCommandLineA()).to_bytes();
        if line.ends_with(b"child") {
            ExitProcess(7);
        }
        say!("32 bits");
        system();
        library();
        files();
        threads();
        exceptions();
        operations();
        windows();
        processes();
        say!("wow64: {} wrong", WRONG.load(Relaxed));
        ExitProcess((WRONG.load(Relaxed) != 0) as u32)
    }
}

unsafe fn system() {
    unsafe {
        let mut translated = 0;
        IsWow64Process(GetCurrentProcess(), &mut translated);
        check("IsWow64Process", translated == 1);
        let mut system = SystemInfo::default();
        GetSystemInfo(&mut system);
        let is_right = system.architecture == 0 && system.page == 4096;
        check("GetSystemInfo", is_right && system.highest < 0x8000_0000);
        let memory = VirtualAlloc(null_mut(), 0x3000, 0x3000, 4);
        let mut region = Region::default();
        let size = VirtualQuery(memory, &mut region, 28);
        let is_right = size == 28 && region.base == memory as u32 && region.size == 0x3000;
        check(
            "VirtualQuery",
            is_right && region.state == 0x1000 && region.protection == 4,
        );
        let library = GetModuleHandleA(c"kernel32.dll".as_ptr());
        let none = GetProcAddress(library, c"ThisDoesNotExist".as_ptr());
        check(
            "GetProcAddress, none",
            none.is_null() && GetLastError() == 127,
        );
        let found = GetProcAddress(library, c"MulDiv".as_ptr());
        check("GetProcAddress", !found.is_null());
        if !found.is_null() {
            let multiply: extern "system" fn(i32, i32, i32) -> i32 = core::mem::transmute(found);
            check("a function that was looked for", multiply(-6, 7, 2) == -21);
        }
        let own = GetModuleHandleA(c"ntdll.dll".as_ptr());
        let found = GetProcAddress(own, c"_alldiv".as_ptr());
        if !found.is_null() {
            // It is one of those that are only in 32 bits.
            let divide: extern "stdcall" fn(i64, i64) -> i64 = core::mem::transmute(found);
            check(
                "_alldiv",
                divide(-9_000_000_000_007, 10) == -900_000_000_000,
            );
        } else {
            check("_alldiv", false);
        }
        let none = LoadLibraryA(c"this-does-not-exist.dll".as_ptr());
        check("LoadLibrary, none", none.is_null() && GetLastError() == 126);
    }
}

unsafe extern "C" fn backwards(one: *const i32, other: *const i32) -> i32 {
    unsafe { *other - *one }
}

/// The C library: lists of arguments, `double` and functions of its own.
unsafe fn library() {
    unsafe {
        let mut text = [0u8; 100];
        let pattern = c"%d %s %I64d %.2f %c %x".as_ptr();
        let (word, large) = (c"word".as_ptr(), 1i64 << 40);
        sprintf(text.as_mut_ptr(), pattern, -5, word, large, 2.5f64, 65, 255);
        let text = CStr::from_bytes_until_nul(&text).unwrap_or_default();
        check("sprintf", text == c"-5 word 1099511627776 2.50 A ff");
        let (mut number, mut real) = (0i32, 0f64);
        let read = sscanf(
            c"12 3.5".as_ptr(),
            c"%d %lf".as_ptr(),
            &mut number,
            &mut real,
        );
        check("sscanf", read == 2 && number == 12 && real == 3.5);
        let mut list = [3, 9, 1, 7];
        qsort(list.as_mut_ptr(), 4, 4, backwards);
        check("qsort", list == [9, 7, 3, 1]);
        check("pow", pow(3.0, 4.0) == 81.0);
        // What it gives takes up two registers.
        check("llabs", llabs(-123_456_789_012) == 123_456_789_012);
    }
}

unsafe fn files() {
    unsafe {
        let name = c"C:\\wow64.txt".as_ptr();
        let file = CreateFileA(name, 0xC000_0000, 0, null_mut(), 2, 0x80, null_mut());
        let mut count = 0;
        WriteFile(file, b"0123456789".as_ptr(), 10, &mut count, null_mut());
        check("WriteFile", count == 10);
        let (mut now, mut size) = (0, 0);
        // Its second argument takes up two places.
        let moved = SetFilePointerEx(file, -4, &mut now, 2);
        check("SetFilePointerEx", moved != 0 && now == 6);
        let mut data = [0u8; 10];
        ReadFile(file, data.as_mut_ptr(), 10, &mut count, null_mut());
        check("ReadFile", count == 4 && data.starts_with(b"6789"));
        let known = GetFileSizeEx(file, &mut size);
        check("GetFileSizeEx", known != 0 && size == 10);
        CloseHandle(file);
        check("DeleteFile", DeleteFileA(name) != 0);
    }
}

struct Shared {
    section: [u32; 6],
    slot: u32,
    sum: u32,
    lost: u32,
}

unsafe extern "system" fn add(shared: Handle) -> u32 {
    let shared = shared.cast::<Shared>();
    unsafe {
        let section = &raw mut (*shared).section;
        let id = GetCurrentThreadId() as Handle;
        TlsSetValue((*shared).slot, id);
        for _ in 0..1000 {
            EnterCriticalSection(section);
            let sum = (&raw const (*shared).sum).read_volatile();
            (&raw mut (*shared).sum).write_volatile(sum + 1);
            LeaveCriticalSection(section);
        }
        if TlsGetValue((*shared).slot) != id {
            (*shared).lost += 1;
        }
    }
    9
}

unsafe fn threads() {
    unsafe {
        let mut shared = Shared {
            section: [0; 6],
            slot: TlsAlloc(),
            sum: 0,
            lost: 0,
        };
        InitializeCriticalSection(&mut shared.section);
        let at = &raw mut shared;
        let start = |_| CreateThread(null_mut(), 0, add, at.cast(), 0, null_mut());
        let threads = [0, 1, 2, 3].map(start);
        let waited = WaitForMultipleObjects(4, threads.as_ptr(), 1, 20_000);
        check("WaitForMultipleObjects", waited == 0);
        let codes = threads.map(|thread| {
            let mut code = 0;
            GetExitCodeThread(thread, &mut code);
            code
        });
        check("GetExitCodeThread", codes == [9; 4]);
        let sum = (&raw const (*at).sum).read_volatile();
        check("EnterCriticalSection", sum == 4000);
        check("TlsSetValue", (*at).lost == 0);
    }
}

const ACCESS: u32 = 0xC000_0005;
const OWN: u32 = 0xE000_1234;
/// Position of EAX in `CONTEXT`.
const EAX: usize = 0xB0 / 4;
static PLACE: AtomicU32 = AtomicU32::new(0);
static SEEN: AtomicU32 = AtomicU32::new(0);

/// It is in the list that starts at `fs:[0]`. It changes where a program writes and lets it go on.
unsafe extern "C" fn repair(record: *const Exception, _: Handle, context: *mut u32) -> i32 {
    const GO_ON: i32 = 0;
    const NEXT: i32 = 1;
    unsafe {
        if (*record).code != ACCESS {
            return NEXT;
        }
        SEEN.fetch_add(1, Relaxed);
        *context.add(EAX) = PLACE.as_ptr() as u32;
    }
    GO_ON
}

/// The functions that are asked when there is an exception.
type Handler = unsafe extern "C" fn(*const Exception, Handle, *mut u32) -> i32;

/// Writes a five where nothing can be written, with that function at the start of the list.
#[unsafe(naked)]
unsafe extern "C" fn write_nowhere(_: Handler) {
    naked_asm!(
        "push dword ptr [esp + 4]",
        "push dword ptr fs:[0]",
        "mov fs:[0], esp",
        "xor eax, eax",
        "mov dword ptr [eax], 5",
        "pop dword ptr fs:[0]",
        "add esp, 4",
        "ret",
    )
}

unsafe extern "system" fn vectored(both: *const ExceptionPointers) -> i32 {
    unsafe {
        let record = &*(*both).record;
        if record.code == OWN && record.count == 2 && record.values[..2] == [11, 22] {
            SEEN.fetch_add(0x100, Relaxed);
            return -1;
        }
    }
    0
}

unsafe fn exceptions() {
    unsafe {
        write_nowhere(repair);
        let is_right = PLACE.load(Relaxed) == 5 && SEEN.load(Relaxed) == 1;
        check("an exception that is repaired", is_right);
        let list: u32;
        asm!("mov {}, fs:[0]", out(reg) list);
        check("the list of handlers", list != 0);
        let handler = AddVectoredExceptionHandler(1, vectored);
        RaiseException(OWN, 0, 2, [11, 22].as_ptr());
        check("RaiseException", SEEN.load(Relaxed) == 0x101);
        check(
            "RemoveVectoredExceptionHandler",
            RemoveVectoredExceptionHandler(handler) != 0,
        );
    }
}

/// Operations that end later: who starts them keeps where they leave their result.
unsafe fn operations() {
    const PENDING: u32 = 0x103;
    unsafe {
        let name = c"\\\\.\\pipe\\wow64_test".as_ptr();
        let pipe = CreateNamedPipeA(name, 0x4000_0003, 0, 1, 512, 512, 0, null_mut());
        let port = CreateIoCompletionPort(pipe, null_mut(), 77, 0);
        let other = CreateFileA(name, 0xC000_0000, 0, null_mut(), 3, 0, null_mut());
        let mut operation = Overlapped::default();
        let mut data = [0u8; 8];
        let (at, to) = (&raw mut operation, data.as_mut_ptr());
        let read = ReadFile(pipe, to, 8, null_mut(), at);
        let is_pending = read == 0 && GetLastError() == 997;
        let status = || (&raw const (*at).status).read_volatile();
        check("an operation that waits", is_pending && status() == PENDING);
        let mut count = 0;
        WriteFile(other, b"hello".as_ptr(), 5, &mut count, null_mut());
        // The way of knowing whether it has ended without asking Windows.
        let has_ended = (0..200).any(|_| {
            Sleep(10);
            status() != PENDING
        });
        check("its status", has_ended && status() == 0);
        let (mut key, mut found) = (0, null_mut());
        let result = GetQueuedCompletionStatus(port, &mut count, &mut key, &mut found, 5000);
        let is_right = result != 0 && count == 5 && key == 77 && ptr::eq(found, at);
        check("GetQueuedCompletionStatus", is_right);
        check("its data", data.starts_with(b"hello"));
        for object in [other, pipe, port] {
            CloseHandle(object);
        }
    }
}

const fn wide<const N: usize>(text: &[u8; N]) -> [u16; N] {
    let mut result = [0; N];
    let mut index = 0;
    while index < N {
        result[index] = text[index] as u16;
        index += 1;
    }
    result
}

static CREATED: AtomicI32 = AtomicI32::new(0);
static BEFORE: AtomicI32 = AtomicI32::new(0);
static PASSED: AtomicI32 = AtomicI32::new(0);

unsafe extern "system" fn procedure(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    const CREATE: u32 = 1;
    const USER: u32 = 0x400;
    unsafe {
        if message == CREATE {
            // `CREATESTRUCT`: what the program gave, and the width.
            let fields = &*(lparam as *const [i32; 12]);
            CREATED.store(fields[0] + fields[5], Relaxed);
        }
        if message == USER {
            return wparam as isize + lparam;
        }
        DefWindowProcW(window, message, wparam, lparam)
    }
}

unsafe extern "system" fn over(
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    PASSED.fetch_add(1, Relaxed);
    let before = BEFORE.load(Relaxed) as isize;
    unsafe { CallWindowProcW(before, window, message, wparam, lparam) }
}

unsafe fn windows() {
    const CHILD: u32 = 0x4000_0000;
    const REPORT: u32 = 1;
    const INSERT: u32 = 0x104D;
    const GET: u32 = 0x104B;
    const PROCEDURE: i32 = -4;
    const DATA: i32 = -21;
    static CLASS: [u16; 7] = wide(b"Wow64T\0");
    static LIST: [u16; 14] = wide(b"SysListView32\0");
    unsafe {
        InitCommonControls();
        let instance = GetModuleHandleA(null());
        let class = WindowClass {
            size: 48,
            style: 0,
            procedure,
            extra: [0; 2],
            instance,
            images: [0; 3],
            menu: 0,
            name: CLASS.as_ptr(),
            small: 0,
        };
        check("RegisterClassEx", RegisterClassExW(&class) != 0);
        let create = |class: *const u16, style, parent, value| {
            let none = null_mut();
            CreateWindowExW(
                0,
                class,
                null(),
                style,
                0,
                0,
                300,
                200,
                parent,
                none,
                instance,
                value,
            )
        };
        let window = create(CLASS.as_ptr(), 0x00CF_0000, null_mut(), 1000 as Handle);
        check("CreateWindowEx", !window.is_null());
        check("WM_CREATE", CREATED.load(Relaxed) == 1300);
        check("SendMessage", SendMessageW(window, 0x400, 5, -8) == -3);
        SetWindowLongW(window, DATA, -77);
        check("GetWindowLong", GetWindowLongW(window, DATA) == -77);
        let is_own = GetWindowLongW(window, PROCEDURE) == procedure as Procedure as usize as isize;
        check("the address of its procedure", is_own);
        let list = create(LIST.as_ptr(), CHILD | REPORT, window, null_mut());
        let before = SetWindowLongW(list, PROCEDURE, over as Procedure as usize as isize);
        BEFORE.store(before as i32, Relaxed);
        let text = wide(b"thirty-two\0");
        let item = Item {
            mask: 5,
            text: text.as_ptr() as u32,
            value: -9,
            ..Item::default()
        };
        SendMessageW(list, INSERT, 0, &raw const item as isize);
        let mut copy = [0u16; 20];
        let mut item = Item {
            mask: 5,
            text: copy.as_mut_ptr() as u32,
            room: 20,
            ..Item::default()
        };
        let at = &raw mut item;
        let found = SendMessageW(list, GET, 0, at as isize);
        let is_right = found != 0 && (*at).value == -9 && copy.starts_with(&text);
        check("LVM_GETITEM", is_right);
        check("a procedure over another one", PASSED.load(Relaxed) >= 2);
        check("DestroyWindow", DestroyWindow(window) != 0);
    }
}

unsafe fn run(line: &[u8]) -> Option<u32> {
    let mut copy = [0u8; 100];
    copy[..line.len()].copy_from_slice(line);
    let start = StartupInfo {
        size: 68,
        ..StartupInfo::default()
    };
    let mut process = ProcessInformation::default();
    let none = null_mut();
    unsafe {
        let line = copy.as_mut_ptr();
        let (program, folder) = (null(), null());
        let started = CreateProcessA(
            program,
            line,
            none,
            none,
            0,
            0,
            none,
            folder,
            &start,
            &mut process,
        );
        if started == 0 {
            return None;
        }
        let mut code = 0;
        WaitForSingleObject(process.process as Handle, FOREVER);
        GetExitCodeProcess(process.process as Handle, &mut code);
        CloseHandle(process.process as Handle);
        CloseHandle(process.thread as Handle);
        Some(code)
    }
}

unsafe fn processes() {
    unsafe {
        let another = run(b"C:\\Pruebas\\wow64_test.exe child");
        check("another 32-bit program", another == Some(7));
        check("a 64-bit one", run(b"C:\\Pruebas\\hola.exe") == Some(0));
    }
}
