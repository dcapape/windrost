//! From `kernel32.dll`, `dbghelp.dll`, `sensapi.dll` and COM.

use crate::{clear_error, error, narrow, wide};
use std::ffi::{CStr, c_char, c_void};
use std::path::Path;
use std::ptr::{self, null};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

type Handle = usize;
type Work = unsafe extern "system" fn(Handle, Handle, Handle);

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn lstrcpyW(target: *mut u16, source: *const u16) -> *mut u16;
    fn lstrcatW(target: *mut u16, source: *const u16) -> *mut u16;
    fn lstrcpynW(target: *mut u16, source: *const u16, size: i32) -> *mut u16;
    fn lstrcpynA(target: *mut c_char, source: *const c_char, size: i32) -> *mut c_char;
    fn lstrcmpW(a: *const u16, b: *const u16) -> i32;
    fn lstrcmpiW(a: *const u16, b: *const u16) -> i32;
    fn lstrcmpiA(a: *const c_char, b: *const c_char) -> i32;
    fn MulDiv(number: i32, by: i32, divisor: i32) -> i32;
    fn LCMapStringA(
        locale: u32,
        flags: u32,
        source: *const c_char,
        length: i32,
        target: *mut u8,
        size: i32,
    ) -> i32;
    fn LCMapStringW(
        locale: u32,
        flags: u32,
        source: *const u16,
        length: i32,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn NormalizeString(
        form: i32,
        source: *const u16,
        length: i32,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn ReplaceFileW(
        replaced: *const u16,
        replacement: *const u16,
        backup: *const u16,
        flags: u32,
        exclude: u64,
        reserved: u64,
    ) -> i32;
    fn IsWow64Process2(process: Handle, translated: *mut u16, native: *mut u16) -> i32;
    fn GetCurrentPackageFullName(length: *mut u32, name: *mut u16) -> i32;
    fn GetStringTypeExA(
        locale: u32,
        class: u32,
        source: *const c_char,
        length: i32,
        target: *mut u16,
    ) -> i32;
    fn GetStringTypeExW(
        locale: u32,
        class: u32,
        source: *const u16,
        length: i32,
        target: *mut u16,
    ) -> i32;
    fn GetLocaleInfoW(locale: u32, kind: u32, target: *mut u16, size: i32) -> i32;
    fn GetLocaleInfoA(locale: u32, kind: u32, target: *mut u8, size: i32) -> i32;
    fn GetLocaleInfoEx(locale: *const u16, kind: u32, target: *mut u16, size: i32) -> i32;
    fn GetDateFormatEx(
        locale: *const u16,
        flags: u32,
        time: *const [u16; 8],
        format: *const u16,
        target: *mut u16,
        size: i32,
        calendar: *const u16,
    ) -> i32;
    fn GetTimeFormatEx(
        locale: *const u16,
        flags: u32,
        time: *const [u16; 8],
        format: *const u16,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn GetPrivateProfileStringW(
        section: *const u16,
        key: *const u16,
        default: *const u16,
        target: *mut u16,
        size: u32,
        file: *const u16,
    ) -> u32;
    fn GetPrivateProfileIntW(
        section: *const u16,
        key: *const u16,
        default: i32,
        file: *const u16,
    ) -> u32;
    fn GetPrivateProfileSectionNamesW(target: *mut u16, size: u32, file: *const u16) -> u32;
    fn RegisterApplicationRestart(command: *const u16, flags: u32) -> i32;
    fn UnregisterApplicationRestart() -> i32;
    fn GetApplicationRestartSettings(
        process: Handle,
        command: *mut u16,
        size: *mut u32,
        flags: *mut u32,
    ) -> i32;
    fn CreateThreadpoolWork(callback: Work, context: Handle, environment: Handle) -> Handle;
    fn SubmitThreadpoolWork(work: Handle);
    fn CloseThreadpoolWork(work: Handle);
    fn FreeLibraryWhenCallbackReturns(instance: Handle, module: Handle);
    fn LoadLibraryW(name: *const u16) -> Handle;
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn FindFirstStreamW(name: *const u16, level: u32, data: *mut c_void, flags: u32) -> isize;
}

#[link(name = "dbghelp", kind = "raw-dylib")]
unsafe extern "system" {
    fn ImageNtHeader(base: *const u8) -> *const u8;
}

#[link(name = "sensapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn IsDestinationReachableW(destination: *const u16, quality: *mut c_void) -> i32;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: Handle, options: u32) -> i32;
    fn CoUninitialize();
    fn CoGetObjectContext(id: *const [u32; 4], target: *mut *const *const ContextTable) -> i32;
}

const ENGLISH: u32 = 0x409;

fn texts() {
    let mut target = [0xFFFFu16; 16];
    let start = target.as_mut_ptr();
    unsafe {
        let same = lstrcpyW(start, wide("uno").as_ptr()) == start;
        let same = same && lstrcatW(start, wide(" dos").as_ptr()) == start;
        println!("copiar y añadir: {same} {:?}", narrow(&target));
        for size in [0, 1, 4, 16] {
            target.fill(0xFFFF);
            let same = lstrcpynW(start, wide("largo").as_ptr(), size) == start;
            println!("copiar {size}: {same} {:x?}", &target[..7]);
            let mut bytes = [0x7Fu8; 16];
            let start = bytes.as_mut_ptr().cast();
            let same = lstrcpynA(start, c"largo".as_ptr(), size) == start;
            println!("copiar {size}: {same} {:x?}", &bytes[..7]);
        }
        println!(
            "nulos: {}",
            lstrcpyW(ptr::null_mut(), wide("a").as_ptr()).is_null()
        );
    }
    let words = [
        "it's", "its", "itsa", "-a", "--a", "a-", "a-B", "aB", "A-b", "a_b", "a.b", "a1", "1a",
        "é", "É", "eé", "éa", "e", "f", "ñ", "n", "o", "'", "-", ".a", "a+b", "", "a", "A", "b",
        "B", "coop", "co-op", "Zeta", "zorro", "10", "9", "a b", "ab",
    ];
    let bytes = [
        c"", c"a", c"A", c"b", c"B", c"coop", c"co-op", c"Zeta", c"zorro",
    ];
    for (name, compare) in [
        ("lstrcmp", lstrcmpW as unsafe extern "system" fn(_, _) -> _),
        ("lstrcmpi", lstrcmpiW),
    ] {
        for a in words {
            let row = words.map(|b| unsafe { compare(wide(a).as_ptr(), wide(b).as_ptr()) });
            println!("{name} {a:?}: {row:?}");
        }
    }
    for a in bytes {
        let row = bytes.map(|b| unsafe { lstrcmpiA(a.as_ptr(), b.as_ptr()) });
        println!("lstrcmpiA {a:?}: {row:?}");
    }
    let compare = |a: *const u16, b: *const u16| unsafe { lstrcmpW(a, b) };
    let text = wide("a");
    println!(
        "con nulos: {} {} {}",
        compare(null(), text.as_ptr()),
        compare(text.as_ptr(), null()),
        compare(null(), null())
    );
    keys(&words);

    for [number, by, divisor] in [
        [7, 3, 2],
        [-7, 3, 2],
        [5, 1, 2],
        [i32::MAX, 2, 4],
        [i32::MAX, i32::MAX, 1],
        [1, 1, 0],
        [10, 96, 72],
        [100, -3, 7],
    ] {
        let result = unsafe { MulDiv(number, by, divisor) };
        println!("MulDiv({number}, {by}, {divisor}) = {result}");
    }
}

/// The numbers in sort keys are specific to each system: all that counts is that comparing them
/// gives the same as comparing the texts.
fn keys(words: &[&str]) {
    const SORT_KEY: u32 = 0x400;
    const IGNORE_CASE: u32 = 1;
    let key = |word: &str, flags: u32| {
        let mut target = [0u8; 200];
        let word = wide(word);
        let place = target.as_mut_ptr().cast();
        let size =
            unsafe { LCMapStringW(ENGLISH, SORT_KEY | flags, word.as_ptr(), -1, place, 200) };
        assert!(size > 0 && target[size as usize - 1] == 0);
        target[..size as usize].to_vec()
    };
    let mut wrong = 0;
    for a in words {
        for b in words {
            let (one, other) = (wide(a), wide(b));
            for (flags, expected) in [
                (0, unsafe { lstrcmpW(one.as_ptr(), other.as_ptr()) }),
                (IGNORE_CASE, unsafe {
                    lstrcmpiW(one.as_ptr(), other.as_ptr())
                }),
            ] {
                let order = key(a, flags).cmp(&key(b, flags)) as i32;
                wrong += (order != expected) as u32;
            }
        }
    }
    println!("claves de orden que no coinciden: {wrong}");
}

fn normalized() {
    let texts = [
        "cañón",
        "can\u{303}o\u{301}n",
        "ﬁn ① ｱﾊﾟ",
        "\u{1E9B}\u{323}",
        "한글 Å Ω",
        "",
    ];
    for form in [1, 2, 5, 6, 3] {
        for text in texts {
            clear_error();
            let (source, mut target) = (wide(text), [0u16; 80]);
            let place = target.as_mut_ptr();
            // SAFETY: the pointers are valid during the call.
            let size = unsafe { NormalizeString(form, source.as_ptr(), -1, place, 80) };
            let error = if size <= 0 { error() } else { 0 };
            let units = &target[..size.max(0) as usize];
            println!("NormalizeString {form} {text:?}: {size} {units:x?} {error}");
        }
    }
    let broken = [0x61u16, 0x62, 0xD800, 0x63];
    let mut target = [0u16; 8];
    clear_error();
    // SAFETY: the pointers are valid during the call.
    let size = unsafe { NormalizeString(1, broken.as_ptr(), 4, target.as_mut_ptr(), 8) };
    println!("NormalizeString de medio carácter: {size} {}", error());

    let (mut translated, mut native, mut length) = (9, 9, 0);
    // SAFETY: the pointers are valid during each call, and -1 is this process.
    let (result, package) = unsafe {
        (
            IsWow64Process2(usize::MAX, &mut translated, &mut native),
            GetCurrentPackageFullName(&mut length, ptr::null_mut()),
        )
    };
    println!("procesador: {result} {translated:#x} {native:#x}; paquete: {package}");
}

fn national() {
    const LOWERCASE: u32 = 0x100;
    const UPPERCASE: u32 = 0x200;
    for (flags, length, size) in [
        (LOWERCASE, -1, 20),
        (UPPERCASE, -1, 20),
        (UPPERCASE, 3, 20),
        (UPPERCASE, -1, 0),
        (UPPERCASE, -1, 3),
        (UPPERCASE, 0, 20),
    ] {
        clear_error();
        let mut target = [b'.'; 20];
        let source = c"Hola, Mundo".as_ptr();
        let place = target.as_mut_ptr();
        let result = unsafe { LCMapStringA(ENGLISH, flags, source, length, place, size) };
        let shown = match result {
            0 => format!("error {}", error()),
            _ => format!("{:?}", target.escape_ascii().to_string()),
        };
        println!("LCMapStringA {flags:#x} {length} {size}: {result} {shown}");
    }
    for class in [1, 2, 4] {
        let (mut wide_types, mut types) = ([0u16; 8], [0u16; 8]);
        let results = unsafe {
            let text = wide("aZ 9.\t_");
            [
                GetStringTypeExW(ENGLISH, class, text.as_ptr(), -1, wide_types.as_mut_ptr()),
                GetStringTypeExA(ENGLISH, class, c"aZ 9.\t_".as_ptr(), -1, types.as_mut_ptr()),
            ]
        };
        println!(
            "clase {class}: {results:?} {wide_types:x?} {}",
            types == wide_types
        );
    }

    const NO_USER_CHANGES: u32 = 0x8000_0000;
    let name = wide("en-US");
    for kind in [
        0x01, 0x0E, 0x0F, 0x14, 0x1F, 0x20, 0x28, 0x29, 0x2A, 0x30, 0x31, 0x38, 0x43, 0x44, 0x59,
        0x5A, 0x5C, 0x1001, 0x1002, 0x1003, 0x7FFF,
    ] {
        clear_error();
        let mut text = [0u16; 80];
        let mut other = [0u16; 80];
        let mut bytes = [0u8; 80];
        let kind_asked = kind | NO_USER_CHANGES;
        let sizes = unsafe {
            [
                GetLocaleInfoEx(name.as_ptr(), kind_asked, text.as_mut_ptr(), 80),
                GetLocaleInfoW(ENGLISH, kind_asked, other.as_mut_ptr(), 80),
                GetLocaleInfoA(ENGLISH, kind_asked, bytes.as_mut_ptr(), 80),
                GetLocaleInfoEx(name.as_ptr(), kind_asked, ptr::null_mut(), 0),
            ]
        };
        let bytes = CStr::from_bytes_until_nul(&bytes)
            .unwrap()
            .to_string_lossy();
        let error = if sizes[0] == 0 { error() } else { 0 };
        println!(
            "dato {kind:#x}: {sizes:?} {:?} {bytes:?} {} {error}",
            narrow(&text),
            text == other
        );
    }
    const AS_NUMBER: u32 = 0x2000_0000;
    for kind in [0x01u32, 0x0D, 0x11] {
        let mut number = 0u32;
        let place = (&raw mut number).cast();
        let kind_asked = kind | AS_NUMBER | NO_USER_CHANGES;
        let size = unsafe { GetLocaleInfoW(ENGLISH, kind_asked, place, 2) };
        println!("número {kind:#x}: {size} {number}");
    }

    // Thursday, March 5, 2026, at 15:07:09.
    let time = [2026u16, 3, 4, 5, 15, 7, 9, 0];
    let format = |date: bool, flags: u32, picture: Option<&str>, size: i32| {
        clear_error();
        let picture = picture.map(wide);
        let picture = picture.as_ref().map_or(null(), |picture| picture.as_ptr());
        let mut target = [0u16; 80];
        let place = if size == 0 {
            ptr::null_mut()
        } else {
            target.as_mut_ptr()
        };
        let locale = name.as_ptr();
        let length = unsafe {
            match date {
                true => GetDateFormatEx(locale, flags, &time, picture, place, size, null()),
                false => GetTimeFormatEx(locale, flags, &time, picture, place, size),
            }
        };
        let error = if length == 0 { error() } else { 0 };
        let what = if date { "fecha" } else { "hora" };
        println!("{what} {flags:#x}: {length} {error} {:?}", narrow(&target));
    };
    const LONG: u32 = 2;
    format(true, NO_USER_CHANGES, None, 80);
    format(true, NO_USER_CHANGES | LONG, None, 80);
    format(
        true,
        0,
        Some("yyyy-MM-dd ddd dddd d MMM MMMM M yy 'de' ''"),
        80,
    );
    format(true, 0, Some("yyyy"), 0);
    format(true, 0, Some("yyyy"), 3);
    format(false, NO_USER_CHANGES, None, 80);
    format(false, 0, Some("HH:mm:ss h hh H m s t tt 'h'"), 80);
    for flags in [1, 2, 4, 8] {
        format(false, flags | NO_USER_CHANGES, None, 80);
    }
}

fn profile(folder: &Path) {
    let path = folder.join("p.ini");
    let content = "; nada\r\n[Uno]\r\nclave = valor \r\nVacia=\r\nnumero=42x\r\nhex=0x1F\r\n\
        negativo=-5\r\ncomillas=\"a b\"\r\nsimples=' c '\r\nrepetida=1\r\nrepetida=2\r\n\r\n\
        [ Dos ]\r\nclave=otra=cosa\r\nsin igual\r\n[uno]\r\ntarde=1\r\n[Tres]";
    std::fs::write(&path, content).unwrap();
    let file = wide(path.to_str().unwrap());
    let missing = wide(folder.join("no-esta.ini").to_str().unwrap());
    let string = |section: Option<&str>, key: Option<&str>, size: usize, file: &[u16]| {
        let (section_text, key_text) = (section.map(wide), key.map(wide));
        let pointer = |text: &Option<Vec<u16>>| text.as_ref().map_or(null(), |t| t.as_ptr());
        let mut target = [0u16; 200];
        let length = unsafe {
            GetPrivateProfileStringW(
                pointer(&section_text),
                pointer(&key_text),
                wide("defecto ").as_ptr(),
                target.as_mut_ptr(),
                size as u32,
                file.as_ptr(),
            )
        };
        let text = String::from_utf16_lossy(&target[..length as usize]);
        println!("{section:?} {key:?} {size}: {length} {text:?}");
    };
    for key in [
        "clave", "CLAVE", "vacia", "numero", "comillas", "simples", "repetida", "tarde", "falta",
    ] {
        string(Some("uno"), Some(key), 200, &file);
    }
    string(Some("Dos"), Some("clave"), 200, &file);
    string(Some("Dos"), None, 200, &file);
    string(Some("Uno"), None, 200, &file);
    string(Some("Uno"), None, 12, &file);
    string(None, None, 200, &file);
    string(None, None, 8, &file);
    string(Some("Uno"), Some("clave"), 4, &file);
    string(Some("Uno"), Some("clave"), 200, &missing);
    for key in ["numero", "hex", "negativo", "clave", "vacia", "falta"] {
        let number = unsafe {
            GetPrivateProfileIntW(wide("Uno").as_ptr(), wide(key).as_ptr(), 77, file.as_ptr())
        };
        println!("número {key}: {}", number as i32);
    }
    for (size, file) in [(200, &file), (8, &file), (200, &missing)] {
        let mut target = [0u16; 200];
        let length =
            unsafe { GetPrivateProfileSectionNamesW(target.as_mut_ptr(), size, file.as_ptr()) };
        let text = String::from_utf16_lossy(&target[..length as usize]);
        println!("secciones {size}: {length} {text:?}");
    }
}

/// The number of times the work has been done.
static DONE: AtomicU32 = AtomicU32::new(0);
static LIBRARY: std::sync::OnceLock<Handle> = std::sync::OnceLock::new();

fn wait_until(condition: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !condition() {
        if start.elapsed() > Duration::from_secs(10) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    true
}

fn pool() {
    unsafe extern "system" fn add(_instance: Handle, context: Handle, _work: Handle) {
        DONE.fetch_add(context as u32, SeqCst);
    }
    /// It only finishes if there is another thread to do the second one.
    unsafe extern "system" fn meet(_instance: Handle, _context: Handle, _work: Handle) {
        DONE.fetch_add(1, SeqCst);
        wait_until(|| DONE.load(SeqCst) >= 302);
    }
    unsafe extern "system" fn unload(instance: Handle, _context: Handle, _work: Handle) {
        unsafe { FreeLibraryWhenCallbackReturns(instance, *LIBRARY.get().unwrap()) };
        DONE.store(1000, SeqCst);
    }
    unsafe {
        let work = CreateThreadpoolWork(add, 3, 0);
        (0..100).for_each(|_| SubmitThreadpoolWork(work));
        // What has already been requested is done anyway.
        CloseThreadpoolWork(work);
        let done = wait_until(|| DONE.load(SeqCst) == 300);
        println!("trabajos: {done} {}", DONE.load(SeqCst));

        let work = CreateThreadpoolWork(meet, 0, 0);
        (0..2).for_each(|_| SubmitThreadpoolWork(work));
        CloseThreadpoolWork(work);
        println!("a la vez: {}", wait_until(|| DONE.load(SeqCst) == 302));

        // windrost does not remove DLLs from memory: only that the work finishes is checked.
        LIBRARY
            .set(LoadLibraryW(wide("version.dll").as_ptr()))
            .unwrap();
        let work = CreateThreadpoolWork(unload, 0, 0);
        SubmitThreadpoolWork(work);
        CloseThreadpoolWork(work);
        let done = wait_until(|| DONE.load(SeqCst) == 1000);
        println!("soltar una DLL al terminar: {done}");
    }
}

fn restart() {
    let current = -1isize as Handle;
    let settings = |size: u32| {
        let (mut target, mut size, mut flags) = ([0u16; 40], size, 77);
        let result = unsafe {
            GetApplicationRestartSettings(current, target.as_mut_ptr(), &mut size, &mut flags)
        } as u32;
        match result {
            0 => println!("reinicio: {size} {flags} {:?}", narrow(&target)),
            // The size it takes only makes sense if there is not enough room.
            0x8007_007A => println!("reinicio: {result:#x} {size}"),
            _ => println!("reinicio: {result:#x}"),
        }
    };
    unsafe {
        settings(40);
        println!(
            "{:#x}",
            RegisterApplicationRestart(wide("-abrir \"a b\"").as_ptr(), 3)
        );
        settings(40);
        settings(4);
        println!("{:#x}", RegisterApplicationRestart(null(), 0));
        settings(40);
        println!("{:#x}", UnregisterApplicationRestart());
        settings(40);
    }
}

/// Table of `IContextCallback`.
#[repr(C)]
struct ContextTable {
    query: usize,
    add: usize,
    release: unsafe extern "system" fn(*const *const ContextTable) -> u32,
    call: unsafe extern "system" fn(
        *const *const ContextTable,
        unsafe extern "system" fn(*mut u32) -> i32,
        *mut u32,
        *const [u32; 4],
        i32,
        Handle,
    ) -> i32,
}

fn context() {
    const UNKNOWN: [u32; 4] = [0, 0, 0xC0, 0x4600_0000];
    const CALLBACK: [u32; 4] = [0x1DA, 0, 0xC0, 0x4600_0000];
    const OTHER: [u32; 4] = [0x1234, 0, 0xC0, 0x4600_0000];
    unsafe extern "system" fn double(data: *mut u32) -> i32 {
        unsafe { *data *= 2 };
        7
    }
    let get = |id: &[u32; 4]| {
        let mut object = null();
        let result = unsafe { CoGetObjectContext(id, &mut object) };
        println!("contexto: {result:#x} {}", !object.is_null());
        object
    };
    get(&CALLBACK);
    unsafe {
        const ALONE: u32 = 2;
        CoInitializeEx(0, ALONE);
        let release = |object: *const *const ContextTable| ((**object).release)(object);
        release(get(&UNKNOWN));
        get(&OTHER);
        let object = get(&CALLBACK);
        let mut data = 21;
        let result = ((**object).call)(object, double, &mut data, &CALLBACK, 5, 0);
        println!("llamada: {result} {data}");
        release(object);
        CoUninitialize();
    }
}

/// A file in the place of another.
fn replaced(folder: &Path) {
    use std::fs;
    use std::os::windows::fs::MetadataExt;
    let folder = folder.join("reemplazar");
    fs::create_dir(&folder).unwrap();
    fs::create_dir(folder.join("carpeta")).unwrap();
    let path = |name: &str| wide(folder.join(name).to_str().unwrap());
    let run = |old: &str, new: &str, backup: Option<&str>| {
        clear_error();
        let (old, new, backup) = (path(old), path(new), backup.map(path));
        let backup = backup.as_ref().map_or(null(), |backup| backup.as_ptr());
        let done = unsafe { ReplaceFileW(old.as_ptr(), new.as_ptr(), backup, 0, 0, 0) };
        let code = if done == 0 { error() } else { 0 };
        let mut files: Vec<String> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.path().is_file())
            .map(|entry| {
                let name = entry.file_name().into_string().unwrap();
                format!("{name}={}", fs::read_to_string(entry.path()).unwrap())
            })
            .collect();
        files.sort();
        println!("reemplazar: {done} {code} {files:?}");
    };
    let write = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
    write("a", "viejo");
    let created = fs::metadata(folder.join("a")).unwrap().creation_time();
    std::thread::sleep(std::time::Duration::from_millis(50));
    write("b", "nuevo");
    run("a", "b", None);
    write("b", "otro");
    write("copia", "la de antes");
    run("a", "b", Some("copia"));
    let kept = |name| fs::metadata(folder.join(name)).unwrap().creation_time() == created;
    println!("  creación: {} {}", kept("a"), kept("copia"));
    write("b", "resto");
    run("no-esta", "b", None);
    run("a", "no-esta", None);
    run("a", "a", None);
    run("a", "b", Some("b"));
    run("a", "b", Some("carpeta"));
    run("a", "b", Some(r"no-esta\copia"));
    run("carpeta", "b", None);
    run("a", "carpeta", None);
    let read_only = |yes| {
        let mut permissions = fs::metadata(folder.join("a")).unwrap().permissions();
        permissions.set_readonly(yes);
        fs::set_permissions(folder.join("a"), permissions).unwrap();
    };
    read_only(true);
    run("a", "b", None);
    run("b", "a", None);
    read_only(false);
    fs::remove_dir_all(&folder).unwrap();
}

pub fn run(folder: &Path) {
    texts();
    normalized();
    national();
    profile(folder);
    replaced(folder);
    pool();
    restart();
    context();
    unsafe {
        let base = GetModuleHandleW(null()) as *const u8;
        let header = ImageNtHeader(base);
        let start = base.add(0x3C).cast::<u32>().read_unaligned() as usize;
        println!("cabecera: {}", header == base.add(start));
        for wrong in [null(), wide("nada que ver").as_ptr().cast()] {
            clear_error();
            println!("cabecera: {} {}", ImageNtHeader(wrong).is_null(), error());
        }
        let missing = wide(folder.join("no-esta").to_str().unwrap());
        let mut data = [0u64; 80];
        let found = FindFirstStreamW(missing.as_ptr(), 0, data.as_mut_ptr().cast(), 0);
        println!("flujos: {found} {}", error());
        clear_error();
        let found = IsDestinationReachableW(wide("localhost").as_ptr(), ptr::null_mut());
        println!("alcanzable: {found} {}", error());
    }
}
