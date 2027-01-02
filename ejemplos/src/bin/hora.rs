//! Changes the time of the machine, by hand and over the network, and checks that it is kept on
//! reboot. Whom it asks is given as an argument: `cargo xtask test time-sync` answers with a day in
//! 2031. Only for windrost.

use std::net::UdpSocket;
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs, thread};

/// `SYSTEMTIME`.
type Time = [u16; 8];

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut Time);
    fn GetSystemTime(time: *mut Time);
    fn SetLocalTime(time: *const Time) -> i32;
    fn SetSystemTime(time: *const Time) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn ExitWindowsEx(what: u32, reason: u32) -> i32;
}

/// Year, month, day, hour and minute.
fn universal() -> String {
    let mut time = Time::default();
    // SAFETY: the pointer is valid during the call.
    unsafe { GetSystemTime(&mut time) };
    describe(&time)
}

fn describe([year, month, _, day, hour, minute, ..]: &Time) -> String {
    format!("{year}-{month}-{day} {hour}:{minute:02}")
}

fn order(arguments: &[&str]) -> String {
    let output = Command::new(r"C:\Windows\System32\w32tm.exe")
        .args(arguments)
        .output()
        .expect("no se abre w32tm");
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&text).trim().replace("\r\n", " | ");
    format!("{} {text}", output.status.code().unwrap_or(-1))
}

/// The card of the virtual machine takes five seconds to have a cable, and nothing gets out before.
fn wait_for_network() {
    const LIMIT: Duration = Duration::from_secs(60);
    let start = Instant::now();
    let is_out = || {
        let socket = UdpSocket::bind("0.0.0.0:0").unwrap();
        socket.connect("10.0.2.2:9").is_ok()
    };
    while !is_out() {
        if start.elapsed() > LIMIT {
            println!("sin red");
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn main() {
    const MARK: &str = r"C:\Temp\hora.txt";
    const REBOOT: u32 = 2;
    const POWER_OFF: u32 = 8;
    // Only the kernel of windrost starts programs from there.
    if !fs::exists(r"C:\Windows\System32\zonas.txt").unwrap() {
        std::process::exit(2);
    }
    if fs::exists(MARK).unwrap() {
        println!("tras reiniciar: {}", universal());
        println!("{}", order(&["/query", "/status"]));
        // SAFETY: it takes no pointers.
        unsafe { ExitWindowsEx(POWER_OFF, 0) };
        return;
    }
    let server = env::args().nth(1).expect("falta el servidor");
    println!("de fábrica: {}", order(&["/query", "/status"]));

    // In winter and in summer, which in Spain are one and two hours more.
    for month in [1, 7] {
        let mut time: Time = [2028, month, 0, 15, 12, 30, 0, 0];
        // SAFETY: the pointers are valid during the calls.
        let done = unsafe { SetLocalTime(&time) };
        println!("a mano, mes {month}: {done} {}", universal());
        // SAFETY: same as above.
        unsafe { GetLocalTime(&mut time) };
        println!("y aquí: {}", describe(&time));
    }
    for wrong in [[2028, 2, 0, 30, 0, 0, 0, 0], [1999, 1, 0, 1, 0, 0, 0, 0]] {
        // SAFETY: same as above.
        let done = unsafe { SetSystemTime(&wrong) };
        println!("imposible: {done} {}", universal());
    }

    wait_for_network();
    println!("nadie: {}", order(&["/resync", "/computer:10.0.2.2:1"]));
    println!("mal: {}", &order(&["/config"])[..1]);
    let list = format!("/manualpeerlist:{server},0x9");
    println!(
        "elegir: {}",
        order(&["/config", "/syncfromflags:manual", &list])
    );
    println!("red: {}", order(&["/resync"]));
    println!("ahora: {}", universal());
    fs::write(MARK, "").unwrap();
    // SAFETY: it takes no pointers. If it goes well, it does not return.
    unsafe { ExitWindowsEx(REBOOT, 0) };
}
