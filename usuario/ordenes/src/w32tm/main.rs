//! `w32tm.exe`: sets the time over the network, with the options of the Windows one that make sense
//! without its service. What is chosen is kept where Windows does.

mod sntp;

use ordenes::registry::{Answer, Path, QWORD, READ, SZ, WRITE, wide};
use ordenes::{Result, failure, say};
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::{env, io};

const USAGE: &str = "\
Pone el reloj en hora por Internet.

  w32tm /resync [/computer:servidor]        lo pone en hora ahora
  w32tm /query /status                      dice qué está elegido y cuándo se puso en hora
  w32tm /config /syncfromflags:manual       lo pone en hora cada vez que se enciende
  w32tm /config /syncfromflags:no           no lo hace
  w32tm /config /manualpeerlist:servidor    elige a quién se pregunta";

/// What there is before anyone chooses: windrost does not call anyone without being asked.
const SERVER: &str = "time.cloudflare.com";
const PARAMETERS: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\W32Time\Parameters";
const CONFIG: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\W32Time\Config";
/// When it was last set, as a `FILETIME`.
const LAST: &str = "LastKnownGoodTime";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDateFormatW(l: u32, f: u32, t: *const Time, p: *const u16, to: *mut u16, n: i32) -> i32;
    fn GetTimeFormatW(l: u32, f: u32, t: *const Time, p: *const u16, to: *mut u16, n: i32) -> i32;
    fn FileTimeToSystemTime(units: *const i64, time: *mut Time) -> i32;
    fn SystemTimeToTzSpecificLocalTime(zone: *const u8, from: *const Time, to: *mut Time) -> i32;
    fn GetSystemTimePreciseAsFileTime(units: *mut i64);
    fn SetSystemTime(time: *const Time) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SendNotifyMessageW(window: usize, message: u32, w: usize, l: isize) -> i32;
}

/// `SYSTEMTIME`.
type Time = [u16; 8];

fn now() -> i64 {
    let mut units = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { GetSystemTimePreciseAsFileTime(&mut units) };
    units
}

fn read(key: &str, name: &str) -> Answer<Vec<u8>> {
    let path = Path::parse(key).expect("the path is right");
    Ok(path.open(READ)?.value(name)?.data)
}

fn read_text(key: &str, name: &str) -> Option<String> {
    let data = read(key, name).ok()?;
    let units = data
        .chunks(2)
        .map(|pair| pair[0] as u16 | (*pair.get(1).unwrap_or(&0) as u16) << 8);
    let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
    Some(String::from_utf16_lossy(&units))
}

fn write(key: &str, name: &str, kind: u32, data: &[u8]) -> Result {
    let path = Path::parse(key).expect("the path is right");
    let saved = path
        .create(WRITE)
        .and_then(|(key, _)| key.set(name, kind, data));
    saved.map_err(|error| io::Error::from_raw_os_error(error as i32).into())
}

fn write_text(name: &str, text: &str) -> Result {
    let data: Vec<u8> = wide(text).into_iter().flat_map(u16::to_le_bytes).collect();
    write(PARAMETERS, name, SZ, &data)
}

fn is_automatic() -> bool {
    read_text(PARAMETERS, "Type").is_some_and(|kind| kind.eq_ignore_ascii_case("NTP"))
}

/// The first of the list. Windows writes some options after it: `servidor,0x9`.
fn server() -> String {
    let list = read_text(PARAMETERS, "NtpServer").unwrap_or_default();
    match first_server(&list) {
        "" => SERVER.into(),
        first => first.into(),
    }
}

fn first_server(list: &str) -> &str {
    let first = list.split_whitespace().next().unwrap_or_default();
    first.split(',').next().unwrap_or_default()
}

/// Sets the time, tells the programs and returns how much it was off, in units of 100 ns.
fn synchronize(server: &str) -> Result<i64> {
    const EVERYONE: usize = 0xFFFF;
    const TIME_CHANGE: u32 = 0x1E;
    let offset = sntp::ask(server, now)?;
    let new = now() + offset;
    let mut time = Time::default();
    // SAFETY: the pointers are valid during the calls, and the message carries none.
    unsafe {
        FileTimeToSystemTime(&new, &mut time);
        if SetSystemTime(&time) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        SendNotifyMessageW(EVERYONE, TIME_CHANGE, 0, 0);
    }
    write(CONFIG, LAST, QWORD, &new.to_le_bytes())?;
    Ok(offset)
}

/// At power-on. The network takes a while, and nobody reads what it says.
fn at_startup() {
    const PATIENCE: Duration = Duration::from_secs(180);
    const PAUSE: Duration = Duration::from_secs(5);
    let start = Instant::now();
    while is_automatic() && synchronize(&server()).is_err() && start.elapsed() < PATIENCE {
        sleep(PAUSE);
    }
}

fn local(units: i64) -> String {
    const USER: u32 = 0x400;
    let (mut universal, mut time) = (Time::default(), Time::default());
    let (mut date, mut hour) = ([0; 80], [0; 80]);
    let none = std::ptr::null();
    // SAFETY: the pointers are valid during the calls, and the room is given.
    unsafe {
        FileTimeToSystemTime(&units, &mut universal);
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &universal, &mut time);
        GetDateFormatW(USER, 0, &time, none, date.as_mut_ptr(), 80);
        GetTimeFormatW(USER, 0, &time, none, hour.as_mut_ptr(), 80);
    }
    let text = |units: &[u16]| ordenes::registry::until_null(units);
    format!("{} {}", text(&date), text(&hour))
}

fn status() {
    let last = read(CONFIG, LAST).ok();
    let last = last.and_then(|data| Some(i64::from_le_bytes(data.try_into().ok()?)));
    say!("Servidor: {}", server());
    say!("Al encender: {}", if is_automatic() { "sí" } else { "no" });
    say!("Última vez: {}", last.map_or("nunca".into(), local));
}

/// What goes after the name of an option: `/computer:uno`.
fn option<'a>(arguments: &'a [String], name: &str) -> Option<&'a str> {
    let mut values = arguments.iter().filter_map(|argument| {
        let (own, value) = argument.split_once(':')?;
        own.eq_ignore_ascii_case(name).then_some(value)
    });
    values.next()
}

fn configure(arguments: &[String]) -> Result {
    let servers = option(arguments, "/manualpeerlist");
    let from = option(arguments, "/syncfromflags").map(str::to_lowercase);
    let kind = match from.as_deref() {
        Some("manual") => Some("NTP"),
        Some("no") => Some("NoSync"),
        None if servers.is_some() => None,
        _ => return Err(failure(1, USAGE)),
    };
    if let Some(servers) = servers {
        if first_server(servers).is_empty() {
            return Err(failure(1, USAGE));
        }
        write_text("NtpServer", servers)?;
    }
    if let Some(kind) = kind {
        write_text("Type", kind)?;
    }
    Ok(())
}

fn run(arguments: &[String]) -> Result<u8> {
    let order = arguments.first().map(|order| order.to_lowercase());
    match order.as_deref() {
        Some("/resync") => {
            ordenes::elevation::need()?;
            let chosen = option(arguments, "/computer").map(String::from);
            let offset = synchronize(&chosen.unwrap_or_else(server))?;
            say!("En hora. Se ha movido {}.", describe(offset));
        }
        Some("/query") => status(),
        Some("/config") => {
            ordenes::elevation::need()?;
            configure(arguments)?;
            status();
        }
        Some("/arranque") => at_startup(),
        Some("/?") => say!("{USAGE}"),
        _ => return Err(failure(1, USAGE)),
    }
    Ok(0)
}

/// In seconds, with thousandths and a comma.
fn describe(offset: i64) -> String {
    const PER_MS: i64 = 10_000;
    let sign = if offset < 0 { "-" } else { "+" };
    let ms = offset.abs() / PER_MS;
    format!("{sign}{},{:03} s", ms / 1000, ms % 1000)
}

fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    ordenes::report(run(&arguments)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers() {
        assert_eq!(first_server("time.windows.com,0x9"), "time.windows.com");
        assert_eq!(first_server("uno,0x1 dos,0x2"), "uno");
        assert_eq!(first_server(" "), "");
    }

    #[test]
    fn options() {
        let arguments = ["/config".into(), "/ManualPeerList:a b".into()];
        assert_eq!(option(&arguments, "/manualpeerlist"), Some("a b"));
        assert_eq!(option(&arguments, "/syncfromflags"), None);
    }

    #[test]
    fn offsets() {
        assert_eq!(describe(-15_000_000), "-1,500 s");
        assert_eq!(describe(70_000), "+0,007 s");
    }
}
