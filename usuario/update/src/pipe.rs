//! The pipe between the service and its window.

use ordenes::registry::wide;
use std::io;
use updates::{LONGEST, PIPE, Request, State};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateNamedPipeW(
        path: *const u16,
        open: u32,
        mode: u32,
        instances: u32,
        outgoing: u32,
        incoming: u32,
        ms: u32,
        security: usize,
    ) -> usize;
    fn ConnectNamedPipe(pipe: usize, overlapped: usize) -> i32;
    fn DisconnectNamedPipe(pipe: usize) -> i32;
    fn FlushFileBuffers(pipe: usize) -> i32;
    fn CloseHandle(handle: usize) -> i32;
    fn GetNamedPipeClientProcessId(pipe: usize, id: *mut u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> usize;
    fn ReadFile(file: usize, data: *mut u8, size: u32, read: *mut u32, overlapped: usize) -> i32;
    fn WriteFile(
        file: usize,
        data: *const u8,
        size: u32,
        written: *mut u32,
        overlapped: usize,
    ) -> i32;
    fn CallNamedPipeW(
        path: *const u16,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
        read: *mut u32,
        ms: u32,
    ) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetTokenInformation(
        token: usize,
        class: u32,
        data: *mut u32,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn OpenProcessToken(process: usize, access: u32, token: *mut usize) -> i32;
}

/// The integrity level of a program.
fn level_of(id: u32) -> Option<u32> {
    const QUERY_LIMITED: u32 = 0x1000;
    const QUERY: u32 = 8;
    const INTEGRITY: u32 = 25;
    // SAFETY: the pointers are valid during the calls, with their sizes, and what is opened is closed.
    unsafe {
        let process = OpenProcess(QUERY_LIMITED, 0, id);
        if process == 0 {
            return None;
        }
        let (mut token, mut needed, mut data) = (0, 0, [0u64; 8]);
        let is_open = OpenProcessToken(process, QUERY, &mut token) != 0;
        CloseHandle(process);
        if !is_open {
            return None;
        }
        let (target, size) = (data.as_mut_ptr().cast(), size_of_val(&data) as u32);
        let is_known = GetTokenInformation(token, INTEGRITY, target, size, &mut needed) != 0;
        CloseHandle(token);
        // The level is the last number of the identifier that goes at the end.
        let last = (needed as usize / 4).checked_sub(1)?;
        let number = data.get(last / 2)?.to_le_bytes();
        let number = number.as_chunks().0.get(last % 2)?;
        is_known.then(|| u32::from_le_bytes(*number))
    }
}

/// A program that has connected to the service.
pub struct Client(usize);

impl Client {
    /// Waits for one.
    pub fn wait() -> io::Result<Self> {
        const DUPLEX: u32 = 3;
        const MESSAGES: u32 = 4 | 2;
        const REJECT_REMOTE: u32 = 8;
        const UNLIMITED: u32 = 255;
        const ROOM: u32 = 4096;
        const INVALID: usize = usize::MAX;
        const NO_DATA: i32 = 232;
        const PIPE_CONNECTED: i32 = 535;
        let mode = MESSAGES | REJECT_REMOTE;
        let path = wide(PIPE);
        // SAFETY: the path ends in a null.
        let pipe =
            unsafe { CreateNamedPipeW(path.as_ptr(), DUPLEX, mode, UNLIMITED, ROOM, ROOM, 0, 0) };
        if pipe == INVALID {
            return Err(io::Error::last_os_error());
        }
        let client = Self(pipe);
        // SAFETY: the pipe is open.
        if unsafe { ConnectNamedPipe(client.0, 0) } == 0 {
            let error = io::Error::last_os_error();
            // It connected before waiting for it, or has even left: it is seen when reading.
            if !matches!(error.raw_os_error(), Some(NO_DATA | PIPE_CONNECTED)) {
                return Err(error);
            }
        }
        Ok(client)
    }

    /// Requests are short: what does not fit is not one.
    pub fn read(&self) -> Option<Request> {
        let mut data = [0; 4096];
        let mut count = 0;
        // SAFETY: that is how much fits.
        let is_read =
            unsafe { ReadFile(self.0, data.as_mut_ptr(), data.len() as u32, &mut count, 0) };
        let text = str::from_utf8(&data[..count as usize]).ok()?;
        Request::read(text).filter(|_| is_read != 0)
    }

    pub fn is_administrator(&self) -> bool {
        const HIGH: u32 = 0x3000;
        let mut id = 0;
        // SAFETY: the pointer is valid during the call.
        let is_known = unsafe { GetNamedPipeClientProcessId(self.0, &mut id) } != 0;
        is_known && level_of(id).is_some_and(|level| level >= HIGH)
    }

    pub fn answer(&self, state: &str) {
        let mut written = 0;
        let size = state.len() as u32;
        // SAFETY: that is how much there is. It waits for the other side to read it.
        unsafe {
            WriteFile(self.0, state.as_ptr(), size, &mut written, 0);
            FlushFileBuffers(self.0);
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: nobody else uses it.
        unsafe {
            DisconnectNamedPipe(self.0);
            CloseHandle(self.0);
        }
    }
}

/// Asks the service for something and returns how everything is afterwards.
pub fn ask(request: &Request) -> io::Result<State> {
    const PATIENCE: u32 = 2000;
    let (path, request) = (wide(PIPE), request.write());
    let mut answer = vec![0; LONGEST];
    let mut count = 0;
    // SAFETY: the pointers are valid during the call, with their sizes.
    let is_done = unsafe {
        CallNamedPipeW(
            path.as_ptr(),
            request.as_ptr(),
            request.len() as u32,
            answer.as_mut_ptr(),
            answer.len() as u32,
            &mut count,
            PATIENCE,
        )
    };
    match is_done {
        0 => Err(io::Error::last_os_error()),
        _ => {
            let answer = String::from_utf8_lossy(&answer[..count as usize]);
            Ok(State::read(&answer))
        }
    }
}
