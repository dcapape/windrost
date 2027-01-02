//! What is asked of transactions and of those that take part in them.

use super::*;
use crate::transaction::{self, Handle};
use comun::transaction::{Claim, New, action, operation};

/// Of the changes and of the texts.
const MOST: usize = 4 << 20;
const MOST_CLAIMS: usize = 1 << 17;
const QUERY: u32 = 1;
const SET: u32 = 2;
/// Of a transaction.
const ENLIST: u32 = 4;

impl Call<'_> {
    pub fn transaction_control(&self) -> Result<Status> {
        let object = |needed: u32| names::cast::<Handle>(self.object_for(1, needed)?);
        match self.arg(0)? as u32 {
            operation::CREATE => return self.create_transaction(),
            operation::OPEN => return self.open_transaction(),
            operation::QUERY => {
                let facts = object(QUERY)?.facts()?;
                self.write(self.arg(2)?, facts)?;
            }
            operation::READ => {
                let data = object(QUERY)?.read(self.arg(2)? as u32)?;
                return self.give(3, &data);
            }
            operation::WRITE => {
                let data = self.data_of(3)?;
                object(SET)?.write(self.arg(2)? as u32, data)?;
            }
            operation::ACT => {
                let what = self.arg(2)? as u32;
                let needed = match what {
                    action::COMMIT => 8,
                    action::ROLLBACK => 0x10,
                    action::WRITTEN => 0,
                    action::SET_ISOLATION | action::SET_TIMEOUT => SET,
                    action::RECOVER => 4,
                    // What a participant answers, and what the one that leads asks for.
                    what if what < 32 => 8,
                    _ => 0x10,
                };
                object(needed)?.act(what, self.arg(3)?)?;
            }
            operation::WAIT => {
                let until = self.deadline(self.arg(2)?)?;
                let point = object(0)?.wait(self.thread, until)?;
                self.write(self.arg(3)?, point)?;
            }
            operation::NEXT_NOTICE => {
                const GET: u32 = 0x10;
                let until = self.deadline(self.arg(3)?)?;
                let next = object(GET)?.next_notice(self.thread, until)?;
                self.write(self.arg(2)?, next)?;
            }
            operation::SET_PORT => {
                let port = match self.arg(2)? {
                    0 => None,
                    handle => match self.process.handles.lock().get(handle)? {
                        Object::Port(port) => Some(port),
                        _ => return Err(Status::OBJECT_TYPE_MISMATCH),
                    },
                };
                let key = self.arg(3)?;
                object(SET)?.set_port(port.map(|port| (port, key)))?;
            }
            operation::LIST => {
                let parent = match self.arg(1)? {
                    0 => None,
                    _ => Some(object(0)?),
                };
                let all = transaction::list(self.arg(2)? as u32, parent.as_deref());
                let room = self.arg(4)? as u32 as usize;
                self.write_many(self.arg(3)?, &all[..all.len().min(room)])?;
                self.write(self.arg(5)?, all.len() as u32)?;
            }
            operation::ADD_CHANGES => {
                let data = self.data_of(2)?;
                let counts = self.arg(4)?;
                let claims = self.claims(self.arg(5)?, (counts >> 32) as usize)?;
                object(SET)?.add_changes(data, counts as u32 as usize, claims)?;
            }
            operation::CLAIM => {
                let claims = self.claims(self.arg(2)?, self.arg(3)? as usize)?;
                transaction::claim(&claims)?;
            }
            operation::OBSERVE => {
                let observer = object(ENLIST)?.observer()?;
                let access = QUERY | SET | rights::SYNCHRONIZE;
                self.insert_with(self.arg(2)?, observer, access, 0)?;
            }
            operation::READ_CHANGES => {
                let data = object(QUERY)?.changes(self.arg(2)? as u32 as usize)?;
                return self.give(3, &data);
            }
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    /// The bytes of two arguments: where they are and how many.
    fn data_of(&self, first: u64) -> Result<Vec<u8>> {
        let (at, size) = (self.arg(first)?, self.arg(first + 1)? as u32 as usize);
        match size > MOST {
            true => Err(Status::INVALID_PARAMETER),
            false => self.read_many(at, size),
        }
    }

    fn claims(&self, at: u64, count: usize) -> Result<Vec<Claim>> {
        match count > MOST_CLAIMS {
            true => Err(Status::INVALID_PARAMETER),
            false => self.read_many(at, count),
        }
    }

    fn transaction_part(&self, handle: u64, needed: u32) -> Result<Option<Arc<Handle>>> {
        if handle == 0 {
            return Ok(None);
        }
        let object = self.process.handles.lock().get_for(handle, needed)?;
        names::cast(object).map(Some)
    }

    /// The disk has no transactions: with one in the thread, a file can only be opened to read it.
    pub fn check_transaction(&self) -> Result {
        /// `CurrentTransactionHandle`, in the block of each thread.
        const PLACE: u64 = 0x17B8;
        const READS: u32 = file::GENERIC_READ
            | 0x2000_0000 // To execute it.
            | file::SYNCHRONIZE
            | 0x2_0000 // Its permissions.
            | 0x1 // Its data, its extended attributes, its code and its attributes.
            | 0x8
            | 0x20
            | file::READ_ATTRIBUTES;
        const DELETE_ON_CLOSE: u32 = 0x1000;
        let is_read = self.arg(1)? as u32 & !READS == 0
            && self.arg(7)? as u32 == file::OPEN
            && self.arg(8)? as u32 & DELETE_ON_CLOSE == 0;
        if !is_read && self.read::<u64>(self.thread.teb + PLACE)? != 0 {
            return Err(Status::NOT_SUPPORTED);
        }
        Ok(())
    }

    fn create_transaction(&self) -> Result<Status> {
        let new: New = self.read(self.arg(2)?)?;
        let (name, attributes) = self.object_name(new.attributes, Purpose::New)?;
        // To create resource managers, to take part in one, or nothing in particular.
        let needed = match new.kind {
            nt::object::RESOURCE_MANAGER => 0x10,
            nt::object::ENLISTMENT => 8,
            _ => 0,
        };
        let parent = self.transaction_part(new.parent, needed)?;
        let other = self.transaction_part(new.transaction, ENLIST)?;
        let object = transaction::create(&new, parent.as_deref(), other.as_deref())?;
        let own_name = name.clone();
        let (object, existed) = match name {
            Some(name) => object::name(name, object)?,
            None => (object, false),
        };
        self.check_folder(own_name.as_deref(), existed)?;
        const OPEN_IF: u32 = 0x80;
        if existed && attributes & OPEN_IF == 0 {
            return Err(Status::OBJECT_NAME_COLLISION);
        }
        let access = security::grant(&object, new.access, 0)?;
        self.insert_with(self.arg(1)?, object, access, attributes)?;
        Ok(match existed {
            true => Status::OBJECT_NAME_EXISTS,
            false => Status::SUCCESS,
        })
    }

    fn open_transaction(&self) -> Result<Status> {
        let new: New = self.read(self.arg(2)?)?;
        let (name, attributes) = self.object_name(new.attributes, Purpose::Existing)?;
        let (object, owner) = match name {
            Some(name) => object::find(&name, new.kind)?,
            None if new.id == [0; 16] => return Err(Status::INVALID_PARAMETER),
            None => {
                let parent = self.transaction_part(new.parent, 0)?;
                (
                    transaction::open(new.kind, new.id, parent.as_deref())?,
                    0.into(),
                )
            }
        };
        let access = security::grant(&object, new.access, owner)?;
        self.insert_with(self.arg(1)?, object, access, attributes)?;
        Ok(Status::SUCCESS)
    }
}
