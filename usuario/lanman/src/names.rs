//! Where a computer is. Those of a home network do not always have a name in the DNS: if it is not
//! there, all of them are asked, as NetBIOS does (RFC 1002).

use crate::native::computer_name;
use std::io;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::time::Duration;

/// The kind of name of those that share files.
const FILE_SERVER: u8 = 0x20;
const NUMBER: [u8; 2] = *b"wr";

/// The question of who has a name, for all of them.
fn question(name: &str) -> Option<Vec<u8>> {
    const LENGTH: usize = 15;
    if name.is_empty() || name.len() > LENGTH || !name.is_ascii() || name.contains('.') {
        return None;
    }
    let mut own = [b' '; LENGTH + 1];
    own[..name.len()].copy_from_slice(name.to_ascii_uppercase().as_bytes());
    own[LENGTH] = FILE_SERVER;
    // The number, that everyone is asked and that there is one question.
    let mut data = [&NUMBER[..], &[0x01, 0x10, 0, 1, 0, 0, 0, 0, 0, 0]].concat();
    data.push(2 * own.len() as u8);
    // Each half of a byte is a letter from the `A` on.
    data.extend(
        own.iter()
            .flat_map(|byte| [b'A' + (byte >> 4), b'A' + (byte & 15)]),
    );
    // Of the kind `NB` of the Internet.
    data.extend([0, 0, 0x20, 0, 1]);
    Some(data)
}

/// The first address of an answer.
fn answer(data: &[u8]) -> Option<Ipv4Addr> {
    const HEADER: usize = 12;
    const IS_ANSWER: u8 = 0x80;
    const ERROR: u8 = 15;
    if data.get(..2)? != NUMBER || data.get(2)? & IS_ANSWER == 0 || data.get(3)? & ERROR != 0 {
        return None;
    }
    // The name, the kind, the class, how long it is good for, the size and the options.
    let name = HEADER + *data.get(HEADER)? as usize + 2;
    let [a, b, c, d] = *data.get(name + 12..)?.first_chunk()?;
    Some(Ipv4Addr::new(a, b, c, d))
}

fn ask_everyone(name: &str) -> Option<Ipv4Addr> {
    const PORT: u16 = 137;
    const TRIES: usize = 3;
    let question = question(name)?;
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.set_broadcast(true).ok()?;
    socket
        .set_read_timeout(Some(Duration::from_millis(400)))
        .ok()?;
    (0..TRIES).find_map(|_| {
        socket
            .send_to(&question, (Ipv4Addr::BROADCAST, PORT))
            .ok()?;
        let mut data = [0; 1024];
        let (size, _) = socket.recv_from(&mut data).ok()?;
        answer(&data[..size])
    })
}

/// Whether it is this same computer.
fn is_own(name: &str) -> bool {
    [".", "localhost", &computer_name()]
        .iter()
        .any(|own| own.eq_ignore_ascii_case(name))
}

/// The address with its port, as `smb2` wants it.
pub async fn address(name: &str, port: u16) -> io::Result<String> {
    if is_own(name) {
        return Ok(format!("{}:{port}", Ipv4Addr::LOCALHOST));
    }
    // An IPv6 one in a path has dashes: `fe80--1.ipv6-literal.net`.
    let long = name.to_lowercase();
    if let Some(long) = long.strip_suffix(".ipv6-literal.net") {
        let long = long.replace('-', ":");
        let long = long.split('s').next().unwrap_or_default();
        return Ok(format!("[{long}]:{port}"));
    }
    if name.parse::<IpAddr>().is_ok() {
        return Ok(format!("{name}:{port}"));
    }
    let is_known = match tokio::net::lookup_host((name, port)).await {
        Ok(mut found) => found.next().is_some(),
        Err(_) => false,
    };
    if !is_known {
        let own = name.to_owned();
        let found = tokio::task::spawn_blocking(move || ask_everyone(&own)).await;
        if let Ok(Some(address)) = found {
            return Ok(format!("{address}:{port}"));
        }
    }
    // If it is not there either, that is what whoever connects will say.
    Ok(format!("{name}:{port}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_a_name() {
        let question = question("nas").unwrap();
        assert_eq!(question.len(), 50);
        // The example of RFC 1001: two letters for each byte, and the name filled with spaces.
        assert_eq!(&question[12..21], b"\x20EOEBFDCA");
        assert_eq!(&question[43..], b"CA\0\0\x20\0\x01");
        assert!(super::question("a-name-that-is-too-long").is_none());
        assert!(super::question("nas.home").is_none());
    }

    #[test]
    fn understands_the_answer() {
        let name = &question("nas").unwrap()[12..46];
        let start = [b'w', b'r', 0x85, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        let rest = [0, 0x20, 0, 1, 0, 0, 0, 60, 0, 6, 0, 0, 192, 168, 1, 7];
        let whole = [&start[..], name, &rest].concat();
        assert_eq!(answer(&whole), Some(Ipv4Addr::new(192, 168, 1, 7)));
        assert_eq!(answer(&whole[..whole.len() - 1]), None);
        let mut refused = whole.clone();
        refused[3] = 3;
        assert_eq!(answer(&refused), None);
    }
}
