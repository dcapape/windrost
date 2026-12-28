//! What today's windowed programs ask for at startup: jobs at a given time, notifications from the
//! machine, passing objects from one thread to another and counting those that use the main thread.
//! On Windows it writes the same. It opens no windows and touches no files other than those in its
//! folder.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::*, compiler_fence};
use std::sync::{Barrier, mpsc};
use std::time::{Duration, Instant};

type Callback = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void);

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CloseThreadpoolTimer(timer: *mut c_void);
    fn CopyFile2(from: *const u16, to: *const u16, options: *const c_void) -> i32;
    fn CreateDirectoryExW(like: *const u16, path: *const u16, security: *const c_void) -> i32;
    fn CreateMemoryResourceNotification(kind: u32) -> u64;
    fn CreateThreadpoolTimer(call: Callback, context: *mut c_void, how: u64) -> *mut c_void;
    fn FlushProcessWriteBuffers();
    fn GetCurrentPackageFullName(size: *mut u32, name: *mut u16) -> i32;
    fn GetSystemPowerStatus(status: *mut [u8; 12]) -> i32;
    fn GetSystemTimeAsFileTime(time: *mut i64);
    fn LCIDToLocaleName(number: u32, name: *mut u16, size: i32, flags: u32) -> i32;
    fn PowerClearRequest(request: u64, kind: i32) -> i32;
    fn PowerCreateRequest(reason: *const Reason) -> u64;
    fn PowerSetRequest(request: u64, kind: i32) -> i32;
    fn QueryMemoryResourceNotification(notification: u64, is_so: *mut i32) -> i32;
    fn SetThreadpoolTimer(timer: *mut c_void, due: *const i64, period: u32, window: u32);
    fn TrySubmitThreadpoolCallback(call: Callback, context: *mut c_void, how: u64) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetUserNameW(name: *mut u16, size: *mut u32) -> i32;
    fn LookupAccountNameW(
        system: *const u16,
        name: *const u16,
        sid: *mut u8,
        size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut i32,
    ) -> i32;
    fn LookupAccountSidW(
        system: *const u16,
        sid: *const u8,
        name: *mut u16,
        size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut i32,
    ) -> i32;
}

#[link(name = "userenv", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateEnvironmentBlock(block: *mut *mut u16, token: u64, inherit: i32) -> i32;
    fn DestroyEnvironmentBlock(block: *mut u16) -> i32;
    fn GetProfilesDirectoryW(folder: *mut u16, size: *mut u32) -> i32;
}

#[link(name = "propsys", kind = "raw-dylib")]
unsafe extern "system" {
    fn PropVariantToUInt32(value: &[u64; 3], target: *mut u32) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AppendMenuW(menu: u64, flags: u32, id: usize, text: *const u16) -> i32;
    fn CreatePopupMenu() -> u64;
    fn DestroyMenu(menu: u64) -> i32;
    fn GetClipboardFormatNameW(format: u32, name: *mut u16, size: i32) -> i32;
    fn GetProcessWindowStation() -> u64;
    fn GetUserObjectInformationW(
        object: u64,
        what: i32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn GetMenuDefaultItem(menu: u64, by_position: u32, flags: u32) -> u32;
    fn MapVirtualKeyW(code: u32, kind: u32) -> u32;
    fn MonitorFromPoint(point: u64, flags: u32) -> u64;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn SetMenuDefaultItem(menu: u64, item: u32, by_position: u32) -> i32;
    fn ToUnicode(
        key: u32,
        scan: u32,
        state: &[u8; 256],
        target: *mut u16,
        size: i32,
        flags: u32,
    ) -> i32;
    fn VkKeyScanW(unit: u16) -> i16;
}

#[link(name = "api-ms-win-shcore-scaling-l1-1-1", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetDpiForMonitor(monitor: u64, kind: i32, across: *mut u32, down: *mut u32) -> i32;
}

// Only so that the DLL is needed at startup, as with programs that play videos.
#[link(name = "mfplat", kind = "raw-dylib")]
unsafe extern "system" {
    fn MFShutdown() -> i32;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoGetClassObject(class: &u128, how: u32, server: u64, id: &u128, target: *mut u64) -> i32;
    fn CoCreateInstance(class: &u128, outer: u64, how: u32, id: &u128, target: *mut u64) -> i32;
    fn CoInitializeEx(reserved: u64, mode: u32) -> i32;
    fn CoMarshalInterface(
        stream: u64,
        id: &u128,
        object: u64,
        how: u32,
        destination: u64,
        flags: u32,
    ) -> i32;
    fn CoRegisterClassObject(
        class: &u128,
        object: u64,
        how: u32,
        flags: u32,
        cookie: *mut u32,
    ) -> i32;
    fn CoRevokeClassObject(cookie: u32) -> i32;
    fn CoUnmarshalInterface(stream: u64, id: &u128, target: *mut u64) -> i32;
}

#[link(name = "combase", kind = "raw-dylib")]
unsafe extern "system" {
    fn RoGetAgileReference(how: i32, id: &u128, object: u64, target: *mut u64) -> i32;
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHCreateStdEnumFmtEtc(count: u32, formats: *const Format, target: *mut u64) -> i32;
}

#[link(name = "shlwapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHCreateMemStream(data: *const u8, size: u32) -> u64;
    fn SHCreateThreadRef(count: *mut u32, target: *mut u64) -> i32;
    fn SHGetThreadRef(target: *mut u64) -> i32;
    fn SHSetThreadRef(object: u64) -> i32;
}

/// `REASON_CONTEXT` with a text.
#[repr(C)]
struct Reason {
    version: u32,
    flags: u32,
    text: *const u16,
    rest: [u64; 2],
}

/// `FORMATETC`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Format {
    format: u16,
    device: u64,
    aspect: u32,
    index: i32,
    medium: u32,
}

/// The identifiers, just as they are in memory.
const fn ole(number: u32) -> u128 {
    number as u128 | 0x4600_0000_0000_00C0 << 64
}

const UNKNOWN: u128 = ole(0);
const STREAM: u128 = ole(0xC);

const MS: i64 = 10_000;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn narrow(text: &[u16]) -> String {
    let end = text.iter().position(|&unit| unit == 0);
    String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
}

fn check(what: &str, is_right: bool) {
    println!("{what}: {}", if is_right { "bien" } else { "MAL" });
}

/// Function number `index` of a COM object.
unsafe fn method<F: Copy>(object: u64, index: usize) -> F {
    unsafe { std::mem::transmute_copy(&*(*(object as *const *const u64)).add(index)) }
}

unsafe fn keep(object: u64) -> u32 {
    unsafe { method::<unsafe extern "system" fn(u64) -> u32>(object, 1)(object) }
}

unsafe fn release(object: u64) -> u32 {
    unsafe { method::<unsafe extern "system" fn(u64) -> u32>(object, 2)(object) }
}

// --- Trabajos ---

static CALLS: AtomicU32 = AtomicU32::new(0);
static LAST: AtomicU64 = AtomicU64::new(0);

unsafe extern "system" fn count(_: *mut c_void, context: *mut c_void, work: *mut c_void) {
    CALLS.fetch_add(1, SeqCst);
    LAST.store(context as u64 ^ work as u64, SeqCst);
}

/// It closes itself, as done by those who only want to be called once.
unsafe extern "system" fn once(_: *mut c_void, context: *mut c_void, timer: *mut c_void) {
    unsafe {
        CloseThreadpoolTimer(timer);
        let sender = Box::from_raw(context as *mut mpsc::Sender<(u32, Instant)>);
        sender.send((0, Instant::now())).unwrap();
    }
}

/// Waits for something to become true, for ten seconds at most.
fn wait_for(is_done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !is_done() {
        if start.elapsed() > Duration::from_secs(10) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

fn work() {
    let calls = || CALLS.load(SeqCst);
    unsafe {
        TrySubmitThreadpoolCallback(count, 7 as _, 0);
        check("trabajo suelto", wait_for(|| calls() == 1));

        // Each at its own time, even if they are set in reverse.
        let (sender, receiver) = mpsc::channel();
        let start = Instant::now();
        for ms in [150, 50] {
            let context = Box::into_raw(Box::new(sender.clone())).cast();
            let timer = CreateThreadpoolTimer(once, context, 0);
            SetThreadpoolTimer(timer, &(-ms * MS), 0, 0);
        }
        let wait = || receiver.recv_timeout(Duration::from_secs(10));
        let (first, second) = (wait(), wait());
        let late = |at: Result<(u32, Instant), _>| at.map(|at| (at.1 - start).as_millis());
        let (first, second) = (late(first).unwrap_or(0), late(second).unwrap_or(0));
        let is_right = (45..145).contains(&first) && (145..2000).contains(&second);
        check("dos temporizadores que se cierran solos", is_right);
        if !is_right {
            println!("  a los {first} y {second} ms");
        }

        // At a clock time.
        CALLS.store(0, SeqCst);
        let timer = CreateThreadpoolTimer(count, null_mut(), 0);
        let mut now = 0;
        GetSystemTimeAsFileTime(&mut now);
        SetThreadpoolTimer(timer, &(now + 60 * MS), 0, 0);
        std::thread::sleep(Duration::from_millis(15));
        let early = calls();
        let arrived = wait_for(|| calls() == 1);
        check("temporizador a una hora", early == 0 && arrived);
        check("recibe el temporizador", LAST.load(SeqCst) == timer as u64);

        // Repeated, and stopped afterwards.
        CALLS.store(0, SeqCst);
        SetThreadpoolTimer(timer, &(-20 * MS), 20, 0);
        let repeated = wait_for(|| calls() >= 4);
        SetThreadpoolTimer(timer, null(), 0, 0);
        std::thread::sleep(Duration::from_millis(60));
        let stopped = calls();
        std::thread::sleep(Duration::from_millis(100));
        check("temporizador repetido", repeated);
        check("temporizador parado", calls() == stopped);

        // The one changed ahead of time only calls once.
        CALLS.store(0, SeqCst);
        SetThreadpoolTimer(timer, &(-10_000 * MS), 0, 0);
        SetThreadpoolTimer(timer, &0, 0, 0);
        let arrived = wait_for(|| calls() == 1);
        std::thread::sleep(Duration::from_millis(50));
        check("temporizador adelantado", arrived && calls() == 1);
        CloseThreadpoolTimer(timer);
    }
}

/// Two threads say they are there and check whether the other is. With one that forces the other
/// processors to write what they hold, it can never happen that neither sees the other.
fn barrier() {
    const TURNS: usize = 3000;
    static HERE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
    let gate = Barrier::new(2);
    let missed = std::thread::scope(|scope| {
        let quick = scope.spawn(|| {
            let mut seen = Vec::new();
            for _ in 0..TURNS {
                gate.wait();
                HERE[0].store(1, Relaxed);
                compiler_fence(SeqCst);
                seen.push(HERE[1].load(Relaxed));
                gate.wait();
                gate.wait();
            }
            seen
        });
        let mut seen = Vec::new();
        for _ in 0..TURNS {
            gate.wait();
            HERE[1].store(1, Relaxed);
            unsafe { FlushProcessWriteBuffers() };
            seen.push(HERE[0].load(Relaxed));
            gate.wait();
            HERE.iter().for_each(|here| here.store(0, SeqCst));
            gate.wait();
        }
        let other = quick.join().unwrap();
        let both = seen.iter().zip(&other);
        both.filter(|&(a, b)| *a == 0 && *b == 0).count()
    });
    check("avisar a los demás procesadores", missed == 0);
}

// --- Objetos ---

fn objects() {
    const IN_PROCESS: u32 = 3;
    const CLASS: u128 = 0x6D69_6F73_0002_8000_4000_0001_7463_656A;
    let count = |object| unsafe {
        keep(object);
        release(object)
    };
    unsafe {
        check("COM", CoInitializeEx(0, 0) == 0);
        let object = SHCreateMemStream(b"dentro".as_ptr(), 6);
        let before = count(object);

        // Through a stream, to another thread.
        let carrier = SHCreateMemStream(null(), 0);
        type Seek = unsafe extern "system" fn(u64, i64, u32, *mut u64) -> i32;
        let status = CoMarshalInterface(carrier, &STREAM, object, IN_PROCESS, 0, 0);
        method::<Seek>(carrier, 5)(carrier, 0, 0, null_mut());
        let read = std::thread::spawn(move || {
            CoInitializeEx(0, 0);
            let mut other = 0;
            if CoUnmarshalInterface(carrier, &STREAM, &mut other) != 0 {
                return String::new();
            }
            let (mut text, mut done) = ([0u8; 6], 0);
            type Read = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;
            method::<Read>(other, 3)(other, text.as_mut_ptr(), 6, &mut done);
            release(other);
            String::from_utf8_lossy(&text[..done as usize]).into_owned()
        });
        check(
            "objeto a otro hilo",
            status == 0 && read.join().unwrap() == "dentro",
        );
        release(carrier);

        // With one reference for all.
        let (mut reference, mut same) = (0, 0);
        type Resolve = unsafe extern "system" fn(u64, &u128, *mut u64) -> i32;
        let made = RoGetAgileReference(0, &STREAM, object, &mut reference) == 0;
        let is_right = made && method::<Resolve>(reference, 3)(reference, &STREAM, &mut same) == 0;
        check("referencia para todos los hilos", is_right && same != 0);
        if is_right {
            release(same);
            release(reference);
        }

        // A class of the program itself.
        let (mut cookie, mut factory) = (0, 0);
        let set = CoRegisterClassObject(&CLASS, object, 1, 1, &mut cookie);
        let got = CoGetClassObject(&CLASS, 1, 0, &UNKNOWN, &mut factory);
        check("clase propia", set == 0 && got == 0 && factory != 0);
        if factory != 0 {
            release(factory);
        }
        let gone = CoRevokeClassObject(cookie);
        let after = CoGetClassObject(&CLASS, 1, 0, &UNKNOWN, &mut factory);
        check(
            "clase quitada",
            gone == 0 && after == 0x8004_0154_u32 as i32,
        );
        check("no queda ninguna referencia", count(object) == before);
        release(object);

        // The formats a program offers.
        let formats = [1, 13, 15].map(|format| Format {
            format,
            aspect: 1,
            index: -1,
            medium: 1,
            device: 0,
        });
        let (mut list, mut given, mut done) = (0, [Format::default(); 4], 0);
        type Next = unsafe extern "system" fn(u64, u32, *mut Format, *mut u32) -> i32;
        SHCreateStdEnumFmtEtc(3, formats.as_ptr(), &mut list);
        let status = method::<Next>(list, 3)(list, 4, given.as_mut_ptr(), &mut done);
        println!(
            "formatos: {status} {done} {:?}",
            given.map(|given| given.format)
        );
        release(list);
    }
}

/// The one that sets the image of what is being dragged, for the receiver and for the giver. It is
/// one of those that ask for a thread of their own.
fn drag_helper() {
    const HELPER: u128 = 0xD018_D94F_C000_9A83_11D2_411B_4657_278A;
    const FOR_TARGET: u128 = HELPER + 1;
    const FOR_SOURCE: u128 = 0xD018_D94F_C000_9D83_11D2_477A_DE5B_F786;
    type Query = unsafe extern "system" fn(u64, &u128, *mut u64) -> i32;
    let made = std::thread::spawn(|| unsafe {
        CoInitializeEx(0, 2);
        let (mut helper, mut source) = (0, 0);
        let made = CoCreateInstance(&HELPER, 0, 1, &FOR_TARGET, &mut helper) == 0
            && method::<Query>(helper, 0)(helper, &FOR_SOURCE, &mut source) == 0;
        if made {
            release(source);
            release(helper);
        }
        made
    });
    check("ayudante de arrastrar", made.join().unwrap());
}

/// What each key gives alone, with Shift, with Caps Lock, with AltGr and with Control. On Windows
/// it depends on the keyboard: it comes out the same with the Spanish one.
fn keyboard() {
    const KEYS: &[u8] = b"\x08\x09\x0D\x1B\x200156EQSZ\x60\x69\x6A\x6B\x6D\x6E\x6F\xBA\xBB\xBC\xBD\xBE\xBF\xC0\xDB\xDC\xDD\xDE\xE2\x70";
    const HELD: [&[(usize, u8)]; 5] = [
        &[],
        &[(0x10, 0x80)],
        &[(0x14, 1)],
        &[(0x11, 0x80), (0x12, 0x80)],
        &[(0x11, 0x80)],
    ];
    for &key in KEYS {
        let key = key as u32;
        let plain = unsafe { MapVirtualKeyW(key, 2) };
        let each = HELD.map(|held| {
            let mut state = [0; 256];
            held.iter().for_each(|&(key, value)| state[key] = value);
            let mut units = [0; 4];
            // Without saving anything for the next one.
            let count = unsafe { ToUnicode(key, 0, &state, units.as_mut_ptr(), 4, 4) };
            let unit = if count == 0 { 0 } else { units[0] };
            let text = String::from_utf16_lossy(&[unit]);
            format!("{count}{:?}", text.chars().next().unwrap_or('\0'))
        });
        println!("tecla {key:02x}: {plain:x} {}", each.join(" "));
    }
    let keys = "aZñÑ1!|@€[{ç;·º<> ~".encode_utf16();
    let keys: Vec<_> = keys.map(|unit| unsafe { VkKeyScanW(unit) }).collect();
    println!("y al revés: {keys:x?}");
}

fn station() {
    unsafe {
        let station = GetProcessWindowStation();
        let (mut flags, mut needed) = ([0u32; 3], 0);
        let done =
            GetUserObjectInformationW(station, 1, flags.as_mut_ptr().cast(), 12, &mut needed);
        println!("pantalla: {done} {needed} {}", flags[2]);
        let mut name = [0u16; 20];
        let done = GetUserObjectInformationW(station, 2, name.as_mut_ptr().cast(), 40, &mut needed);
        println!("su nombre: {done} {needed} {}", narrow(&name));
    }
}

fn thread_reference() {
    unsafe {
        let (mut uses, mut object, mut got) = (0, 0, 0);
        println!("sin cuenta del hilo: {:08x}", SHGetThreadRef(&mut got));
        SHCreateThreadRef(&mut uses, &mut object);
        SHSetThreadRef(object);
        let counter = &raw const uses;
        let before = counter.read_volatile();
        SHGetThreadRef(&mut got);
        let during = counter.read_volatile();
        release(got);
        SHSetThreadRef(0);
        release(object);
        let after = counter.read_volatile();
        println!(
            "cuenta del hilo: {before} {during} {after} {}",
            got == object
        );
    }
}

// --- The machine ---

fn system() {
    unsafe {
        let mut status = [0; 12];
        check(
            "corriente",
            GetSystemPowerStatus(&mut status) == 1 && status[0] <= 1,
        );
        let text = wide("prueba");
        let reason = Reason {
            version: 0,
            flags: 1,
            text: text.as_ptr(),
            rest: [0; 2],
        };
        let request = PowerCreateRequest(&reason);
        let is_right = PowerSetRequest(request, 1) == 1 && PowerClearRequest(request, 1) == 1;
        check("no suspender", is_right && CloseHandle(request) == 1);
        let low = CreateMemoryResourceNotification(0);
        let mut is_low = -1;
        let asked = QueryMemoryResourceNotification(low, &mut is_low);
        check("aviso de poca memoria", asked == 1 && is_low == 0);
        CloseHandle(low);

        let mut size = 0;
        println!(
            "paquete: {}",
            GetCurrentPackageFullName(&mut size, null_mut())
        );
        let mut name = [0; 85];
        let length = LCIDToLocaleName(0x409, name.as_mut_ptr(), 85, 0);
        println!("idioma: {length} {}", narrow(&name));

        let (mut across, mut down) = (0, 0);
        let status = GetDpiForMonitor(MonitorFromPoint(0, 1), 0, &mut across, &mut down);
        check(
            "puntos por pulgada",
            status == 0 && across >= 96 && across == down,
        );

        let format = RegisterClipboardFormatW(wide("mi-os: Prueba").as_ptr());
        let mut name = [0; 40];
        let length = GetClipboardFormatNameW(format, name.as_mut_ptr(), 40);
        println!("formato: {length} {}", narrow(&name));

        let menu = CreatePopupMenu();
        for id in [10, 20, 30] {
            AppendMenuW(menu, 0, id, wide("x").as_ptr());
        }
        let none = GetMenuDefaultItem(menu, 0, 0) as i32;
        SetMenuDefaultItem(menu, 20, 0);
        let (id, at) = (
            GetMenuDefaultItem(menu, 0, 0),
            GetMenuDefaultItem(menu, 1, 0),
        );
        println!("la de siempre del menú: {none} {id} {at}");
        DestroyMenu(menu);
    }
}

fn account() {
    unsafe {
        let (mut user, mut size) = ([0; 257], 257);
        GetUserNameW(user.as_mut_ptr(), &mut size);
        let (mut sid, mut sid_size) = ([0; 68], 68);
        let (mut domain, mut kind) = ([0; 257], 0);
        let mut size = 257;
        let found = LookupAccountNameW(
            null(),
            user.as_ptr(),
            sid.as_mut_ptr(),
            &mut sid_size,
            domain.as_mut_ptr(),
            &mut size,
            &mut kind,
        );
        println!("cuenta del usuario: {found} {kind}");
        let (mut name, mut length, mut size) = ([0; 257], 257, 257);
        LookupAccountSidW(
            null(),
            sid.as_ptr(),
            name.as_mut_ptr(),
            &mut length,
            domain.as_mut_ptr(),
            &mut size,
            &mut kind,
        );
        check("y al revés", narrow(&name) == narrow(&user));
    }
}

fn late() {
    unsafe {
        let mut block = null_mut();
        // Those of the system, without those of any user.
        let made = CreateEnvironmentBlock(&mut block, 0, 0);
        let mut count = 0;
        while made == 1 && *block.add(count) != 0 {
            let line = std::slice::from_raw_parts(block.add(count), 32_767);
            count += line.iter().position(|&unit| unit == 0).unwrap() + 1;
        }
        check("variables para otro programa", count > 0);
        DestroyEnvironmentBlock(block);
        let (mut folder, mut size) = ([0; 260], 260);
        let done = GetProfilesDirectoryW(folder.as_mut_ptr(), &mut size);
        println!("carpetas de los usuarios: {done} {}", narrow(&folder));
        // An integer, one that does not fit and one that is not an integer.
        for value in [[19, 7, 0], [20, 1 << 40, 0], [0, 0, 0]] {
            let mut number = 0;
            let status = PropVariantToUInt32(&value, &mut number);
            println!("número: {status:08x} {number}");
        }
    }
}

fn files() {
    let folder = std::env::temp_dir().join(format!("moderno-{}", std::process::id()));
    let other = folder.join("otra");
    std::fs::create_dir_all(&folder).unwrap();
    let path = |path: &std::path::Path| wide(path.to_str().unwrap());
    unsafe {
        let made = CreateDirectoryExW(path(&folder).as_ptr(), path(&other).as_ptr(), null());
        check("carpeta como otra", made == 1 && other.is_dir());
        std::fs::write(folder.join("a.txt"), "hola").unwrap();
        let (from, to) = (path(&folder.join("a.txt")), path(&other.join("b.txt")));
        let status = CopyFile2(from.as_ptr(), to.as_ptr(), null());
        let text = std::fs::read_to_string(other.join("b.txt")).unwrap_or_default();
        println!("copia: {status} {text}");
        let missing = path(&folder.join("no está"));
        let status = CopyFile2(missing.as_ptr(), to.as_ptr(), null());
        println!("copia de lo que no está: {status:08x}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

fn main() {
    if std::env::args().len() > 9 {
        // It never gets here: it only serves to have the DLL requested.
        unsafe { MFShutdown() };
    }
    work();
    barrier();
    objects();
    drag_helper();
    keyboard();
    station();
    thread_reference();
    system();
    account();
    late();
    files();
    println!("moderno: hecho");
}
