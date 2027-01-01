//! Memory with conditions (`MEM_EXTENDED_PARAMETER`): between which addresses, and starting at
//! multiples of what.

use crate::syscalls::{
    NtAllocateVirtualMemory, NtCreateSection, NtMapViewOfSection, NtQueryVirtualMemory,
};
use comun::nt::{MemoryBasicInformation, ObjectAttributes, Status, memory};
use core::ptr;

/// `MEM_EXTENDED_PARAMETER`: the kind goes in the lowest byte.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Parameter {
    kind: u64,
    value: u64,
}

/// `MEM_ADDRESS_REQUIREMENTS`. Zero is any.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Requirements {
    lowest: u64,
    /// The last byte that can be used.
    highest: u64,
    alignment: u64,
}

const GRANULARITY: u64 = 0x1_0000;
const PAGE: u64 = 0x1000;
/// Where the addresses of programs end.
const END: u64 = 0x7FFF_FFFF_0000;

impl Requirements {
    /// Any of the three makes it impossible to say the address too.
    fn is_empty(&self) -> bool {
        self.lowest | self.highest | self.alignment == 0
    }

    fn is_valid(&self) -> bool {
        let last_of_page = self.highest == 0 || (self.highest + 1).is_multiple_of(PAGE);
        let alignment = self.alignment;
        let is_aligned = alignment == 0 || alignment.is_power_of_two() && alignment >= GRANULARITY;
        let is_ordered = self.highest == 0 || self.lowest < self.highest;
        let fits = self.highest < END;
        self.lowest.is_multiple_of(GRANULARITY) && last_of_page && is_aligned && is_ordered && fits
    }

    /// The first free place from an address on. What is tried may already be someone else's.
    fn find(&self, process: u64, from: u64, size: u64) -> Result<u64, Status> {
        let alignment = self.alignment.max(GRANULARITY);
        let end = match self.highest {
            0 => END,
            highest => highest + 1,
        };
        let mut at = from.max(self.lowest).max(GRANULARITY);
        loop {
            at = at.next_multiple_of(alignment);
            if at.checked_add(size).is_none_or(|last| last > end) {
                return Err(Status::NO_MEMORY);
            }
            let mut found = MemoryBasicInformation::default();
            // SAFETY: there is room for the answer.
            let status = unsafe {
                let target = (&raw mut found).cast();
                let room = size_of::<MemoryBasicInformation>() as u64;
                NtQueryVirtualMemory(process, at, 0, target, room, ptr::null_mut())
            };
            if status.is_failure() {
                return Err(status);
            }
            let next = found.base + found.size;
            if found.state == memory::FREE && at + size <= next {
                return Ok(at);
            }
            at = next;
        }
    }
}

/// What the parameters say, among what can be done here.
unsafe fn read(parameters: *const Parameter, count: u32) -> Result<Requirements, Status> {
    const ADDRESSES: u8 = 1;
    /// All the memory is equally close.
    const NODE: u8 = 2;
    const PARTITION: u8 = 3;
    const MACHINE: u8 = 6;
    const X64: u64 = 0x8664;
    if count == 0 {
        return Ok(Requirements::default());
    }
    if parameters.is_null() {
        return Err(Status::INVALID_PARAMETER);
    }
    let mut result = Requirements::default();
    let mut seen = 0_u32;
    // SAFETY: the caller guarantees how many there are.
    for one in unsafe { core::slice::from_raw_parts(parameters, count as usize) } {
        let kind = one.kind as u8;
        let is_new = kind < 32 && seen >> kind & 1 == 0;
        if one.kind >> 8 != 0 || !is_new {
            return Err(Status::INVALID_PARAMETER);
        }
        seen |= 1 << kind;
        match kind {
            ADDRESSES if one.value != 0 => {
                result = unsafe { (one.value as *const Requirements).read_unaligned() };
                if !result.is_valid() {
                    return Err(Status::INVALID_PARAMETER);
                }
            }
            NODE => {}
            MACHINE if one.value as u16 as u64 == X64 => {}
            PARTITION..=MACHINE => return Err(Status::NOT_SUPPORTED),
            _ => return Err(Status::INVALID_PARAMETER),
        }
    }
    Ok(result)
}

/// Goes through the places where it fits until one works: another thread may take the one found.
fn place(
    process: u64,
    wanted: &Requirements,
    size: u64,
    mut attempt: impl FnMut(u64) -> Status,
) -> Status {
    let mut from = 0;
    loop {
        match wanted.find(process, from, size) {
            Ok(at) => match attempt(at) {
                Status::CONFLICTING_ADDRESSES => from = at + GRANULARITY,
                status => return status,
            },
            Err(status) => return status,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtAllocateVirtualMemoryEx(
    process: u64,
    base: *mut u64,
    size: *mut u64,
    kind: u32,
    protection: u32,
    parameters: *const Parameter,
    count: u32,
) -> Status {
    let wanted = match unsafe { read(parameters, count) } {
        Ok(wanted) => wanted,
        Err(status) => return status,
    };
    unsafe {
        if wanted.is_empty() {
            return NtAllocateVirtualMemory(process, base, 0, size, kind, protection);
        }
        if *base != 0 || *size == 0 || *size > END {
            return Status::INVALID_PARAMETER;
        }
        let asked = *size;
        place(process, &wanted, asked.next_multiple_of(PAGE), |at| {
            (*base, *size) = (at, asked);
            let status = NtAllocateVirtualMemory(process, base, 0, size, kind, protection);
            if status.is_failure() {
                (*base, *size) = (0, asked);
            }
            status
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtMapViewOfSectionEx(
    section: u64,
    process: u64,
    base: *mut u64,
    offset: *mut i64,
    size: *mut u64,
    kind: u32,
    protection: u32,
    parameters: *const Parameter,
    count: u32,
) -> Status {
    const DO_NOT_INHERIT: u32 = 2;
    let wanted = match unsafe { read(parameters, count) } {
        Ok(wanted) => wanted,
        Err(status) => return status,
    };
    let map = |base: *mut u64| unsafe {
        let how = DO_NOT_INHERIT;
        NtMapViewOfSection(
            section, process, base, 0, 0, offset, size, how, kind, protection,
        )
    };
    unsafe {
        if wanted.is_empty() {
            return map(base);
        }
        if *base != 0 {
            return Status::INVALID_PARAMETER;
        }
        let asked = *size;
        let mut whole = asked;
        if whole == 0 {
            // `SECTION_BASIC_INFORMATION`: the last one is how large it is.
            let mut found = [0_u64; 3];
            let target = found.as_mut_ptr().cast();
            let status = crate::objects::NtQuerySection(section, 0, target, 24, ptr::null_mut());
            if status.is_failure() {
                return status;
            }
            let start = if offset.is_null() { 0 } else { *offset as u64 };
            whole = found[2].saturating_sub(start);
        }
        if whole == 0 || whole > END {
            return Status::INVALID_VIEW_SIZE;
        }
        place(process, &wanted, whole.next_multiple_of(PAGE), |at| {
            (*base, *size) = (at, asked);
            let status = map(base);
            if status.is_failure() {
                (*base, *size) = (0, asked);
            }
            status
        })
    }
}

/// Here the only thing that can be asked for is that the memory is close to a processor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateSectionEx(
    section: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    size: *const i64,
    protection: u32,
    kind: u32,
    file: u64,
    parameters: *const Parameter,
    count: u32,
) -> Status {
    match unsafe { read(parameters, count) } {
        Ok(wanted) if wanted.is_empty() => unsafe {
            NtCreateSection(section, access, attributes, size, protection, kind, file)
        },
        Ok(_) => Status::INVALID_PARAMETER,
        Err(status) => status,
    }
}
