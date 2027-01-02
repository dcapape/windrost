//! What is known about an object, and going through the processes and the threads.

use super::*;
use comun::nt::state::*;

impl Call<'_> {
    // Specific to windrost: (handle, what, *four numbers, *text, bytes, *needed)
    pub fn query_state(&self) -> Result<Status> {
        let handle = self.arg(0)?;
        let what = self.arg(1)? as u32;
        let (object, access) = match handle {
            CURRENT_PROCESS => (Object::Process(self.process.clone()), rights::EVERYTHING),
            CURRENT_THREAD => (Object::Thread(self.thread.clone()), rights::EVERYTHING),
            _ => self.process.handles.lock().get_with(handle)?,
        };
        let mut text = Vec::new();
        let numbers = match (what, &object) {
            (OBJECT, _) => {
                let inherit = match handle {
                    CURRENT_PROCESS | CURRENT_THREAD => false,
                    _ => self.process.handles.lock().inherit(handle, None)?,
                };
                text = utf16(&self.name_of(&object)?);
                let count = |process: Arc<Process>| process.handles.lock().count_of(&object);
                let count: usize = process::all().into_iter().map(count).sum();
                let access = match access {
                    // What its creator gets is said with the rights that the type has.
                    rights::EVERYTHING => security::all_rights(&object),
                    access => access,
                };
                let attributes = if inherit { nt::object::INHERIT } else { 0 };
                [access as u64, count as u64, attributes as u64, 0]
            }
            (TYPE, _) => {
                let name = object.type_name();
                text = utf16(name);
                // Those that are only used inside the kernel are not known.
                let mut found: Vec<Object> = Vec::new();
                let mut handles = 0_u64;
                for process in process::all() {
                    let all = process.handles.lock().of_type(name);
                    handles += all.len() as u64;
                    for one in all {
                        if !found.iter().any(|other| other.is_same(&one)) {
                            found.push(one);
                        }
                    }
                }
                let rights = security::all_rights(&object) as u64;
                [rights, found.len() as u64, handles, 0]
            }
            (EVENT, Object::Event(event)) => {
                let (turns_off, is_active) = event.state();
                [turns_off as u64, is_active as u64, 0, 0]
            }
            (MUTANT, Object::Mutant(mutant)) => {
                let (owner, times, abandoned) = mutant.state();
                let is_own = owner == self.thread.id;
                let left = 1 - times as i64;
                [left as u64, is_own as u64, abandoned as u64, owner]
            }
            (SEMAPHORE, Object::Semaphore(semaphore)) => {
                let (count, maximum) = semaphore.state();
                [count as u64, maximum as u64, 0, 0]
            }
            (TIMER, Object::Timer(timer)) => {
                const UNITS: i64 = 10_000_000 / scheduler::TICKS_PER_SECOND as i64;
                let (left, is_active) = timer.state();
                let left = left.map_or(i64::MAX, |left| left.saturating_mul(UNITS));
                [left as u64, is_active as u64, 0, 0]
            }
            (SECTION, Object::Section(section)) => {
                [section.attributes() as u64, section.size, 0, 0]
            }
            (SECTION, Object::Image(image)) => {
                const SEC_IMAGE_OF_FILE: u64 = 0x180_0000;
                [SEC_IMAGE_OF_FILE, image.size() as u64, 0, 0]
            }
            (IMAGE, Object::Image(image)) => {
                text = image.headers().to_vec();
                [0; 4]
            }
            (IMAGE, Object::Section(_)) => return Err(Status(0xC000_0049)),
            (OBJECT..=IMAGE, _) => return Err(Status::OBJECT_TYPE_MISMATCH),
            _ => return Err(Status::INVALID_PARAMETER),
        };
        const QUERY: u32 = 1;
        if matches!(what, EVENT..=IMAGE) {
            // In all these types it is the lowest right.
            self.process.handles.lock().get_for(handle, QUERY)?;
        }
        self.write(self.arg(2)?, numbers)?;
        let (target, size) = (self.arg(3)?, self.arg(4)? as usize);
        self.write_optional(self.arg(5)?, text.len() as u32)?;
        if what == IMAGE {
            // The start is enough.
            text.truncate(size);
        } else if text.len() > size {
            return Err(Status::BUFFER_TOO_SMALL);
        }
        self.process.space.lock().write(target, &text)?;
        Ok(Status::SUCCESS)
    }

    /// The full name of an object, or nothing.
    fn name_of(&self, object: &Object) -> Result<String> {
        Ok(match object {
            Object::File(file) => file.volume()?.device + &file.path()?,
            Object::Null => r"\Device\Null".into(),
            _ => match object::name_of(object) {
                Some(name) if name.starts_with('\\') => name,
                Some(name) => alloc::format!(r"\BaseNamedObjects\{name}"),
                None => String::new(),
            },
        })
    }

    // NtGetNextProcess(process or zero, access, attributes, options, *next)
    pub fn next_process(&self) -> Result<Status> {
        let last = match self.arg(0)? {
            0 => 0,
            _ => self.process_arg(0, 0)?.id,
        };
        let mut all = process::all();
        all.retain(|process| process.id > last);
        all.sort_by_key(|process| process.id);
        for process in all {
            let owner = process.who();
            if self.give_next(Object::Process(process), owner, 2)? {
                return Ok(Status::SUCCESS);
            }
        }
        Err(Status::NO_MORE_ENTRIES)
    }

    // NtGetNextThread(process, thread or zero, access, attributes, options, *next)
    pub fn next_thread(&self) -> Result<Status> {
        let process = self.process_arg(0, rights::process::QUERY)?;
        let last = match self.arg(1)? {
            0 => 0,
            _ => match self.object(1)? {
                Object::Thread(thread) => thread.id,
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            },
        };
        let owner = process.who();
        let mut all = scheduler::threads_of(&process);
        all.retain(|thread| thread.id > last);
        all.sort_by_key(|thread| thread.id);
        for thread in all {
            if self.give_next(Object::Thread(thread), owner.clone(), 3)? {
                return Ok(Status::SUCCESS);
            }
        }
        Err(Status::NO_MORE_ENTRIES)
    }

    /// Those that cannot be opened with that access are skipped. The arguments (attributes,
    /// options, *next) start at `first`.
    fn give_next(&self, object: Object, owner: security::Who, first: u64) -> Result<bool> {
        if self.arg(first + 1)? as u32 != 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        let wanted = self.arg(first - 1)? as u32;
        let Ok(access) = security::grant(&object, wanted, owner) else {
            return Ok(false);
        };
        let attributes = self.arg(first)? as u32;
        self.insert_with(self.arg(first + 2)?, object, access, attributes)?;
        Ok(true)
    }
}
