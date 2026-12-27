//! Lo que pide SumatraPDF y no es de `gdiplus.dll`.

use crate::ventanas::{GetObjectW, Handle};
use crate::{clear_error, error, hex, narrow, wide};
use std::ffi::{CStr, CString};
use std::path::Path;
use std::ptr::{null, null_mut};

/// `MENUINFO`.
#[repr(C)]
#[derive(Default, Debug)]
struct MenuInfo {
    size: u32,
    mask: u32,
    style: u32,
    height: u32,
    background: u64,
    help: u32,
    data: u64,
}

/// `WINDOWINFO`.
#[repr(C)]
#[derive(Default)]
struct WindowInfo {
    size: u32,
    frame: [i32; 4],
    client: [i32; 4],
    style: u32,
    ex_style: u32,
    status: u32,
    borders: [u32; 2],
    class: u16,
    version: u16,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn FileTimeToDosDateTime(time: *const i64, date: *mut u16, hour: *mut u16) -> i32;
    fn DosDateTimeToFileTime(date: u16, hour: u16, time: *mut i64) -> i32;
    fn FoldStringW(flags: u32, source: *const u16, length: i32, target: *mut u16, size: i32)
    -> i32;
    fn GlobalAddAtomW(name: *const u16) -> u16;
    fn GlobalFindAtomW(name: *const u16) -> u16;
    fn GlobalGetAtomNameW(atom: u16, target: *mut u16, size: i32) -> u32;
    fn GlobalDeleteAtom(atom: u16) -> u16;
    fn WritePrivateProfileStringW(
        section: *const u16,
        key: *const u16,
        value: *const u16,
        file: *const u16,
    ) -> i32;
    fn GetThreadGroupAffinity(thread: Handle, found: *mut [u16; 8]) -> i32;
    fn GetCurrentThread() -> Handle;
    fn GlobalSize(block: Handle) -> usize;
    fn CreateFileMappingW(
        file: isize,
        security: *const u8,
        protection: u32,
        size_high: u32,
        size_low: u32,
        name: *const u16,
    ) -> Handle;
    fn MapViewOfFile(section: Handle, access: u32, high: u32, low: u32, size: usize) -> *mut u8;
    fn UnmapViewOfFile(address: *const u8) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateDIBSection(
        context: Handle,
        info: *const [u32; 10],
        usage: u32,
        bits: *mut *mut u32,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn CreateCompatibleDC(context: Handle) -> Handle;
    fn DeleteDC(context: Handle) -> i32;
    fn SelectObject(context: Handle, object: Handle) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    fn SetPixel(context: Handle, x: i32, y: i32, color: u32) -> u32;
    fn GetPixel(context: Handle, x: i32, y: i32) -> u32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn PackDDElParam(message: u32, low: u64, high: u64) -> u64;
    fn UnpackDDElParam(message: u32, packed: u64, low: *mut u64, high: *mut u64) -> i32;
    fn FreeDDElParam(message: u32, packed: u64) -> i32;
    fn CreatePopupMenu() -> Handle;
    fn DestroyMenu(menu: Handle) -> i32;
    fn SetMenuInfo(menu: Handle, info: *const MenuInfo) -> i32;
    fn GetMenuInfo(menu: Handle, info: *mut MenuInfo) -> i32;
    fn GetWindowInfo(window: Handle, info: *mut WindowInfo) -> i32;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        parameter: Handle,
    ) -> Handle;
    fn DestroyWindow(window: Handle) -> i32;
}

#[link(name = "shlwapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn StrStrW(text: *const u16, wanted: *const u16) -> *const u16;
    fn StrStrIW(text: *const u16, wanted: *const u16) -> *const u16;
    fn StrRStrIW(text: *const u16, end: *const u16, wanted: *const u16) -> *const u16;
    fn PathFindFileNameA(path: *const i8) -> *const i8;
    fn PathFindExtensionA(path: *const i8) -> *const i8;
    fn UrlEscapeW(url: *const u16, target: *mut u16, size: *mut u32, flags: u32) -> i32;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateStreamOnHGlobal(block: Handle, delete: i32, target: *mut Stream) -> i32;
    fn GetHGlobalFromStream(stream: Stream, target: *mut Handle) -> i32;
}

#[link(name = "winspool.drv", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "system" {
    fn OpenPrinterW(name: *const u16, printer: *mut Handle, defaults: Handle) -> i32;
    fn ClosePrinter(printer: Handle) -> i32;
}

type Stream = *const *const [usize; 14];

fn dates() {
    const START: i64 = 13_000_000_000;
    const SECOND: i64 = 10_000_000;
    let times = [0, 1, 10, 15, 20, 21, 30, 590];
    let times = times.map(|tenths| START * SECOND + tenths * SECOND / 10);
    let limits = [0, 119_600_063_999_999_999, 159_992_930_980_000_000];
    for time in times.into_iter().chain(limits) {
        let (mut date, mut hour) = (0, 0);
        let done = unsafe { FileTimeToDosDateTime(&time, &mut date, &mut hour) };
        println!("a DOS {time}: {done} {date:#x} {hour:#x}");
    }
    for (date, hour) in [
        (0, 0),
        (0x21, 0),
        (0x5C8F, 0xBF7D),
        (0x5C8F, 0xC000),
        (0x5C40, 0),
        (0x5C5F, 31),
    ] {
        let mut time = 5;
        let done = unsafe { DosDateTimeToFileTime(date, hour, &mut time) };
        println!("de DOS {date:#x} {hour:#x}: {done} {time}");
    }
}

fn folding() {
    for (flags, text) in [
        (0x80, "٣x²५"),
        (0x10, "ＡＢ　ﾊﾞ①ﬁ…½"),
        (0x2000, "ﬁæŒßĳǆ"),
        (0x20, "e\u{301}n\u{303}a"),
        (0x40, "éñå"),
        (0x30, "e\u{301}Ａ"),
        (0, "a"),
        (0x60, "é"),
    ] {
        let mut target = [0; 60];
        clear_error();
        let source = wide(text);
        let count = unsafe { FoldStringW(flags, source.as_ptr(), -1, target.as_mut_ptr(), 60) };
        let found = narrow(&target);
        println!("{flags:#x} {text:?}: {count} {found:?} {}", error());
    }
    let text = wide("abc");
    let mut target = [0; 2];
    let small = unsafe { FoldStringW(0x80, text.as_ptr(), 3, target.as_mut_ptr(), 2) };
    println!("sin sitio: {small} {}", error());
    let needed = unsafe { FoldStringW(0x80, text.as_ptr(), 3, null_mut(), 0) };
    println!("hacen falta: {needed}");
}

fn atoms() {
    let own = format!("Prueba{}", std::process::id());
    unsafe {
        let atom = GlobalAddAtomW(wide(&own).as_ptr());
        let again = GlobalAddAtomW(wide(&own.to_uppercase()).as_ptr());
        println!("átomos: {} {}", atom >= 0xC000, atom == again);
        let mut name = [0; 40];
        let count = GlobalGetAtomNameW(atom, name.as_mut_ptr(), 40) as usize;
        println!("su nombre: {}", narrow(&name) == own && count == own.len());
        println!("número: {}", GlobalAddAtomW(wide("#123").as_ptr()));
        println!("largo: {}", GlobalAddAtomW(wide(&"x".repeat(256)).as_ptr()));
        clear_error();
        GlobalDeleteAtom(atom);
        println!("queda: {}", GlobalFindAtomW(wide(&own).as_ptr()) == atom);
        GlobalDeleteAtom(atom);
        println!("ya no: {}", GlobalFindAtomW(wide(&own).as_ptr()));
        println!("error: {}", error());
    }
}

/// Grupo, nombre y valor de cada cambio.
type Changes<'a> = &'a [(&'a str, Option<&'a str>, Option<&'a str>)];

fn settings(folder: &Path) {
    let file = folder.join("visor.ini");
    let path = wide(file.to_str().unwrap());
    let apply = |changes: Changes| {
        for &(section, key, value) in changes {
            let (section, key, value) = (wide(section), key.map(wide), value.map(wide));
            let pointer = |text: &Option<Vec<u16>>| text.as_ref().map_or(null(), |t| t.as_ptr());
            let done = unsafe {
                WritePrivateProfileStringW(
                    section.as_ptr(),
                    pointer(&key),
                    pointer(&value),
                    path.as_ptr(),
                )
            };
            print!("{done} ");
        }
        // Windows puede guardarlo en memoria hasta que se le pide esto.
        unsafe { WritePrivateProfileStringW(null(), null(), null(), path.as_ptr()) };
        let found = std::fs::read(&file).unwrap_or_default();
        println!("{:?}", String::from_utf8_lossy(&found));
    };
    let _ = std::fs::remove_file(&file);
    apply(&[("nuevo", Some("a"), Some("1"))]);
    let cases: [(&str, Changes); 7] = [
        (
            "[a]\r\nx=1\r\n\r\n[b]\r\ny=2\r\n",
            &[
                ("a", Some("z"), Some("3")),
                ("A", Some("X"), Some("9")),
                ("b", Some("y"), None),
                ("c", Some("k"), Some("v")),
            ],
        ),
        (
            "[a]\nx = 1\n;c\n\n\n[b]",
            &[
                ("a", Some("X"), Some("5")),
                ("a", Some("w"), Some("6")),
                ("b", Some("q"), Some("7")),
            ],
        ),
        (
            "[a]\r\nx=1\r\n[b]\r\ny=2\r\n",
            &[("a", None, None), ("b", Some("y"), Some(""))],
        ),
        ("[a]\r\nx=1", &[("a", Some("y"), Some("  2 "))]),
        ("[a]", &[("zz", Some("y"), None), ("zz", None, None)]),
        ("", &[("a", Some("x"), Some("1"))]),
        ("[a]\r\nx=1\r\n;fin\r\n", &[("a", Some("y"), Some("2"))]),
    ];
    for (before, changes) in cases {
        std::fs::write(&file, before).unwrap();
        apply(changes);
    }
}

fn searches() {
    let text = wide("Hola HOLA hola AÑO");
    let start = text.as_ptr();
    let offset = |found: *const u16| match found.is_null() {
        true => -1,
        false => unsafe { found.offset_from(start) },
    };
    for wanted in ["HOLA", "hola", "año", "", "z"] {
        let wanted_text = wide(wanted);
        let wanted_text = wanted_text.as_ptr();
        let ends = [null(), start.wrapping_add(10), start.wrapping_add(11)];
        let found = unsafe {
            (
                offset(StrStrW(start, wanted_text)),
                offset(StrStrIW(start, wanted_text)),
                ends.map(|end| offset(StrRStrIW(start, end, wanted_text))),
            )
        };
        println!("buscar {wanted:?}: {found:?}");
    }
    for path in [r"C:\a\b.txt", r"a\", "x", "a.b c", r"a.b\c", "c:x.y"] {
        let text = CString::new(path).unwrap();
        let parts = unsafe {
            [
                CStr::from_ptr(PathFindFileNameA(text.as_ptr())),
                CStr::from_ptr(PathFindExtensionA(text.as_ptr())),
            ]
        };
        println!("partes de {path}: {parts:?}");
    }
}

fn addresses() {
    for url in [
        "http://a b/ñ?x y#z w",
        "a b&c%20=d+e/f\"<>{}|\\^`[]",
        r"C:\a b",
        "mailto:a b",
        "x#y",
        "http://h?a b",
        "HTTP://h/a b",
        r"http:\\h\p",
        "file:///c:/a b?c#d",
        "file:///a#b c?d e",
        "xyz:a/b",
        "xyz://h/a b",
        "ab€😀",
        "",
    ] {
        let text = wide(url);
        for flags in [0, 0x1000, 0x2000, 0x8_3000, 0x4_2000, 0xC_3000, 0x400_0000] {
            let (mut target, mut size) = ([0; 200], 200);
            let result =
                unsafe { UrlEscapeW(text.as_ptr(), target.as_mut_ptr(), &mut size, flags) };
            println!("{flags:#x} {url:?}: {result:#x} {size} {}", narrow(&target));
        }
    }
    let text = wide("a b");
    for mut size in [0, 5, 6] {
        let mut target = [0; 10];
        let result = unsafe { UrlEscapeW(text.as_ptr(), target.as_mut_ptr(), &mut size, 0) };
        println!("sitio: {result:#x} {size}");
    }
}

fn windows() {
    for message in [0x3E0, 0x3E2, 0x3E4, 0x3E5, 0x3E7, 0x3E8] {
        let (mut low, mut high) = (9, 9);
        unsafe {
            let packed = PackDDElParam(message, 3, 4);
            let done = UnpackDDElParam(message, packed, &mut low, &mut high);
            let freed = FreeDDElParam(message, packed);
            println!("DDE {message:#x}: {done} {low} {high} {freed}");
        }
    }
    let mut info = MenuInfo {
        size: size_of::<MenuInfo>() as u32,
        mask: 0x1F,
        style: 0x1000_0000,
        height: 50,
        background: 5,
        help: 6,
        data: 7,
    };
    unsafe {
        let menu = CreatePopupMenu();
        println!("menú: {}", SetMenuInfo(menu, &info));
        for mask in [0x1F, 1] {
            info = MenuInfo {
                size: info.size,
                mask,
                ..Default::default()
            };
            println!("{} {info:?}", GetMenuInfo(menu, &mut info));
        }
        DestroyMenu(menu);
        println!("sin menú: {} {}", GetMenuInfo(menu, &mut info), error());
        info.size = 3;
        println!("mal tamaño: {} {}", GetMenuInfo(menu, &mut info), error());

        const POPUP: u32 = 0x8000_0000;
        let (class, title) = (wide("Static"), wide(""));
        let (class, title) = (class.as_ptr(), title.as_ptr());
        let window = CreateWindowExW(0, class, title, POPUP, 10, 20, 300, 200, 0, 0, 0, 0);
        let mut found = WindowInfo {
            size: size_of::<WindowInfo>() as u32,
            ..Default::default()
        };
        let done = GetWindowInfo(window, &mut found);
        println!(
            "ventana: {done} {} {:?} {:?} {:#x} {:#x} {} {:?} {:#x}",
            found.size,
            found.frame,
            found.client,
            found.style & POPUP,
            found.ex_style,
            found.status,
            found.borders,
            found.version,
        );
        println!("con clase: {}", found.class >= 0xC000);
        DestroyWindow(window);
        println!("sin ventana: {}", GetWindowInfo(window, &mut found));
    }
}

fn streams() {
    type Move = unsafe extern "system" fn(Stream, *mut u8, u32, *mut u32) -> i32;
    type Seek = unsafe extern "system" fn(Stream, i64, u32, *mut u64) -> i32;
    type SetSize = unsafe extern "system" fn(Stream, u64) -> i32;
    type Release = unsafe extern "system" fn(Stream) -> u32;
    unsafe {
        let mut stream = null();
        println!("flujo: {:#x}", CreateStreamOnHGlobal(0, 1, &mut stream));
        let table = &**stream;
        let read: Move = std::mem::transmute(table[3]);
        let write: Move = std::mem::transmute(table[4]);
        let seek: Seek = std::mem::transmute(table[5]);
        let set_size: SetSize = std::mem::transmute(table[6]);
        let release: Release = std::mem::transmute(table[2]);
        let (mut done, mut at) = (0, 0);
        let mut data = *b"0123456789";
        for _ in 0..3 {
            let result = write(stream, data.as_mut_ptr(), 10, &mut done);
            println!("escribir: {result:#x} {done}");
        }
        println!("ir: {:#x} {at}", seek(stream, -4, 2, &mut at));
        println!("en {at}");
        let result = read(stream, data.as_mut_ptr(), 10, &mut done);
        println!("leer: {result:#x} {done} {}", hex(&data[..done as usize]));
        println!("cortar: {:#x}", set_size(stream, 3));
        println!("alargar: {:#x}", set_size(stream, 6));
        seek(stream, 0, 0, null_mut());
        let result = read(stream, data.as_mut_ptr(), 10, &mut done);
        println!("leer: {result:#x} {done} {}", hex(&data[..done as usize]));
        let mut block = 0;
        println!("bloque: {:#x}", GetHGlobalFromStream(stream, &mut block));
        println!("tiene sitio: {}", GlobalSize(block) >= 6);
        println!("soltar: {}", release(stream));
    }
}

/// Un mapa de bits en una sección que ve también el programa, y que se cierra antes que él.
fn sections() {
    const SIZE: usize = 0x2_0000;
    let info = [40u32, 4, -2i32 as u32, 0x20_0001, 0, 0, 0, 0, 0, 0];
    for offset in [0u32, 32, 0x1_0010, 2] {
        unsafe {
            let section = CreateFileMappingW(-1, null(), 4, 0, SIZE as u32, null());
            let view = MapViewOfFile(section, 2, 0, 0, 0);
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(0, &info, 0, &mut bits, section, offset);
            print!("sección en {offset:#x}: {} {}", bitmap != 0, bits.is_null());
            if bitmap != 0 {
                view.add(offset as usize).cast::<u32>().write(0x12_3456);
                let context = CreateCompatibleDC(0);
                let old = SelectObject(context, bitmap);
                SetPixel(context, 1, 1, 0xFF);
                CloseHandle(section);
                let seen = view.add(offset as usize + 20).cast::<u32>().read();
                UnmapViewOfFile(view);
                print!(
                    " {:#x} {seen:#x} {:#x}",
                    GetPixel(context, 0, 0),
                    bits.add(5).read()
                );
                let mut description = [0u64; 13];
                let size = GetObjectW(bitmap, 104, description.as_mut_ptr().cast());
                print!(
                    " {size} {} {}",
                    description[11] as usize == section as usize,
                    description[12]
                );
                SelectObject(context, old);
                DeleteObject(bitmap);
                DeleteDC(context);
            }
            println!();
        }
    }
}

fn other() {
    let mut affinity = [9; 8];
    let done = unsafe { GetThreadGroupAffinity(GetCurrentThread(), &mut affinity) };
    let is_some = affinity[..4] != [0; 4];
    println!("procesadores: {done} {is_some} {:?}", &affinity[4..]);
    let (name, mut printer) = (wide("no hay ninguna que se llame así"), 0);
    let opened = unsafe { OpenPrinterW(name.as_ptr(), &mut printer, 0) };
    println!("impresora: {opened} {}", error());
    println!("cerrarla: {} {}", unsafe { ClosePrinter(0) }, error());
}

pub fn run(folder: &Path) {
    dates();
    folding();
    atoms();
    settings(folder);
    searches();
    addresses();
    windows();
    streams();
    sections();
    other();
}
