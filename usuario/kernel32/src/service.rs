//! How the programs of the system that the kernel opens are talked to (see `comun::keeper`), and
//! how they answer. Each request goes in its own connection: its size and its parts, each one with
//! its own.

use crate::file::{CreateFileW, FlushFileBuffers, Handle};
use crate::overlapped::{ReadFile, WriteFile};
use crate::pipe::{ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId};
use crate::process::DuplicateHandle;
use crate::processes::{OpenProcess, image_path};
use crate::thread::{CreateThread, Sleep};
use crate::{FALSE, GetLastError, INVALID_HANDLE, error};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::{CURRENT_PROCESS, rights};
use core::ptr;

/// A Win32 error.
pub type Result<T = ()> = core::result::Result<T, u32>;

/// Pieces one after another, each one with its size.
#[derive(Default)]
pub struct Parts(pub Vec<u8>);

impl Parts {
    pub fn put(mut self, part: &[u8]) -> Self {
        self.0.extend((part.len() as u32).to_le_bytes());
        self.0.extend(part);
        self
    }

    pub fn number(self, number: u64) -> Self {
        self.put(&number.to_le_bytes())
    }

    pub fn text(self, text: &[u16]) -> Self {
        let bytes: Vec<u8> = text.iter().flat_map(|unit| unit.to_le_bytes()).collect();
        self.put(&bytes)
    }
}

/// The other way round. It fails if it is not what was expected.
pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self) -> Result<&'a [u8]> {
        let split = self.0.split_first_chunk::<4>();
        let split = split
            .and_then(|(size, rest)| rest.split_at_checked(u32::from_le_bytes(*size) as usize));
        let (part, rest) = split.ok_or(error::INVALID_PARAMETER)?;
        self.0 = rest;
        Ok(part)
    }

    pub fn number(&mut self) -> Result<u64> {
        let bytes = self.take()?.try_into();
        Ok(u64::from_le_bytes(
            bytes.map_err(|_| error::INVALID_PARAMETER)?,
        ))
    }

    pub fn text(&mut self) -> Result<Vec<u16>> {
        let pairs = self.take()?.as_chunks().0.iter();
        Ok(pairs.map(|pair| u16::from_le_bytes(*pair)).collect())
    }
}

/// The most that is taken from the other side.
const LARGEST: usize = 64 << 20;

fn send(pipe: &Handle, body: &[u8]) -> Result {
    let whole = [&(body.len() as u32).to_le_bytes()[..], body].concat();
    let mut rest = &whole[..];
    while !rest.is_empty() {
        let mut done = 0;
        // SAFETY: what there is is stated.
        let size = rest.len() as u32;
        if unsafe { WriteFile(pipe.0, rest.as_ptr(), size, &mut done, ptr::null_mut()) } == FALSE {
            return Err(GetLastError());
        }
        rest = &rest[done as usize..];
    }
    Ok(())
}

fn receive(pipe: &Handle) -> Result<Vec<u8>> {
    const BROKEN_PIPE: u32 = 109;
    // It grows with what arrives: whoever says that it is a lot has to send it.
    const STEP: usize = 64 << 10;
    let read = |target: &mut Vec<u8>, size: usize| {
        while target.len() < size {
            let start = target.len();
            target.resize(size.min(start + STEP), 0);
            let (room, mut done) = (&mut target[start..], 0);
            let count = room.len() as u32;
            // SAFETY: what fits is stated.
            let read =
                unsafe { ReadFile(pipe.0, room.as_mut_ptr(), count, &mut done, ptr::null_mut()) };
            match (read, done) {
                (FALSE, _) => return Err(GetLastError()),
                (_, 0) => return Err(BROKEN_PIPE),
                _ => target.truncate(start + done as usize),
            }
        }
        Ok(())
    };
    let mut size = Vec::new();
    read(&mut size, 4)?;
    let size = size
        .first_chunk()
        .map_or(0, |size| u32::from_le_bytes(*size)) as usize;
    if size > LARGEST {
        return Err(error::BAD_LENGTH);
    }
    let mut body = Vec::new();
    read(&mut body, size)?;
    Ok(body)
}

fn path_of(pipe: &str) -> Vec<u16> {
    let path = alloc::format!("\\\\.\\pipe\\{pipe}\0");
    path.encode_utf16().collect()
}

/// The first time, the kernel opens the program when its pipe is looked for.
fn connect(pipe: &str, tries: u32) -> Result<Handle> {
    const READ_WRITE: u32 = 0xC000_0000;
    const OPEN_EXISTING: u32 = 3;
    const WAIT: u32 = 5;
    let path = path_of(pipe);
    for _ in 0..tries {
        // SAFETY: the name ends in a null.
        let pipe = unsafe {
            let none = ptr::null();
            CreateFileW(path.as_ptr(), READ_WRITE, 0, none, OPEN_EXISTING, 0, 0)
        };
        if pipe != INVALID_HANDLE {
            return Ok(Handle(pipe));
        }
        match GetLastError() {
            error::FILE_NOT_FOUND | error::PIPE_BUSY => Sleep(WAIT),
            error => return Err(error),
        }
    }
    Err(error::TIMEOUT)
}

/// What it answers, without its first part, which says how it went.
pub fn ask(pipe: &str, request: Parts) -> Result<Vec<u8>> {
    const TRIES: u32 = 6000;
    ask_soon(pipe, TRIES, request)
}

/// The same, trying it only that many times: it may be a service that is stopped.
pub fn ask_soon(pipe: &str, tries: u32, request: Parts) -> Result<Vec<u8>> {
    let pipe = connect(pipe, tries)?;
    send(&pipe, &request.0)?;
    let answer = receive(&pipe)?;
    let mut answer = Reader(&answer);
    match answer.number()? as u32 {
        0 => Ok(answer.0.to_vec()),
        error => Err(error),
    }
}

/// The program at the other side.
pub struct Client {
    pub process: Handle,
    pub path: Vec<u16>,
}

impl Client {
    fn of(pipe: &Handle) -> Result<Self> {
        const ACCESS: u32 = rights::process::QUERY_LIMITED
            | rights::process::DUPLICATE_HANDLES
            | rights::process::CREATE_PROCESS;
        let mut id = 0;
        // SAFETY: the pointer is valid during the call.
        if unsafe { GetNamedPipeClientProcessId(pipe.0, &mut id) } == FALSE {
            return Err(GetLastError());
        }
        let process = match OpenProcess(ACCESS, FALSE, id) {
            // One of a higher level, as `accounts.exe` is for a service: what it is can be known, but it
            // cannot be given anything.
            0 => match OpenProcess(rights::process::QUERY_LIMITED, FALSE, id) {
                0 => return Err(GetLastError()),
                process => Handle(process),
            },
            process => Handle(process),
        };
        let path = image_path(process.0).map_err(|_| error::ACCESS_DENIED)?;
        Ok(Self { process, path })
    }

    /// Gives it a handle with those rights.
    pub fn give(&self, handle: &Handle, access: u32) -> Result<u64> {
        let mut copy = 0;
        // SAFETY: the pointer is valid during the call.
        let done = unsafe {
            let (own, other) = (CURRENT_PROCESS, self.process.0);
            DuplicateHandle(own, handle.0, other, &mut copy, access, FALSE, 0)
        };
        match done {
            FALSE => Err(GetLastError()),
            _ => Ok(copy),
        }
    }
}

/// What a program does with each request: what it returns goes after the zero that says that it
/// went well.
pub type Serve = fn(&Client, &mut Reader) -> Result<Parts>;

unsafe extern "system" fn attend(connection: *mut (Handle, Serve)) -> u32 {
    // SAFETY: it is the one that `serve` has left for this thread.
    let (pipe, serve) = *unsafe { Box::from_raw(connection) };
    let answer = Client::of(&pipe).and_then(|client| {
        let body = receive(&pipe)?;
        serve(&client, &mut Reader(&body))
    });
    let answer = match answer {
        Ok(parts) => [Parts::default().number(0).0, parts.0].concat(),
        Err(error) => Parts::default().number(error as u64).0,
    };
    if send(&pipe, &answer).is_ok() {
        // Closing it would take away what has not been read.
        FlushFileBuffers(pipe.0);
    }
    0
}

/// Attends to the programs, each one in its own thread. It only returns if it cannot, because it is
/// not the one that the kernel opens.
pub fn serve(pipe: &str, serve: Serve) {
    const BOTH_WAYS: u32 = 3;
    const UNLIMITED: u32 = 255;
    const ROOM: u32 = 0x1_0000;
    const ALREADY_CONNECTED: u32 = 535;
    let path = path_of(pipe);
    loop {
        // SAFETY: the name ends in a null.
        let pipe = unsafe {
            let none = ptr::null();
            CreateNamedPipeW(path.as_ptr(), BOTH_WAYS, 0, UNLIMITED, ROOM, ROOM, 0, none)
        };
        if pipe == INVALID_HANDLE {
            return;
        }
        let pipe = Handle(pipe);
        // SAFETY: it waits.
        let connected = unsafe { ConnectNamedPipe(pipe.0, ptr::null_mut()) } != FALSE;
        if !connected && GetLastError() != ALREADY_CONNECTED {
            continue;
        }
        let connection = Box::into_raw(Box::new((pipe, serve)));
        // SAFETY: the thread keeps the connection.
        unsafe {
            let start = attend as *const () as u64;
            let thread = CreateThread(ptr::null(), 0, start, connection as u64, 0, ptr::null_mut());
            match thread {
                0 => drop(Box::from_raw(connection)),
                thread => drop(Handle(thread)),
            }
        }
    }
}
