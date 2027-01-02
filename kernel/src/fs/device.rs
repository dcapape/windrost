//! A whole drive, opened as `\\.\D:`. The programs that eject it, or look at which one it is, ask for
//! it here with the orders of Windows. Nothing of it can be read or written directly.

use super::plugged::{self, Local, Request};
use super::{FILES, NEXT_ID, Result};
use crate::names::Extra;
use crate::security;
use crate::wait::Waitable;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{DriveMap, Status, file, object, volume};
use core::sync::atomic::Ordering;

pub struct Device {
    /// What tells it apart from the others, for the drive to know who has locked it.
    id: u64,
    access: u32,
    /// Nothing if it is `C:`.
    local: Option<Arc<Local>>,
}

/// The letter in `\??\D:`, without anything else, or that of the drive in a USB disk.
pub fn letter(path: &str) -> Option<char> {
    /// How the name of a disk ends, for those that find it with `setupapi`. After it comes its number.
    const DISK: &str = r"#{53f56307-b6bf-11d0-94f2-00a0c91efb8b}\";
    let name = path.strip_prefix(r"\??\")?;
    if let &[letter, b':'] = name.as_bytes() {
        return letter
            .is_ascii_alphabetic()
            .then(|| letter.to_ascii_uppercase() as char);
    }
    let name = name.to_ascii_lowercase();
    let number = name.starts_with("usbstor#").then_some(&name)?;
    let number: u32 = number.rsplit_once(DISK)?.1.parse().ok()?;
    let mut all = plugged::all().into_iter();
    all.find(|local| local.disk_number() == number)
        .map(|local| local.letter)
}

impl Device {
    /// Those of the network and the shared folders have no device of their own.
    pub fn open(letter: char, access: u32, disposition: u32) -> Result<Self> {
        security::outside()?;
        if !matches!(disposition, file::OPEN | file::OPEN_IF) {
            return Err(Status::INVALID_PARAMETER);
        }
        let local = plugged::find(letter);
        if local.is_none() && letter != 'C' {
            return Err(Status::OBJECT_NAME_NOT_FOUND);
        }
        Ok(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            access: super::expand_access(access),
            local,
        })
    }

    /// Nobody locks, dismounts or ejects the drive that windrost runs from.
    fn local(&self) -> Result<&Arc<Local>> {
        self.local.as_ref().ok_or(Status::ACCESS_DENIED)
    }

    fn sectors(&self) -> Result<u64> {
        let (clusters, each) = match &self.local {
            Some(local) => local.with(|files| Ok(files.volume.geometry()))?,
            None => {
                let files = FILES.lock();
                let files = files.as_ref().ok_or(Status::NO_SUCH_DEVICE)?;
                files.volume.geometry()
            }
        };
        Ok(u64::from(clusters) * u64::from(each))
    }

    /// `STORAGE_DEVICE_DESCRIPTOR`, without names.
    fn describe(&self) -> [u8; 40] {
        const SIZE: u32 = 40;
        const IS_REMOVABLE: usize = 10;
        const BUS: usize = 28;
        const USB: u8 = 7;
        let mut raw = [0; SIZE as usize];
        raw[..4].copy_from_slice(&SIZE.to_le_bytes());
        raw[4..8].copy_from_slice(&SIZE.to_le_bytes());
        if let Some(local) = &self.local {
            raw[IS_REMOVABLE] = (local.kind() == DriveMap::REMOVABLE) as u8;
            raw[BUS] = if local.place.is_some() { USB } else { 0 };
        }
        raw
    }

    /// Does what an order asks, and returns its answer.
    pub fn control(&self, order: u32, input: &[u8]) -> Result<Vec<u8>> {
        // The order itself says what it needs.
        const NEEDS: [u32; 4] = [
            0,
            file::READ_DATA,
            file::WRITE_DATA,
            file::READ_DATA | file::WRITE_DATA,
        ];
        let needed = NEEDS[(order >> 14 & 3) as usize];
        if self.access & needed != needed {
            return Err(Status::ACCESS_DENIED);
        }
        match order {
            volume::LOCK => self.local()?.lock(self.id)?,
            volume::UNLOCK => self.local()?.unlock(self.id)?,
            volume::DISMOUNT => self.local()?.dismount(self.id)?,
            volume::EJECT | volume::EJECT_2 => plugged::eject(self.local()?, self.id)?,
            volume::IS_MOUNTED | volume::CHECK | volume::CHECK_2 => {
                if let Some(local) = &self.local {
                    local.with(|_| Ok(()))?;
                }
            }
            // It is not locked by the drive: whoever ejects it does it from here.
            volume::MEDIA_REMOVAL | volume::EJECTION_CONTROL => {
                input.first().ok_or(Status::INVALID_PARAMETER)?;
                self.local()?;
            }
            volume::IS_WRITABLE => match &self.local {
                Some(local) if !local.can_write => return Err(Status::MEDIA_WRITE_PROTECTED),
                _ => {}
            },
            volume::LENGTH => {
                let size = self.sectors()? * super::SECTOR as u64;
                return Ok(size.to_le_bytes().to_vec());
            }
            volume::DEVICE_NUMBER => {
                // `STORAGE_DEVICE_NUMBER`: each disk has a single volume.
                let number = self.local.as_ref().map_or(0, |local| local.disk_number());
                let fields = [file::DEVICE_DISK, number, 1];
                return Ok(fields.into_iter().flat_map(u32::to_le_bytes).collect());
            }
            volume::QUERY_PROPERTY => {
                // `STORAGE_PROPERTY_QUERY`: only what the device is, and not its other data.
                if input.len() < 8 || input[..8] != [0; 8] {
                    return Err(Status::NOT_SUPPORTED);
                }
                return Ok(self.describe().to_vec());
            }
            volume::ASK_FORMAT => {
                let local = self.local()?;
                let (bytes, error) = match local.erases {
                    Ok(bytes) => (bytes, 0),
                    Err(error) => (0, error.0),
                };
                let mut answer = bytes.to_le_bytes().to_vec();
                answer.extend(error.to_le_bytes());
                answer.extend(local.reason.to_le_bytes());
                return Ok(answer);
            }
            volume::FORMAT => {
                let local = self.local()?;
                let bad = Status::INVALID_PARAMETER;
                let (head, label) = input.split_at_checked(volume::FORMAT_HEAD).ok_or(bad)?;
                let (label, rest) = label.as_chunks::<2>();
                if !rest.is_empty() || label.len() > volume::LONGEST_LABEL {
                    return Err(bad);
                }
                let label: Vec<u16> = label.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
                let number = |at: usize| super::fat::u32_at(head, at);
                let request = Request::new(number(0), number(4), &label)?;
                let letter = plugged::format(local, self.id, request)?;
                return Ok((letter as u32).to_le_bytes().to_vec());
            }
            volume::USB_PLACE => {
                let place = self.local()?.place.ok_or(Status::NOT_SUPPORTED)?;
                return Ok(place.into_iter().flat_map(u32::to_le_bytes).collect());
            }
            _ => return Err(Status::INVALID_DEVICE_REQUEST),
        }
        Ok(Vec::new())
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if let Some(local) = &self.local {
            // It is normal that it was not locked.
            _ = local.unlock(self.id);
        }
    }
}

impl Extra for Device {
    fn type_name(&self) -> &'static str {
        "File"
    }

    fn kind(&self) -> u32 {
        object::VOLUME
    }

    fn waitable(&self) -> Option<Waitable> {
        Some(Waitable::Always)
    }
}
