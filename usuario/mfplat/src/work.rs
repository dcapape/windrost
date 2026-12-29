//! Asynchronous results and work queues: threads that call the program's functions when what they
//! asked for is ready.

use crate::common::*;
use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};

#[implement(IMFAsyncResult)]
pub struct AsyncResult {
    object: Option<IUnknown>,
    pub callback: Option<IMFAsyncCallback>,
    state: Option<IUnknown>,
    status: Mutex<HRESULT>,
}

impl IMFAsyncResult_Impl for AsyncResult_Impl {
    fn GetState(&self) -> Result<IUnknown> {
        self.state.clone().ok_or(Error::from_hresult(E_POINTER))
    }
    fn GetStatus(&self) -> Result<()> {
        lock(&self.status).ok()
    }
    fn SetStatus(&self, status: HRESULT) -> Result<()> {
        *lock(&self.status) = status;
        Ok(())
    }
    fn GetObject(&self) -> Result<IUnknown> {
        self.object.clone().ok_or(Error::from_hresult(E_POINTER))
    }
    fn GetStateNoAddRef(&self) -> Option<IUnknown> {
        // It is given without counting it.
        let state = self.state.as_ref()?;
        // SAFETY: whoever asks for it knows that it is not theirs.
        Some(unsafe { IUnknown::from_raw(state.as_raw()) })
    }
}

pub fn result(
    object: Option<IUnknown>,
    callback: Option<IMFAsyncCallback>,
    state: Option<IUnknown>,
) -> IMFAsyncResult {
    let status = Mutex::new(HRESULT(0));
    AsyncResult {
        object,
        callback,
        state,
        status,
    }
    .into()
}

/// Something to be done in a queue.
type Work = Box<dyn FnOnce() + Send>;

struct Item {
    key: u64,
    work: Work,
}

/// A queue with its threads, which start when there is something to do.
struct Queue {
    items: Mutex<VecDeque<Item>>,
    arrived: Condvar,
    most: usize,
    threads: Mutex<usize>,
    idle: AtomicU32,
    is_closed: std::sync::atomic::AtomicBool,
}

/// The threads are ours: the library cannot go away while they are there.
pub fn stay() {
    static STAYS: OnceLock<()> = OnceLock::new();
    STAYS.get_or_init(|| {
        let mut module = HMODULE::default();
        let flags = GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS;
        // SAFETY: the address is of this library.
        let _ = unsafe { GetModuleHandleExW(flags, PCWSTR(stay as *const u16), &mut module) };
    });
}

pub fn thread(name: &str, work: impl FnOnce() + Send + 'static) {
    stay();
    let builder = std::thread::Builder::new().name(name.into());
    let _ = builder.spawn(move || {
        // SAFETY: each thread enters and leaves once.
        unsafe {
            use windows::Win32::System::Com::{
                COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
            };
            let is_in = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            // An error of the program's in its function does not take the thread with it.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            if is_in {
                CoUninitialize();
            }
        }
    });
}

impl Queue {
    fn new(most: usize) -> Arc<Self> {
        Arc::new(Self {
            items: Mutex::default(),
            arrived: Condvar::new(),
            most,
            threads: Mutex::new(0),
            idle: AtomicU32::new(0),
            is_closed: false.into(),
        })
    }

    fn put(self: &Arc<Self>, item: Item) {
        lock(&self.items).push_back(item);
        let mut threads = lock(&self.threads);
        if self.idle.load(Relaxed) == 0 && *threads < self.most {
            *threads += 1;
            let queue = self.clone();
            thread("mf work", move || queue.run());
        }
        drop(threads);
        self.arrived.notify_one();
    }

    fn run(&self) {
        let mut items = lock(&self.items);
        loop {
            if let Some(item) = items.pop_front() {
                drop(items);
                let work = std::panic::AssertUnwindSafe(item.work);
                let _ = std::panic::catch_unwind(work);
                items = lock(&self.items);
                continue;
            }
            if self.is_closed.load(Relaxed) {
                return;
            }
            self.idle.fetch_add(1, Relaxed);
            items = self
                .arrived
                .wait(items)
                .unwrap_or_else(|broken| broken.into_inner());
            self.idle.fetch_sub(1, Relaxed);
        }
    }
}

const STANDARD: u32 = 1;
const MULTITHREADED: u32 = 5;
/// Those of the program start here.
const FIRST_OWN: u32 = 0x1_0000;

/// The queues there are, and how many times each one of the program's has been locked.
fn queues() -> &'static Mutex<HashMap<u32, (Arc<Queue>, u32)>> {
    static QUEUES: OnceLock<Mutex<HashMap<u32, (Arc<Queue>, u32)>>> = OnceLock::new();
    QUEUES.get_or_init(Mutex::default)
}

fn find(id: u32) -> Result<Arc<Queue>> {
    let mut queues = lock(queues());
    if id >= FIRST_OWN {
        let found = queues.get(&id).map(|queue| queue.0.clone());
        return found.ok_or(Error::from_hresult(MF_E_INVALID_WORKQUEUE));
    }
    // The ones that there always are.
    let (id, most) = match id {
        MULTITHREADED | 7 => (MULTITHREADED, 8),
        0 => (STANDARD, 4),
        1..=4 => (id, 4),
        _ => return fail(MF_E_INVALID_WORKQUEUE),
    };
    let queue = queues.entry(id).or_insert_with(|| (Queue::new(most), 1));
    Ok(queue.0.clone())
}

pub fn allocate_queue(most: usize) -> u32 {
    static NEXT: AtomicU32 = AtomicU32::new(FIRST_OWN);
    let id = NEXT.fetch_add(1, Relaxed);
    lock(queues()).insert(id, (Queue::new(most), 1));
    id
}

pub fn release_queue(id: u32) -> Result<()> {
    let mut queues = lock(queues());
    if id < FIRST_OWN {
        return Ok(());
    }
    let Some(queue) = queues.get_mut(&id) else {
        return fail(MF_E_INVALID_WORKQUEUE);
    };
    queue.1 -= 1;
    if queue.1 == 0 {
        // What was already in it is still done.
        queue.0.is_closed.store(true, Relaxed);
        queue.0.arrived.notify_all();
        queues.remove(&id);
    }
    Ok(())
}

fn next_key() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

pub fn run_in(id: u32, work: impl FnOnce() + Send + 'static) -> Result<u64> {
    let key = next_key();
    let work = Box::new(work);
    find(id)?.put(Item { key, work });
    Ok(key)
}

/// Calls the function of a result, in the queue that it prefers or in that one.
pub fn invoke_in(id: u32, result: &IMFAsyncResult) -> Result<u64> {
    let own = result.cast_object_ref::<AsyncResult>();
    let callback = own.map(|own| own.callback.clone());
    let callback = callback
        .ok()
        .flatten()
        .ok_or(Error::from_hresult(E_INVALIDARG))?;
    let (mut flags, mut wanted) = (0, id);
    // SAFETY: a call to the program.
    let has_wish = unsafe { callback.GetParameters(&mut flags, &mut wanted) }.is_ok();
    let id = if id == 0 && has_wish { wanted } else { id };
    let pair = Free((callback, result.clone()));
    run_in(id, move || {
        let pair = pair;
        let Free((callback, result)) = pair;
        // SAFETY: the same.
        let _ = unsafe { callback.Invoke(&result) };
    })
}

pub fn invoke(result: &IMFAsyncResult) -> Result<()> {
    invoke_in(0, result).map(|_| ())
}

/// What is waiting for its moment.
struct Timers {
    items: Mutex<Vec<(Instant, u64, Free<IMFAsyncResult>)>>,
    changed: Condvar,
}

fn timers() -> &'static Timers {
    static TIMERS: OnceLock<Timers> = OnceLock::new();
    TIMERS.get_or_init(|| {
        thread("mf timer", || {
            let timers = timers();
            let mut items = lock(&timers.items);
            loop {
                let next = items.iter().map(|item| item.0).min();
                let now = Instant::now();
                let wait = next.map_or(Duration::from_secs(60), |next| {
                    next.saturating_duration_since(now)
                });
                if let Some(index) = items.iter().position(|item| item.0 <= now) {
                    let item = items.remove(index);
                    drop(items);
                    let _ = invoke(&item.2.0);
                    items = lock(&timers.items);
                    continue;
                }
                let waited = timers.changed.wait_timeout(items, wait);
                items = waited.unwrap_or_else(|broken| broken.into_inner()).0;
            }
        });
        Timers {
            items: Mutex::default(),
            changed: Condvar::new(),
        }
    })
}

fn cancel(key: u64) -> Result<()> {
    let mut items = lock(&timers().items);
    if let Some(index) = items.iter().position(|item| item.1 == key) {
        drop(items.remove(index));
        return Ok(());
    }
    drop(items);
    let all: Vec<_> = lock(queues())
        .values()
        .map(|queue| queue.0.clone())
        .collect();
    for queue in all {
        let mut items = lock(&queue.items);
        if let Some(index) = items.iter().position(|item| item.key == key) {
            let item = items.remove(index);
            drop(items);
            drop(item);
            return Ok(());
        }
    }
    fail(MF_E_NOT_FOUND)
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateAsyncResult(
    object: Ref<IUnknown>,
    callback: Ref<IMFAsyncCallback>,
    state: Ref<IUnknown>,
    target: *mut *mut c_void,
) -> HRESULT {
    let result = result(object.cloned(), callback.cloned(), state.cloned());
    guard(|| unsafe { give(target, result) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFInvokeCallback(result: Ref<IMFAsyncResult>) -> HRESULT {
    guard(|| invoke(result.ok()?))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFPutWorkItem(
    queue: u32,
    callback: Ref<IMFAsyncCallback>,
    state: Ref<IUnknown>,
) -> HRESULT {
    let result = result(None, callback.cloned(), state.cloned());
    guard(|| invoke_in(queue, &result).map(|_| ()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFPutWorkItem2(
    queue: u32,
    _priority: i32,
    callback: Ref<IMFAsyncCallback>,
    state: Ref<IUnknown>,
) -> HRESULT {
    unsafe { MFPutWorkItem(queue, callback, state) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFPutWorkItemEx(queue: u32, result: Ref<IMFAsyncResult>) -> HRESULT {
    guard(|| invoke_in(queue, result.ok()?).map(|_| ()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFPutWorkItemEx2(
    queue: u32,
    _priority: i32,
    result: Ref<IMFAsyncResult>,
) -> HRESULT {
    unsafe { MFPutWorkItemEx(queue, result) }
}

/// Milliseconds, less than zero, to wait.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFScheduleWorkItemEx(
    result: Ref<IMFAsyncResult>,
    wait: i64,
    key: *mut u64,
) -> HRESULT {
    guard(|| {
        let own = next_key();
        let when = Instant::now() + Duration::from_millis(wait.unsigned_abs());
        let timers = timers();
        lock(&timers.items).push((when, own, Free(result.ok()?.clone())));
        timers.changed.notify_one();
        unsafe { put(key, own) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFScheduleWorkItem(
    callback: Ref<IMFAsyncCallback>,
    state: Ref<IUnknown>,
    wait: i64,
    key: *mut u64,
) -> HRESULT {
    let result = Some(result(None, callback.cloned(), state.cloned()));
    // SAFETY: a reference to an object is like its pointer.
    unsafe { MFScheduleWorkItemEx(std::mem::transmute_copy(&result), wait, key) }
}

/// When something that is being waited for happens.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFPutWaitingWorkItem(
    event: HANDLE,
    _priority: i32,
    result: Ref<IMFAsyncResult>,
    key: *mut u64,
) -> HRESULT {
    guard(|| {
        let pair = Free((event, result.ok()?.clone()));
        thread("mf wait", move || {
            let pair = pair;
            let Free((event, result)) = pair;
            // SAFETY: the program keeps it open until it is called.
            unsafe { WaitForSingleObject(event, INFINITE) };
            let _ = invoke(&result);
        });
        unsafe { put(key, next_key()) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn MFCancelWorkItem(key: u64) -> HRESULT {
    guard(|| cancel(key))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFAllocateWorkQueue(target: *mut u32) -> HRESULT {
    unsafe { MFAllocateWorkQueueEx(0, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFAllocateWorkQueueEx(kind: i32, target: *mut u32) -> HRESULT {
    const SEVERAL_THREADS: i32 = 2;
    guard(|| {
        if target.is_null() {
            return fail(E_POINTER);
        }
        unsafe { *target = allocate_queue(if kind == SEVERAL_THREADS { 8 } else { 1 }) };
        Ok(())
    })
}

/// One that does one thing at a time over another.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFAllocateSerialWorkQueue(_queue: u32, target: *mut u32) -> HRESULT {
    unsafe { MFAllocateWorkQueueEx(0, target) }
}

#[unsafe(no_mangle)]
pub extern "system" fn MFLockWorkQueue(queue: u32) -> HRESULT {
    guard(|| match lock(queues()).get_mut(&queue) {
        Some(queue) => {
            queue.1 += 1;
            Ok(())
        }
        None if queue < FIRST_OWN => Ok(()),
        None => fail(MF_E_INVALID_WORKQUEUE),
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn MFUnlockWorkQueue(queue: u32) -> HRESULT {
    guard(|| release_queue(queue))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFLockSharedWorkQueue(
    _class: PCWSTR,
    _priority: i32,
    task: *mut u32,
    target: *mut u32,
) -> HRESULT {
    unsafe {
        put(task, 0);
        put(target, MULTITHREADED);
    }
    HRESULT(0)
}

/// The threads do not have the priorities of `avrt`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFGetWorkQueueMMCSSPriority(
    _queue: u32,
    target: *mut i32,
) -> HRESULT {
    unsafe { put(target, 0) };
    HRESULT(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn MFLockPlatform() -> HRESULT {
    HRESULT(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn MFUnlockPlatform() -> HRESULT {
    HRESULT(0)
}

/// Milliseconds between the calls of `MFAddPeriodicCallback`.
const PERIOD: u32 = 10;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFGetTimerPeriodicity(target: *mut u32) -> HRESULT {
    unsafe { put(target, PERIOD) };
    HRESULT(0)
}

type Periodic = unsafe extern "system" fn(*mut c_void);

fn periodic() -> &'static Mutex<Vec<u32>> {
    static PERIODIC: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    &PERIODIC
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFAddPeriodicCallback(
    callback: Option<Periodic>,
    context: Ref<IUnknown>,
    key: *mut u32,
) -> HRESULT {
    guard(|| {
        let callback = callback.ok_or(Error::from_hresult(E_POINTER))?;
        let own = next_key() as u32;
        lock(periodic()).push(own);
        let context = Free(context.cloned());
        thread("mf periodic", move || {
            let context = context;
            while lock(periodic()).contains(&own) {
                let object = context
                    .0
                    .as_ref()
                    .map_or(std::ptr::null_mut(), |c| c.as_raw());
                // SAFETY: the program gave them.
                unsafe { callback(object) };
                std::thread::sleep(Duration::from_millis(PERIOD as u64));
            }
        });
        unsafe { put(key, own) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn MFRemovePeriodicCallback(key: u32) -> HRESULT {
    lock(periodic()).retain(|own| *own != key);
    HRESULT(0)
}
