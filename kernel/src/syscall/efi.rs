//! What is asked of the variables of the firmware.

use super::*;
use crate::efi;
use comun::firmware_variable::operation;
use comun::trace::Guid;

const LONGEST_NAME: usize = 1024;
const MOST: usize = 1 << 20;

impl Call<'_> {
    pub fn firmware_variable(&self) -> Result<Status> {
        let what = self.arg(0)? as u32;
        if what == operation::IS_EFI {
            self.write(self.arg(1)?, u32::from(efi::is_there()))?;
            return Ok(Status::SUCCESS);
        }
        security::need(comun::privilege::SYSTEM_ENVIRONMENT)?;
        if !efi::is_there() {
            return Err(Status::NOT_IMPLEMENTED);
        }
        match what {
            operation::GET => {
                let (name, guid) = self.variable(1)?;
                let (data, attributes) = efi::get(&name, guid)?;
                let room: u32 = self.read(self.arg(4)?)?;
                self.write(self.arg(4)?, data.len() as u32)?;
                self.write_optional(self.arg(5)?, attributes)?;
                if (room as usize) < data.len() {
                    return Err(Status::BUFFER_TOO_SMALL);
                }
                let target = self.arg(3)?;
                self.process.space.lock().write(target, &data)?;
            }
            operation::SET => {
                let (name, guid) = self.variable(1)?;
                let size = self.arg(4)? as u32 as usize;
                if size > MOST {
                    return Err(Status::INVALID_PARAMETER);
                }
                let data: Vec<u8> = self.read_many(self.arg(3)?, size)?;
                efi::set(&name, guid, &data, self.arg(5)? as u32)?;
            }
            operation::LIST => {
                // `VARIABLE_NAME`: where the next one is, its owner and its name.
                const START: usize = 4 + 16;
                let all = efi::all()?;
                let mut list: Vec<u8> = Vec::new();
                for (index, (name, guid)) in all.iter().enumerate() {
                    let size = (START + (name.len() + 1) * 2).next_multiple_of(4);
                    let next = match index + 1 == all.len() {
                        true => 0,
                        false => size as u32,
                    };
                    let start = list.len();
                    list.extend_from_slice(&next.to_le_bytes());
                    list.extend_from_slice(guid);
                    name.iter()
                        .for_each(|unit| list.extend_from_slice(&unit.to_le_bytes()));
                    list.resize(start + size, 0);
                }
                let room: u32 = self.read(self.arg(2)?)?;
                self.write(self.arg(2)?, list.len() as u32)?;
                if (room as usize) < list.len() {
                    return Err(Status::BUFFER_TOO_SMALL);
                }
                let target = self.arg(1)?;
                self.process.space.lock().write(target, &list)?;
            }
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    /// Its name and its owner.
    fn variable(&self, first: u64) -> Result<(Vec<u16>, Guid)> {
        let text: UnicodeString = self.read(self.arg(first)?)?;
        let length = text.length as usize / 2;
        if length == 0 || length > LONGEST_NAME {
            return Err(Status::INVALID_PARAMETER);
        }
        let name = self.read_many(text.buffer as u64, length)?;
        Ok((name, self.read(self.arg(first + 1)?)?))
    }
}
