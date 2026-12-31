//! `route` and `arp`: where packets go, and who is around.

use crate::names::{V4, V6, socket_address};
use ordenes::line::{Line, explain, invalid_switch};
use ordenes::{Result, elevation, failure, network, registry, say};
use std::ffi::c_void;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetIpForwardTable(table: *mut u32, size: *mut u32, order: i32) -> u32;
    fn GetIpAddrTable(table: *mut u32, size: *mut u32, order: i32) -> u32;
    fn GetIpNetTable(table: *mut u32, size: *mut u32, order: i32) -> u32;
    fn GetIpForwardTable2(family: u16, table: *mut *mut u32) -> u32;
    fn InitializeIpForwardEntry(row: *mut u8);
    fn CreateIpForwardEntry2(row: *const u8) -> u32;
    fn SetIpForwardEntry2(row: *const u8) -> u32;
    fn DeleteIpForwardEntry2(row: *const u8) -> u32;
    fn FreeMibTable(table: *const c_void);
}

type Get = unsafe extern "system" fn(*mut u32, *mut u32, i32) -> u32;

/// The rows of a table made of numbers, which starts with how many there are.
fn rows<const N: usize>(get: Get) -> Vec<[u32; N]> {
    let mut table = vec![0_u32; 1024];
    for _ in 0..4 {
        let mut size = size_of_val(&table[..]) as u32;
        // SAFETY: the size is that of the table.
        match unsafe { get(table.as_mut_ptr(), &mut size, 1) } {
            0 => {
                let (all, _) = table[1..].as_chunks::<N>();
                return all.iter().take(table[0] as usize).copied().collect();
            }
            // It did not fit.
            122 => table.resize(size as usize / 4 + 64, 0),
            _ => break,
        }
    }
    Vec::new()
}

fn address(number: u32) -> Ipv4Addr {
    number.to_le_bytes().into()
}

/// The IPv4 address of an interface.
fn own_address(index: u32) -> Option<Ipv4Addr> {
    // `MIB_IPADDRROW`.
    let own = rows::<6>(GetIpAddrTable).into_iter();
    own.filter(|row| row[1] == index)
        .map(|row| address(row[0]))
        .next()
}

/// `MIB_IPFORWARD_ROW2`, with what is not looked at as it came.
#[derive(Clone, Copy)]
struct Row([u8; Row::SIZE]);

impl Row {
    const SIZE: usize = 104;
    const INDEX: usize = 8;
    /// Two addresses, each with its version, and between them how many bits have to be equal.
    const TO: usize = 12;
    const LENGTH: usize = 40;
    const THROUGH: usize = 44;
    const METRIC: usize = 84;
    /// Who has said it.
    const PROTOCOL: usize = 88;
    /// `MIB_IPPROTO_NETMGMT`: it was not worked out by the system.
    const BY_USER: u32 = 3;

    fn number(&self, at: usize) -> u32 {
        let bytes = [self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]];
        u32::from_le_bytes(bytes)
    }

    fn set_number(&mut self, at: usize, number: u32) {
        self.0[at..at + 4].copy_from_slice(&number.to_le_bytes());
    }

    fn address(&self, at: usize) -> IpAddr {
        let bytes = &self.0[at..at + 28];
        if bytes[..2] == V4.to_le_bytes() {
            return Ipv4Addr::new(bytes[4], bytes[5], bytes[6], bytes[7]).into();
        }
        Ipv6Addr::from(<[u8; 16]>::try_from(&bytes[8..24]).unwrap_or_default()).into()
    }

    fn set_address(&mut self, at: usize, address: IpAddr) {
        let (data, _) = socket_address(address, 0);
        self.0[at..at + data.len()].copy_from_slice(&data);
    }

    fn net(&self) -> Net {
        Net {
            to: self.address(Self::TO),
            length: self.0[Self::LENGTH],
        }
    }

    fn through(&self) -> IpAddr {
        self.address(Self::THROUGH)
    }
}

/// Where a route goes.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Net {
    to: IpAddr,
    length: u8,
}

/// All the routes, those of one version.
fn all_routes(version: u16) -> Vec<Row> {
    let mut table = ptr::null_mut();
    // SAFETY: the table has as many rows as it says, after eight bytes, and is freed after copying it.
    unsafe {
        if GetIpForwardTable2(version, &mut table) != 0 || table.is_null() {
            return Vec::new();
        }
        let count = *table as usize;
        let data = table.cast::<u8>().add(8);
        let all = std::slice::from_raw_parts(data.cast::<[u8; Row::SIZE]>(), count);
        let all = all.iter().map(|row| Row(*row)).collect();
        FreeMibTable(table.cast());
        all
    }
}

// --- The saved ones ---

const SHORT: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\PersistentRoutes";
const LONG: &str = r"SYSTEM\CurrentControlSet\Services\Tcpip6\Parameters\PersistentRoutes";

/// A saved route, which is all in the name of its value: the network, its mask or how many bits it
/// has, the router and the metric. `iphlpapi.dll` uses them when starting.
#[derive(Clone, PartialEq, Debug)]
struct Saved {
    net: Net,
    through: IpAddr,
    metric: u32,
}

fn mask(length: u8) -> Ipv4Addr {
    Ipv4Addr::from_bits(u32::MAX.checked_shl(32 - length as u32).unwrap_or(0))
}

impl Saved {
    fn read(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split(',').map(str::trim).collect();
        let [to, length, through, metric] = parts[..] else {
            return None;
        };
        let to = to.parse().ok()?;
        let length = match to {
            IpAddr::V4(_) => mask_length(length.parse().ok()?)?,
            IpAddr::V6(_) => length.parse().ok()?,
        };
        Some(Self {
            net: Net { to, length },
            through: through.parse().ok()?,
            metric: metric.parse().ok()?,
        })
    }

    fn name(&self) -> String {
        let Net { to, length } = self.net;
        let length = match to {
            IpAddr::V4(_) => mask(length).to_string(),
            IpAddr::V6(_) => length.to_string(),
        };
        format!("{to},{length},{},{}", self.through, self.metric)
    }
}

fn key(is_short: bool) -> registry::Path {
    let path = if is_short { SHORT } else { LONG };
    registry::Path::parse(&format!(r"HKLM\{path}")).expect("starts with a root")
}

fn saved(is_short: bool) -> Vec<(String, Saved)> {
    let values = key(is_short)
        .open(registry::READ)
        .and_then(|key| key.values());
    let values = values.unwrap_or_default().into_iter();
    values
        .filter_map(|value| Saved::read(&value.name).map(|route| (value.name, route)))
        .collect()
}

fn save(route: &Saved) -> Result {
    let failed = |error| failure(1, describe("addition", error));
    let (key, _) = key(route.net.to.is_ipv4())
        .create(registry::WRITE)
        .map_err(failed)?;
    let data = registry::text_data("");
    key.set(&route.name(), registry::SZ, &data).map_err(failed)
}

/// Forgets those that are wanted. Returns how many.
fn forget(is_short: bool, is_wanted: impl Fn(&Saved) -> bool) -> usize {
    let wanted = saved(is_short).into_iter().filter(|one| is_wanted(&one.1));
    let names: Vec<String> = wanted.map(|(name, _)| name).collect();
    match key(is_short).open(registry::READ | registry::WRITE) {
        Ok(key) => names
            .iter()
            .filter(|name| key.delete_value(name).is_ok())
            .count(),
        Err(_) => 0,
    }
}

const LINE: &str = "===========================================================================";

/// `route print`, which is also `netstat -r`. The pattern is that of the networks to show.
pub fn show(short: bool, long: bool, pattern: Option<&str>) {
    let fits = |to: IpAddr| pattern.is_none_or(|pattern| matches(pattern, &to.to_string()));
    say!("{LINE}");
    say!("Interface List");
    if let Ok(Some(card)) = network::information() {
        let mac: Vec<String> = card.mac.iter().map(|byte| format!("{byte:02x}")).collect();
        let name = network::name(&card);
        say!(
            "{:>3}...{} ......{name}",
            comun::nt::network::CARD,
            mac.join(" ")
        );
    }
    say!("  1...........................Software Loopback Interface 1");
    say!("{LINE}");
    if short {
        say!("");
        say!("IPv4 Route Table");
        say!("{LINE}");
        say!("Active Routes:");
        // `MIB_IPFORWARDROW`.
        let mut rows = rows::<14>(GetIpForwardTable);
        rows.retain(|row| fits(address(row[0]).into()));
        match rows.is_empty() {
            true => say!("  None"),
            false => {
                say!("Network Destination        Netmask          Gateway       Interface  Metric")
            }
        }
        for row in rows {
            let (to, mask, through) = (address(row[0]), address(row[1]), address(row[3]));
            let own = own_address(row[4]).unwrap_or(Ipv4Addr::UNSPECIFIED);
            let through = match through.is_unspecified() || through == own {
                true => "On-link".to_owned(),
                false => through.to_string(),
            };
            let [to, mask, own] = [to, mask, own].map(|one| one.to_string());
            say!("{to:>17} {mask:>16} {through:>16} {own:>15} {:>6}", row[9]);
        }
        say!("{LINE}");
        say!("Persistent Routes:");
        let mut saved = saved(true);
        saved.retain(|(_, route)| fits(route.net.to));
        match saved.is_empty() {
            true => say!("  None"),
            false => say!("  Network Address          Netmask  Gateway Address  Metric"),
        }
        for (_, route) in saved {
            let Net { to, length } = route.net;
            let [to, mask, through] =
                [to, mask(length).into(), route.through].map(|one: IpAddr| one.to_string());
            say!("{to:>17} {mask:>16} {through:>16} {:>7}", route.metric);
        }
    }
    if long {
        say!("");
        say!("IPv6 Route Table");
        say!("{LINE}");
        say!("Active Routes:");
        let title = " If Metric Network Destination      Gateway";
        let show = |index: u32, metric: u32, net: Net, through: IpAddr| {
            let to = format!("{}/{}", net.to, net.length);
            let through = match through.is_unspecified() {
                true => "On-link".to_owned(),
                false => through.to_string(),
            };
            say!("{index:>3} {metric:>6} {to:<24} {through}");
        };
        let mut rows = all_routes(V6);
        rows.retain(|row| fits(row.net().to));
        say!("{}", if rows.is_empty() { "  None" } else { title });
        for row in rows {
            // That of the interface goes apart.
            let index = row.number(Row::INDEX);
            let own = if index == 1 { 75 } else { 25 };
            let metric = row.number(Row::METRIC).saturating_add(own);
            show(index, metric, row.net(), row.through());
        }
        say!("{LINE}");
        say!("Persistent Routes:");
        let mut saved = saved(false);
        saved.retain(|(_, route)| fits(route.net.to));
        say!("{}", if saved.is_empty() { "  None" } else { title });
        for (_, route) in saved {
            show(0, route.metric, route.net, route.through);
        }
    }
}

/// With `*` and `?`.
fn matches(pattern: &str, text: &str) -> bool {
    let Some(first) = pattern.chars().next() else {
        return text.is_empty();
    };
    let rest = &pattern[first.len_utf8()..];
    let mut letters = text.chars();
    match first {
        '*' => {
            let ends = text.char_indices().map(|(at, _)| at).chain([text.len()]);
            ends.into_iter().any(|at| matches(rest, &text[at..]))
        }
        '?' => letters.next().is_some() && matches(rest, letters.as_str()),
        _ => letters.next() == Some(first) && matches(rest, letters.as_str()),
    }
}

/// How many bits a mask has, if the ones go together.
fn mask_length(mask: Ipv4Addr) -> Option<u8> {
    let bits = mask.to_bits();
    (bits.leading_ones() == bits.count_ones()).then(|| bits.count_ones() as u8)
}

/// What is written after `add`, `change` and `delete`.
#[derive(Debug, PartialEq)]
struct Wanted {
    net: Net,
    has_mask: bool,
    through: Option<IpAddr>,
    metric: Option<u32>,
    interface: Option<u32>,
}

fn is_word(text: &str, word: &str) -> bool {
    text.eq_ignore_ascii_case(word)
}

fn parse_route(words: &[String]) -> Result<Wanted> {
    let bad = |text: &str| failure(1, format!("ROUTE: bad argument {text}"));
    let (to, rest) = words
        .split_first()
        .ok_or_else(|| failure(1, "ROUTE: a destination is needed."))?;
    let bad_to = || failure(1, format!("ROUTE: bad destination address {to}"));
    let (address, length) = match to.split_once('/') {
        Some((address, length)) => (address, Some(length)),
        None => (&to[..], None),
    };
    let address: IpAddr = address.parse().map_err(|_| bad_to())?;
    let longest = if address.is_ipv4() { 32 } else { 128 };
    let mut length = match length {
        Some(length) => {
            let length = length.parse().ok().filter(|length| *length <= longest);
            Some(length.ok_or_else(bad_to)?)
        }
        None => None,
    };
    let (mut through, mut metric, mut interface) = (None, None, None);
    let mut rest = rest.iter();
    while let Some(word) = rest.next() {
        let mut value = || rest.next().ok_or_else(|| bad(word));
        if is_word(word, "mask") {
            let value = value()?;
            let bits = value.parse().ok().and_then(mask_length);
            let bits = bits.filter(|_| address.is_ipv4());
            let text = format!("ROUTE: bad subnet mask {value}");
            length = Some(bits.ok_or_else(|| failure(1, text))?);
        } else if is_word(word, "metric") {
            let value = value()?;
            let number = value
                .parse()
                .ok()
                .filter(|number| (1..=9999).contains(number));
            let text = format!("ROUTE: bad metric {value}");
            metric = Some(number.ok_or_else(|| failure(1, text))?);
        } else if is_word(word, "if") {
            let value = value()?;
            let number = match value.strip_prefix("0x") {
                Some(digits) => u32::from_str_radix(digits, 16),
                None => value.parse(),
            };
            interface = Some(number.map_err(|_| bad(value))?);
        } else if through.is_none() {
            let found = word.parse::<IpAddr>().ok();
            let found = found.filter(|found| found.is_ipv4() == address.is_ipv4());
            let text = format!("ROUTE: bad gateway address {word}");
            through = Some(found.ok_or_else(|| failure(1, text))?);
        } else {
            return Err(bad(word));
        }
    }
    let net = Net {
        to: address,
        length: length.unwrap_or(longest),
    };
    let is_whole = match address {
        IpAddr::V4(address) => address.to_bits() & !mask(net.length).to_bits() == 0,
        IpAddr::V6(address) => address.to_bits().trailing_zeros() >= 128 - net.length as u32,
    };
    if !is_whole {
        let text = "The route specified is invalid: the destination has bits outside its mask.\n\
                    (Destination & Mask) != Destination.";
        return Err(failure(1, text));
    }
    Ok(Wanted {
        net,
        has_mask: length.is_some(),
        through,
        metric,
        interface,
    })
}

/// Why a route could not be changed: what was being done and the error.
fn describe(action: &str, error: u32) -> String {
    let why = match error {
        2 | 1231 => {
            "Either the interface index is wrong or the gateway does not lie on the same network \
             as the interface. Check the IP Address Table for the machine."
                .to_owned()
        }
        87 => "The parameter is incorrect.".to_owned(),
        183 | 5010 => "The object already exists.".to_owned(),
        1168 => "Element not found.".to_owned(),
        1450 => "There is no room for more routes.".to_owned(),
        other => explain(&io::Error::from_raw_os_error(other as i32)),
    };
    format!("The route {action} failed: {why}")
}

fn finish(action: &str, status: u32) -> Result {
    match status {
        0 => Ok(()),
        error => Err(failure(1, describe(action, error))),
    }
}

/// A new row.
fn row(net: Net, through: IpAddr, metric: u32, interface: Option<u32>) -> Row {
    let mut row = Row([0; Row::SIZE]);
    // SAFETY: there is room for the structure.
    unsafe { InitializeIpForwardEntry(row.0.as_mut_ptr()) };
    row.set_number(Row::INDEX, interface.unwrap_or(comun::nt::network::CARD));
    row.set_address(Row::TO, net.to);
    row.0[Row::LENGTH] = net.length;
    row.set_address(Row::THROUGH, through);
    row.set_number(Row::METRIC, metric);
    row
}

fn create(row: &Row) -> Result {
    // SAFETY: the row is whole.
    finish("addition", unsafe { CreateIpForwardEntry2(row.0.as_ptr()) })
}

fn delete(row: &Row) -> Result {
    // SAFETY: the row is whole.
    finish("deletion", unsafe { DeleteIpForwardEntry2(row.0.as_ptr()) })
}

/// Those that someone has added or the network has given, which can be removed.
fn removable(version: u16) -> Vec<Row> {
    let mut rows = all_routes(version);
    rows.retain(|row| {
        row.number(Row::PROTOCOL) == Row::BY_USER
            && row.number(Row::INDEX) == comun::nt::network::CARD
    });
    rows
}

fn add(wanted: &Wanted, is_saved: bool) -> Result {
    let Some(through) = wanted.through else {
        return Err(failure(1, "ROUTE: a gateway is needed."));
    };
    let metric = wanted.metric.unwrap_or(1);
    create(&row(wanted.net, through, metric, wanted.interface))?;
    if is_saved {
        forget(wanted.net.to.is_ipv4(), |one| {
            (one.net, one.through) == (wanted.net, through)
        });
        save(&Saved {
            net: wanted.net,
            through,
            metric,
        })?;
    }
    Ok(())
}

/// Only the gateway and the metric can be changed.
fn change(wanted: &Wanted) -> Result {
    let version = if wanted.net.to.is_ipv4() { V4 } else { V6 };
    let mut found = removable(version);
    found.retain(|row| row.net() == wanted.net);
    // With several, the one with that gateway, if there is one.
    let same = |row: &&Row| {
        wanted
            .through
            .is_none_or(|through| row.through() == through)
    };
    let Some(before) = found.iter().find(same).or(found.first()) else {
        return finish("change", 1168);
    };
    let through = wanted.through.unwrap_or(before.through());
    let metric = wanted.metric.unwrap_or(before.number(Row::METRIC).max(1));
    let new = row(wanted.net, through, metric, wanted.interface);
    let is_set = before.through() == through && {
        // SAFETY: the row is whole. The one of the card is not among those that were added, and has
        // to be made anew.
        unsafe { SetIpForwardEntry2(new.0.as_ptr()) == 0 }
    };
    if !is_set {
        delete(before)?;
        if let Err(error) = create(&new) {
            // Better the one there was than none.
            let _ = create(before);
            return Err(error);
        }
    }
    let is_short = wanted.net.to.is_ipv4();
    let was = |one: &Saved| (one.net, one.through) == (wanted.net, before.through());
    if forget(is_short, was) > 0 {
        save(&Saved {
            net: wanted.net,
            through,
            metric,
        })?;
    }
    Ok(())
}

/// The destination can be a pattern.
fn remove(words: &[String], versions: [bool; 2]) -> Result {
    let to = words
        .first()
        .ok_or_else(|| failure(1, "ROUTE: a destination is needed."))?;
    let is_pattern = to.contains(['*', '?']);
    let wanted = match is_pattern {
        true => None,
        false => Some(parse_route(words)?),
    };
    let fits = |net: Net, through: IpAddr| match &wanted {
        None => matches(to, &net.to.to_string()),
        Some(wanted) => {
            let is_net = match wanted.has_mask {
                true => net == wanted.net,
                false => net.to == wanted.net.to,
            };
            is_net && wanted.through.is_none_or(|one| one == through)
        }
    };
    let mut count = 0;
    for (version, is_wanted) in [V4, V6].into_iter().zip(versions) {
        if !is_wanted {
            continue;
        }
        for row in removable(version) {
            if fits(row.net(), row.through()) {
                delete(&row)?;
                count += 1;
            }
        }
        count += forget(version == V4, |one| fits(one.net, one.through));
    }
    match count {
        0 => finish("deletion", 1168),
        _ => Ok(()),
    }
}

/// Removes those that go through some router.
fn clear(versions: [bool; 2]) -> Result {
    for (version, is_wanted) in [V4, V6].into_iter().zip(versions) {
        let all = removable(version).into_iter();
        for row in all.filter(|row| is_wanted && !row.through().is_unspecified()) {
            delete(&row)?;
        }
    }
    Ok(())
}

pub fn route(arguments: &[String]) -> Result<u8> {
    let line = Line::parse(arguments, &["f", "p", "4", "6"], true, invalid_switch)?;
    let any = !line.has("4") && !line.has("6");
    let versions = [any || line.has("4"), any || line.has("6")];
    let Some((order, rest)) = line.rest.split_first() else {
        if !line.has("f") {
            ordenes::help::show("route");
            return Ok(1);
        }
        elevation::need()?;
        clear(versions)?;
        say!(" OK!");
        return Ok(0);
    };
    let order = order.to_lowercase();
    if !["print", "add", "change", "delete"].contains(&&order[..]) {
        return Err(failure(1, format!("ROUTE: bad argument {order}")));
    }
    if line.has("f") || order != "print" {
        elevation::need()?;
    }
    if line.has("f") {
        clear(versions)?;
    }
    if order == "print" {
        let pattern = rest.first().map(String::as_str);
        show(versions[0], versions[1], pattern);
        return Ok(0);
    }
    if order == "delete" {
        remove(rest, versions)?;
    } else {
        let wanted = parse_route(rest)?;
        if !versions[wanted.net.to.is_ipv6() as usize] {
            let text = format!("ROUTE: bad destination address {}", rest[0]);
            return Err(failure(1, text));
        }
        match &order[..] {
            "add" => add(&wanted, line.has("p"))?,
            _ => change(&wanted)?,
        }
    }
    say!(" OK!");
    Ok(0)
}

pub fn arp(arguments: &[String]) -> Result<u8> {
    let line = Line::parse(
        arguments,
        &["a", "g", "v", "n=", "d", "s"],
        true,
        invalid_switch,
    )?;
    if line.has("d") || line.has("s") {
        return Err(failure(
            1,
            "windrost keeps the ARP table by itself and does not support changing it.",
        ));
    }
    if !line.has("a") && !line.has("g") {
        ordenes::help::show("arp");
        return Ok(1);
    }
    let parse = |text: &str| {
        text.parse::<Ipv4Addr>()
            .map_err(|_| failure(1, format!("ARP: bad argument: {text}")))
    };
    let wanted = line.rest.first().map(|one| parse(one)).transpose()?;
    let near = line.value("n").map(parse).transpose()?;
    // `MIB_IPNETROW`: the interface, the length, eight bytes, the address and the kind.
    let mut all = rows::<6>(GetIpNetTable);
    all.retain(|row| wanted.is_none_or(|wanted| address(row[4]) == wanted));
    all.retain(|row| near.is_none_or(|near| own_address(row[0]) == Some(near)));
    if all.is_empty() {
        return Err(failure(1, "No ARP Entries Found."));
    }
    let mut indexes: Vec<u32> = all.iter().map(|row| row[0]).collect();
    indexes.dedup();
    for index in indexes {
        say!("");
        let own = own_address(index).unwrap_or(Ipv4Addr::UNSPECIFIED);
        say!("Interface: {own} --- {index:#x}");
        say!("  Internet Address      Physical Address      Type");
        for row in all.iter().filter(|row| row[0] == index) {
            let bytes = [row[2], row[3]].map(u32::to_le_bytes);
            let bytes = bytes.iter().flatten().take(row[1] as usize);
            let mac: Vec<String> = bytes.map(|byte| format!("{byte:02x}")).collect();
            let kind = if row[5] == 4 { "static" } else { "dynamic" };
            say!(
                "  {:<21} {:<21} {kind}",
                address(row[4]).to_string(),
                mac.join("-")
            );
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> std::result::Result<Wanted, String> {
        let words: Vec<String> = text.split(' ').map(str::to_owned).collect();
        parse_route(&words).map_err(|error| error.text)
    }

    #[test]
    fn routes_are_understood() {
        let found = parse("10.0.0.0 MASK 255.0.0.0 192.168.1.1 METRIC 3 IF 0x2").unwrap();
        let net = Net {
            to: [10, 0, 0, 0].into(),
            length: 8,
        };
        let through = Some([192, 168, 1, 1].into());
        assert_eq!((found.net, found.through), (net, through));
        assert_eq!((found.metric, found.interface), (Some(3), Some(2)));
        assert_eq!(parse("10.0.0.0/8 192.168.1.1").unwrap().net, net);
        assert_eq!(parse("10.0.0.1 192.168.1.1").unwrap().net.length, 32);
        assert_eq!(parse("0.0.0.0 mask 0.0.0.0").unwrap().net.length, 0);
        assert_eq!(parse("2001:db8::/32 fe80::1").unwrap().net.length, 32);
        for bad in [
            "10.0.0.1 mask 255.0.0.0 192.168.1.1",
            "10.0.0.0 mask 255.0.255.0 192.168.1.1",
            "10.0.0.0/33 192.168.1.1",
            "10.0.0.0/8 fe80::1",
            "10.0.0.0/8 192.168.1.1 192.168.1.2",
            "10.0.0.0/8 192.168.1.1 metric 0",
            "2001:db8::1/32 fe80::1",
            "::1 mask 255.0.0.0 fe80::1",
            "pepe",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn saved_routes_come_back() {
        for name in [
            "10.0.0.0,255.0.0.0,192.168.1.1,1",
            "0.0.0.0,0.0.0.0,192.168.1.1,20",
            "2001:db8::,32,fe80::1,1",
        ] {
            assert_eq!(Saved::read(name).unwrap().name(), name);
        }
        for bad in [
            "",
            "10.0.0.0,255.0.0.0,192.168.1.1",
            "10.0.0.0,1.0.255.0,192.168.1.1,1",
        ] {
            assert_eq!(Saved::read(bad), None);
        }
    }

    #[test]
    fn patterns() {
        assert!(matches("157*", "157.0.0.0") && matches("*.0.0.?", "157.0.0.0"));
        assert!(!matches("157*", "15.7.0.0") && !matches("157.?", "157."));
    }
}
