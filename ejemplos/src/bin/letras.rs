//! Shows the fonts in a window. With `measure` it writes how much the glyphs take, which must be
//! the same on Windows and on windrost. Without it, it first checks letters that a font can confuse.

use std::ptr;
use std::time::Instant;

type Handle = *mut std::ffi::c_void;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Size {
    width: i32,
    height: i32,
}

#[repr(C)]
struct Paint {
    context: Handle,
    erase: i32,
    area: [i32; 4],
    reserved: [i32; 10],
}

#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(Handle, u32, usize, isize) -> isize,
    extra: [i32; 2],
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    name: *const u16,
}

#[repr(C)]
struct Message {
    window: Handle,
    message: u32,
    wide: usize,
    long: isize,
    time: u32,
    point: [i32; 2],
}

/// `BITMAPINFOHEADER`.
#[repr(C)]
struct BitmapInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    rest: [u32; 6],
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn AddFontMemResourceEx(
        data: *const u8,
        size: u32,
        reserved: Handle,
        count: *mut u32,
    ) -> Handle;
    fn CreateDIBSection(
        context: Handle,
        info: *const BitmapInfo,
        usage: u32,
        pixels: *mut *mut u32,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn GetFontData(context: Handle, table: u32, offset: u32, target: *mut u8, size: u32) -> u32;
    fn GetGlyphIndicesW(
        context: Handle,
        text: *const u16,
        count: i32,
        glyphs: *mut u16,
        flags: u32,
    ) -> u32;
    fn RemoveFontMemResourceEx(font: Handle) -> i32;
    fn SetTextAlign(context: Handle, align: u32) -> u32;
    fn CreateCompatibleDC(context: Handle) -> Handle;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike_out: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch: u32,
        name: *const u16,
    ) -> Handle;
    fn DeleteDC(context: Handle) -> i32;
    fn DeleteObject(object: Handle) -> i32;
    fn GetTextExtentPoint32W(context: Handle, text: *const u16, count: i32, size: *mut Size)
    -> i32;
    fn SelectObject(context: Handle, object: Handle) -> Handle;
    fn SetBkMode(context: Handle, mode: i32) -> i32;
    fn SetTextColor(context: Handle, color: u32) -> u32;
    fn TextOutW(context: Handle, x: i32, y: i32, text: *const u16, count: i32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn BeginPaint(window: Handle, paint: *mut Paint) -> Handle;
    fn CreateWindowExW(
        extended: u32,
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
        parameter: *const u8,
    ) -> Handle;
    fn DefWindowProcW(window: Handle, message: u32, wide: usize, long: isize) -> isize;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn EndPaint(window: Handle, paint: *const Paint) -> i32;
    fn GetMessageW(message: *mut Message, window: Handle, first: u32, last: u32) -> i32;
    fn LoadCursorW(instance: Handle, name: usize) -> Handle;
    fn PostQuitMessage(code: i32);
    fn RegisterClassW(class: *const Class) -> u16;
    fn TranslateMessage(message: *const Message) -> i32;
}

const UI: &str = "Segoe UI";
const FIXED: &str = "Courier New";
const NORMAL: i32 = 400;
const BOLD: i32 = 700;
const SAMPLE: &str = "El veloz murciélago hindú comía feliz cardillo y kiwi. ¿ÁÉÍÓÚ Ñ? €";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn font(name: &str, height: i32, weight: i32, lines: [u32; 2]) -> Handle {
    let name = wide(name);
    let [underline, strike_out] = lines;
    // SAFETY: the name ends in zero.
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            underline,
            strike_out,
            1,
            0,
            0,
            0,
            0,
            name.as_ptr(),
        )
    }
}

/// The width of each letter. Not at size 12: there Windows widens some of Segoe UI by hand.
fn measure() {
    let fonts = [
        (UI, NORMAL, &[-13, -15, -16, -32][..]),
        (UI, BOLD, &[-16, -32]),
        (FIXED, NORMAL, &[-12, -13, -16, -24, 16, 24]),
        (FIXED, BOLD, &[-13, -16]),
    ];
    // SAFETY: all the objects are created here and deleted at the end.
    unsafe {
        let context = CreateCompatibleDC(ptr::null_mut());
        for (name, weight, heights) in fonts {
            for &height in heights {
                let font = font(name, height, weight, [0; 2]);
                let old = SelectObject(context, font);
                let widths = SAMPLE.chars().map(|c| {
                    let text = [c as u16];
                    let mut size = Size::default();
                    GetTextExtentPoint32W(context, text.as_ptr(), 1, &mut size);
                    size.width.to_string()
                });
                let widths: Vec<_> = widths.collect();
                println!("{name} {weight} {height}: {}", widths.join(" "));
                SelectObject(context, old);
                DeleteObject(font);
            }
        }
        DeleteDC(context);
    }
}

/// A text drawn on white with a font: its width, its pixels and its glyph numbers.
fn drawn(name: &str, height: i32, weight: i32, text: &str) -> (i32, Vec<u32>, Vec<u16>) {
    const WIDTH: i32 = 160;
    const HEIGHT: i32 = 64;
    const BASELINE: u32 = 24;
    let info = BitmapInfo {
        size: 40,
        width: WIDTH,
        height: -HEIGHT,
        planes: 1,
        bits: 32,
        rest: [0; 6],
    };
    let text: Vec<u16> = text.encode_utf16().collect();
    let count = text.len() as i32;
    let mut glyphs = vec![0; text.len()];
    // SAFETY: all the objects are created here and deleted at the end, after copying the pixels.
    unsafe {
        let context = CreateCompatibleDC(ptr::null_mut());
        let mut pixels = ptr::null_mut();
        let bitmap = CreateDIBSection(context, &info, 0, &mut pixels, ptr::null_mut(), 0);
        assert!(!bitmap.is_null());
        let area = std::slice::from_raw_parts_mut(pixels, (WIDTH * HEIGHT) as usize);
        area.fill(0xFF_FFFF);
        let font = font(name, height, weight, [0; 2]);
        let old = [bitmap, font].map(|object| SelectObject(context, object));
        SetBkMode(context, 1);
        SetTextAlign(context, BASELINE);
        TextOutW(context, 10, 48, text.as_ptr(), count);
        let mut size = Size::default();
        GetTextExtentPoint32W(context, text.as_ptr(), count, &mut size);
        GetGlyphIndicesW(context, text.as_ptr(), count, glyphs.as_mut_ptr(), 0);
        let copy = area.iter().map(|pixel| pixel & 0xFF_FFFF).collect();
        for object in old {
            SelectObject(context, object);
        }
        DeleteObject(font);
        DeleteObject(bitmap);
        DeleteDC(context);
        (size.width, copy, glyphs)
    }
}

/// The font of the windows has no no-break space, and its Mac table has other letters in that code
/// and in that of `ª`.
fn confused() {
    for (name, weight) in [(UI, NORMAL), (UI, BOLD), (FIXED, NORMAL), ("Arial", NORMAL)] {
        for height in [-12, -16, -32] {
            let draw = |text| drawn(name, height, weight, text);
            let case = format!("{name} {weight} {height}");
            let (width, pixels, _) = draw("\u{A0}");
            assert_eq!(width, draw(" ").0, "{case}");
            assert!(pixels.iter().all(|&pixel| pixel == 0xFF_FFFF), "{case}");
            let (broken, spaced) = (draw("1\u{A0}000"), draw("1 000"));
            assert_eq!(broken.0, spaced.0, "{case}");
            assert!(broken.1 == spaced.1, "{case}");
            assert!(draw("1000").1 != spaced.1, "{case}");
            assert!(draw("ª").1 != draw("™").1, "{case}");
        }
    }
    let glyphs = drawn(UI, -16, NORMAL, "\u{A0} †").2;
    assert_eq!(glyphs[0], glyphs[1]);
    assert_ne!(glyphs[0], glyphs[2]);
    println!("espacio de no separación: bien");
}

/// Makes a symbol font from that of the windows, with only two letters: its 0x41 is `A` and its 0xA0
/// is `B`. Returns its name too.
fn symbol_font() -> (Vec<u8>, String) {
    let glyphs = drawn(UI, -16, NORMAL, "AB").2;
    // SAFETY: the objects are created here and deleted at the end, and the data has the size given.
    let mut data = unsafe {
        let context = CreateCompatibleDC(ptr::null_mut());
        let font = font(UI, -16, NORMAL, [0; 2]);
        let old = SelectObject(context, font);
        let size = GetFontData(context, 0, 0, ptr::null_mut(), 0);
        assert_ne!(size, u32::MAX);
        let mut data = vec![0; size as usize];
        assert_eq!(GetFontData(context, 0, 0, data.as_mut_ptr(), size), size);
        SelectObject(context, old);
        DeleteObject(font);
        DeleteDC(context);
        data
    };
    let short = |data: &[u8], at: usize| u16::from_be_bytes([data[at], data[at + 1]]);
    let table = |data: &[u8], name: &[u8; 4]| {
        let count = short(data, 4) as usize;
        let mut entries = data[12..].chunks(16).take(count);
        let entry = entries.find(|entry| entry.starts_with(name)).unwrap();
        u32::from_be_bytes(entry[8..12].try_into().unwrap()) as usize
    };

    // Its family gets another name, of the same length.
    let names = table(&data, b"name");
    let texts = names + short(&data, names + 4) as usize;
    let mut family = String::new();
    for index in 0..short(&data, names + 2) as usize {
        let [platform, _, _, kind, length, offset] =
            [0, 2, 4, 6, 8, 10].map(|at| short(&data, names + 6 + index * 12 + at));
        if platform == 3 && kind == 1 {
            let start = texts + offset as usize;
            let text = &mut data[start..start + length as usize];
            text.chunks_mut(2)
                .for_each(|unit| unit.copy_from_slice(b"\0Q"));
            family = "Q".repeat(length as usize / 2);
        }
    }

    // A single subtable, for Windows symbols, in format 4: a section for each letter and the last.
    let codes = [0xF041, 0xF0A0, 0xFFFF_u16];
    let deltas = [
        glyphs[0].wrapping_sub(codes[0]),
        glyphs[1].wrapping_sub(codes[1]),
        1,
    ];
    let mut units = vec![0, 1, 3, 0, 0, 12, 4, 40, 0, 6, 4, 1, 2];
    units.extend(codes);
    units.push(0);
    units.extend(codes);
    units.extend(deltas);
    units.extend([0; 3]);
    let letters = table(&data, b"cmap");
    for (place, unit) in data[letters..].chunks_mut(2).zip(units) {
        place.copy_from_slice(&unit.to_be_bytes());
    }
    (data, family)
}

/// In a symbol font, a letter is that of its code after 0xF000.
fn symbols() {
    let (data, name) = symbol_font();
    let mut count = 0;
    // SAFETY: the data has the size given.
    let added = unsafe {
        AddFontMemResourceEx(
            data.as_ptr(),
            data.len() as u32,
            ptr::null_mut(),
            &mut count,
        )
    };
    assert!(!added.is_null() && count == 1);
    for (text, same) in [("A", "A"), ("\u{F041}", "A"), ("\u{A0}", "B")] {
        let (own, expected) = (
            drawn(&name, -32, NORMAL, text),
            drawn(UI, -32, NORMAL, same),
        );
        assert!(own == expected, "{text:?}: {} {:?}", own.0, own.2);
    }
    // SAFETY: it was given by `AddFontMemResourceEx`.
    unsafe { RemoveFontMemResourceEx(added) };
    println!("fuente de símbolos: bien");
}

unsafe fn paint(context: Handle) {
    let rows = [
        (UI, -12, NORMAL, [0, 0], SAMPLE),
        (UI, -12, BOLD, [0, 0], SAMPLE),
        (UI, -16, NORMAL, [1, 0], "Subrayado, con jotas y ges"),
        (UI, -16, NORMAL, [0, 1], "Tachado"),
        (UI, -24, NORMAL, [0, 0], SAMPLE),
        (UI, -48, NORMAL, [0, 0], "Ventanas de mi-os"),
        (UI, -48, BOLD, [0, 0], "Ventanas de mi-os"),
        (UI, -16, NORMAL, [0, 0], "Ελληνικά, Русский, ← → ✓"),
        (
            FIXED,
            -13,
            NORMAL,
            [0, 0],
            "fn main() { println!(\"0O 1lI\"); }",
        ),
        (
            FIXED,
            -13,
            BOLD,
            [0, 0],
            "fn main() { println!(\"0O 1lI\"); }",
        ),
        (FIXED, -16, NORMAL, [0, 0], "┌──────┬──────┐"),
        (FIXED, -16, NORMAL, [0, 0], "│ Años │ ░▒▓█ │"),
        (FIXED, -16, NORMAL, [0, 0], "└──────┴──────┘"),
        // The symbols come from other fonts.
        (UI, -16, NORMAL, [0, 0], "★ ✓ ⚙ ↗ ☃"),
        (UI, -8, NORMAL, [0, 0], SAMPLE),
    ];
    let mut y = 10;
    for (name, height, weight, lines, text) in rows {
        let text: Vec<u16> = text.encode_utf16().collect();
        let count = text.len() as i32;
        let font = font(name, height, weight, lines);
        // SAFETY: the context is valid during `WM_PAINT`.
        unsafe {
            let old = SelectObject(context, font);
            SetBkMode(context, 1);
            SetTextColor(context, if weight == BOLD { 0x80_3000 } else { 0 });
            TextOutW(context, 12, y, text.as_ptr(), count);
            let mut size = Size::default();
            GetTextExtentPoint32W(context, text.as_ptr(), count, &mut size);
            // The lines of the box have to touch.
            y += size.height
                + if text[0] >= 0x2500 && height == -16 {
                    0
                } else {
                    6
                };
            SelectObject(context, old);
            DeleteObject(font);
        }
    }
}

unsafe extern "system" fn procedure(
    window: Handle,
    message: u32,
    wide: usize,
    long: isize,
) -> isize {
    const DESTROY: u32 = 2;
    const PAINT: u32 = 0xF;
    // SAFETY: the arguments are the ones given by the system.
    unsafe {
        match message {
            PAINT => {
                let mut data: Paint = std::mem::zeroed();
                let context = BeginPaint(window, &mut data);
                let start = Instant::now();
                paint(context);
                println!("letras dibujadas en {} ms", start.elapsed().as_millis());
                EndPaint(window, &data);
                0
            }
            DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(window, message, wide, long),
        }
    }
}

fn main() {
    const ARROW: usize = 32512;
    const WINDOW_COLOR: usize = 5;
    const OVERLAPPED_VISIBLE: u32 = 0x10CF_0000;
    if std::env::args().nth(1).as_deref() == Some("measure") {
        return measure();
    }
    confused();
    symbols();
    let (name, title) = (wide("Letras"), wide("Letras de mi-os"));
    let none = ptr::null_mut();
    // SAFETY: the texts end in a zero and live until the end.
    unsafe {
        let class = Class {
            style: 3,
            procedure,
            extra: [0; 2],
            instance: none,
            icon: none,
            cursor: LoadCursorW(none, ARROW),
            background: (WINDOW_COLOR + 1) as Handle,
            menu: ptr::null(),
            name: name.as_ptr(),
        };
        RegisterClassW(&class);
        CreateWindowExW(
            0,
            name.as_ptr(),
            title.as_ptr(),
            OVERLAPPED_VISIBLE,
            60,
            60,
            800,
            560,
            none,
            none,
            none,
            ptr::null(),
        );
        let mut message: Message = std::mem::zeroed();
        while GetMessageW(&mut message, none, 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
