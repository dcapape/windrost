//! The TCP connections and the UDP ports in use, with `iphlpapi.dll`, which is the same on windrost and
//! on Windows.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

type Table = unsafe extern "system" fn(*mut u32, *mut u32, i32, u32, u32, u32) -> u32;

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetExtendedTcpTable(
        table: *mut u32,
        size: *mut u32,
        sorted: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
    fn GetExtendedUdpTable(
        table: *mut u32,
        size: *mut u32,
        sorted: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
}

const V4: u32 = 2;
const V6: u32 = 23;

/// Of `MIB_TCP_STATE`.
pub const LISTENING: u32 = 2;

#[derive(Clone, Copy)]
pub struct Connection {
    /// Zero if the program has already closed it.
    pub process: u32,
    pub is_tcp: bool,
    /// The one from `MIB_TCP_STATE`. UDP only waits.
    pub state: u32,
    pub local: SocketAddr,
    /// None if it is waiting for anyone.
    pub peer: Option<SocketAddr>,
}

/// The rows of a table, which are of numbers, of `width` each one.
fn rows(ask: Table, family: u32, class: u32, width: usize) -> Vec<Vec<u32>> {
    const TOO_SMALL: u32 = 122;
    const ATTEMPTS: usize = 5;
    let mut size = 1 << 14;
    for _ in 0..ATTEMPTS {
        let mut table = vec![0_u32; size as usize / 4 + 256];
        size = (table.len() * 4) as u32;
        // SAFETY: the size is that of the table.
        match unsafe { ask(table.as_mut_ptr(), &mut size, 0, family, class, 0) } {
            0 => {
                let rows = table[1..].chunks_exact(width).take(table[0] as usize);
                return rows.map(<[u32]>::to_vec).collect();
            }
            // There may be more of them between one and the next.
            TOO_SMALL => {}
            _ => break,
        }
    }
    Vec::new()
}

/// The ports go in network order, in the lower half.
fn port(number: u32) -> u16 {
    (number as u16).swap_bytes()
}

fn short(address: u32) -> IpAddr {
    Ipv4Addr::from(address.to_ne_bytes()).into()
}

fn long(address: &[u32]) -> IpAddr {
    let mut bytes = [0; 16];
    for (place, part) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(address) {
        *place = part.to_ne_bytes();
    }
    Ipv6Addr::from(bytes).into()
}

pub fn all() -> Vec<Connection> {
    const TCP_WITH_OWNER: u32 = 5;
    const UDP_WITH_OWNER: u32 = 1;
    let tcp = |state, local, peer, process| Connection {
        process,
        is_tcp: true,
        state,
        local,
        peer: (state != LISTENING).then_some(peer),
    };
    let udp = |local, process| Connection {
        process,
        is_tcp: false,
        state: LISTENING,
        local,
        peer: None,
    };
    let mut all = Vec::new();
    // `MIB_TCPROW_OWNER_PID` and the other three.
    for row in rows(GetExtendedTcpTable, V4, TCP_WITH_OWNER, 6) {
        let end = |at: usize| SocketAddr::new(short(row[at]), port(row[at + 1]));
        all.push(tcp(row[0], end(1), end(3), row[5]));
    }
    for row in rows(GetExtendedTcpTable, V6, TCP_WITH_OWNER, 14) {
        // The address, its card and the port.
        let end = |at: usize| SocketAddr::new(long(&row[at..at + 4]), port(row[at + 5]));
        all.push(tcp(row[12], end(0), end(6), row[13]));
    }
    for row in rows(GetExtendedUdpTable, V4, UDP_WITH_OWNER, 3) {
        all.push(udp(SocketAddr::new(short(row[0]), port(row[1])), row[2]));
    }
    for row in rows(GetExtendedUdpTable, V6, UDP_WITH_OWNER, 7) {
        all.push(udp(SocketAddr::new(long(&row[..4]), port(row[5])), row[6]));
    }
    all
}
