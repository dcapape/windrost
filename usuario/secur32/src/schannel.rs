//! The `Schannel` protocol: TLS for programs that do not bring their own. Only on the caller's
//! side, which is what windrost can do on the network.

use crate::tls::{Channel, Options, State};
use crate::{allocate, status, trust};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;
use core::{ptr, slice};

/// `SecBuffer`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Buffer {
    size: u32,
    kind: u32,
    data: *mut u8,
}

/// `SecBufferDesc`.
#[repr(C)]
pub struct Buffers {
    version: u32,
    count: u32,
    list: *mut Buffer,
}

mod buffer {
    pub const EMPTY: u32 = 0;
    pub const DATA: u32 = 1;
    pub const TOKEN: u32 = 2;
    pub const MISSING: u32 = 4;
    pub const EXTRA: u32 = 5;
    pub const TRAILER: u32 = 6;
    pub const HEADER: u32 = 7;
    pub const PROTOCOLS: u32 = 18;
    /// The bits above are options.
    pub const MASK: u32 = 0x0FFF_FFFF;
}

unsafe fn list<'a>(buffers: *mut Buffers) -> &'a mut [Buffer] {
    unsafe {
        match buffers.as_ref() {
            Some(all) if all.count > 0 => slice::from_raw_parts_mut(all.list, all.count as usize),
            _ => &mut [],
        }
    }
}

fn find(list: &mut [Buffer], kind: u32) -> Option<&mut Buffer> {
    list.iter_mut()
        .find(|buffer| buffer.kind & buffer::MASK == kind)
}

/// `CredHandle` and `CtxtHandle`.
#[repr(C)]
pub struct Handle {
    pub low: u64,
    pub high: u64,
}

/// Tells the two apart in `high`.
const CREDENTIAL: u64 = 0x4352_4544;
const CONTEXT: u64 = 0x4354_5854;

unsafe fn options<'a>(handle: *const Handle) -> Option<&'a Options> {
    unsafe {
        let handle = handle.as_ref()?;
        (handle.high == CREDENTIAL).then(|| &*(handle.low as *const Options))
    }
}

unsafe fn channel<'a>(handle: *const Handle) -> Option<&'a Lock<Context>> {
    unsafe {
        let handle = handle.as_ref()?;
        (handle.high == CONTEXT).then(|| &*(handle.low as *const Lock<Context>))
    }
}

struct Context {
    channel: Channel,
    /// The program has asked to say goodbye.
    closing: bool,
}

// --- Credenciales ---

pub unsafe fn acquire(uses: u32, data: *const u8, target: *mut Handle, expires: *mut u64) -> u32 {
    const INCOMING: u32 = 1;
    const OLD: u32 = 4;
    const NEW: u32 = 5;
    const TLS12: u32 = 0x800;
    const TLS13: u32 = 0x2000;
    const MANUAL: u32 = 8;
    const NO_NAME_CHECK: u32 = 4;
    const IGNORE_NAME: u32 = 0x1000;
    const CHECK_REVOCATION: u32 = 0x700;
    const ONLY_STORED: u32 = 0x2_0000;
    if target.is_null() {
        return status::INVALID_HANDLE;
    }
    if uses & INCOMING != 0 {
        return status::NO_CREDENTIALS;
    }
    if comun::random::hardware().is_none() {
        return status::INTERNAL_ERROR;
    }
    let mut options = Options {
        tls12: true,
        tls13: true,
        checks_certificate: true,
        ignored: 0,
        revocation: 0,
    };
    unsafe {
        if !data.is_null() {
            let number = |at: usize| data.add(at).cast::<u32>().read_unaligned();
            let flags = match number(0) {
                // `SCHANNEL_CRED`: the wanted protocols, or zero.
                OLD => {
                    let enabled = number(56);
                    if enabled != 0 {
                        options.tls12 = enabled & TLS12 != 0;
                        options.tls13 = enabled & TLS13 != 0;
                    }
                    number(72)
                }
                // `SCH_CREDENTIALS`: the unwanted ones.
                NEW => {
                    let parameters = data.add(64).cast::<*const u8>().read_unaligned();
                    if number(56) > 0 && !parameters.is_null() {
                        let disabled = parameters.add(16).cast::<u32>().read_unaligned();
                        options.tls12 = disabled & TLS12 == 0;
                        options.tls13 = disabled & TLS13 == 0;
                    }
                    number(52)
                }
                _ => return status::UNKNOWN_CREDENTIALS,
            };
            options.checks_certificate = flags & MANUAL == 0;
            options.revocation = flags & CHECK_REVOCATION;
            // The same options, with the numbers of `CertGetCertificateChain`.
            options.revocation = options.revocation << 20 | (flags & ONLY_STORED) << 14;
            if flags & NO_NAME_CHECK != 0 {
                options.ignored |= IGNORE_NAME;
            }
        }
        if !options.tls12 && !options.tls13 {
            return status::ALGORITHM_MISMATCH;
        }
        *target = Handle {
            low: Box::into_raw(Box::new(options)) as u64,
            high: CREDENTIAL,
        };
        if !expires.is_null() {
            *expires = i64::MAX as u64;
        }
    }
    status::OK
}

pub unsafe fn free_credential(handle: *mut Handle) -> u32 {
    unsafe {
        if options(handle).is_none() {
            return status::INVALID_HANDLE;
        }
        drop(Box::from_raw((*handle).low as *mut Options));
        (*handle).high = 0;
    }
    status::OK
}

pub unsafe fn free_context(handle: *mut Handle) -> u32 {
    unsafe {
        if channel(handle).is_none() {
            return status::INVALID_HANDLE;
        }
        drop(Box::from_raw((*handle).low as *mut Lock<Context>));
        (*handle).high = 0;
    }
    status::OK
}

// --- Presentarse ---

/// The names of `SEC_APPLICATION_PROTOCOLS`, each with its length in front.
unsafe fn protocols(buffer: &Buffer) -> Vec<Vec<u8>> {
    const HEADER: usize = 10;
    const ALPN: u32 = 2;
    let mut result = Vec::new();
    if (buffer.size as usize) < HEADER || buffer.data.is_null() {
        return result;
    }
    let data = unsafe { slice::from_raw_parts(buffer.data, buffer.size as usize) };
    if data[4..8] != ALPN.to_le_bytes() {
        return result;
    }
    let mut rest = &data[HEADER..];
    while let Some((&length, after)) = rest.split_first() {
        let Some((name, after)) = after.split_at_checked(length as usize) else {
            break;
        };
        result.push(name.to_vec());
        rest = after;
    }
    result
}

const HEADER_SIZE: usize = 5;

/// The size of the first TLS block, or how much is missing to know it or to have it whole.
fn record(data: &[u8]) -> Result<usize, usize> {
    if data.len() < HEADER_SIZE {
        return Err(HEADER_SIZE - data.len());
    }
    let size = HEADER_SIZE + u16::from_be_bytes([data[3], data[4]]) as usize;
    match size.checked_sub(data.len()) {
        None | Some(0) => Ok(size),
        Some(missing) => Err(missing),
    }
}

/// Which Windows error is that of the certificate.
fn certificate_error(problem: u32) -> u32 {
    match problem {
        0x800B_0101 => status::CERTIFICATE_EXPIRED,
        0x800B_010F => status::WRONG_PRINCIPAL,
        0x800B_0109 | 0x800B_010A => status::UNTRUSTED_ROOT,
        0x8009_2010 => status::REVOKED,
        _ => status::CERTIFICATE_UNKNOWN,
    }
}

fn error(channel: &Channel, error: &rustls::Error) -> u32 {
    use rustls::Error;
    match error {
        _ if channel.problem() != 0 => certificate_error(channel.problem()),
        Error::InvalidCertificate(_) => status::CERTIFICATE_UNKNOWN,
        Error::DecryptError => status::DECRYPT_FAILURE,
        Error::PeerIncompatible(_) => status::ALGORITHM_MISMATCH,
        Error::AlertReceived(_) => status::ILLEGAL_MESSAGE,
        _ => status::INVALID_TOKEN,
    }
}

/// Takes a step. The first time `old` is null and it is said who is being talked to.
pub unsafe fn initialize(
    credential: *const Handle,
    old: *mut Handle,
    name: &str,
    wanted: u32,
    input: *mut Buffers,
    new: *mut Handle,
    output: *mut Buffers,
    attributes: *mut u32,
    expires: *mut u64,
) -> u32 {
    const ALLOCATE: u32 = 0x100;
    const MANUAL: u32 = 0x8_0000;
    unsafe {
        let input = list(input);
        let mut first = None;
        if channel(old).is_none() {
            let Some(options) = options(credential) else {
                return status::INVALID_HANDLE;
            };
            let mut options = options.clone();
            options.checks_certificate &= wanted & MANUAL == 0;
            let offered = find(input, buffer::PROTOCOLS).map(|buffer| protocols(buffer));
            let made = Channel::new(&options, name, offered.unwrap_or_default());
            let Ok(channel) = made else {
                return status::TARGET_UNKNOWN;
            };
            let context = Context {
                channel,
                closing: false,
            };
            first = Some(Box::new(Lock::new(context)));
        }
        let mut context = match &first {
            Some(first) => first.lock(),
            None => channel(old).expect("se acaba de mirar").lock(),
        };
        let mut result = status::CONTINUE_NEEDED;
        if context.closing {
            context.channel.close();
            result = status::OK;
        } else if first.is_some() {
            if let Err(problem) = context.channel.advance(&[]) {
                return error(&context.channel, &problem);
            }
        } else {
            let Some(token) = find(input, buffer::TOKEN) else {
                return status::INVALID_TOKEN;
            };
            let data = match token.data.is_null() {
                true => &[][..],
                false => slice::from_raw_parts(token.data, token.size as usize),
            };
            let mut used = 0;
            let mut missing = 0;
            // Block by block: what comes after the handshake belongs to the program.
            while context.channel.state == State::Waiting && used < data.len() {
                match record(&data[used..]) {
                    Err(more) => {
                        missing = more;
                        break;
                    }
                    Ok(size) => {
                        let advanced = context.channel.advance(&data[used..used + size]);
                        used += size;
                        if let Err(problem) = advanced {
                            return error(&context.channel, &problem);
                        }
                    }
                }
            }
            if used == 0 && context.channel.state == State::Waiting {
                if let Some(empty) = find(input, buffer::EMPTY) {
                    (empty.kind, empty.size) = (buffer::MISSING, missing as u32);
                }
                return status::INCOMPLETE_MESSAGE;
            }
            let (left, start) = (data.len() - used, token.data.add(used));
            if let Some(extra) = find(input, buffer::EMPTY)
                && left > 0
            {
                *extra = Buffer {
                    size: left as u32,
                    kind: buffer::EXTRA,
                    data: start,
                };
            }
            match context.channel.state {
                State::Waiting => {}
                State::Ready => result = status::OK,
                State::Closed => return status::ILLEGAL_MESSAGE,
            }
        }
        // Whatever has to be sent, in the program's buffer or in a new one.
        let answer = core::mem::take(&mut context.channel.outgoing);
        drop(context);
        let output = list(output);
        // An empty one also works: Rust's `schannel` library asks for it like that.
        if find(output, buffer::TOKEN).is_none()
            && let Some(empty) = find(output, buffer::EMPTY)
        {
            empty.kind = buffer::TOKEN;
        }
        match find(output, buffer::TOKEN) {
            Some(token) if wanted & ALLOCATE != 0 => {
                token.size = answer.len() as u32;
                token.data = match answer.is_empty() {
                    true => ptr::null_mut(),
                    false => allocate(&answer),
                };
            }
            Some(token) => {
                if (token.size as usize) < answer.len() || token.data.is_null() {
                    token.size = answer.len() as u32;
                    return status::INSUFFICIENT_MEMORY;
                }
                token.size = answer.len() as u32;
                token.data.copy_from(answer.as_ptr(), answer.len());
            }
            None if answer.is_empty() => {}
            None => return status::INVALID_TOKEN,
        }
        if let Some(first) = first
            && !new.is_null()
        {
            *new = Handle {
                low: Box::into_raw(first) as u64,
                high: CONTEXT,
            };
        } else if !new.is_null() && !ptr::eq(new, old) {
            (*new).low = (*old).low;
            (*new).high = (*old).high;
        }
        if !attributes.is_null() {
            *attributes = wanted;
        }
        if !expires.is_null() {
            *expires = i64::MAX as u64;
        }
        result
    }
}

/// The only thing that can be asked for is to say goodbye, and the next call does it.
pub unsafe fn control(handle: *const Handle, input: *mut Buffers) -> u32 {
    const SHUTDOWN: u32 = 1;
    unsafe {
        let Some(context) = channel(handle) else {
            return status::INVALID_HANDLE;
        };
        let token = find(list(input), buffer::TOKEN).filter(|token| token.size >= 4);
        if token.is_some_and(|token| token.data.cast::<u32>().read_unaligned() == SHUTDOWN) {
            context.lock().closing = true;
        }
    }
    status::OK
}

// --- Hablar ---

/// Space before the data and after. With TLS 1.3 the one before is shorter, and after it there may
/// also be a key change.
const BEFORE: u32 = 13;
const AFTER: u32 = 64;
const LARGEST: u32 = 16384;

/// The three buffers go one after another, so they are filled in sequence.
pub unsafe fn encrypt(handle: *const Handle, message: *mut Buffers) -> u32 {
    unsafe {
        let Some(context) = channel(handle) else {
            return status::INVALID_HANDLE;
        };
        let buffers = list(message);
        let Some(data) = find(buffers, buffer::DATA).copied() else {
            return status::INVALID_TOKEN;
        };
        let mut context = context.lock();
        let plain = match data.data.is_null() {
            true => &[][..],
            false => slice::from_raw_parts(data.data, data.size as usize),
        };
        if context.channel.encrypt(plain).is_err() {
            return status::ENCRYPT_FAILURE;
        }
        let output = core::mem::take(&mut context.channel.outgoing);
        let mut rest = &output[..];
        for kind in [buffer::HEADER, buffer::DATA, buffer::TRAILER] {
            let Some(place) = find(buffers, kind) else {
                continue;
            };
            let (part, after) = rest.split_at(rest.len().min(place.size as usize));
            place.data.copy_from(part.as_ptr(), part.len());
            place.size = part.len() as u32;
            rest = after;
        }
        match rest.is_empty() {
            true => status::OK,
            false => status::BUFFER_TOO_SMALL,
        }
    }
}

/// Decrypts the first block in place, and says where what comes after it starts.
pub unsafe fn decrypt(handle: *const Handle, message: *mut Buffers) -> u32 {
    unsafe {
        let Some(context) = channel(handle) else {
            return status::INVALID_HANDLE;
        };
        let buffers = list(message);
        let Some(whole) = find(buffers, buffer::DATA).map(|whole| *whole) else {
            return status::INVALID_TOKEN;
        };
        let data = match whole.data.is_null() {
            true => &[][..],
            false => slice::from_raw_parts(whole.data, whole.size as usize),
        };
        let size = match record(data) {
            Ok(size) => size,
            Err(missing) => {
                if let Some(empty) = find(buffers, buffer::EMPTY) {
                    (empty.kind, empty.size) = (buffer::MISSING, missing as u32);
                }
                return status::INCOMPLETE_MESSAGE;
            }
        };
        let mut context = context.lock();
        let state = match context.channel.advance(&data[..size]) {
            Ok(state) => state,
            Err(problem) => return error(&context.channel, &problem),
        };
        let plain = core::mem::take(&mut context.channel.plain);
        drop(context);
        // It always takes up less than encrypted.
        let start = whole.data.add(HEADER_SIZE);
        let room = size - HEADER_SIZE;
        let count = plain.len().min(room);
        start.copy_from(plain.as_ptr(), count);
        let after = whole.data.add(size);
        let parts = [
            (buffer::HEADER, whole.data, HEADER_SIZE),
            (buffer::DATA, start, count),
            (buffer::TRAILER, start.add(count), room - count),
            (buffer::EXTRA, after, data.len() - size),
        ];
        let mut free: Vec<&mut Buffer> = buffers
            .iter_mut()
            .filter(|buffer| matches!(buffer.kind & buffer::MASK, buffer::DATA | buffer::EMPTY))
            .collect();
        // Whoever gives fewer buffers wants above all the data and what is left over.
        let few = free.len() < parts.len();
        let wanted = parts.iter().filter(|(kind, _, size)| match *kind {
            buffer::EXTRA => *size > 0,
            buffer::DATA => true,
            _ => !few,
        });
        for (place, &(kind, data, size)) in free.iter_mut().zip(wanted) {
            **place = Buffer {
                size: size as u32,
                kind,
                data,
            };
        }
        match state {
            State::Closed if count == 0 => status::CONTEXT_EXPIRED,
            _ => status::OK,
        }
    }
}

// --- Preguntar ---

/// `SecPkgContext_StreamSizes`.
#[repr(C)]
struct StreamSizes {
    header: u32,
    trailer: u32,
    largest: u32,
    buffers: u32,
    block: u32,
}

/// `SecPkgContext_ConnectionInfo`.
#[repr(C)]
struct ConnectionInfo {
    protocol: u32,
    cipher: u32,
    cipher_bits: u32,
    hash: u32,
    hash_bits: u32,
    exchange: u32,
    exchange_bits: u32,
}

/// `SecPkgContext_CipherInfo`.
#[repr(C)]
struct CipherInfo {
    version: u32,
    protocol: u32,
    suite: u32,
    base_suite: u32,
    suite_name: [u16; 64],
    cipher: [u16; 64],
    cipher_bits: u32,
    block: u32,
    hash: [u16; 64],
    hash_bits: u32,
    exchange: [u16; 64],
    exchange_minimum: u32,
    exchange_maximum: u32,
    certificate: [u16; 64],
    key_kind: u32,
}

fn fixed(text: &str) -> [u16; 64] {
    let mut result = [0; 64];
    for (target, unit) in result[..63].iter_mut().zip(text.encode_utf16()) {
        *target = unit;
    }
    result
}

fn protocol_number(is_tls13: bool) -> u32 {
    if is_tls13 { 0x304 } else { 0x303 }
}

/// The numbers of the algorithms, and their bits.
fn algorithms(suite: &str) -> ((u32, u32, &'static str), (u32, u32, &'static str)) {
    let cipher = match () {
        _ if suite.contains("AES_128") => (0x660E, 128, "AES"),
        _ if suite.contains("AES_256") => (0x6610, 256, "AES"),
        _ => (0, 256, "CHACHA20_POLY1305"),
    };
    let hash = match suite.ends_with("SHA384") {
        true => (0x800D, 384, "SHA384"),
        false => (0x800C, 256, "SHA256"),
    };
    (cipher, hash)
}

pub unsafe fn query(handle: *const Handle, attribute: u32, target: *mut u8, wide: bool) -> u32 {
    const SIZES: u32 = 0;
    const LIFESPAN: u32 = 2;
    const STREAM_SIZES: u32 = 4;
    const PACKAGE_INFO: u32 = 10;
    const NEGOTIATION_INFO: u32 = 12;
    const APPLICATION_PROTOCOL: u32 = 35;
    const REMOTE_CERTIFICATE: u32 = 0x53;
    const LOCAL_CERTIFICATE: u32 = 0x54;
    const ISSUERS: u32 = 0x59;
    const CONNECTION: u32 = 0x5A;
    const SESSION: u32 = 0x5D;
    const CIPHER: u32 = 0x64;
    const CHAIN: u32 = 0x67;
    unsafe {
        let Some(context) = channel(handle) else {
            return status::INVALID_HANDLE;
        };
        if target.is_null() {
            return status::INVALID_TOKEN;
        }
        let context = context.lock();
        let chosen = context.channel.chosen();
        match attribute {
            SIZES => {
                // The largest each handshake message can be, and nothing to sign.
                let sizes = [LARGEST + BEFORE + AFTER, 0, 16, BEFORE + AFTER];
                target.cast::<[u32; 4]>().write_unaligned(sizes);
            }
            LIFESPAN => target
                .cast::<[u64; 2]>()
                .write_unaligned([0, i64::MAX as u64]),
            STREAM_SIZES => target.cast::<StreamSizes>().write_unaligned(StreamSizes {
                header: BEFORE,
                trailer: AFTER,
                largest: LARGEST,
                buffers: 4,
                block: 16,
            }),
            PACKAGE_INFO | NEGOTIATION_INFO => {
                const COMPLETE: u32 = 0;
                let info = crate::package_info(&[crate::TLS_NAMES[0]], wide);
                target.cast::<*mut u8>().write_unaligned(info);
                if attribute == NEGOTIATION_INFO {
                    target.add(8).cast::<u32>().write_unaligned(COMPLETE);
                }
            }
            APPLICATION_PROTOCOL => {
                const ALPN: u32 = 2;
                const CHOSEN: u32 = 1;
                let protocol = chosen.and_then(|chosen| chosen.protocol);
                target.write_bytes(0, 264);
                if let Some(protocol) = protocol.filter(|protocol| protocol.len() < 256) {
                    target.cast::<[u32; 2]>().write_unaligned([CHOSEN, ALPN]);
                    *target.add(8) = protocol.len() as u8;
                    target.add(9).copy_from(protocol.as_ptr(), protocol.len());
                }
            }
            REMOTE_CERTIFICATE | CHAIN => {
                let chain = context.channel.certificates();
                let Some((store, server)) = trust::open(&chain) else {
                    return status::NO_CREDENTIALS;
                };
                // The certificate keeps alive the store, which carries the rest.
                trust::CertCloseStore(store, 0);
                target.cast::<u64>().write_unaligned(server);
            }
            LOCAL_CERTIFICATE => {
                target.cast::<u64>().write_unaligned(0);
                return status::NO_CREDENTIALS;
            }
            ISSUERS => target.cast::<[u64; 2]>().write_unaligned([0; 2]),
            SESSION => target.write_bytes(0, 40),
            CONNECTION | CIPHER => {
                const CLIENT_12: u32 = 0x800;
                const CLIENT_13: u32 = 0x2000;
                const ELLIPTIC: u32 = 0xAE06;
                let Some(chosen) = chosen else {
                    return status::INVALID_HANDLE;
                };
                let (cipher, hash) = algorithms(&chosen.name);
                if attribute == CONNECTION {
                    target
                        .cast::<ConnectionInfo>()
                        .write_unaligned(ConnectionInfo {
                            protocol: if chosen.is_tls13 {
                                CLIENT_13
                            } else {
                                CLIENT_12
                            },
                            cipher: cipher.0,
                            cipher_bits: cipher.1,
                            hash: hash.0,
                            hash_bits: hash.1,
                            exchange: ELLIPTIC,
                            exchange_bits: 255,
                        });
                    return status::OK;
                }
                target.cast::<CipherInfo>().write_unaligned(CipherInfo {
                    version: 1,
                    protocol: protocol_number(chosen.is_tls13),
                    suite: chosen.suite as u32,
                    base_suite: chosen.suite as u32,
                    suite_name: fixed(&chosen.name),
                    cipher: fixed(cipher.2),
                    cipher_bits: cipher.1,
                    block: 16,
                    hash: fixed(hash.2),
                    hash_bits: hash.1,
                    exchange: fixed("ECDH"),
                    exchange_minimum: 0,
                    exchange_maximum: 65536,
                    certificate: fixed(certificate_kind(&chosen.name)),
                    key_kind: 0,
                });
            }
            _ => return status::UNSUPPORTED,
        }
    }
    status::OK
}

fn certificate_kind(suite: &str) -> &'static str {
    match () {
        _ if suite.contains("ECDSA") => "ECDSA",
        _ if suite.contains("RSA") => "RSA",
        _ => "",
    }
}

/// The name of the server, which in the old ones may be preceded by whose it is.
pub fn server(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or(name);
    name.split(':').next().unwrap_or(name).into()
}
