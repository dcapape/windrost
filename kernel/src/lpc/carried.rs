//! What travels with a message besides its data: handles, views of shared memory and credentials.
//! It belongs to the message, and is freed with it if whoever gets it does not take it.

use super::{Port, next_id};
use crate::object::Object;
use crate::process::Process;
use crate::section::Section;
use crate::security::Token;
use crate::sync::{Mutex, SpinLock};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use comun::lpc::{Options, code};
use comun::nt::{Status, memory};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

type Result<T = ()> = core::result::Result<T, Status>;

/// Views start at one of these.
const UNIT: u64 = 0x1_0000;
const PAGE: u64 = 0x1000;
/// Sections and credentials that a port can have.
const MOST: usize = 1024;

#[derive(Default)]
pub struct Carried {
    pub handles: Vec<Given>,
    pub view: Option<Offered>,
    /// Instead of those of whoever sends it.
    pub security: Option<Arc<Security>>,
    /// What whoever sends it wants to get back with the answer.
    pub context: u64,
}

/// A handle on its way.
pub struct Given {
    pub object: Object,
    pub access: u32,
    /// One of `code`.
    pub kind: u32,
    pub inherit: bool,
}

pub struct Offered {
    region: Arc<Region>,
    pub is_secure: bool,
}

/// With whose rights the server can act.
pub struct Security {
    pub token: Arc<Token>,
    pub level: u32,
    pub is_revoked: AtomicBool,
}

impl Security {
    pub fn new(token: Arc<Token>, level: u32) -> Arc<Self> {
        Arc::new(Self {
            token,
            level,
            is_revoked: AtomicBool::new(false),
        })
    }
}

impl Carried {
    /// Whether there is something that whoever gets it has to take or to let go.
    pub fn stays(&self) -> bool {
        !self.handles.is_empty() || self.view.is_some()
    }

    /// Whether a port with those options accepts it.
    pub fn check(&self, target: &Options) -> Result {
        if self.handles.is_empty() {
            return Ok(());
        }
        let has = |flag: u32| target.flags & flag != 0;
        let is_too_many = self.handles.len() > 1 && !has(Options::ALLOWS_SEVERAL);
        let is_wrong = self.handles.iter().any(|one| target.types & one.kind == 0);
        match !has(Options::ALLOWS_HANDLES) || is_too_many || is_wrong {
            true => Err(Status::ACCESS_DENIED),
            false => Ok(()),
        }
    }
}

/// Only these can travel. A port could end up inside itself.
pub fn code_of(object: &Object) -> Option<u32> {
    Some(match object {
        Object::File(_) | Object::Pipe(_) | Object::Device(_) | Object::Socket(_) => code::FILE,
        Object::Null | Object::ConsoleInput(_) | Object::ConsoleOutput(_) => code::FILE,
        Object::Thread(_) => code::THREAD,
        Object::Semaphore(_) => code::SEMAPHORE,
        Object::Event(_) => code::EVENT,
        Object::Process(_) => code::PROCESS,
        Object::Mutant(_) => code::MUTEX,
        Object::Section(_) | Object::Image(_) => code::SECTION,
        Object::Token(_) => code::TOKEN,
        Object::Job(_) => code::JOB,
        _ => return None,
    })
}

// --- Shared memory ---

/// Memory from which views are taken. Each one is of a different piece.
pub struct Home {
    id: u64,
    section: Arc<Section>,
    may_write: bool,
    /// Nobody else has it, so what is shown can stop changing.
    is_secure: bool,
    /// Where the pieces in use start and end.
    used: SpinLock<Vec<(u64, u64)>>,
}

struct Region {
    home: Arc<Home>,
    offset: u64,
    size: u64,
}

impl Drop for Region {
    fn drop(&mut self) {
        let mut used = self.home.used.lock();
        used.retain(|one| one.0 != self.offset);
    }
}

impl Home {
    fn take(self: &Arc<Self>, size: u64) -> Result<Arc<Region>> {
        let mut used = self.used.lock();
        let mut offset = 0;
        for &(start, end) in used.iter() {
            if start.saturating_sub(offset) >= size {
                break;
            }
            offset = end.next_multiple_of(UNIT);
        }
        let end = offset.checked_add(size);
        let end = end.filter(|&end| end <= self.section.size.next_multiple_of(PAGE));
        let end = end.ok_or(Status::NO_MEMORY)?;
        used.push((offset, end));
        used.sort_unstable();
        Ok(Arc::new(Region {
            home: self.clone(),
            offset,
            size,
        }))
    }
}

/// A piece in the memory of a process, until this is dropped.
pub struct Mapped {
    process: Weak<Process>,
    pub base: u64,
    region: Arc<Region>,
}

impl Mapped {
    fn new(process: &Arc<Process>, region: Arc<Region>, writes: bool) -> Result<Arc<Self>> {
        let base = place(process, &region, None, writes)?;
        Ok(Arc::new(Self {
            process: Arc::downgrade(process),
            base,
            region,
        }))
    }

    pub fn size(&self) -> u64 {
        self.region.size
    }

    /// In the same place, but nothing can be written to it.
    fn freeze(&self) -> Result {
        let process = self.process.upgrade().ok_or(super::DISCONNECTED)?;
        self.leave(&process);
        place(&process, &self.region, Some(self.base), false).map(drop)
    }

    /// The program may have taken it away, and there may be something else there.
    fn leave(&self, process: &Process) {
        let mut space = process.space.lock();
        if space.shows(self.base, &self.region.home.section.body) {
            let _ = space.release(self.base);
        }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        if let Some(process) = self.process.upgrade().filter(|one| !one.is_finished()) {
            self.leave(&process);
        }
    }
}

fn place(process: &Process, region: &Region, base: Option<u64>, writes: bool) -> Result<u64> {
    let writes = writes && region.home.may_write;
    let protection = match writes {
        true => memory::READ_WRITE,
        false => memory::READ_ONLY,
    };
    let (section, offset) = (&region.home.section, region.offset);
    let mut space = process.space.lock();
    let (base, _) = space.attach_section(
        base,
        section,
        offset,
        region.size,
        protection,
        writes,
        false,
    )?;
    // A copy of the process could go on writing to it.
    space.keep_apart(base);
    Ok(base)
}

// --- What a port has ---

pub struct Kept {
    sections: Mutex<Vec<Arc<Home>>>,
    views: Mutex<Vec<Arc<Mapped>>>,
    securities: Mutex<Vec<(u64, Arc<Security>)>>,
}

impl Kept {
    pub fn new() -> Self {
        Self {
            sections: Mutex::new(Vec::new()),
            views: Mutex::new(Vec::new()),
            securities: Mutex::new(Vec::new()),
        }
    }
}

fn room<T>(list: &[T]) -> Result {
    match list.len() >= MOST {
        true => Err(super::TOO_MUCH),
        false => Ok(()),
    }
}

impl Port {
    /// Returns its number and its size.
    pub fn create_section(
        &self,
        given: Option<(Arc<Section>, bool)>,
        size: u64,
        is_secure: bool,
    ) -> Result<(u64, u64)> {
        let limits = self.options();
        let mut sections = self.kept.sections.lock();
        room(&sections)?;
        let (section, may_write) = match given {
            Some(given) if !is_secure => given,
            // Whoever has its handle could change it.
            Some(_) => return Err(Status::INVALID_PARAMETER),
            None => {
                let section = Section::new(None, size, memory::READ_WRITE, 0)?;
                (Arc::new(section), true)
            }
        };
        let all = sections.iter().map(|one| one.section.size).sum::<u64>();
        let is_over = |size: u64, limit: u64| limit != 0 && size > limit;
        if is_over(section.size, limits.section)
            || is_over(all.saturating_add(section.size), limits.all_sections)
        {
            return Err(Status::SECTION_TOO_BIG);
        }
        let (id, size) = (next_id().into(), section.size);
        sections.push(Arc::new(Home {
            id,
            section,
            may_write,
            is_secure,
            used: SpinLock::new(Vec::new()),
        }));
        Ok((id, size))
    }

    /// The views that there are of it stay.
    pub fn delete_section(&self, id: u64) -> Result {
        let mut sections = self.kept.sections.lock();
        let at = sections.iter().position(|one| one.id == id);
        let gone = sections.remove(at.ok_or(Status::INVALID_HANDLE)?);
        drop(sections);
        drop(gone);
        Ok(())
    }

    /// Returns where it is and its size.
    pub fn create_view(&self, process: &Arc<Process>, id: u64, size: u64) -> Result<(u64, u64)> {
        let home = {
            let sections = self.kept.sections.lock();
            let found = sections.iter().find(|one| one.id == id);
            found.ok_or(Status::INVALID_HANDLE)?.clone()
        };
        let size = match size {
            0 => home.section.size,
            size => size,
        };
        let size = size.checked_next_multiple_of(PAGE);
        let size = size.ok_or(Status::INVALID_VIEW_SIZE)?;
        let limit = self.options().view;
        if limit != 0 && size > limit {
            return Err(Status::INVALID_VIEW_SIZE);
        }
        room(&self.kept.views.lock())?;
        let view = Mapped::new(process, home.take(size)?, true)?;
        let place = (view.base, view.size());
        self.kept.views.lock().push(view);
        Ok(place)
    }

    pub fn delete_view(&self, base: u64) -> Result {
        let own = {
            let mut views = self.kept.views.lock();
            let at = views.iter().position(|one| one.base == base);
            at.map(|at| views.remove(at))
        };
        // Or that of a message that has yet to be answered.
        let found = own.or_else(|| {
            let mut state = self.queue.state.lock();
            let is_it = |one: &Arc<Mapped>| one.base == base;
            let mut all = state.asked.iter_mut();
            all.find_map(|one| one.mapped.take_if(|view| is_it(view)))
        });
        found.map(drop).ok_or(Status::NOT_MAPPED_VIEW)
    }

    /// Prepares a view for whoever is at the other end. With `leaves`, it is not here any more.
    pub fn offer_view(&self, base: u64, leaves: bool, wants_secure: bool) -> Result<Offered> {
        let mut views = self.kept.views.lock();
        let at = views.iter().position(|one| one.base == base);
        let at = at.ok_or(Status::NOT_MAPPED_VIEW)?;
        let region = views[at].region.clone();
        let is_secure = wants_secure && region.home.is_secure;
        let gone = match leaves {
            true => Some(views.remove(at)),
            false => None,
        };
        if is_secure && gone.is_none() {
            views[at].freeze()?;
        }
        drop(views);
        drop(gone);
        Ok(Offered { region, is_secure })
    }

    /// A view that has arrived goes on after its message.
    pub(super) fn keep_view(&self, view: Arc<Mapped>) {
        self.kept.views.lock().push(view);
    }

    pub fn create_security(&self, token: Arc<Token>, level: u32) -> Result<u64> {
        let mut all = self.kept.securities.lock();
        room(&all)?;
        let id = next_id().into();
        all.push((id, Security::new(token, level)));
        Ok(id)
    }

    pub fn security(&self, id: u64) -> Result<Arc<Security>> {
        let all = self.kept.securities.lock();
        let found = all.iter().find(|one| one.0 == id);
        Ok(found.ok_or(Status::INVALID_HANDLE)?.1.clone())
    }

    /// The messages that have it already can go on using it, unless it is revoked.
    pub fn delete_security(&self, id: u64) -> Result {
        let mut all = self.kept.securities.lock();
        let at = all.iter().position(|one| one.0 == id);
        all.remove(at.ok_or(Status::INVALID_HANDLE)?);
        Ok(())
    }

    pub fn revoke_security(&self, id: u64) -> Result {
        self.security(id)?.is_revoked.store(true, Relaxed);
        Ok(())
    }
}

impl Offered {
    pub fn show(&self, process: &Arc<Process>) -> Result<Arc<Mapped>> {
        Mapped::new(process, self.region.clone(), !self.is_secure)
    }
}
