//! Completion ports: a queue that is notified of the operations that finish, and from which several
//! threads can take notifications.

use crate::process::UserThread;
use crate::scheduler;
use crate::sync::Mutex;
use crate::wait::{self, Waitable};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{CompletionPacket, Status};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

pub struct Port {
    packets: Mutex<VecDeque<CompletionPacket>>,
    /// How many there are, to check it without taking the lock.
    count: AtomicUsize,
}

impl Port {
    pub fn new() -> Self {
        Self {
            packets: Mutex::new(VecDeque::new()),
            count: AtomicUsize::new(0),
        }
    }

    pub fn key(&self) -> usize {
        &raw const self.count as usize
    }

    /// How many notifications nobody has taken yet.
    pub fn pending(&self) -> usize {
        self.count.load(Relaxed)
    }

    pub fn is_ready(&self) -> bool {
        self.count.load(Relaxed) > 0
    }

    pub fn post(&self, packet: CompletionPacket) {
        let mut packets = self.packets.lock();
        packets.push_back(packet);
        self.count.store(packets.len(), Relaxed);
        drop(packets);
        scheduler::wake(self.key());
    }

    /// Waits until there is some notification and takes out up to `maximum`. If the wait ends for
    /// another reason, returns which one.
    pub fn take(
        self: &Arc<Self>,
        thread: &Arc<UserThread>,
        maximum: usize,
        alertable: bool,
        until: Option<u64>,
    ) -> Result<Vec<CompletionPacket>, Status> {
        loop {
            let ready = [Waitable::Port(self.clone())];
            let status = wait::wait(thread, &ready, false, alertable, until);
            if status != Status::SUCCESS {
                return Err(status);
            }
            let mut packets = self.packets.lock();
            // Otro hilo ha podido adelantarse.
            if !packets.is_empty() {
                let count = maximum.min(packets.len());
                let taken = packets.drain(..count).collect();
                self.count.store(packets.len(), Relaxed);
                return Ok(taken);
            }
        }
    }
}

/// A port and the key with which a file notifies.
type Target = (Arc<Port>, u64);

/// The port of a file or of a pipe end, if it has one.
pub struct Link {
    target: Mutex<Option<Target>>,
    /// Do not notify of what finishes before returning from the call.
    skips: AtomicBool,
}

impl Link {
    pub fn new() -> Self {
        Self {
            target: Mutex::new(None),
            skips: AtomicBool::new(false),
        }
    }

    /// It can only be done once.
    pub fn bind(&self, port: Arc<Port>, key: u64) -> Result<(), Status> {
        let mut target = self.target.lock();
        if target.is_some() {
            return Err(Status::INVALID_PARAMETER);
        }
        *target = Some((port, key));
        Ok(())
    }

    pub fn target(&self) -> Option<Target> {
        self.target.lock().clone()
    }

    /// Once enabled it cannot be removed.
    pub fn skip(&self) {
        self.skips.store(true, Relaxed);
    }

    pub fn skips(&self) -> bool {
        self.skips.load(Relaxed)
    }
}
