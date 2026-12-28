//! Progress bars, status bars and toolbars, up-down arrows and sliders.

use crate::*;

pub unsafe fn describe(code: i32, l: u64) -> String {
    // SAFETY: it is the structure of each notification.
    unsafe {
        match code {
            // TBN_BEGINDRAG, TBN_ENDDRAG and TBN_DROPDOWN.
            -701 | -702 | -710 => format!(" botón {}", field::<i32>(l, 24)),
            -713 => format!(" {:?}", field::<[i32; 3]>(l, 24)),
            -722 => format!(" {:?}", field::<[i32; 2]>(l, 24)),
            _ => String::new(),
        }
    }
}

pub fn compare() {
    let parent = parent();
    progress(parent);
    status(parent);
    toolbar(parent);
    bitmaps(parent);
    arrows(parent);
    slider(parent);
    bands(parent);
    // SAFETY: it is a window from here.
    unsafe { DestroyWindow(parent) };
}

fn progress(parent: Handle) {
    println!("progreso");
    let bar = Control::new("msctls_progress32", 0, [0, 0, 200, 20], parent, 1);
    println!("  estilo {:#x} {:?}", bar.style(), bar.client());
    for (name, message, w, l) in [
        ("posición", 0x408, 0, 0),
        ("límites", 0x401, 0, pair(0, 50)),
        ("poner", 0x402, 20, 0),
        ("poner", 0x402, 80, 0),
        ("sumar", 0x403, -30i64 as u64, 0),
        ("sumar", 0x403, 45, 0),
        ("posición", 0x408, 0, 0),
        ("paso", 0x404, 7, 0),
        ("dar", 0x405, 0, 0),
        ("dar", 0x405, 0, 0),
        ("posición", 0x408, 0, 0),
        ("límites", 0x406, -100i64 as u64, 1000),
        ("posición", 0x408, 0, 0),
        ("menor", 0x407, 1, 0),
        ("mayor", 0x407, 0, 0),
        ("paso", 0x40D, 0, 0),
        ("estado", 0x411, 0, 0),
        ("estado", 0x410, 2, 0),
        ("estado", 0x411, 0, 0),
        ("sin fin", 0x40A, 1, 0),
        ("fondo", 0x2001, 0, 0xFF),
        ("color", 0x409, 0, 0xFF00),
    ] {
        bar.ask(name, message, w, l);
    }
    // SAFETY: it is a window from here.
    unsafe { DestroyWindow(bar.0) };
}

fn text_part(bar: &Control, part: u64) -> (u64, String) {
    let mut buffer = [0u16; 200];
    let length = bar.with(0x40D, part, &mut buffer) as u64;
    (length, narrow(&buffer))
}

fn status(parent: Handle) {
    println!("estado");
    let bar = Control::new("msctls_statusbar32", 0x100, [0, 0, 0, 0], parent, 2);
    println!("  estilo {:#x} {:?}", bar.style(), bar.place());
    let set = |part: u64, text: &str| bar.send(0x40B, part, wide(text).as_ptr() as u64);
    println!("  {}", set(0, "Listo"));
    println!("  {:?} {}", text_part(&bar, 0), title(bar.0));
    let rect = |part: u64| {
        let mut area = Rect::default();
        (bar.with(0x40A, part, &mut area), area)
    };
    println!("  {:?}", rect(0));
    println!("  partes {}", bar.with(0x404, 3, &mut [100, 200, -1]));
    println!("  {:?} {:?} {:?} {:?}", rect(0), rect(1), rect(2), rect(3));
    let mut parts = [0; 4];
    println!("  partes {} {parts:?}", bar.with(0x406, 4, &mut parts));
    println!("  {} {}", set(1, "Dos"), set(7, "No"));
    println!(
        "  {} {}",
        set(1 | 0x100, "Sin borde"),
        set(2 | 0x200, "Saliente")
    );
    for part in 0..4 {
        let (length, text) = text_part(&bar, part);
        println!(
            "  {part}: {length:#x} {text} {:#x}",
            bar.send(0x40C, part, 0)
        );
    }
    let mut borders = [9; 3];
    println!("  bordes {} {borders:?}", bar.with(0x407, 0, &mut borders));
    println!(
        "  simple {} {}",
        bar.send(0x409, 1, 0),
        bar.send(0x40E, 0, 0)
    );
    println!(
        "  {} {:?} {:?}",
        set(255, "Sencillo"),
        text_part(&bar, 0),
        title(bar.0)
    );
    println!(
        "  simple {} {}",
        bar.send(0x409, 0, 0),
        bar.send(0x40E, 0, 0)
    );
    bar.send(0x408, 40, 0);
    bar.send(5, 0, 0);
    println!("  {:?} {:?}", bar.place(), rect(0));
    // SAFETY: it is a window from here.
    unsafe {
        MoveWindow(parent, -4000, -3000, 300, 200, 0);
        bar.send(5, 0, 0);
        println!("  {:?} {:?}", bar.place(), rect(2));
        MoveWindow(parent, -4000, -3000, 500, 400, 0);
        DestroyWindow(bar.0);
    }
}

/// `TBBUTTON`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Button {
    pub image: i32,
    pub command: i32,
    pub state: u8,
    pub style: u8,
    pub reserved: [u8; 6],
    pub data: u64,
    pub text: i64,
}

/// `TBBUTTONINFOW`.
#[repr(C)]
#[derive(Default)]
struct ButtonInfo {
    size: u32,
    mask: u32,
    command: i32,
    image: i32,
    state: u8,
    style: u8,
    width: u16,
    data: u64,
    text: u64,
    room: i32,
}

pub fn button(image: i32, command: i32, style: u8, text: &str) -> Button {
    Button {
        image,
        command,
        state: 4,
        style,
        text: match text {
            "" => -1,
            text => wide(text).leak().as_ptr() as i64,
        },
        ..Button::default()
    }
}

pub mod tb {
    pub const ENABLE: u32 = 0x401;
    pub const CHECK: u32 = 0x402;
    pub const PRESS: u32 = 0x403;
    pub const HIDE: u32 = 0x404;
    pub const IS_ENABLED: u32 = 0x409;
    pub const IS_CHECKED: u32 = 0x40A;
    pub const IS_HIDDEN: u32 = 0x40C;
    pub const SET_STATE: u32 = 0x411;
    pub const STATE: u32 = 0x412;
    pub const DELETE: u32 = 0x416;
    pub const GET: u32 = 0x417;
    pub const COUNT: u32 = 0x418;
    pub const TO_INDEX: u32 = 0x419;
    pub const RECT: u32 = 0x41D;
    pub const STRUCT_SIZE: u32 = 0x41E;
    pub const AUTO_SIZE: u32 = 0x421;
    pub const ROWS: u32 = 0x428;
    pub const COMMAND_ID: u32 = 0x42A;
    pub const IMAGES: u32 = 0x430;
    pub const RECT_OF: u32 = 0x433;
    pub const BUTTON_SIZE: u32 = 0x43A;
    pub const INFO: u32 = 0x43F;
    pub const SET_INFO: u32 = 0x440;
    pub const INSERT: u32 = 0x443;
    pub const ADD: u32 = 0x444;
    pub const HIT_TEST: u32 = 0x445;
    pub const HOT: u32 = 0x447;
    pub const TEXT: u32 = 0x44B;
    pub const ADD_STRING: u32 = 0x44D;
    pub const SET_EXTENDED: u32 = 0x454;
    pub const EXTENDED: u32 = 0x455;
    pub const PADDING: u32 = 0x456;
    pub const MAX_SIZE: u32 = 0x453;
}

fn button_rects(bar: &Control) -> Vec<Rect> {
    let count = bar.send(tb::COUNT, 0, 0) as u64;
    (0..count)
        .map(|at| {
            let mut area = Rect::default();
            bar.with(tb::RECT, at, &mut area);
            area
        })
        .collect()
}

/// The images that are added one by one, and what happens if one is missing.
fn bitmaps(parent: Handle) {
    const ADD_BITMAP: u32 = 0x413;
    const SET_BITMAP_SIZE: u32 = 0x420;
    const IMAGES: u32 = 0x431;
    println!("dibujos");
    let bar = Control::new("ToolbarWindow32", 0x800, [0, 0, 0, 0], parent, 9);
    bar.send(SET_BITMAP_SIZE, 0, 16 << 16 | 16);
    let add = |bitmap: Handle, count: u64| {
        let added = [0u64, bitmap];
        let first = bar.send(ADD_BITMAP, count, added.as_ptr() as u64);
        let images = bar.send(IMAGES, 0, 0) as Handle;
        // SAFETY: it is the bar's list, or zero.
        let total = unsafe { images::ImageList_GetImageCount(images) };
        println!("  {first} de {total}");
    };
    add(0, 1);
    add(images::picture(16, 1), 1);
    add(0, 1);
    add(images::picture(16, 2), 2);
    add(images::picture(16, 1), 1);
    add(images::picture(16, 2), 1);
    add(images::picture(16, 1), 3);
    add(images::picture(16, 1), 1);
}

fn toolbar(parent: Handle) {
    println!("herramientas");
    quiet(&[-713, -703, -704, -12, -19]);
    let sizes = |value: i64| (low(value as u64), high(value as u64));
    let bar = Control::new("ToolbarWindow32", 0x800 | 0x100, [0, 0, 0, 0], parent, 3);
    bar.send(tb::STRUCT_SIZE, size_of::<Button>() as u64, 0);
    println!("  estilo {:#x}", bar.style());
    println!("  botón {:?}", sizes(bar.send(tb::BUTTON_SIZE, 0, 0)));
    println!(
        "  imágenes {}",
        bar.send(tb::IMAGES, 0, images::sample(16, 3))
    );
    println!("  botón {:?}", sizes(bar.send(tb::BUTTON_SIZE, 0, 0)));
    let mut buttons = [
        button(0, 100, 0, ""),
        button(1, 101, 2, ""),
        button(0, 0, 1, ""),
        button(2, 102, 6, ""),
        button(1, 103, 6, ""),
        button(0, 104, 8, ""),
        button(0, 105, 0x80, ""),
    ];
    println!("  poner {}", bar.with(tb::ADD, 7, &mut buttons));
    println!("  {:?}", button_rects(&bar));
    bar.ask("ajustar", tb::AUTO_SIZE, 0, 0);
    println!("  {:?}", bar.place());
    println!("  relleno {:?}", sizes(bar.send(tb::PADDING, 0, 0)));
    bar.ask("cuántos", tb::COUNT, 0, 0);
    bar.ask("filas", tb::ROWS, 0, 0);
    bar.ask("sitio", tb::TO_INDEX, 103, 0);
    bar.ask("sitio", tb::TO_INDEX, 999, 0);
    for (name, message, command, value) in [
        ("deshabilitar", tb::ENABLE, 100, 0),
        ("estado", tb::STATE, 100, 0),
        ("habilitado", tb::IS_ENABLED, 100, 0),
        ("habilitado", tb::IS_ENABLED, 101, 0),
        ("marcar", tb::CHECK, 101, 1),
        ("marcado", tb::IS_CHECKED, 101, 0),
        ("marcar", tb::CHECK, 102, 1),
        ("marcar", tb::CHECK, 103, 1),
        ("marcado", tb::IS_CHECKED, 102, 0),
        ("estado", tb::STATE, 103, 0),
        ("pulsar", tb::PRESS, 104, 1),
        ("estado", tb::STATE, 104, 0),
        ("poner estado", tb::SET_STATE, 104, 4),
        ("estado", tb::STATE, 104, 0),
        ("estado", tb::STATE, 999, 0),
        ("ocultar", tb::HIDE, 104, 1),
        ("oculto", tb::IS_HIDDEN, 104, 0),
        ("cambiar orden", tb::COMMAND_ID, 1, 201),
        ("sitio", tb::TO_INDEX, 201, 0),
        ("resaltado", tb::HOT, 0, 0),
    ] {
        bar.ask(name, message, command, value);
    }
    println!("  {:?}", button_rects(&bar));
    let mut area = Rect::default();
    println!("  {} {area:?}", bar.with(tb::RECT_OF, 103, &mut area));
    let mut read = Button::default();
    println!(
        "  {} {} {} {:#x} {:#x} {}",
        bar.with(tb::GET, 3, &mut read),
        read.image,
        read.command,
        read.state,
        read.style,
        read.text
    );
    for (x, y) in [(5, 5), (30, 10), (52, 10), (400, 10), (5, 100), (-5, 5)] {
        let mut at = Point { x, y };
        println!("  en {x} {y}: {}", bar.with(tb::HIT_TEST, 0, &mut at));
    }
    let click = |bar: &Control, at: usize| {
        let area = button_rects(bar)[at];
        let at = pair((area.left + area.right) / 2 - 4, area.top + 6);
        logged(|| {
            bar.send(LEFT_DOWN, 1, at);
            bar.send(LEFT_UP, 0, at);
        });
    };
    for at in [0, 1, 3, 4, 6] {
        println!("  clic en el {at}");
        click(&bar, at);
        println!(
            "  {:?}",
            [201, 102, 103].map(|id| bar.send(tb::STATE, id, 0))
        );
    }
    bar.ask("quitar", tb::DELETE, 0, 0);
    bar.ask("quitar", tb::DELETE, 50, 0);
    println!("  {}", bar.with(tb::INSERT, 1, &mut button(1, 300, 0, "")));
    println!("  {:?}", button_rects(&bar));
    // SAFETY: it is a window from here.
    unsafe { DestroyWindow(bar.0) };

    println!("con textos");
    for style in [0x100, 0x1100u32, 0x1900] {
        let bar = Control::new("ToolbarWindow32", style | 0x800, [0, 0, 0, 0], parent, 4);
        bar.send(tb::STRUCT_SIZE, size_of::<Button>() as u64, 0);
        bar.send(tb::IMAGES, 0, images::sample(16, 3));
        println!(
            "  textos {}",
            bar.send(tb::ADD_STRING, 0, wide("Uno\0Dos\0").as_ptr() as u64)
        );
        let mut buttons = [
            button(0, 100, 0x10, "Abrir"),
            button(1, 101, 0, "Guardar como"),
            button(0, 0, 1, ""),
            button(-2, 102, 0x10, "Solo texto"),
            Button {
                text: 1,
                ..button(2, 103, 0x18, "")
            },
        ];
        println!("  poner {}", bar.with(tb::ADD, 5, &mut buttons));
        bar.send(tb::AUTO_SIZE, 0, 0);
        println!("  {:?}", button_rects(&bar));
        println!(
            "  {:?} {:?}",
            bar.place(),
            sizes(bar.send(tb::BUTTON_SIZE, 0, 0))
        );
        let mut size = Point::default();
        println!("  {} {size:?}", bar.with(tb::MAX_SIZE, 0, &mut size));
        println!(
            "  ampliado {} {}",
            bar.send(tb::SET_EXTENDED, 0, 1),
            bar.send(tb::EXTENDED, 0, 0)
        );
        println!("  {:?}", button_rects(&bar));
        let mut buffer = [0u16; 50];
        println!(
            "  {} {}",
            bar.with(tb::TEXT, 101, &mut buffer),
            narrow(&buffer)
        );
        let mut info = ButtonInfo {
            size: size_of::<ButtonInfo>() as u32,
            mask: 0x7F,
            text: buffer.as_mut_ptr() as u64,
            room: 50,
            ..ButtonInfo::default()
        };
        let found = bar.with(tb::INFO, 103, &mut info);
        println!(
            "  {found} {} {} {:#x} {:#x} {} {}",
            info.command,
            info.image,
            info.state,
            info.style,
            info.width,
            narrow(&buffer)
        );
        let text = wide("Otro texto");
        info.mask = 0x2;
        info.text = text.as_ptr() as u64;
        println!("  {}", bar.with(tb::SET_INFO, 100, &mut info));
        println!("  {:?}", button_rects(&bar));
        // SAFETY: it is a window from here.
        unsafe { DestroyWindow(bar.0) };
    }
    println!("con flechas y textos a medias");
    for (style, extended) in [(0x100, 1), (0x1100u32, 1), (0x1100, 9)] {
        let bar = Control::new("ToolbarWindow32", style | 0x800, [0, 0, 0, 0], parent, 4);
        bar.send(tb::STRUCT_SIZE, size_of::<Button>() as u64, 0);
        bar.send(tb::SET_EXTENDED, 0, extended);
        bar.send(tb::IMAGES, 0, images::sample(16, 3));
        let mut buttons = [
            button(0, 100, 0x8, ""),
            button(1, 101, 0x18, "Abrir"),
            button(1, 102, 0x80, ""),
            button(1, 103, 0x50, "Abrir"),
            button(1, 104, 0x40, "Abrir"),
            button(1, 105, 0, "Abrir"),
        ];
        bar.with(tb::ADD, 6, &mut buttons);
        bar.send(tb::AUTO_SIZE, 0, 0);
        println!("  {:?}", button_rects(&bar));
        // SAFETY: it is a window from here.
        unsafe { DestroyWindow(bar.0) };
    }
    quiet(&[]);
}

fn arrows(parent: Handle) {
    println!("flechas");
    let edit = Control::new("Edit", BORDER, [10, 10, 60, 24], parent, 5);
    let arrows = Control::new("msctls_updown32", 0x20 | 2 | 4, [0, 0, 0, 0], parent, 6);
    arrows.ask("compañero", 0x469, edit.0, 0);
    println!("  {}", arrows.send(0x46A, 0, 0) as u64 == edit.0);
    println!("  {:?} {:?}", edit.place(), arrows.place());
    for (name, message, w, l) in [
        ("límites", 0x466, 0, 0),
        ("poner límites", 0x465, 0, pair(20, 0)),
        ("límites", 0x466, 0, 0),
        ("poner", 0x467, 0, 7),
        ("cuál", 0x468, 0, 0),
        ("poner", 0x467, 0, 70),
        ("cuál", 0x468, 0, 0),
        ("base", 0x46D, 16, 0),
        ("base", 0x46E, 0, 0),
    ] {
        arrows.ask(name, message, w, l);
    }
    println!("  «{}»", title(edit.0));
    arrows.send(0x46D, 10, 0);
    arrows.send(0x467, 0, 5);
    println!("  «{}»", title(edit.0));
    for y in [3, 20] {
        logged(|| {
            arrows.send(LEFT_DOWN, 1, pair(5, y));
            arrows.send(LEFT_UP, 0, pair(5, y));
        });
        println!(
            "  clic en {y}: «{}» {}",
            title(edit.0),
            arrows.send(0x468, 0, 0)
        );
    }
    // SAFETY: the text is valid during the call.
    unsafe { SetWindowTextW(edit.0, wide("13").as_ptr()) };
    println!("  {:#x}", arrows.send(0x468, 0, 0));
    println!(
        "  {} {}",
        arrows.send(0x46F, 0, 100_000),
        arrows.send(0x471, 0, 70_000)
    );
    // The separator depends on the language.
    let written = title(edit.0).replace([',', '.'], "·");
    println!("  «{written}» {}", arrows.send(0x472, 0, 0));
    // SAFETY: they are windows from here.
    unsafe {
        DestroyWindow(arrows.0);
        DestroyWindow(edit.0);
    }
}

fn slider(parent: Handle) {
    println!("deslizador");
    for style in [1, 0x11u32, 3] {
        let area = if style & 2 != 0 {
            [0, 0, 30, 200]
        } else {
            [0, 0, 200, 30]
        };
        let bar = Control::new("msctls_trackbar32", style, area, parent, 7);
        for (name, message, w, l) in [
            ("posición", 0x400, 0, 0),
            ("mayor", 0x402, 0, 0),
            ("límites", 0x406, 0, pair(0, 10)),
            ("poner", 0x405, 1, 4),
            ("poner", 0x405, 1, 40),
            ("posición", 0x400, 0, 0),
            ("página", 0x416, 0, 0),
            ("línea", 0x418, 0, 0),
            ("marcas", 0x410, 0, 0),
            ("cada", 0x414, 2, 0),
            ("marcas", 0x410, 0, 0),
        ] {
            bar.ask(name, message, w, l);
        }
        let (mut thumb, mut channel) = (Rect::default(), Rect::default());
        bar.send(0x405, 1, 5);
        bar.with(0x419, 0, &mut thumb);
        bar.with(0x41A, 0, &mut channel);
        println!("  {thumb:?} {channel:?}");
        for (name, code) in [
            ("derecha", 0x27),
            ("arriba", 0x26),
            ("av pág", 0x22),
            ("inicio", 0x24),
            ("fin", 0x23),
        ] {
            bar.key(name, code);
            println!("  {}", bar.send(0x400, 0, 0));
        }
        // SAFETY: it is a window from here.
        unsafe { DestroyWindow(bar.0) };
    }
}

/// `REBARBANDINFOW`.
#[repr(C)]
#[derive(Default)]
struct Band {
    size: u32,
    mask: u32,
    style: u32,
    fore: u32,
    back: u32,
    text: u64,
    room: u32,
    image: i32,
    child: Handle,
    minimum_width: u32,
    minimum_height: u32,
    width: u32,
    bitmap: u64,
    id: u32,
    initial: u32,
    maximum: u32,
    step: u32,
    ideal: u32,
    data: u64,
    header: u32,
}

fn bands(parent: Handle) {
    println!("bandas");
    quiet(&[-831, -835, -833]);
    let bar = Control::new("ReBarWindow32", 0x200 | 0x400, [0, 0, 500, 0], parent, 8);
    for (id, width) in [(1, 200), (2, 100)] {
        let child = Control::new("Static", 0, [0, 0, 50, 20], bar.0, 50 + id);
        let mut band = Band {
            size: size_of::<Band>() as u32 - 24,
            mask: 0x171,
            style: 0,
            child: child.0,
            minimum_width: 40,
            minimum_height: 22,
            width,
            id: id as u32,
            ..Band::default()
        };
        println!("  poner {}", bar.with(0x40A, -1i64 as u64, &mut band));
    }
    bar.ask("cuántas", 0x40C, 0, 0);
    bar.ask("filas", 0x40D, 0, 0);
    bar.ask("alto de fila", 0x40E, 0, 0);
    bar.ask("alto", 0x41B, 0, 0);
    bar.ask("sitio", 0x410, 2, 0);
    for at in 0..2 {
        let mut area = Rect::default();
        println!("  {} {area:?}", bar.with(0x409, at, &mut area));
    }
    bar.ask("quitar", 0x402, 0, 0);
    bar.ask("cuántas", 0x40C, 0, 0);
    quiet(&[]);
    // SAFETY: it is a window from here.
    unsafe { DestroyWindow(bar.0) };
}
