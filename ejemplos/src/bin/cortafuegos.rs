//! Firewall test. Only on windrost: it changes its rules, and on Windows they would be the user's.
//!
//! With no arguments it checks the rules with `netsh` and the languages of the window, and opens `firewall.exe` for
//! `cargo xtask test` to make one with the keyboard. With `servir <port>` it waits for connections
//! and greets them, for testing from outside.

use std::io::{self, Read, Write};
use std::mem::transmute;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::{Child, Command, ExitCode};
use std::ptr::null;
use std::time::Duration;
use std::{env, thread};

const FIREWALL: &str = r"C:\Windows\System32\firewall.exe";
/// Nobody has it: it is one of those for documentation.
const NOBODY: &str = "192.0.2.1:9";

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn FindWindowExW(parent: usize, after: usize, class: *const u16, title: *const u16) -> usize;
    fn GetWindowTextW(window: usize, text: *mut u16, size: i32) -> i32;
    fn PostMessageW(window: usize, message: u32, w: usize, l: isize) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const u8) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
    fn GetUserPreferredUILanguages(
        flags: u32,
        count: *mut u32,
        names: *mut u16,
        size: *mut u32,
    ) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Is there a firewall of ours to change?
fn is_mios() -> bool {
    // SAFETY: both names end in a null, and `ntdll.dll` is always loaded.
    unsafe {
        let library = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        GetProcAddress(library, c"NtSetFirewall".as_ptr().cast()) != 0
    }
}

/// What `netsh advfirewall` says, without the lines that are only decoration.
fn netsh(order: &str) -> io::Result<String> {
    let mut command = Command::new("netsh");
    let output = command.arg("advfirewall").args(order.split(' ')).output()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let lines = text.lines().map(str::trim);
    let lines = lines.filter(|line| !line.is_empty() && !line.starts_with("--"));
    Ok(lines.collect::<Vec<_>>().join("\n"))
}

fn connect(address: &str) -> Option<i32> {
    let address: SocketAddr = address.parse().unwrap();
    let result = TcpStream::connect_timeout(&address, Duration::from_millis(500));
    result.err()?.raw_os_error()
}

fn rules() -> io::Result<()> {
    println!("{}", netsh("show allprofiles")?);

    // Within the computer everything gets through, even without a rule.
    let listener = TcpListener::bind("0.0.0.0:0")?;
    let port = listener.local_addr()?.port();
    println!("propio: {:?}", connect(&format!("127.0.0.1:{port}")));

    let rule = "firewall add rule name=Fuera dir=out action=block protocol=tcp \
                remoteip=192.0.2.0/24 remoteport=9";
    println!("añadir: {}", netsh(rule)?);
    println!("prohibido: {:?}", connect(NOBODY));
    let blocked = netsh("show blocked")?;
    let is_noted = |line: &str| line.contains("Salida") && line.contains("192.0.2.1 puerto 9");
    println!("anotado: {}", blocked.lines().any(is_noted));
    netsh("firewall set rule name=fuera new enable=no")?;
    println!(
        "sin la regla se prohíbe: {}",
        connect(NOBODY) == Some(10013)
    );
    println!("quitar: {}", netsh("firewall delete rule name=fuera")?);
    Ok(())
}

/// Opens `firewall.exe` and waits for its window.
fn open() -> io::Result<(Child, usize)> {
    let mut program = Command::new(FIREWALL).spawn()?;
    let class = wide("MiOsFirewall");
    let window = loop {
        // SAFETY: the name ends in a null.
        let window = unsafe { FindWindowW(class.as_ptr(), null()) };
        if window != 0 {
            break window;
        }
        if let Some(status) = program.try_wait()? {
            let why = format!("el firewall se ha cerrado: {status}");
            return Err(io::Error::other(why));
        }
        thread::sleep(Duration::from_millis(20));
    };
    thread::sleep(Duration::from_millis(500));
    Ok((program, window))
}

/// Which text its button has, depending on the languages of the user.
fn languages() -> io::Result<()> {
    const BY_NAME: u32 = 8;
    const CLOSE: u32 = 0x10;
    // SAFETY: the names end in a null, and the sizes are those of the texts.
    unsafe {
        let library = GetModuleHandleA(c"kernel32.dll".as_ptr().cast());
        let choose = GetProcAddress(library, c"MiosSetUserLanguages".as_ptr().cast());
        assert!(choose != 0);
        let choose: extern "system" fn(*const u16) -> i32 = transmute(choose);
        let (mut own, mut count, mut size) = ([0; 512], 0, 512);
        let done = GetUserPreferredUILanguages(BY_NAME, &mut count, own.as_mut_ptr(), &mut size);
        assert!(done != 0);
        for names in ["en-US\0es-ES\0", "es-ES\0en-US\0"] {
            assert!(choose(wide(names).as_ptr()) != 0);
            let (mut program, window) = open()?;
            let button = FindWindowExW(window, 0, wide("Button").as_ptr(), null());
            let mut text = [0; 64];
            let size = GetWindowTextW(button, text.as_mut_ptr(), text.len() as i32);
            let text = String::from_utf16_lossy(&text[..size as usize]);
            println!(
                "{}: {text}",
                names.trim_end_matches('\0').replace('\0', ", ")
            );
            PostMessageW(window, CLOSE, 0, 0);
            program.wait()?;
        }
        assert!(choose(own.as_ptr()) != 0);
    }
    Ok(())
}

fn window() -> io::Result<()> {
    let (mut program, _) = open()?;
    println!("firewall abierto");
    println!("firewall cerrado: {}", program.wait()?);
    println!("{}", netsh("firewall show rule name=Juego")?);
    Ok(())
}

fn serve(port: &str) -> io::Result<()> {
    let listener = TcpListener::bind(format!("0.0.0.0:{port}"))?;
    println!("esperando");
    for connection in listener.incoming() {
        let mut connection = connection?;
        println!("ha llamado {}", connection.peer_addr()?);
        connection.write_all(b"hola\r\n")?;
        // Until the other end leaves or the firewall cuts it.
        thread::spawn(move || println!("fin: {:?}", connection.read(&mut [0; 16])));
    }
    Ok(())
}

fn main() -> ExitCode {
    // Before anything else: the Windows firewall is not touched.
    if !is_mios() {
        eprintln!("Esta prueba solo se puede hacer en windrost.");
        return ExitCode::from(2);
    }
    let arguments: Vec<String> = env::args().skip(1).collect();
    let result = match &arguments[..] {
        [] => rules().and_then(|()| languages()).and_then(|()| window()),
        [order, port] if order == "servir" => serve(port),
        _ => return ExitCode::from(2),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            println!("ha fallado: {problem}");
            ExitCode::FAILURE
        }
    }
}
