//! Reading of written addresses, numbers, checksums and other assorted functions.

use crate::strings::{AnsiString, RtlFreeAnsiString, RtlInitAnsiString};
use crate::strings::{RtlUnicodeStringToAnsiString, RtlUnicodeStringToInteger};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Status, UnicodeString};
use core::net::{Ipv4Addr, Ipv6Addr};
use core::str;
use core::sync::atomic::{AtomicU32, Ordering};

/// No address can be longer, with its scope and its port.
const LONGEST: usize = 72;

/// The ordinary letters there are up to the null.
unsafe fn plain<T: Copy + Into<u32>>(text: *const T) -> String {
    let mut found = String::new();
    while found.len() < LONGEST {
        // SAFETY: the caller guarantees it: it does not go past the null.
        let c: u32 = unsafe { *text.add(found.len()) }.into();
        match c {
            1..0x80 => found.push(c as u8 as char),
            _ => break,
        }
    }
    found
}

/// One of the parts: in decimal, in hexadecimal with `0x` or in octal with a zero. Also says how
/// many letters it takes.
fn part(text: &str, is_strict: bool) -> Option<(u32, usize)> {
    let (start, radix) = match text.as_bytes() {
        _ if is_strict => (0, 10),
        [b'0', b'x' | b'X', c, ..] if c.is_ascii_hexdigit() => (2, 16),
        [b'0', b'0'..=b'7', ..] => (1, 8),
        _ => (0, 10),
    };
    let digits = text[start..].chars().take_while(|c| c.is_digit(radix));
    let end = start + digits.count();
    let value = u32::from_str_radix(&text[start..end], radix).ok()?;
    Some((value, end))
}

/// From one to four parts: the last one fills whatever is missing. In strict mode, there are four
/// in decimal.
fn read_ipv4(text: &str, is_strict: bool) -> (usize, Option<Ipv4Addr>) {
    let (mut at, mut parts) = (0, Vec::new());
    let end = loop {
        let Some((value, length)) = part(&text[at..], is_strict) else {
            return (at, None);
        };
        parts.push(value);
        at += length;
        match text.as_bytes().get(at) {
            Some(b'.') if parts.len() < 4 => at += 1,
            _ => break at,
        }
    };
    let (last, first) = parts.split_last().unwrap_or((&0, &[]));
    let left = 32 - 8 * first.len() as u32;
    let fits = first.iter().all(|&part| part < 256) && (*last as u64) >> left == 0;
    if !fits || is_strict && parts.len() < 4 {
        return (end, None);
    }
    let start = first.iter().fold(0, |all, part| all << 8 | part) as u64;
    let address = (start << left) as u32 | last;
    (end, Some(Ipv4Addr::from(address)))
}

/// The longest valid piece from the beginning.
fn read_ipv6(text: &str) -> (usize, Option<Ipv6Addr>) {
    let is_part = |c: &char| c.is_ascii_hexdigit() || matches!(c, ':' | '.');
    let length = text.chars().take_while(is_part).count();
    let found = (2..=length).rev().find_map(|end| {
        let address = text[..end].parse().ok()?;
        Some((end, Some(address)))
    });
    found.unwrap_or((0, None))
}

/// In network order. It cannot be zero, nor can there be anything after it.
fn read_port(text: &str) -> Option<u16> {
    let (port, end) = part(text, false)?;
    let port = u16::try_from(port).ok().filter(|&port| port != 0)?;
    (end == text.len()).then_some(port.to_be())
}

/// `dirección`, `dirección%ámbito`, `[dirección%ámbito]` or that with `:puerto`.
fn read_whole_ipv6(text: &str) -> Option<(Ipv6Addr, u32, u16)> {
    let (inside, port) = match text.strip_prefix('[') {
        None => (text, 0),
        Some(rest) => {
            let (inside, rest) = rest.split_once(']')?;
            let port = match rest {
                "" => 0,
                rest => read_port(rest.strip_prefix(':')?)?,
            };
            (inside, port)
        }
    };
    let (address, scope) = match inside.split_once('%') {
        None => (inside, 0),
        Some((address, scope)) => (address, scope.parse().ok()?),
    };
    Some((address.parse().ok()?, scope, port))
}

fn read_whole_ipv4(text: &str, is_strict: bool) -> Option<(Ipv4Addr, u16)> {
    let (end, address) = read_ipv4(text, is_strict);
    let port = match &text[end..] {
        "" => 0,
        rest => read_port(rest.strip_prefix(':')?)?,
    };
    Some((address?, port))
}

/// Six bytes in hexadecimal, separated by hyphens or by colons.
fn read_ethernet(text: &str) -> (usize, Option<[u8; 6]>) {
    let (mut found, mut at) = ([0; 6], 0);
    let separator = text.as_bytes().get(2).copied();
    if !matches!(separator, Some(b'-' | b':')) {
        return (0, None);
    }
    for (index, byte) in found.iter_mut().enumerate() {
        if index > 0 {
            if text.as_bytes().get(at).copied() != separator {
                return (at, None);
            }
            at += 1;
        }
        let digits = text.get(at..at + 2);
        let digits = digits.filter(|digits| digits.chars().all(|c| c.is_ascii_hexdigit()));
        match digits.and_then(|digits| u8::from_str_radix(digits, 16).ok()) {
            Some(value) => *byte = value,
            None => return (at, None),
        }
        at += 2;
    }
    (at, Some(found))
}

unsafe fn put<T, V>(found: Option<T>, target: *mut V, convert: impl Fn(T) -> V) -> Status {
    match found {
        // SAFETY: the caller guarantees it. It is not always aligned.
        Some(found) => unsafe { target.write_unaligned(convert(found)) },
        None => return Status::INVALID_PARAMETER,
    }
    Status::SUCCESS
}

macro_rules! readers {
    ($($unit:ty: $ipv4:ident $ipv4_port:ident $ipv6:ident $ipv6_port:ident $ethernet:ident
       $show:ident;)*) =>
    { $(
        /// Leaves in `end` where it stopped reading.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ipv4(
            text: *const $unit,
            is_strict: u8,
            end: *mut *const $unit,
            target: *mut [u8; 4],
        ) -> Status {
            // SAFETY: the caller guarantees it.
            unsafe {
                let (length, found) = read_ipv4(&plain(text), is_strict != 0);
                *end = text.add(length);
                put(found, target, |address| address.octets())
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ipv4_port(
            text: *const $unit,
            is_strict: u8,
            target: *mut [u8; 4],
            port: *mut u16,
        ) -> Status {
            // SAFETY: the caller guarantees it.
            unsafe {
                let found = read_whole_ipv4(&plain(text), is_strict != 0);
                put(found, target, |(address, found)| {
                    *port = found;
                    address.octets()
                })
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ipv6(
            text: *const $unit,
            end: *mut *const $unit,
            target: *mut [u8; 16],
        ) -> Status {
            // SAFETY: the caller guarantees it.
            unsafe {
                let (length, found) = read_ipv6(&plain(text));
                *end = text.add(length);
                put(found, target, |address| address.octets())
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ipv6_port(
            text: *const $unit,
            target: *mut [u8; 16],
            scope: *mut u32,
            port: *mut u16,
        ) -> Status {
            // SAFETY: the caller guarantees it.
            unsafe {
                let found = read_whole_ipv6(&plain(text));
                put(found, target, |(address, found_scope, found_port)| {
                    (*scope, *port) = (found_scope, found_port);
                    address.octets()
                })
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ethernet(
            text: *const $unit,
            end: *mut *const $unit,
            target: *mut [u8; 6],
        ) -> Status {
            // SAFETY: the caller guarantees it.
            unsafe {
                let (length, found) = read_ethernet(&plain(text));
                *end = text.add(length);
                put(found, target, |address| address)
            }
        }

        /// Returns where the null ends up.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $show(
            address: *const [u8; 6],
            target: *mut $unit,
        ) -> *mut $unit {
            // SAFETY: the caller guarantees it.
            unsafe {
                let [a, b, c, d, e, f] = *address;
                let text = alloc::format!("{a:02X}-{b:02X}-{c:02X}-{d:02X}-{e:02X}-{f:02X}");
                crate::names::put(&text, target)
            }
        }
    )* };
}

readers! {
    u8: RtlIpv4StringToAddressA RtlIpv4StringToAddressExA RtlIpv6StringToAddressA
        RtlIpv6StringToAddressExA RtlEthernetStringToAddressA RtlEthernetAddressToStringA;
    u16: RtlIpv4StringToAddressW RtlIpv4StringToAddressExW RtlIpv6StringToAddressW
        RtlIpv6StringToAddressExW RtlEthernetStringToAddressW RtlEthernetAddressToStringW;
}

// --- Textos ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitString(target: *mut AnsiString, text: *const u8) {
    // SAFETY: the caller guarantees it.
    unsafe { RtlInitAnsiString(target, text) }
}

macro_rules! checked {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(target: *mut AnsiString, text: *const u8) -> Status {
            const NAME_TOO_LONG: Status = Status(0xC000_0106);
            // SAFETY: the caller guarantees it.
            unsafe {
                let is_long = !text.is_null()
                    && core::ffi::CStr::from_ptr(text.cast()).count_bytes() > 0xFFFE;
                if is_long {
                    return NAME_TOO_LONG;
                }
                RtlInitAnsiString(target, text);
            }
            Status::SUCCESS
        }
    )* };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlInitUTF8String(target: *mut AnsiString, text: *const u8) {
    // SAFETY: the caller guarantees it.
    unsafe { RtlInitAnsiString(target, text) }
}

checked! { RtlInitAnsiStringEx RtlInitStringEx RtlInitUTF8StringEx }

/// The console code page is the same.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFreeOemString(string: *mut AnsiString) {
    // SAFETY: the caller guarantees it.
    unsafe { RtlFreeAnsiString(string) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeStringToOemString(
    target: *mut AnsiString,
    source: *const UnicodeString,
    is_new: u8,
) -> Status {
    // SAFETY: the caller guarantees it.
    unsafe { RtlUnicodeStringToAnsiString(target, source, is_new) }
}

/// What it will take in bytes, without the null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUnicodeToMultiByteSize(
    target: *mut u32,
    text: *const u16,
    size: u32,
) -> Status {
    // SAFETY: the caller guarantees it.
    unsafe {
        let text = match size / 2 {
            0 => &[],
            length => core::slice::from_raw_parts(text, length as usize),
        };
        *target = String::from_utf16_lossy(text).len() as u32;
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCharToInteger(
    text: *const u8,
    base: u32,
    value: *mut u32,
) -> Status {
    // SAFETY: the caller guarantees it. The long text lives until the call ends.
    unsafe {
        let text = core::ffi::CStr::from_ptr(text.cast()).to_bytes();
        let mut text: Vec<u16> = text.iter().map(|&c| c as u16).collect();
        let size = (text.len() * 2).min(0xFFFE) as u16;
        let text = UnicodeString {
            length: size,
            maximum_length: size,
            buffer: text.as_mut_ptr(),
        };
        RtlUnicodeStringToInteger(&text, base, value)
    }
}

// --- Cuentas ---

/// The usual one (IEEE 802.3). It can be continued with what another call gives.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCrc32(data: *const u8, size: usize, start: u32) -> u32 {
    const POLYNOMIAL: u32 = 0xEDB8_8320;
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut at = 0;
        while at < 256 {
            let (mut value, mut bit) = (at as u32, 0);
            while bit < 8 {
                value = value >> 1 ^ if value & 1 != 0 { POLYNOMIAL } else { 0 };
                bit += 1;
            }
            table[at] = value;
            at += 1;
        }
        table
    };
    if size == 0 {
        return start;
    }
    // SAFETY: the caller guarantees it.
    let data = unsafe { core::slice::from_raw_parts(data, size) };
    !data.iter().fold(!start, |sum, &byte| {
        sum >> 8 ^ TABLE[(sum as u8 ^ byte) as usize]
    })
}

const RANDOM_MODULUS: u32 = 0x7FFF_FFFF;

/// One step of the generator of Windows, from zero to 2³¹ − 2. The numbers are not documented: they
/// are those that Wine's tests check on Windows.
const fn next_random(seed: u32) -> u32 {
    const MULTIPLIER: u64 = 0x7FFF_FFED;
    const INCREMENT: u64 = 0x7FFF_FFC3;
    ((seed as u64 * MULTIPLIER + INCREMENT) % RANDOM_MODULUS as u64) as u32
}

/// The seed is left ready for the next one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlUniform(seed: *mut u32) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *seed = next_random(*seed);
        *seed
    }
}

macro_rules! shuffled {
    ($($name:ident)*) => { $(
        /// The same one, with the results in another order: each one comes out of a table, at the
        /// position that the next one says, and that one takes its place. The table is not that of
        /// Windows, so neither are the numbers.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(seed: *mut u32) -> u32 {
            static TABLE: [AtomicU32; 128] = {
                let mut table = [const { AtomicU32::new(0) }; 128];
                let (mut at, mut value) = (0, 1);
                while at < table.len() {
                    value = next_random(value);
                    table[at] = AtomicU32::new(value);
                    at += 1;
                }
                table
            };
            // SAFETY: the caller guarantees it.
            unsafe {
                let new = RtlUniform(seed);
                let at = RtlUniform(seed) as usize % TABLE.len();
                TABLE[at].swap(new, Ordering::Relaxed)
            }
        }
    )* };
}

shuffled! { RtlRandom RtlRandomEx }

/// Bytes from the start that repeat the pattern. Only whole numbers count.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCompareMemoryUlong(
    data: *const u32,
    size: usize,
    pattern: u32,
) -> usize {
    // SAFETY: the caller guarantees it.
    let same = |&at: &usize| unsafe { *data.add(at) == pattern };
    (0..size / 4).take_while(same).count() * 4
}

/// The one of NVMe, reflected. It can be continued with what another call gives.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCrc64(data: *const u8, size: usize, start: u64) -> u64 {
    const POLYNOMIAL: u64 = 0x9A6C_9329_AC4B_C9B5;
    const TABLE: [u64; 256] = {
        let mut table = [0; 256];
        let mut at = 0;
        while at < 256 {
            let (mut value, mut bit) = (at as u64, 0);
            while bit < 8 {
                value = value >> 1 ^ if value & 1 != 0 { POLYNOMIAL } else { 0 };
                bit += 1;
            }
            table[at] = value;
            at += 1;
        }
        table
    };
    if size == 0 {
        return start;
    }
    // SAFETY: the caller guarantees it.
    let data = unsafe { core::slice::from_raw_parts(data, size) };
    !data.iter().fold(!start, |sum, &byte| {
        sum >> 8 ^ TABLE[(sum as u8 ^ byte) as usize]
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlIsZeroMemory(data: *const u8, size: usize) -> u8 {
    // SAFETY: the caller guarantees it.
    unsafe { (0..size).all(|at| *data.add(at) == 0) as u8 }
}

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

answers! {
    // The memory that is not erased on shutdown, and the numbers that follow a request between
    // services.
    Status::NOT_SUPPORTED => Status {
        RtlGetNonVolatileToken RtlFreeNonVolatileToken RtlFillNonVolatileMemory
        RtlWriteNonVolatileMemory RtlFlushNonVolatileMemory RtlFlushNonVolatileMemoryRanges
        RtlDrainNonVolatileFlush RtlInitializeCorrelationVector RtlExtendCorrelationVector
        RtlIncrementCorrelationVector RtlValidateCorrelationVector
        RtlRaiseCustomSystemEventTrigger
    }
    // `OS_DEPLOYMENT_STANDARD`
    1 => u32 { RtlOsDeploymentState }
    0 => u64 { RtlGetReturnAddressHijackTarget RtlNormalizeSecurityDescriptor }
}
