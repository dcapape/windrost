//! `systeminfo`: what is known about the machine.

use ordenes::line::{Line, Output};
use ordenes::registry::{Path, READ, units, until_null};
use ordenes::{Result, failure, folders, words};
use std::arch::x86_64::__cpuid;
use std::net::{Ipv4Addr, Ipv6Addr};

const SYNTAX: &str = "ERROR: Invalid argument/option.\r\nType \"SYSTEMINFO /?\" for usage.";

/// `MEMORYSTATUSEX`.
#[repr(C)]
#[derive(Default)]
struct Memory {
    size: u32,
    load: u32,
    total: u64,
    available: u64,
    total_page: u64,
    available_page: u64,
    others: [u64; 3],
}

/// `TIME_ZONE_INFORMATION`.
#[repr(C)]
struct Zone {
    bias: i32,
    standard_name: [u16; 32],
    others: [u16; 52],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalMemoryStatusEx(memory: *mut Memory) -> i32;
    fn GetTickCount64() -> u64;
    fn GetSystemTimeAsFileTime(time: *mut u64);
    fn GetTimeZoneInformation(zone: *mut Zone) -> u32;
    fn GetComputerNameExW(kind: u32, name: *mut u16, size: *mut u32) -> i32;
    fn GetSystemDirectoryW(path: *mut u16, size: u32) -> u32;
    fn GetWindowsDirectoryW(path: *mut u16, size: u32) -> u32;
    fn GetUserDefaultLocaleName(name: *mut u16, size: i32) -> i32;
}

const _: () = assert!(size_of::<Memory>() == 64 && size_of::<Zone>() == 172);

fn registry(place: &str, name: &str) -> Option<String> {
    let value = Path::parse(place)?.open(READ).ok()?.value(name).ok()?;
    let text = until_null(&units(&value.data));
    (!text.is_empty()).then(|| text.trim().to_owned())
}

fn megabytes(bytes: u64) -> String {
    let text = (bytes >> 20).to_string();
    let mut grouped = String::new();
    for (index, digit) in text.chars().enumerate() {
        if index > 0 && (text.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped + " MB"
}

/// The name the processor gives itself.
fn processor() -> String {
    const NAME: u32 = 0x8000_0002;
    let parts = (NAME..NAME + 3).flat_map(|leaf| {
        let found = __cpuid(leaf);
        [found.eax, found.ebx, found.ecx, found.edx]
    });
    let bytes: Vec<u8> = parts
        .flat_map(u32::to_le_bytes)
        .take_while(|&byte| byte != 0)
        .collect();
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

/// Each thing with its lines.
fn collect() -> Vec<(&'static str, Vec<String>)> {
    const HARDWARE: &str = r"HKLM\HARDWARE\DESCRIPTION\System";
    let text = |fill: &dyn Fn(&mut [u16; 260])| {
        let mut text = [0; 260];
        fill(&mut text);
        until_null(&text)
    };
    let unknown = || "N/A".to_owned();
    let mut memory = Memory {
        size: size_of::<Memory>() as u32,
        ..Memory::default()
    };
    let mut now = 0;
    // SAFETY: it is a structure of plain numbers.
    let mut zone: Zone = unsafe { std::mem::zeroed() };
    // SAFETY: the pointers are valid during the calls, and the sizes are theirs.
    let (host, system, windows, locale, up) = unsafe {
        GlobalMemoryStatusEx(&mut memory);
        GetSystemTimeAsFileTime(&mut now);
        GetTimeZoneInformation(&mut zone);
        (
            text(&|text| {
                let mut size = 260;
                GetComputerNameExW(0, text.as_mut_ptr(), &mut size);
            }),
            text(&|text| _ = GetSystemDirectoryW(text.as_mut_ptr(), 260)),
            text(&|text| _ = GetWindowsDirectoryW(text.as_mut_ptr(), 260)),
            text(&|text| _ = GetUserDefaultLocaleName(text.as_mut_ptr(), 260)),
            GetTickCount64(),
        )
    };
    let boot = folders::date(now.saturating_sub(up * 10_000)).replacen("  ", ", ", 1);
    let count = std::thread::available_parallelism().map_or(1, usize::from);
    let zone_name = until_null(&zone.standard_name);
    let east = -zone.bias;
    let sign = if east < 0 { '-' } else { '+' };
    let zone = format!(
        "(UTC{sign}{:02}:{:02}) {zone_name}",
        east.abs() / 60,
        east.abs() % 60
    );
    let used = memory.total_page.saturating_sub(memory.available_page);
    let (major, minor, build) = ordenes::version();
    let mut all = vec![
        ("Host Name", vec![host]),
        ("OS Name", vec!["mi-os".to_owned()]),
        (
            "OS Version",
            vec![format!(
                "{} (compatible with Windows {major}.{minor}.{build})",
                env!("CARGO_PKG_VERSION")
            )],
        ),
        ("Registered Owner", vec![words::variable("USERNAME")]),
        ("System Boot Time", vec![boot]),
        (
            "System Manufacturer",
            vec![
                registry(&format!(r"{HARDWARE}\BIOS"), "SystemManufacturer")
                    .unwrap_or_else(unknown),
            ],
        ),
        (
            "System Model",
            vec![
                registry(&format!(r"{HARDWARE}\BIOS"), "SystemProductName").unwrap_or_else(unknown),
            ],
        ),
        ("System Type", vec!["x64-based PC".to_owned()]),
        (
            "Processor(s)",
            vec![
                format!("{count} Processor(s) Installed."),
                format!("[01]: {}", processor()),
            ],
        ),
        ("Windows Directory", vec![windows]),
        ("System Directory", vec![system]),
        ("System Locale", vec![locale]),
        ("Time Zone", vec![zone]),
        ("Total Physical Memory", vec![megabytes(memory.total)]),
        (
            "Available Physical Memory",
            vec![megabytes(memory.available)],
        ),
        (
            "Virtual Memory: Max Size",
            vec![megabytes(memory.total_page)],
        ),
        (
            "Virtual Memory: Available",
            vec![megabytes(memory.available_page)],
        ),
        ("Virtual Memory: In Use", vec![megabytes(used)]),
    ];
    // Only mi-os tells this.
    if let Ok(Some(card)) = ordenes::network::information() {
        let mut lines = vec!["1 NIC(s) Installed.".to_owned()];
        lines.push(format!("[01]: {}", ordenes::network::name(&card.settings)));
        let mut addresses = Vec::new();
        if card.address != [0; 4] {
            addresses.push(Ipv4Addr::from(card.address).to_string());
        }
        let long = card.long.addresses.iter().filter(|one| one.length != 0);
        addresses.extend(long.map(|one| Ipv6Addr::from(one.address).to_string()));
        lines.push("      IP address(es)".to_owned());
        for (index, address) in addresses.iter().enumerate() {
            lines.push(format!("      [{:02}]: {address}", index + 1));
        }
        all.push(("Network Card(s)", lines));
    }
    all
}

pub fn run(arguments: &[String]) -> Result<u8> {
    let bad = || failure(1, SYNTAX);
    let line = Line::parse(arguments, &["fo=", "nh"], false, |_| bad())?;
    if !line.rest.is_empty() {
        return Err(bad());
    }
    let all = collect();
    let mut output = Output::new();
    let row = |cells: Vec<String>| {
        let cells: Vec<String> = cells.iter().map(|cell| format!("\"{cell}\"")).collect();
        cells.join(",")
    };
    match line.value("fo").unwrap_or("list").to_lowercase().as_str() {
        "list" if !line.has("nh") => {
            output.line("");
            for (name, lines) in &all {
                for (index, text) in lines.iter().enumerate() {
                    let name = if index == 0 {
                        format!("{name}:")
                    } else {
                        String::new()
                    };
                    output.line(format!("{name:<27}{text}").trim_end());
                }
            }
        }
        // The table would not fit on any screen: it is also given separated by commas.
        "csv" | "table" => {
            if !line.has("nh") {
                output.line(&row(all
                    .iter()
                    .map(|(name, _)| (*name).to_owned())
                    .collect()));
            }
            let join = |(_, lines): &(_, Vec<String>)| {
                lines
                    .iter()
                    .map(|one| one.trim())
                    .collect::<Vec<_>>()
                    .join(",")
            };
            output.line(&row(all.iter().map(join).collect()));
        }
        _ => return Err(bad()),
    }
    Ok(0)
}
