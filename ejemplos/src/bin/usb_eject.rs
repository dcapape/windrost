//! Ejecting a USB stick, with each of the ways that Windows programs have. Whoever runs the test
//! prepares it, and plugs it in and out when this says so: only for windrost, in a virtual machine.

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::ptr::{null, null_mut};
use std::thread::{self, sleep};
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);

/// `GUID_DEVINTERFACE_DISK`.
const DISK: Guid = Guid(
    0x53F5_6307,
    0xB6BF,
    0x11D0,
    [0x94, 0xF2, 0x00, 0xA0, 0xC9, 0x1E, 0xFB, 0x8B],
);

/// `SP_DEVICE_INTERFACE_DATA`, and `SP_DEVINFO_DATA`.
#[repr(C)]
struct Interface(u32, Guid, u32, u64);
#[repr(C)]
struct Info(u32, Guid, u32, u64);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn DeviceIoControl(
        handle: *mut c_void,
        order: u32,
        input: *const c_void,
        input_size: u32,
        output: *mut c_void,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn ReadDirectoryChangesW(
        folder: *mut c_void,
        buffer: *mut c_void,
        size: u32,
        with_folders: i32,
        filter: u32,
        count: *mut u32,
        operation: *mut c_void,
        routine: *const c_void,
    ) -> i32;
}

#[link(name = "setupapi")]
unsafe extern "system" {
    fn SetupDiGetClassDevsW(class: *const Guid, text: *const u16, window: u64, how: u32) -> u64;
    fn SetupDiEnumDeviceInterfaces(
        list: u64,
        info: *const Info,
        class: *const Guid,
        at: u32,
        target: *mut Interface,
    ) -> i32;
    fn SetupDiGetDeviceInterfaceDetailW(
        list: u64,
        from: *const Interface,
        target: *mut u32,
        size: u32,
        needed: *mut u32,
        info: *mut Info,
    ) -> i32;
    fn SetupDiDestroyDeviceInfoList(list: u64) -> i32;
}

#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Get_Parent(found: *mut u32, device: u32, flags: u32) -> u32;
    fn CM_Request_Device_EjectW(
        device: u32,
        veto: *mut u32,
        name: *mut u16,
        size: u32,
        flags: u32,
    ) -> u32;
}

const LOCK: u32 = 0x9_0018;
const UNLOCK: u32 = 0x9_001C;
const DISMOUNT: u32 = 0x9_0020;
const MEDIA_REMOVAL: u32 = 0x2D_4804;
const EJECT: u32 = 0x2D_4808;
const DEVICE_NUMBER: u32 = 0x2D_1080;
const QUERY_PROPERTY: u32 = 0x2D_1400;

fn wait(mut condition: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) {
        if condition() {
            return true;
        }
        sleep(Duration::from_millis(50));
    }
    false
}

fn is_there(letter: u8) -> bool {
    // SAFETY: it has no requirements.
    unsafe { GetLogicalDrives() >> (letter - b'A') & 1 != 0 }
}

/// The Windows error code of what has failed, or zero.
fn code<T>(result: std::io::Result<T>) -> i32 {
    result.map_or_else(|error| error.raw_os_error().unwrap_or(-1), |_| 0)
}

fn device(path: &str, can_change: bool) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    match can_change {
        true => options.read(true).write(true),
        false => options.access_mode(0),
    };
    options.open(path)
}

fn give(file: &File, order: u32, input: &[u8], output: &mut [u8]) -> i32 {
    let (from, to) = (input.as_ptr().cast(), output.as_mut_ptr().cast());
    let (size, room, mut done) = (input.len() as u32, output.len() as u32, 0);
    let handle = file.as_raw_handle();
    // SAFETY: both have those sizes.
    let worked =
        unsafe { DeviceIoControl(handle, order, from, size, to, room, &mut done, null_mut()) };
    match worked {
        0 => std::io::Error::last_os_error().raw_os_error().unwrap_or(-1),
        _ => 0,
    }
}

fn plain(file: &File, order: u32) -> i32 {
    give(file, order, &[], &mut [])
}

fn number(file: &File) -> Option<[u8; 12]> {
    let mut number = [0; 12];
    (give(file, DEVICE_NUMBER, &[], &mut number) == 0).then_some(number)
}

/// The disk of a drive among those that there are, as the programs that eject look for it.
fn disk_of(letter: char) -> Option<u32> {
    const PRESENT_INTERFACES: u32 = 0x12;
    const SIZE_OF_DETAIL: u32 = 8;
    let own = number(&device(&format!(r"\\.\{letter}:"), false).ok()?)?;
    // SAFETY: each structure has the size that it says.
    unsafe {
        let list = SetupDiGetClassDevsW(&DISK, null(), 0, PRESENT_INTERFACES);
        let mut found = None;
        for at in 0.. {
            let mut one = Interface(size_of::<Interface>() as u32, DISK, 0, 0);
            if SetupDiEnumDeviceInterfaces(list, null(), &DISK, at, &mut one) == 0 {
                break;
            }
            let mut detail = [0_u32; 256];
            detail[0] = SIZE_OF_DETAIL;
            let mut info = Info(size_of::<Info>() as u32, DISK, 0, 0);
            let (target, size) = (detail.as_mut_ptr(), size_of_val(&detail) as u32);
            if SetupDiGetDeviceInterfaceDetailW(list, &one, target, size, null_mut(), &mut info)
                == 0
            {
                continue;
            }
            let units = detail[1..]
                .iter()
                .flat_map(|&two| [two as u16, (two >> 16) as u16]);
            let path: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
            let other = device(&String::from_utf16_lossy(&path), false);
            if other.ok().and_then(|disk| number(&disk)) == Some(own) {
                found = Some(info.2);
                break;
            }
        }
        SetupDiDestroyDeviceInfoList(list);
        found
    }
}

/// What `CM_Request_Device_Eject` says, and why not.
fn eject_device(letter: char) -> Option<(u32, u32)> {
    let disk = disk_of(letter)?;
    let (mut parent, mut veto) = (0, 0);
    // SAFETY: they are numbers from here.
    unsafe {
        if CM_Get_Parent(&mut parent, disk, 0) != 0 {
            return None;
        }
        let result = CM_Request_Device_EjectW(parent, &mut veto, null_mut(), 0, 0);
        Some((result, veto))
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterDeviceNotificationW(window: u64, what: *const u32, flags: u32) -> u64;
    fn UnregisterDeviceNotification(notification: u64) -> i32;
}

/// Opens the root as the file managers do, which ask to be told before the drive goes away.
fn told() -> (File, u64) {
    const BACKUP: u32 = 0x0200_0000;
    const LIST: u32 = 1;
    const SIZE: u32 = 56;
    const OF_A_HANDLE: u32 = 6;
    let mut options = OpenOptions::new();
    let options = options.access_mode(LIST).custom_flags(BACKUP);
    let root = options.open(r"D:\").unwrap();
    let handle = root.as_raw_handle() as u64;
    let mut what = [0; SIZE as usize / 4];
    what[..6].copy_from_slice(&[
        SIZE,
        OF_A_HANDLE,
        0,
        0,
        handle as u32,
        (handle >> 32) as u32,
    ]);
    // SAFETY: it has the size that it says.
    (root, unsafe {
        RegisterDeviceNotificationW(0, what.as_ptr(), 0)
    })
}

fn plug(what: &str) {
    println!("{what}");
    println!(
        "llega: {}",
        wait(|| fs::exists(r"D:\hola.txt").unwrap_or(false))
    );
}

fn main() {
    // Only the kernel of windrost starts programs from there.
    if !fs::exists(r"C:\Windows\System32\zonas.txt").unwrap() {
        std::process::exit(2);
    }
    let system = device(r"\\.\C:", true).unwrap();
    let orders = [LOCK, DISMOUNT, EJECT].map(|order| plain(&system, order));
    println!("la de windrost: {orders:?}, {:?}", eject_device('C'));
    println!("una que no hay: {}", code(device(r"\\.\Q:", false)));

    plug("enchufar");
    let drive = device(r"\\.\D:", false).unwrap();
    let mut about = [0; 40];
    let result = give(&drive, QUERY_PROPERTY, &[0; 12], &mut about);
    println!("qué es: {result}, {}", about[28]);
    println!("sin permiso: {}", plain(&drive, EJECT));
    drop(drive);

    // With something open, in every way.
    let mut open = File::create(r"D:\fuera.txt").unwrap();
    open.write_all(b"antes, ").unwrap();
    let drive = device(r"\\.\D:", true).unwrap();
    let orders = [LOCK, DISMOUNT, EJECT].map(|order| plain(&drive, order));
    println!("con algo abierto: {orders:?}, {:?}", eject_device('D'));
    println!("sigue ahí: {}", is_there(b'D'));
    println!("se puede seguir: {}", code(open.write_all(b"luego")));
    drop(open);

    // Whoever has asked to be told does not prevent it, until it says that it no longer wants to be.
    let (root, notification) = told();
    println!("avisado, bloquear: {}", plain(&drive, LOCK));
    println!("avisado, desbloquear: {}", plain(&drive, UNLOCK));
    // SAFETY: it has just been given.
    unsafe { UnregisterDeviceNotification(notification) };
    println!("sin avisar, bloquear: {}", plain(&drive, LOCK));
    drop(root);

    // Locked, nobody else enters.
    println!("bloquear: {}", plain(&drive, LOCK));
    println!("bloqueada, abrir: {}", code(File::open(r"D:\fuera.txt")));
    let other = device(r"\\.\D:", true).unwrap();
    let orders = [LOCK, UNLOCK, EJECT].map(|order| plain(&other, order));
    println!("bloqueada, otro: {orders:?}");
    println!("desbloquear: {}", plain(&drive, UNLOCK));
    println!("desbloqueada, abrir: {}", code(File::open(r"D:\fuera.txt")));
    drop((drive, other));

    // As the file managers do, and with one of them looking at the folder.
    const LIST: u32 = 1;
    const BACKUP: u32 = 0x0200_0000;
    const ANY_NAME: u32 = 3;
    let mut looking = OpenOptions::new();
    let looking = looking
        .access_mode(LIST)
        .custom_flags(BACKUP)
        .open(r"D:\")
        .unwrap();
    let watching = thread::spawn(move || {
        let (mut buffer, mut count) = ([0_u32; 64], 0);
        let (target, size) = (buffer.as_mut_ptr().cast(), 256);
        let folder = looking.as_raw_handle();
        // SAFETY: the buffer has that size.
        let worked = unsafe {
            ReadDirectoryChangesW(
                folder,
                target,
                size,
                0,
                ANY_NAME,
                &mut count,
                null_mut(),
                null(),
            )
        };
        (worked != 0, count)
    });
    let _told = told();
    sleep(Duration::from_secs(1));
    println!("expulsar: {:?}", eject_device('D'));
    println!("ya no está: {}", !is_there(b'D'));
    println!("quien miraba: {}", watching.join().is_ok());
    println!("abrir: {}", code(File::open(r"D:\fuera.txt")));
    // Long enough for it to be looked at several times.
    sleep(Duration::from_secs(3));
    println!("no vuelve sola: {}", !is_there(b'D'));

    println!("desenchufar");
    sleep(Duration::from_secs(4));
    plug("enchufar otra vez");
    let drive = device(r"\\.\D:", true).unwrap();
    let mut orders = [LOCK, DISMOUNT].map(|order| plain(&drive, order)).to_vec();
    orders.push(give(&drive, MEDIA_REMOVAL, &[0], &mut []));
    orders.push(plain(&drive, EJECT));
    println!("por partes: {orders:?}");
    println!("ya no está: {}", !is_there(b'D'));
    println!("otra orden: {}", plain(&drive, LOCK));
}
