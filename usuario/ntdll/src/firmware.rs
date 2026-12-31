//! The variables of the firmware, when it is UEFI. With a BIOS there are none.

use crate::path::units;
use crate::syscalls::NtFirmwareVariable;
use alloc::vec::Vec;
use comun::firmware_variable::operation;
use comun::nt::{Status, UnicodeString};

type Guid = [u8; 16];

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQuerySystemEnvironmentValueEx(
    name: *const UnicodeString,
    owner: *const Guid,
    value: *mut u8,
    length: *mut u32,
    attributes: *mut u32,
) -> Status {
    let (name, owner, value) = (name as u64, owner as u64, value as u64);
    let (length, attributes) = (length as u64, attributes as u64);
    unsafe { NtFirmwareVariable(operation::GET, name, owner, value, length, attributes) }
}

/// Without a value, it is deleted.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtSetSystemEnvironmentValueEx(
    name: *const UnicodeString,
    owner: *const Guid,
    value: *const u8,
    length: u32,
    attributes: u32,
) -> Status {
    let (name, owner, value) = (name as u64, owner as u64, value as u64);
    let (length, attributes) = (length.into(), attributes.into());
    unsafe { NtFirmwareVariable(operation::SET, name, owner, value, length, attributes) }
}

/// All of them, one after another: only their names, or also what they have.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtEnumerateSystemEnvironmentValuesEx(
    class: u32,
    target: *mut u8,
    length: *mut u32,
) -> Status {
    const NAMES: u32 = 1;
    const VALUES: u32 = 2;
    if class == NAMES {
        let (target, length) = (target as u64, length as u64);
        return unsafe { NtFirmwareVariable(operation::LIST, target, length, 0, 0, 0) };
    }
    if class != VALUES || length.is_null() {
        return Status::INVALID_PARAMETER;
    }
    let all = match with_values() {
        Ok(all) => all,
        Err(status) => return status,
    };
    // SAFETY: the caller guarantees it, with the size.
    unsafe {
        let room = length.read();
        length.write(all.len() as u32);
        if (room as usize) < all.len() {
            return Status::BUFFER_TOO_SMALL;
        }
        target.copy_from_nonoverlapping(all.as_ptr(), all.len());
    }
    Status::SUCCESS
}

/// What the kernel gives, with as much room as it asks for.
fn collect(ask: impl Fn(*mut u8, *mut u32) -> Status) -> Result<Vec<u8>, Status> {
    let mut data = Vec::new();
    loop {
        let mut size = data.len() as u32;
        match ask(data.as_mut_ptr(), &mut size) {
            Status::BUFFER_TOO_SMALL if size as usize > data.len() => {
                data.resize(size as usize, 0);
            }
            Status::SUCCESS => {
                data.truncate(size as usize);
                return Ok(data);
            }
            other => return Err(other),
        }
    }
}

/// `VARIABLE_NAME_AND_VALUE`: where the next one is, where the value is and how long it is, the
/// attributes, the owner, the name and the value.
fn with_values() -> Result<Vec<u8>, Status> {
    const START: usize = 16 + 16;
    // SAFETY: there is as much room as it is told.
    let names = collect(|to, size| unsafe { NtEnumerateSystemEnvironmentValuesEx(1, to, size) })?;
    let mut all: Vec<u8> = Vec::new();
    let mut rest = &names[..];
    while let Some((next, owned)) = rest.split_first_chunk::<4>() {
        let next = u32::from_le_bytes(*next) as usize;
        let end = match next {
            0 => rest.len(),
            next => next,
        };
        let Some((owner, name)) = owned[..end - 4].split_first_chunk::<16>() else {
            break;
        };
        let (name, _) = name.as_chunks::<2>();
        let name = name.iter().map(|unit| u16::from_le_bytes(*unit));
        let mut name: Vec<u16> = name.take_while(|&unit| unit != 0).collect();
        name.push(0);
        let text = crate::path::unicode(&name);
        let attributes = core::cell::Cell::new(0_u32);
        // SAFETY: the same.
        let value = collect(|to, size| unsafe {
            NtQuerySystemEnvironmentValueEx(&text, owner, to, size, attributes.as_ptr())
        });
        // It may have been deleted meanwhile.
        if let Ok(value) = value {
            let at = (START + name.len() * 2).next_multiple_of(4);
            let size = (at + value.len()).next_multiple_of(4);
            let start = all.len();
            for number in [size as u32, at as u32, value.len() as u32, attributes.get()] {
                all.extend_from_slice(&number.to_le_bytes());
            }
            all.extend_from_slice(owner);
            name.iter()
                .for_each(|unit| all.extend_from_slice(&unit.to_le_bytes()));
            all.resize(start + at, 0);
            all.extend_from_slice(&value);
            all.resize(start + size, 0);
        }
        rest = match next {
            0 => &[],
            next => &rest[next..],
        };
    }
    // The last one has no next.
    let mut at = 0;
    while let Some(next) = all.get(at..).and_then(|rest| rest.first_chunk::<4>()) {
        let next = at + u32::from_le_bytes(*next) as usize;
        if next == all.len() {
            all[at..at + 4].fill(0);
            break;
        }
        at = next;
    }
    Ok(all)
}

/// For `GetFirmwareType`, which `kernel32` has. Windows does not have it.
#[unsafe(no_mangle)]
pub extern "system" fn MiosHasEfi() -> u32 {
    let mut is_efi = 0_u32;
    let place = &raw mut is_efi as u64;
    // SAFETY: there is room for the answer.
    unsafe { NtFirmwareVariable(operation::IS_EFI, place, 0, 0, 0, 0) };
    is_efi
}

/// Those of the computers that had `ARC` as their firmware, which only had a name.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQuerySystemEnvironmentValue(
    name: *const UnicodeString,
    _value: *mut u16,
    _length: u32,
    _needed: *mut u32,
) -> Status {
    match unsafe { name.as_ref() }.map(units) {
        None | Some([]) => Status::INVALID_PARAMETER,
        Some(_) => Status::NOT_IMPLEMENTED,
    }
}
