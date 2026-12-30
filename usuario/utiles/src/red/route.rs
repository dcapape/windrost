//! `route` and `arp`: where packets go, and who is around.

use ordenes::line::{Line, invalid_switch};
use ordenes::network;
use ordenes::{Result, failure, say};
use std::ffi::c_void;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ptr;

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn GetIpForwardTable(table: *mut u32, size: *mut u32, order: i32) -> u32;
    fn GetIpAddrTable(table: *mut u32, size: *mut u32, order: i32) -> u32;
    fn GetIpNetTable(table: *mut u32, size: *mut u32, order: i32) -> u32;
    fn GetIpForwardTable2(family: u16, table: *mut *mut u32) -> u32;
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

struct Long {
    index: u32,
    metric: u32,
    to: Ipv6Addr,
    length: u8,
    through: Ipv6Addr,
}

/// The IPv6 routes.
fn long_routes() -> Vec<Long> {
    /// `MIB_IPFORWARD_ROW2`.
    const ROW: usize = 104;
    let mut table = ptr::null_mut();
    // SAFETY: the table has as many rows as it says, after eight bytes, and is freed after copying it.
    let data = unsafe {
        if GetIpForwardTable2(crate::names::V6, &mut table) != 0 || table.is_null() {
            return Vec::new();
        }
        let count = *table as usize;
        let data = std::slice::from_raw_parts(table.cast::<u8>().add(8), count * ROW).to_vec();
        FreeMibTable(table.cast());
        data
    };
    let read = |row: &[u8; ROW]| {
        let number =
            |at: usize| u32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
        let long =
            |at: usize| Ipv6Addr::from(<[u8; 16]>::try_from(&row[at..at + 16]).unwrap_or_default());
        Long {
            index: number(8),
            metric: number(84),
            to: long(20),
            length: row[40],
            through: long(52),
        }
    };
    data.as_chunks::<ROW>().0.iter().map(read).collect()
}

const LINE: &str = "===========================================================================";

/// `route print`, which is also `netstat -r`.
pub fn show(short: bool, long: bool) {
    say!("{LINE}");
    say!("Interface List");
    if let Ok(Some(card)) = network::information() {
        let mac: Vec<String> = card.mac.iter().map(|byte| format!("{byte:02x}")).collect();
        let name = network::name(&card.settings);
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
        say!("Network Destination        Netmask          Gateway       Interface  Metric");
        // `MIB_IPFORWARDROW`.
        for row in rows::<14>(GetIpForwardTable) {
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
        say!("  None");
    }
    if long {
        say!("");
        say!("IPv6 Route Table");
        say!("{LINE}");
        say!("Active Routes:");
        say!(" If Metric Network Destination      Gateway");
        for route in long_routes() {
            let to = format!("{}/{}", route.to, route.length);
            let through = match route.through.is_unspecified() {
                true => "On-link".to_owned(),
                false => route.through.to_string(),
            };
            say!("{:>3} {:>6} {to:<24} {through}", route.index, route.metric);
        }
        say!("{LINE}");
        say!("Persistent Routes:");
        say!("  None");
    }
}

pub fn route(arguments: &[String]) -> Result<u8> {
    let line = Line::parse(arguments, &["f", "p", "4", "6"], true, invalid_switch)?;
    let order = line.rest.first().map(|order| order.to_lowercase());
    match order.as_deref() {
        Some("print") if !line.has("f") => {
            let any = !line.has("4") && !line.has("6");
            show(any || line.has("4"), any || line.has("6"));
            Ok(0)
        }
        None if !line.has("f") => {
            ordenes::help::show("route");
            Ok(1)
        }
        Some("add" | "change" | "delete" | "print") | None => {
            let text = "mi-os takes its routes from the settings of the card and does not support \
                        changing them one by one. Use NETSH INTERFACE IP SET ADDRESS to change the \
                        address, the mask and the gateway.";
            Err(failure(1, text))
        }
        Some(other) => Err(failure(1, format!("ROUTE: bad argument {other}"))),
    }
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
            "mi-os keeps the ARP table by itself and does not support changing it.",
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
