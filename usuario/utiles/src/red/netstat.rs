//! `netstat`: the connections and the counters.

use crate::names::{V4, V6, reverse};
use ordenes::line::Line;
use ordenes::{Result, failure, network, say, words};
use std::collections::HashMap;
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::thread::sleep;
use std::time::Duration;

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetExtendedTcpTable(
        table: *mut u32,
        size: *mut u32,
        order: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
    fn GetExtendedUdpTable(
        table: *mut u32,
        size: *mut u32,
        order: i32,
        family: u32,
        class: u32,
        reserved: u32,
    ) -> u32;
    fn GetIpStatisticsEx(numbers: *mut u32, family: u32) -> u32;
    fn GetTcpStatisticsEx(numbers: *mut u32, family: u32) -> u32;
    fn GetUdpStatisticsEx(numbers: *mut u32, family: u32) -> u32;
    fn GetIcmpStatisticsEx(numbers: *mut [[u32; 258]; 2], family: u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(
        process: *mut c_void,
        flags: u32,
        name: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

const STATES: [&str; 13] = [
    "",
    "CLOSED",
    "LISTENING",
    "SYN_SENT",
    "SYN_RECEIVED",
    "ESTABLISHED",
    "FIN_WAIT_1",
    "FIN_WAIT_2",
    "CLOSE_WAIT",
    "CLOSING",
    "LAST_ACK",
    "TIME_WAIT",
    "DELETE_TCB",
];
const LISTENING: u32 = 2;
const ESTABLISHED: u32 = 5;

struct Connection {
    protocol: &'static str,
    long: bool,
    own: (IpAddr, u16),
    /// Those of UDP have none.
    other: Option<(IpAddr, u16)>,
    state: u32,
    process: u32,
}

type Get = unsafe extern "system" fn(*mut u32, *mut u32, i32, u32, u32, u32) -> u32;

fn rows<const N: usize>(get: Get, family: u16, class: u32) -> Vec<[u32; N]> {
    let mut table = vec![0_u32; 4096];
    for _ in 0..4 {
        let mut size = size_of_val(&table[..]) as u32;
        // SAFETY: the size is that of the table.
        match unsafe { get(table.as_mut_ptr(), &mut size, 1, family.into(), class, 0) } {
            0 => {
                let (all, _) = table[1..].as_chunks::<N>();
                return all.iter().take(table[0] as usize).copied().collect();
            }
            // It did not fit, and by then there may be more.
            122 => table.resize(size as usize / 4 + 256, 0),
            _ => break,
        }
    }
    Vec::new()
}

fn port(number: u32) -> u16 {
    (number as u16).swap_bytes()
}

fn short(number: u32) -> IpAddr {
    Ipv4Addr::from(number.to_le_bytes()).into()
}

fn long(numbers: &[u32]) -> IpAddr {
    let mut bytes = [0; 16];
    for (target, number) in bytes.chunks_mut(4).zip(numbers) {
        target.copy_from_slice(&number.to_le_bytes());
    }
    Ipv6Addr::from(bytes).into()
}

fn connections() -> Vec<Connection> {
    const TCP_WITH_PROCESS: u32 = 5;
    const UDP_WITH_PROCESS: u32 = 1;
    let mut all = Vec::new();
    // `MIB_TCPROW_OWNER_PID` and the others.
    all.extend(
        rows(GetExtendedTcpTable, V4, TCP_WITH_PROCESS)
            .iter()
            .map(|row: &[u32; 6]| Connection {
                protocol: "TCP",
                long: false,
                own: (short(row[1]), port(row[2])),
                other: Some((short(row[3]), port(row[4]))),
                state: row[0],
                process: row[5],
            }),
    );
    all.extend(
        rows(GetExtendedTcpTable, V6, TCP_WITH_PROCESS)
            .iter()
            .map(|row: &[u32; 14]| Connection {
                protocol: "TCP",
                long: true,
                own: (long(&row[..4]), port(row[5])),
                other: Some((long(&row[6..10]), port(row[11]))),
                state: row[12],
                process: row[13],
            }),
    );
    all.extend(
        rows(GetExtendedUdpTable, V4, UDP_WITH_PROCESS)
            .iter()
            .map(|row: &[u32; 3]| Connection {
                protocol: "UDP",
                long: false,
                own: (short(row[0]), port(row[1])),
                other: None,
                state: 0,
                process: row[2],
            }),
    );
    all.extend(
        rows(GetExtendedUdpTable, V6, UDP_WITH_PROCESS)
            .iter()
            .map(|row: &[u32; 7]| Connection {
                protocol: "UDP",
                long: true,
                own: (long(&row[..4]), port(row[5])),
                other: None,
                state: 0,
                process: row[6],
            }),
    );
    all
}

/// The names there are for the addresses, which are asked for once.
struct Names {
    numbers: bool,
    known: HashMap<IpAddr, Option<String>>,
}

impl Names {
    fn show(&mut self, (address, port): (IpAddr, u16)) -> String {
        if !self.numbers {
            let find = |address: IpAddr| match address {
                _ if address.is_unspecified() || address.is_loopback() => {
                    Some(words::variable("COMPUTERNAME")).filter(|name| !name.is_empty())
                }
                _ => reverse(address),
            };
            let name = self
                .known
                .entry(address)
                .or_insert_with_key(|&address| find(address));
            if let Some(name) = name {
                return format!("{name}:{port}");
            }
        }
        match address {
            IpAddr::V4(address) => format!("{address}:{port}"),
            IpAddr::V6(address) => format!("[{address}]:{port}"),
        }
    }
}

fn program(id: u32) -> Option<String> {
    const QUERY_LIMITED: u32 = 0x1000;
    let mut name = [0; 1024];
    let mut size = name.len() as u32;
    // SAFETY: the size is that of the buffer, and the process is closed.
    unsafe {
        let process = OpenProcess(QUERY_LIMITED, 0, id);
        if process.is_null() {
            return None;
        }
        let done = QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut size);
        CloseHandle(process);
        if done == 0 {
            return None;
        }
    }
    let path = String::from_utf16_lossy(&name[..size as usize]);
    path.rsplit('\\').next().map(str::to_owned)
}

fn show_connections(line: &Line, wanted: impl Fn(&Connection) -> bool, names: &mut Names) {
    let with_process = line.has("o");
    say!("");
    say!("Active Connections");
    say!("");
    let title = if with_process { "           PID" } else { "" };
    say!("  Proto  Local Address          Foreign Address        State{title}");
    for one in connections() {
        // Without `-a`, only the ones with someone at the other end.
        let is_open = one.other.is_some() && one.state != LISTENING;
        if !(line.has("a") || is_open) || !wanted(&one) {
            continue;
        }
        let own = names.show(one.own);
        let other = match one.other {
            Some(other) if other.1 == 0 => match other.0 {
                IpAddr::V4(address) => format!("{address}:0"),
                IpAddr::V6(address) => format!("[{address}]:0"),
            },
            Some(other) => names.show(other),
            None => "*:*".to_owned(),
        };
        let state = STATES.get(one.state as usize).copied().unwrap_or_default();
        let id = if with_process {
            one.process.to_string()
        } else {
            String::new()
        };
        let text = format!(
            "  {:<6} {own:<22} {other:<22} {state:<15} {id}",
            one.protocol
        );
        say!("{}", text.trim_end());
        if line.has("b") {
            match program(one.process) {
                Some(name) => say!(" [{name}]"),
                None => say!(" Can not obtain ownership information"),
            }
        }
    }
}

type Count = unsafe extern "system" fn(*mut u32, u32) -> u32;

fn show_numbers(protocol: Option<&str>) {
    /// A name for each number of the structure; the empty ones are not shown.
    type Numbers = (&'static str, u16, Count, &'static [&'static str]);
    const IP: &[&str] = &[
        "",
        "",
        "Packets Received",
        "Received Header Errors",
        "Received Address Errors",
        "Datagrams Forwarded",
        "Unknown Protocols Received",
        "Received Packets Discarded",
        "Received Packets Delivered",
        "Output Requests",
        "Routing Discards",
        "Discarded Output Packets",
        "Output Packet No Route",
        "",
        "Reassembly Required",
        "Reassembly Successful",
        "Reassembly Failures",
        "Datagrams Successfully Fragmented",
        "Datagrams Failing Fragmentation",
        "Fragments Created",
    ];
    const TCP: &[&str] = &[
        "",
        "",
        "",
        "",
        "Active Opens",
        "Passive Opens",
        "Failed Connection Attempts",
        "Reset Connections",
        "Current Connections",
        "Segments Received",
        "Segments Sent",
        "Segments Retransmitted",
    ];
    const UDP: &[&str] = &[
        "Datagrams Received",
        "No Ports",
        "Receive Errors",
        "Datagrams Sent",
    ];
    const ALL: [Numbers; 6] = [
        ("IPv4", V4, GetIpStatisticsEx, IP),
        ("IPv6", V6, GetIpStatisticsEx, IP),
        ("TCP", V4, GetTcpStatisticsEx, TCP),
        ("TCPv6", V6, GetTcpStatisticsEx, TCP),
        ("UDP", V4, GetUdpStatisticsEx, UDP),
        ("UDPv6", V6, GetUdpStatisticsEx, UDP),
    ];
    for (name, family, get, titles) in ALL {
        if name == "TCP" {
            show_messages(protocol);
        }
        let key = name.replace("IPv4", "IP").to_lowercase();
        if protocol.is_some_and(|protocol| protocol != key) {
            continue;
        }
        // The largest of the three has 23.
        let mut numbers = [0; 32];
        // SAFETY: there is room to spare.
        if unsafe { get(numbers.as_mut_ptr(), family.into()) } != 0 {
            continue;
        }
        let title = match name {
            "TCP" | "UDP" => format!("{name} Statistics for IPv4"),
            "TCPv6" | "UDPv6" => format!("{} Statistics for IPv6", &name[..3]),
            _ => format!("{name} Statistics"),
        };
        say!("");
        say!("{title}");
        say!("");
        for (title, number) in titles.iter().zip(numbers) {
            if !title.is_empty() {
                say!("  {title:<35} = {number}");
            }
        }
    }
}

/// The ICMP ones: how many of each type have been received and sent.
fn show_messages(protocol: Option<&str>) {
    /// A type and its name.
    type Kinds = &'static [(usize, &'static str)];
    const SHORT: Kinds = &[
        (3, "Destination Unreachable"),
        (11, "Time Exceeded"),
        (12, "Parameter Problems"),
        (4, "Source Quenches"),
        (5, "Redirects"),
        (0, "Echo Replies"),
        (8, "Echos"),
        (13, "Timestamps"),
        (14, "Timestamp Replies"),
        (17, "Address Masks"),
        (18, "Address Mask Replies"),
        (10, "Router Solicitations"),
        (9, "Router Advertisements"),
    ];
    const LONG: Kinds = &[
        (1, "Destination Unreachable"),
        (2, "Packet Too Big"),
        (3, "Time Exceeded"),
        (4, "Parameter Problems"),
        (128, "Echos"),
        (129, "Echo Replies"),
        (130, "MLD Queries"),
        (131, "MLD Reports"),
        (132, "MLD Dones"),
        (143, "MLDv2 Reports"),
        (133, "Router Solicitations"),
        (134, "Router Advertisements"),
        (135, "Neighbor Solicitations"),
        (136, "Neighbor Advertisements"),
        (137, "Redirects"),
        (138, "Router Renumberings"),
    ];
    let all: [(&str, u16, Kinds); 2] = [("ICMP", V4, SHORT), ("ICMPv6", V6, LONG)];
    for (name, family, kinds) in all {
        if protocol.is_some_and(|protocol| protocol != name.to_lowercase()) {
            continue;
        }
        let mut numbers = [[0; 258]; 2];
        // SAFETY: it is `MIB_ICMP_EX`.
        if unsafe { GetIcmpStatisticsEx(&mut numbers, family.into()) } != 0 {
            continue;
        }
        let [received, sent] = numbers;
        say!("");
        say!("{} Statistics", if family == V4 { "ICMPv4" } else { name });
        say!("");
        say!("                            Received    Sent");
        // First, how many there are and how many were wrong.
        let kinds = kinds.iter().map(|(kind, title)| (kind + 2, *title));
        for (at, title) in [(0, "Messages"), (1, "Errors")].into_iter().chain(kinds) {
            say!("  {title:<25} {:<11} {}", received[at], sent[at]);
        }
    }
}

fn show_card() -> Result {
    let card = network::card()?;
    say!("Interface Statistics");
    say!("");
    say!("                           Received            Sent");
    say!("");
    let traffic = card.traffic;
    say!(
        "Bytes             {:>17} {:>15}",
        traffic.received_bytes,
        traffic.sent_bytes
    );
    say!(
        "Packets           {:>17} {:>15}",
        traffic.received,
        traffic.sent
    );
    Ok(())
}

/// `-ano` is three switches.
fn apart(arguments: &[String]) -> Vec<String> {
    let mut all = Vec::new();
    for argument in arguments {
        let letters = argument.strip_prefix(['-', '/']);
        match letters.filter(|letters| letters.len() > 1) {
            Some(letters) => all.extend(letters.chars().map(|letter| format!("-{letter}"))),
            None => all.push(argument.clone()),
        }
    }
    all
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let known = [
        "a", "b", "e", "f", "n", "o", "p=", "q", "r", "s", "t", "x", "y",
    ];
    let bad = |_: &str| {
        ordenes::help::show("netstat");
        failure(1, "")
    };
    let line = Line::parse(&apart(arguments), &known, true, bad)?;
    let interval = match line.rest.first() {
        Some(text) => Some(
            text.parse::<u64>()
                .ok()
                .filter(|&time| time > 0)
                .ok_or_else(|| bad(""))?,
        ),
        None => None,
    };
    let protocol = line.value("p").map(str::to_lowercase);
    let names = [
        "ip", "ipv6", "icmp", "icmpv6", "tcp", "tcpv6", "udp", "udpv6",
    ];
    if protocol
        .as_deref()
        .is_some_and(|protocol| !names.contains(&protocol))
    {
        return Err(bad(""));
    }
    let wanted = |one: &Connection| {
        let name = one.protocol.to_lowercase() + if one.long { "v6" } else { "" };
        protocol.as_deref().is_none_or(|protocol| protocol == name)
            && (!line.has("q") || one.state <= ESTABLISHED)
    };
    let mut names = Names {
        numbers: line.has("n"),
        known: HashMap::new(),
    };
    loop {
        if line.has("r") {
            super::route::show(true, true, None);
        }
        if line.has("e") {
            show_card()?;
        }
        if line.has("s") {
            show_numbers(protocol.as_deref());
        }
        if !["r", "e", "s"].iter().any(|one| line.has(one)) {
            show_connections(&line, wanted, &mut names);
        }
        let Some(interval) = interval else {
            return Ok(0);
        };
        sleep(Duration::from_secs(interval));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_go_together() {
        assert_eq!(apart(&["-ano".into(), "5".into()]), ["-a", "-n", "-o", "5"]);
        assert_eq!(apart(&["-p".into(), "tcp".into()]), ["-p", "tcp"]);
    }
}
