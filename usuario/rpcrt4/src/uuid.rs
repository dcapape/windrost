//! Unique identifiers (RFC 9562).

use crate::{Letter, error, give, read};
use comun::user::Lock;
use core::cmp::Ordering;

/// `UUID`, which is the same as `GUID`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Uuid {
    first: u32,
    second: u16,
    third: u16,
    rest: [u8; 8],
}

const NIL: Uuid = Uuid {
    first: 0,
    second: 0,
    third: 0,
    rest: [0; 8],
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn ProcessPrng(target: *mut u8, size: usize) -> i32;
    fn GetSystemTimePreciseAsFileTime(target: *mut u64);
    fn LoadLibraryW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
}

/// A null pointer is the one with all zeros.
unsafe fn value(uuid: *const Uuid) -> Uuid {
    // SAFETY: the caller guarantees it.
    unsafe { uuid.as_ref() }.copied().unwrap_or(NIL)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidCreate(target: *mut Uuid) -> i32 {
    let mut uuid = NIL;
    // SAFETY: any bytes are valid, and the caller guarantees the target.
    unsafe {
        ProcessPrng((&raw mut uuid).cast(), size_of::<Uuid>());
        uuid.third = uuid.third & 0x0FFF | 0x4000;
        uuid.rest[0] = uuid.rest[0] & 0x3F | 0x80;
        *target = uuid;
    }
    error::OK
}

/// The address of the network card, which nobody else has.
fn card() -> Option<[u8; 6]> {
    type Ask = unsafe extern "system" fn(*mut u8, *mut u32) -> u32;
    /// `IP_ADAPTER_INFO`: where the size of the address is, and the address.
    const SIZE: usize = 404;
    const ADDRESS: usize = 408;
    const ENOUGH: usize = 16 * 1024;
    let name: alloc::vec::Vec<u16> = "iphlpapi.dll\0".encode_utf16().collect();
    // SAFETY: the function is the one it says, and the size is that of the buffer.
    unsafe {
        let ask = match LoadLibraryW(name.as_ptr()) {
            0 => return None,
            module => GetProcAddress(module, c"GetAdaptersInfo".as_ptr().cast()),
        };
        if ask == 0 {
            return None;
        }
        // It holds pointers.
        let mut data = alloc::vec![0u64; ENOUGH / 8];
        let mut size = ENOUGH as u32;
        let data = data.as_mut_ptr().cast::<u8>();
        if core::mem::transmute::<u64, Ask>(ask)(data, &mut size) != 0 {
            return None;
        }
        let has_address = data.add(SIZE).cast::<u32>().read_unaligned() == 6;
        let address = data.add(ADDRESS).cast::<[u8; 6]>().read();
        Some(address).filter(|address| has_address && *address != [0; 6])
    }
}

struct Sequence {
    node: Option<([u8; 6], bool)>,
    clock: u16,
    last: u64,
}

static SEQUENCE: Lock<Sequence> = Lock::new(Sequence {
    node: None,
    clock: 0,
    last: 0,
});

/// By the time and the network card. Without a card it is only good for this machine.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidCreateSequential(target: *mut Uuid) -> i32 {
    /// From 15-10-1582 to 1-1-1601, in units of 100 ns.
    const BEFORE: u64 = 17 + 30 + 31;
    const YEARS: u64 = 18 * 365 + 5;
    const UNITS: u64 = 24 * 60 * 60 * 10_000_000;
    let known = SEQUENCE.lock().node;
    // Asking for it loads a DLL: without the lock.
    let (node, is_card) = known.unwrap_or_else(|| match card() {
        Some(address) => (address, true),
        None => {
            let mut random = [0; 6];
            // SAFETY: the size is that of the array.
            unsafe { ProcessPrng(random.as_mut_ptr(), random.len()) };
            // No card has this bit.
            random[0] |= 1;
            (random, false)
        }
    });
    let mut now = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { GetSystemTimePreciseAsFileTime(&mut now) };
    let mut sequence = SEQUENCE.lock();
    if sequence.node.is_none() {
        sequence.node = Some((node, is_card));
        // SAFETY: any bytes are valid.
        unsafe { ProcessPrng((&raw mut sequence.clock).cast(), 2) };
    }
    let (node, is_card) = sequence.node.unwrap_or((node, is_card));
    // Two in a row at the same time are one unit apart.
    let time = (now + (BEFORE + YEARS) * UNITS).max(sequence.last + 1);
    sequence.last = time;
    let clock = sequence.clock & 0x3FFF | 0x8000;
    let [c0, c1] = clock.to_be_bytes();
    let [n0, n1, n2, n3, n4, n5] = node;
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = Uuid {
            first: time as u32,
            second: (time >> 32) as u16,
            third: (time >> 48) as u16 & 0x0FFF | 0x1000,
            rest: [c0, c1, n0, n1, n2, n3, n4, n5],
        };
    }
    if is_card {
        error::OK
    } else {
        error::UUID_LOCAL_ONLY
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidCreateNil(target: *mut Uuid) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = NIL };
    error::OK
}

/// These also leave a status, which is always good.
unsafe fn done(status: *mut i32) {
    if !status.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *status = error::OK };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidIsNil(uuid: *const Uuid, status: *mut i32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        done(status);
        (value(uuid) == NIL) as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidEqual(
    first: *const Uuid,
    second: *const Uuid,
    status: *mut i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        done(status);
        (value(first) == value(second)) as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidCompare(
    first: *const Uuid,
    second: *const Uuid,
    status: *mut i32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        done(status);
        match value(first).cmp(&value(second)) {
            Ordering::Less => -1,
            Ordering::Equal => 0,
            Ordering::Greater => 1,
        }
    }
}

/// Any number will do, as long as it is always the same one for the same identifier.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidHash(uuid: *const Uuid, status: *mut i32) -> u16 {
    // SAFETY: the caller guarantees it.
    let uuid = unsafe {
        done(status);
        value(uuid)
    };
    let mut hash = uuid.first ^ (uuid.second as u32) << 16 ^ uuid.third as u32;
    for byte in uuid.rest {
        hash = hash.wrapping_mul(31).wrapping_add(byte as u32);
    }
    (hash ^ hash >> 16) as u16
}

/// `01234567-89ab-cdef-0123-456789abcdef`, without braces.
fn parse(text: &str) -> Option<Uuid> {
    const DASHES: [usize; 4] = [8, 13, 18, 23];
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return None;
    }
    let mut whole = 0u128;
    for (at, &byte) in bytes.iter().enumerate() {
        if DASHES.contains(&at) {
            if byte != b'-' {
                return None;
            }
            continue;
        }
        whole = whole << 4 | (byte as char).to_digit(16)? as u128;
    }
    Some(Uuid {
        first: (whole >> 96) as u32,
        second: (whole >> 80) as u16,
        third: (whole >> 64) as u16,
        rest: (whole as u64).to_be_bytes(),
    })
}

impl Uuid {
    pub fn parse(text: &str) -> Option<Self> {
        parse(text)
    }

    /// As it is in memory.
    pub fn bytes(&self) -> [u8; 16] {
        // SAFETY: it has neither holes nor pointers.
        unsafe { core::mem::transmute(*self) }
    }

    pub fn from_bytes(bytes: &[u8; 16]) -> Self {
        // SAFETY: any bytes are valid.
        unsafe { core::mem::transmute(*bytes) }
    }

    pub fn text(&self) -> alloc::string::String {
        let rest = u64::from_be_bytes(self.rest);
        alloc::format!(
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            self.first,
            self.second,
            self.third,
            rest >> 48,
            rest & 0xFFFF_FFFF_FFFF
        )
    }
}

pub fn is_valid(text: &str) -> bool {
    parse(text).is_some()
}

unsafe fn to_text<T: Letter>(uuid: *const Uuid, target: *mut *mut T) -> i32 {
    if target.is_null() {
        return error::INVALID_ARGUMENT;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = give(&value(uuid).text());
        if (*target).is_null() {
            error::OUT_OF_MEMORY
        } else {
            error::OK
        }
    }
}

unsafe fn from_text<T: Letter>(text: *const T, target: *mut Uuid) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        // Without a text, the one with all zeros.
        let uuid = match text.is_null() {
            true => Some(NIL),
            false => parse(&read(text)),
        };
        match uuid {
            Some(uuid) => {
                *target = uuid;
                error::OK
            }
            None => error::INVALID_STRING_UUID,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidToStringW(uuid: *const Uuid, target: *mut *mut u16) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { to_text(uuid, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidToStringA(uuid: *const Uuid, target: *mut *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { to_text(uuid, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidFromStringW(text: *const u16, target: *mut Uuid) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { from_text(text, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidFromStringA(text: *const u8, target: *mut Uuid) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { from_text(text, target) }
}
