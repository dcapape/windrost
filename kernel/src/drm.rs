//! What programs do with the Radeon: the calls of DRM, the interface of Linux for graphics cards, which
//! the driver understands (see `driver.rs`), and its memory, which they see as if it were theirs.
//!
//! The driver moves that memory when it needs to: it says so with `hide`, and when the program touches
//! it again the driver is asked for it.
//!
//! The memory of a process is never locked when the driver is called, because the driver locks it.

use crate::memory::paging::{NO_CACHE, WRITE_COMBINING};
use crate::memory::user::Shown;
use crate::memory::{OutOfMemory, PAGE_SIZE};
use crate::process::Process;
use crate::radeon::{self, Driver};
use crate::scheduler::{self, NORMAL, WaitFor};
use crate::sync::SpinLock;
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::nt::Status;
use core::ffi::{c_int, c_uint, c_void};
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The data of a call: more than what any of them takes.
const LONGEST: usize = 1024;
/// How many times it can be open at once. It is that of `amdgpu/host.h`.
const MOST_OPEN: u32 = 4096;

/// The numbers that are in use.
static OPEN: SpinLock<BTreeSet<u32>> = SpinLock::new(BTreeSet::new());

/// What a call takes and returns, aligned for the structures of the driver.
pub struct Data {
    words: [u64; LONGEST / 8],
    size: usize,
}

impl Data {
    pub fn new(size: usize) -> Result<Self, Status> {
        if size > LONGEST {
            return Err(Status::INVALID_PARAMETER);
        }
        let words = [0; LONGEST / 8];
        Ok(Self { words, size })
    }

    pub fn bytes(&mut self) -> &mut [u8] {
        let start = self.words.as_mut_ptr().cast::<u8>();
        // SAFETY: `size` is never more than what there is, and any byte is good.
        unsafe { core::slice::from_raw_parts_mut(start, self.size) }
    }
}

/// The card, open by a program.
pub struct File {
    driver: &'static Driver,
    number: u32,
}

impl File {
    pub fn open() -> Result<Self, Status> {
        let driver = radeon::ready().ok_or(Status::NO_SUCH_DEVICE)?;
        let number = {
            let mut open = OPEN.lock();
            let free = (0..MOST_OPEN).find(|number| !open.contains(number));
            let number = free.ok_or(Status::NO_MEMORY)?;
            open.insert(number);
            number
        };
        if (driver.open)(number) != 0 {
            OPEN.lock().remove(&number);
            return Err(Status::NO_MEMORY);
        }
        Ok(Self { driver, number })
    }

    /// One of the calls of DRM. The error is one of Unix, or zero.
    pub fn control(&self, number: u32, data: &mut Data) -> u32 {
        let size = data.size as u64;
        (self.driver.control)(self.number, number, data.words.as_mut_ptr().cast(), size) as u32
    }

    /// Shows to the process what there is at that offset, which the driver has said. Returns where.
    pub fn map(&self, process: &Arc<Process>, offset: u64, size: u64) -> Result<u64, Status> {
        if size == 0 || !offset.is_multiple_of(PAGE_SIZE) {
            return Err(Status::INVALID_PARAMETER);
        }
        let object = (self.driver.look)(self.number, offset, size);
        if object.is_null() {
            return Err(Status::INVALID_PARAMETER);
        }
        let view = Arc::new_cyclic(|itself| View {
            driver: self.driver,
            itself: itself.clone(),
            process: Arc::downgrade(process),
            object: object as usize,
            start: AtomicU64::new(0),
            size: size.next_multiple_of(PAGE_SIZE),
            offset,
            full: AtomicBool::new(false),
            pages: SpinLock::new(BTreeSet::new()),
        });
        let (start, _) = {
            let mut space = process.space.lock();
            space.reserve_device(view.size, view.clone())?
        };
        view.start.store(start, Ordering::Release);
        // All of it from now on: the kernel, unlike the program, cannot wait for a page to arrive when
        // for example a file is read there.
        for page in (start..start + view.size).step_by(PAGE_SIZE as usize) {
            let there = view.pages.lock().contains(&page);
            let result = if there {
                Ok(true)
            } else {
                view.touch(page, true)
            };
            if result != Ok(true) {
                let _ = process.space.lock().release(start);
                return Err(result.err().unwrap_or(Status::ACCESS_VIOLATION));
            }
        }
        Ok(start)
    }
}

impl Drop for File {
    fn drop(&mut self) {
        later(Task::Close(self.number));
    }
}

/// Memory of the card that a program sees.
struct View {
    driver: &'static Driver,
    itself: Weak<Self>,
    process: Weak<Process>,
    /// How the driver calls it.
    object: usize,
    start: AtomicU64,
    size: u64,
    offset: u64,
    /// There was no memory to put a page.
    full: AtomicBool,
    /// The addresses that have their page.
    pages: SpinLock<BTreeSet<u64>>,
}

impl Shown for View {
    fn object(&self) -> Option<usize> {
        Some(self.object)
    }

    fn touch(&self, address: u64, writing: bool) -> Result<bool, Status> {
        let start = self.start.load(Ordering::Acquire);
        if start == 0 {
            // Another thread has guessed the address before knowing it.
            return Ok(false);
        }
        let page = address / PAGE_SIZE * PAGE_SIZE;
        let error = (self.driver.fault)(
            self.object as *mut c_void,
            &raw const *self as u64,
            start,
            self.size,
            self.offset,
            page,
            writing as c_int,
        );
        if self.full.swap(false, Ordering::Relaxed) {
            return Err(Status::NO_MEMORY);
        }
        Ok(error == 0)
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // The memory of the process may be locked.
        let view = &raw const *self as u64;
        SEEN.lock().retain_not(view);
        later(Task::Forget(self.object));
    }
}

/// Who sees each page of the computer or of the card: to take it away from them.
struct Seen {
    pages: BTreeMap<(u64, u64), (Weak<View>, u64)>,
    of_view: BTreeMap<u64, BTreeSet<(u64, u64)>>,
}

static SEEN: SpinLock<Seen> = SpinLock::new(Seen {
    pages: BTreeMap::new(),
    of_view: BTreeMap::new(),
});

impl Seen {
    fn retain_not(&mut self, view: u64) {
        for key in self.of_view.remove(&view).into_iter().flatten() {
            self.pages.remove(&key);
        }
    }
}

/// Puts a page that the driver gives, during a call to `fault`.
pub extern "C" fn show(view: u64, page: u64, physical: u64, kind: c_uint) -> c_int {
    // SAFETY: it is that of the call in progress, which keeps it.
    let view = unsafe { &*(view as *const View) };
    let Some(process) = view.process.upgrade() else {
        return 0;
    };
    let kind = match kind {
        kind if kind & 4 != 0 => WRITE_COMBINING,
        kind if kind & 2 != 0 => NO_CACHE,
        _ => 0,
    };
    let owner = (&raw const *view).cast();
    let mut space = process.space.lock();
    match space.show_page(owner, page, physical, kind) {
        Ok(()) => {}
        Err(Status::NO_MEMORY) => {
            view.full.store(true, Ordering::Relaxed);
            return 0;
        }
        // It has just been removed.
        Err(_) => return 0,
    }
    let key = (physical, &raw const *view as u64);
    let mut seen = SEEN.lock();
    seen.pages.insert(key, (view.itself.clone(), page));
    seen.of_view.entry(key.1).or_default().insert(key);
    drop(seen);
    view.pages.lock().insert(page);
    1
}

/// Takes that page away from all the programs that see it.
pub extern "C" fn hide(physical: u64) {
    let views: Vec<_> = {
        let mut seen = SEEN.lock();
        let range = (physical, 0)..=(physical, u64::MAX);
        let found: Vec<_> = seen.pages.range(range).map(|(&key, _)| key).collect();
        let mut remove = |key: (u64, u64)| {
            if let Some(keys) = seen.of_view.get_mut(&key.1) {
                keys.remove(&key);
            }
            seen.pages.remove(&key)
        };
        found.into_iter().filter_map(&mut remove).collect()
    };
    for (view, page) in views {
        let Some(view) = view.upgrade() else {
            continue;
        };
        if let Some(process) = view.process.upgrade() {
            process.space.lock().hide_page(page, physical);
            view.pages.lock().remove(&page);
        }
    }
}

/// What is left for a thread: whoever closes something may have the memory of its process locked, and
/// the driver may take long.
enum Task {
    Close(u32),
    Forget(usize),
}

static TASKS: SpinLock<VecDeque<Task>> = SpinLock::new(VecDeque::new());

fn key() -> usize {
    &raw const TASKS as usize
}

fn later(task: Task) {
    TASKS.lock().push_back(task);
    scheduler::wake(key());
}

/// To be called before the first program opens the card.
pub fn init() -> Result<(), OutOfMemory> {
    scheduler::spawn("Radeon", NORMAL, || {
        loop {
            scheduler::block(WaitFor::Key(key()), None, || TASKS.lock().is_empty());
            let Some(task) = TASKS.lock().pop_front() else {
                continue;
            };
            let Some(driver) = radeon::ready() else {
                continue;
            };
            match task {
                Task::Close(number) => {
                    (driver.close)(number);
                    OPEN.lock().remove(&number);
                }
                Task::Forget(object) => (driver.forget)(object as *mut c_void),
            }
        }
    })?;
    Ok(())
}
