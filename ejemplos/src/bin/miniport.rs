//! Test of the drivers of network cards: `ndis_driver` drives the RTL8139 of QEMU, which has to be the
//! only card, and the network of windrost goes through it. At 10.0.2.100 there is someone who repeats
//! what is said (`boot.py --miniport`). It installs drivers and loads code in the kernel, so it is only
//! for windrost: it must never be among the ones that are compared with Windows.

#[allow(dead_code, reason = "the tests of `edu` use the rest")]
#[path = "../driver_question.rs"]
mod driver_question;
#[path = "../edu_device.rs"]
mod edu_device;

use edu_device::{Device, NO_DRIVER, WRONG, check};
use ordenes::devices;
use ordenes::drivers::{self, State};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpStream, UdpSocket};
use std::process::ExitCode;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use std::{fs, thread};

const fn order(number: u32) -> u32 {
    0x17 << 16 | number << 2
}
const COUNTS: u32 = order(0x800);
const CHECKS: u32 = order(0x801);
const HANG: u32 = order(0x802);

const FOLDER: &str = r"C:\Pruebas\miniport";
const INF: &str = r"C:\Pruebas\miniport\ndis_driver.inf";
const PATH: &str = r"\\.\WindrostNdis";
const ECHO: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 2, 100)), 7);
const OWN: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 2, 15));

/// What the driver counts, in its order.
#[derive(Debug, Clone, Copy)]
struct Counts {
    added: u32,
    started: u32,
    initialized: u32,
    restarted: u32,
    paused: u32,
    halted: u32,
    removed: u32,
    sent: u32,
    received: u32,
    returned: u32,
    resets: u32,
    filter: u32,
    written: u32,
    default: u32,
    wrong: u32,
    copied: u32,
}

fn counts() -> Counts {
    let device = Device::open(PATH).expect("the driver has its device");
    let mut data = [0; 64];
    let result = device.ask(COUNTS, &[], &mut data);
    assert_eq!(result, (0, 64));
    let mut numbers = data
        .as_chunks()
        .0
        .iter()
        .map(|&bytes| u32::from_le_bytes(bytes));
    let mut next = || numbers.next().unwrap();
    Counts {
        added: next(),
        started: next(),
        initialized: next(),
        restarted: next(),
        paused: next(),
        halted: next(),
        removed: next(),
        sent: next(),
        received: next(),
        returned: next(),
        resets: next(),
        filter: next(),
        written: next(),
        default: next(),
        wrong: next(),
        copied: next(),
    }
}

fn find() -> devices::Device {
    let mut all = devices::list(false).into_iter();
    all.find(|one| one.id.starts_with(r"PCI\VEN_10EC&DEV_8139&"))
        .expect("QEMU has to be opened with `-device rtl8139`")
}

/// The network takes a while to have an address.
fn connect() -> Option<TcpStream> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if let Ok(stream) = TcpStream::connect_timeout(&ECHO, Duration::from_secs(3)) {
            return Some(stream);
        }
        thread::sleep(Duration::from_millis(300));
    }
    None
}

/// What goes out comes back the same.
fn repeat(what: &str, size: usize) {
    let Some(mut stream) = connect() else {
        return check(what, "no connection", "the same");
    };
    let data: Vec<u8> = (0..size).map(|n| (n * 7 ^ n >> 9) as u8).collect();
    let mut back = vec![0; size];
    let mut output = stream.try_clone().unwrap();
    let sent = data.clone();
    let writer = thread::spawn(move || output.write_all(&sent).is_ok());
    _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let result = stream.read_exact(&mut back).map_err(|error| error.kind());
    _ = stream.shutdown(Shutdown::Both);
    let is_sent = writer.join().unwrap();
    check(what, (is_sent, result, back == data), (true, Ok(()), true));
}

/// Something asked to whoever has opened QEMU, and what should follow.
fn cable(what: &str, text: &str, is_there: bool) {
    println!("{text}");
    let start = Instant::now();
    let mut is_connected = !is_there;
    while is_connected != is_there && start.elapsed() < Duration::from_secs(30) {
        thread::sleep(Duration::from_millis(500));
        is_connected = TcpStream::connect_timeout(&ECHO, Duration::from_secs(2)).is_ok();
    }
    check(what, is_connected, is_there);
}

fn change(what: &str, state: State, problem: u32) {
    check(what, drivers::change(&find().id, state), Ok(()));
    check("its state", find().problem, problem);
}

fn main() -> ExitCode {
    driver_question::answer();
    let id = find().id;
    println!("{id}");
    check("without a driver", find().problem, NO_DRIVER);
    let result = TcpStream::connect_timeout(&ECHO, Duration::from_secs(2));
    check("there is no network", result.is_err(), true);
    _ = fs::create_dir_all(FOLDER);
    fs::write(INF, include_str!("../../ndis_driver/ndis_driver.inf")).unwrap();
    let driver = format!(r"{FOLDER}\ndis_driver.dll");
    fs::copy(r"C:\Pruebas\ndis_driver.dll", driver).unwrap();
    // What is in the store is installed when the computer starts: that has to have ended.
    let start = Instant::now();
    let result = loop {
        let result = drivers::update_with(0, &id, INF);
        if result.is_ok() || start.elapsed() > Duration::from_secs(20) {
            break result;
        }
        thread::sleep(Duration::from_millis(200));
    };
    check("installing it", result, Ok(false));
    check("its state", find().problem, 0);

    let now = counts();
    println!("{now:?}");
    let steps = [now.added, now.started, now.initialized, now.restarted];
    check("added, started and restarted", steps, [1; 4]);
    check("the settings", (now.written, now.default), (42, 1234));
    check("the filter", now.filter, 0xF);
    let mut wrong = [0; 4];
    let device = Device::open(PATH).expect("the driver has its device");
    check("the checks", device.ask(CHECKS, &[], &mut wrong), (0, 4));
    check("what is wrong", u32::from_le_bytes(wrong), 0);
    drop(device);

    repeat("a few bytes", 100);
    let socket = UdpSocket::bind("0.0.0.0:0").and_then(|socket| {
        socket.connect(ECHO)?;
        socket.local_addr()
    });
    check("the address", socket.ok().map(|one| one.ip()), Some(OWN));
    repeat("two million", 2_000_000);
    let several: Vec<_> = (0..4)
        .map(|_| thread::spawn(|| repeat("several at once", 200_000)))
        .collect();
    for one in several {
        one.join().unwrap();
    }

    cable("without a cable", "Desconecta el cable.", false);
    cable("with it again", "Conecta el cable.", true);

    let device = Device::open(PATH).expect("the driver has its device");
    check("it hangs", device.ask(HANG, &[], &mut []), (0, 0));
    drop(device);
    repeat("after hanging", 100_000);
    let now = counts();
    println!("{now:?}");
    check("how many times", now.resets, 1);
    let is_both = (1..now.sent).contains(&now.copied);
    check("copied, and from where they are", is_both, true);
    check(
        "it sends and receives",
        now.sent.min(now.received) > 1000,
        true,
    );
    check("what it receives comes back", now.returned, now.received);
    check("nothing is wrong", now.wrong, 0);

    for _ in 0..3 {
        change("disabling it", State::Disabled, 22);
        let result = Device::open(PATH).err();
        check("it is not there", result, Some(2));
        let result = TcpStream::connect_timeout(&ECHO, Duration::from_secs(2));
        check("nor is the network", result.is_err(), true);
        change("enabling it", State::Enabled, 0);
        repeat("again", 50_000);
    }
    change("restarting it", State::Restarted, 0);
    repeat("restarted", 50_000);
    let now = counts();
    println!("{now:?}");
    check("nothing is wrong", now.wrong, 0);
    let removed = drivers::remove("oem0.inf", true);
    check("removing it", removed, Ok(()));
    check("its state", find().problem, NO_DRIVER);
    println!("miniport: {} wrong", WRONG.load(Relaxed));
    ExitCode::from((WRONG.load(Relaxed) != 0) as u8)
}
