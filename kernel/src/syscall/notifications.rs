//! What is asked of the notices of changes.

use super::*;
use crate::notification::{self, Wanted};
use comun::notification::{ANY_STAMP, Data, Delivery, Guid, LARGEST, New, operation};

/// `EVENT_MODIFY_STATE`.
const EVENT_MODIFY_STATE: u32 = 2;

impl Call<'_> {
    pub fn notification(&self) -> Result<Status> {
        let what = self.arg(0)? as u32;
        let name = || self.read::<u64>(self.arg(1)?);
        match what {
            operation::CREATE => {
                let new: New = self.read(self.arg(2)?)?;
                let new = Wanted {
                    lifetime: new.lifetime,
                    scope: new.scope,
                    is_kept: new.is_kept != 0,
                    largest: new.largest,
                    type_id: self.type_at(new.type_id)?,
                    descriptor: self.descriptor(new.descriptor)?,
                };
                self.write(self.arg(1)?, notification::create(self.process, new)?)?;
            }
            operation::DELETE => notification::delete(self.process, name()?)?,
            operation::UPDATE => {
                let data: Data = self.read(self.arg(2)?)?;
                if data.size > LARGEST {
                    return Err(Status::INVALID_PARAMETER);
                }
                let bytes = self.read_many(data.at, data.size as usize)?;
                let expected = Some(self.arg(3)?).filter(|&stamp| stamp != ANY_STAMP);
                let expected = expected.map(|stamp| stamp as u32);
                notification::update(self.process, name()?, bytes, expected)?;
            }
            operation::DELETE_DATA => notification::delete_data(self.process, name()?)?,
            operation::QUERY => {
                let data: Data = self.read(self.arg(2)?)?;
                let (stamp, bytes) = notification::query(self.process, name()?)?;
                self.write(self.arg(3)?, stamp)?;
                self.write(self.arg(4)?, bytes.len() as u32)?;
                if bytes.len() > data.size as usize {
                    return Err(Status::BUFFER_TOO_SMALL);
                }
                self.write_many(data.at, &bytes)?;
            }
            operation::ASK => {
                let answer = notification::ask(self.process, name()?, self.arg(2)? as u32)?;
                self.write(self.arg(3)?, u32::from(answer))?;
            }
            operation::SUBSCRIBE => {
                let seen = self.arg(2)? as u32;
                let number = notification::subscribe(self.process, name()?, seen)?;
                self.write_optional(self.arg(3)?, number)?;
            }
            operation::UNSUBSCRIBE => notification::unsubscribe(self.process, name()?)?,
            operation::NEXT => {
                let (done, result) = (self.arg(1)?, Status(self.arg(2)? as u32));
                let (target, room) = (self.arg(3)?, self.arg(4)? as u32 as usize);
                let (delivery, data) = notification::next(self.process, done, result, room)?;
                self.write(target, delivery)?;
                self.write_many(target + size_of::<Delivery>() as u64, &data)?;
            }
            operation::SET_EVENT => match self.object_for(1, EVENT_MODIFY_STATE)? {
                Object::Event(event) => notification::set_event(self.process, event),
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            },
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    fn type_at(&self, at: u64) -> Result<Option<Guid>> {
        match at {
            0 => Ok(None),
            at => self.read(at).map(Some),
        }
    }
}
