//! What is asked of the measurements.

use super::*;
use crate::profile::{self, Profile};
use comun::profile::{Wanted, operation};

impl Call<'_> {
    pub fn profile(&self) -> Result<Status> {
        let profile = || names::cast::<Profile>(self.object_for(1, 0)?);
        match self.arg(0)? as u32 {
            operation::CREATE => {
                let wanted: Wanted = self.read(self.arg(1)?)?;
                let process = match wanted.process {
                    0 => {
                        security::need(comun::privilege::SYSTEM_PROFILE)?;
                        0
                    }
                    CURRENT_PROCESS => self.process.id,
                    handle => {
                        const NEEDED: u32 = rights::process::QUERY;
                        match self.process.handles.lock().get_for(handle, NEEDED)? {
                            Object::Process(process) => process.id,
                            _ => return Err(Status::OBJECT_TYPE_MISMATCH),
                        }
                    }
                };
                let new = Profile::new(&wanted, process, self.process.id)?;
                self.insert(self.arg(2)?, Object::Extra(new), 0)?;
            }
            operation::START => profile()?.start()?,
            operation::STOP => {
                let profile = profile()?;
                let counts = profile.stop()?;
                if profile.owner != self.process.id {
                    return Ok(Status::SUCCESS);
                }
                let old: Vec<u32> = self.read_many(profile.target, counts.len())?;
                let new = old.iter().zip(&counts);
                let new: Vec<u32> = new.map(|(old, more)| old.wrapping_add(*more)).collect();
                self.write_many(profile.target, &new)?;
            }
            operation::SET_INTERVAL => profile::set_interval(self.arg(1)? as u32),
            operation::INTERVAL => self.write(self.arg(1)?, profile::interval())?,
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }
}
