//! Completion ports: a queue that is notified of the operations that finish, and from which several
//! threads can take notifications.

use crate::process::UserThread;
use crate::scheduler;
use crate::sync::Mutex;
use crate::wait::{self, Outcome, Waitable};
use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::{CompletionPacket, Status};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

pub struct Port {
    state: Mutex<State>,
    /// How many notifications there are, to check it without taking the lock.
    count: AtomicUsize,
    /// How many times the associations have changed.
    changes: AtomicUsize,
}

struct State {
    /// With the association each one comes from, if it does.
    packets: VecDeque<(CompletionPacket, Option<Arc<WaitPacket>>)>,
    associations: Vec<Association>,
}

/// An object that will notify the port when it becomes active. Nobody watches it: whoever waits for
/// the port also waits for it.
struct Association {
    owner: Arc<WaitPacket>,
    target: Waitable,
    packet: CompletionPacket,
}

/// Notifies a port, once, that an object has become active.
pub struct WaitPacket {
    /// The last port it was associated with.
    port: Mutex<Weak<Port>>,
}

impl WaitPacket {
    pub fn new() -> Self {
        Self {
            port: Mutex::new(Weak::new()),
        }
    }

    /// Returns whether the object was already active. In that case the notification is already in the
    /// port.
    pub fn associate(
        self: &Arc<Self>,
        thread: &Arc<UserThread>,
        port: &Arc<Port>,
        target: Waitable,
        packet: CompletionPacket,
    ) -> Result<bool, Status> {
        // A mutex would end up belonging to whoever takes the notification.
        if matches!(target, Waitable::Mutant(_) | Waitable::Port(_)) {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        }
        let mut last = self.port.lock();
        if last.upgrade().is_some_and(|port| port.has(self)) {
            return Err(Status::INVALID_PARAMETER);
        }
        *last = Arc::downgrade(port);
        let ready = wait::wait_for(
            thread,
            core::slice::from_ref(&target),
            false,
            false,
            Some(0),
        );
        let is_ready = matches!(ready, Outcome::Object(..));
        if is_ready {
            port.queue(packet, Some(self.clone()));
        } else {
            port.state.lock().associations.push(Association {
                owner: self.clone(),
                target,
                packet,
            });
            port.changed();
        }
        Ok(is_ready)
    }

    /// If the notification is already in the port, it is only taken out of there with `queued`.
    pub fn cancel(self: &Arc<Self>, queued: bool) -> Status {
        let last = self.port.lock();
        let Some(port) = last.upgrade() else {
            return Status::CANCELLED;
        };
        let mut state = port.state.lock();
        let is_own = |association: &Association| Arc::ptr_eq(&association.owner, self);
        if let Some(index) = state.associations.iter().position(is_own) {
            state.associations.swap_remove(index);
            drop(state);
            port.changed();
            return Status::SUCCESS;
        }
        let is_own = |(_, owner): &(_, Option<Arc<Self>>)| {
            owner.as_ref().is_some_and(|owner| Arc::ptr_eq(owner, self))
        };
        match state.packets.iter().position(is_own) {
            Some(index) if queued => {
                state.packets.remove(index);
                port.count.store(state.packets.len(), Relaxed);
                Status::SUCCESS
            }
            Some(_) => Status::PENDING,
            None => Status::CANCELLED,
        }
    }
}

impl Port {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                packets: VecDeque::new(),
                associations: Vec::new(),
            }),
            count: AtomicUsize::new(0),
            changes: AtomicUsize::new(0),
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

    pub fn changes(&self) -> usize {
        self.changes.load(Relaxed)
    }

    /// Whoever was waiting has to look at the associations again.
    fn changed(&self) {
        self.changes.fetch_add(1, Relaxed);
        scheduler::wake(self.key());
    }

    /// Whether the association has yet to notify, or nobody has taken its notification.
    fn has(&self, packet: &Arc<WaitPacket>) -> bool {
        let state = self.state.lock();
        let queued = state.packets.iter().filter_map(|(_, owner)| owner.as_ref());
        let waiting = state.associations.iter().map(|one| &one.owner);
        queued.chain(waiting).any(|one| Arc::ptr_eq(one, packet))
    }

    pub fn post(&self, packet: CompletionPacket) {
        self.queue(packet, None);
    }

    fn queue(&self, packet: CompletionPacket, owner: Option<Arc<WaitPacket>>) {
        let mut state = self.state.lock();
        state.packets.push_back((packet, owner));
        self.count.store(state.packets.len(), Relaxed);
        drop(state);
        scheduler::wake(self.key());
    }

    /// The object has become active, and the wait for it has ended.
    fn notify(&self, target: &Waitable) {
        let mut state = self.state.lock();
        // They may have changed since the wait began.
        let is_its = |one: &Association| one.target.is_same(target);
        let Some(index) = state.associations.iter().position(is_its) else {
            return;
        };
        let association = state.associations.swap_remove(index);
        let packet = (association.packet, Some(association.owner));
        state.packets.push_back(packet);
        self.count.store(state.packets.len(), Relaxed);
        drop(state);
        self.changed();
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
            // Before looking at them: if they change afterwards, the wait ends at once.
            let change = Waitable::PortChange(self.clone(), self.changes());
            let mut objects = Vec::from([Waitable::Port(self.clone()), change]);
            let targets = objects.len();
            let state = self.state.lock();
            objects.extend(state.associations.iter().map(|one| one.target.clone()));
            drop(state);
            match wait::wait_for(thread, &objects, false, alertable, until) {
                Outcome::Other(status) => return Err(status),
                Outcome::Object(index, _) if index >= targets => self.notify(&objects[index]),
                Outcome::Object(..) => {}
            }
            let mut state = self.state.lock();
            // Otro hilo ha podido adelantarse.
            if !state.packets.is_empty() {
                let count = maximum.min(state.packets.len());
                let taken = state.packets.drain(..count).map(|(packet, _)| packet);
                let taken = taken.collect();
                self.count.store(state.packets.len(), Relaxed);
                return Ok(taken);
            }
        }
    }
}

/// A port and the key with which a file notifies.
pub type Target = (Arc<Port>, u64);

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
