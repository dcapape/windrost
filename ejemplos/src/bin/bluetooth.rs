//! Bluetooth, through `bthprops.cpl` and `bluetoothapis.dll`. Only in windrost, and with the made-up
//! radio of `xtask/src/radio.rs`: it changes how the radio is and pairs with the devices around.

#[path = "settings/window.rs"]
mod window;

use std::ffi::{CStr, c_char, c_void};
use std::io::stdin;
use std::mem::{offset_of, transmute_copy, zeroed};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

const KEYBOARD: u64 = 0x0002_5B00_1001;
const SPEAKER: u64 = 0x0002_5B00_1002;
const PHONE: u64 = 0x0002_5B00_1003;
const OLD_MOUSE: u64 = 0x0002_5B00_1004;

#[repr(C)]
#[derive(Clone, Copy)]
struct RadioInfo {
    size: u32,
    address: u64,
    name: [u16; 248],
    class: u32,
    subversion: u16,
    maker: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Device {
    size: u32,
    address: u64,
    class: u32,
    is_connected: i32,
    is_remembered: i32,
    is_authenticated: i32,
    seen: [u16; 8],
    used: [u16; 8],
    name: [u16; 248],
}

#[repr(C)]
#[derive(Default)]
struct Search {
    size: u32,
    authenticated: i32,
    remembered: i32,
    unknown: i32,
    connected: i32,
    is_new: i32,
    timeout: u8,
    radio: u64,
}

#[repr(C)]
struct Question {
    device: Device,
    method: u32,
    abilities: u32,
    requirements: u32,
    number: u32,
}

#[repr(C)]
struct Response {
    address: u64,
    method: u32,
    value: [u8; 32],
    is_refused: u8,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Guid(u32, u16, u16, [u8; 8]);

const fn service(short: u32) -> Guid {
    Guid(short, 0, 0x1000, [0x80, 0, 0, 0x80, 0x5F, 0x9B, 0x34, 0xFB])
}

type Callback = extern "system" fn(*mut c_void, *const Question) -> i32;

#[link(name = "bthprops.cpl", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "system" {
    fn BluetoothFindFirstRadio(search: *const u32, radio: *mut u64) -> u64;
    fn BluetoothFindNextRadio(search: u64, radio: *mut u64) -> i32;
    fn BluetoothFindRadioClose(search: u64) -> i32;
    fn BluetoothFindFirstDevice(search: *const Search, device: *mut Device) -> u64;
    fn BluetoothFindNextDevice(search: u64, device: *mut Device) -> i32;
    fn BluetoothFindDeviceClose(search: u64) -> i32;
    fn BluetoothAuthenticateDeviceEx(
        window: u64,
        radio: u64,
        device: *mut Device,
        outside: u64,
        requirements: u32,
    ) -> u32;
    fn BluetoothAuthenticateDevice(
        window: u64,
        radio: u64,
        device: *mut Device,
        key: *const u16,
        length: u32,
    ) -> u32;
}

#[link(name = "bluetoothapis", kind = "raw-dylib")]
unsafe extern "system" {
    fn BluetoothGetRadioInfo(radio: u64, target: *mut RadioInfo) -> u32;
    fn BluetoothGetDeviceInfo(radio: u64, target: *mut Device) -> u32;
    fn BluetoothEnableDiscovery(radio: u64, enabled: i32) -> i32;
    fn BluetoothEnableIncomingConnections(radio: u64, enabled: i32) -> i32;
    fn BluetoothIsDiscoverable(radio: u64) -> i32;
    fn BluetoothIsConnectable(radio: u64) -> i32;
    fn BluetoothRemoveDevice(address: *const u64) -> u32;
    fn BluetoothSetServiceState(
        radio: u64,
        device: *const Device,
        service: *const Guid,
        flags: u32,
    ) -> u32;
    fn BluetoothEnumerateInstalledServices(
        radio: u64,
        device: *const Device,
        count: *mut u32,
        target: *mut Guid,
    ) -> u32;
    fn BluetoothRegisterForAuthenticationEx(
        device: *const Device,
        registration: *mut u64,
        callback: Callback,
        context: *mut c_void,
    ) -> u32;
    fn BluetoothUnregisterAuthentication(registration: u64) -> i32;
    fn BluetoothSendAuthenticationResponseEx(radio: u64, response: *const Response) -> u32;
    fn BluetoothSdpGetElementData(start: *const u8, size: u32, target: *mut Element) -> u32;
    fn BluetoothSdpGetContainerElementData(
        start: *const u8,
        size: u32,
        place: *mut u64,
        target: *mut Element,
    ) -> u32;
    fn BluetoothSdpGetAttributeValue(
        start: *const u8,
        size: u32,
        id: u16,
        target: *mut Element,
    ) -> u32;
    fn BluetoothSdpGetString(
        start: *const u8,
        size: u32,
        language: *const u16,
        offset: u16,
        target: *mut u16,
        length: *mut u32,
    ) -> u32;
    fn BluetoothSdpEnumAttributes(
        start: *const u8,
        size: u32,
        callback: extern "system" fn(u32, *const u8, u32, *mut c_void) -> i32,
        context: *mut c_void,
    ) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Element {
    kind: u32,
    exact: u32,
    value: [u64; 2],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn GetLastError() -> u32;
    fn GetProcAddress(module: u64, name: *const c_char) -> *const c_void;
    fn LoadLibraryA(name: *const c_char) -> u64;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        more_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: u64,
        menu: u64,
        instance: u64,
        data: *const c_void,
    ) -> u64;
    fn DestroyWindow(window: u64) -> i32;
    fn GetCursorPos(target: *mut [i32; 2]) -> i32;
    fn ExitWindowsEx(flags: u32, reason: u32) -> i32;
}

fn last() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { GetLastError() }
}

fn text(name: &[u16]) -> String {
    let end = name.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&name[..end.unwrap_or(name.len())])
}

fn blank(address: u64) -> Device {
    // SAFETY: they are all numbers.
    let mut device: Device = unsafe { zeroed() };
    (device.size, device.address) = (size_of::<Device>() as u32, address);
    device
}

/// A function that only windrost has.
fn own<T: Copy>(name: &CStr) -> T {
    // SAFETY: both names have their ending, and whoever calls knows what it takes.
    unsafe {
        let address = GetProcAddress(LoadLibraryA(c"kernel32.dll".as_ptr()), name.as_ptr());
        assert!(!address.is_null(), "{name:?}");
        transmute_copy(&address)
    }
}

fn state() -> u32 {
    own::<extern "system" fn() -> u32>(c"MiosGetBluetooth")()
}

fn turn(is_on: bool) -> i32 {
    own::<extern "system" fn(i32) -> i32>(c"MiosSetBluetooth")(is_on.into())
}

fn connect(address: u64, is_wanted: bool) -> u32 {
    let connect: extern "system" fn(u64, i32) -> u32 = own(c"MiosConnectBluetooth");
    connect(address, is_wanted.into())
}

fn wait(what: &str, mut is_done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is_done() {
        if start.elapsed() > Duration::from_secs(20) {
            println!("no llega: {what}");
            return;
        }
        sleep(Duration::from_millis(50));
    }
}

fn find_radio() -> Result<u64, u32> {
    let mut radio = 0;
    // SAFETY: the structures are the ones that are expected.
    unsafe {
        let search = BluetoothFindFirstRadio(&4, &mut radio);
        if search == 0 {
            return Err(last());
        }
        let mut other = 0;
        let next = BluetoothFindNextRadio(search, &mut other);
        assert_eq!((next, last()), (0, 259));
        assert_eq!(BluetoothFindRadioClose(search), 1);
        assert_eq!(BluetoothFindRadioClose(search), 0);
    }
    Ok(radio)
}

/// The devices, in the order of their addresses.
fn devices(radio: u64, timeout: u8, is_paired: bool) -> Vec<Device> {
    let search = Search {
        size: size_of::<Search>() as u32,
        authenticated: 1,
        remembered: 1,
        connected: 1,
        unknown: (!is_paired).into(),
        is_new: (timeout > 0).into(),
        timeout,
        radio,
    };
    let (mut all, mut device) = (Vec::new(), blank(0));
    // SAFETY: same as above.
    unsafe {
        let list = BluetoothFindFirstDevice(&search, &mut device);
        if list == 0 {
            println!("sin aparatos: {}", last());
            return all;
        }
        loop {
            all.push(device);
            if BluetoothFindNextDevice(list, &mut device) == 0 {
                break;
            }
        }
        assert_eq!((last(), BluetoothFindDeviceClose(list)), (259, 1));
    }
    all.sort_by_key(|device| device.address);
    all
}

fn show(devices: &[Device]) {
    for device in devices {
        println!(
            "  {:012X} {:06X} «{}» {}{}{} visto: {}",
            device.address,
            device.class,
            text(&device.name),
            device.is_connected,
            device.is_remembered,
            device.is_authenticated,
            device.seen[0] > 2000,
        );
    }
}

fn information(radio: u64, address: u64) -> Device {
    let mut device = blank(address);
    // SAFETY: same as above.
    let error = unsafe { BluetoothGetDeviceInfo(radio, &mut device) };
    assert_eq!(error, 0);
    device
}

/// What has been asked. It is told apart, so that it does not get mixed up with the rest.
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Whether to say yes.
static SAYS_YES: Mutex<bool> = Mutex::new(true);

extern "system" fn asked(_context: *mut c_void, question: *const Question) -> i32 {
    // SAFETY: it is there while this lasts.
    let question = unsafe { &*question };
    let mut response = Response {
        address: question.device.address,
        method: question.method,
        value: [0; 32],
        is_refused: (!*SAYS_YES.lock().unwrap()).into(),
    };
    if question.method == 1 {
        response.value[..4].copy_from_slice(b"0000");
        response.value[16] = 4;
    }
    // SAFETY: the structure is the one that is expected.
    let error = unsafe { BluetoothSendAuthenticationResponseEx(0, &response) };
    ASKED.lock().unwrap().push(format!(
        "{} pide {} con {}: {error}",
        text(&question.device.name),
        question.method,
        question.number
    ));
    1
}

fn pair(radio: u64, address: u64) {
    let mut device = blank(address);
    // SAFETY: same as above.
    let error = unsafe { BluetoothAuthenticateDeviceEx(0, radio, &mut device, 0, 5) };
    let asked = std::mem::take(&mut *ASKED.lock().unwrap());
    let name = text(&information(radio, address).name);
    println!("emparejar «{name}»: {error} {asked:?}");
}

fn services(radio: u64, address: u64) {
    let (device, mut count) = (information(radio, address), 0);
    let mut found = [service(0); 4];
    // SAFETY: that is how many fit.
    unsafe {
        let first = BluetoothEnumerateInstalledServices(radio, &device, &mut count, null_mut());
        let many = count;
        let second =
            BluetoothEnumerateInstalledServices(radio, &device, &mut count, found.as_mut_ptr());
        let found: Vec<_> = found[..count as usize]
            .iter()
            .map(|one| format!("{:x} {}", one.0, *one == service(one.0)))
            .collect();
        println!(
            "servicios de «{}»: {first} {many} {second} {found:?}",
            text(&device.name)
        );
    }
}

fn type_line() {
    println!("escribe:");
    let mut line = String::new();
    stdin().read_line(&mut line).unwrap();
    println!("escrito: «{}»", line.trim_end());
}

fn move_pointer() {
    let place = || {
        let mut place = [0; 2];
        // SAFETY: it is written there.
        unsafe { GetCursorPos(&mut place) };
        place
    };
    // Without any window there is no pointer.
    const VISIBLE: u32 = 0x1000_0000;
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    // SAFETY: the name of the class ends in zero.
    let window = unsafe {
        let class = class.as_ptr();
        CreateWindowExW(
            0,
            class,
            null(),
            VISIBLE,
            600,
            400,
            200,
            100,
            0,
            0,
            0,
            null(),
        )
    };
    let start = place();
    println!("mueve:");
    // Down and to the right. The mouse of VirtualBox goes through the opposite corner first.
    let moved = || [0, 1].map(|at| (place()[at] - start[at]).signum());
    wait("el puntero", || moved() == [1, 1]);
    println!("movido: {:?}", moved());
    // SAFETY: it is ours.
    unsafe { DestroyWindow(window) };
}

/// Two fingers scroll, and with a tap they press the right button.
fn two_fingers() {
    #[repr(C)]
    struct Message(u64, u32, u64, u64, u32, [i32; 2]);
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetSystemMetrics(which: i32) -> i32;
        fn PeekMessageW(target: *mut Message, window: u64, first: u32, last: u32, how: u32) -> i32;
    }
    const VISIBLE_POPUP: u32 = 0x9000_0000;
    const REMOVE: u32 = 1;
    const MOUSE: [u32; 2] = [0x200, 0x20E];
    const RIGHT_DOWN: u32 = 0x204;
    const RIGHT_UP: u32 = 0x205;
    const WHEEL: u32 = 0x20A;
    let class: Vec<u16> = "BUTTON\0".encode_utf16().collect();
    // As large as the screen: wherever the pointer is, it is on it. Without a frame, which
    // gets other messages.
    // SAFETY: the name of the class ends in zero.
    let window = unsafe {
        let class = class.as_ptr();
        let (width, height) = (GetSystemMetrics(0), GetSystemMetrics(1));
        CreateWindowExW(
            0,
            class,
            null(),
            VISIBLE_POPUP,
            0,
            0,
            width,
            height,
            0,
            0,
            0,
            null(),
        )
    };
    let mut turned = Vec::new();
    let mut pressed = Vec::new();
    wait("los dos dedos", || {
        let mut message = Message(0, 0, 0, 0, 0, [0; 2]);
        // Only those of the mouse: the ones that ask for painting come until it is painted.
        // SAFETY: it is written there.
        while unsafe { PeekMessageW(&mut message, 0, MOUSE[0], MOUSE[1], REMOVE) } != 0 {
            match message.1 {
                WHEEL => turned.push((message.2 >> 16) as i16),
                RIGHT_DOWN | RIGHT_UP => pressed.push(message.1),
                _ => {}
            }
        }
        turned.iter().map(|&by| i32::from(by)).sum::<i32>() >= 240 && pressed.len() >= 4
    });
    let is_lines = turned.iter().all(|&by| by > 0 && by % 40 == 0);
    println!("rueda, de línea en línea: {is_lines}");
    println!(
        "botón derecho: {}",
        pressed[..4] == [RIGHT_DOWN, RIGHT_UP, RIGHT_DOWN, RIGHT_UP]
    );
    // SAFETY: it is ours.
    unsafe { DestroyWindow(window) };
}

/// The speed of the touchpad, which only windrost gives.
fn touchpad_speed() {
    // SAFETY: the names end in zero, and it is the type of that function.
    let speed: extern "system" fn(u32) -> u32 = unsafe {
        let found = GetProcAddress(
            LoadLibraryA(c"user32.dll".as_ptr()),
            c"MiosTouchpadSpeed".as_ptr(),
        );
        assert!(!found.is_null());
        std::mem::transmute(found)
    };
    // It starts at the same time as this program.
    wait("el panel táctil", || speed(0) != 0);
    println!(
        "velocidad del panel: {:?}",
        [0, 15, 21, 0].map(|new| speed(new))
    );
}

fn play() {
    #[repr(C, packed(2))]
    struct Format(u16, u16, u32, u32, u16, u16, u16);
    #[repr(C)]
    struct Header(*const i16, u32, u32, usize, u32, u32, usize, usize);
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveOutOpen(
            device: *mut u64,
            number: u32,
            format: *const Format,
            callback: u64,
            instance: u64,
            flags: u32,
        ) -> u32;
        fn waveOutPrepareHeader(device: u64, header: *mut Header, size: u32) -> u32;
        fn waveOutWrite(device: u64, header: *mut Header, size: u32) -> u32;
    }
    const RATE: u32 = 48_000;
    const PITCH: f64 = 1000.0;
    let samples: Vec<i16> = (0..RATE * 3)
        .map(|at| {
            let turn = f64::from(at) * PITCH / f64::from(RATE) * std::f64::consts::TAU;
            (turn.sin() * 16_000.0) as i16
        })
        .collect();
    let (mut device, size) = (0, samples.len() as u32 * 2);
    let format = Format(1, 1, RATE, RATE * 2, 2, 16, 0);
    let mut header = Header(samples.as_ptr(), size, 0, 0, 0, 0, 0, 0);
    let header_size = size_of::<Header>() as u32;
    // SAFETY: the samples and the header are there until it finishes.
    unsafe {
        let open = waveOutOpen(&mut device, u32::MAX, &format, 0, 0, 0);
        waveOutPrepareHeader(device, &mut header, header_size);
        let written = waveOutWrite(device, &mut header, header_size);
        println!("suena: {open} {written}");
        wait("el final del sonido", || {
            (&raw const header.4).read_volatile() & 1 != 0
        });
    }
}

/// The records are made up: nothing is asked of the radio.
fn records() {
    let record: Vec<u8> = [
        &[0x35, 0x27][..],
        &[0x09, 0x00, 0x01, 0x35, 0x03, 0x19, 0x11, 0x24],
        &[0x09, 0x00, 0x06, 0x35, 0x09],
        &[0x09, 0x65, 0x6E, 0x09, 0x00, 0x6A, 0x09, 0x01, 0x00],
        &[0x09, 0x00, 0x07, 0x0A, 0xFF, 0xFF, 0xFF, 0xFE],
        &[0x09, 0x01, 0x00, 0x25, 0x04, b'H', b'o', b'l', b'a'],
    ]
    .concat();
    let (start, size) = (record.as_ptr(), record.len() as u32);
    // SAFETY: that is how much there is.
    unsafe {
        let mut element: Element = zeroed();
        let error = BluetoothSdpGetElementData(start, size, &mut element);
        println!(
            "registro: {error} {} {}",
            element.kind,
            element.value[1] as u32 == size
        );
        let mut value = |id| {
            let error = BluetoothSdpGetAttributeValue(start, size, id, &mut element);
            (error, element)
        };
        let (error, classes) = value(1);
        let mut one: Element = zeroed();
        let mut place = 0;
        let mut next = || {
            let (at, size) = (classes.value[0] as *const u8, classes.value[1] as u32);
            let error = BluetoothSdpGetContainerElementData(at, size, &mut place, &mut one);
            (error, one.kind, one.exact, one.value[0] as u16)
        };
        println!("clases: {error} {:x?} {:?}", next(), next().0);
        let (error, number) = value(7);
        println!(
            "número: {error} {} {:#x} {:#x}",
            number.kind, number.exact, number.value[0]
        );
        println!("no está: {}", value(9).0);
        let (mut name, mut length) = ([0u16; 8], 0);
        let mut read = || {
            let error =
                BluetoothSdpGetString(start, size, null(), 0, name.as_mut_ptr(), &mut length);
            (error, length)
        };
        println!("nombre: {:?} {:?} «{}»", read(), read(), text(&name));
        extern "system" fn told(id: u32, _: *const u8, size: u32, all: *mut c_void) -> i32 {
            // SAFETY: it is the list below.
            unsafe { (*all.cast::<Vec<(u32, u32)>>()).push((id, size)) };
            1
        }
        let mut all: Vec<(u32, u32)> = Vec::new();
        let done = BluetoothSdpEnumAttributes(start, size, told, (&raw mut all).cast());
        println!("atributos: {done} {all:?}");
        let error = BluetoothSdpGetElementData(start, size - 1, &mut element);
        println!("cortado: {error}");
    }
}

fn first_time() {
    records();
    wait("la radio", || state() == 3);
    let radio = find_radio().expect("no hay radio");
    // SAFETY: the structures are the ones that are expected.
    unsafe {
        let mut found: RadioInfo = zeroed();
        found.size = size_of::<RadioInfo>() as u32;
        let error = BluetoothGetRadioInfo(radio, &mut found);
        println!(
            "radio: {error} {:012X} «{}»",
            found.address,
            text(&found.name)
        );
        found.size = 1;
        println!(
            "de otro tamaño: {}",
            BluetoothGetRadioInfo(radio, &mut found)
        );
        let how = || {
            (
                BluetoothIsConnectable(radio),
                BluetoothIsDiscoverable(radio),
            )
        };
        println!("de fábrica: {:?}", how());
        println!(
            "visible: {} {:?}",
            BluetoothEnableDiscovery(radio, 1),
            how()
        );
        println!(
            "sin conexiones: {} {:?}",
            BluetoothEnableIncomingConnections(radio, 0),
            how()
        );
        println!(
            "escondida: {} {:?}",
            BluetoothEnableDiscovery(radio, 0),
            how()
        );
    }
    println!("emparejados:");
    show(&devices(radio, 0, true));
    println!("alrededor:");
    let all = devices(radio, 5, false);
    show(&all);

    // Without anyone to ask, it is refused.
    let key: Vec<u16> = "0000".encode_utf16().collect();
    // SAFETY: same as above.
    unsafe {
        let error = BluetoothAuthenticateDeviceEx(0, radio, &mut blank(PHONE), 0, 5);
        println!("sin quien conteste: {}", error != 0);
        let error = BluetoothAuthenticateDevice(0, radio, &mut blank(OLD_MOUSE), key.as_ptr(), 4);
        println!("con su PIN: {error}");
        println!(
            "otra vez: {}",
            BluetoothAuthenticateDevice(0, radio, &mut blank(OLD_MOUSE), key.as_ptr(), 4)
        );
        println!("quitar: {}", BluetoothRemoveDevice(&OLD_MOUSE));
        println!("quitar otra vez: {}", BluetoothRemoveDevice(&OLD_MOUSE));
    }
    let mut registration = 0;
    // SAFETY: the callback is always there.
    unsafe {
        let error =
            BluetoothRegisterForAuthenticationEx(null(), &mut registration, asked, null_mut());
        println!("avisos: {error}");
    }
    pair(radio, KEYBOARD);
    services(radio, KEYBOARD);
    type_line();
    pair(radio, SPEAKER);
    services(radio, SPEAKER);
    play();
    *SAYS_YES.lock().unwrap() = false;
    pair(radio, PHONE);
    *SAYS_YES.lock().unwrap() = true;
    pair(radio, PHONE);
    println!("conectar el móvil: {}", connect(PHONE, true));
    let low = all
        .iter()
        .find(|one| one.class == 0x580 && one.address != OLD_MOUSE);
    let low = low.expect("sin el ratón de bajo consumo").address;
    let mut device = blank(low);
    // SAFETY: same as above.
    let error = unsafe { BluetoothAuthenticateDeviceEx(0, radio, &mut device, 0, 5) };
    println!("emparejar el ratón: {error} {:?}", ASKED.lock().unwrap());
    move_pointer();
    // SAFETY: same as above.
    unsafe {
        println!(
            "sin avisos: {}",
            BluetoothUnregisterAuthentication(registration)
        );
        println!(
            "otra vez: {}",
            BluetoothUnregisterAuthentication(registration)
        );
        let device = information(radio, SPEAKER);
        let set = |flags, one| BluetoothSetServiceState(radio, &device, &one, flags);
        println!("servicio que no tiene: {}", set(0, service(0x1124)));
        println!("callar el altavoz: {}", set(0, service(0x110B)));
        wait("que se vaya", || {
            information(radio, SPEAKER).is_connected == 0
        });
        println!("callarlo otra vez: {:#x}", set(0, service(0x110B)));
        println!("volver a usarlo: {}", set(1, service(0x110B)));
    }
    println!("emparejados:");
    show(&devices(radio, 0, true));
    println!("apagar: {}", turn(false));
    wait("que se apague", || state() == 1);
    println!("apagada: {:?}", find_radio());
    // SAFETY: it was open.
    println!("cerrar: {}", unsafe { CloseHandle(radio) });
    println!("encender: {}", turn(true));
    wait("la radio", || state() == 3);
}

fn after_reboot() {
    wait("la radio", || state() == 3);
    let radio = find_radio().expect("no hay radio");
    println!("tras reiniciar:");
    show(
        &devices(radio, 0, true)
            .iter()
            .map(|device| Device {
                is_connected: 0,
                ..*device
            })
            .collect::<Vec<_>>(),
    );
    println!("conectar el teclado: {}", connect(KEYBOARD, true));
    type_line();
    println!("se va el teclado:");
    wait("que se vaya", || {
        information(radio, KEYBOARD).is_connected == 0
    });
    println!("vuelve el teclado:");
    wait("que vuelva", || {
        information(radio, KEYBOARD).is_connected != 0
    });
    println!("ha vuelto solo");
}

/// The icon of the taskbar and its menu, which the script presses.
fn taskbar() {
    wait("la radio", || state() == 3);
    let radio = find_radio().expect("no hay radio");
    devices(radio, 5, false);
    // These two pair without asking anything.
    pair(radio, SPEAKER);
    pair(radio, OLD_MOUSE);
    let mut shell = Command::new(r"C:\Windows\RustShell\rust-shell.exe")
        .spawn()
        .unwrap();
    // Until it is drawn, and after each thing, until it knows about it.
    sleep(Duration::from_secs(8));
    let has_ended = |what: &str, is_so: &dyn Fn() -> bool| {
        println!("{what}: {}", window::wait(is_so));
        sleep(Duration::from_secs(4));
    };
    let is_connected = || information(radio, SPEAKER).is_connected != 0;
    println!("pulsa el altavoz.");
    has_ended("desconectado", &|| !is_connected());
    println!("otra vez.");
    has_ended("conectado", &is_connected);
    println!("apágalo.");
    has_ended("apagado", &|| state() == 1);
    println!("enciéndelo.");
    has_ended("encendido", &|| state() == 3);
    println!("abre la página.");
    let title = || window::controls().get(1).map(|one| one.1.clone());
    has_ended("página", &|| title().as_deref() == Some("Bluetooth"));
    println!("foto de la página.");
    sleep(Duration::from_secs(2));
    shell.kill().unwrap();
}

/// With a real adapter, which is plugged in while it waits. Of what there is around, only how many
/// they are: they are other people's.
fn adapter() {
    const ON: u32 = 3;
    const BROKEN: u32 = 4;
    let start = Instant::now();
    println!("enchufa el adaptador.");
    while ![ON, BROKEN].contains(&state()) && start.elapsed() < Duration::from_secs(900) {
        sleep(Duration::from_millis(50));
    }
    println!("estado: {}", state());
    let Ok(radio) = find_radio() else {
        println!("sin radio");
        return println!("[fin] adapter");
    };
    // SAFETY: they are all numbers, and the structure is the one that is expected.
    let information = unsafe {
        let mut information: RadioInfo = zeroed();
        information.size = size_of::<RadioInfo>() as u32;
        assert_eq!(BluetoothGetRadioInfo(radio, &mut information), 0);
        information
    };
    println!(
        "fabricante: {}, versión: {:#x}, tiene dirección: {}",
        information.maker,
        information.subversion,
        information.address != 0
    );
    if state() == ON {
        // Of 1.28 seconds each one.
        println!("alrededor: {}", devices(radio, 8, false).len());
        println!("estado: {}", state());
    }
    println!("[fin] adapter");
}

fn main() {
    const MARK: &str = r"C:\Temp\bluetooth.txt";
    const REBOOT: u32 = 2;
    const POWER_OFF: u32 = 8;
    const { assert!(offset_of!(Response, value) == 12 && size_of::<Response>() == 48) };
    // With the ones that are plugged in, without a radio.
    if std::env::args().nth(1).as_deref() == Some("input") {
        type_line();
        move_pointer();
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("pointer") {
        touchpad_speed();
        move_pointer();
        return two_fingers();
    }
    if std::env::args().nth(1).as_deref() == Some("taskbar") {
        return taskbar();
    }
    if std::env::args().nth(1).as_deref() == Some("adapter") {
        return adapter();
    }
    let is_first = !std::fs::exists(MARK).unwrap();
    match is_first {
        true => first_time(),
        false => after_reboot(),
    }
    println!("[ok] bluetooth");
    if is_first {
        std::fs::write(MARK, "").unwrap();
    }
    // SAFETY: it takes no pointers.
    unsafe { ExitWindowsEx(if is_first { REBOOT } else { POWER_OFF }, 0) };
}
