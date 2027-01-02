//! Being told that something has been plugged in: `CM_Register_Notification`, and `WM_DEVICECHANGE` for
//! who asks for it and for all the windows. `xtask` plugs in a stick and takes it out. In Windows they
//! read the registry, so it is only for windrost: it must never be compared with Windows.

#![allow(non_snake_case)]

use std::fs;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// `GUID_DEVINTERFACE_DISK`.
const DISK: Guid = Guid(
    0x53F5_6307,
    0xB6BF,
    0x11D0,
    [0x94, 0xF2, 0x00, 0xA0, 0xC9, 0x1E, 0xFB, 0x8B],
);
const DEVICE_CHANGE: u32 = 0x219;

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Guid(u32, u16, u16, [u8; 8]);

/// `CM_NOTIFY_FILTER`.
#[repr(C)]
struct Filter {
    size: u32,
    flags: u32,
    kind: u32,
    reserved: u32,
    class: Guid,
    rest: [u8; 384],
}

/// `DEV_BROADCAST_DEVICEINTERFACE_W`.
#[repr(C)]
struct Interface {
    size: u32,
    kind: u32,
    reserved: u32,
    class: Guid,
    name: [u16; 1],
}

#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(usize, u32, usize, isize) -> isize,
    extra: [i32; 2],
    instance: usize,
    icon: usize,
    cursor: usize,
    background: usize,
    menu: usize,
    name: *const u16,
}

type Callback = unsafe extern "system" fn(u64, usize, u32, *const u32, u32) -> u32;

#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Register_Notification(
        filter: *const Filter,
        context: usize,
        callback: Callback,
        notification: *mut u64,
    ) -> u32;
    fn CM_Unregister_Notification(notification: u64) -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        owner: usize,
        menu: usize,
        instance: usize,
        parameter: usize,
    ) -> usize;
    fn DefWindowProcW(window: usize, message: u32, first: usize, second: isize) -> isize;
    fn DispatchMessageW(message: *const [u64; 6]) -> isize;
    fn PeekMessageW(message: *mut [u64; 6], window: usize, first: u32, last: u32, how: u32) -> i32;
    fn RegisterClassW(class: *const Class) -> u16;
    fn RegisterDeviceNotificationW(window: usize, what: *const Interface, flags: u32) -> u64;
    fn UnregisterDeviceNotification(notification: u64) -> i32;
}

/// What has been told since the last time, each thing once.
static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());
static CALLS: AtomicU32 = AtomicU32::new(0);

fn note(what: String) {
    let mut told = TOLD.lock().unwrap();
    if !told.contains(&what) {
        told.push(what);
    }
}

unsafe fn text(start: *const u16) -> String {
    // SAFETY: the caller guarantees that it ends in a null.
    unsafe {
        let length = (0..).take_while(|&at| *start.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(start, length))
    }
}

fn is_usb(path: &str) -> bool {
    path.to_ascii_lowercase().starts_with(r"\\?\usb")
}

unsafe extern "system" fn called(
    _: u64,
    context: usize,
    action: u32,
    data: *const u32,
    size: u32,
) -> u32 {
    CALLS.fetch_add(1, Relaxed);
    // SAFETY: it is a `CM_NOTIFY_EVENT_DATA` of an interface.
    unsafe {
        let class = data.add(2).cast::<Guid>().read();
        let name = text(data.add(6).cast());
        let is_whole = size as usize >= 24 + 2 * (name.len() + 1);
        let is_right = context == 77 && class == DISK && is_whole && is_usb(&name);
        note(format!("cfgmgr32 {action}: {is_right}"));
    }
    0
}

unsafe extern "system" fn procedure(
    window: usize,
    message: u32,
    first: usize,
    second: isize,
) -> isize {
    const OF_A_VOLUME: u32 = 2;
    if message == DEVICE_CHANGE {
        if second == 0 {
            note(format!("ventana {first:#x}"));
        } else {
            // SAFETY: both kinds start the same, and have what each one says.
            unsafe {
                let what = second as *const u32;
                if *what.add(1) == OF_A_VOLUME {
                    note(format!("ventana {first:#x}: unidades {:#b}", *what.add(3)));
                } else {
                    let name = text(what.add(7).cast());
                    note(format!("ventana {first:#x}: interfaz {}", is_usb(&name)));
                }
            }
        }
        return 1;
    }
    // SAFETY: it is what has arrived.
    unsafe { DefWindowProcW(window, message, first, second) }
}

/// Attends the window until all of that has been told, or for too long.
fn wait_for(wanted: &[&str]) -> bool {
    let start = Instant::now();
    let is_there = |one: &&str| TOLD.lock().unwrap().iter().any(|told| told == one);
    while !wanted.iter().all(|one| is_there(&one)) {
        if start.elapsed() > Duration::from_secs(40) {
            println!("solo ha llegado: {:?}", TOLD.lock().unwrap());
            return false;
        }
        let mut message = [0; 6];
        // SAFETY: the message is from here.
        unsafe {
            while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// With only some programs, the services are not open until somebody asks them something, and they are the
/// ones that tell the windows.
fn open_services() {
    let asked = std::process::Command::new("sc").arg("query").output();
    println!(
        "servicios: {}",
        asked.is_ok_and(|asked| asked.status.success())
    );
}

fn main() {
    if !fs::exists(r"C:\Windows\System32\zonas.txt").unwrap() {
        std::process::exit(2);
    }
    open_services();
    let name: Vec<u16> = "avisos\0".encode_utf16().collect();
    let class = Class {
        style: 0,
        procedure,
        extra: [0; 2],
        instance: 0,
        icon: 0,
        cursor: 0,
        background: 0,
        menu: 0,
        name: name.as_ptr(),
    };
    let filter = Filter {
        size: size_of::<Filter>() as u32,
        flags: 0,
        kind: 0,
        reserved: 0,
        class: DISK,
        rest: [0; 384],
    };
    let asked = Interface {
        size: size_of::<Interface>() as u32,
        kind: 5,
        reserved: 0,
        class: DISK,
        name: [0],
    };
    let (mut first, second);
    // SAFETY: the pointers are valid, and the texts end in a null.
    unsafe {
        RegisterClassW(&class);
        let title = name.as_ptr();
        let window = CreateWindowExW(0, title, title, 0, 0, 0, 50, 50, 0, 0, 0, 0);
        first = 0;
        let result = CM_Register_Notification(&filter, 77, called, &mut first);
        second = RegisterDeviceNotificationW(window, &asked, 0);
        println!("pedidos: {result} {} {}", first != 0, second != 0);
        let wrong = RegisterDeviceNotificationW(0x1234_5678, &asked, 0);
        println!("sin ventana: {wrong}");
    }
    println!("enchufar");
    let arrival = [
        "cfgmgr32 0: true",
        "ventana 0x7",
        "ventana 0x8000: unidades 0b1000",
        "ventana 0x8000: interfaz true",
    ];
    println!("llega: {}", wait_for(&arrival));
    TOLD.lock().unwrap().clear();
    println!("desenchufar");
    let removal = [
        "cfgmgr32 1: true",
        "ventana 0x7",
        "ventana 0x8004: unidades 0b1000",
        "ventana 0x8004: interfaz true",
    ];
    println!("se va: {}", wait_for(&removal));
    // SAFETY: they were given before.
    let results = unsafe {
        (
            CM_Unregister_Notification(first),
            UnregisterDeviceNotification(second),
        )
    };
    println!("dejar de pedirlos: {results:?}");
    TOLD.lock().unwrap().clear();
    let calls = CALLS.load(Relaxed);
    println!("enchufar otra vez");
    // The windows are told without asking.
    println!("vuelve: {}", wait_for(&["ventana 0x8000: unidades 0b1000"]));
    std::thread::sleep(Duration::from_secs(3));
    let told = TOLD.lock().unwrap();
    let is_silent =
        calls == CALLS.load(Relaxed) && !told.iter().any(|one| one.contains("interfaz"));
    println!("ya no se avisa: {is_silent}");
}
