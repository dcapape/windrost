//! The socket options (`setsockopt`, `ioctlsocket` and `WSAIoctl`). Those that change what is sent
//! or received go to the kernel; those that tune performance are only remembered, to give back what
//! was set.

use crate::events;
use crate::native;
use crate::overlapped::{self, Overlapped};
use crate::socket::{
    Address, Options, ProtocolInformation, change, closesocket, options, protocols, query, socket,
};
use crate::{AF_INET, AF_INET6, Result, check, code, error, finish};
use alloc::vec::Vec;
use comun::nt::{Endpoint, NetworkInformation, Status, network};
use core::net::Ipv4Addr;
use core::ptr;

/// The levels.
const SOCKET: i32 = 0xFFFF;
const TCP: i32 = 6;
const DATAGRAMS: i32 = 17;
const SHORT: i32 = 0;
const LONG: i32 = 41;

const SEND_TIMEOUT: i32 = 0x1005;
const RECEIVE_TIMEOUT: i32 = 0x1006;
const PENDING_ERROR: i32 = 0x1007;
const SOCKET_TYPE: i32 = 0x1008;
const IS_LISTENING: i32 = 2;
const LARGEST_MESSAGE: i32 = 0x2003;
const PROTOCOL_A: i32 = 0x2004;
const PROTOCOL_W: i32 = 0x2005;
const LINGER: i32 = 0x80;
const DO_NOT_LINGER: i32 = !0x80;
/// What is told to a socket that `AcceptEx` has received, or `ConnectEx` has connected.
const ACCEPTED: i32 = 0x700B;
const CONNECTED: i32 = 0x7010;

const JOIN: i32 = 12;
const LEAVE: i32 = 13;
const JOIN_SOURCE: i32 = 15;
const LEAVE_SOURCE: i32 = 16;
const JOIN_ANY: i32 = 41;
const LEAVE_ANY: i32 = 42;
/// What fits in a packet, which is requested with a different number in each version.
const SIZE_SHORT: i32 = 73;
const SIZE_LONG: i32 = 72;
const MOST_SEGMENT: i32 = 4;

/// An option that is remembered.
struct Known {
    level: i32,
    name: i32,
    /// Its value if it is not changed.
    default: u32,
    /// It is yes or no: one byte is enough.
    is_flag: bool,
    /// The kernel one, if it matters to it.
    native: u32,
    /// Which kinds of socket it is valid in.
    kinds: u8,
}

/// The kinds of socket, by the number they have.
const STREAMS: u8 = 1 << 1;
const MESSAGES: u8 = 1 << 2;
const WHOLES: u8 = 1 << 3;

const fn known(level: i32, name: i32, default: u32) -> Known {
    Known {
        level,
        name,
        default,
        is_flag: false,
        native: 0,
        kinds: match level {
            TCP => STREAMS,
            DATAGRAMS => MESSAGES,
            _ => STREAMS | MESSAGES | WHOLES,
        },
    }
}

const fn flag(level: i32, name: i32, default: u32) -> Known {
    Known {
        is_flag: true,
        ..known(level, name, default)
    }
}

const fn native(known: Known, native: u32) -> Known {
    Known { native, ..known }
}

const fn only(kinds: u8, known: Known) -> Known {
    Known { kinds, ..known }
}

const KNOWN: [Known; 58] = [
    flag(SOCKET, 1, 0),                                           // SO_DEBUG
    flag(SOCKET, 4, 0),                                           // SO_REUSEADDR
    only(STREAMS, flag(SOCKET, 8, 0)),                            // SO_KEEPALIVE
    flag(SOCKET, 0x10, 0),                                        // SO_DONTROUTE
    only(MESSAGES | WHOLES, flag(SOCKET, 0x20, 0)),               // SO_BROADCAST
    only(STREAMS, known(SOCKET, LINGER, 0)),                      // SO_LINGER
    only(STREAMS, flag(SOCKET, 0x100, 0)),                        // SO_OOBINLINE
    flag(SOCKET, !4, 0),                                          // SO_EXCLUSIVEADDRUSE
    known(SOCKET, 0x1001, 65536),                                 // SO_SNDBUF
    known(SOCKET, 0x1002, 65536),                                 // SO_RCVBUF
    only(STREAMS, flag(SOCKET, 0x3002, 0)),                       // SO_CONDITIONAL_ACCEPT
    flag(SOCKET, 0x3003, 0),                                      // SO_PAUSE_ACCEPT
    flag(SOCKET, 0x3005, 0),                                      // SO_RANDOMIZE_PORT
    flag(SOCKET, 0x3006, 0),                                      // SO_PORT_SCALABILITY
    flag(SOCKET, 0x3007, 0),                                      // SO_REUSE_UNICASTPORT
    flag(SOCKET, 0x3008, 0),                                      // SO_REUSE_MULTICASTPORT
    flag(TCP, 1, 0),                                              // TCP_NODELAY
    flag(TCP, 2, 0),                                              // TCP_EXPEDITED_1122
    known(TCP, 3, 7200),                                          // TCP_KEEPIDLE
    known(TCP, 5, 21),                                            // TCP_MAXRT
    flag(TCP, 6, 0),                                              // TCP_STDURG
    flag(TCP, 7, 0),                                              // TCP_NOURG
    flag(TCP, 10, 0),                                             // TCP_TIMESTAMPS
    flag(TCP, 15, 0),                                             // TCP_FASTOPEN
    known(TCP, 16, 10),                                           // TCP_KEEPCNT
    known(TCP, 17, 1),                                            // TCP_KEEPINTVL
    flag(TCP, 18, 0),                                             // TCP_FAIL_CONNECT_ON_ICMP_ERROR
    flag(DATAGRAMS, 1, 0),                                        // UDP_NOCHECKSUM
    only(WHOLES, native(flag(SHORT, 2, 0), network::OWN_HEADER)), // IP_HDRINCL
    known(SHORT, 3, 0),                                           // IP_TOS
    native(known(SHORT, 4, 128), network::HOPS),                  // IP_TTL
    only(MESSAGES | WHOLES, known(SHORT, 9, 0)),                  // IP_MULTICAST_IF
    only(
        MESSAGES | WHOLES,
        native(known(SHORT, 10, 1), network::GROUP_HOPS),
    ), // IP_MULTICAST_TTL
    only(
        MESSAGES | WHOLES,
        native(flag(SHORT, 11, 1), network::GROUP_RETURNS),
    ), // IP_MULTICAST_LOOP
    native(flag(SHORT, 14, 0), network::WHOLE),                   // IP_DONTFRAGMENT
    only(
        MESSAGES | WHOLES,
        native(flag(SHORT, 19, 0), network::TELLS_PLACE),
    ), // IP_PKTINFO
    only(
        MESSAGES | WHOLES,
        native(flag(SHORT, 21, 0), network::TELLS_HOPS),
    ), // IP_RECVTTL
    flag(SHORT, 22, 1),                                           // IP_RECEIVE_BROADCAST
    flag(SHORT, 24, 0),                                           // IP_RECVIF
    known(SHORT, 31, 0),                                          // IP_UNICAST_IF
    flag(SHORT, 40, 0),                                           // IP_RECVTOS
    flag(SHORT, 50, 0),                                           // IP_RECVECN
    known(SHORT, 71, 0),                                          // IP_MTU_DISCOVER
    known(SHORT, 76, 0),                                          // IP_USER_MTU
    native(known(LONG, 4, 128), network::HOPS),                   // IPV6_UNICAST_HOPS
    only(MESSAGES | WHOLES, known(LONG, 9, 0)),                   // IPV6_MULTICAST_IF
    only(
        MESSAGES | WHOLES,
        native(known(LONG, 10, 1), network::GROUP_HOPS),
    ), // IPV6_MULTICAST_HOPS
    only(
        MESSAGES | WHOLES,
        native(flag(LONG, 11, 1), network::GROUP_RETURNS),
    ), // IPV6_MULTICAST_LOOP
    native(flag(LONG, 14, 0), network::WHOLE),                    // IPV6_DONTFRAG
    only(
        MESSAGES | WHOLES,
        native(flag(LONG, 19, 0), network::TELLS_PLACE),
    ), // IPV6_PKTINFO
    only(
        MESSAGES | WHOLES,
        native(flag(LONG, 21, 0), network::TELLS_HOPS),
    ), // IPV6_HOPLIMIT
    known(LONG, 23, 20),                                          // IPV6_PROTECTION_LEVEL
    native(flag(LONG, 27, 1), network::ONLY_LONG),                // IPV6_V6ONLY
    known(LONG, 31, 0),                                           // IPV6_UNICAST_IF
    flag(LONG, 40, 0),                                            // IPV6_RECVTCLASS
    flag(LONG, 50, 0),                                            // IPV6_RECVECN
    known(LONG, 71, 0),                                           // IPV6_MTU_DISCOVER
    known(LONG, 76, 0),                                           // IPV6_USER_MTU
];

/// The value of each one in a socket.
pub type Values = [u32; KNOWN.len()];

pub const fn defaults() -> Values {
    let (mut values, mut at) = ([0; KNOWN.len()], 0);
    while at < KNOWN.len() {
        values[at] = KNOWN[at].default;
        at += 1;
    }
    values
}

/// The error of one that does not exist, which depends on the socket.
fn unknown(options: &Options, level: i32) -> i32 {
    match level {
        SOCKET | TCP if options.stream => error::NO_SUCH_OPTION,
        _ => error::INVALID,
    }
}

fn find(options: &Options, level: i32, name: i32) -> Result<usize> {
    let is_it = |known: &Known| known.level == level && known.name == name;
    let found = KNOWN.iter().position(is_it);
    let fits = |at: &usize| {
        KNOWN[*at].kinds & 1 << options.kind != 0 && (level != LONG || options.family == AF_INET6)
    };
    match found {
        Some(at) if fits(&at) => Ok(at),
        // In TCP ones, those of `SOL_SOCKET` that do not apply to them do not exist; in the others,
        // neither do those for TCP.
        Some(_) if level == SOCKET => Err(error::NO_SUCH_OPTION),
        _ => Err(unknown(options, level)),
    }
}

/// What the kernel is told.
fn tell(socket: u64, option: u32, value: u64) -> Result {
    // SAFETY: in these options it carries no pointers.
    check(unsafe { native::NtSetSocket(socket, option, value) })
}

/// Joins a group, or leaves it. `value` starts with its address.
unsafe fn change_group(socket: u64, family: i32, joins: bool, value: *const u8) -> Result {
    let size = if family == AF_INET6 { 16 } else { 4 };
    let mut group = Endpoint {
        family: family as u16,
        ..Endpoint::default()
    };
    let option = if joins { network::JOIN } else { network::LEAVE };
    // SAFETY: the caller guarantees it.
    unsafe {
        group.address[..size].copy_from_slice(core::slice::from_raw_parts(value, size));
        check(native::NtSetSocket(socket, option, &raw const group as u64))
    }
}

/// Those that change which groups are received from, each carrying its own data. Who sends it is
/// not checked.
unsafe fn set_group(socket: u64, level: i32, name: i32, value: *const u8, length: i32) -> Result {
    let (least, joins) = match (level, name) {
        (_, JOIN_ANY | LEAVE_ANY) => (8 + 16, name == JOIN_ANY),
        (SHORT, JOIN_SOURCE | LEAVE_SOURCE) => (12, name == JOIN_SOURCE),
        (SHORT, _) => (8, name == JOIN),
        _ => (20, name == JOIN),
    };
    if length < least {
        return Err(error::FAULT);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if name < JOIN_ANY {
            let family = if level == SHORT { AF_INET } else { AF_INET6 };
            return change_group(socket, family, joins, value);
        }
        // `GROUP_REQ`: the card and a whole address.
        let address = value.add(8);
        let family = address.cast::<u16>().read_unaligned() as i32;
        let start = match family {
            AF_INET => 4,
            AF_INET6 if length >= 8 + 28 => 8,
            _ => return Err(error::INVALID),
        };
        change_group(socket, family, joins, address.add(start))
    }
}

pub unsafe extern "system" fn setsockopt(
    socket: u64,
    level: i32,
    name: i32,
    value: *const u8,
    length: i32,
) -> i32 {
    finish((|| {
        let known = options(socket)?;
        if value.is_null() || length < 1 {
            return Err(error::FAULT);
        }
        // SAFETY: the caller guarantees it.
        let number = unsafe {
            let mut bytes = [0; 4];
            let count = length.min(4) as usize;
            bytes[..count].copy_from_slice(core::slice::from_raw_parts(value, count));
            u32::from_ne_bytes(bytes)
        };
        match (level, name) {
            (SHORT | LONG, JOIN | LEAVE | JOIN_ANY | LEAVE_ANY)
            | (SHORT, JOIN_SOURCE | LEAVE_SOURCE) => {
                // SAFETY: same as above.
                return unsafe { set_group(socket, level, name, value, length) };
            }
            (SOCKET, ACCEPTED | CONNECTED) => return Ok(()),
            (SOCKET, SEND_TIMEOUT | RECEIVE_TIMEOUT) => {
                if length < 4 {
                    return Err(error::FAULT);
                }
                return change(socket, |options| match name {
                    SEND_TIMEOUT => options.send_timeout = number,
                    _ => options.receive_timeout = number,
                });
            }
            (SOCKET, DO_NOT_LINGER) => {
                let at = find(&known, SOCKET, LINGER)?;
                return change(socket, |options| options.values[at] = (number == 0) as u32);
            }
            _ => {}
        }
        let at = find(&known, level, name)?;
        let option = &KNOWN[at];
        if !option.is_flag && length < 4 && !matches!(option.native, network::HOPS) {
            return Err(error::FAULT);
        }
        let mut number = if option.is_flag {
            (number != 0) as u32
        } else {
            number
        };
        // `IP_MTU_DISCOVER` and its sibling say the same in another way.
        const DISCOVER: i32 = 71;
        const DO: u32 = 1;
        const PROBE: u32 = 3;
        if name == DISCOVER && matches!(level, SHORT | LONG) {
            tell(socket, network::WHOLE, matches!(number, DO | PROBE) as u64)?;
        }
        match option.native {
            0 => {}
            network::HOPS | network::GROUP_HOPS => {
                if number > 255 && !(number == u32::MAX && level == LONG) {
                    return Err(error::INVALID);
                }
                // In IPv6, a -1 sets it back to the usual value.
                if number == u32::MAX && level == LONG {
                    number = option.default;
                }
                tell(socket, option.native, number as u64)?;
            }
            native => tell(socket, native, number as u64)?,
        }
        change(socket, |options| options.values[at] = number)
    })())
}

pub unsafe extern "system" fn getsockopt(
    socket: u64,
    level: i32,
    name: i32,
    value: *mut u8,
    length: *mut i32,
) -> i32 {
    /// What the headers of a TCP packet take up.
    const HEADERS: u32 = 40;
    finish((|| {
        let options = options(socket)?;
        // SAFETY: the caller guarantees it.
        let space = unsafe {
            if value.is_null() || length.is_null() {
                return Err(error::FAULT);
            }
            *length
        };
        let give = |data: &[u8]| {
            if (space as usize) < data.len() || space < 0 {
                return Err(error::FAULT);
            }
            // SAFETY: they fit, and the caller guarantees the rest.
            unsafe {
                value.copy_from_nonoverlapping(data.as_ptr(), data.len());
                *length = data.len() as i32;
            }
            Ok(())
        };
        // These are one byte, as in Windows.
        const NO_DELAY: i32 = 1;
        const ONLY_LONG: i32 = 27;
        const KEEP_ALIVE: i32 = 8;
        const WHOLE: i32 = 14;
        let is_byte = matches!((level, name), (SOCKET, KEEP_ALIVE) | (TCP, NO_DELAY))
            || (level, name) == (LONG, ONLY_LONG) && !options.stream;
        let mut is_flag = false;
        let number = match (level, name) {
            (SOCKET, SEND_TIMEOUT) => options.send_timeout,
            (SOCKET, RECEIVE_TIMEOUT) => options.receive_timeout,
            (SOCKET, IS_LISTENING) if !options.stream => return Err(error::NO_SUCH_OPTION),
            (SOCKET, IS_LISTENING) => {
                is_flag = true;
                options.listening as u32
            }
            (SOCKET, SOCKET_TYPE) => options.kind as u32,
            (SOCKET, LARGEST_MESSAGE) if options.stream => u32::MAX,
            (SOCKET, LARGEST_MESSAGE) if options.family == AF_INET => 65507,
            (SOCKET, LARGEST_MESSAGE) => 65527,
            (SOCKET, PENDING_ERROR) => match query(socket)?.error {
                0 => 0,
                error => code(Status(error)) as u32,
            },
            (SOCKET, DO_NOT_LINGER) => {
                is_flag = true;
                let at = find(&options, SOCKET, LINGER)?;
                (options.values[at] & 0xFFFF == 0) as u32
            }
            (SOCKET, PROTOCOL_W | PROTOCOL_A) => {
                let all = protocols(None);
                let is_it = |one: &&ProtocolInformation| {
                    (one.family, one.kind) == (options.family, options.kind)
                };
                let one = all.iter().find(is_it).ok_or(error::NO_SUCH_OPTION)?;
                return give(&one.bytes(name == PROTOCOL_W));
            }
            (SHORT, SIZE_SHORT) | (LONG, SIZE_LONG) => {
                let known = query(socket)?;
                if known.peer.ip().is_unspecified() {
                    return Err(error::NOT_CONNECTED);
                }
                known.largest
            }
            // TCP never lets its packets be fragmented.
            (SHORT | LONG, WHOLE) if options.stream => 1,
            (TCP, MOST_SEGMENT) if options.stream => query(socket)?.largest - HEADERS,
            _ => {
                let at = find(&options, level, name)?;
                is_flag = KNOWN[at].is_flag;
                options.values[at]
            }
        };
        match is_byte || is_flag && space < 4 {
            true => give(&[number as u8]),
            false => give(&number.to_ne_bytes()),
        }
    })())
}

const NON_BLOCKING: u32 = 0x8004_667E;
const AVAILABLE: u32 = 0x4004_667F;
const NO_URGENT: u32 = 0x4004_7307;

pub unsafe extern "system" fn ioctlsocket(socket: u64, command: i32, argument: *mut u32) -> i32 {
    finish(options(socket).and_then(|_| {
        // SAFETY: the caller guarantees it.
        let argument = unsafe { argument.as_mut() }.ok_or(error::FAULT)?;
        match command as u32 {
            NON_BLOCKING => return set_blocking(socket, *argument == 0),
            AVAILABLE => *argument = query(socket)?.available,
            // Urgent data goes with the rest.
            NO_URGENT => *argument = 1,
            _ => return Err(error::NOT_SUPPORTED),
        }
        Ok(())
    }))
}

fn set_blocking(socket: u64, blocking: bool) -> Result {
    // While it is being notified, it cannot go back to blocking.
    if blocking && events::is_watched(socket) {
        return Err(error::INVALID);
    }
    change(socket, |options| options.blocking = blocking)
}

/// The network configuration, if there is one already.
fn network() -> NetworkInformation {
    let mut information = NetworkInformation::default();
    // SAFETY: the pointers are valid during the call.
    unsafe { native::NtQueryNetwork(&mut information, &0) };
    information
}

fn short(address: [u8; 4]) -> Address {
    let mut endpoint = Endpoint {
        family: Endpoint::V4,
        ..Endpoint::default()
    };
    endpoint.address[..4].copy_from_slice(&address);
    Address::new(endpoint)
}

/// The addresses of this computer in a family, without the internal ones.
fn addresses(family: i32) -> Vec<Address> {
    let known = network();
    if family == AF_INET {
        let mut all = Vec::new();
        if known.address != [0; 4] {
            all.push(short(known.address));
        }
        return all;
    }
    let near = (known.long.local, network::CARD);
    let others = known.long.addresses.iter();
    let all = others.map(|one| (one.address, 0)).chain([near]);
    all.filter(|one| one.0 != [0; 16])
        .map(|(address, scope)| {
            Address::new(Endpoint {
                address,
                scope,
                port: 0,
                family: Endpoint::V6,
            })
        })
        .collect()
}

/// `SOCKET_ADDRESS_LIST`, which carries inside what it points to.
fn list(all: &[Address], target: u64) -> Vec<u8> {
    const EACH: usize = 16;
    let start = 8 + all.len() * EACH;
    let mut data = (all.len() as u64).to_le_bytes().to_vec();
    let mut at = start;
    for address in all {
        data.extend((target + at as u64).to_le_bytes());
        data.extend((address.size() as u64).to_le_bytes());
        at += address.size() as usize;
    }
    for address in all {
        data.extend(address.bytes());
    }
    data
}

/// `INTERFACE_INFO` of each card: its options, its address, the broadcast one and the mask.
fn interfaces() -> Vec<u8> {
    const UP: u32 = 1;
    const HAS_BROADCAST: u32 = 2;
    const LOOPBACK: u32 = 4;
    const MULTICAST: u32 = 0x10;
    /// Where any address fits.
    const ROOM: usize = 24;
    let known = network();
    let card = UP | HAS_BROADCAST | MULTICAST;
    let own = Ipv4Addr::LOCALHOST.octets();
    let mut all = alloc::vec![(card, known.address, known.mask)];
    all.retain(|one| one.1 != [0; 4]);
    all.push((UP | LOOPBACK | MULTICAST, own, [255, 0, 0, 0]));
    let mut data = Vec::new();
    for (flags, address, mask) in all {
        data.extend(flags.to_le_bytes());
        for one in [address, [255; 4], mask] {
            let end = data.len() + ROOM;
            data.extend(short(one).bytes());
            data.resize(end, 0);
        }
    }
    data
}

/// Which address would be used to talk to another.
fn source_for(to: Endpoint) -> Result<Address> {
    const DATAGRAM: i32 = 2;
    let one = socket(to.family as i32, DATAGRAM, 0);
    let to = Endpoint { port: 9, ..to };
    // SAFETY: the pointers are valid during the call.
    let result = check(unsafe { native::NtConnectSocket(one, &to, ptr::null()) });
    let found = result.and_then(|()| query(one));
    closesocket(one);
    let local = Endpoint {
        port: 0,
        ..found?.local
    };
    Ok(Address::new(local))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAIoctl(
    socket: u64,
    code: u32,
    input: *const u8,
    input_size: u32,
    output: *mut u8,
    output_size: u32,
    written: *mut u32,
    operation: *mut Overlapped,
    _routine: u64,
) -> i32 {
    /// Requests the kernel socket underneath the layers added to it, for various purposes.
    const BASE: [u32; 4] = [0x4800_0022, 0x4800_001B, 0x4800_001C, 0x4800_001D];
    /// Requests a function that no DLL exports, by its identifier.
    const EXTENSION_FUNCTION: u32 = 0xC800_0006;
    /// How often to ask whether the other side is still there. As in `setsockopt`, here it changes
    /// nothing.
    const KEEP_ALIVE: u32 = 0x9800_0004;
    const FAST_INSIDE: u32 = 0x9800_0010;
    const RECEIVE_ALL: u32 = 0x9800_0001;
    const NOBODY_FAILS: u32 = 0x9800_000C;
    const FAR_FAILS: u32 = 0x9800_000F;
    const OWN_ADDRESSES: u32 = 0x4800_0016;
    const SORT_ADDRESSES: u32 = 0xC800_0019;
    const SOURCE_FOR: u32 = 0xC800_0014;
    const INTERFACES: u32 = 0x4004_747F;
    const ADDRESSES_CHANGE: u32 = 0x2800_0017;
    const ROUTES_CHANGE: u32 = 0x8800_0015;
    const BROADCAST: u32 = 0x4800_0005;
    finish(options(socket).and_then(|own| {
        let number = || match input_size {
            // SAFETY: the caller guarantees it.
            4.. if !input.is_null() => Ok(unsafe { input.cast::<u32>().read_unaligned() }),
            // What is yes or no also works with one byte.
            1.. if !input.is_null() => Ok(unsafe { *input } as u32),
            _ => Err(error::FAULT),
        };
        let mut answer = Vec::new();
        match code {
            _ if BASE.contains(&code) => answer.extend(socket.to_le_bytes()),
            EXTENSION_FUNCTION if input.is_null() || input_size < 16 => {
                return Err(error::FAULT);
            }
            EXTENSION_FUNCTION => {
                // SAFETY: the caller guarantees it.
                let id = unsafe { input.cast::<[u32; 4]>().read_unaligned() };
                let found = overlapped::extension(id).ok_or(error::INVALID)?;
                answer.extend(found.to_le_bytes());
            }
            KEEP_ALIVE | FAST_INSIDE => {}
            NON_BLOCKING => set_blocking(socket, number()? == 0)?,
            AVAILABLE => answer.extend(query(socket)?.available.to_le_bytes()),
            NO_URGENT => answer.push(1),
            RECEIVE_ALL => {
                // It must be that of a specific address.
                if query(socket)?.local.ip().is_unspecified() {
                    return Err(error::INVALID);
                }
                tell(socket, network::WATCH, number()? as u64)?;
            }
            NOBODY_FAILS => tell(socket, network::NOBODY_FAILS, number()? as u64)?,
            FAR_FAILS => tell(socket, network::FAR_FAILS, number()? as u64)?,
            OWN_ADDRESSES => answer = list(&addresses(own.family), output as u64),
            SORT_ADDRESSES if !input.is_null() => {
                // SAFETY: the caller guarantees it.
                let given = unsafe { core::slice::from_raw_parts(input, input_size as usize) };
                answer.extend_from_slice(given);
            }
            SOURCE_FOR => {
                // SAFETY: the caller guarantees it.
                let to = unsafe { Address::read(input.cast(), input_size as i32)? };
                answer.extend(source_for(to)?.bytes());
            }
            INTERFACES if own.family == AF_INET => answer = interfaces(),
            BROADCAST => answer.extend(short([255; 4]).bytes()),
            // The address does not change while there is a network.
            ADDRESSES_CHANGE | ROUTES_CHANGE if !own.blocking => return Err(error::WOULD_BLOCK),
            _ => return Err(error::NOT_SUPPORTED),
        }
        let size = answer.len() as u32;
        // SAFETY: the caller guarantees it.
        unsafe {
            if size > output_size || size > 0 && output.is_null() {
                if !written.is_null() {
                    *written = size;
                }
                return Err(error::FAULT);
            }
            output.copy_from_nonoverlapping(answer.as_ptr(), answer.len());
            if !written.is_null() {
                *written = size;
            } else if operation.is_null() {
                return Err(error::FAULT);
            }
            if !operation.is_null() {
                overlapped::announce(socket, operation, size, Status::SUCCESS);
            }
        }
        Ok(())
    }))
}
