//! Goes through `version`, `imm32`, `dwmapi`, `uxtheme` and `winmm`. With `compare`, only what must
//! be the same on Windows and on windrost. With nothing, it checks how windrost answers what it does not
//! have: input editor, composition, themes and sound.

#![no_std]
#![no_main]

use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use programas::{GetLastError, SetLastError, Text, say, show, w};

programas::comun::crt!();

/// Address of a piece of data, for the functions that accept anything.
type Address = u64;

#[link(name = "version")]
unsafe extern "system" {
    fn GetFileVersionInfoA(name: *const u8, handle: u32, size: u32, target: *mut u8) -> i32;
    fn GetFileVersionInfoExW(f: u32, name: *const u16, h: u32, size: u32, target: *mut u8) -> i32;
    fn GetFileVersionInfoSizeA(name: *const u8, handle: *mut u32) -> u32;
    fn GetFileVersionInfoSizeExW(flags: u32, name: *const u16, handle: *mut u32) -> u32;
    fn GetFileVersionInfoSizeW(name: *const u16, handle: *mut u32) -> u32;
    fn GetFileVersionInfoW(name: *const u16, handle: u32, size: u32, target: *mut u8) -> i32;
    fn VerQueryValueA(d: *mut u8, path: *const u8, value: *mut *const u8, size: *mut u32) -> i32;
    fn VerQueryValueW(d: *const u8, path: *const u16, value: *mut *const u8, n: *mut u32) -> i32;
}

#[link(name = "imm32")]
unsafe extern "system" {
    fn ImmAssociateContext(window: u64, context: u64) -> u64;
    fn ImmAssociateContextEx(window: u64, context: u64, flags: u32) -> i32;
    fn ImmDisableIME(thread: u32) -> i32;
    fn ImmEscapeW(layout: u64, context: u64, escape: u32, data: Address) -> i64;
    fn ImmGetCompositionStringW(context: u64, what: u32, target: Address, size: u32) -> i32;
    fn ImmGetContext(window: u64) -> u64;
    fn ImmGetConversionStatus(context: u64, mode: *mut u32, sentence: *mut u32) -> i32;
    fn ImmGetOpenStatus(context: u64) -> i32;
    fn ImmNotifyIME(context: u64, action: u32, index: u32, value: u32) -> i32;
    fn ImmReleaseContext(window: u64, context: u64) -> i32;
    fn ImmSetCandidateWindow(context: u64, form: Address) -> i32;
    fn ImmSetCompositionFontW(context: u64, font: Address) -> i32;
    fn ImmSetCompositionStringW(c: u64, what: u32, a: Address, n: u32, b: Address, m: u32) -> i32;
    fn ImmSetCompositionWindow(context: u64, form: Address) -> i32;
    fn ImmSetConversionStatus(context: u64, mode: u32, sentence: u32) -> i32;
    fn ImmSetOpenStatus(context: u64, open: i32) -> i32;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
    fn DwmDefWindowProc(window: u64, m: u32, wide: u64, long: u64, result: *mut u64) -> i32;
    fn DwmEnableBlurBehindWindow(window: u64, blur: Address) -> i32;
    fn DwmExtendFrameIntoClientArea(window: u64, margins: *const Rect) -> i32;
    fn DwmFlush() -> i32;
    fn DwmGetColorizationColor(color: *mut u32, opaque: *mut i32) -> i32;
    fn DwmGetCompositionTimingInfo(window: u64, information: Address) -> i32;
    fn DwmGetWindowAttribute(window: u64, which: u32, value: *mut Rect, size: u32) -> i32;
    fn DwmIsCompositionEnabled(enabled: *mut i32) -> i32;
    fn DwmSetWindowAttribute(window: u64, which: u32, value: *const u32, size: u32) -> i32;
}

#[link(name = "uxtheme")]
unsafe extern "system" {
    fn BeginBufferedAnimation(
        window: u64,
        context: u64,
        area: *const Rect,
        format: u32,
        paint: Address,
        animation: *const [u32; 6],
        from: *mut u64,
        to: *mut u64,
    ) -> u64;
    fn BufferedPaintInit() -> i32;
    fn BufferedPaintRenderAnimation(window: u64, context: u64) -> i32;
    fn BufferedPaintStopAllAnimations(window: u64) -> i32;
    fn BufferedPaintUnInit() -> i32;
    fn CloseThemeData(theme: u64) -> i32;
    fn DrawThemeBackground(t: u64, c: u64, p: i32, s: i32, a: *const Rect, cut: *const Rect)
    -> i32;
    fn DrawThemeParentBackground(window: u64, context: u64, area: *const Rect) -> i32;
    fn DrawThemeTextEx(
        theme: u64,
        context: u64,
        part: i32,
        state: i32,
        text: *const u16,
        length: i32,
        flags: u32,
        area: *mut Rect,
        options: Address,
    ) -> i32;
    fn EnableThemeDialogTexture(window: u64, flags: u32) -> i32;
    fn EndBufferedAnimation(animation: u64, update: i32) -> i32;
    fn GetThemeBackgroundContentRect(
        theme: u64,
        context: u64,
        part: i32,
        state: i32,
        area: *const Rect,
        content: *mut Rect,
    ) -> i32;
    fn GetThemeFont(t: u64, c: u64, part: i32, s: i32, property: i32, font: Address) -> i32;
    fn GetThemePartSize(
        theme: u64,
        context: u64,
        part: i32,
        state: i32,
        area: *const Rect,
        which: i32,
        size: *mut [i32; 2],
    ) -> i32;
    fn GetThemeTransitionDuration(t: u64, p: i32, a: i32, b: i32, w: i32, d: *mut u32) -> i32;
    fn IsAppThemed() -> i32;
    fn IsThemeActive() -> i32;
    fn OpenThemeData(window: u64, classes: *const u16) -> u64;
    fn SetWindowTheme(window: u64, application: *const u16, classes: *const u16) -> i32;
}

type Callback = extern "system" fn(u32, u32, u64, u64, u64);

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundA(sound: *const u8, module: u64, flags: u32) -> i32;
    fn PlaySoundW(sound: *const u16, module: u64, flags: u32) -> i32;
    fn mciSendStringW(command: *const u16, answer: *mut u16, size: u32, window: u64) -> u32;
    fn timeBeginPeriod(period: u32) -> u32;
    fn timeEndPeriod(period: u32) -> u32;
    fn timeGetDevCaps(target: *mut [u32; 2], size: u32) -> u32;
    fn timeGetTime() -> u32;
    fn timeKillEvent(id: u32) -> u32;
    fn timeSetEvent(delay: u32, resolution: u32, target: u64, user: u64, flags: u32) -> u32;
    fn waveInGetNumDevs() -> u32;
    fn waveOutGetNumDevs() -> u32;
    fn waveOutOpen(d: *mut u64, n: u32, f: *const Format, c: u64, i: u64, flags: u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateEventW(security: u64, manual: i32, set: i32, name: u64) -> u64;
    fn CreateFileW(n: *const u16, a: u32, s: u32, p: u64, how: u32, flags: u32, t: u64) -> u64;
    fn DeleteFileW(name: *const u16) -> i32;
    fn ExitProcess(code: u32) -> !;
    fn FindResourceW(module: u64, name: u64, kind: u64) -> u64;
    fn GetCommandLineW() -> *const u16;
    fn GetModuleFileNameA(module: u64, target: *mut u8, size: u32) -> u32;
    fn GetModuleFileNameW(module: u64, target: *mut u16, size: u32) -> u32;
    fn GetModuleHandleW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: u64) -> u64;
    fn SizeofResource(module: u64, resource: u64) -> u32;
    fn Sleep(ms: u32);
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
    fn WriteFile(file: u64, data: *const u8, size: u32, written: *mut u32, overlapped: u64) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleBitmap(context: u64, width: i32, height: i32) -> u64;
    fn CreateCompatibleDC(context: u64) -> u64;
    fn CreateSolidBrush(color: u32) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn DeleteObject(object: u64) -> i32;
    fn GetPixel(context: u64, x: i32, y: i32) -> u32;
    fn PatBlt(context: u64, x: i32, y: i32, width: i32, height: i32, operation: u32) -> i32;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn SetPixel(context: u64, x: i32, y: i32, color: u32) -> u32;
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
        parent: u64,
        menu: u64,
        instance: u64,
        parameter: u64,
    ) -> u64;
    fn DefWindowProcW(window: u64, message: u32, wide: u64, long: u64) -> u64;
    fn DestroyWindow(window: u64) -> i32;
    fn GetDC(window: u64) -> u64;
    fn GetWindowRect(window: u64, area: *mut Rect) -> i32;
    fn RegisterClassW(class: *const Class) -> u16;
    fn ReleaseDC(window: u64, context: u64) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(u64, u32, u64, u64) -> u64,
    extra: [i32; 2],
    instance: u64,
    icon: u64,
    cursor: u64,
    background: u64,
    menu: u64,
    name: *const u16,
}

/// `WAVEFORMATEX`.
#[repr(C)]
struct Format {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_per_second: u32,
    block: u16,
    bits: u16,
    extra: u16,
}

// The version resource of this program, in the form a resource compiler gives it: three directories
// (type, name and language), where it is and the resource.
core::arch::global_asm!(
    r#"
    .section .rsrc,"dr"
    .balign 8
    20:
    .long 0, 0
    .short 0, 0, 0, 1
    .long 16, 0x80000000 + 21f - 20b
    21:
    .long 0, 0
    .short 0, 0, 0, 1
    .long 1, 0x80000000 + 22f - 20b
    22:
    .long 0, 0
    .short 0, 0, 0, 1
    .long 0x0C0A, 23f - 20b
    23:
    .rva version_resource
    .long 39f - version_resource, 0, 0

    .balign 8
    version_resource:
    .short 39f - version_resource, 52, 0
    .short 'V', 'S', '_', 'V', 'E', 'R', 'S', 'I', 'O', 'N', '_', 'I', 'N', 'F', 'O', 0
    .balign 4
    .long 0xFEEF04BD, 0x10000, 0x10002, 0x30004, 0x50006, 0x70008, 0x3F, 0, 0x40004, 1, 0, 0, 0

    .balign 4
    30:
    .short 33f - 30b, 0, 1
    .short 'S', 't', 'r', 'i', 'n', 'g', 'F', 'i', 'l', 'e', 'I', 'n', 'f', 'o', 0
    .balign 4
    31:
    .short 33f - 31b, 0, 1
    .short '0', 'C', '0', 'A', '0', '4', 'B', '0', 0
    .balign 4
    40:
    .short 42f - 40b, (42f - 41f) / 2, 1
    .short 'C', 'o', 'm', 'p', 'a', 'n', 'y', 'N', 'a', 'm', 'e', 0
    .balign 4
    41:
    .short 'm', 'i', '-', 'o', 's', 0
    42:
    .balign 4
    43:
    .short 45f - 43b, (45f - 44f) / 2, 1
    .short 'F', 'i', 'l', 'e', 'D', 'e', 's', 'c', 'r', 'i', 'p', 't', 'i', 'o', 'n', 0
    .balign 4
    44:
    .short 'P', 'e', 'q', 'u', 'e', 0xF1, 'a', 's', ' ', 'D', 'L', 'L', 0
    45:
    .balign 4
    46:
    .short 48f - 46b, (48f - 47f) / 2, 1
    .short 'P', 'r', 'o', 'd', 'u', 'c', 't', 'V', 'e', 'r', 's', 'i', 'o', 'n', 0
    .balign 4
    47:
    .short '5', '.', '6', '.', '7', '.', '8', 0
    48:
    33:

    .balign 4
    35:
    .short 39f - 35b, 0, 1
    .short 'V', 'a', 'r', 'F', 'i', 'l', 'e', 'I', 'n', 'f', 'o', 0
    .balign 4
    36:
    .short 39f - 36b, 4, 0
    .short 'T', 'r', 'a', 'n', 's', 'l', 'a', 't', 'i', 'o', 'n', 0
    .balign 4
    .short 0x0C0A, 0x04B0
    39:
    .text
    "#
);

/// For the resource, and aligned as it needs.
#[repr(align(8))]
struct Buffer([u8; 4096]);

unsafe fn wide_at<'a>(start: *const u8, count: u32) -> Text<'a> {
    Text(unsafe { core::slice::from_raw_parts(start.cast(), count as usize) })
}

unsafe fn version() {
    unsafe {
        let mut path = [0; 300];
        GetModuleFileNameW(0, path.as_mut_ptr(), 300);
        let path = path.as_ptr();
        let mut handle = 7;
        let size = GetFileVersionInfoSizeW(path, &mut handle);
        let resource = SizeofResource(0, FindResourceW(0, 1, 16));
        say!("recurso: {resource}, y cabe: {}, {handle}", size > resource);
        let same = GetFileVersionInfoSizeW(w("extras.exe").ptr(), ptr::null_mut()) == size;
        say!("solo por el nombre: {same}");
        let neutral = GetFileVersionInfoSizeExW(2, path, &mut handle);
        say!("sin idioma: {}", neutral > resource);

        for name in ["no existe.exe", r"C:\no\existe.exe", "hola.exe", ""] {
            show!(name, GetFileVersionInfoSizeW(w(name).ptr(), &mut handle));
        }
        let name = w("extras.txt");
        let file = CreateFileW(name.ptr(), 0x4000_0000, 0, 0, 2, 0, 0);
        WriteFile(file, b"MZ, pero no".as_ptr(), 11, &mut handle, 0);
        CloseHandle(file);
        show!("un texto", GetFileVersionInfoSizeW(name.ptr(), &mut handle));
        DeleteFileW(name.ptr());

        let mut buffer = Buffer([0xCC; 4096]);
        let data = buffer.0.as_mut_ptr();
        show!("sin sitio", GetFileVersionInfoW(path, 0, 10, data));
        show!(
            "no hay",
            GetFileVersionInfoW(w("nada").ptr(), 0, 4096, data)
        );
        show!("copiar", GetFileVersionInfoW(path, 0, size, data));
        say!("ocupa {}", data.cast::<u16>().read());
        queries(data);

        // The same with the functions ending in `A`.
        let mut path = [0; 300];
        GetModuleFileNameA(0, path.as_mut_ptr(), 300);
        let size = GetFileVersionInfoSizeA(path.as_ptr(), &mut handle);
        show!("copiar", GetFileVersionInfoA(path.as_ptr(), 0, size, data));
        let (mut value, mut length) = (ptr::null(), 0);
        for path in [
            c"\\StringFileInfo\\0C0A04B0\\CompanyName",
            c"\\StringFileInfo\\0c0a04b0\\PRODUCTVERSION",
        ] {
            let path = path.as_ptr().cast();
            let done = VerQueryValueA(data, path, &mut value, &mut length);
            let text = core::slice::from_raw_parts(value, length as usize);
            say!("{done}, {length}: {:?}", core::str::from_utf8(text));
        }
        let done = VerQueryValueA(data, c"\\".as_ptr().cast(), &mut value, &mut length);
        say!("{done}, {length}: {:#x}", value.cast::<u32>().read());
        let done = VerQueryValueA(data, c"\\Nada".as_ptr().cast(), &mut value, &mut length);
        say!("{done}, {length}");
    }
}

unsafe fn queries(data: *const u8) {
    unsafe {
        let (mut value, mut length) = (ptr::null(), 0);
        for name in ["\\", "", "\\\\"] {
            let done = VerQueryValueW(data, w(name).ptr(), &mut value, &mut length);
            let numbers = value.cast::<[u32; 13]>().read();
            say!("[{name}] {done}, {length}: {numbers:x?}");
        }
        for name in [
            "\\VarFileInfo\\Translation",
            "varfileinfo\\TRANSLATION",
            "\\VarFileInfo\\Translation\\",
        ] {
            let done = VerQueryValueW(data, w(name).ptr(), &mut value, &mut length);
            say!(
                "[{name}] {done}, {length}: {:x?}",
                value.cast::<[u16; 2]>().read()
            );
        }
        for name in ["CompanyName", "filedescription", "ProductVersion"] {
            for table in [
                "\\StringFileInfo\\0C0A04B0\\",
                "StringFileInfo\\\\0c0a04b0\\",
            ] {
                let mut path = w(table);
                let start = table.len();
                path.0[start..start + name.len()].copy_from_slice(&w(name).0[..name.len()]);
                let done = VerQueryValueW(data, path.ptr(), &mut value, &mut length);
                let at = value.offset_from(data);
                say!(
                    "{name}: {done}, {length} en {at}: {}",
                    wide_at(value, length)
                );
            }
        }
        for name in [
            "\\StringFileInfo",
            "\\StringFileInfo\\0C0A04B0",
            "\\VarFileInfo",
        ] {
            let done = VerQueryValueW(data, w(name).ptr(), &mut value, &mut length);
            let at = value.offset_from(data);
            say!("[{name}] {done}, {length} en {at}");
        }
        for name in [
            "\\Nada",
            "\\StringFileInfo\\040904B0\\CompanyName",
            "\\StringFileInfo\\0C0A04B0\\Company",
            "\\StringFileInfo\\0C0A04B0\\CompanyName\\Nada",
            "\\VarFileInfo\\Translation\\Nada",
        ] {
            let path = w(name);
            show!(
                name,
                VerQueryValueW(data, path.ptr(), &mut value, &mut length)
            );
            say!("  longitud: {length}");
        }
    }
}

/// The functions on a context, with one that does not exist.
unsafe fn no_context() {
    let form = [0_u32; 32];
    let form = form.as_ptr() as Address;
    let (mut mode, mut sentence) = (7, 8);
    unsafe {
        show!("ImmGetContext", ImmGetContext(0));
        say!("ImmReleaseContext: {}", ImmReleaseContext(0, 0));
        for what in [1, 8, 0x800] {
            say!("composición: {}", ImmGetCompositionStringW(0, what, 0, 0));
        }
        show!("componer", ImmSetCompositionStringW(0, 9, 0, 0, 0, 0));
        show!("ventana", ImmSetCompositionWindow(0, form));
        show!("letra", ImmSetCompositionFontW(0, form));
        show!("candidatos", ImmSetCandidateWindow(0, form));
        show!("avisar", ImmNotifyIME(0, 0x15, 1, 0));
        show!("abierto", ImmGetOpenStatus(0));
        show!("abrir", ImmSetOpenStatus(0, 1));
        show!("modo", ImmGetConversionStatus(0, &mut mode, &mut sentence));
        say!("intactos: {mode} {sentence}");
        show!("cambiar modo", ImmSetConversionStatus(0, 0, 0));
        say!("ImmDisableIME: {}", ImmDisableIME(0));
    }
}

const NO_WINDOW: u64 = 0x7FFF_FFF0;

static PARENT_MESSAGES: AtomicU32 = AtomicU32::new(0);
static THEME_MESSAGES: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn procedure(window: u64, message: u32, wide: u64, long: u64) -> u64 {
    match message {
        0x31A => drop(THEME_MESSAGES.fetch_add(1, Relaxed)),
        // Each digit is a message: 1, erase the background; 2, paint the content.
        0x14 => drop(PARENT_MESSAGES.try_update(Relaxed, Relaxed, |n| Some(n * 10 + 1))),
        0x318 => {
            let _ = PARENT_MESSAGES.try_update(Relaxed, Relaxed, |n| Some(n * 10 + 2));
            unsafe { SetPixel(wide, 15, 25, 0xFF) };
            return 0;
        }
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, wide, long) }
}

/// A solid-color window with another one inside.
unsafe fn windows() -> [u64; 2] {
    unsafe {
        let class = Class {
            style: 0,
            procedure,
            extra: [0; 2],
            instance: GetModuleHandleW(ptr::null()),
            icon: 0,
            cursor: 0,
            background: CreateSolidBrush(0x20_40_60),
            menu: 0,
            name: w("Extras").ptr(),
        };
        let name = w("Extras");
        RegisterClassW(&Class {
            name: name.ptr(),
            ..class
        });
        let create = |style, x, y, width, height, parent| {
            let (name, instance) = (name.ptr(), class.instance);
            CreateWindowExW(
                0, name, name, style, x, y, width, height, parent, 0, instance, 0,
            )
        };
        const OVERLAPPED: u32 = 0x00CF_0000;
        const CHILD: u32 = 0x4000_0000;
        let parent = create(OVERLAPPED, 50, 60, 300, 200, 0);
        [parent, create(CHILD, 10, 20, 50, 30, parent)]
    }
}

/// The ones that do not depend on there being themes or composition.
unsafe fn drawing() {
    unsafe {
        let [parent, child] = windows();
        let mut area = Rect::default();
        say!("sin sitio: {:#x}", DwmIsCompositionEnabled(ptr::null_mut()));
        for (which, size) in [(0, 16), (99, 16), (1, 2), (9, 4), (14, 4), (9, 2)] {
            let result = DwmGetWindowAttribute(NO_WINDOW, which, &mut area, size);
            say!("dato {which} de ninguna, en {size}: {result:#x}");
        }
        let result = DwmGetWindowAttribute(child, 9, &mut area, 16);
        say!("límites de la de dentro: {result:#x}");
        let result = DwmGetWindowAttribute(parent, 9, ptr::null_mut(), 16);
        say!("sin destino: {result:#x}");
        let result = DwmGetWindowAttribute(parent, 14, &mut area, 4);
        say!("oculta: {result:#x} {}", area.left);

        let screen = GetDC(0);
        let context = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, 100, 100);
        ReleaseDC(0, screen);
        let old = SelectObject(context, bitmap);
        let mut font = [0_u32; 32];
        let (font, mut size) = (font.as_mut_ptr() as Address, [0; 2]);
        let all = Rect {
            right: 20,
            bottom: 20,
            ..area
        };
        let text = w("a");
        say!("cerrar: {:#x}", CloseThemeData(0));
        let result = DrawThemeBackground(0, context, 1, 1, &all, ptr::null());
        say!("fondo: {result:#x}");
        let result = DrawThemeTextEx(0, context, 1, 1, text.ptr(), 1, 0, &mut area, 0);
        say!("texto: {result:#x}");
        let result = GetThemePartSize(0, context, 1, 1, ptr::null(), 1, &mut size);
        say!("tamaño: {result:#x}");
        say!("letra: {:#x}", GetThemeFont(0, context, 1, 1, 210, font));
        let result = GetThemeBackgroundContentRect(0, context, 1, 1, &all, &mut area);
        say!("interior: {result:#x}");
        let mut duration = 0;
        let result = GetThemeTransitionDuration(0, 1, 1, 2, 6000, &mut duration);
        say!("transición: {result:#x}");

        let class = w("NoExisteEsto");
        for (window, class) in [
            (parent, class.ptr()),
            (0, class.ptr()),
            (NO_WINDOW, class.ptr()),
            (parent, ptr::null()),
            (0, ptr::null()),
        ] {
            let theme = OpenThemeData(window, class);
            say!("sin esa clase: {theme}, error {:#x}", GetLastError());
        }

        let none = w("");
        for window in [parent, NO_WINDOW] {
            let result = SetWindowTheme(window, none.ptr(), none.ptr());
            say!(
                "sin tema: {result:#x}, avisos {}",
                THEME_MESSAGES.load(Relaxed)
            );
            say!("diálogo: {:#x}", EnableThemeDialogTexture(window, 6));
        }

        // What is behind the inner window, which is at (10, 20).
        let part = Rect {
            left: 2,
            top: 3,
            right: 5,
            bottom: 6,
        };
        for (name, window, area) in [
            ("entera", child, ptr::null()),
            ("una parte", child, &raw const part),
            ("la de fuera", parent, ptr::null()),
            ("ninguna", NO_WINDOW, ptr::null()),
        ] {
            const WHITENESS: u32 = 0xFF_0062;
            PatBlt(context, 0, 0, 100, 100, WHITENESS);
            PARENT_MESSAGES.store(0, Relaxed);
            let result = DrawThemeParentBackground(window, context, area);
            let messages = PARENT_MESSAGES.load(Relaxed);
            say!("{name}: {result:#x}, mensajes {messages}");
            for [x, y] in [
                [0, 0],
                [2, 3],
                [4, 5],
                [5, 5],
                [5, 6],
                [49, 29],
                [50, 29],
                [49, 30],
            ] {
                say!("  {x} {y}: {:06x}", GetPixel(context, x, y));
            }
        }
        // No queda recortado ni desplazado.
        SetPixel(context, 90, 90, 0xFF00);
        say!("después: {:06x}", GetPixel(context, 90, 90));

        say!("preparar: {:#x}", BufferedPaintInit());
        say!("terminar ninguna: {:#x}", EndBufferedAnimation(0, 1));
        say!(
            "pintar un paso: {}",
            BufferedPaintRenderAnimation(parent, context)
        );
        say!("parar: {:#x}", BufferedPaintStopAllAnimations(parent));
        say!("acabar: {:#x}", BufferedPaintUnInit());
        SelectObject(context, old);
        DeleteObject(bitmap);
        DeleteDC(context);
        DestroyWindow(parent);
    }
}

static CALLS: AtomicU32 = AtomicU32::new(0);
static LAST: AtomicU32 = AtomicU32::new(0);

extern "system" fn count(_id: u32, message: u32, user: u64, _: u64, _: u64) {
    LAST.store(message * 1000 + user as u32, Relaxed);
    CALLS.fetch_add(1, Relaxed);
}

/// It removes itself on the third one.
extern "system" fn count_three(id: u32, _: u32, _: u64, _: u64, _: u64) {
    if CALLS.fetch_add(1, Relaxed) == 2 {
        // SAFETY: it has no requirements.
        LAST.store(unsafe { timeKillEvent(id) }, Relaxed);
    }
}

extern "system" fn slow(_: u32, _: u32, _: u64, _: u64, _: u64) {
    CALLS.fetch_add(1, Relaxed);
    // SAFETY: it has no requirements.
    unsafe { Sleep(100) };
    CALLS.fetch_add(1, Relaxed);
}

const PERIODIC: u32 = 1;
const SET_EVENT: u32 = 0x10;
const KILL_SYNCHRONOUS: u32 = 0x100;

/// Waits up to three seconds for there to be `wanted` notifications.
unsafe fn wait_calls(wanted: u32) -> bool {
    (0..300).any(|_| {
        let done = CALLS.load(Relaxed) >= wanted;
        if !done {
            unsafe { Sleep(10) };
        }
        done
    })
}

unsafe fn time() {
    unsafe {
        let start = timeGetTime();
        Sleep(100);
        let passed = timeGetTime().wrapping_sub(start);
        say!("cien milisegundos: {}", (90..2000).contains(&passed));

        let mut limits = [0; 2];
        say!("límites: {}", timeGetDevCaps(&mut limits, 8));
        let [finest, longest] = limits;
        say!("razonables: {} {longest}", (1..=16).contains(&finest));
        say!("sin sitio: {}", timeGetDevCaps(&mut limits, 4));
        say!("sin destino: {}", timeGetDevCaps(ptr::null_mut(), 8));
        say!("precisión: {}", timeBeginPeriod(finest));
        say!("ninguna: {}", timeBeginPeriod(0));
        say!("devolver: {}", timeEndPeriod(finest));
        say!("otra vez: {}", timeEndPeriod(finest));

        let function = count as Callback as usize as u64;
        let once = timeSetEvent(20, 0, function, 42, 0);
        say!("una vez: {}, llega {}", once != 0, wait_calls(1));
        Sleep(100);
        say!("solo una: {}, {}", CALLS.load(Relaxed), LAST.load(Relaxed));
        say!("quitarlo tarde: {}", timeKillEvent(once));

        CALLS.store(0, Relaxed);
        let start = timeGetTime();
        let often = timeSetEvent(20, 0, function, 43, PERIODIC);
        let arrive = wait_calls(10);
        let passed = timeGetTime().wrapping_sub(start);
        say!("cada veinte: {arrive}, a su ritmo {}", passed >= 190);
        say!("quitarlo: {}", timeKillEvent(often));
        Sleep(50);
        let before = CALLS.load(Relaxed);
        Sleep(100);
        say!("no llegan más: {}", CALLS.load(Relaxed) == before);
        say!("quitarlo otra vez: {}", timeKillEvent(often));

        CALLS.store(0, Relaxed);
        let function = count_three as Callback as usize as u64;
        timeSetEvent(10, 0, function, 0, PERIODIC);
        let arrive = wait_calls(3);
        Sleep(100);
        say!(
            "tres: {arrive}, {}, {}",
            CALLS.load(Relaxed),
            LAST.load(Relaxed)
        );

        CALLS.store(0, Relaxed);
        let function = slow as Callback as usize as u64;
        let id = timeSetEvent(10, 0, function, 0, PERIODIC | KILL_SYNCHRONOUS);
        wait_calls(1);
        timeKillEvent(id);
        say!("quitarlo esperando: {}", CALLS.load(Relaxed) % 2 == 0);

        let event = CreateEventW(0, 0, 0, 0);
        let id = timeSetEvent(20, 0, event, 0, PERIODIC | SET_EVENT);
        for _ in 0..3 {
            say!("evento: {}", WaitForSingleObject(event, 3000));
        }
        say!("quitarlo: {}", timeKillEvent(id));
        CloseHandle(event);

        let function = count as Callback as usize as u64;
        say!("sin espera: {}", timeSetEvent(0, 0, function, 0, 0));
        let too_long = timeSetEvent(longest + 1, 0, function, 0, 0);
        say!("demasiado: {too_long}");
        say!("quitar otro: {}", timeKillEvent(0x1234_5678));
    }
}

unsafe fn mci(command: &str) {
    let mut answer = [0x41; 64];
    let error = unsafe { mciSendStringW(w(command).ptr(), answer.as_mut_ptr(), 64, 0) };
    say!("«{command}»: {error} «{}»", Text(&answer));
}

const FORMAT: Format = Format {
    tag: 1,
    channels: 2,
    rate: 44100,
    bytes_per_second: 44100 * 4,
    block: 4,
    bits: 16,
    extra: 0,
};

/// What fails just the same with a sound card.
unsafe fn sound() {
    const QUERY: u32 = 1;
    const NO_DEFAULT: u32 = 2;
    const FILE: u32 = 0x20000;
    unsafe {
        let open = |format| waveOutOpen(ptr::null_mut(), 50, format, 0, 0, QUERY);
        say!("tarjeta 50: {}", open(&FORMAT));
        say!("sin formato: {}", open(ptr::null()));
        say!("callar: {}", PlaySoundW(ptr::null(), 0, 0));
        say!("callar: {}", PlaySoundA(ptr::null(), 0, 0));
        let name = w(r"C:\no\existe.wav");
        say!(
            "no existe: {}",
            PlaySoundW(name.ptr(), 0, FILE | NO_DEFAULT)
        );
        for command in [
            "play nada",
            "STATUS nada mode",
            "close nada",
            "close all",
            "",
            "xyz",
        ] {
            mci(command);
        }
    }
}

/// What windrost does not have, and answers differently from this Windows.
unsafe fn missing() {
    unsafe {
        let [parent, child] = windows();
        say!("contexto: {}", ImmGetContext(parent));
        say!("anterior: {}", ImmAssociateContext(parent, 0));
        let associate = |context, flags| ImmAssociateContextEx(parent, context, flags);
        say!("quitarlo: {}, {}", associate(0, 0), associate(0, 0x10));
        say!("escape: {}", ImmEscapeW(0, 0, 3, 0));

        let (mut enabled, mut color, mut result) = (9, 0, 0);
        let mut area = Rect::default();
        let done = DwmIsCompositionEnabled(&mut enabled);
        say!("composición: {done:#x} {enabled}");
        let done = DwmGetWindowAttribute(parent, 1, &mut area, 4);
        say!("marco pintado: {done:#x} {}", area.left);
        let done = DwmGetWindowAttribute(parent, 5, &mut area, 16);
        say!("botones: {done:#x}");
        let mut expected = Rect::default();
        GetWindowRect(parent, &mut expected);
        // Without the margins that are not seen.
        expected.left += 7;
        expected.right -= 7;
        expected.bottom -= 7;
        let done = DwmGetWindowAttribute(parent, 9, &mut area, 16);
        say!(
            "límites: {done:#x} {}",
            area == expected && area.right - area.left == 286
        );
        say!("oscuro: {:#x}", DwmSetWindowAttribute(parent, 20, &1, 4));
        say!(
            "extender: {:#x}",
            DwmExtendFrameIntoClientArea(parent, &area)
        );
        say!("desenfocar: {:#x}", DwmEnableBlurBehindWindow(parent, 0));
        say!("esperar: {:#x}", DwmFlush());
        say!(
            "color: {:#x}",
            DwmGetColorizationColor(&mut color, &mut enabled)
        );
        say!("ritmo: {:#x}", DwmGetCompositionTimingInfo(0, 0));
        say!(
            "mensaje: {}",
            DwmDefWindowProc(parent, 0x84, 0, 0, &mut result)
        );

        say!("temas: {} {}", IsThemeActive(), IsAppThemed());
        SetLastError(0);
        let theme = OpenThemeData(parent, w("Button").ptr());
        say!("tema: {theme}, error {:#x}", GetLastError());
        let context = GetDC(child);
        let (mut from, mut to) = (5, 6);
        let animation = [24, 0, 1, 100, 0, 0];
        let started =
            BeginBufferedAnimation(child, context, &area, 0, 0, &animation, &mut from, &mut to);
        say!("animación: {started} {from} {to}");
        ReleaseDC(child, context);
        // Unnamed Windows functions, which some programs look up by their number.
        let module = GetModuleHandleW(w("uxtheme.dll").ptr());
        let numbered = [49, 104, 132, 133, 135, 136].map(|n| GetProcAddress(module, n));
        let module = GetModuleHandleW(w("dwmapi.dll").ptr());
        let others = [104, 113, 118, 122, 124, 127].map(|n| GetProcAddress(module, n));
        say!(
            "sin nombre: {}",
            numbered.iter().chain(&others).all(|&at| at == 0)
        );

        let mut limits = [0; 2];
        timeGetDevCaps(&mut limits, 8);
        say!(
            "precisión: {limits:?}, {} {}",
            timeBeginPeriod(1),
            timeEndPeriod(1)
        );
        say!("tarjetas: {} {}", waveOutGetNumDevs(), waveInGetNumDevs());
        const ANY: u32 = u32::MAX;
        say!(
            "cualquiera: {}",
            waveOutOpen(&mut from, ANY, &FORMAT, 0, 0, 0)
        );
        mci("open musica.mp3 type mpegvideo alias m");
        mci("play m from 0");

        let mut path = [0; 300];
        GetModuleFileNameW(0, path.as_mut_ptr(), 300);
        let mut buffer = Buffer([0xCC; 4096]);
        // It does not all fit: it is cut, and what did get in is still valid.
        for size in [600, 640] {
            let data = buffer.0.as_mut_ptr();
            let done = GetFileVersionInfoExW(0, path.as_ptr(), 0, size, data);
            say!(
                "cortado: {done}, {}, {:#x}",
                data.cast::<u16>().read(),
                buffer.0[size as usize]
            );
            let (mut value, mut length) = (ptr::null(), 0);
            for name in [c"CompanyName", c"FileDescription", c"ProductVersion"] {
                let mut path = [0; 64];
                let start = b"\\StringFileInfo\\0C0A04B0\\";
                path[..start.len()].copy_from_slice(start);
                let name = name.to_bytes();
                path[start.len()..start.len() + name.len()].copy_from_slice(name);
                let data = buffer.0.as_mut_ptr();
                let done = VerQueryValueA(data, path.as_ptr(), &mut value, &mut length);
                let text = core::slice::from_raw_parts(value, length as usize);
                say!("{done}, {length}: {:?}", core::str::from_utf8(text));
            }
        }
        DestroyWindow(parent);
    }
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> u32 {
    // SAFETY: each test passes valid pointers, except when it seeks an error.
    unsafe {
        let line = GetCommandLineW();
        let line = core::slice::from_raw_parts(line, comun::crt::wcslen(line));
        let compare = w("compare");
        if line.ends_with(&compare.0[..7]) {
            version();
            no_context();
            drawing();
            time();
            sound();
        } else {
            missing();
        }
        // When simply returning, Windows waits for the `winmm` threads.
        ExitProcess(0)
    }
}
