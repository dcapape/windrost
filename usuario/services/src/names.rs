//! Asking the DNS servers for confined programs, which may not reach them: those servers are usually
//! in the local network, and what they can talk to is perhaps only the Internet. In Windows it is the
//! `Dnscache` service that asks, for everyone.

use crate::{ACCESS_DENIED, Give, INVALID_PARAMETER, NOT_SUPPORTED, Serve, native, reply};
use comun::access;
use ordenes::line::function;
use ordenes::manager::{Answer, Parts, Reader};
use std::ffi::c_void;
use std::mem::transmute;

/// Whether what it asks is a single question for names, as `ws2_32.dll` writes them. Nothing else can
/// be sent from here.
fn is_question(message: &[u8]) -> bool {
    /// Besides its number: a usual question, only one, and nothing more.
    const HEADER: [u8; 10] = [1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    const INTERNET: [u8; 2] = [0, 1];
    if message.get(2..12) != Some(&HEADER[..]) {
        return false;
    }
    let mut at = 12;
    while let Some(&length @ 1..=63) = message.get(at) {
        at += 1 + usize::from(length);
    }
    // The name ends in a zero, and its type and its class follow.
    message.get(at) == Some(&0)
        && at - 12 <= 254
        && message.len() == at + 5
        && message.ends_with(&INTERNET)
}

/// The number of the error of Winsock, or zero, and the whole answer.
fn ask(process: usize, question: &[u8]) -> Answer<Parts> {
    type Converse = unsafe extern "system" fn(*const u8, usize, *mut u8, usize, *mut usize) -> i32;
    /// The most that fits in an answer, whose size goes in 16 bits.
    const LONGEST: usize = 0xFFFF;
    let capabilities = [
        access::INTERNET,
        access::INTERNET_SERVER,
        access::PRIVATE_NETWORK,
    ];
    if !native::has_any(process, &capabilities) {
        return Err(ACCESS_DENIED);
    }
    if !is_question(question) {
        return Err(INVALID_PARAMETER);
    }
    let converse = function(c"ws2_32.dll", c"MiosConverse").ok_or(NOT_SUPPORTED)?;
    // SAFETY: it is of that type.
    let converse = unsafe { transmute::<*const c_void, Converse>(converse) };
    let mut answer = vec![0; LONGEST];
    let mut size = 0;
    // SAFETY: what there is and what fits are stated.
    let error = unsafe {
        let (data, length) = (question.as_ptr(), question.len());
        converse(data, length, answer.as_mut_ptr(), LONGEST, &mut size)
    };
    Ok(Parts::default()
        .number(error as u32)
        .put(&answer[..size.min(LONGEST)]))
}

/// What `kernel32.dll` calls with each request, each one in its own thread.
unsafe extern "system" fn attend(
    process: usize,
    _level: u32,
    _path: *const u16,
    request: *const u8,
    size: usize,
    give: Give,
    target: *mut c_void,
) -> u32 {
    // SAFETY: it is what `kernel32.dll` gives, and it lasts until this returns.
    unsafe {
        let mut request = Reader(std::slice::from_raw_parts(request, size));
        let answer = request.take().and_then(|question| ask(process, question));
        reply(answer, give, target)
    }
}

pub fn serve() {
    let Some(start) = function(c"kernel32.dll", c"MiosServeNames") else {
        return;
    };
    // SAFETY: it is of that type. It only returns if this is not the one that the kernel has opened.
    unsafe { transmute::<*const c_void, extern "system" fn(Serve)>(start)(attend) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_questions() {
        let good = b"\x12\x34\x01\0\0\x01\0\0\0\0\0\0\x04rust\x03org\0\0\x01\0\x01";
        assert!(is_question(good));
        assert!(!is_question(&good[..good.len() - 1]));
        assert!(!is_question(&[&good[..], b"more"].concat()));
        let mut update = *good;
        update[2] = 0x28;
        assert!(!is_question(&update));
        let mut jump = *good;
        jump[12] = 0xC0;
        assert!(!is_question(&jump));
        assert!(!is_question(b""));
    }
}
