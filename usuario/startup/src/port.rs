//! A port with a name that answers the calls of `comun::csr`, each one in a thread if it takes long.

use crate::native::{self, Handle, Owned, Text};
use comun::csr::{self, Call};
use comun::lpc::{Header, kind};
use comun::nt::Status;
use std::collections::HashMap;
use std::io::{Error, Result};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// `OBJECT_ATTRIBUTES`.
#[repr(C)]
struct Attributes {
    length: u32,
    root: Handle,
    name: *const Text,
    attributes: u32,
    security: *const u8,
    quality: *const u8,
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreatePort(
        port: *mut Handle,
        attributes: *const Attributes,
        largest_connection: u32,
        largest: u32,
        pool: *const u32,
    ) -> Status;
    fn NtConnectPort(
        port: *mut Handle,
        name: *const Text,
        quality: *const [u32; 3],
        own_view: *const u8,
        other_view: *const u8,
        largest: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> Status;
    fn NtAcceptConnectPort(
        port: *mut Handle,
        context: u64,
        request: *const Header,
        accepts: u8,
        own_view: *const u8,
        other_view: *const u8,
    ) -> Status;
    fn NtCompleteConnectPort(port: Handle) -> Status;
    fn NtReplyPort(port: Handle, answer: *const Header) -> Status;
    fn NtReplyWaitReceivePort(
        port: Handle,
        context: *mut u64,
        answer: *const Header,
        message: *mut Header,
    ) -> Status;
    fn NtImpersonateClientOfPort(port: Handle, message: *const Header) -> Status;
}

/// Room for the largest message, where the header can be.
#[repr(C, align(8))]
struct Message {
    header: Header,
    call: Call,
    data: [u8; csr::LARGEST - 64],
}

impl Message {
    fn new() -> Box<Self> {
        // SAFETY: it is only numbers, and zero is fine for all of them.
        unsafe { Box::new_zeroed().assume_init() }
    }
}

/// One of the calls, which has to be answered. If it is dropped, it is answered with its status,
/// which is an error until somebody says otherwise.
pub struct Request {
    message: Box<Message>,
    listener: Arc<Owned>,
    /// The number of whoever asks, which is the same in all its calls.
    pub client: u64,
}

impl Request {
    pub fn number(&self) -> u32 {
        self.message.call.number
    }

    pub fn process(&self) -> u32 {
        self.message.header.who[0] as u32
    }

    fn arguments_size(&self) -> usize {
        (self.message.call.arguments as usize).min(self.message.data.len())
    }

    /// The arguments, if there are enough.
    pub fn arguments<T: Copy>(&self) -> Option<T> {
        csr::read(&self.message.data[..self.arguments_size()])
    }

    /// What the arguments point to.
    pub fn text(&self, text: &csr::Text) -> Option<String> {
        let start = self.arguments_size();
        let size = usize::try_from(self.message.call.captured).ok()?;
        let captured = self.message.data.get(start..start.checked_add(size)?)?;
        let units: Vec<u16> = csr::units(text, captured)?.collect();
        Some(String::from_utf16_lossy(&units))
    }

    pub fn set_arguments<T: Copy>(&mut self, new: &T) {
        let size = self.arguments_size().min(size_of::<T>());
        // SAFETY: that much fits in both.
        unsafe {
            let from = std::ptr::from_ref(new).cast::<u8>();
            self.message.data.as_mut_ptr().copy_from(from, size);
        }
    }

    pub fn finish(mut self, result: std::result::Result<(), Status>) {
        self.message.call.status = result.err().unwrap_or(Status::SUCCESS).0;
    }

    /// Does something as whoever asks.
    pub fn as_client<T>(&self, act: impl FnOnce() -> T) -> Result<T> {
        // SAFETY: it is a message of that port.
        let status = unsafe { NtImpersonateClientOfPort(self.listener.0, &self.message.header) };
        native::finish(status)?;
        let result = act();
        native::stop_impersonating();
        Ok(result)
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        // SAFETY: the message says its size, which is the one that it came with.
        unsafe { NtReplyPort(self.listener.0, &self.message.header) };
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct Server {
    listener: Arc<Owned>,
    /// The port of each client, by its number. It is closed when the client goes.
    clients: Mutex<HashMap<u64, Owned>>,
}

impl Server {
    pub fn new(name: &str) -> Result<Self> {
        const ANY_CASE: u32 = 0x40;
        let name: Vec<u16> = name.encode_utf16().collect();
        let name = Text::of(&name);
        let attributes = Attributes {
            length: size_of::<Attributes>() as u32,
            root: null_mut(),
            name: &name,
            attributes: ANY_CASE,
            security: null(),
            quality: null(),
        };
        let mut port = null_mut();
        // SAFETY: everything lasts until the end of the call.
        native::finish(unsafe {
            NtCreatePort(&mut port, &attributes, 0, csr::LARGEST as u32, null())
        })?;
        Ok(Self {
            listener: Arc::new(Owned(port)),
            clients: Mutex::new(HashMap::new()),
        })
    }

    fn accept(&self, message: &Header, next: &mut u64) {
        let mut port = null_mut();
        *next += 1;
        // SAFETY: it is a request of this port, and nothing is shown.
        unsafe {
            let status = NtAcceptConnectPort(&mut port, *next, message, 1, null(), null());
            if status.is_success() {
                lock(&self.clients).insert(*next, Owned(port));
                NtCompleteConnectPort(port);
            }
        }
    }

    /// Answers for ever. `gone` is told which client is not there any more.
    pub fn serve(&self, handle: impl Fn(Request), gone: impl Fn(u64)) -> Error {
        let mut next = 0;
        loop {
            let mut message = Message::new();
            let mut client = 0;
            // SAFETY: there is room for the largest one.
            let status = unsafe {
                let place = &raw mut message.header;
                NtReplyWaitReceivePort(self.listener.0, &mut client, null(), place)
            };
            if let Err(error) = native::finish(status) {
                return error;
            }
            match message.header.kind & kind::MASK {
                kind::CONNECTION => self.accept(&message.header, &mut next),
                kind::PORT_CLOSED => {
                    lock(&self.clients).remove(&client);
                    gone(client);
                }
                kind::REQUEST => {
                    message.call.status = Status::NOT_SUPPORTED.0;
                    let has_call = message.header.data as usize >= size_of::<Call>();
                    let request = Request {
                        message,
                        listener: self.listener.clone(),
                        client,
                    };
                    // What is too short is answered with that error.
                    if has_call {
                        handle(request);
                    }
                }
                _ => {}
            }
        }
    }
}

/// Waits until somebody answers in that port, for a while.
pub fn wait_for(name: &str) -> bool {
    const PATIENCE: Duration = Duration::from_secs(30);
    const AGAIN: Duration = Duration::from_millis(10);
    let limit = Instant::now() + PATIENCE;
    let name: Vec<u16> = name.encode_utf16().collect();
    while Instant::now() < limit {
        let mut port = null_mut();
        // SAFETY: what is null is not used, and the rest lasts until the end of the call.
        let status = unsafe {
            NtConnectPort(
                &mut port,
                &Text::of(&name),
                null(),
                null(),
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if status.is_success() {
            drop(Owned(port));
            return true;
        }
        std::thread::sleep(AGAIN);
    }
    false
}

/// Shows a notice to whoever uses the computer, until they close it or its time ends.
pub fn show(text: &str, title: &str, style: u32, limit_ms: u32) -> Result<()> {
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn MiosShowNotice(text: *const u16, title: *const u16, style: u32, ms: u32) -> Status;
    }
    let (text, title) = (ordenes::line::wide(text), ordenes::line::wide(title));
    // SAFETY: the texts end in a null.
    native::finish(unsafe { MiosShowNotice(text.as_ptr(), title.as_ptr(), style, limit_ms) })
}
