//! The usual dialogs with templates from the program, and `IFileDialog2`.

use crate::*;

type Hook = unsafe extern "system" fn(Handle, u32, u64, u64) -> u64;

/// `CHOOSECOLORW`.
#[repr(C)]
struct Color {
    size: u32,
    owner: Handle,
    instance: u64,
    result: u32,
    custom: *mut [u32; 16],
    flags: u32,
    data: u64,
    hook: Option<Hook>,
    template: *const u16,
}

/// `LOGFONTW`.
#[repr(C)]
#[derive(Default)]
struct LogFont {
    height: i32,
    others: [i32; 6],
    face: [u16; 32],
}

/// `CHOOSEFONTW`.
#[repr(C)]
struct Font {
    size: u32,
    owner: Handle,
    context: u64,
    font: *mut LogFont,
    points: i32,
    flags: u32,
    color: u32,
    data: u64,
    hook: Option<Hook>,
    template: *const u16,
    instance: u64,
    style: u64,
    kind: [u16; 2],
    least: i32,
    most: i32,
}

/// `FINDREPLACEW`.
#[repr(C)]
struct Find {
    size: u32,
    owner: Handle,
    instance: u64,
    flags: u32,
    find: *mut u16,
    replace: *mut u16,
    sizes: [u16; 2],
    data: u64,
    hook: Option<Hook>,
    template: *const u16,
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn ChooseColorW(asked: *mut Color) -> i32;
    fn ChooseFontW(asked: *mut Font) -> i32;
    fn FindTextW(asked: *mut Find) -> Handle;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDlgItem(dialog: Handle, id: i32) -> Handle;
    fn GetWindowTextW(window: Handle, target: *mut u16, room: i32) -> i32;
    fn GetParent(window: Handle) -> Handle;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalLock(block: u64) -> *mut u16;
    fn GlobalUnlock(block: u64) -> i32;
}

const COMMAND: u32 = 0x111;
const FIRST: u32 = 0x110;
const MINE: i32 = 900;

/// A dialog with those controls: class, text, style, position and number.
fn template(title: &str, size: [i16; 2], controls: &[(&str, &str, u32, [i16; 4], u16)]) -> u64 {
    const STYLE: u32 = 0x80C8_0000 | 0x40 | 0x800;
    const CHILD: u32 = 0x5000_0000;
    let mut data: Vec<u16> = Vec::new();
    let long = |data: &mut Vec<u16>, value: u32| data.extend([value as u16, (value >> 16) as u16]);
    long(&mut data, STYLE);
    long(&mut data, 0);
    data.push(controls.len() as u16);
    data.extend([0, 0, size[0] as u16, size[1] as u16, 0, 0]);
    data.extend(wide(title));
    data.push(9);
    data.extend(wide("Segoe UI"));
    for (class, text, style, place, id) in controls {
        if data.len() % 2 != 0 {
            data.push(0);
        }
        long(&mut data, CHILD | style);
        long(&mut data, 0);
        data.extend(place.map(|value| value as u16));
        data.push(*id);
        data.extend(wide(class));
        data.extend(wide(text));
        data.push(0);
    }
    // SAFETY: exactly what is copied is allocated.
    unsafe {
        let block = GlobalAlloc(2, data.len() * 2);
        let at = GlobalLock(block);
        std::ptr::copy_nonoverlapping(data.as_ptr(), at, data.len());
        GlobalUnlock(block);
        block
    }
}

fn text_of(window: Handle) -> String {
    let mut text = [0u16; 100];
    // SAFETY: what is stated fits.
    unsafe { GetWindowTextW(window, text.as_mut_ptr(), 100) };
    narrow(&text)
}

/// Checks on opening that they are the program's controls.
unsafe extern "system" fn color_hook(dialog: Handle, message: u32, w: u64, l: u64) -> u64 {
    // SAFETY: it is a window of the dialog.
    unsafe {
        if message == FIRST {
            check("el título es suyo", text_of(dialog), "Mis colores".into());
            check(
                "y sus botones",
                text_of(GetDlgItem(dialog, 1)),
                "Vale".into(),
            );
            check("rojo", text_of(GetDlgItem(dialog, 706)), "255".into());
            check("no hay más", GetDlgItem(dialog, 702), 0);
            check("los datos", field::<u32>(l, 0), size_of::<Color>() as u32);
            println!("colores a la vista");
        }
        if message == COMMAND && w & 0xFFFF == MINE as u64 {
            println!("botón propio");
            return 1;
        }
    }
    0
}

fn color() {
    const GROUP: u32 = 7;
    const NUMBERS: u32 = 0x0081_2000;
    let block = template(
        "Mis colores",
        [200, 170],
        &[
            ("Button", "Los de siempre", GROUP, [6, 4, 130, 84], 0xFFFF),
            ("Static", "", 0x1_0000, [12, 16, 118, 66], 720),
            ("Static", "", 0, [6, 94, 90, 50], 710),
            ("Static", "", 0x1_0000, [104, 94, 88, 20], 721),
            ("Static", "Rojo:", 0, [104, 124, 24, 10], 0xFFFF),
            ("Edit", "", NUMBERS, [130, 122, 30, 13], 706),
            ("Button", "Vale", 0x1_0001, [144, 8, 50, 14], 1),
            ("Button", "Dejarlo", 0x1_0000, [144, 26, 50, 14], 2),
            ("Button", "Mío", 0x1_0000, [144, 44, 50, 14], MINE as u16),
        ],
    );
    let mut custom = [0xF0F0F0; 16];
    let mut asked = Color {
        size: size_of::<Color>() as u32,
        owner: 0,
        instance: block,
        result: 0x0000FF,
        custom: &mut custom,
        // With a color set, a function of its own and a template in memory.
        flags: 0x1 | 0x10 | 0x40,
        data: 0,
        hook: Some(color_hook),
        template: null(),
    };
    // SAFETY: the structure is valid.
    let chosen = unsafe { ChooseColorW(&mut asked) };
    println!("color elegido: {chosen} {:06x}", asked.result);
}

unsafe extern "system" fn font_hook(dialog: Handle, message: u32, _: u64, _: u64) -> u64 {
    if message == FIRST {
        // SAFETY: it is a window of the dialog.
        unsafe {
            check(
                "letra",
                text_of(GetDlgItem(dialog, 0x470)),
                "Segoe UI".into(),
            );
            check("tamaño", text_of(GetDlgItem(dialog, 0x472)), "12".into());
            check("sin estilos", GetDlgItem(dialog, 0x471), 0);
            PostMessageW(dialog, COMMAND, 1, 0);
        }
    }
    0
}

fn font() {
    const SIMPLE: u32 = 0x0021_0041;
    let block = template(
        "Mi letra",
        [200, 110],
        &[
            ("ComboBox", "", SIMPLE, [6, 6, 90, 90], 0x470),
            ("ComboBox", "", SIMPLE, [102, 6, 40, 90], 0x472),
            ("Button", "Vale", 0x1_0001, [146, 8, 48, 14], 1),
        ],
    );
    let mut font = LogFont {
        height: -16,
        ..LogFont::default()
    };
    let face = wide("Segoe UI");
    font.face[..face.len()].copy_from_slice(&face);
    let mut asked = Font {
        size: size_of::<Font>() as u32,
        owner: 0,
        context: 0,
        font: &mut font,
        points: 0,
        flags: 0x1 | 0x8 | 0x20 | 0x40,
        color: 0,
        data: 0,
        hook: Some(font_hook),
        template: null(),
        instance: block,
        style: 0,
        kind: [0; 2],
        least: 0,
        most: 0,
    };
    // SAFETY: the structure is valid.
    let chosen = unsafe { ChooseFontW(&mut asked) };
    check("letra aceptada", (chosen, asked.points), (1, 120));
}

fn find(owner: Handle) {
    let block = template(
        "Mi búsqueda",
        [200, 40],
        &[
            ("Edit", "", 0x81_0000, [6, 6, 120, 13], 0x480),
            ("Button", "Ya", 0x1_0001, [140, 6, 50, 14], 1),
        ],
    );
    let mut text = [0u16; 40];
    let start = wide("aguja");
    text[..start.len()].copy_from_slice(&start);
    let mut asked = Find {
        size: size_of::<Find>() as u32,
        owner,
        instance: block,
        flags: 0x1 | 0x2000,
        find: text.as_mut_ptr(),
        replace: std::ptr::null_mut(),
        sizes: [80, 0],
        data: 0,
        hook: None,
        template: null(),
    };
    // SAFETY: the structure lives until the dialog is closed.
    unsafe {
        let dialog = FindTextW(&mut asked);
        check("se abre el de buscar", dialog != 0, true);
        check(
            "con lo que se busca",
            text_of(GetDlgItem(dialog, 0x480)),
            "aguja".into(),
        );
        check("y su título", text_of(dialog), "Mi búsqueda".into());
        check("es suyo", GetParent(GetDlgItem(dialog, 1)), dialog);
        SendMessageW(dialog, COMMAND, 1, 0);
        const NEXT: u32 = 8;
        check("avisa al programa", asked.flags & NEXT, NEXT);
        SendMessageW(dialog, COMMAND, 2, 0);
    }
}

pub fn run() {
    let owner = create("Static", "", 0, [0; 4], 0, 0);
    println!("plantillas");
    find(owner);
    font();
    color();
    println!("cuadro nuevo");
    files::second_dialog();
    finish("cuadros");
}
