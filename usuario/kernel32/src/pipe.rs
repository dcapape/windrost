//! Pipes, named (`\\.\pipe\…`) and unnamed.

use crate::file::{Handle, query, set};
use crate::native::*;
use crate::overlapped::{Overlapped, finish as finish_operation, transfer};
use crate::sync::{Security, inherits, timeout};
use crate::text::{pointer, to_wide, units};
use crate::{Bool, FALSE, INVALID_HANDLE, SetLastError, TRUE, check, error, fail, finish};
use alloc::vec::Vec;
use comun::nt::pipe::{self, WAIT_NAME};
use comun::nt::{
    IoStatus, ObjectAttributes, PipeLocalInformation, PipePeek, PipeWait, Status, UnicodeString,
    file, object,
};
use core::ptr;

// First group of options of `CreateNamedPipe`.
const ACCESS_INBOUND: u32 = 1;
const ACCESS_OUTBOUND: u32 = 2;
const ACCESS_DUPLEX: u32 = 3;
const FLAG_FIRST_INSTANCE: u32 = 0x8_0000;
const FLAG_OVERLAPPED: u32 = 0x4000_0000;
const FLAG_WRITE_THROUGH: u32 = 0x8000_0000;
/// Permissions to change who can use it, which do not count here.
const SECURITY_RIGHTS: u32 = 0x0104_0000;

// And the second one. The first two are also those of `SetNamedPipeHandleState`.
const NO_WAIT: u32 = 1;
const READ_MESSAGES: u32 = 2;
const TYPE_MESSAGES: u32 = 4;
const REJECT_REMOTE: u32 = 8;

const SERVER_END: u32 = 1;
const UNLIMITED: u32 = 255;

const WAIT_DEFAULT: u32 = 0;
const WAIT_FOREVER: u32 = u32::MAX;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePipe(
    reader: *mut u64,
    writer: *mut u64,
    security: *const Security,
    _size: u32,
) -> Bool {
    let inherit = unsafe { inherits(security) };
    check(unsafe { NtCreateAnonymousPipe(reader, writer, inherit as u32) })
}

/// Path of a pipe for the kernel.
struct Path(UnicodeString);

impl Path {
    /// The error is a Win32 one.
    unsafe fn new(path: *const u16) -> Result<Self, u32> {
        let mut name = UnicodeString {
            length: 0,
            maximum_length: 0,
            buffer: ptr::null_mut(),
        };
        if unsafe { RtlDosPathNameToNtPathName_U(path, &mut name, ptr::null_mut(), 0) } == 0 {
            return Err(error::PATH_NOT_FOUND);
        }
        let path = Self(name);
        if path.name().is_some_and(|name| !name.is_empty()) {
            return Ok(path);
        }
        // What belongs to another device is not found; the rest is not even a name.
        let rest = units(&path.0).get(4..).unwrap_or_default();
        let is_separator = |&unit: &u16| unit == u16::from(b'\\');
        let is_drive = rest.get(1) == Some(&u16::from(b':'));
        let first = rest.split(is_separator).next().unwrap_or_default();
        Err(
            match is_drive || is_pipe(first) || first.len() == rest.len() {
                true => error::INVALID_NAME,
                false => error::PATH_NOT_FOUND,
            },
        )
    }

    /// What goes after `\\.\pipe\`.
    fn name(&self) -> Option<&[u16]> {
        let rest = units(&self.0).get(4..)?;
        let (folder, name) = rest.split_at_checked(5)?;
        (is_pipe(&folder[..4]) && folder[4] == u16::from(b'\\')).then_some(name)
    }
}

fn is_pipe(text: &[u16]) -> bool {
    let lower = text
        .iter()
        .map(|&unit| u8::try_from(unit).map(|c| c.to_ascii_lowercase()));
    lower.eq(b"pipe".map(Ok))
}

impl Drop for Path {
    fn drop(&mut self) {
        // SAFETY: the string comes from `RtlDosPathNameToNtPathName_U`.
        unsafe { RtlFreeUnicodeString(&mut self.0) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateNamedPipeW(
    path: *const u16,
    open: u32,
    mode: u32,
    instances: u32,
    outgoing: u32,
    incoming: u32,
    ms: u32,
    security: *const Security,
) -> u64 {
    const OPEN_FLAGS: u32 = ACCESS_DUPLEX
        | FLAG_FIRST_INSTANCE
        | FLAG_OVERLAPPED
        | FLAG_WRITE_THROUGH
        | SECURITY_RIGHTS;
    const MODES: u32 = NO_WAIT | READ_MESSAGES | TYPE_MESSAGES | REJECT_REMOTE;
    let (access, share) = match open & ACCESS_DUPLEX {
        ACCESS_INBOUND => (file::GENERIC_READ, file::SHARE_WRITE),
        ACCESS_OUTBOUND => (file::GENERIC_WRITE, file::SHARE_READ),
        ACCESS_DUPLEX => (
            file::GENERIC_READ | file::GENERIC_WRITE,
            file::SHARE_READ | file::SHARE_WRITE,
        ),
        _ => (0, 0),
    };
    let known = open & !OPEN_FLAGS == 0 && mode & !MODES == 0;
    if access == 0 || !known || !(1..=UNLIMITED).contains(&instances) {
        fail(error::INVALID_PARAMETER);
        return INVALID_HANDLE;
    }
    let path = match unsafe { Path::new(path) } {
        Ok(path) => path,
        Err(error) => {
            fail(error);
            return INVALID_HANDLE;
        }
    };
    let inherit = unsafe { inherits(security) };
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: &path.0,
        attributes: if inherit { object::INHERIT } else { 0 },
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    // Without a timeout, the kernel sets its own.
    let timeout = timeout(ms).unwrap_or(i64::MIN);
    let timeout: *const i64 = match ms {
        0 => ptr::null(),
        _ => &timeout,
    };
    let (mut handle, mut io) = (0, IoStatus::default());
    // SAFETY: the pointers are valid during the call.
    let status = unsafe {
        NtCreateNamedPipeFile(
            &mut handle,
            access | file::SYNCHRONIZE,
            &attributes,
            &mut io,
            share,
            match open & FLAG_FIRST_INSTANCE {
                0 => file::OPEN_IF,
                _ => file::CREATE,
            },
            match open & FLAG_OVERLAPPED {
                0 => file::SYNCHRONOUS,
                _ => 0,
            },
            (mode & TYPE_MESSAGES != 0) as u32,
            (mode & READ_MESSAGES != 0) as u32,
            mode & NO_WAIT,
            match instances {
                UNLIMITED => u32::MAX,
                instances => instances,
            },
            incoming,
            outgoing,
            timeout,
        )
    };
    match check(status) {
        FALSE => INVALID_HANDLE,
        _ => {
            SetLastError(0);
            handle
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateNamedPipeA(
    path: *const u8,
    open: u32,
    mode: u32,
    instances: u32,
    outgoing: u32,
    incoming: u32,
    ms: u32,
    security: *const Security,
) -> u64 {
    let path = unsafe { to_wide(path) };
    unsafe {
        CreateNamedPipeW(
            pointer(&path),
            open,
            mode,
            instances,
            outgoing,
            incoming,
            ms,
            security,
        )
    }
}

/// Gives a command to a pipe and waits for the answer.
fn control(handle: u64, order: u32, input: &[u8], output: &mut [u8]) -> Status {
    let mut io = IoStatus::default();
    // SAFETY: the pointers are valid during the call, and none of these commands is left pending.
    unsafe {
        NtFsControlFile(
            handle,
            0,
            0,
            0,
            &mut io,
            order,
            input.as_ptr(),
            input.len() as u32,
            output.as_mut_ptr(),
            output.len() as u32,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConnectNamedPipe(pipe: u64, overlapped: *mut Overlapped) -> Bool {
    let none = ptr::null_mut();
    let status = unsafe {
        transfer(pipe, none, overlapped, |r| {
            let (input, output) = (ptr::null(), ptr::null_mut());
            NtFsControlFile(
                pipe,
                r.event,
                r.routine,
                r.context,
                r.io,
                pipe::LISTEN,
                input,
                0,
                output,
                0,
            )
        })
    };
    finish_operation(status)
}

#[unsafe(no_mangle)]
pub extern "system" fn DisconnectNamedPipe(pipe: u64) -> Bool {
    check(control(pipe, pipe::DISCONNECT, &[], &mut []))
}

/// Waits for a free instance. The error is a Win32 one.
fn wait(path: &Path, ms: u32) -> Result<(), u32> {
    let name = path.name().unwrap_or_default();
    let request = PipeWait {
        timeout: timeout(ms).unwrap_or(i64::MIN),
        name_length: name.len() as u32 * 2,
        has_timeout: (ms != WAIT_DEFAULT) as u8,
    };
    // SAFETY: it is a structure of integers, and it is copied without the final padding.
    let header = unsafe { *(&raw const request).cast::<[u8; WAIT_NAME - 1]>() };
    let name = name.iter().flat_map(|unit| unit.to_le_bytes());
    let request: Vec<u8> = header.into_iter().chain([0]).chain(name).collect();
    // SAFETY: it has no requirements.
    let convert = |status| unsafe { RtlNtStatusToDosError(status) };
    let folder = open_folder().map_err(convert)?;
    match control(folder.0, pipe::WAIT, &request, &mut []).ok() {
        Ok(_) => Ok(()),
        Err(status) => Err(convert(status)),
    }
}

/// The folder where all the pipes are.
fn open_folder() -> Result<Handle, Status> {
    let mut path: Vec<u16> = pipe::FOLDER.encode_utf16().collect();
    let name = UnicodeString {
        length: path.len() as u16 * 2,
        maximum_length: path.len() as u16 * 2,
        buffer: path.as_mut_ptr(),
    };
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root_directory: 0,
        object_name: &name,
        attributes: 0,
        security_descriptor: 0,
        security_quality_of_service: 0,
    };
    let (mut handle, mut io) = (0, IoStatus::default());
    let access = file::READ_ATTRIBUTES | file::SYNCHRONIZE;
    let share = file::SHARE_READ | file::SHARE_WRITE;
    // SAFETY: the pointers are valid during the call.
    unsafe {
        NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut io,
            ptr::null(),
            0,
            share,
            file::OPEN,
            file::SYNCHRONOUS,
            0,
            0,
        )
    }
    .ok()?;
    Ok(Handle(handle))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitNamedPipeW(path: *const u16, ms: u32) -> Bool {
    match unsafe { Path::new(path) }.and_then(|path| wait(&path, ms)) {
        Ok(()) => TRUE,
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WaitNamedPipeA(path: *const u8, ms: u32) -> Bool {
    let path = unsafe { to_wide(path) };
    unsafe { WaitNamedPipeW(pointer(&path), ms) }
}

/// Writes a result that the program may not want.
unsafe fn put(target: *mut u32, value: u32) {
    if !target.is_null() {
        unsafe { *target = value };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PeekNamedPipe(
    pipe: u64,
    target: *mut u8,
    size: u32,
    copied: *mut u32,
    available: *mut u32,
    left: *mut u32,
) -> Bool {
    const HEADER: usize = size_of::<PipePeek>();
    let size = if target.is_null() { 0 } else { size as usize };
    let mut answer = Vec::new();
    if answer.try_reserve_exact(HEADER + size).is_err() {
        return fail(error::NOT_ENOUGH_MEMORY);
    }
    answer.resize(HEADER + size, 0);
    let mut io = IoStatus::default();
    // SAFETY: the pointers are valid during the call.
    let status = unsafe {
        let (order, room) = (pipe::PEEK, answer.len() as u32);
        let output = answer.as_mut_ptr();
        NtFsControlFile(pipe, 0, 0, 0, &mut io, order, ptr::null(), 0, output, room)
    };
    if status.is_failure() {
        return check(status);
    }
    let count = io.information as usize - HEADER;
    // SAFETY: the kernel has filled in the header and `count` bytes, which fit in the destination.
    unsafe {
        let header = answer.as_ptr().cast::<PipePeek>().read_unaligned();
        if count > 0 {
            target.copy_from_nonoverlapping(answer.as_ptr().add(HEADER), count);
        }
        put(copied, count as u32);
        put(available, header.available);
        // In one of loose bytes there is no message, and Windows subtracts all the same.
        put(left, header.message.wrapping_sub(count as u32));
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeInfo(
    pipe: u64,
    flags: *mut u32,
    outgoing: *mut u32,
    incoming: *mut u32,
    instances: *mut u32,
) -> Bool {
    let information = query::<PipeLocalInformation>(pipe, file::PIPE_LOCAL_INFORMATION);
    finish(information.map(|information| unsafe {
        let messages = if information.messages != 0 {
            TYPE_MESSAGES
        } else {
            0
        };
        put(flags, (information.end * SERVER_END) | messages);
        put(outgoing, information.outgoing);
        put(incoming, information.incoming);
        put(instances, information.maximum.min(UNLIMITED));
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeHandleStateW(
    pipe: u64,
    state: *mut u32,
    instances: *mut u32,
    collected: *mut u32,
    ms: *mut u32,
    user: *mut u16,
    _user_size: u32,
) -> Bool {
    let result = query::<[u32; 2]>(pipe, file::PIPE_INFORMATION).and_then(|[read, no_wait]| {
        let information: PipeLocalInformation = query(pipe, file::PIPE_LOCAL_INFORMATION)?;
        unsafe {
            put(state, (read * READ_MESSAGES) | (no_wait * NO_WAIT));
            put(instances, information.instances);
        }
        Ok(())
    });
    if result.is_err() {
        return finish(result);
    }
    // The rest only applies to those that go to another machine.
    if !collected.is_null() || !ms.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    match user.is_null() {
        true => TRUE,
        false => fail(error::CANNOT_IMPERSONATE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeHandleStateA(
    pipe: u64,
    state: *mut u32,
    instances: *mut u32,
    collected: *mut u32,
    ms: *mut u32,
    user: *mut u8,
    user_size: u32,
) -> Bool {
    let user = user.cast();
    unsafe { GetNamedPipeHandleStateW(pipe, state, instances, collected, ms, user, user_size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetNamedPipeHandleState(
    pipe: u64,
    mode: *const u32,
    maximum: *const u32,
    ms: *const u32,
) -> Bool {
    if let Some(&mode) = unsafe { mode.as_ref() } {
        if mode & !(NO_WAIT | READ_MESSAGES) != 0 {
            return fail(error::INVALID_PARAMETER);
        }
        let new = [(mode & READ_MESSAGES != 0) as u32, mode & NO_WAIT];
        if let Err(status) = set(pipe, file::PIPE_INFORMATION, new) {
            return finish(Err(status));
        }
    }
    match maximum.is_null() && ms.is_null() {
        true => TRUE,
        false => fail(error::INVALID_PARAMETER),
    }
}

/// The client and server processes.
unsafe fn process(pipe: u64, index: usize, target: *mut u32) -> Bool {
    match query::<[u64; 2]>(pipe, file::PIPE_PROCESSES).map(|processes| processes[index]) {
        Ok(0) => fail(error::NOT_FOUND),
        Ok(process) => {
            unsafe { *target = process as u32 };
            TRUE
        }
        Err(status) => finish(Err(status)),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeClientProcessId(pipe: u64, id: *mut u32) -> Bool {
    unsafe { process(pipe, 0, id) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedPipeServerProcessId(pipe: u64, id: *mut u32) -> Bool {
    unsafe { process(pipe, 1, id) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TransactNamedPipe(
    pipe: u64,
    input: *const u8,
    input_size: u32,
    output: *mut u8,
    output_size: u32,
    read: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    // Unlike `ReadFile`, if it fails it does not say how much has been read.
    let mut count = 0;
    let status = unsafe {
        transfer(pipe, &mut count, overlapped, |r| {
            NtFsControlFile(
                pipe,
                r.event,
                r.routine,
                r.context,
                r.io,
                pipe::TRANSCEIVE,
                input,
                input_size,
                output,
                output_size,
            )
        })
    };
    if status != Status::PENDING && !status.is_failure() {
        unsafe { put(read, count) };
    }
    finish_operation(status)
}

/// Opens the pipe, sends a message, reads the answer and closes it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallNamedPipeW(
    path: *const u16,
    input: *const u8,
    input_size: u32,
    output: *mut u8,
    output_size: u32,
    read: *mut u32,
    ms: u32,
) -> Bool {
    const OPEN_EXISTING: u32 = 3;
    let access = file::GENERIC_READ | file::GENERIC_WRITE;
    let share = file::SHARE_READ | file::SHARE_WRITE;
    let start = crate::time::GetTickCount64();
    let handle = loop {
        let none = ptr::null();
        let handle =
            unsafe { crate::file::CreateFileW(path, access, share, none, OPEN_EXISTING, 0, 0) };
        if handle != INVALID_HANDLE {
            break Handle(handle);
        }
        let waited = crate::time::GetTickCount64() - start;
        let left = match ms {
            WAIT_DEFAULT | WAIT_FOREVER => ms,
            // Another one may have got there first: it carries on while there is time left.
            _ if waited >= ms as u64 => 0,
            _ => ms - waited as u32,
        };
        let expired = left == 0 && ms != WAIT_DEFAULT;
        if crate::GetLastError() != error::PIPE_BUSY || expired {
            return FALSE;
        }
        if unsafe { WaitNamedPipeW(path, left) } == FALSE {
            if crate::GetLastError() == error::SEM_TIMEOUT {
                return fail(error::PIPE_BUSY);
            }
            return FALSE;
        }
    };
    let mode = READ_MESSAGES;
    unsafe {
        let none = ptr::null();
        if SetNamedPipeHandleState(handle.0, &mode, none, none) == FALSE {
            return FALSE;
        }
        let alone = ptr::null_mut();
        TransactNamedPipe(
            handle.0,
            input,
            input_size,
            output,
            output_size,
            read,
            alone,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallNamedPipeA(
    path: *const u8,
    input: *const u8,
    input_size: u32,
    output: *mut u8,
    output_size: u32,
    read: *mut u32,
    ms: u32,
) -> Bool {
    let path = unsafe { to_wide(path) };
    unsafe {
        CallNamedPipeW(
            pointer(&path),
            input,
            input_size,
            output,
            output_size,
            read,
            ms,
        )
    }
}
