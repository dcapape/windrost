//! Telling the programs what happens: a thread for each one that wants it, which asks the service.

use super::networks::Name;
use super::{INFRASTRUCTURE, Result, ask, bytes_of, listener, own_guid, spawn, status, units};
use crate::error;
use crate::interfaces::Guid;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use wifi::service::{self, Notice, Request, notice};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

/// `L2_NOTIFICATION_DATA`.
#[repr(C)]
pub struct Message {
    source: u32,
    code: u32,
    card: Guid,
    size: u32,
    data: *const c_void,
}

const _: () = assert!(size_of::<Message>() == 40);

type Callback = unsafe extern "system" fn(*const Message, *mut c_void);

mod source {
    /// Which networks there are, and coming in and out.
    pub const NETWORKS: u32 = 8;
    /// The card.
    pub const CARD: u32 = 16;
}

#[derive(Clone, Copy)]
pub struct Wish {
    callback: Callback,
    context: usize,
    sources: u32,
}

#[derive(Default)]
pub struct Listener {
    wish: Lock<Option<Wish>>,
    /// Taken while the program is being told: whoever changes the wish waits for it to end.
    turn: Lock<()>,
    /// The thread that is telling.
    teller: AtomicU32,
    is_running: AtomicBool,
}

impl Listener {
    /// Returns what it wanted before. When it comes back, the program is no longer being told.
    pub fn set(&self, wish: Option<Wish>) -> Option<Wish> {
        let old = core::mem::replace(&mut *self.wish.lock(), wish);
        // SAFETY: it has no requirements.
        if self.teller.load(SeqCst) != unsafe { GetCurrentThreadId() } {
            drop(self.turn.lock());
        }
        old
    }

    fn tell(&self, notice: &Notice, card: Guid) {
        let (source, code) = match notice.code {
            notice::RADIO => (source::CARD, notice.code & 0xFFFF),
            code => (source::NETWORKS, code),
        };
        let turn = self.turn.lock();
        let wish = *self.wish.lock();
        let Some(wish) = wish.filter(|wish| wish.sources & source != 0) else {
            return;
        };
        let data = data(notice);
        let message = Message {
            source,
            code,
            card,
            size: data.len() as u32,
            data: match data.is_empty() {
                true => core::ptr::null(),
                false => data.as_ptr().cast(),
            },
        };
        // SAFETY: the program gave them together.
        unsafe {
            self.teller.store(GetCurrentThreadId(), SeqCst);
            (wish.callback)(&message, wish.context as *mut c_void);
            self.teller.store(0, SeqCst);
        }
        drop(turn);
    }

    fn listen(&self, mut last: u64) {
        while self.wish.lock().is_some() {
            let answer = ask(&Request::Notices(last)).ok();
            let Some((newest, notices)) = answer.and_then(|body| service::read_notices(&body))
            else {
                // Without the service nothing happens: when it is back, it is asked again.
                // SAFETY: it has no requirements.
                unsafe { super::Sleep(1000) };
                continue;
            };
            last = newest;
            let card = own_guid();
            notices.iter().for_each(|notice| self.tell(notice, card));
        }
    }
}

/// `WLAN_CONNECTION_NOTIFICATION_DATA`, in those that are about a connection.
#[repr(C)]
#[derive(Clone, Copy)]
struct Connection {
    mode: u32,
    profile: [u16; 256],
    name: Name,
    kind: u32,
    is_secure: u32,
    reason: u32,
    flags: u32,
    /// An empty text.
    xml: [u16; 2],
}

const _: () = assert!(size_of::<Connection>() == 572);

/// `WLAN_PHY_RADIO_STATE`.
type Radio = [u32; 3];

fn data(notice: &Notice) -> Vec<u8> {
    match notice.code {
        notice::CONNECTION_START
        | notice::CONNECTION_COMPLETE
        | notice::CONNECTION_FAILED
        | notice::DISCONNECTED => {
            let connection = Connection {
                mode: notice.mode,
                profile: units(&notice.profile),
                name: Name::new(&notice.network),
                kind: INFRASTRUCTURE,
                is_secure: notice.is_secure.into(),
                reason: notice.reason,
                flags: 0,
                xml: [0; 2],
            };
            bytes_of(&connection).into()
        }
        notice::RADIO => {
            let state = match super::information().is_on {
                0 => super::RADIO_OFF,
                _ => super::RADIO_ON,
            };
            bytes_of::<Radio>(&[0, state, super::RADIO_ON]).into()
        }
        _ => Vec::new(),
    }
}

fn register(handle: u64, wish: Option<Wish>) -> Result<Option<Wish>> {
    let listener: Arc<Listener> = listener(handle)?;
    let is_wanted = wish.is_some();
    // Only what happens from now on.
    let last = if is_wanted { status()?.last } else { 0 };
    let old = listener.set(wish);
    if is_wanted && !listener.is_running.swap(true, SeqCst) {
        let own = listener.clone();
        let is_started = spawn(move || {
            own.listen(last);
            own.is_running.store(false, SeqCst);
            // It may have been wanted again right when it was ending.
            if own.wish.lock().is_some() && !own.is_running.swap(true, SeqCst) {
                own.listen(last);
                own.is_running.store(false, SeqCst);
            }
        });
        if !is_started {
            listener.is_running.store(false, SeqCst);
            listener.set(None);
            return Err(error::NOT_ENOUGH_MEMORY);
        }
    }
    Ok(old)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanRegisterNotification(
    handle: u64,
    sources: u32,
    _ignores_repeated: i32,
    callback: Option<Callback>,
    context: *mut c_void,
    reserved: *const u8,
    previous: *mut u32,
) -> u32 {
    if !reserved.is_null() {
        return error::INVALID_PARAMETER;
    }
    let wish = callback.filter(|_| sources != 0).map(|callback| Wish {
        callback,
        context: context as usize,
        sources,
    });
    match register(handle, wish) {
        Ok(old) => {
            if !previous.is_null() {
                // SAFETY: the caller guarantees it.
                unsafe { previous.write_unaligned(old.map_or(0, |old| old.sources)) };
            }
            0
        }
        Err(error) => error,
    }
}
