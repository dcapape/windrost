//! What was left to answer: statistics of each protocol, which program a connection belongs to,
//! addresses in writing and the changes that only the system can make.

use crate::routes::Forward;
use crate::{
    AF_INET, AF_INET6, Endpoint, NO_WAIT, NtQueryNetworkCounters, cards, connections, error,
    give_table, neighbors, network, routes, set_error,
};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Neighbor, NetworkCounters, counter};
use core::array;
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn FormatMessageW(
        flags: u32,
        source: u64,
        message: u32,
        language: u32,
        target: *mut u16,
        size: u32,
        arguments: u64,
    ) -> u32;
    fn GetLastError() -> u32;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> u64;
    fn QueryFullProcessImageNameW(
        process: u64,
        flags: u32,
        target: *mut u16,
        size: *mut u32,
    ) -> i32;
}

macro_rules! answers {
    ($($answer:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $answer
        }
    )*)* };
}

answers! {
    // `traffic.dll`, which gives some connections priority over others. Without the component of
    // Windows that does it nobody can register, and the rest never has anything to work with.
    error::OPEN_FAILED => { TcRegisterClient }
    error::INVALID_HANDLE => {
        TcAddFilter TcAddFlow TcCloseInterface TcDeleteFilter TcDeleteFlow TcDeregisterClient
        TcEnumerateFlows TcEnumerateInterfaces TcGetFlowNameA TcGetFlowNameW TcGetInterfaceList
        TcModifyFlow TcOpenInterfaceA TcOpenInterfaceW TcQueryFlowA TcQueryFlowW TcQueryInterface
        TcSetFlowA TcSetFlowW TcSetInterface TcSetSocketFlow
    }
    // Only the address and the names can be chosen (see `settings.rs`), and nothing is filtered.
    error::NOT_SUPPORTED => {
        CreateAnycastIpAddressEntry CreateIpNetEntry CreateIpNetEntry2 CreateProxyArpEntry
        DeleteAnycastIpAddressEntry DeleteIpNetEntry DeleteIpNetEntry2 DeleteProxyArpEntry
        DisableMediaSense EnableRouter FlushIpPathTable ResolveNeighbor
        SetCurrentThreadCompartmentScope SetDnsSettings SetIpNetEntry
        SetIpNetEntry2 SetIpStatistics SetIpStatisticsEx SetIpTTL SetJobCompartmentId
        SetNetworkInformation SetPerTcp6ConnectionEStats SetPerTcpConnectionEStats
        SetSessionCompartmentId UnenableRouter GetPerTcp6ConnectionEStats
        GetPerTcpConnectionEStats GetIpNetworkConnectionBandwidthEstimates GetDnsSettings
        GetNetworkInformation NhpAllocateAndGetInterfaceInfoFromStack
        CaptureInterfaceHardwareCrossTimestamp GetInterfaceActiveTimestampCapabilities
        GetInterfaceCurrentTimestampCapabilities GetInterfaceHardwareTimestampCapabilities
        GetInterfaceSupportedTimestampCapabilities RegisterInterfaceTimestampConfigChange
        NotifyIfTimestampConfigChange NotifyTeredoPortChange
        PfAddFiltersToInterface PfAddGlobalFilterToInterface PfBindInterfaceToIPAddress
        PfBindInterfaceToIndex PfCreateInterface PfDeleteInterface PfDeleteLog
        PfGetInterfaceStatistics PfMakeLog PfRebindFilters PfRemoveFilterHandles
        PfRemoveFiltersFromInterface PfRemoveGlobalFilterFromInterface PfSetLogBuffer
        PfTestPacket PfUnBindInterface CreateSortedAddressPairs
    }
    // No cached paths, no addresses of several machines, no single-address cards, and no network
    // inside another.
    error::NOT_FOUND => {
        GetAnycastIpAddressEntry GetAnycastIpAddressTable GetIpPathEntry GetIpPathTable
        GetMulticastIpAddressEntry GetMulticastIpAddressTable GetIfStackTable
        GetInvertedIfStackTable GetTeredoPort LookupPersistentTcpPortReservation
        LookupPersistentUdpPortReservation
    }
    error::NO_DATA => { GetUniDirectionalAdapterInfo }
    0 => {
        CancelIfTimestampConfigChange UnregisterInterfaceTimestampConfigChange FreeDnsSettings
        RestoreMediaSense
    }
    // Everything is in the same compartment, the first one.
    1 => { GetDefaultCompartmentId GetJobCompartmentId GetSessionCompartmentId }
}

/// The order of the cards, which Windows does not give any more either.
#[unsafe(no_mangle)]
pub extern "system" fn GetAdapterOrderMap() -> u64 {
    0
}

/// `MIB_IPNETTABLE`: the computers of this network whose card is known.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpNetTable(target: *mut u32, size: *mut u32, _sorted: i32) -> u32 {
    const DYNAMIC: u32 = 3;
    if size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let mut neighbors = neighbors();
    neighbors.retain(|one| one.family == Endpoint::V4);
    if neighbors.is_empty() {
        return error::NO_DATA;
    }
    // By number, as Windows does if asked to.
    neighbors.sort_by_key(|one| one.address);
    let row = |one: &Neighbor| {
        let mut row = network::CARD.to_le_bytes().to_vec();
        row.extend((one.mac.len() as u32).to_le_bytes());
        row.extend(one.mac);
        row.extend([0; 2]);
        row.extend(&one.address[..4]);
        row.extend(DYNAMIC.to_le_bytes());
        row
    };
    let rows: Vec<Vec<u8>> = neighbors.iter().map(row).collect();
    // SAFETY: the caller guarantees it.
    unsafe { give_table(&rows, 4, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentThreadCompartmentScope(scope: *mut u32, id: *mut u32) {
    // SAFETY: the caller guarantees it.
    unsafe { (*scope, *id) = (1, 1) };
}

/// Only the first one, which has no long identifier.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertCompartmentGuidToId(
    guid: *const [u8; 16],
    id: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if *guid != [0; 16] {
            return error::NOT_FOUND;
        }
        *id = 1;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertCompartmentIdToGuid(id: u32, guid: *mut [u8; 16]) -> u32 {
    if id != 1 {
        return error::NOT_FOUND;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *guid = [0; 16] };
    0
}

/// The ones have to be contiguous, from the beginning.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertIpv4MaskToLength(mask: u32, length: *mut u8) -> u32 {
    let mask = u32::from_be(mask);
    if mask.leading_ones() != mask.count_ones() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *length = mask.leading_ones() as u8 };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIfEntry2Ex(_level: u32, row: *mut crate::Row) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { crate::GetIfEntry2(row) }
}

/// Looks for a route by the card, the destination and the next machine.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpForwardEntry2(row: *mut Forward) -> u32 {
    if row.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let mut all = routes::routes(NO_WAIT).into_iter();
        let mut all = all.by_ref().map(|route| routes::forward(&route));
        match all.find(|one| one.is_same(&*row)) {
            Some(found) => *row = found,
            None => return error::NOT_FOUND,
        }
    }
    0
}

/// The name is `\DEVICE\TCPIP_{…}` or just what is inside.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAdapterIndex(name: *const u16, index: *mut u32) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let name = text_of(name);
        let start = name.find('{').unwrap_or(0);
        let is_named = |card: &&crate::Card| {
            let own = card.system_name();
            let own = &own[own.find('{').unwrap_or(0)..];
            name[start..].eq_ignore_ascii_case(own)
        };
        match cards(NO_WAIT).iter().find(is_named) {
            Some(card) => *index = card.index,
            None => return error::FILE_NOT_FOUND,
        }
    }
    0
}

unsafe fn text_of(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: the caller guarantees it.
    let text = unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        core::slice::from_raw_parts(text, length)
    };
    String::from_utf16_lossy(text)
}

/// What an error means, either from `Icmp*` or one of the usual ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpErrorString(code: u32, target: *mut u16, size: *mut u32) -> u32 {
    const FROM_SYSTEM: u32 = 0x1000;
    const IGNORE_INSERTS: u32 = 0x200;
    let known = match code {
        0 => "",
        11002 => "Red de destino inaccesible.",
        11003 => "Host de destino inaccesible.",
        11004 => "Protocolo de destino inaccesible.",
        11005 => "Puerto de destino inaccesible.",
        11009 => "Hay que fragmentar el paquete, pero no se permite.",
        11010 => "Tiempo de espera agotado para esta solicitud.",
        11013 => "TTL expirado en tránsito.",
        11050 => "Error general.",
        _ => "",
    };
    let mut text = [0u16; 512];
    let mut length = 0;
    for (place, unit) in text.iter_mut().zip(known.encode_utf16()) {
        *place = unit;
        length += 1;
    }
    // SAFETY: the space is of that size; the caller guarantees the rest.
    unsafe {
        if length == 0 {
            let flags = FROM_SYSTEM | IGNORE_INSERTS;
            let room = text.len() as u32;
            length = FormatMessageW(flags, 0, code, 0, text.as_mut_ptr(), room, 0) as usize;
            if length == 0 {
                return GetLastError();
            }
        }
        let needed = length as u32 + 1;
        if size.replace(needed) < needed || target.is_null() {
            return error::INSUFFICIENT_BUFFER;
        }
        target.copy_from_nonoverlapping(text.as_ptr(), needed as usize);
    }
    0
}

/// `NL_NETWORK_CONNECTIVITY_HINT`: how far it reaches and how much it costs.
#[repr(C)]
pub struct Hint {
    level: u32,
    cost: u32,
    limits: [u8; 3],
}

fn hint(is_connected: bool) -> Hint {
    const NONE: u32 = 1;
    const INTERNET: u32 = 3;
    const FREE: u32 = 1;
    Hint {
        level: if is_connected { INTERNET } else { NONE },
        cost: FREE,
        limits: [0; 3],
    }
}

fn is_connected() -> bool {
    let cards = cards(NO_WAIT);
    let has_way = |card: &crate::Card| card.gateway.is_some() || card.long_gateway.is_some();
    cards.iter().any(has_way)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNetworkConnectivityHint(target: *mut Hint) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = hint(is_connected()) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNetworkConnectivityHintForInterface(
    index: u32,
    target: *mut Hint,
) -> u32 {
    let cards = cards(NO_WAIT);
    let Some(card) = cards.iter().find(|card| card.index == index) else {
        return error::FILE_NOT_FOUND;
    };
    let is_connected = card.gateway.is_some() || card.long_gateway.is_some();
    // SAFETY: the caller guarantees it.
    unsafe { *target = hint(is_connected) };
    0
}

/// Notifies now if requested. Afterwards it does not change unless the card changes too, and that
/// has its own notifications.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NotifyNetworkConnectivityHintChange(
    routine: extern "system" fn(u64, Hint),
    context: u64,
    now: u8,
    handle: *mut u64,
) -> u32 {
    if now != 0 {
        routine(context, hint(is_connected()));
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        if !handle.is_null() {
            *handle = 0;
        }
    }
    0
}

/// When they are no longer going to change on their own. They are ready from the start: they are
/// given at once.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NotifyStableUnicastIpAddressTable(
    family: u16,
    table: *mut *mut u8,
    _routine: u64,
    _context: u64,
    handle: *mut u64,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if !handle.is_null() {
            *handle = 0;
        }
        routes::GetUnicastIpAddressTable(family, table)
    }
}

/// How many hops there are to a machine.
#[unsafe(no_mangle)]
pub extern "system" fn GetRTTAndHopCount() -> i32 {
    set_error(error::NOT_SUPPORTED);
    0
}

// --- Cuentas ---

/// What the kernel has counted since boot.
fn counters() -> Box<NetworkCounters> {
    let mut found = Box::new(NetworkCounters {
        all: [[0; counter::COUNT]; 2],
        messages: [[[0; 256]; 2]; 2],
    });
    // SAFETY: the pointer is valid. If it does not work, they stay at zero.
    unsafe { NtQueryNetworkCounters(&mut *found) };
    found
}

/// Those of one version, given by their number.
fn counts(family: u16) -> impl Fn(usize) -> u64 {
    let all = counters().all[(family == Endpoint::V6) as usize];
    move |which| all[which]
}

/// `MIB_TCPSTATS`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TcpNumbers {
    /// How it decides how long to wait, and the least and the most it waits.
    algorithm: u32,
    least: u32,
    most: u32,
    limit: u32,
    opened: [u32; 4],
    established: u32,
    packets: [u32; 5],
    connections: u32,
}

/// `MIB_TCPSTATS2`, with the packets in 64 bits.
#[repr(C)]
#[derive(Default)]
pub struct LongTcpNumbers {
    start: [u32; 9],
    packets: [u64; 2],
    others: [u32; 3],
    connections: u32,
}

/// The repeated ones go apart.
fn sent_segments(count: impl Fn(usize) -> u64) -> u64 {
    let sent = count(counter::SEGMENTS_SENT);
    sent.saturating_sub(count(counter::REPEATED))
}

fn tcp_numbers(family: u16) -> TcpNumbers {
    const VAN_JACOBSON: u32 = 4;
    const ESTABLISHED: u32 = 5;
    const CLOSE_WAIT: u32 = 8;
    let all = connections(network::TCP, family);
    let count = counts(family);
    let is_up = |state| matches!(state, ESTABLISHED | CLOSE_WAIT);
    TcpNumbers {
        algorithm: VAN_JACOBSON,
        least: 300,
        most: 120_000,
        limit: u32::MAX,
        opened: [
            counter::OPENED,
            counter::ACCEPTED,
            counter::FAILED,
            counter::CUT,
        ]
        .map(|which| count(which) as u32),
        established: all.iter().filter(|one| is_up(one.state)).count() as u32,
        packets: [
            count(counter::SEGMENTS) as u32,
            sent_segments(&count) as u32,
            count(counter::REPEATED) as u32,
            count(counter::BAD_SEGMENTS) as u32,
            count(counter::REFUSALS) as u32,
        ],
        connections: all.len() as u32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTcpStatisticsEx(target: *mut TcpNumbers, family: u32) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { put(target, family, tcp_numbers) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTcpStatistics(target: *mut TcpNumbers) -> u32 {
    // SAFETY: igual.
    unsafe { GetTcpStatisticsEx(target, AF_INET as u32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTcpStatisticsEx2(target: *mut LongTcpNumbers, family: u32) -> u32 {
    let convert = |family| {
        let found = tcp_numbers(family);
        let count = counts(family);
        let [opened, accepted, failed, cut] = found.opened;
        let [_, _, others @ ..] = found.packets;
        LongTcpNumbers {
            start: [
                found.algorithm,
                found.least,
                found.most,
                found.limit,
                opened,
                accepted,
                failed,
                cut,
                found.established,
            ],
            packets: [count(counter::SEGMENTS), sent_segments(&count)],
            others,
            connections: found.connections,
        }
    };
    // SAFETY: igual.
    unsafe { put(target, family, convert) }
}

/// Leaves the statistics of a version, if it exists.
unsafe fn put<T>(target: *mut T, family: u32, count: impl Fn(u16) -> T) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let family = match family {
        AF_INET6 => Endpoint::V6,
        family if family == AF_INET as u32 => Endpoint::V4,
        _ => return error::INVALID_PARAMETER,
    };
    // SAFETY: the caller guarantees it.
    unsafe { target.write(count(family)) };
    0
}

/// `MIB_UDPSTATS`: what was received, what was for nobody, the errors, what was sent and how many
/// ports are open.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUdpStatisticsEx(target: *mut [u32; 5], family: u32) -> u32 {
    let count = |family| {
        let count = counts(family);
        [
            count(counter::DATAGRAMS) as u32,
            count(counter::NO_PORT) as u32,
            count(counter::BAD_DATAGRAMS) as u32,
            count(counter::DATAGRAMS_SENT) as u32,
            connections(network::UDP, family).len() as u32,
        ]
    };
    // SAFETY: the caller guarantees it.
    unsafe { put(target, family, count) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUdpStatistics(target: *mut [u32; 5]) -> u32 {
    // SAFETY: igual.
    unsafe { GetUdpStatisticsEx(target, AF_INET as u32) }
}

/// `MIB_UDPSTATS2`: the same, with what was received and what was sent in 64 bits.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUdpStatisticsEx2(target: *mut [u64; 4], family: u32) -> u32 {
    let count = |family| {
        let count = counts(family);
        let nobody = count(counter::NO_PORT) as u32 as u64;
        [
            count(counter::DATAGRAMS),
            nobody | count(counter::BAD_DATAGRAMS) << 32,
            count(counter::DATAGRAMS_SENT),
            connections(network::UDP, family).len() as u64,
        ]
    };
    // SAFETY: igual.
    unsafe { put(target, family, count) }
}

/// `MIB_IPSTATS`.
#[repr(C)]
#[derive(Default)]
pub struct IpNumbers {
    forwards: u32,
    hops: u32,
    received: u32,
    /// Bad headers, those for others, the forwarded ones, those of unknown protocols and those for
    /// which there was no room.
    errors: [u32; 5],
    delivered: u32,
    sent: u32,
    /// Those without a route as decided by a router, those for which there was no room and those
    /// without a route.
    lost: [u32; 3],
    /// For how many seconds the pieces are kept, how many have arrived, the joined packets and
    /// those that were not.
    joined: [u32; 4],
    /// Split packets, those that could not be and the pieces.
    split: [u32; 3],
    cards: u32,
    addresses: u32,
    routes: u32,
}
const _: () = assert!(size_of::<IpNumbers>() == 23 * 4);

fn ip_numbers(family: u16) -> IpNumbers {
    const HOPS: u32 = 128;
    const DOES_NOT_FORWARD: u32 = 2;
    const PATIENCE: u32 = 60;
    let cards = cards(NO_WAIT);
    let own = cards
        .iter()
        .flat_map(|card| card.all().map(|own| own.address));
    let is_long = family == Endpoint::V6;
    let count = counts(family);
    let count = |which| count(which) as u32;
    let ways = routes::routes(NO_WAIT).into_iter();
    IpNumbers {
        forwards: DOES_NOT_FORWARD,
        hops: HOPS,
        received: count(counter::RECEIVED),
        errors: [
            count(counter::BAD_HEADER),
            count(counter::FOREIGN),
            0,
            count(counter::UNKNOWN_PROTOCOL),
            0,
        ],
        delivered: count(counter::DELIVERED),
        sent: count(counter::SENT),
        lost: [0, count(counter::DROPPED), count(counter::NO_ROUTE)],
        joined: [
            PATIENCE,
            count(counter::PIECES),
            count(counter::JOINED),
            count(counter::NOT_JOINED),
        ],
        split: [
            count(counter::SPLIT),
            count(counter::NOT_SPLIT),
            count(counter::PIECES_MADE),
        ],
        cards: cards.iter().filter(|card| card.has(family)).count() as u32,
        addresses: own.filter(|own| own.is_ipv6() == is_long).count() as u32,
        routes: ways.filter(|way| way.to.is_ipv6() == is_long).count() as u32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpStatisticsEx(target: *mut IpNumbers, family: u32) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { put(target, family, ip_numbers) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIpStatistics(target: *mut IpNumbers) -> u32 {
    // SAFETY: igual.
    unsafe { GetIpStatisticsEx(target, AF_INET as u32) }
}

/// The ICMP messages of each type received and sent, and how many of the received ones were wrong.
fn messages(family: u16) -> ([[u32; 256]; 2], u32) {
    let found = counters();
    let which = (family == Endpoint::V6) as usize;
    (
        found.messages[which],
        found.all[which][counter::BAD_MESSAGES] as u32,
    )
}

/// `MIB_ICMP`: thirteen counters of what was received and as many of what was sent. How many there
/// are, the wrong ones and those of each type, in this order.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIcmpStatistics(target: *mut [[u32; 13]; 2]) -> u32 {
    const TYPES: [usize; 11] = [3, 11, 12, 4, 5, 8, 0, 13, 14, 17, 18];
    let count = |family| {
        let (all, wrong) = messages(family);
        array::from_fn(|way| {
            let mut numbers = [0; 13];
            let wrong = if way == 0 { wrong } else { 0 };
            numbers[0] = all[way].iter().sum::<u32>() + wrong;
            numbers[1] = wrong;
            for (place, kind) in numbers[2..].iter_mut().zip(TYPES) {
                *place = all[way][kind];
            }
            numbers
        })
    };
    // SAFETY: the caller guarantees it.
    unsafe { put(target, AF_INET as u32, count) }
}

/// `MIB_ICMP_EX`: two counters and one for each message type, in each direction.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIcmpStatisticsEx(
    target: *mut [[u32; 258]; 2],
    family: u32,
) -> u32 {
    let count = |family| {
        let (all, wrong) = messages(family);
        array::from_fn(|way| {
            let mut numbers = [0; 258];
            let wrong = if way == 0 { wrong } else { 0 };
            numbers[..2].copy_from_slice(&[all[way].iter().sum::<u32>() + wrong, wrong]);
            numbers[2..].copy_from_slice(&all[way]);
            numbers
        })
    };
    // SAFETY: the caller guarantees it.
    unsafe { put(target, family, count) }
}

// --- Who a connection belongs to ---

/// `TCPIP_OWNER_MODULE_BASIC_INFO`: the name and the path, which go after it.
unsafe fn owner(id: u32, class: u32, target: *mut u64, size: *mut u32) -> u32 {
    const QUERY: u32 = 0x1000;
    if class != 0 || size.is_null() {
        return error::INVALID_PARAMETER;
    }
    let mut path = [0u16; 512];
    let mut length = path.len() as u32;
    // SAFETY: the locations are valid; the caller guarantees the rest.
    unsafe {
        let process = OpenProcess(QUERY, 0, id);
        if process == 0 {
            return error::NOT_FOUND;
        }
        let found = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length);
        CloseHandle(process);
        if found == 0 {
            return error::NOT_FOUND;
        }
        let path = &path[..length as usize];
        let start = path.iter().rposition(|&c| c == b'\\' as u16);
        let name = &path[start.map_or(0, |at| at + 1)..];
        let needed = 16 + (name.len() + path.len() + 2) as u32 * 2;
        if size.replace(needed) < needed || target.is_null() {
            return error::INSUFFICIENT_BUFFER;
        }
        let mut place = target.add(2).cast::<u16>();
        for (at, text) in [name, path].into_iter().enumerate() {
            place.copy_from_nonoverlapping(text.as_ptr(), text.len());
            place.add(text.len()).write(0);
            target.add(at).write(place as u64);
            place = place.add(text.len() + 1);
        }
    }
    0
}

macro_rules! owners {
    ($($name:ident = $offset:literal;)*) => { $(
        /// The program is in its place in the row.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            row: *const u8,
            class: u32,
            target: *mut u64,
            size: *mut u32,
        ) -> u32 {
            // SAFETY: the caller guarantees it.
            unsafe { owner(row.add($offset).cast::<u32>().read_unaligned(), class, target, size) }
        }
    )* };
}

owners! {
    GetOwnerModuleFromTcpEntry = 20;
    GetOwnerModuleFromTcp6Entry = 52;
    GetOwnerModuleFromUdpEntry = 8;
    GetOwnerModuleFromUdp6Entry = 24;
}

/// With the number of the program already known.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetOwnerModuleFromPidAndInfo(
    id: u32,
    _info: *const u64,
    class: u32,
    target: *mut u64,
    size: *mut u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { owner(id, class, target, size) }
}

// --- Direcciones escritas ---

/// `NET_ADDRESS_INFO`: what kind it is, and an address or a name with its port.
#[repr(C)]
pub struct Written {
    kind: u32,
    data: Data,
}

#[repr(C)]
union Data {
    name: Name,
    address: [u8; 28],
}

#[repr(C, align(4))]
#[derive(Clone, Copy)]
struct Name {
    name: [u16; 256],
    port: [u16; 6],
}

/// What may have been written, depending on what is requested.
mod wanted {
    pub const ADDRESS: u32 = 1;
    pub const SERVICE: u32 = 2;
    pub const NETWORK: u32 = 4;
    pub const LONG_ADDRESS: u32 = 8;
    pub const LONG_ADDRESS_ALONE: u32 = 0x10;
    pub const LONG_SERVICE: u32 = 0x20;
    pub const LONG_SERVICE_ALONE: u32 = 0x40;
    pub const LONG_NETWORK: u32 = 0x80;
    pub const NAME: u32 = 0x100;
    pub const NAME_SERVICE: u32 = 0x200;
}

/// An address with everything that goes with it.
struct Parts {
    address: IpAddr,
    scope: u32,
    port: u16,
    prefix: u8,
}

fn read(text: &str, wanted: u32) -> Option<Parts> {
    let is = |kinds: u32| wanted & kinds != 0;
    let port = |text: &str| text.parse().ok().filter(|&port: &u16| port != 0);
    let make = |address, scope, port, prefix| {
        Some(Parts {
            address,
            scope,
            port,
            prefix,
        })
    };
    if let Ok(address) = text.parse::<Ipv4Addr>() {
        return is(wanted::ADDRESS).then(|| make(address.into(), 0, 0, u8::MAX))?;
    }
    if let Some((address, prefix)) = text.split_once('/') {
        let (address, prefix) = (address.parse::<IpAddr>().ok()?, prefix.parse::<u8>().ok()?);
        let (kind, longest, bits) = match address {
            IpAddr::V4(address) => (wanted::NETWORK, 32, (address.to_bits() as u128) << 96),
            IpAddr::V6(address) => (wanted::LONG_NETWORK, 128, address.to_bits()),
        };
        // There cannot be anything after what names the network.
        let is_clean = prefix <= longest && bits.checked_shl(prefix as u32).unwrap_or(0) == 0;
        return (is(kind) && is_clean).then(|| make(address, 0, 0, prefix))?;
    }
    let long = |text: &str| {
        let (address, scope) = match text.split_once('%') {
            None => (text, 0),
            Some((address, scope)) => (address, scope.parse().ok()?),
        };
        Some((address.parse::<Ipv6Addr>().ok()?, scope))
    };
    if let Some((address, scope)) = long(text) {
        let fits = is(wanted::LONG_ADDRESS) || scope == 0 && is(wanted::LONG_ADDRESS_ALONE);
        return fits.then(|| make(address.into(), scope, 0, u8::MAX))?;
    }
    if let Some(rest) = text.strip_prefix('[') {
        let (address, rest) = rest.split_once("]:")?;
        let (address, scope) = long(address)?;
        let fits = is(wanted::LONG_SERVICE) || scope == 0 && is(wanted::LONG_SERVICE_ALONE);
        return fits.then(|| make(address.into(), scope, port(rest)?, u8::MAX))?;
    }
    let (address, rest) = text.split_once(':')?;
    let address = address.parse::<Ipv4Addr>().ok()?;
    is(wanted::SERVICE).then(|| make(address.into(), 0, port(rest)?, u8::MAX))?
}

/// A machine name, with or without a port.
fn read_name(text: &str, wanted: u32) -> Option<(&str, &str)> {
    let (name, port) = text.split_once(':').unwrap_or((text, ""));
    let is_label = |label: &str| {
        let all = label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
        (1..64).contains(&label.len()) && all && !label.starts_with('-') && !label.ends_with('-')
    };
    let name_only = name.strip_suffix('.').unwrap_or(name);
    let is_number = name_only.chars().all(|c| c.is_ascii_digit() || c == '.');
    let is_name = name.len() < 256 && !is_number && name_only.split('.').all(is_label);
    let is_wanted = match port {
        "" => wanted & wanted::NAME != 0 && !text.contains(':'),
        port => wanted & wanted::NAME_SERVICE != 0 && port.parse::<u16>().is_ok_and(|p| p != 0),
    };
    (is_name && is_wanted).then_some((name, port))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ParseNetworkString(
    text: *const u16,
    wanted: u32,
    target: *mut Written,
    port: *mut u16,
    prefix: *mut u8,
) -> u32 {
    const NAME: u32 = 1;
    const SHORT: u32 = 2;
    const LONG: u32 = 3;
    if text.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let text = text_of(text);
        let mut found = Written {
            kind: 0,
            data: core::mem::zeroed(),
        };
        let (found_port, found_prefix) = if let Some(parts) = read(&text, wanted) {
            // `sockaddr_in` o `sockaddr_in6`.
            let mut data = [0; 28];
            data[2..4].copy_from_slice(&parts.port.to_be_bytes());
            match parts.address {
                IpAddr::V4(address) => {
                    found.kind = SHORT;
                    data[..2].copy_from_slice(&AF_INET.to_le_bytes());
                    data[4..8].copy_from_slice(&address.octets());
                }
                IpAddr::V6(address) => {
                    found.kind = LONG;
                    data[..2].copy_from_slice(&(AF_INET6 as u16).to_le_bytes());
                    data[8..24].copy_from_slice(&address.octets());
                    data[24..].copy_from_slice(&parts.scope.to_le_bytes());
                }
            }
            found.data.address = data;
            (parts.port, parts.prefix)
        } else if let Some((name, port)) = read_name(&text, wanted) {
            found.kind = NAME;
            let units: Vec<u16> = name.encode_utf16().collect();
            let mut written = found.data.name;
            written.name[..units.len()].copy_from_slice(&units);
            for (place, unit) in written.port.iter_mut().zip(port.encode_utf16()) {
                *place = unit;
            }
            found.data.name = written;
            (port.parse().unwrap_or(0), u8::MAX)
        } else {
            return error::INVALID_PARAMETER;
        };
        if !target.is_null() {
            ptr::write(target, found);
        }
        if !port.is_null() {
            *port = found_port;
        }
        if !prefix.is_null() {
            *prefix = found_prefix;
        }
    }
    0
}
