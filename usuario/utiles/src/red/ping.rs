//! `ping` and `tracert`: they send echoes and time what comes back.

use crate::names::{V4, V6, resolve, reverse, socket_address};
use ordenes::line::Line;
use ordenes::{Failure, Result, failure, print, say};
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

type Handle = *mut c_void;

/// `IP_OPTION_INFORMATION`.
#[repr(C)]
struct Options {
    hops: u8,
    service: u8,
    flags: u8,
    size: u8,
    data: *const u8,
}

#[link(name = "iphlpapi")]
unsafe extern "system" {
    fn IcmpCreateFile() -> Handle;
    fn Icmp6CreateFile() -> Handle;
    fn IcmpCloseHandle(handle: Handle) -> i32;
    fn IcmpSendEcho(
        handle: Handle,
        to: u32,
        data: *const u8,
        size: u16,
        options: *const Options,
        reply: *mut c_void,
        reply_size: u32,
        time: u32,
    ) -> u32;
    fn Icmp6SendEcho2(
        handle: Handle,
        event: Handle,
        routine: *const c_void,
        context: *const c_void,
        from: *const u8,
        to: *const u8,
        data: *const u8,
        size: u16,
        options: *const Options,
        reply: *mut c_void,
        reply_size: u32,
        time: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
}

const SUCCESS: u32 = 0;
const TIMED_OUT: u32 = 11010;
const EXPIRED: u32 = 11013;

/// Control-C has been pressed: what there is so far is shown.
static STOPPED: AtomicBool = AtomicBool::new(false);

extern "system" fn stop(_event: u32) -> i32 {
    // The second time, it ends for good.
    !STOPPED.swap(true, Ordering::Relaxed) as i32
}

struct Echo {
    status: u32,
    from: IpAddr,
    /// In milliseconds.
    time: u32,
    /// How many hops it had left. IPv6 does not tell.
    hops: Option<u8>,
    size: usize,
}

struct Icmp {
    handle: Handle,
    to: IpAddr,
    scope: u32,
}

impl Drop for Icmp {
    fn drop(&mut self) {
        // SAFETY: `new` opened it.
        unsafe { IcmpCloseHandle(self.handle) };
    }
}

impl Icmp {
    fn new(to: IpAddr, scope: u32) -> Result<Self> {
        // SAFETY: they have no requirements.
        let handle = unsafe {
            match to {
                IpAddr::V4(_) => IcmpCreateFile(),
                IpAddr::V6(_) => Icmp6CreateFile(),
            }
        };
        match handle.addr() {
            0 | usize::MAX => Err(failure(1, "Unable to contact IP driver. General failure.")),
            _ => Ok(Self { handle, to, scope }),
        }
    }

    fn send(&self, size: usize, hops: u8, whole: bool, time: u32) -> Echo {
        const DO_NOT_FRAGMENT: u8 = 2;
        // The letters `ping` always sends.
        let data: Vec<u8> = (0..size).map(|index| b'a' + (index % 23) as u8).collect();
        let options = Options {
            hops,
            service: 0,
            flags: if whole { DO_NOT_FRAGMENT } else { 0 },
            size: 0,
            data: ptr::null(),
        };
        // Aligned, and with room for the header, the data and an error.
        let mut reply = vec![0_u64; (size + 128) / 8 + 1];
        let room = size_of_val(&reply[..]) as u32;
        // SAFETY: the pointers are valid during the call, and the sizes are theirs.
        let (count, error) = unsafe {
            let count = match self.to {
                IpAddr::V4(to) => IcmpSendEcho(
                    self.handle,
                    u32::from_le_bytes(to.octets()),
                    data.as_ptr(),
                    size as u16,
                    &options,
                    reply.as_mut_ptr().cast(),
                    room,
                    time,
                ),
                IpAddr::V6(_) => Icmp6SendEcho2(
                    self.handle,
                    ptr::null_mut(),
                    ptr::null(),
                    ptr::null(),
                    socket_address(Ipv6Addr::UNSPECIFIED.into(), 0).0.as_ptr(),
                    socket_address(self.to, self.scope).0.as_ptr(),
                    data.as_ptr(),
                    size as u16,
                    &options,
                    reply.as_mut_ptr().cast(),
                    room,
                    time,
                ),
            };
            (count, GetLastError())
        };
        let mut echo = Echo {
            status: if error == 0 { TIMED_OUT } else { error },
            from: self.to,
            time: 0,
            hops: None,
            size,
        };
        let bytes: Vec<u8> = reply.iter().flat_map(|part| part.to_le_bytes()).collect();
        let number = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        match self.to {
            _ if count == 0 => {}
            // `ICMP_ECHO_REPLY`.
            IpAddr::V4(_) => {
                echo.from = Ipv4Addr::from([bytes[0], bytes[1], bytes[2], bytes[3]]).into();
                echo.status = number(4);
                echo.time = number(8);
                echo.size = (number(12) & 0xFFFF) as usize;
                echo.hops = Some(bytes[24]);
            }
            // `ICMPV6_ECHO_REPLY`: a packed address of 26 bytes, the status and the time.
            IpAddr::V6(_) => {
                let from: [u8; 16] = bytes[6..22].try_into().unwrap_or_default();
                echo.from = Ipv6Addr::from(from).into();
                echo.status = number(28);
                echo.time = number(32);
            }
        }
        echo
    }
}

/// What a status means.
fn meaning(status: u32) -> &'static str {
    match status {
        11002 => "Destination net unreachable.",
        11003 => "Destination host unreachable.",
        11004 => "Destination protocol unreachable.",
        11005 => "Destination port unreachable.",
        11006 => "No resources.",
        11009 => "Packet needs to be fragmented but DF set.",
        TIMED_OUT => "Request timed out.",
        EXPIRED => "TTL expired in transit.",
        11014 => "TTL expired during reassembly.",
        11050 => "General failure.",
        // It never left: there is no way there.
        1231 | 1232 | 10051 | 10065 => "PING: transmit failed. General failure.",
        _ => "General failure.",
    }
}

fn time(milliseconds: u32) -> String {
    match milliseconds {
        0 => "<1ms".to_owned(),
        time => format!("={time}ms"),
    }
}

/// `name [address]`, or only the address.
fn title(host: &str, address: IpAddr, reversed: bool) -> String {
    let name = match host.parse::<IpAddr>().is_ok() {
        true if reversed => reverse(address),
        true => None,
        false => Some(host.to_owned()),
    };
    match name {
        Some(name) => format!("{name} [{address}]"),
        None => address.to_string(),
    }
}

fn version(line: &Line) -> Option<u16> {
    match (line.has("4"), line.has("6")) {
        (true, _) => Some(V4),
        (_, true) => Some(V6),
        _ => None,
    }
}

/// The number after a switch, within limits.
fn number(line: &Line, name: &str, default: u32, least: u32, most: u32) -> Result<u32> {
    let Some(text) = line.value(name) else {
        return Ok(default);
    };
    let number = text
        .parse()
        .ok()
        .filter(|number| (least..=most).contains(number));
    let bad = || {
        failure(
            1,
            format!("Bad value for option -{name}, valid range is from {least} to {most}."),
        )
    };
    number.ok_or_else(bad)
}

pub fn ping(arguments: &[String]) -> Result<u8> {
    let known = [
        "t", "a", "n=", "l=", "f", "i=", "v=", "w=", "4", "6", "s=", "p",
    ];
    let bad = |argument: &str| failure(1, format!("Bad option {argument}."));
    let line = Line::parse(arguments, &known, true, bad)?;
    let [host] = &line.rest[..] else {
        return Err(match line.rest.get(1) {
            Some(other) => failure(1, format!("Bad parameter {other}.")),
            None => failure(1, "IP address must be specified."),
        });
    };
    let count = number(&line, "n", 4, 1, u32::MAX)?;
    let size = number(&line, "l", 32, 0, 65500)? as usize;
    let hops = number(&line, "i", 128, 1, 255)? as u8;
    let wait = number(&line, "w", 4000, 1, u32::MAX)?;
    let missing = || {
        let text = format!(
            "Ping request could not find host {host}. Please check the name and try again."
        );
        failure(1, text)
    };
    let (address, scope) = resolve(host, version(&line)).ok_or_else(missing)?;
    let icmp = Icmp::new(address, scope)?;
    // SAFETY: the function only changes an atomic.
    unsafe { SetConsoleCtrlHandler(stop, 1) };
    say!("");
    say!(
        "Pinging {} with {size} bytes of data:",
        title(host, address, line.has("a"))
    );
    let (mut sent, mut times) = (0_u32, Vec::new());
    while line.has("t") || sent < count {
        let start = Instant::now();
        let echo = icmp.send(size, hops, line.has("f"), wait);
        if STOPPED.load(Ordering::Relaxed) {
            break;
        }
        sent += 1;
        let from = echo.from;
        match (echo.status, echo.hops) {
            (SUCCESS, Some(hops)) => {
                say!(
                    "Reply from {from}: bytes={} time{} TTL={hops}",
                    echo.size,
                    time(echo.time)
                );
            }
            (SUCCESS, None) => say!("Reply from {from}: time{}", time(echo.time)),
            (status @ (11002..=11005 | 11009 | EXPIRED | 11014), _) => {
                say!("Reply from {from}: {}", meaning(status));
            }
            (status, _) => say!("{}", meaning(status)),
        }
        if echo.status == SUCCESS {
            times.push(echo.time);
        }
        let is_last = !line.has("t") && sent == count;
        while !is_last
            && start.elapsed() < Duration::from_secs(1)
            && !STOPPED.load(Ordering::Relaxed)
        {
            sleep(Duration::from_millis(20));
        }
    }
    let received = times.len() as u32;
    let lost = sent - received;
    say!("");
    say!("Ping statistics for {address}:");
    let percent = (lost * 100).checked_div(sent).unwrap_or(0);
    say!("    Packets: Sent = {sent}, Received = {received}, Lost = {lost} ({percent}% loss),");
    if let (Some(least), Some(most)) = (times.iter().min(), times.iter().max()) {
        let average = times.iter().map(|&time| time as u64).sum::<u64>() / times.len() as u64;
        say!("Approximate round trip times in milli-seconds:");
        say!("    Minimum = {least}ms, Maximum = {most}ms, Average = {average}ms");
    }
    Ok(times.is_empty() as u8)
}

pub fn tracert(arguments: &[String]) -> Result<u8> {
    let bad = |argument: &str| -> Failure {
        failure(1, format!("{argument} is not a valid command option."))
    };
    let line = Line::parse(arguments, &["d", "h=", "w=", "4", "6"], true, bad)?;
    let [host] = &line.rest[..] else {
        return Err(failure(1, "A target name or address must be specified."));
    };
    let most = number(&line, "h", 30, 1, 255)? as u8;
    let wait = number(&line, "w", 4000, 1, u32::MAX)?;
    let missing = || failure(1, format!("Unable to resolve target system name {host}."));
    let (address, scope) = resolve(host, version(&line)).ok_or_else(missing)?;
    let icmp = Icmp::new(address, scope)?;
    say!("");
    let names = !line.has("d");
    let title = title(host, address, names);
    say!("Tracing route to {title}");
    say!("over a maximum of {most} hops:");
    say!("");
    for hops in 1..=most {
        print(format_args!("{hops:>3} "));
        let mut last = None;
        for _ in 0..3 {
            let echo = icmp.send(64, hops, false, wait);
            match echo.status {
                SUCCESS | EXPIRED if echo.time == 0 => print(format_args!("   <1 ms ")),
                SUCCESS | EXPIRED => print(format_args!("{:>5} ms ", echo.time)),
                _ => print(format_args!("    *    ")),
            }
            if echo.status != TIMED_OUT {
                last = Some(echo);
            }
        }
        let Some(last) = last else {
            say!(" Request timed out.");
            continue;
        };
        let place = match reverse(last.from).filter(|_| names) {
            Some(name) => format!("{name} [{}]", last.from),
            None => last.from.to_string(),
        };
        match last.status {
            EXPIRED => say!(" {place}"),
            SUCCESS => {
                say!(" {place}");
                say!("");
                say!("Trace complete.");
                return Ok(0);
            }
            status => {
                say!(" {place}  reports: {}", meaning(status));
                say!("");
                say!("Trace complete.");
                return Ok(0);
            }
        }
    }
    say!("");
    say!("Trace complete.");
    Ok(0)
}
