//! Memory shared by several processes (`NtCreateSection`): on its own, or the contents of a file.
//! The pages are allocated or read the first time someone touches them, and those of a file are
//! written to it on removing each view.

use crate::fs::OpenFile;
use crate::memory::{PAGE_SIZE, frames, phys_to_virt, user};
use crate::sync::Mutex;
use alloc::collections::BTreeMap;
use alloc::collections::btree_map::Entry;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Status, memory};
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

type Result<T = ()> = core::result::Result<T, Status>;

/// How many pages of a file are read at once.
const CLUSTER: u64 = 16;
/// How many are written together.
const TOGETHER: usize = 16;

/// How many files there are like this. With none, reading and writing do not have to check
/// anything.
static MAPPED_FILES: AtomicUsize = AtomicUsize::new(0);

struct Page {
    frame: u64,
    /// Someone may have changed it after it was saved.
    changed: bool,
}

/// What is shared. There is only one per file, even if several processes request it.
pub struct Body {
    file: Option<Arc<OpenFile>>,
    /// With permission to write to the file, if someone has given it.
    writer: Mutex<Option<Arc<OpenFile>>>,
    /// Those that someone has touched, by their number.
    pages: Mutex<BTreeMap<u64, Page>>,
    /// The views through which it can be changed.
    writers: AtomicUsize,
    /// Pages requested from the system on creating it.
    charged: AtomicU64,
}

/// A section, which is what has a handle and a name.
pub struct Section {
    pub body: Arc<Body>,
    pub size: u64,
    /// The most that can be done with it.
    protection: u32,
    /// How it was asked for.
    kind: u32,
}

fn writes(protection: u32) -> bool {
    matches!(protection, memory::READ_WRITE | memory::EXECUTE_READ_WRITE)
}

impl Section {
    pub fn new(file: Option<Arc<OpenFile>>, size: u64, protection: u32, kind: u32) -> Result<Self> {
        let (body, size) = match file {
            Some(file) => Self::of_file(&file, size, writes(protection))?,
            None if size == 0 => return Err(Status::INVALID_PARAMETER),
            None => {
                let pages = match kind & memory::SEC_RESERVE {
                    0 => size.div_ceil(PAGE_SIZE),
                    _ => 0,
                };
                user::charge_shared(pages)?;
                let size = size
                    .checked_next_multiple_of(PAGE_SIZE)
                    .ok_or(Status::SECTION_TOO_BIG)?;
                (Arc::new(Body::new(None, pages)), size)
            }
        };
        Ok(Self {
            body,
            size,
            protection,
            kind,
        })
    }

    fn of_file(file: &OpenFile, wanted: u64, changes: bool) -> Result<(Arc<Body>, u64)> {
        if changes && !file.can_write() || !file.can_read() {
            return Err(Status::ACCESS_DENIED);
        }
        let current = file.entry()?.size;
        let size = if wanted == 0 { current } else { wanted };
        if size == 0 {
            return Err(Status::MAPPED_FILE_SIZE_ZERO);
        }
        if size > current {
            // Requesting more than the file extends it.
            match changes {
                true => file.set_size(size)?,
                false => return Err(Status::SECTION_TOO_BIG),
            }
        }
        let file = Arc::new(file.for_section()?);
        let body = file.body(|| Arc::new(Body::new(Some(file.clone()), 0)))?;
        if changes {
            let old = body.writer.lock().replace(file);
            // Closing the file takes other locks.
            drop(old);
        }
        Ok((body, size))
    }

    /// Whether it can be viewed with those permissions.
    /// Its `SEC_*`, with the one that says that it is of a file.
    pub fn attributes(&self) -> u32 {
        const SEC_FILE: u32 = 0x80_0000;
        const SEC_COMMIT: u32 = 0x800_0000;
        match (&self.body.file, self.kind) {
            (Some(_), kind) => kind & !SEC_COMMIT | SEC_FILE,
            (None, 0) => SEC_COMMIT,
            (None, kind) => kind,
        }
    }

    pub fn allows(&self, protection: u32) -> bool {
        !writes(protection) || writes(self.protection)
    }
}

impl Body {
    fn new(file: Option<Arc<OpenFile>>, charged: u64) -> Self {
        if file.is_some() {
            MAPPED_FILES.fetch_add(1, Ordering::Relaxed);
        }
        Self {
            file,
            writer: Mutex::new(None),
            pages: Mutex::new(BTreeMap::new()),
            writers: AtomicUsize::new(0),
            charged: AtomicU64::new(charged),
        }
    }

    /// The frame of a page, which belongs to everyone. With `changing`, it is going to be written
    /// to.
    pub fn frame(&self, index: u64, changing: bool) -> Result<u64> {
        let mut pages = self.pages.lock();
        if let Some(file) = &self.file
            && !pages.contains_key(&index)
        {
            load(file, index, &mut pages)?;
        }
        let page = match pages.entry(index) {
            Entry::Occupied(page) => page.into_mut(),
            Entry::Vacant(place) => {
                let frame = frames::allocate_spare().map_err(|_| Status::NO_MEMORY)?;
                let changed = false;
                place.insert(Page { frame, changed })
            }
        };
        page.changed |= changing;
        Ok(page.frame)
    }

    pub fn add_writer(&self) {
        self.writers.fetch_add(1, Ordering::Relaxed);
    }

    /// A view through which it could be changed has been removed, and no processor remembers it any
    /// more: what has changed goes to the file.
    pub fn remove_writer(&self) {
        self.writers.fetch_sub(1, Ordering::Relaxed);
        // If the disk fails there is nobody to tell: Windows does not tell either.
        let _ = self.flush();
    }

    /// Writes what has changed to the file. While there is someone who can keep changing it, those
    /// pages will be written again next time.
    pub fn flush(&self) -> Result {
        let Some(writer) = self.writer.lock().clone() else {
            return Ok(());
        };
        let mut pages = self.pages.lock();
        // Whoever wants to change a page goes through that lock first.
        let is_last = self.writers.load(Ordering::Relaxed) == 0;
        let size = writer.entry()?.size;
        let mut waiting: Vec<u8> = Vec::new();
        let mut start = 0;
        let mut result = Ok(());
        let mut write = |start: u64, data: &mut Vec<u8>| {
            if !data.is_empty() {
                let done = writer.write(Some(start), data).map(|_| ());
                result = result.and(done);
                data.clear();
            }
        };
        for (&index, page) in pages.iter_mut().filter(|(_, page)| page.changed) {
            let place = index * PAGE_SIZE;
            // The file may have shrunk.
            let Some(left) = size.checked_sub(place).filter(|&left| left > 0) else {
                break;
            };
            let follows = start + waiting.len() as u64 == place;
            if !follows || waiting.len() >= TOGETHER * PAGE_SIZE as usize {
                write(start, &mut waiting);
            }
            if waiting.is_empty() {
                start = place;
            }
            // SAFETY: the frame is from here, and is one page long.
            let data = unsafe {
                let source = phys_to_virt::<u8>(page.frame);
                core::slice::from_raw_parts(source, left.min(PAGE_SIZE) as usize)
            };
            waiting.extend_from_slice(data);
            page.changed &= !is_last;
        }
        write(start, &mut waiting);
        result
    }

    /// Goes through the pages that already have a frame in a part of the file: which one it is,
    /// where it starts in it and which piece of the request corresponds to it.
    fn each(&self, offset: u64, length: usize, mut action: impl FnMut(*mut u8, usize, usize)) {
        let pages = self.pages.lock();
        let end = offset + length as u64;
        for (&index, page) in pages.range(offset / PAGE_SIZE..end.div_ceil(PAGE_SIZE)) {
            let place = index * PAGE_SIZE;
            let (first, last) = (place.max(offset), (place + PAGE_SIZE).min(end));
            let target = phys_to_virt::<u8>(page.frame + (first - place));
            action(target, (first - offset) as usize, (last - first) as usize);
        }
    }
}

/// Reads a page of a file and the ones after it. What goes past the end is zero.
fn load(file: &OpenFile, index: u64, pages: &mut BTreeMap<u64, Page>) -> Result {
    const PAGE: usize = PAGE_SIZE as usize;
    let mut data = alloc::vec![0; CLUSTER as usize * PAGE];
    let mut done = 0;
    while done < data.len() {
        let count = file.read(index * PAGE_SIZE + done as u64, &mut data[done..])?;
        if count == 0 {
            break;
        }
        done += count;
    }
    // Always the requested one, even if it is further on.
    for (number, source) in (index..).zip(data.as_chunks::<PAGE>().0) {
        let is_wanted = number == index;
        if !is_wanted && ((number - index) as usize * PAGE >= done || pages.contains_key(&number)) {
            continue;
        }
        let frame = match frames::allocate_spare() {
            Ok(frame) => frame,
            // The others were only to get ahead.
            Err(_) if !is_wanted => break,
            Err(_) => return Err(Status::NO_MEMORY),
        };
        // SAFETY: the frame is new, and `source` is one page long.
        unsafe { phys_to_virt::<u8>(frame).copy_from_nonoverlapping(source.as_ptr(), PAGE) };
        let changed = false;
        pages.insert(number, Page { frame, changed });
    }
    Ok(())
}

impl Drop for Body {
    /// Each view keeps one, so nobody sees it any more.
    fn drop(&mut self) {
        for page in self.pages.lock().values() {
            // SAFETY: igual.
            unsafe { frames::free(page.frame) };
        }
        user::discharge_shared(self.charged.load(Ordering::Relaxed));
        if self.file.is_some() {
            MAPPED_FILES.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// That of an open file, if someone has it.
fn of(file: &OpenFile) -> Option<Arc<Body>> {
    match MAPPED_FILES.load(Ordering::Relaxed) {
        0 => None,
        _ => file.mapped(),
    }
}

/// A file has been written to: whoever views it this way has to see the new contents.
pub fn written(file: &OpenFile, offset: u64, data: &[u8]) {
    if let Some(body) = of(file) {
        body.each(offset, data.len(), |target, start, length| {
            let source = &data[start..start + length];
            // SAFETY: `each` gives room for `length` bytes of a page.
            unsafe { target.copy_from_nonoverlapping(source.as_ptr(), length) };
        });
    }
}

/// The same the other way round: what is read has to include the changes that are not on disk yet.
pub fn refresh(file: &OpenFile, offset: u64, data: &mut [u8]) {
    if let Some(body) = of(file) {
        body.each(offset, data.len(), |source, start, length| {
            let target = &mut data[start..start + length];
            // SAFETY: igual.
            unsafe { source.copy_to_nonoverlapping(target.as_mut_ptr(), length) };
        });
    }
}

/// Whether someone is viewing it: in that case it cannot be shrunk.
pub fn is_mapped(file: &OpenFile) -> bool {
    of(file).is_some()
}
