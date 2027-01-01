//! The threads of the drivers, and the work that they leave for those of the kernel.

use super::layout::{Header, ListEntry, WorkItem, waitable};
use super::objects::{self, DriverThread, Kernel};
use crate::scheduler;
use crate::sync::SpinLock;
use crate::wait::DISPATCHER;
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{ClientId, Status};
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};

/// Those that have not ended.
static THREADS: SpinLock<Vec<Arc<DriverThread>>> = SpinLock::new(Vec::new());

/// The one that is running, if it is of a driver.
pub fn current() -> Option<Arc<DriverThread>> {
    let object = scheduler::current_object();
    let threads = THREADS.lock();
    let found = threads.iter().find(|t| Arc::as_ptr(t) as u64 == object);
    found.cloned()
}

/// Whether one that starts in that range has not ended.
pub fn uses(range: &core::ops::Range<u64>) -> bool {
    let threads = THREADS.lock();
    threads.iter().any(|thread| range.contains(&thread.start))
}

fn finish(thread: &Arc<DriverThread>) {
    THREADS.lock().retain(|one| !Arc::ptr_eq(one, thread));
    let at = Arc::as_ptr(thread);
    {
        let _guard = DISPATCHER.lock();
        // SAFETY: the lock is what it changes with.
        unsafe { (&raw const (*at).header.signaled).cast_mut().write(1) };
    }
    thread.has_ended.store(true, SeqCst);
    scheduler::wake(at as usize);
}

/// `PsCreateSystemThread`.
pub unsafe extern "win64" fn create(
    handle: *mut u64,
    _access: u32,
    _attributes: u64,
    process: u64,
    client: *mut ClientId,
    start: u64,
    context: u64,
) -> Status {
    /// They do not come from the series of those of the programs.
    static NEXT: AtomicU64 = AtomicU64::new(0x4000_0000);
    if process != 0 {
        return Status::NOT_SUPPORTED;
    }
    let none = ListEntry::NONE;
    let thread = Arc::new(DriverThread {
        header: Header {
            kind: waitable::THREAD,
            absolute: 0,
            size: (size_of::<DriverThread>() / 4) as u8,
            inserted: 0,
            signaled: 0,
            waiters: none,
        },
        id: NEXT.fetch_add(4, SeqCst),
        start,
        has_ended: AtomicBool::new(false),
    });
    THREADS.lock().push(thread.clone());
    let own = thread.clone();
    let run = move || {
        scheduler::set_current_object(Arc::as_ptr(&own) as u64);
        super::enter(|| {
            // SAFETY: it is the function that the driver has given, which has this form.
            unsafe {
                let start: unsafe extern "win64" fn(u64) = core::mem::transmute(start);
                start(context);
            }
        });
        finish(&own);
    };
    if scheduler::spawn("controlador", scheduler::NORMAL, run).is_err() {
        THREADS.lock().retain(|one| !Arc::ptr_eq(one, &thread));
        return Status::INSUFFICIENT_RESOURCES;
    }
    unsafe {
        if !client.is_null() {
            client.write(ClientId {
                process: comun::nt::SYSTEM_PROCESS,
                thread: thread.id,
            });
        }
        *handle = objects::open(Kernel::Thread(thread));
    }
    Status::SUCCESS
}

/// `PsTerminateSystemThread`. It only returns if the current one is not of a driver.
pub extern "win64" fn terminate(_status: Status) -> Status {
    let Some(thread) = current() else {
        return Status::INVALID_PARAMETER;
    };
    finish(&thread);
    drop(thread);
    scheduler::exit();
}

pub extern "win64" fn set_priority(thread: u64, priority: i32) -> i32 {
    let new = u8::try_from(priority).ok();
    scheduler::priority_of(thread, new).map_or(0, i32::from)
}

pub extern "win64" fn query_priority(thread: u64) -> i32 {
    scheduler::priority_of(thread, None).map_or(0, i32::from)
}

/// `PsGetCurrentThread`, for those that call it.
pub extern "win64" fn current_object() -> u64 {
    scheduler::current_object()
}

// Work for later.

pub type Job = Box<dyn FnOnce() + Send>;

/// A queue that some threads of the kernel attend.
pub struct Queue {
    jobs: SpinLock<VecDeque<Job>>,
    waiting: AtomicUsize,
    running: AtomicUsize,
}

impl Queue {
    pub const fn new() -> Self {
        Self {
            jobs: SpinLock::new(VecDeque::new()),
            waiting: AtomicUsize::new(0),
            running: AtomicUsize::new(0),
        }
    }

    fn key(&self) -> usize {
        self.waiting.as_ptr() as usize
    }

    /// It can be called from anywhere.
    pub fn push(&self, job: Job) {
        {
            let mut jobs = self.jobs.lock();
            jobs.push_back(job);
            self.waiting.store(jobs.len(), SeqCst);
        }
        scheduler::wake_one(self.key());
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.load(SeqCst) == 0 && self.running.load(SeqCst) == 0
    }

    pub fn attend(&self) {
        loop {
            let job = {
                let mut jobs = self.jobs.lock();
                let job = jobs.pop_front();
                if job.is_some() {
                    self.running.fetch_add(1, SeqCst);
                }
                self.waiting.store(jobs.len(), SeqCst);
                job
            };
            match job {
                Some(job) => {
                    job();
                    self.running.fetch_sub(1, SeqCst);
                }
                None => scheduler::block_while(self.key(), || self.waiting.load(SeqCst) == 0),
            }
        }
    }
}

/// What the drivers leave for later.
pub static WORK: Queue = Queue::new();
/// What the kernel finishes for them. It is apart: work that waits for an operation cannot leave its
/// end without a thread.
pub static ENDS: Queue = Queue::new();
/// Taking away from the drivers the devices that are no longer there. It is apart for the same reason:
/// they wait for what they had halfway to end.
pub static GONE: Queue = Queue::new();

/// `ExQueueWorkItem`.
pub unsafe extern "win64" fn queue_work(item: *mut WorkItem, _queue: u32) {
    let (routine, parameter) = unsafe { ((*item).routine, (*item).parameter) };
    WORK.push(Box::new(move || {
        if let Some(routine) = routine {
            // SAFETY: it is the function of the driver, which is still loaded.
            super::enter(|| unsafe { routine(parameter) });
        }
    }));
}
