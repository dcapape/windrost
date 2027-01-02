//! Assorted functions of `kernel32`, `powrprof`, `userenv`, `wtsapi32` and `pdh`: the old ones,
//! those that almost nobody uses and those of parts of Windows that windrost does not have.

use crate::file::{CloseHandle, CreateFileW};
use crate::memory::{LocalAlloc, LocalFree};
use crate::native::*;
use crate::overlapped::{ReadFile, WriteFile};
use crate::pool::{Environment, Instance};
use crate::sync::{CreateEventW, ResetEvent, Security, SetEvent};
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::thread::{GetThreadId, Sleep};
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, check, error, fail};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{ObjectAttributes, Status, UnicodeString, object};
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

type Hresult = u32;

const E_NOT_SUPPORTED: Hresult = 0x8007_0032;
const E_OUT_OF_MEMORY: Hresult = 0x8007_000E;

/// What always answers the same: zero with the error recorded, or just the error.
macro_rules! absent {
    ($($error:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            fail($error);
            0
        }
    )*)* };
}

macro_rules! answers {
    ($($error:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $error
        }
    )*)* };
}

absent! {
    // Nor can things be stored on tape.
    error::NOT_SUPPORTED => Bool {
        BackupRead BackupWrite BackupSeek DefineDosDeviceW DefineDosDeviceA
        SetFileShortNameW SetSystemFileCacheSize
        SetCachedSigningLevel GetCachedSigningLevel
        AddConsoleAliasW SetVolumeMountPointW DeleteVolumeMountPointW
    }
    // WTSQueryUserToken needs to be a system service.
    1314 => Bool { WTSQueryUserToken }
    // There is no shutdown to cancel.
    1116 => Bool { AbortSystemShutdownA }
    error::FILE_NOT_FOUND => u32 { GetConsoleAliasW GetConsoleAliasesW }
}

answers! {
    error::NOT_SUPPORTED => {
        PerfStartProviderEx PerfStopProvider PerfSetCounterSetInfo PerfSetCounterRefValue
        // Tapes: ERROR_NOT_SUPPORTED is what a disk says.
        CreateTapePartition EraseTape GetTapeParameters GetTapePosition GetTapeStatus
        PrepareTape SetTapeParameters SetTapePosition WriteTapemark
        PowerReadACValue PowerReadDCValue PowerWriteACValueIndex PowerWriteDCValueIndex
        PowerWriteSettingAttributes
    }
    0 => { GetConsoleAliasesLengthW GetConsoleAliasExesLengthW }
    // A confined program cannot write in the registry.
    E_NOT_SUPPORTED => {
        GetAppContainerRegistryLocation
    }
}

// --- Archivos ---

/// `CREATEFILE2_EXTENDED_PARAMETERS`.
#[repr(C)]
pub struct CreateOptions {
    size: u32,
    attributes: u32,
    flags: u32,
    quality: u32,
    security: *const Security,
    template: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFile2(
    path: *const u16,
    access: u32,
    share: u32,
    creation: u32,
    options: *const CreateOptions,
) -> u64 {
    let (flags, security) = match unsafe { options.as_ref() } {
        Some(options) => (options.attributes | options.flags, options.security),
        None => (0, ptr::null()),
    };
    unsafe { CreateFileW(path, access, share, security, creation, flags, 0) }
}

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
/// `OF_READWRITE`.
const READ_WRITE: u32 = 2;

/// What others can do, depending on what is requested when opening with the old functions.
fn old_share(mode: u32) -> u32 {
    match mode >> 4 & 7 {
        // Nobody, only read or only write.
        1 => 0,
        2 => 1,
        3 => 2,
        _ => 3,
    }
}

fn old_access(mode: u32) -> u32 {
    match mode & 3 {
        0 => GENERIC_READ,
        1 => GENERIC_WRITE,
        _ => GENERIC_READ | GENERIC_WRITE,
    }
}

unsafe fn old_open(name: *const u8, mode: u32, creation: u32) -> u64 {
    unsafe {
        CreateFileW(
            pointer(&to_wide(name)),
            old_access(mode),
            old_share(mode),
            ptr::null(),
            creation,
            0,
            0,
        )
    }
}

/// `OFSTRUCT`.
#[repr(C)]
pub struct OpenedFile {
    size: u8,
    is_fixed: u8,
    error: u16,
    reserved: [u16; 2],
    path: [u8; 128],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenFile(name: *const u8, opened: *mut OpenedFile, mode: u32) -> i32 {
    const PARSE: u32 = 0x100;
    const DELETE: u32 = 0x200;
    const CREATE: u32 = 0x1000;
    const EXIST: u32 = 0x4000;
    const FAILED: i32 = -1;
    unsafe {
        let mut path = [0; 128];
        let length = crate::other::GetFullPathNameA(name, 128, path.as_mut_ptr(), ptr::null_mut());
        (*opened).size = size_of::<OpenedFile>() as u8;
        (*opened).is_fixed = 1;
        (*opened).error = 0;
        if length == 0 || length >= 128 {
            (*opened).error = error::FILE_NOT_FOUND as u16;
            return fail(error::FILE_NOT_FOUND) - 1;
        }
        (*opened).path = path;
        if mode & PARSE != 0 {
            return 0;
        }
        if mode & DELETE != 0 {
            let done = crate::file::DeleteFileW(pointer(&to_wide(path.as_ptr())));
            return if done != FALSE { TRUE } else { FAILED };
        }
        // A new one can always be written, even if only reading is requested.
        let (mode, creation) = match mode & CREATE {
            0 => (mode, OPEN_EXISTING),
            _ => (mode & !3 | READ_WRITE, CREATE_ALWAYS),
        };
        let file = old_open(path.as_ptr(), mode, creation);
        if file == INVALID_HANDLE {
            (*opened).error = crate::GetLastError() as u16;
            return FAILED;
        }
        if mode & EXIST != 0 {
            CloseHandle(file);
            return TRUE;
        }
        file as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn _lopen(name: *const u8, mode: i32) -> i32 {
    unsafe { old_open(name, mode as u32, OPEN_EXISTING) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn _lcreat(name: *const u8, _attributes: i32) -> i32 {
    unsafe { old_open(name, READ_WRITE, CREATE_ALWAYS) as i32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn _lclose(file: i32) -> i32 {
    match CloseHandle(file as i64 as u64) {
        FALSE => -1,
        _ => 0,
    }
}

/// Returns how much it has read, or -1.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _lread(file: i32, buffer: *mut u8, size: u32) -> u32 {
    let mut count = 0;
    match unsafe {
        ReadFile(
            file as i64 as u64,
            buffer,
            size,
            &mut count,
            ptr::null_mut(),
        )
    } {
        FALSE => u32::MAX,
        _ => count,
    }
}

/// Writing nothing truncates the file at its current position.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _lwrite(file: i32, buffer: *const u8, size: u32) -> u32 {
    let file = file as i64 as u64;
    let mut count = 0;
    let done = match size {
        0 => crate::file::SetEndOfFile(file),
        _ => unsafe { WriteFile(file, buffer, size, &mut count, ptr::null_mut()) },
    };
    if done == FALSE { u32::MAX } else { count }
}

#[unsafe(no_mangle)]
pub extern "system" fn _llseek(file: i32, distance: i32, method: i32) -> i32 {
    let mut at = 0;
    // SAFETY: the pointer is valid during the call.
    let done = unsafe {
        crate::file::SetFilePointerEx(file as i64 as u64, distance as i64, &mut at, method as u32)
    };
    if done == FALSE { -1 } else { at as i32 }
}

/// The other names of a file. On the windrost disk each one has only its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindFirstFileNameW(
    path: *const u16,
    _flags: u32,
    size: *mut u32,
    target: *mut u16,
) -> u64 {
    let read = |size, buffer| unsafe {
        crate::file::GetFullPathNameW(path, size, buffer, ptr::null_mut())
    };
    if unsafe { crate::file::GetFileAttributesW(path) } == u32::MAX {
        return INVALID_HANDLE;
    }
    let Some(full) = crate::text::collect(read) else {
        return INVALID_HANDLE;
    };
    // It goes without the drive.
    let name: Vec<u16> = full.encode_utf16().skip(2).collect();
    let needed = name.len() as u32 + 1;
    unsafe {
        let room = size.replace(needed);
        if room < needed {
            fail(error::MORE_DATA);
            return INVALID_HANDLE;
        }
        copy_text(&name, target, room);
        // Something that can be closed with `FindClose`.
        CreateEventW(ptr::null(), TRUE, FALSE, ptr::null())
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn FindNextFileNameW(_search: u64, _size: *mut u32, _name: *mut u16) -> Bool {
    const NO_MORE: u32 = 38; // ERROR_HANDLE_EOF
    fail(NO_MORE)
}

/// Moves a file reporting progress. On the same disk it is done in one go.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MoveFileWithProgressW(
    from: *const u16,
    to: *const u16,
    _progress: u64,
    _data: u64,
    flags: u32,
) -> Bool {
    unsafe { crate::volume::MoveFileExW(from, to, flags) }
}

// --- Programas ---

/// Returns more than 31 on success, or an error.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinExec(line: *const u8, show: u32) -> u32 {
    /// `STARTUPINFO`: only the size, the options and how the window is shown.
    #[repr(C, align(8))]
    struct Startup([u32; 26]);
    const SHOW_WINDOW: u32 = 1;
    const DONE: u32 = 33;
    const BAD_FORMAT: u32 = 11;
    let mut startup = Startup([0; 26]);
    startup.0[0] = size_of::<Startup>() as u32;
    startup.0[15] = SHOW_WINDOW;
    startup.0[16] = show;
    // Two handles and two numbers.
    let mut created = [0_u64; 3];
    let done = unsafe {
        crate::process::CreateProcessA(
            ptr::null(),
            line,
            0,
            0,
            FALSE,
            0,
            ptr::null(),
            ptr::null(),
            (&raw const startup).cast(),
            created.as_mut_ptr().cast(),
        )
    };
    if done != FALSE {
        CloseHandle(created[0]);
        CloseHandle(created[1]);
        return DONE;
    }
    match crate::GetLastError() {
        code @ (error::FILE_NOT_FOUND | 3) => code,
        _ => BAD_FORMAT,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FatalAppExitA(action: u32, message: *const u8) {
    unsafe { FatalAppExitW(action, pointer(&to_wide(message))) }
}

/// Ends the program with a message, which here goes to the error output.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FatalAppExitW(_action: u32, message: *const u16) {
    const ERROR_OUTPUT: u32 = -12_i32 as u32;
    let message = alloc::format!("{}\r\n", String::from_utf16_lossy(unsafe { wide(message) }));
    let mut written = 0;
    // SAFETY: the message is of that size.
    unsafe {
        let output = crate::console::GetStdHandle(ERROR_OUTPUT);
        WriteFile(
            output,
            message.as_ptr(),
            message.len() as u32,
            &mut written,
            ptr::null_mut(),
        );
    }
    crate::process::ExitProcess(3)
}

/// The machine has no speaker, but the call lasts as long as the beep would.
#[unsafe(no_mangle)]
pub extern "system" fn Beep(frequency: u32, ms: u32) -> Bool {
    if !(37..=32767).contains(&frequency) {
        return fail(error::INVALID_PARAMETER);
    }
    Sleep(ms);
    TRUE
}

/// Whether the current folder counts when looking for a program. With a backslash in the name,
/// always.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NeedCurrentDirectoryForExePathW(name: *const u16) -> Bool {
    const VARIABLE: &str = "NoDefaultCurrentDirectoryInExePath\0";
    let has_folder = unsafe { wide(name) }.contains(&(b'\\' as u16));
    let variable: Vec<u16> = VARIABLE.encode_utf16().collect();
    let read = crate::environment::GetEnvironmentVariableW;
    // SAFETY: the name ends in a null.
    let is_set = unsafe { read(variable.as_ptr(), ptr::null_mut(), 0) } != 0;
    (has_folder || !is_set) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NeedCurrentDirectoryForExePathA(name: *const u8) -> Bool {
    unsafe { NeedCurrentDirectoryForExePathW(pointer(&to_wide(name))) }
}

/// Wakes those waiting now and leaves it as it was. Whoever is slow to wake up may miss it, as in
/// Windows.
#[unsafe(no_mangle)]
pub extern "system" fn PulseEvent(event: u64) -> Bool {
    if SetEvent(event) == FALSE {
        return FALSE;
    }
    crate::thread::SwitchToThread();
    ResetEvent(event)
}

/// The names that have been given to the threads of this program.
static DESCRIPTIONS: Lock<BTreeMap<u32, Vec<u16>>> = Lock::new(BTreeMap::new());

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadDescription(thread: u64, name: *const u16) -> Hresult {
    const DONE: Hresult = 0x1000_0000;
    const BAD_HANDLE: Hresult = 0x8007_0006;
    let id = GetThreadId(thread);
    if id == 0 {
        return BAD_HANDLE;
    }
    let name = unsafe { wide(name) }.to_vec();
    DESCRIPTIONS.lock().insert(id, name);
    DONE
}

/// It is freed with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadDescription(thread: u64, name: *mut *mut u16) -> Hresult {
    const DONE: Hresult = 0x1000_0000;
    let found = DESCRIPTIONS.lock().get(&GetThreadId(thread)).cloned();
    let found = found.unwrap_or_default();
    let block = LocalAlloc(0, (found.len() + 1) * 2).cast::<u16>();
    if block.is_null() {
        return E_OUT_OF_MEMORY;
    }
    unsafe {
        copy_text(&found, block, found.len() as u32 + 1);
        *name = block;
    }
    DONE
}

// --- Private namespaces ---
//
// They group named objects so that only those who meet certain conditions can find them. The name
// that each program gives to one is only its own: it is what goes before the backslash.

fn string(text: &[u16]) -> UnicodeString {
    UnicodeString {
        length: text.len() as u16 * 2,
        maximum_length: text.len() as u16 * 2,
        buffer: text.as_ptr().cast_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateBoundaryDescriptorW(name: *const u16, flags: u32) -> u64 {
    let name = string(unsafe { wide(name) });
    match unsafe { RtlCreateBoundaryDescriptor(&name, flags) } {
        0 => fail(error::INVALID_PARAMETER) as u64,
        descriptor => descriptor,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteBoundaryDescriptor(descriptor: u64) {
    unsafe { RtlDeleteBoundaryDescriptor(descriptor) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddSIDToBoundaryDescriptor(
    descriptor: *mut u64,
    sid: *const u8,
) -> Bool {
    check(unsafe { RtlAddSIDToBoundaryDescriptor(descriptor, sid) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddIntegrityLabelToBoundaryDescriptor(
    descriptor: *mut u64,
    label: *const u8,
) -> Bool {
    check(unsafe { RtlAddIntegrityLabelToBoundaryDescriptor(descriptor, label) })
}

/// Those that this program has open: their handle and their name.
static NAMESPACES: Lock<Vec<(u64, Vec<u16>)>> = Lock::new(Vec::new());

fn lower(name: &[u16]) -> Vec<u16> {
    let name = String::from_utf16_lossy(name).to_lowercase();
    name.encode_utf16().collect()
}

/// The namespace in which an object is, by its name, and what is left of it.
pub fn namespace_of(name: &[u16]) -> Option<(u64, &[u16])> {
    let end = name.iter().position(|&unit| unit == b'\\' as u16)?;
    let prefix = lower(&name[..end]);
    let known = NAMESPACES.lock();
    let (handle, _) = known.iter().find(|(_, other)| *other == prefix)?;
    Some((*handle, &name[end + 1..]))
}

type Enter = unsafe extern "system" fn(*mut u64, u32, *const ObjectAttributes, u64) -> Status;

unsafe fn enter(enter: Enter, inherits: bool, boundary: u64, name: *const u16) -> u64 {
    const ALREADY_EXISTS: u32 = 183;
    const PATH_NOT_FOUND: u32 = 3;
    const MAXIMUM_ALLOWED: u32 = 0x200_0000;
    let name = lower(unsafe { wide(name) });
    if name.is_empty() || boundary == 0 {
        return fail(error::INVALID_PARAMETER) as u64;
    }
    let mut known = NAMESPACES.lock();
    if known.iter().any(|(_, other)| *other == name) {
        return fail(ALREADY_EXISTS) as u64;
    }
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: ptr::null(),
        attributes: if inherits { object::INHERIT } else { 0 },
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    let mut handle = 0;
    match unsafe { enter(&mut handle, MAXIMUM_ALLOWED, &attributes, boundary) } {
        Status::OBJECT_NAME_NOT_FOUND => fail(PATH_NOT_FOUND) as u64,
        status if check(status) == FALSE => 0,
        _ => {
            known.push((handle, name));
            handle
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePrivateNamespaceW(
    security: *const Security,
    boundary: u64,
    name: *const u16,
) -> u64 {
    let inherits = unsafe { security.as_ref() }.is_some_and(|security| security.inherit != FALSE);
    unsafe { enter(NtCreatePrivateNamespace, inherits, boundary, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenPrivateNamespaceW(boundary: u64, name: *const u16) -> u64 {
    unsafe { enter(NtOpenPrivateNamespace, false, boundary, name) }
}

#[unsafe(no_mangle)]
pub extern "system" fn ClosePrivateNamespace(handle: u64, flags: u32) -> u8 {
    const DESTROY: u32 = 1;
    let mut known = NAMESPACES.lock();
    let Some(at) = known.iter().position(|(other, _)| *other == handle) else {
        return fail(error::INVALID_HANDLE) as u8;
    };
    if flags & DESTROY != 0 {
        // SAFETY: no pointer is passed to it.
        let status = unsafe { NtDeletePrivateNamespace(handle) };
        if check(status) == FALSE {
            return 0;
        }
    }
    known.remove(at);
    drop(known);
    CloseHandle(handle) as u8
}

// --- Input and output with the thread pool ---

type IoCallback = extern "system" fn(*mut Instance, u64, u64, u32, u64, u64);

/// A file whose operations notify the thread pool when they finish.
pub struct Io {
    action: IoAction,
    context: u64,
    /// Those that have started and have not notified.
    active: AtomicU32,
}

enum IoAction {
    Modern(IoCallback),
    /// `BindIoCompletionCallback`.
    Old(extern "system" fn(u32, u32, u64)),
}

/// The port where all the files notify, or zero until there is one.
static PORT: AtomicU64 = AtomicU64::new(0);

fn port() -> u64 {
    static STARTING: Lock<()> = Lock::new(());
    let _guard = STARTING.lock();
    let known = PORT.load(Ordering::Acquire);
    if known != 0 {
        return known;
    }
    let port = crate::port::CreateIoCompletionPort(INVALID_HANDLE, 0, 0, 0);
    if port != 0 {
        PORT.store(port, Ordering::Release);
        // SAFETY: the function is from this module, which is not unloaded.
        unsafe {
            let thread = crate::thread::CreateThread(
                ptr::null(),
                0,
                receive as *const () as u64,
                port,
                0,
                ptr::null_mut(),
            );
            CloseHandle(thread);
        }
    }
    port
}

/// A finished operation, on its way to the thread pool.
struct Finished {
    io: *const Io,
    overlapped: u64,
    error: u32,
    transferred: u32,
}

/// Hands out the notifications. Whatever has to be done with them is done by another thread, in
/// case it takes long.
extern "system" fn receive(port: u64) -> u32 {
    const INFINITE: u32 = u32::MAX;
    loop {
        let (mut transferred, mut key, mut overlapped) = (0, 0, ptr::null_mut());
        // SAFETY: the pointers are valid during the call.
        let done = unsafe {
            crate::port::GetQueuedCompletionStatus(
                port,
                &mut transferred,
                &mut key,
                &mut overlapped,
                INFINITE,
            )
        };
        if done == FALSE && overlapped.is_null() {
            return 0;
        }
        let error = if done == FALSE {
            crate::GetLastError()
        } else {
            0
        };
        let finished = Box::new(Finished {
            io: key as *const Io,
            overlapped: overlapped as u64,
            error,
            transferred,
        });
        let context = Box::into_raw(finished) as u64;
        if crate::pool::QueueUserWorkItem(deliver, context, 0) == FALSE {
            deliver(context);
        }
    }
}

extern "system" fn deliver(context: u64) -> u32 {
    // SAFETY: `receive` has prepared it, and the file stays alive while it has operations.
    let (finished, io) = unsafe {
        let finished = Box::from_raw(context as *mut Finished);
        let io = &*finished.io;
        (finished, io)
    };
    match io.action {
        IoAction::Modern(callback) => {
            let mut instance = Instance::default();
            callback(
                &mut instance,
                io.context,
                finished.overlapped,
                finished.error,
                finished.transferred as u64,
                finished.io as u64,
            );
        }
        IoAction::Old(callback) => {
            callback(finished.error, finished.transferred, finished.overlapped);
        }
    }
    io.active.fetch_sub(1, Ordering::AcqRel);
    0
}

fn bind(file: u64, action: IoAction, context: u64) -> *const Io {
    let io = Box::into_raw(Box::new(Io {
        action,
        context,
        active: AtomicU32::new(0),
    }));
    let port = port();
    if port == 0 || crate::port::CreateIoCompletionPort(file, port, io as u64, 0) == 0 {
        // SAFETY: no ha llegado a conocerlo nadie.
        drop(unsafe { Box::from_raw(io) });
        return ptr::null();
    }
    io
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateThreadpoolIo(
    file: u64,
    callback: IoCallback,
    context: u64,
    _environment: *const Environment,
) -> *const Io {
    bind(file, IoAction::Modern(callback), context)
}

/// It is called before each operation.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StartThreadpoolIo(io: *const Io) {
    unsafe { (*io).active.fetch_add(1, Ordering::AcqRel) };
}

/// The operation did not get to start, so it will not notify.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CancelThreadpoolIo(io: *const Io) {
    unsafe { (*io).active.fetch_sub(1, Ordering::AcqRel) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitForThreadpoolIoCallbacks(io: *const Io, _cancel: Bool) {
    while unsafe { (*io).active.load(Ordering::Acquire) } > 0 {
        Sleep(1);
    }
}

/// There may be some notification still on its way, so the piece of memory, which is very small, is
/// not freed.
#[unsafe(no_mangle)]
pub extern "system" fn CloseThreadpoolIo(_io: *const Io) {}

#[unsafe(no_mangle)]
pub extern "system" fn BindIoCompletionCallback(
    file: u64,
    callback: extern "system" fn(u32, u32, u64),
    _flags: u32,
) -> Bool {
    // Nobody says when each operation starts, and here it does not matter: nobody waits for them.
    (!bind(file, IoAction::Old(callback), 0).is_null()) as Bool
}

// --- Textos ---

/// Looks for a text in another without regard to language. Returns where it is, or -1.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindStringOrdinal(
    flags: u32,
    text: *const u16,
    length: i32,
    wanted: *const u16,
    wanted_length: i32,
    ignore_case: Bool,
) -> i32 {
    const FROM_END: u32 = 0x0080_0000;
    const AT_START: u32 = 0x0010_0000;
    const AT_END: u32 = 0x0020_0000;
    const NOT_FOUND: i32 = -1;
    if text.is_null() || wanted.is_null() || length < -1 || wanted_length < -1 {
        return fail(error::INVALID_PARAMETER) - 1;
    }
    let fold = |units: &[u16]| -> Vec<u16> {
        let one = |unit: &u16| {
            let upper = char::from_u32(*unit as u32).map(|c| c.to_uppercase());
            match upper {
                Some(mut upper) if ignore_case != FALSE && upper.len() == 1 => {
                    let c = upper.next().map_or(0, |c| c as u32);
                    u16::try_from(c).unwrap_or(*unit)
                }
                _ => *unit,
            }
        };
        units.iter().map(one).collect()
    };
    let (text, wanted) = unsafe {
        let text = crate::national::text(text, length);
        (
            fold(text),
            fold(crate::national::text(wanted, wanted_length)),
        )
    };
    crate::SetLastError(0);
    let Some(last) = text.len().checked_sub(wanted.len()) else {
        return NOT_FOUND;
    };
    let matches = |at: &usize| text[*at..].starts_with(&wanted);
    let found = match flags {
        AT_START => Some(0).filter(matches),
        AT_END => Some(last).filter(matches),
        FROM_END => (0..=last).rev().find(matches),
        _ => (0..=last).find(matches),
    };
    found.map_or(NOT_FOUND, |at| at as i32)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsNormalizedString(
    form: i32,
    source: *const u16,
    length: i32,
) -> Bool {
    if source.is_null() || length < -1 {
        return fail(error::INVALID_PARAMETER);
    }
    crate::SetLastError(0);
    let source = unsafe { crate::national::text(source, length) };
    let mut result = alloc::vec![0; source.len() * 4 + 16];
    let normalize = crate::national::NormalizeString;
    let count = unsafe {
        normalize(
            form,
            source.as_ptr(),
            source.len() as i32,
            result.as_mut_ptr(),
            result.len() as i32,
        )
    };
    let count = usize::try_from(count).unwrap_or(0);
    (count == source.len() && result[..count] == *source) as Bool
}

/// Punycode (RFC 3492): a name with accents written only with the usual letters.
mod punycode {
    use alloc::string::String;
    use alloc::vec::Vec;

    const BASE: u32 = 36;
    const FIRST: u32 = 1;
    const LAST: u32 = 26;
    const START: u32 = 128;
    const START_BIAS: u32 = 72;

    fn adapt(delta: u32, count: u32, is_first: bool) -> u32 {
        let mut delta = delta / if is_first { 700 } else { 2 };
        delta += delta / count;
        let mut k = 0;
        while delta > (BASE - FIRST) * LAST / 2 {
            delta /= BASE - FIRST;
            k += BASE;
        }
        k + (BASE - FIRST + 1) * delta / (delta + 38)
    }

    fn threshold(k: u32, bias: u32) -> u32 {
        k.saturating_sub(bias).clamp(FIRST, LAST)
    }

    pub fn encode(label: &str) -> Option<String> {
        let digit = |value: u32| (b"abcdefghijklmnopqrstuvwxyz0123456789"[value as usize]) as char;
        let mut result: String = label.chars().filter(char::is_ascii).collect();
        let basic = result.len() as u32;
        if basic > 0 {
            result.push('-');
        }
        let total = label.chars().count() as u32;
        let (mut next, mut delta, mut bias, mut done) = (START, 0_u32, START_BIAS, basic);
        while done < total {
            let codes = label.chars().map(|c| c as u32);
            let smallest = codes.filter(|&code| code >= next).min()?;
            delta = delta.checked_add((smallest - next).checked_mul(done + 1)?)?;
            next = smallest;
            for code in label.chars().map(|c| c as u32) {
                if code < next {
                    delta = delta.checked_add(1)?;
                }
                if code == next {
                    let mut rest = delta;
                    let mut k = BASE;
                    loop {
                        let limit = threshold(k, bias);
                        if rest < limit {
                            break;
                        }
                        result.push(digit(limit + (rest - limit) % (BASE - limit)));
                        rest = (rest - limit) / (BASE - limit);
                        k += BASE;
                    }
                    result.push(digit(rest));
                    bias = adapt(delta, done + 1, done == basic);
                    delta = 0;
                    done += 1;
                }
            }
            delta = delta.checked_add(1)?;
            next += 1;
        }
        Some(result)
    }

    pub fn decode(text: &str) -> Option<String> {
        let (basic, rest) = text.rsplit_once('-').unwrap_or(("", text));
        let mut result: Vec<char> = basic.chars().collect();
        let (mut next, mut at, mut bias) = (START, 0_u32, START_BIAS);
        let mut digits = rest.bytes().peekable();
        while digits.peek().is_some() {
            let before = at;
            let (mut weight, mut k) = (1_u32, BASE);
            loop {
                let digit = match digits.next()? {
                    c @ b'a'..=b'z' => c - b'a',
                    c @ b'A'..=b'Z' => c - b'A',
                    c @ b'0'..=b'9' => c - b'0' + 26,
                    _ => return None,
                } as u32;
                at = at.checked_add(digit.checked_mul(weight)?)?;
                let limit = threshold(k, bias);
                if digit < limit {
                    break;
                }
                weight = weight.checked_mul(BASE - limit)?;
                k += BASE;
            }
            let count = result.len() as u32 + 1;
            bias = adapt(at - before, count, before == 0);
            next = next.checked_add(at / count)?;
            at %= count;
            result.insert(at as usize, char::from_u32(next)?);
            at += 1;
        }
        Some(result.into_iter().collect())
    }
}

/// Changes each part of a domain name and hands it over.
unsafe fn convert_domain(
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
    convert: impl Fn(&str) -> Option<String>,
) -> i32 {
    const INVALID_NAME: u32 = 123;
    const LONGEST: usize = 63;
    if source.is_null() || length < -1 || size < 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let source = String::from_utf16_lossy(unsafe { crate::national::text(source, length) });
    let mut labels = source.split('.').peekable();
    let mut result = String::new();
    while let Some(label) = labels.next() {
        // Only the last one can be missing, if it ends in a dot.
        let is_last = labels.peek().is_none();
        let converted = match label {
            "" if is_last && !result.is_empty() => Some(String::new()),
            "" => None,
            _ => convert(label).filter(|label| label.len() <= LONGEST),
        };
        let Some(converted) = converted else {
            return fail(INVALID_NAME);
        };
        result.push_str(&converted);
        if !is_last {
            result.push('.');
        }
    }
    let mut units: Vec<u16> = result.encode_utf16().collect();
    if length < 0 {
        units.push(0);
    }
    unsafe { crate::national::deliver(&units, target, size) }
}

/// Letters are stored as the name system compares them: lowercase and composed.
fn prepared(label: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let lower: String = label.chars().flat_map(char::to_lowercase).collect();
    lower.nfkc().collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IdnToAscii(
    _flags: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
) -> i32 {
    let convert = |label: &str| {
        if label.is_ascii() {
            return Some(String::from(label));
        }
        let encoded = punycode::encode(&prepared(label))?;
        Some(alloc::format!("xn--{encoded}"))
    };
    unsafe { convert_domain(source, length, target, size, convert) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IdnToNameprepUnicode(
    _flags: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
) -> i32 {
    let convert = |label: &str| {
        Some(match label.is_ascii() {
            true => String::from(label),
            false => prepared(label),
        })
    };
    unsafe { convert_domain(source, length, target, size, convert) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IdnToUnicode(
    _flags: u32,
    source: *const u16,
    length: i32,
    target: *mut u16,
    size: i32,
) -> i32 {
    let convert = |label: &str| match label.get(..4) {
        Some(prefix) if prefix.eq_ignore_ascii_case("xn--") => punycode::decode(&label[4..]),
        _ => Some(String::from(label)),
    };
    unsafe { convert_domain(source, length, target, size, convert) }
}

// --- Consola ---

/// The console font: `CONSOLE_FONT_INFO`, with the number and the measurements.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentConsoleFont(
    console: u64,
    _maximized: Bool,
    target: *mut [u16; 4],
) -> Bool {
    // `CONSOLE_FONT_INFOEX`: the size, the number, the measurements and the name.
    #[repr(C)]
    struct Font {
        size: u32,
        index: u32,
        width: u16,
        height: u16,
        rest: [u32; 18],
    }
    // SAFETY: it is a structure of integers.
    let mut font: Font = unsafe { core::mem::zeroed() };
    font.size = size_of::<Font>() as u32;
    let read = crate::console::GetCurrentConsoleFontEx;
    unsafe {
        if read(console, FALSE, (&raw mut font).cast()) == FALSE {
            return FALSE;
        }
        *target = [
            font.index as u16,
            (font.index >> 16) as u16,
            font.width,
            font.height,
        ];
    }
    TRUE
}

// --- Power ---

/// A desktop machine.
#[unsafe(no_mangle)]
pub extern "system" fn PowerDeterminePlatformRoleEx(_version: u32) -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerDeterminePlatformRole() -> u32 {
    PowerDeterminePlatformRoleEx(1)
}

/// It does not suspend.
#[unsafe(no_mangle)]
pub extern "system" fn SetSuspendState(_hibernate: u8, _force: u8, _no_wake: u8) -> u8 {
    fail(error::NOT_SUPPORTED) as u8
}

/// The "Balanced" plan, the one that Windows comes with.
const BALANCED: [u8; 16] = [
    0x22, 0x42, 0x1B, 0x38, 0x94, 0xF6, 0xF0, 0x41, 0x96, 0x85, 0xFF, 0x5B, 0xB2, 0x60, 0xDF, 0x2E,
];

/// It is freed with `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PowerGetActiveScheme(_root: u64, scheme: *mut *mut [u8; 16]) -> u32 {
    let block = LocalAlloc(0, size_of_val(&BALANCED)).cast::<[u8; 16]>();
    if block.is_null() {
        return error::NOT_ENOUGH_MEMORY;
    }
    unsafe {
        block.write(BALANCED);
        *scheme = block;
    }
    0
}

/// The only one there is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PowerSetActiveScheme(_root: u64, scheme: *const [u8; 16]) -> u32 {
    match unsafe { scheme.as_ref() } {
        Some(&BALANCED) => 0,
        _ => error::FILE_NOT_FOUND,
    }
}

macro_rules! no_power_setting {
    ($($name:ident)*) => { $(
        /// No setting is saved: the screen does not turn off and the machine does not suspend.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            _root: u64,
            _scheme: u64,
            _group: u64,
            _setting: u64,
            value: *mut u32,
        ) -> u32 {
            unsafe { *value = 0 };
            0
        }
    )* };
}

no_power_setting! { PowerReadACValueIndex PowerReadDCValueIndex }

/// Notifications that the machine suspends or that something about power changes: none arrives.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PowerRegisterSuspendResumeNotification(
    _flags: u32,
    _recipient: u64,
    notification: *mut u64,
) -> u32 {
    unsafe { *notification = 1 };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerUnregisterSuspendResumeNotification(_notification: u64) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PowerSettingRegisterNotification(
    _setting: u64,
    _flags: u32,
    _recipient: u64,
    notification: *mut u64,
) -> u32 {
    unsafe { *notification = 1 };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn PowerSettingUnregisterNotification(_notification: u64) -> u32 {
    0
}

// --- Profiles and policies ---

/// The profile is one of those that stay on the machine.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProfileType(flags: *mut u32) -> Bool {
    unsafe { *flags = 0 };
    TRUE
}

/// That of whoever calls is always loaded. Gives its part of the registry, or that of the user of those
/// credentials, if it is loaded.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadUserProfileW(token: u64, profile: *mut u8) -> Bool {
    const CURRENT_USER: u64 = 0xFFFF_FFFF_8000_0001;
    const USERS: u64 = 0xFFFF_FFFF_8000_0003;
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    /// Where the key is in `PROFILEINFO`.
    const KEY: usize = 48;
    let mut key = CURRENT_USER;
    let other =
        crate::security::who_of(token).filter(|who| who.user != crate::security::who().user);
    if let Some(who) = other {
        let name = crate::security::text_of(&who.user)
            .encode_utf16()
            .chain([0])
            .collect::<alloc::vec::Vec<u16>>();
        // SAFETY: the name ends in a null, and the key goes to `key`.
        let failed = unsafe {
            crate::registry::RegOpenKeyExW(USERS, name.as_ptr(), 0, MAXIMUM_ALLOWED, &mut key)
        };
        if failed != 0 {
            return fail(failed);
        }
    }
    // SAFETY: the caller guarantees that it is a `PROFILEINFO`.
    unsafe { profile.add(KEY).cast::<u64>().write(key) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadUserProfileA(token: u64, profile: *mut u8) -> Bool {
    unsafe { LoadUserProfileW(token, profile) }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnloadUserProfile(_token: u64, profile: u64) -> Bool {
    // The one of whoever calls is not one that has to be closed, and it does not mind.
    // SAFETY: it does not have pointers.
    unsafe { crate::registry::RegCloseKey(profile) };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDefaultUserProfileDirectoryW(
    buffer: *mut u16,
    size: *mut u32,
) -> Bool {
    let path: Vec<u16> = r"C:\Users\Default".encode_utf16().collect();
    unsafe { crate::other::copy_sized(&path, buffer, size) }
}

/// Notifies if the rules set by a company change: there are none.
#[unsafe(no_mangle)]
pub extern "system" fn RegisterGPNotification(_event: u64, _machine: Bool) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterGPNotification(_event: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn EnterCriticalPolicySection(_machine: Bool) -> u64 {
    // SAFETY: no pointer is passed to it.
    unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) }
}

#[unsafe(no_mangle)]
pub extern "system" fn LeaveCriticalPolicySection(section: u64) -> Bool {
    CloseHandle(section)
}

// --- Sesiones ---

/// The one seen on the screen, which is the only one.
#[unsafe(no_mangle)]
pub extern "system" fn WTSGetActiveConsoleSessionId() -> u32 {
    comun::nt::SESSION
}

/// The machine itself.
#[unsafe(no_mangle)]
pub extern "system" fn WTSOpenServerW(_name: *const u16) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSOpenServerA(_name: *const u8) -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSCloseServer(_server: u64) {}

#[unsafe(no_mangle)]
pub extern "system" fn WTSRegisterSessionNotificationEx(_: u64, window: u64, how: u32) -> Bool {
    crate::sessions::WTSRegisterSessionNotification(window, how)
}

#[unsafe(no_mangle)]
pub extern "system" fn WTSUnRegisterSessionNotificationEx(_server: u64, window: u64) -> Bool {
    crate::sessions::WTSUnRegisterSessionNotification(window)
}

/// Data that is text is converted to the encoding of the functions ending in `A`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WTSQuerySessionInformationA(
    server: u64,
    session: u32,
    kind: u32,
    target: *mut *mut u8,
    size: *mut u32,
) -> Bool {
    let query = crate::sessions::WTSQuerySessionInformationW;
    let is_text = matches!(kind, 0..=3 | 5..=7 | 10 | 11);
    unsafe {
        if query(server, session, kind, target, size) == FALSE {
            return FALSE;
        }
        if is_text {
            let text = String::from_utf16_lossy(wide((*target).cast()));
            let block = LocalAlloc(0, text.len() + 1);
            LocalFree(target.replace(block));
            if block.is_null() {
                return fail(error::NOT_ENOUGH_MEMORY);
            }
            copy_text(text.as_bytes(), block, text.len() as u32 + 1);
            *size = text.len() as u32 + 1;
        }
    }
    TRUE
}

// --- Contadores (`pdh`) ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhOpenQueryA(
    file: u64,
    user: u64,
    query: *mut *mut crate::counters::Query,
) -> u32 {
    unsafe { crate::counters::PdhOpenQueryW(file, user, query) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhAddEnglishCounterA(
    query: *mut crate::counters::Query,
    path: *const u8,
    user: u64,
    target: *mut *mut crate::counters::Counter,
) -> u32 {
    let add = crate::counters::PdhAddEnglishCounterW;
    unsafe { add(query, pointer(&to_wide(path)), user, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PdhAddCounterA(
    query: *mut crate::counters::Query,
    path: *const u8,
    user: u64,
    target: *mut *mut crate::counters::Counter,
) -> u32 {
    unsafe { PdhAddEnglishCounterA(query, path, user, target) }
}

// --- Memory and processor ---

/// Letting Windows discard some pages if it runs short of memory: here they stay as they were.
#[unsafe(no_mangle)]
pub extern "system" fn OfferVirtualMemory(_address: u64, _size: usize, _priority: u32) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn ReclaimVirtualMemory(_address: u64, _size: usize) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateFileMappingFromApp(
    file: u64,
    security: *const Security,
    protection: u32,
    size: u64,
    name: *const u16,
) -> u64 {
    let (high, low) = ((size >> 32) as u32, size as u32);
    unsafe { crate::mapping::CreateFileMappingW(file, security, protection, high, low, name) }
}

#[unsafe(no_mangle)]
pub extern "system" fn MapViewOfFileFromApp(
    mapping: u64,
    access: u32,
    offset: u64,
    size: usize,
) -> u64 {
    let (high, low) = ((offset >> 32) as u32, offset as u32);
    crate::mapping::MapViewOfFile(mapping, access, high, low, size)
}

/// Windows has already finished installing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OOBEComplete(is_complete: *mut Bool) -> Bool {
    unsafe { *is_complete = TRUE };
    TRUE
}

/// `HW_PROFILE_INFO`: there is only one machine configuration.
#[repr(C)]
pub struct HardwareProfile {
    docked: u32,
    id: [u16; 39],
    name: [u16; 80],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentHwProfileW(target: *mut HardwareProfile) -> Bool {
    const UNDOCKED: u32 = 1;
    const ID: &str = "{12340001-4980-1920-6788-123456789012}";
    let mut profile = HardwareProfile {
        docked: UNDOCKED,
        id: [0; 39],
        name: [0; 80],
    };
    for (place, unit) in profile.id.iter_mut().zip(ID.encode_utf16()) {
        *place = unit;
    }
    for (place, unit) in profile.name.iter_mut().zip("WINDROST".encode_utf16()) {
        *place = unit;
    }
    unsafe { *target = profile };
    TRUE
}

/// `HW_PROFILE_INFOA`.
#[repr(C)]
pub struct NarrowHardwareProfile {
    docked: u32,
    id: [u8; 39],
    name: [u8; 80],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentHwProfileA(target: *mut NarrowHardwareProfile) -> Bool {
    let mut wide = HardwareProfile {
        docked: 0,
        id: [0; 39],
        name: [0; 80],
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        GetCurrentHwProfileW(&mut wide);
        *target = NarrowHardwareProfile {
            docked: wide.docked,
            id: wide.id.map(|unit| unit as u8),
            name: wide.name.map(|unit| unit as u8),
        };
    }
    TRUE
}

/// Whether it is a program by its extension, to warn before opening it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SaferiIsExecutableFileType(name: *const u16, _shell: u8) -> u8 {
    const PROGRAMS: [&str; 12] = [
        "exe", "com", "bat", "cmd", "msi", "msp", "scr", "pif", "lnk", "reg", "hta", "cpl",
    ];
    let name = String::from_utf16_lossy(unsafe { wide(name) });
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    let is_program = |other: &&'static str| other.eq_ignore_ascii_case(extension);
    PROGRAMS.iter().any(is_program) as u8
}
