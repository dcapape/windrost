//! Asking the time over the network with SNTP (RFC 4330): one packet goes and another comes.

use ordenes::Result;
use std::net::{ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

const PORT: u16 = 123;
const SIZE: usize = 48;
/// Version 4, from a client.
const REQUEST: u8 = 4 << 3 | 3;
const UNITS_PER_SECOND: i64 = 10_000_000;
/// Between 1601, where Windows starts counting, and 1900.
const START: i64 = 9_435_484_800;

/// A date of the packet, in units since 1601. They are seconds since 1900 and their fraction, and
/// in 2036 they start again from zero.
fn to_units(field: &[u8]) -> i64 {
    let value = u64::from_be_bytes(field.try_into().expect("it is eight bytes"));
    let mut seconds = (value >> 32) as i64;
    if seconds < 1 << 31 {
        seconds += 1 << 32;
    }
    let fraction = (value & u64::from(u32::MAX)) as i64;
    (START + seconds) * UNITS_PER_SECOND + ((fraction * UNITS_PER_SECOND) >> 32)
}

/// How much has to be added to the clock. `sent` is when the question went out and `elapsed` how
/// long the answer took. `None` if it is not the answer to that question, or the server does not
/// know what time it is.
fn offset(answer: &[u8], mark: [u8; 8], sent: i64, elapsed: i64) -> Option<i64> {
    const SERVER: u8 = 4;
    const NOT_SET: u8 = 3;
    let answer: &[u8; SIZE] = answer.get(..SIZE)?.try_into().ok()?;
    let is_right = answer[0] & 7 == SERVER
        && answer[0] >> 6 != NOT_SET
        && (1..=15).contains(&answer[1])
        && answer[24..32] == mark
        && answer[40..48] != [0; 8];
    if !is_right {
        return None;
    }
    let (received, returned) = (to_units(&answer[32..40]), to_units(&answer[40..48]));
    // The same time to go as to come back.
    Some(((received - sent) + (returned - (sent + elapsed))) / 2)
}

/// Asks a server, which may carry its port after a colon. `now` is the clock.
pub fn ask(server: &str, now: impl Fn() -> i64) -> Result<i64> {
    const ATTEMPTS: usize = 2;
    const PATIENCE: Duration = Duration::from_secs(2);
    let found = match server.rsplit_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() && !name.contains(':') => {
            server.to_socket_addrs()
        }
        _ => (server, PORT).to_socket_addrs(),
    };
    let addresses: Vec<_> = found
        .map_err(|error| format!("No se encuentra {server}: {error}"))?
        .collect();
    for address in addresses.iter().cycle().take(addresses.len() * ATTEMPTS) {
        let any = match address.is_ipv4() {
            true => "0.0.0.0:0",
            false => "[::]:0",
        };
        let Ok(socket) = UdpSocket::bind(any) else {
            continue;
        };
        // It says nothing about this machine, and an answer that does not repeat it is not good.
        let mark = rand();
        let mut request = [0; SIZE];
        request[0] = REQUEST;
        request[40..].copy_from_slice(&mark);
        let is_sent =
            socket.connect(address).is_ok() && socket.set_read_timeout(Some(PATIENCE)).is_ok();
        let (sent, start) = (now(), Instant::now());
        if !is_sent || socket.send(&request).is_err() {
            continue;
        }
        let mut answer = [0; 512];
        let Ok(size) = socket.recv(&mut answer) else {
            continue;
        };
        let elapsed = start.elapsed().as_nanos() as i64 / 100;
        if let Some(offset) = offset(&answer[..size], mark, sent, elapsed) {
            return Ok(offset);
        }
    }
    Err(format!("{server} no ha contestado qué hora es.").into())
}

/// Eight bytes that cannot be guessed: those with which `HashMap` protects itself.
fn rand() -> [u8; 8] {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(0).to_ne_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARK: [u8; 8] = *b"recuerda";
    /// 1 January 2027, in seconds since 1900.
    const NEW_YEAR: u64 = 4_007_750_400;
    const NEW_YEAR_UNITS: i64 = (START + NEW_YEAR as i64) * UNITS_PER_SECOND;

    fn answer(received: u64, returned: u64) -> [u8; SIZE] {
        let mut answer = [0; SIZE];
        (answer[0], answer[1]) = (4 << 3 | 4, 2);
        answer[24..32].copy_from_slice(&MARK);
        answer[32..40].copy_from_slice(&received.to_be_bytes());
        answer[40..].copy_from_slice(&returned.to_be_bytes());
        answer
    }

    #[test]
    fn dates() {
        let units = to_units(&(NEW_YEAR << 32 | 1 << 31).to_be_bytes());
        assert_eq!(units, NEW_YEAR_UNITS + UNITS_PER_SECOND / 2);
        // After the turn of 2036.
        assert_eq!(to_units(&[0; 8]), (START + (1 << 32)) * UNITS_PER_SECOND);
    }

    #[test]
    fn offsets() {
        // The clock is ten seconds behind, and the answer takes two: one to go and one to return.
        let sent = NEW_YEAR_UNITS;
        let there = (NEW_YEAR + 11) << 32;
        let found = offset(&answer(there, there), MARK, sent, 2 * UNITS_PER_SECOND);
        assert_eq!(found, Some(10 * UNITS_PER_SECOND));
    }

    #[test]
    fn wrong_answers() {
        let right = answer(NEW_YEAR << 32, NEW_YEAR << 32);
        let check = |change: fn(&mut [u8; SIZE])| {
            let mut answer = right;
            change(&mut answer);
            offset(&answer, MARK, 0, 0)
        };
        assert!(check(|_| {}).is_some());
        assert_eq!(check(|answer| answer[24] ^= 1), None); // to another question
        assert_eq!(check(|answer| answer[1] = 0), None); // "do not ask me any more"
        assert_eq!(check(|answer| answer[0] |= 0xC0), None); // it does not know the time
        assert_eq!(check(|answer| answer[0] = REQUEST), None);
        assert_eq!(offset(&right[..20], MARK, 0, 0), None);
    }
}
