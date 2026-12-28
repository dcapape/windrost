//! Notifications of what happens to sockets: in an event (`WSAEventSelect`) or with a message to a
//! window (`WSAAsyncSelect`).
//!
//! Both come from the same thread, which waits on a port for what the `\Device\Afd` driver answers.
//! Each thing is notified once, and is not notified again until the program calls the corresponding
//! function: receiving, accepting, or a send that did not fit.

use crate::native::{self, CompletionPacket};
use crate::overlapped;
use crate::socket::{self, Buffer};
use crate::{Result, code, error, finish};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use comun::nt::{AfdPollInfo, Arrival, IoStatus, ObjectAttributes, Status, UnicodeString, afd};
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub const READ: u32 = 1;
pub const WRITE: u32 = 2;
pub const ACCEPT: u32 = 8;
const CONNECT: u32 = 0x10;
const CLOSE: u32 = 0x20;
const ALL: u32 = READ | WRITE | ACCEPT | CONNECT | CLOSE;

/// Who is notified.
#[derive(Clone, Copy)]
enum Target {
    Event(u64),
    Window {
        post: PostMessage,
        window: u64,
        message: u32,
    },
}

pub type PostMessage = unsafe extern "system" fn(u64, u32, u64, u64) -> i32;

/// A query to the driver. The kernel writes in it until it answers.
struct Poll {
    io: IoStatus,
    info: AfdPollInfo,
    socket: u64,
}

struct Watch {
    target: Target,
    wanted: u32,
    /// Of what it wants, what it must be notified of as soon as it happens.
    armed: u32,
    /// Whether it is connecting and has not yet been told how that ended.
    connecting: bool,
    /// The query in progress, or nothing, and what has been asked.
    poll: *mut Poll,
    asked: u32,
    /// What has happened since the last time it looked.
    seen: Events,
}

/// `WSANETWORKEVENTS`: what has happened and, for each thing, its error.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Events {
    events: u32,
    errors: [i32; 10],
}

static WATCHES: Lock<BTreeMap<u64, Watch>> = Lock::new(BTreeMap::new());
/// How many there are, to avoid taking the lock on every send if there are none.
static COUNT: AtomicU32 = AtomicU32::new(0);

/// The open driver. It answers on the port the thread waits on.
#[derive(Clone, Copy)]
struct Afd {
    handle: u64,
}

static AFD: Lock<Option<Afd>> = Lock::new(None);

impl Afd {
    /// The first time, it opens it and starts the thread.
    fn get() -> Result<Self> {
        let mut known = AFD.lock();
        if let Some(afd) = *known {
            return Ok(afd);
        }
        let afd = Self::open().ok_or(error::NO_BUFFERS)?;
        *known = Some(afd);
        Ok(afd)
    }

    fn open() -> Option<Self> {
        const SYNCHRONIZE: u32 = 0x10_0000;
        const SHARE: u32 = 3;
        const OPEN: u32 = 1;
        let mut name: [u16; 18] = [0; 18];
        for (unit, letter) in name.iter_mut().zip(r"\Device\Afd\Avisos".bytes()) {
            *unit = letter as u16;
        }
        let length = size_of_val(&name) as u16;
        let name = UnicodeString {
            length,
            maximum_length: length,
            buffer: name.as_mut_ptr(),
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
        // SAFETY: the pointers are valid during each call.
        unsafe {
            let status = native::NtCreateFile(
                &mut handle,
                SYNCHRONIZE,
                &attributes,
                &mut io,
                ptr::null(),
                0,
                SHARE,
                OPEN,
                0,
                ptr::null(),
                0,
            );
            if status != Status::SUCCESS {
                return None;
            }
            let port = native::CreateIoCompletionPort(u64::MAX, 0, 0, 0);
            if port == 0 || native::CreateIoCompletionPort(handle, port, 0, 0) == 0 {
                native::NtClose(handle);
                return None;
            }
            // The thread does not end, so the DLL cannot go away.
            native::LoadLibraryA(c"ws2_32.dll".as_ptr());
            let thread = native::CreateThread(0, 0, work, port, 0, ptr::null_mut());
            if thread == 0 {
                native::NtClose(handle);
                native::NtClose(port);
                return None;
            }
            native::NtClose(thread);
            Some(Self { handle })
        }
    }

    /// Queries a socket. Null if it is not possible.
    fn ask(self, socket: u64, events: u32) -> *mut Poll {
        const SIZE: u32 = size_of::<AfdPollInfo>() as u32;
        let info = AfdPollInfo {
            timeout: i64::MAX,
            count: 1,
            exclusive: 0,
            socket,
            events,
            status: 0,
        };
        let poll = Box::into_raw(Box::new(Poll {
            io: IoStatus::default(),
            info,
            socket,
        }));
        // SAFETY: the query lives until the thread picks up its answer.
        unsafe {
            let info = &raw mut (*poll).info;
            let status = native::NtDeviceIoControlFile(
                self.handle,
                0,
                0,
                poll as u64,
                &raw mut (*poll).io,
                afd::IOCTL_POLL,
                info,
                SIZE,
                info,
                SIZE,
            );
            if !matches!(status, Status::SUCCESS | Status::PENDING) {
                drop(Box::from_raw(poll));
                return ptr::null_mut();
            }
        }
        poll
    }

    unsafe fn cancel(self, poll: *mut Poll) {
        let mut io = IoStatus::default();
        unsafe { native::NtCancelIoFileEx(self.handle, &raw const (*poll).io, &mut io) };
    }
}

impl Watch {
    /// What must be asked now.
    fn mask(&self) -> u32 {
        let on = self.wanted & self.armed;
        let mut mask = 0;
        if on & READ != 0 {
            mask |= afd::RECEIVE;
        }
        if on & WRITE != 0 {
            mask |= afd::SEND;
        }
        if on & ACCEPT != 0 {
            mask |= afd::ACCEPT;
        }
        if on & CONNECT != 0 && self.connecting {
            mask |= afd::CONNECT | afd::CONNECT_FAIL;
        }
        if on & CLOSE != 0 {
            mask |= afd::ABORT;
            // The farewell waits until it has read what is left.
            if self.wanted & READ == 0 || self.armed & READ != 0 {
                mask |= afd::DISCONNECT;
            }
        }
        mask
    }

    /// Asks for whatever is missing.
    fn update(&mut self, socket: u64) {
        let mask = self.mask();
        let Ok(afd) = Afd::get() else {
            return;
        };
        if self.poll.is_null() {
            if mask != 0 {
                self.poll = afd.ask(socket, mask);
                self.asked = mask;
            }
        } else if mask & !self.asked != 0 {
            // On picking up the canceled one, the thread makes the new one. SAFETY: it is still in
            // progress.
            unsafe { afd.cancel(self.poll) };
        }
    }

    fn tell(&mut self, socket: u64, events: u32, status: Status) {
        let events = events & self.mask();
        let has = |event: u32| events & event != 0;
        let mut news = [None; 5];
        if has(afd::CONNECT_FAIL) {
            news[0] = Some((CONNECT, code(status)));
        } else if has(afd::CONNECT) {
            news[0] = Some((CONNECT, 0));
        }
        if has(afd::SEND) {
            news[1] = Some((WRITE, 0));
        }
        if has(afd::RECEIVE) {
            news[2] = Some((READ, 0));
        }
        if has(afd::ABORT) {
            news[3] = Some((CLOSE, error::RESET));
        } else if has(afd::DISCONNECT) && !has(afd::RECEIVE) {
            news[3] = Some((CLOSE, 0));
        }
        if has(afd::ACCEPT) {
            news[4] = Some((ACCEPT, 0));
        }
        self.connecting &= news[0].is_none();
        for (event, error) in news.into_iter().flatten() {
            self.armed &= !event;
            // SAFETY: if the event or the window no longer exist, it just fails.
            unsafe {
                match self.target {
                    Target::Event(_) => {
                        self.seen.events |= event;
                        self.seen.errors[event.trailing_zeros() as usize] = error;
                    }
                    Target::Window {
                        post,
                        window,
                        message,
                    } => {
                        post(window, message, socket, (error as u64) << 16 | event as u64);
                    }
                }
            }
        }
        if let (Target::Event(event), true) = (self.target, news.iter().any(Option::is_some)) {
            // SAFETY: same as above.
            unsafe { native::SetEvent(event) };
        }
    }
}

/// The thread that picks up the answers.
unsafe extern "system" fn work(port: u64) -> u32 {
    loop {
        let (mut packet, mut count) = (CompletionPacket::default(), 0);
        // SAFETY: the pointers are valid during the call.
        let any = unsafe {
            native::GetQueuedCompletionStatusEx(port, &mut packet, 1, &mut count, u32::MAX, 0)
        };
        if any == 0 || packet.context == 0 {
            return 0;
        }
        let poll = packet.context as *mut Poll;
        let mut watches = WATCHES.lock();
        // SAFETY: the kernel has finished with it, and now only this thread has it.
        let answer = unsafe { *Box::from_raw(poll) };
        let watch = watches.get_mut(&answer.socket);
        // It may no longer be of interest, or it may now be another socket with the same number.
        let Some(watch) = watch.filter(|watch| watch.poll == poll) else {
            continue;
        };
        watch.poll = ptr::null_mut();
        match Status(answer.io.status as u32) {
            Status::SUCCESS if answer.info.count > 0 => {
                let status = Status(answer.info.status);
                watch.tell(answer.socket, answer.info.events, status);
            }
            Status::SUCCESS | Status::CANCELLED => {}
            _ => continue,
        }
        watch.update(answer.socket);
    }
}

/// Stops notifying about a socket.
pub fn forget(socket: u64) {
    if COUNT.load(Relaxed) == 0 {
        return;
    }
    let mut watches = WATCHES.lock();
    let Some(watch) = watches.remove(&socket) else {
        return;
    };
    COUNT.fetch_sub(1, Relaxed);
    if let (false, Ok(afd)) = (watch.poll.is_null(), Afd::get()) {
        // SAFETY: with the lock, the thread has not freed it yet.
        unsafe { afd.cancel(watch.poll) };
    }
}

pub fn is_watched(socket: u64) -> bool {
    COUNT.load(Relaxed) != 0 && WATCHES.lock().contains_key(&socket)
}

/// An accepted connection notifies whoever the one waiting for it notified.
pub fn inherit(listener: u64, accepted: u64) {
    if COUNT.load(Relaxed) == 0 {
        return;
    }
    let chosen = WATCHES
        .lock()
        .get(&listener)
        .map(|watch| (watch.wanted, watch.target));
    if let Some((wanted, target)) = chosen {
        // If it is not possible, the program can request it itself.
        let _ = select(accepted, wanted, Some(target));
    }
}

/// The program has done what is needed to be notified again.
pub fn again(socket: u64, events: u32) {
    if COUNT.load(Relaxed) == 0 {
        return;
    }
    if let Some(watch) = WATCHES.lock().get_mut(&socket) {
        watch.armed |= events;
        watch.update(socket);
    }
}

/// Ha empezado a conectarse.
pub fn connecting(socket: u64) {
    if COUNT.load(Relaxed) == 0 {
        return;
    }
    if let Some(watch) = WATCHES.lock().get_mut(&socket) {
        watch.connecting = true;
        watch.armed = ALL;
        watch.update(socket);
    }
}

/// Changes who is notified. Whatever there was before is forgotten, and the socket stops blocking.
fn select(socket: u64, wanted: u32, target: Option<Target>) -> Result {
    let connecting = socket::stop_blocking(socket)?;
    forget(socket);
    let Some(target) = target else {
        return Ok(());
    };
    Afd::get()?;
    let mut watch = Watch {
        target,
        wanted,
        armed: ALL,
        connecting,
        poll: ptr::null_mut(),
        asked: 0,
        seen: Events::default(),
    };
    let mut watches = WATCHES.lock();
    watch.update(socket);
    watches.insert(socket, watch);
    COUNT.fetch_add(1, Relaxed);
    Ok(())
}

pub extern "system" fn WSAEventSelect(socket: u64, event: u64, wanted: u32) -> i32 {
    finish(match (event, wanted) {
        (_, 0) => select(socket, 0, None),
        (0, _) => Err(error::INVALID),
        _ => select(socket, wanted, Some(Target::Event(event))),
    })
}

/// The function that notifies a window. A program with windows already has `user32`.
pub fn poster() -> Option<PostMessage> {
    // SAFETY: both texts end in a null, and it is the function with that name.
    unsafe {
        let library = native::LoadLibraryA(c"user32.dll".as_ptr());
        let address = native::GetProcAddress(library, c"PostMessageW".as_ptr());
        core::mem::transmute::<u64, Option<PostMessage>>(address)
    }
}

pub extern "system" fn WSAAsyncSelect(socket: u64, window: u64, message: u32, wanted: u32) -> i32 {
    if wanted == 0 {
        return finish(select(socket, 0, None));
    }
    finish(match poster() {
        Some(post) if window != 0 => {
            let target = Target::Window {
                post,
                window,
                message,
            };
            select(socket, wanted, Some(target))
        }
        _ => Err(error::INVALID),
    })
}

/// What has happened since the last time, and forgets it.
pub unsafe extern "system" fn WSAEnumNetworkEvents(
    socket: u64,
    event: u64,
    target: *mut Events,
) -> i32 {
    if target.is_null() {
        return finish(Err(error::FAULT));
    }
    if let Err(error) = socket::check_socket(socket) {
        return finish(Err(error));
    }
    let mut watches = WATCHES.lock();
    // SAFETY: the caller guarantees it. With the lock, nobody notifies in between.
    unsafe {
        if event != 0 {
            native::ResetEvent(event);
        }
        let watch = watches.get_mut(&socket);
        *target = watch.map_or(Events::default(), |watch| core::mem::take(&mut watch.seen));
    }
    0
}

// --- Events, which are the usual ones ---

#[unsafe(no_mangle)]
pub extern "system" fn WSACreateEvent() -> u64 {
    // SAFETY: it has no requirements.
    unsafe { native::CreateEventW(0, 1, 0, 0) }
}

#[unsafe(no_mangle)]
pub extern "system" fn WSACloseEvent(event: u64) -> i32 {
    // SAFETY: it has no requirements.
    unsafe { native::CloseHandle(event) }
}

pub extern "system" fn WSASetEvent(event: u64) -> i32 {
    // SAFETY: it has no requirements.
    unsafe { native::SetEvent(event) }
}

pub extern "system" fn WSAResetEvent(event: u64) -> i32 {
    // SAFETY: it has no requirements.
    unsafe { native::ResetEvent(event) }
}

pub unsafe extern "system" fn WSAWaitForMultipleEvents(
    count: u32,
    events: *const u64,
    all: i32,
    ms: u32,
    alertable: i32,
) -> u32 {
    unsafe { native::WaitForMultipleObjectsEx(count, events, all, ms, alertable) }
}

// --- Sending from several parts ---

/// `WSAMSG`.
#[repr(C)]
pub struct Message {
    to: *const socket::Address,
    length: i32,
    buffers: *const Buffer,
    count: u32,
    control: Buffer,
    flags: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSASendMsg(
    socket: u64,
    message: *const Message,
    flags: u32,
    sent: *mut u32,
    overlapped: u64,
    routine: u64,
) -> i32 {
    if message.is_null() {
        return finish(Err(error::FAULT));
    }
    // What is requested in the control data only adjusts where it goes out, and there is only one
    // card.
    unsafe {
        let Message {
            to,
            length,
            buffers,
            count,
            ..
        } = *message;
        socket::WSASendTo(
            socket, buffers, count, sent, flags, to, length, overlapped, routine,
        )
    }
}

/// `WSARecvMsg`, which is requested from `WSAIoctl`. With the data goes whatever was requested to
/// be known about it with `IP_PKTINFO` and other options.
pub unsafe extern "system" fn WSARecvMsg(
    socket: u64,
    message: *mut Message,
    received: *mut u32,
    overlapped: u64,
    routine: u64,
) -> i32 {
    const CONTROL_CUT: u32 = 0x200;
    if message.is_null() {
        return finish(Err(error::FAULT));
    }
    let message = unsafe { &mut *message };
    let from = message.to.cast_mut();
    let (buffers, count) = (message.buffers, message.count);
    if buffers.is_null() && count > 0 {
        return finish(Err(error::FAULT));
    }
    if overlapped != 0 {
        let (flags, length) = (&raw mut message.flags, &raw mut message.length);
        let control = &raw mut message.control as u64;
        return finish(unsafe {
            overlapped::receive(
                socket,
                buffers,
                count,
                received,
                flags,
                (from, length),
                control,
                overlapped,
                routine,
            )
        });
    }
    finish((|| {
        // SAFETY: the caller guarantees it.
        let parts = match count {
            0 => &[],
            count => unsafe { core::slice::from_raw_parts(buffers, count as usize) },
        };
        let mut arrival = Arrival::default();
        // SAFETY: same as above.
        unsafe {
            let flags = message.flags as i32;
            let total = socket::receive_parts(socket, parts, flags, &mut arrival)?;
            if !from.is_null() {
                socket::Address::new(arrival.from).write(from, &mut message.length)?;
            }
            if !received.is_null() {
                *received = total;
            }
        }
        let control = &arrival.control[..arrival.length as usize];
        // SAFETY: same as above.
        if unsafe { message.control.fill(control) } {
            message.flags = 0;
            return Ok(());
        }
        message.flags = CONTROL_CUT;
        Err(error::MESSAGE_SIZE)
    })())
}
