//! Folders and links of objects, and what is done with the objects of `names.rs`.

use super::*;
use crate::names::{Directory, KeyedEvent};
use comun::nt::control;
use core::sync::atomic::Ordering::Relaxed;

impl Call<'_> {
    /// Without this one a name that exists is an error, except for the types that `kernel32` uses.
    fn is_open_if(&self, attributes: u32) -> bool {
        const OPEN_IF: u32 = 0x80;
        attributes & OPEN_IF != 0
    }

    // Specific to windrost: (*handle, access, *attributes, type, data, bytes)
    pub fn create_extra(&self) -> Result<Status> {
        const MOST_DATA: u64 = 0x1_0000;
        let (wanted, size) = (self.arg(3)? as u32, self.arg(5)? as u32 as u64);
        if size > MOST_DATA {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut data = alloc::vec![0; size as usize];
        // Asking for the argument also looks at the memory of the program.
        let source = self.arg(4)?;
        self.process.space.lock().read(source, &mut data)?;
        if wanted == nt::object::NAMESPACE {
            return self.open_namespace(&data);
        }
        // A link is made where it says, even if there is already another one there.
        let (name, attributes) = self.object_name(self.arg(2)?, Purpose::New)?;
        if let (Some(name), nt::object::DIRECTORY) = (&name, wanted)
            && let Some((folder, owner)) = names::find_fixed(name, wanted)
        {
            return match self.is_open_if(attributes) {
                true => self.open(folder, owner, attributes),
                false => Err(Status::OBJECT_NAME_COLLISION),
            };
        }
        let object = names::create(wanted, name.as_deref(), &data)?;
        let name_of_new = name.clone();
        let (object, existed) = match name {
            Some(name) => object::name(name, object)?,
            None => (object, false),
        };
        self.check_folder(name_of_new.as_deref(), existed)?;
        if existed && !self.is_open_if(attributes) {
            return Err(Status::OBJECT_NAME_COLLISION);
        }
        self.insert(self.arg(0)?, object, attributes)?;
        Ok(match existed {
            true => Status::OBJECT_NAME_EXISTS,
            false => Status::SUCCESS,
        })
    }

    /// Not everyone can put new names in every folder. It is looked at afterwards, when it is known
    /// whether it was new: if it cannot stay, it is closed and its name disappears.
    pub fn check_folder(&self, name: Option<&str>, existed: bool) -> Result {
        let parent = name.filter(|_| !existed).and_then(names::parent);
        let Some((folder, owner)) = parent else {
            return Ok(());
        };
        security::grant(&folder, names::CREATE_OBJECT, owner).map(drop)
    }

    /// The attributes say whether it is created: with `OBJ_OPENIF`.
    fn open_namespace(&self, descriptor: &[u8]) -> Result<Status> {
        let attributes = match self.arg(2)? {
            0 => 0,
            address => self.read::<ObjectAttributes>(address)?.attributes,
        };
        let path = names::private(descriptor)?;
        let found = object::find(&path, nt::object::DIRECTORY);
        match (found, self.is_open_if(attributes)) {
            (Ok(_), true) => Err(Status::OBJECT_NAME_COLLISION),
            (Ok((folder, owner)), false) => self.open(folder, owner, attributes),
            (Err(_), false) => Err(Status::OBJECT_NAME_NOT_FOUND),
            (Err(_), true) => {
                let folder = Object::Extra(Arc::new(Directory::new(path.clone())));
                let (folder, _) = object::name(path, folder)?;
                self.insert(self.arg(0)?, folder, attributes)?;
                Ok(Status::SUCCESS)
            }
        }
    }

    // Specific to windrost: (operation, object, and what each one of `comun::nt::control` says)
    pub fn object_control(&self) -> Result<Status> {
        const QUERY: u32 = 1;
        let give = |text: Vec<u8>| self.give(3, &text);
        match self.arg(0)? as u32 {
            control::LIST_DIRECTORY => {
                let folder = names::cast::<Directory>(self.object_for(1, QUERY)?)?;
                let index = self.arg(2)? as u32 as usize;
                let mut all = names::list(&folder.path).into_iter();
                let (name, kind) = all.nth(index).ok_or(Status::NO_MORE_ENTRIES)?;
                give(utf16(&alloc::format!("{name}\0{kind}")))
            }
            control::READ_LINK => {
                let link = names::cast::<names::Link>(self.object_for(1, QUERY)?)?;
                give(utf16(&link.target))
            }
            control::MEET => {
                const RELEASE: u32 = 1;
                const ALERTABLE: u32 = 2;
                let options = self.arg(3)? as u32;
                let is_release = options & RELEASE != 0;
                let needed = if is_release { 2 } else { 1 };
                let event = match self.arg(1)? {
                    0 => names::default_event(),
                    _ => names::cast::<KeyedEvent>(self.object_for(1, needed)?)?,
                };
                let until = self.deadline(self.arg(4)?)?;
                let key = self.arg(2)?;
                let is_alertable = options & ALERTABLE != 0;
                Ok(event.meet(self.thread, key, is_release, is_alertable, until))
            }
            control::MAKE_PERMANENT => {
                let is_permanent = self.arg(2)? != 0;
                if is_permanent {
                    security::need(comun::privilege::CREATE_PERMANENT)?;
                }
                const DELETE: u32 = 0x1_0000;
                let needed = if is_permanent { 0 } else { DELETE };
                object::keep(self.object_for(1, needed)?, is_permanent);
                Ok(Status::SUCCESS)
            }
            control::SET_FILTER => {
                let (component, level) = (self.arg(1)? as u32, self.arg(2)? as u32);
                names::set_filter(component, level, self.arg(3)? as u8 != 0)?;
                Ok(Status::SUCCESS)
            }
            control::QUERY_FILTER => {
                let (component, level) = (self.arg(1)? as u32, self.arg(2)? as u32);
                Ok(Status(names::is_shown(component, level) as u32))
            }
            control::DELETE_NAMESPACE => {
                const DELETE: u32 = 0x1_0000;
                let folder = names::cast::<Directory>(self.object_for(1, DELETE)?)?;
                if !folder.is_private() {
                    return Err(Status::OBJECT_TYPE_MISMATCH);
                }
                folder.is_gone.store(true, Relaxed);
                object::forget(&folder.path);
                Ok(Status::SUCCESS)
            }
            control::DEBUG_PROCESS
            | control::LEAVE_PROCESS
            | control::WAIT_DEBUG_EVENT
            | control::ANSWER_DEBUG_EVENT
            | control::SET_DEBUG_FLAGS => self.debug_control(),
            control::SET_CLOCK_RATE => {
                security::need(comun::privilege::SYSTEM_TIME)?;
                let rate = self.arg(1)? as u32;
                time::set_rate(Some(rate).filter(|&rate| rate != 0));
                Ok(Status::SUCCESS)
            }
            control::LIMIT_FILE_CACHE => {
                security::need(comun::privilege::INCREASE_QUOTA)?;
                crate::fs::cache::set_limit((self.arg(1)? / crate::memory::PAGE_SIZE) as usize);
                Ok(Status::SUCCESS)
            }
            control::EMPTY_FILE_CACHE => {
                let quota = security::need(comun::privilege::INCREASE_QUOTA);
                quota.or_else(|_| security::need(comun::privilege::PROFILE_SINGLE_PROCESS))?;
                crate::fs::cache::give_back(usize::MAX);
                Ok(Status::SUCCESS)
            }
            control::MEMORY_EVENT => {
                // To wait for it and to ask how it is, but not to change it.
                const ACCESS: u32 = 0x10_0001;
                let event = crate::memory::pressure::event(self.arg(2)?)?;
                self.insert_with(self.arg(1)?, Object::Event(event), ACCESS, 0)?;
                Ok(Status::SUCCESS)
            }
            control::CREATE_MAILSLOT => self.create_mailslot(),
            _ => Err(Status::INVALID_PARAMETER),
        }
    }
}
