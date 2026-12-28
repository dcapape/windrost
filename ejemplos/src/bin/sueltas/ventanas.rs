//! From `user32.dll` and `gdi32.dll`. The windows never become visible.

use crate::{clear_error, error, narrow, wide};
use std::ffi::{c_char, c_void};
use std::ptr::null;

pub type Handle = u64;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// `MENUBARINFO`.
#[repr(C)]
#[derive(Default)]
pub struct BarInfo {
    pub size: u32,
    pub area: Rect,
    pub menu: Handle,
    pub submenu: Handle,
    pub focused: u32,
}

/// `MENUITEMINFOW`.
#[repr(C)]
#[derive(Default)]
struct ItemInfo {
    size: u32,
    mask: u32,
    kind: u32,
    state: u32,
    id: u32,
    submenu: Handle,
    checked: Handle,
    unchecked: Handle,
    data: u64,
    text: u64,
    count: u32,
    bitmap: Handle,
}

/// `BITMAP`.
#[repr(C)]
pub struct Bitmap {
    kind: i32,
    width: i32,
    height: i32,
    stride: i32,
    planes: u16,
    depth: u16,
    bits: *const u8,
}

/// `BITMAPINFOHEADER` and the two colors.
#[repr(C)]
#[derive(Default)]
struct BitmapInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    depth: u16,
    rest: [u32; 6],
    colors: [u32; 2],
}

/// `ICONINFO`.
#[repr(C)]
#[derive(Default)]
struct IconInfo {
    is_icon: i32,
    x: u32,
    y: u32,
    mask: Handle,
    color: Handle,
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "C" {
    fn wsprintfW(target: *mut u16, pattern: *const u16, ...) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SystemParametersInfoA(action: u32, parameter: u32, target: *mut u8, flags: u32) -> i32;
    fn SystemParametersInfoW(action: u32, parameter: u32, target: *mut u8, flags: u32) -> i32;
    fn ToAscii(key: u32, scan: u32, state: *const [u8; 256], target: *mut u16, flags: u32) -> i32;
    fn NotifyWinEvent(event: u32, window: Handle, object: i32, child: i32);
    pub fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        name: *const u16,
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
    fn GetLastActivePopup(window: Handle) -> Handle;
    fn GetWindowRect(window: Handle, area: *mut Rect) -> i32;
    fn CreateMenu() -> Handle;
    pub fn CreatePopupMenu() -> Handle;
    pub fn DestroyMenu(menu: Handle) -> i32;
    pub fn AppendMenuW(menu: Handle, flags: u32, item: u64, text: *const u16) -> i32;
    pub fn SetMenuItemBitmaps(
        menu: Handle,
        item: u32,
        flags: u32,
        unchecked: Handle,
        checked: Handle,
    ) -> i32;
    fn GetMenuItemInfoW(menu: Handle, item: u32, by_place: i32, info: *mut ItemInfo) -> i32;
    pub fn GetMenuBarInfo(window: Handle, object: i32, item: i32, info: *mut BarInfo) -> i32;
    fn CopyImage(image: Handle, kind: u32, width: i32, height: i32, flags: u32) -> Handle;
    fn CreateIconIndirect(info: *const IconInfo) -> Handle;
    fn GetIconInfo(icon: Handle, info: *mut IconInfo) -> i32;
    fn DestroyIcon(icon: Handle) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: Handle) -> Handle;
    fn DeleteDC(context: Handle) -> i32;
    pub fn CreateBitmap(
        width: i32,
        height: i32,
        planes: u32,
        depth: u32,
        bits: *const u8,
    ) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    pub fn GetObjectW(object: Handle, size: i32, target: *mut Bitmap) -> i32;
    fn GetDIBits(
        context: Handle,
        bitmap: Handle,
        start: u32,
        count: u32,
        bits: *mut u32,
        info: *mut BitmapInfo,
        usage: u32,
    ) -> i32;
    fn GetTextExtentExPointA(
        context: Handle,
        text: *const c_char,
        length: i32,
        maximum: i32,
        fit: *mut i32,
        widths: *mut i32,
        size: *mut [i32; 2],
    ) -> i32;
    fn GetTextExtentExPointW(
        context: Handle,
        text: *const u16,
        length: i32,
        maximum: i32,
        fit: *mut i32,
        widths: *mut i32,
        size: *mut [i32; 2],
    ) -> i32;
    fn EnumFontFamiliesExW(
        context: Handle,
        wanted: *const LogFont,
        lister: Lister,
        parameter: *mut c_void,
        flags: u32,
    ) -> i32;
    fn StartDocW(context: Handle, document: *const Document) -> i32;
    fn StartPage(context: Handle) -> i32;
    fn EndPage(context: Handle) -> i32;
    fn EndDoc(context: Handle) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LogFont {
    pub numbers: [i32; 5],
    pub options: [u8; 8],
    pub face: [u16; 32],
}

/// `ENUMLOGFONTEXW`.
#[repr(C)]
pub struct Listed {
    pub font: LogFont,
    pub full_name: [u16; 64],
    pub style: [u16; 32],
    pub script: [u16; 32],
}

type Lister = unsafe extern "system" fn(*const Listed, *const [i32; 25], u32, *mut c_void) -> i32;

/// `DOCINFOW`.
#[repr(C)]
struct Document {
    size: i32,
    name: *const u16,
    output: *const u16,
    kind: *const u16,
    flags: u32,
}

fn print() {
    macro_rules! print {
        ($pattern:literal $(, $argument:expr)*) => {{
            let mut target = [0xFFFFu16; 1100];
            let pattern = wide($pattern);
            let start = target.as_mut_ptr();
            let length = unsafe { wsprintfW(start, pattern.as_ptr() $(, $argument)*) };
            let text = String::from_utf16_lossy(&target[..length as usize]);
            println!("{:?}: {length} {text:?} {}", $pattern, target[length as usize] == 0);
        }};
    }
    print!("sin nada");
    print!("%d %i %u", -42, 7, -1);
    print!("[%5d][%-5d][%05d][%-05d]", 42, 42, -42, 42);
    print!("[%8.4d][%08.4d][%.0d][%.3d]", 18, 18, 0, -5);
    print!("%+d|% d", 5, 6);
    print!("%x %X %#x %#X", 0xBEEF, 0xBEEF, 0xBEEF, 0xBEEF);
    print!("[%#10x][%#010x][%-#10x]", 18, 18, 18);
    print!("[%p][%#p]", 0xABCDusize, 0xABCDusize);
    print!("%ld %lu %lx", -3, 3, 255);
    print!("%hd %hi %hu %hx", 0x1_8000, 0x1_8000, 0x1_8000, 0x1_8000);
    print!("%I64d %I64x %Id %I32d", i64::MIN, u64::MAX, -9i64, -9);
    print!(
        "[%c][%C][%hc][%lc]",
        'a' as u32, 'b' as u32, 'c' as u32, 'd' as u32
    );
    print!("[%3c][%-3c][%03c]", 'a' as u32, 'b' as u32, 'c' as u32);
    let (text, bytes) = (wide("ancho"), c"bytes");
    print!(
        "[%s][%S][%ls][%hs][%ws]",
        text.as_ptr(),
        bytes.as_ptr(),
        text.as_ptr(),
        bytes.as_ptr(),
        text.as_ptr()
    );
    print!(
        "[%8s][%-8s][%.2s][%8.2s][%08s][%-08s]",
        text.as_ptr(),
        text.as_ptr(),
        text.as_ptr(),
        text.as_ptr(),
        text.as_ptr(),
        text.as_ptr()
    );
    print!("[%s]", null::<u16>());
    print!("100%% %5% %");
    print!("%o %f %lld %hhd %*d");
    let long = wide(&"x".repeat(1000));
    print!("%s.", long.as_ptr());
}

fn parameters() {
    /// The names are in another format, and everything else is the same.
    fn narrowed(font: &[u8]) -> Vec<u8> {
        let name = font[28..92]
            .as_chunks()
            .0
            .iter()
            .map(|&unit| u16::from_le_bytes(unit));
        let name = name.take_while(|&unit| unit != 0).map(|unit| unit as u8);
        let mut narrow = font[..28].to_vec();
        narrow.extend(name);
        narrow.resize(60, 0);
        narrow
    }
    /// Anything may be left after the null.
    fn cleaned(font: &[u8]) -> Vec<u8> {
        let mut font = font.to_vec();
        let end = 28 + font[28..].iter().position(|&byte| byte == 0).unwrap();
        font[end..].fill(0);
        font
    }
    unsafe {
        let (mut wide_font, mut font) = ([0u8; 92], [0u8; 60]);
        let done = [
            SystemParametersInfoW(0x1F, 92, wide_font.as_mut_ptr(), 0),
            SystemParametersInfoA(0x1F, 60, font.as_mut_ptr(), 0),
        ];
        println!(
            "letra de los iconos: {done:?} {}",
            cleaned(&font) == narrowed(&wide_font)
        );
        let (mut wide_all, mut all) = ([0u8; 504], [0u8; 344]);
        wide_all[..4].copy_from_slice(&504u32.to_le_bytes());
        all[..4].copy_from_slice(&344u32.to_le_bytes());
        let done = [
            SystemParametersInfoW(0x29, 504, wide_all.as_mut_ptr(), 0),
            SystemParametersInfoA(0x29, 344, all.as_mut_ptr(), 0),
        ];
        let (mut from, mut to, mut same) = (4, 4, true);
        for numbers in [20, 8, 8, 0, 0] {
            same &= wide_all[from..from + numbers] == all[to..to + numbers];
            (from, to) = (from + numbers, to + numbers);
            same &= narrowed(&wide_all[from..from + 92]) == cleaned(&all[to..to + 60]);
            (from, to) = (from + 92, to + 60);
        }
        same &= wide_all[from..] == all[to..];
        println!("medidas de las ventanas: {done:?} {same}");
        let mut short = [0u8; 344];
        short[0] = 100;
        println!(
            "cortas: {}",
            SystemParametersInfoA(0x29, 100, short.as_mut_ptr(), 0)
        );
        let (mut one, mut other) = ([0u32; 4], [0u32; 4]);
        let done = [
            SystemParametersInfoW(0x30, 0, one.as_mut_ptr().cast(), 0),
            SystemParametersInfoA(0x30, 0, other.as_mut_ptr().cast(), 0),
        ];
        println!("zona de trabajo: {done:?} {}", one == other);

        const SHIFT: usize = 0x10;
        let mut state = [0u8; 256];
        for (key, shift, scan) in [
            (b'A' as u32, 0, 0x1E),
            (b'A' as u32, 0x80, 0x1E),
            (b'5' as u32, 0, 6),
            (0x20, 0, 0x39),
            (0x0D, 0, 0x1C),
            (0x25, 0, 0x4B),
            (b'A' as u32, 0, 0x801E),
        ] {
            state[SHIFT] = shift;
            let mut target = 0u16;
            let count = ToAscii(key, scan, &state, &mut target, 0);
            let target = if count == 0 { 0 } else { target };
            println!("tecla {key:#x} {shift:#x} {scan:#x}: {count} {target:#x}");
        }
        NotifyWinEvent(0x8000, 0, 0, 0);
    }
}

pub const OVERLAPPED: u32 = 0x00CF_0000;
const POPUP: u32 = 0x8000_0000;
const CHILD: u32 = 0x4000_0000;

pub fn window(style: u32, parent: Handle, menu: Handle) -> Handle {
    let (class, name) = (wide("STATIC"), wide("prueba"));
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            name.as_ptr(),
            style,
            100,
            100,
            400,
            300,
            parent,
            menu,
            0,
            0,
        )
    };
    assert!(window != 0, "no se puede crear la ventana: {}", error());
    window
}

fn windows() {
    unsafe {
        let main = window(OVERLAPPED, 0, 0);
        let child = window(CHILD, main, 0);
        let popup = window(POPUP, main, 0);
        let last = [main, child, popup].map(|window| GetLastActivePopup(window) == window);
        println!("última activa: {last:?}");
        clear_error();
        println!(
            "última activa: {} {}",
            GetLastActivePopup(0x1234_5678),
            error()
        );
        DestroyWindow(main);
    }
}

fn menus() {
    const BY_PLACE: u32 = 0x400;
    const SEPARATOR: u32 = 0x800;
    const SUBMENU: u32 = 0x10;
    const MARKS: u32 = 0x8;
    const BAR: i32 = -3;
    unsafe {
        let (bar, file) = (CreateMenu(), CreatePopupMenu());
        for (id, text) in [(10, "Abrir"), (11, "Cerrar")] {
            AppendMenuW(file, 0, id, wide(text).as_ptr());
        }
        AppendMenuW(file, SEPARATOR, 0, null());
        AppendMenuW(bar, SUBMENU, file, wide("Archivo").as_ptr());
        AppendMenuW(bar, 0, 20, wide("Ayuda").as_ptr());

        let marks = [1, 2].map(|_| CreateBitmap(12, 12, 1, 1, null()));
        let set = |menu: Handle, item: u32, flags: u32, [unchecked, checked]: [Handle; 2]| {
            clear_error();
            let done = SetMenuItemBitmaps(menu, item, flags, unchecked, checked);
            println!("dibujos {item} {flags:#x}: {done} {}", error());
        };
        let show = |item: u32| {
            let mut info = ItemInfo {
                size: size_of::<ItemInfo>() as u32,
                mask: MARKS,
                ..Default::default()
            };
            let done = GetMenuItemInfoW(file, item, 0, &mut info);
            let which = |mark: Handle| marks.iter().position(|&known| known == mark);
            println!(
                "  {item}: {done} {:?} {:?}",
                which(info.unchecked),
                which(info.checked)
            );
        };
        set(file, 10, 0, marks);
        show(10);
        show(11);
        set(file, 1, BY_PLACE, [0, marks[1]]);
        show(11);
        // Also those of the submenus.
        set(bar, 10, 0, [marks[1], marks[0]]);
        show(10);
        set(file, 10, 0, [0, 0]);
        show(10);
        set(file, 99, 0, marks);
        set(file, 9, BY_PLACE, marks);
        set(0x1234_5678, 0, BY_PLACE, marks);

        let main = window(OVERLAPPED, 0, bar);
        let other = window(OVERLAPPED, 0, 0);
        let mut frame = Rect::default();
        GetWindowRect(main, &mut frame);
        let ask = |window: Handle, object: i32, item: i32, size: usize| {
            let mut info = BarInfo {
                size: size as u32,
                ..Default::default()
            };
            clear_error();
            let done = GetMenuBarInfo(window, object, item, &mut info);
            (done, info)
        };
        let (done, whole) = ask(main, BAR, 0, 48);
        let area = whole.area;
        println!(
            "barra: {done} {} {} {} {} {}",
            whole.menu == bar,
            whole.submenu,
            whole.focused,
            area.left > frame.left && area.right < frame.right,
            area.top > frame.top && area.bottom > area.top
        );
        let mut left = area.left;
        for item in 1..=3 {
            let (done, info) = ask(main, BAR, item, 48);
            let part = info.area;
            let inside = part.top >= area.top && part.bottom <= area.bottom;
            let order = part.left >= left && part.right > part.left && part.right <= area.right;
            println!(
                "elemento {item}: {done} {} {}",
                done != 0 && inside,
                done != 0 && order
            );
            left = part.right;
        }
        println!("sin menú: {}", ask(other, BAR, 0, 48).0);
        println!("otro tamaño: {} {}", ask(main, BAR, 0, 40).0, error());
        println!("no es de un menú: {} {}", ask(main, -4, 0, 48).0, error());
        println!("otra cosa: {}", ask(main, 5, 0, 48).0);
        DestroyWindow(main);
        DestroyWindow(other);
        marks.into_iter().for_each(|mark| _ = DeleteObject(mark));
        DestroyMenu(bar);
    }
}

/// The pixels, from top to bottom and without the transparency, and whether it is a section.
fn pixels(bitmap: Handle) -> String {
    unsafe {
        let mut description = std::mem::zeroed::<Bitmap>();
        if GetObjectW(bitmap, size_of::<Bitmap>() as i32, &mut description) == 0 {
            return "no es un mapa de bits".into();
        }
        let (width, height) = (description.width, description.height);
        let mut info = BitmapInfo {
            size: 40,
            width,
            height: -height,
            planes: 1,
            depth: 32,
            ..Default::default()
        };
        let mut bits = vec![0u32; (width * height) as usize];
        let context = CreateCompatibleDC(0);
        GetDIBits(
            context,
            bitmap,
            0,
            height as u32,
            bits.as_mut_ptr(),
            &mut info,
            0,
        );
        DeleteDC(context);
        let rows = bits.chunks(width.max(1) as usize).map(|row| {
            let row = row.iter().map(|pixel| format!("{:06x}", pixel & 0xFF_FFFF));
            row.collect::<Vec<_>>().join(" ")
        });
        format!(
            "{width}x{height} {} {} [{}]",
            if description.depth == 1 {
                "de un bit"
            } else {
                "en color"
            },
            if description.bits.is_null() {
                "suelto"
            } else {
                "sección"
            },
            rows.collect::<Vec<_>>().join(" / ")
        )
    }
}

fn images() {
    const BITMAP: u32 = 0;
    const ICON: u32 = 1;
    const CURSOR: u32 = 2;
    const MONOCHROME: u32 = 1;
    const RETURN_ORIGINAL: u32 = 4;
    const DELETE_ORIGINAL: u32 = 8;
    const SECTION: u32 = 0x2000;
    unsafe {
        let colors = [
            0xFF0000u32,
            0x00FF00,
            0x0000FF,
            0xFFFFFF,
            0x000000,
            0x808080,
        ];
        let bytes = colors.map(u32::to_le_bytes);
        let source = CreateBitmap(3, 2, 1, 32, bytes.as_ptr().cast());
        println!("original: {}", pixels(source));
        for (width, height, flags) in [
            (0, 0, 0),
            (0, 0, RETURN_ORIGINAL),
            (0, 0, SECTION),
            (3, 3, 0),
            (5, 2, 0),
            (0, 1, 0),
            (1, 1, 0),
        ] {
            let copy = CopyImage(source, BITMAP, width, height, flags);
            println!(
                "{width}x{height} {flags:#x}: {} {}",
                copy != source,
                pixels(copy)
            );
            DeleteObject(copy);
        }
        // When blending so many pixels, each system rounds in its own way.
        let copy = CopyImage(source, BITMAP, 7, 5, 0);
        let text = pixels(copy);
        let (size, colors) = text.split_once('[').unwrap();
        let rounded = colors
            .split([' ', '/', ']'])
            .filter(|color| !color.is_empty());
        let rounded = rounded.map(|color| {
            let color = u32::from_str_radix(color, 16).unwrap().to_be_bytes();
            let digits = color[1..]
                .iter()
                .map(|&part| format!("{:x}", (part as u32 + 8) / 16));
            digits.collect::<String>()
        });
        println!("{size}{}", rounded.collect::<Vec<_>>().join(" "));
        DeleteObject(copy);
        let mono = CreateBitmap(4, 2, 1, 1, [0b1010_0000u8, 0, 0b0110_0000, 0].as_ptr());
        for (bitmap, flags) in [(mono, 0), (mono, SECTION)] {
            let copy = CopyImage(bitmap, BITMAP, 0, 0, flags);
            println!("un bit {flags:#x}: {}", pixels(copy));
            DeleteObject(copy);
        }
        let black = CreateBitmap(2, 1, 1, 32, [0u32, 0xFF_FFFF].as_ptr().cast());
        let copy = CopyImage(black, BITMAP, 0, 0, MONOCHROME | DELETE_ORIGINAL);
        println!("a un bit: {} {}", pixels(copy), pixels(black));
        DeleteObject(copy);
        for (image, kind, width) in [(source, 7, 0), (0x1234_5678, 0, 0), (source, 0, -1)] {
            clear_error();
            let copy = CopyImage(image, kind, width, 0, 0);
            println!("mal {kind} {width}: {copy} {}", error());
        }

        let mask = CreateBitmap(16, 16, 1, 1, [0u8; 32].as_ptr());
        let paint = [0x20_4060u32; 256];
        let color = CreateBitmap(16, 16, 1, 32, paint.as_ptr().cast());
        for (kind, is_icon) in [(ICON, 1), (CURSOR, 0)] {
            let info = IconInfo {
                is_icon,
                x: 4,
                y: 6,
                mask,
                color,
            };
            let icon = CreateIconIndirect(&info);
            println!(
                "mismo: {}",
                CopyImage(icon, kind, 16, 16, RETURN_ORIGINAL) == icon
            );
            for size in [0, 32, 8] {
                let copy = CopyImage(icon, kind, size, size, 0);
                let mut info = IconInfo::default();
                let done = GetIconInfo(copy, &mut info);
                let mut description = std::mem::zeroed::<Bitmap>();
                GetObjectW(info.color, size_of::<Bitmap>() as i32, &mut description);
                let place = if is_icon == 0 {
                    (info.x, info.y)
                } else {
                    (0, 0)
                };
                println!(
                    "icono {kind} a {size}: {} {done} {} {place:?} {}x{}",
                    copy != icon,
                    info.is_icon,
                    description.width,
                    description.height
                );
                DeleteObject(info.mask);
                DeleteObject(info.color);
                DestroyIcon(copy);
            }
            DestroyIcon(icon);
        }
        for bitmap in [source, mono, mask, color] {
            DeleteObject(bitmap);
        }
    }
}

pub fn fonts(name: &str) -> (i32, Vec<(String, String, i32, u32)>) {
    type Found = Vec<(String, String, i32, u32)>;
    unsafe extern "system" fn add(
        listed: *const Listed,
        metrics: *const [i32; 25],
        kind: u32,
        found: *mut c_void,
    ) -> i32 {
        let (listed, metrics) = unsafe { (&*listed, &*metrics) };
        // The first measurement is the height, which is also that of the font.
        assert_eq!(listed.font.numbers[0], metrics[0]);
        let found = unsafe { &mut *found.cast::<Found>() };
        let style = narrow(&listed.style);
        found.push((
            narrow(&listed.font.face),
            style,
            listed.font.numbers[4],
            kind,
        ));
        found.len() as i32 + 100
    }
    let mut wanted = LogFont {
        numbers: [0; 5],
        options: [0; 8],
        face: [0; 32],
    };
    for (target, unit) in wanted.face.iter_mut().zip(name.encode_utf16()) {
        *target = unit;
    }
    let mut found = Found::new();
    let result = unsafe {
        let context = CreateCompatibleDC(0);
        let result = EnumFontFamiliesExW(context, &wanted, add, (&raw mut found).cast(), 0);
        DeleteDC(context);
        result
    };
    (result, found)
}

fn drawing() {
    unsafe {
        let context = CreateCompatibleDC(0);
        let (text, units) = (c"Hola, Mundo", wide("Hola, Mundo"));
        for maximum in [-1, 0, 30, 10_000] {
            let (mut fit, mut widths, mut size) = ([0; 2], [[0; 11]; 2], [[0; 2]; 2]);
            let done = [
                GetTextExtentExPointA(
                    context,
                    text.as_ptr(),
                    11,
                    maximum,
                    &mut fit[0],
                    widths[0].as_mut_ptr(),
                    &mut size[0],
                ),
                GetTextExtentExPointW(
                    context,
                    units.as_ptr(),
                    11,
                    maximum,
                    &mut fit[1],
                    widths[1].as_mut_ptr(),
                    &mut size[1],
                ),
            ];
            let same = fit[0] == fit[1] && widths[0] == widths[1] && size[0] == size[1];
            println!("medir hasta {maximum}: {done:?} {same} {}", fit[0] == 11);
        }
        let (result, found) = fonts("courier new");
        // The name of each style is in the language of Windows.
        let regular = found.iter().find(|font| font.2 == 400);
        let regular = regular.map(|font| (&font.0, font.2, font.3));
        println!("letras: {} {regular:?}", result == found.len() as i32 + 100);
        println!("letras que no están: {:?}", fonts("Esta no existe"));

        let name = wide("documento");
        let document = Document {
            size: size_of::<Document>() as i32,
            name: name.as_ptr(),
            output: null(),
            kind: null(),
            flags: 0,
        };
        for context in [context, 0] {
            clear_error();
            println!("imprimir: {} {}", StartDocW(context, &document), error());
        }
        for (name, call) in [
            ("StartPage", StartPage as unsafe extern "system" fn(_) -> _),
            ("EndPage", EndPage),
            ("EndDoc", EndDoc),
        ] {
            clear_error();
            println!("{name}: {} {}", call(context), error());
        }
        DeleteDC(context);
    }
}

pub fn run() {
    print();
    parameters();
    windows();
    menus();
    images();
    drawing();
}
