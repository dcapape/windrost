//! Muestra las fuentes en una ventana. Con `medir` escribe lo que ocupan las
//! letras, que debe ser igual en Windows y en mi-os.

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

#[link(name = "gdi32")]
unsafe extern "system" {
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
    // SAFETY: el nombre acaba en cero.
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

/// El ancho de cada letra. Al tamaño 12 no: ahí Windows ensancha a mano
/// algunas de Segoe UI.
fn measure() {
    let fonts = [
        (UI, NORMAL, &[-13, -15, -16, -32][..]),
        (UI, BOLD, &[-16, -32]),
        (FIXED, NORMAL, &[-12, -13, -16, -24, 16, 24]),
        (FIXED, BOLD, &[-13, -16]),
    ];
    // SAFETY: todos los objetos son de aquí y se borran al acabar.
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
        // Los signos salen de otras letras.
        (UI, -16, NORMAL, [0, 0], "★ ✓ ⚙ ↗ ☃"),
        (UI, -8, NORMAL, [0, 0], SAMPLE),
    ];
    let mut y = 10;
    for (name, height, weight, lines, text) in rows {
        let text: Vec<u16> = text.encode_utf16().collect();
        let count = text.len() as i32;
        let font = font(name, height, weight, lines);
        // SAFETY: el contexto es válido mientras dura `WM_PAINT`.
        unsafe {
            let old = SelectObject(context, font);
            SetBkMode(context, 1);
            SetTextColor(context, if weight == BOLD { 0x80_3000 } else { 0 });
            TextOutW(context, 12, y, text.as_ptr(), count);
            let mut size = Size::default();
            GetTextExtentPoint32W(context, text.as_ptr(), count, &mut size);
            // Las líneas del recuadro tienen que tocarse.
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
    // SAFETY: los argumentos son los que ha dado el sistema.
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
    if std::env::args().nth(1).as_deref() == Some("medir") {
        return measure();
    }
    let (name, title) = (wide("Letras"), wide("Letras de mi-os"));
    let none = ptr::null_mut();
    // SAFETY: los textos acaban en cero y viven hasta el final.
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
