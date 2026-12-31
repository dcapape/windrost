//! The calls that deal with mailslots, whose arguments are those of files.

use super::*;
use crate::mailslot::Sender;

const UNITS_PER_MS: u64 = 10_000;

/// How long a time interval of NT is, in milliseconds. The most negative one is forever.
fn patience(interval: i64) -> Result<Option<u64>> {
    match interval {
        i64::MIN => Ok(None),
        ..=0 => Ok(Some(interval.unsigned_abs().div_ceil(UNITS_PER_MS))),
        _ => Err(Status::INVALID_PARAMETER),
    }
}

impl Call<'_> {
    // (operation, *handle, *attributes, largest message, *timeout, options and capacity)
    pub fn create_mailslot(&self) -> Result<Status> {
        let attributes: ObjectAttributes = self.read(self.arg(2)?)?;
        let path = self.read_string(attributes.object_name as u64)?;
        let name = mailslot::name(&path).ok_or(Status::OBJECT_NAME_INVALID)?;
        let patience = match self.arg(4)? {
            0 => None,
            address => patience(self.read(address)?)?,
        };
        let last = self.arg(5)?;
        let (options, capacity) = (last as u32, (last >> 32) as u32);
        let is_asynchronous = options & file::SYNCHRONOUS_ANY == 0;
        let largest = self.arg(3)? as u32;
        let slot = Mailslot::create(name, largest, capacity, patience, is_asynchronous)?;
        self.insert(self.arg(1)?, Object::Extra(slot), attributes.attributes)?;
        Ok(Status::SUCCESS)
    }

    pub fn write_mailslot(&self, object: Object) -> Result<Status> {
        const MOST: usize = 4 * 1024 * 1024;
        let sender = names::cast::<Sender>(object)?;
        let (from, size) = (self.arg(5)?, self.arg(6)? as u32 as usize);
        if size > MOST {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut data = alloc::vec![0; size];
        self.process.space.lock().read(from, &mut data)?;
        sender.write(data)?;
        self.process.io.add_write(size as u64);
        self.complete_io(None, self.arg(4)?, size as u64)
    }

    pub fn read_mailslot(&self, object: Object) -> Result<Status> {
        let slot = names::cast::<Mailslot>(object)?;
        let (buffer, size) = (self.arg(5)?, self.arg(6)? as u32 as usize);
        if slot.is_asynchronous() {
            return slot.start(self.completion(Some(&slot.link))?, buffer, size);
        }
        let data = slot.read(self.thread, size)?;
        self.process.space.lock().write(buffer, &data)?;
        self.process.io.add_read(data.len() as u64);
        self.complete_io(None, self.arg(4)?, data.len() as u64)
    }

    pub fn query_mailslot(&self, object: Object) -> Result<Status> {
        const NO_MESSAGE: u32 = u32::MAX;
        let class = self.arg(4)? as u32;
        let slot = names::cast::<Mailslot>(object)?;
        if class != file::MAILSLOT_INFORMATION {
            return Err(Status::INVALID_INFO_CLASS);
        }
        let (next, count) = slot.waiting();
        let interval = slot
            .patience()
            .map_or(i64::MIN, |ms| -(ms.saturating_mul(UNITS_PER_MS) as i64));
        let next = next.map_or(NO_MESSAGE, |size| size as u32);
        self.answer([
            slot.largest as u64 | (slot.capacity() as u64) << 32,
            next as u64 | (count as u64) << 32,
            interval as u64,
        ])
    }

    pub fn set_mailslot(&self, object: Object) -> Result<Status> {
        let slot = names::cast::<Mailslot>(object)?;
        if self.arg(4)? as u32 != file::MAILSLOT_TIMEOUT {
            return Err(Status::INVALID_INFO_CLASS);
        }
        // What is given is the address of the interval.
        slot.set_patience(patience(self.read(self.question()?)?)?);
        self.finish_io(self.arg(1)?, 0)
    }
}
