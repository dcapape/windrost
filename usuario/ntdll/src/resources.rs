//! Ranges of memory and of ports, as the resources of a device are described:
//! `CM_PARTIAL_RESOURCE_DESCRIPTOR` and `IO_RESOURCE_DESCRIPTOR`. Their lengths have 32 bits, and
//! the longer ones say in the options how many bits have been taken away from the end.

use comun::nt::Status;

const PORT: u8 = 1;
const MEMORY: u8 = 3;
const LARGE_MEMORY: u8 = 7;
/// For each option, how many bits are taken away.
const LARGE: [(u16, u32); 3] = [(0x200, 8), (0x400, 16), (0x800, 32)];
const ALL_LARGE: u16 = 0xE00;

/// `CM_PARTIAL_RESOURCE_DESCRIPTOR`, which has no gaps.
#[repr(C, packed(4))]
pub struct Assigned {
    kind: u8,
    share: u8,
    flags: u16,
    start: u64,
    length: u32,
    unused: u32,
}

/// `IO_RESOURCE_DESCRIPTOR`.
#[repr(C)]
pub struct Wanted {
    option: u8,
    kind: u8,
    share: u8,
    unused: u8,
    flags: u16,
    unused_too: u16,
    length: u32,
    alignment: u32,
    least: u64,
    most: u64,
}

/// The option that makes those numbers fit, and how many bits it takes away. They cannot lose any.
fn shift_for(numbers: &[u64]) -> Option<(u16, u32)> {
    let fits = |&(_, shift): &(u16, u32)| {
        let whole = |&number: &u64| {
            u32::try_from(number >> shift).is_ok() && number.trailing_zeros() >= shift
        };
        numbers.iter().all(|number| *number == 0 || whole(number))
    };
    [(0, 0)].into_iter().chain(LARGE).find(fits)
}

/// The type and the options with which a range is described.
fn describe(kind: u8, flags: u16, numbers: &[u64]) -> Result<(u8, u16, u32), Status> {
    if !matches!(kind, PORT | MEMORY | LARGE_MEMORY) {
        return Err(Status::INVALID_PARAMETER);
    }
    let (option, shift) = shift_for(numbers).ok_or(Status::UNSUCCESSFUL)?;
    if kind == PORT {
        return match shift {
            0 => Ok((kind, flags, 0)),
            _ => Err(Status::UNSUCCESSFUL),
        };
    }
    let kind = if shift == 0 { MEMORY } else { LARGE_MEMORY };
    Ok((kind, flags & !ALL_LARGE | option, shift))
}

fn shift_of(kind: u8, flags: u16) -> u32 {
    let large = LARGE.iter().find(|(option, _)| flags & option != 0);
    match large {
        Some((_, shift)) if kind == LARGE_MEMORY => *shift,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCmEncodeMemIoResource(
    descriptor: *mut Assigned,
    kind: u8,
    length: u64,
    start: u64,
) -> Status {
    let descriptor = unsafe { &mut *descriptor };
    match describe(kind, descriptor.flags, &[length]) {
        Ok((kind, flags, shift)) => {
            (descriptor.kind, descriptor.flags) = (kind, flags);
            (descriptor.start, descriptor.length) = (start, (length >> shift) as u32);
            Status::SUCCESS
        }
        Err(status) => status,
    }
}

/// Returns the length.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCmDecodeMemIoResource(
    descriptor: *const Assigned,
    start: *mut u64,
) -> u64 {
    unsafe {
        let descriptor = &*descriptor;
        if let Some(start) = start.as_mut() {
            *start = descriptor.start;
        }
        u64::from(descriptor.length) << shift_of(descriptor.kind, descriptor.flags)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIoEncodeMemIoResource(
    descriptor: *mut Wanted,
    kind: u8,
    length: u64,
    alignment: u64,
    least: u64,
    most: u64,
) -> Status {
    let descriptor = unsafe { &mut *descriptor };
    match describe(kind, descriptor.flags, &[length, alignment]) {
        Ok((kind, flags, shift)) => {
            (descriptor.kind, descriptor.flags) = (kind, flags);
            descriptor.length = (length >> shift) as u32;
            descriptor.alignment = (alignment >> shift) as u32;
            (descriptor.least, descriptor.most) = (least, most);
            Status::SUCCESS
        }
        Err(status) => status,
    }
}

/// Returns the length.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIoDecodeMemIoResource(
    descriptor: *const Wanted,
    alignment: *mut u64,
    least: *mut u64,
    most: *mut u64,
) -> u64 {
    unsafe {
        let descriptor = &*descriptor;
        let shift = shift_of(descriptor.kind, descriptor.flags);
        for (target, value) in [
            (alignment, u64::from(descriptor.alignment) << shift),
            (least, descriptor.least),
            (most, descriptor.most),
        ] {
            if let Some(target) = target.as_mut() {
                *target = value;
            }
        }
        u64::from(descriptor.length) << shift
    }
}

/// The shortest length that can be described and is not less than that one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFindClosestEncodableLength(
    length: u64,
    target: *mut u64,
) -> Status {
    let options = [0].into_iter().chain(LARGE.map(|(_, shift)| shift));
    let found = options.into_iter().find_map(|shift| {
        let rounded = length.checked_next_multiple_of(1 << shift)?;
        u32::try_from(rounded >> shift).is_ok().then_some(rounded)
    });
    match found {
        Some(found) => unsafe { *target = found },
        None => return Status::UNSUCCESSFUL,
    }
    Status::SUCCESS
}
