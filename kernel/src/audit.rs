//! What has to be noted in the security log about the files. The kernel only knows what has
//! happened: `services.exe` takes it from here, looks at the policy and writes it (`comun::audit`).

use crate::helper::Helper;
use crate::process::Process;
use crate::scheduler;
use crate::security;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::audit::kind;
use comun::nt::Status;
use comun::redirector::{Plain, Request};
use core::sync::atomic::{AtomicU64, Ordering::SeqCst};

static LOG: Helper = Helper::new(Status::NOT_SUPPORTED, || {});
/// How many could not be left there since the last one that could.
static LOST: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Kind {
    Used = kind::USED,
    Denied = kind::DENIED,
    Deleted = kind::DELETED,
}

/// Something that the current thread has done. It is told once the disk is released: whoever
/// takes it also needs it.
pub struct Note {
    who: Arc<Process>,
    request: Request,
    /// The path, or what the program says of a key.
    what: Vec<u8>,
}

impl Note {
    /// What the kernel does on its own is not noted.
    pub fn new(kind: Kind, id: u64, path: String, is_folder: bool, rights: u32) -> Option<Self> {
        let who = scheduler::current_thread()?.process.clone();
        let request = Request {
            operation: kind as u32,
            root: is_folder.into(),
            handle: id,
            values: [who.id, rights.into(), security::level().into()],
            ..Request::default()
        };
        let what = path.into_bytes();
        Some(Self { who, request, what })
    }

    /// What a program says that it has done with a key.
    pub fn of_key(who: &Arc<Process>, what: Vec<u8>) -> Self {
        let request = Request {
            operation: kind::KEY,
            values: [who.id, 0, security::level().into()],
            ..Request::default()
        };
        Self {
            who: who.clone(),
            request,
            what,
        }
    }

    pub fn send(self) {
        // Writing the log would have to be noted too, and that would never end.
        if LOG.serves(&self.who) {
            return;
        }
        let lost = LOST.swap(0, SeqCst);
        if lost > 0 {
            let request = Request {
                operation: kind::LOST,
                values: [lost, 0, 0],
                ..Request::default()
            };
            if !LOG.tell(request, Vec::new()) {
                LOST.fetch_add(lost + 1, SeqCst);
                return;
            }
        }
        let data = [self.who.path.as_bytes(), &[0], &self.what].concat();
        if !LOG.tell(self.request, data) {
            LOST.fetch_add(1, SeqCst);
        }
    }
}

/// Waits for the next one. If it does not fit, it stays, and the error says how much it needs.
pub fn next(
    process: &Arc<Process>,
    room: usize,
    is_doomed: impl Fn() -> bool,
) -> Result<Vec<u8>, (Status, usize)> {
    let (mut whole, mut needed) = (Vec::new(), 0);
    let taken = LOG.next(process, is_doomed, |request, data| {
        needed = size_of::<Request>() + data.len();
        if needed > room {
            return Err(Status::BUFFER_TOO_SMALL);
        }
        needed = 0;
        whole = [request.bytes(), data].concat();
        Ok(())
    });
    taken.map(|()| whole).map_err(|status| (status, needed))
}
