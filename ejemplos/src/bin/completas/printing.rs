//! Printing: the only printer of windrost saves to PDF. `run` checks it without asking anything, and
//! `dialogs` shows the two dialog boxes and prints what the user chooses.

use crate::own::check;
use crate::{done, read, wide};
use std::ptr::{null, null_mut};

#[repr(C)]
#[derive(Default, Clone, Copy, PartialEq, Debug)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// `DOCINFOW`.
#[repr(C)]
struct Document {
    size: i32,
    name: *const u16,
    output: *const u16,
    kind: *const u16,
    flags: u32,
}

/// `PRINTDLGW`.
#[repr(C)]
#[derive(Default)]
struct Print {
    size: u32,
    owner: u64,
    mode: u64,
    names: u64,
    context: u64,
    flags: u32,
    from: u16,
    to: u16,
    least: u16,
    most: u16,
    copies: u16,
    rest: [u64; 8],
}

/// `PAGESETUPDLGW`.
#[repr(C)]
#[derive(Default)]
struct Page {
    size: u32,
    owner: u64,
    mode: u64,
    names: u64,
    flags: u32,
    paper: [i32; 2],
    least: Rect,
    margins: Rect,
    rest: [u64; 6],
}

#[link(name = "winspool.drv", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "system" {
    fn GetDefaultPrinterW(name: *mut u16, size: *mut u32) -> i32;
    fn EnumPrintersW(
        flags: u32,
        name: *const u16,
        level: u32,
        target: *mut u64,
        size: u32,
        needed: *mut u32,
        count: *mut u32,
    ) -> i32;
    fn OpenPrinterW(name: *const u16, printer: *mut u64, defaults: u64) -> i32;
    fn OpenPrinterA(name: *const u8, printer: *mut u64, defaults: u64) -> i32;
    fn GetPrinterW(p: u64, level: u32, target: *mut u64, size: u32, needed: *mut u32) -> i32;
    fn ClosePrinter(printer: u64) -> i32;
    fn StartDocPrinterW(printer: u64, level: u32, document: *const [u64; 3]) -> u32;
    fn DocumentPropertiesW(
        window: u64,
        printer: u64,
        name: *const u16,
        target: *mut u16,
        source: *const u16,
        mode: u32,
    ) -> i32;
    fn DocumentPropertiesA(
        window: u64,
        printer: u64,
        name: *const u8,
        target: *mut u8,
        source: *const u8,
        mode: u32,
    ) -> i32;
    fn DeviceCapabilitiesW(
        name: *const u16,
        port: *const u16,
        what: u16,
        target: *mut u16,
        mode: *const u16,
    ) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateDCW(driver: *const u16, device: *const u16, port: u64, mode: *const u16) -> u64;
    fn DeleteDC(context: u64) -> i32;
    fn ResetDCW(context: u64, mode: *const u16) -> u64;
    fn GetDeviceCaps(context: u64, index: i32) -> i32;
    fn GetObjectType(context: u64) -> u32;
    fn SetMapMode(context: u64, mode: i32) -> i32;
    fn LPtoDP(context: u64, points: *mut [i32; 2], count: i32) -> i32;
    fn StartDocW(context: u64, document: *const Document) -> i32;
    fn StartPage(context: u64) -> i32;
    fn EndPage(context: u64) -> i32;
    fn EndDoc(context: u64) -> i32;
    fn AbortDoc(context: u64) -> i32;
    fn Escape(context: u64, what: i32, size: i32, input: *const u8, output: *mut u8) -> i32;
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
        face: *const u16,
    ) -> u64;
    fn CreateSolidBrush(color: u32) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn Rectangle(context: u64, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    fn TextOutW(context: u64, x: i32, y: i32, text: *const u16, count: i32) -> i32;
    fn GetPixel(context: u64, x: i32, y: i32) -> u32;
}

#[link(name = "comdlg32", kind = "raw-dylib")]
unsafe extern "system" {
    fn PrintDlgW(asked: *mut Print) -> i32;
    fn PageSetupDlgW(asked: *mut Page) -> i32;
    fn CommDlgExtendedError() -> u32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GlobalLock(block: u64) -> *const u16;
    fn GlobalUnlock(block: u64) -> i32;
    fn GlobalFree(block: u64) -> u64;
    fn GetProfileStringW(
        section: *const u16,
        key: *const u16,
        default: *const u16,
        target: *mut u16,
        size: u32,
    ) -> u32;
}

const PRINTER: &str = "Guardar como PDF";
/// Units of a `DEVMODEW`, and where some of its fields are.
const MODE: usize = 110;
mod at {
    pub const FIELDS: usize = 36;
    pub const ORIENTATION: usize = 38;
    pub const PAPER: usize = 39;
    pub const LENGTH: usize = 40;
    pub const WIDTH: usize = 41;
    pub const COLOR: usize = 46;
    pub const FORM: usize = 51;
}

const A6: u16 = 70;

unsafe fn list() {
    unsafe {
        let (mut name, mut size) = ([0; 40], 40);
        let ok = done(GetDefaultPrinterW(name.as_mut_ptr(), &mut size));
        let found = (ok, read(name.as_ptr()), size);
        check("la impresora", found, (Ok(()), PRINTER.into(), 17));
        size = 3;
        let ok = done(GetDefaultPrinterW(name.as_mut_ptr(), &mut size));
        check("su nombre no cabe", (ok, size), (Err(122), 17));
        let texts = ["windows", "device", ""].map(wide);
        let [section, key, default] = texts.each_ref().map(|text| text.as_ptr());
        GetProfileStringW(section, key, default, name.as_mut_ptr(), 40);
        let expected = format!("{PRINTER},winspool,PORTPROMPT:");
        check("en win.ini", read(name.as_ptr()), expected);

        let (mut needed, mut count) = (0, 0);
        let ok = EnumPrintersW(2, null(), 4, null_mut(), 0, &mut needed, &mut count);
        check("lista sin sitio", (done(ok), count), (Err(122), 0));
        let mut data = vec![0u64; needed as usize / 8 + 1];
        let ok = EnumPrintersW(
            2,
            null(),
            4,
            data.as_mut_ptr(),
            needed,
            &mut needed,
            &mut count,
        );
        let first = read(data[0] as *const u16);
        check(
            "lista",
            (done(ok), count, first),
            (Ok(()), 1, PRINTER.into()),
        );

        let mut printer = 0;
        let ok = OpenPrinterW(wide("otra").as_ptr(), &mut printer, 0);
        check("otra impresora", done(ok), Err(1801));
        let ok = OpenPrinterA(c"guardar como pdf".as_ptr().cast(), &mut printer, 0);
        check("abierta", done(ok), Ok(()));
        GetPrinterW(printer, 2, null_mut(), 0, &mut needed);
        let mut data = vec![0u64; needed as usize / 8 + 1];
        let ok = done(GetPrinterW(
            printer,
            2,
            data.as_mut_ptr(),
            needed,
            &mut needed,
        ));
        let texts = [1, 3, 4].map(|at| read(data[at] as *const u16));
        let expected = [PRINTER, "PORTPROMPT:", "windrost PDF"].map(String::from);
        check("sus datos", (ok, texts), (Ok(()), expected));
        // The settings also travel there.
        check("sus ajustes", read(data[7] as *const u16), PRINTER.into());
        let raw = done(StartDocPrinterW(printer, 1, &[0; 3]) as i32);
        check("nada en bruto", raw, Err(1804));
        check("cerrada", done(ClosePrinter(printer)), Ok(()));
        check("dos veces no", done(ClosePrinter(printer)), Err(6));
    }
}

/// The settings with what is changed, already reviewed by the printer.
unsafe fn settings(changes: &[(usize, u16)], fields: u16) -> [u16; MODE] {
    const WRITE: u32 = 2;
    const READ: u32 = 8;
    let (name, mut mode) = (wide(PRINTER), [0; MODE]);
    let mut result = mode;
    unsafe {
        DocumentPropertiesW(0, 0, name.as_ptr(), mode.as_mut_ptr(), null(), WRITE);
        mode[at::FIELDS] = fields;
        mode[at::FIELDS + 1] = 0;
        for &(at, value) in changes {
            mode[at] = value;
        }
        let both = WRITE | READ;
        DocumentPropertiesW(
            0,
            0,
            name.as_ptr(),
            result.as_mut_ptr(),
            mode.as_ptr(),
            both,
        );
    }
    result
}

unsafe fn modes() {
    unsafe {
        let name = wide(PRINTER);
        let size = DocumentPropertiesW(0, 0, name.as_ptr(), null_mut(), null(), 0);
        check("tamaño de los ajustes", size, 220);
        let narrow = c"Guardar como PDF".as_ptr().cast();
        let size = DocumentPropertiesA(0, 0, narrow, null_mut(), null(), 0);
        check("y con A", size, 156);
        let mode = settings(&[], 0);
        let found = [at::PAPER, at::LENGTH, at::WIDTH, at::ORIENTATION].map(|at| mode[at]);
        check("papel de siempre", found, [9, 2970, 2100, 1]);
        check("su nombre", read(mode[at::FORM..].as_ptr()), "A4".into());
        let mode = settings(&[(at::PAPER, A6), (at::ORIENTATION, 2)], 3);
        let found = [at::PAPER, at::LENGTH, at::WIDTH, at::ORIENTATION].map(|at| mode[at]);
        check("otro papel", found, [A6, 1480, 1050, 2]);
        check("y su nombre", read(mode[at::FORM..].as_ptr()), "A6".into());
        let mode = settings(&[(at::PAPER, 0), (at::LENGTH, 900), (at::WIDTH, 600)], 14);
        let found = [at::PAPER, at::LENGTH, at::WIDTH].map(|at| mode[at]);
        check("a medida", found, [256, 900, 600]);

        let ask = |what: u16, target: *mut u16| {
            DeviceCapabilitiesW(name.as_ptr(), null(), what, target, null())
        };
        let count = ask(2, null_mut());
        let mut papers = vec![0; count as usize];
        ask(2, papers.as_mut_ptr());
        let mut names = vec![0; count as usize * 64];
        check("nombres de papeles", ask(16, names.as_mut_ptr()), count);
        let first = (papers[0], read(names.as_ptr()));
        check("el primero", first, (9, "A4".into()));
        check("copias", ask(18, null_mut()), 1);
    }
}

/// Draws a page: a frame, a square of each color and a text.
unsafe fn draw(context: u64, text: &str) {
    unsafe {
        let (width, height) = (GetDeviceCaps(context, 8), GetDeviceCaps(context, 10));
        Rectangle(context, 30, 30, width - 30, height - 30);
        for (at, color) in [0x0000FF, 0x00FF00, 0xFF0000].into_iter().enumerate() {
            let x = 100 + at as i32 * 300;
            let old = SelectObject(context, CreateSolidBrush(color));
            Rectangle(context, x, 400, x + 200, 600);
            DeleteObject(SelectObject(context, old));
        }
        // Of 24 points.
        let size = -24 * GetDeviceCaps(context, 90) / 72;
        let face = wide("Segoe UI");
        let font = CreateFontW(size, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0, face.as_ptr());
        let old = SelectObject(context, font);
        let text: Vec<u16> = text.encode_utf16().collect();
        TextOutW(context, 100, 150, text.as_ptr(), text.len() as i32);
        DeleteObject(SelectObject(context, old));
    }
}

fn document(name: &[u16], output: *const u16) -> Document {
    Document {
        size: size_of::<Document>() as i32,
        name: name.as_ptr(),
        output,
        kind: null(),
        flags: 0,
    }
}

const PATH: &str = r"C:\Users\usuario\Documents\prueba.pdf";

unsafe fn pages() {
    // The folder does not exist until something is saved in it.
    let _ = std::fs::create_dir_all(r"C:\Users\usuario\Documents");
    unsafe {
        let (driver, name) = (wide("WINSPOOL"), wide(PRINTER));
        let other = CreateDCW(driver.as_ptr(), wide("otra").as_ptr(), 0, null());
        check("contexto de otra", done(other as i32), Err(1801));
        let mode = settings(&[(at::PAPER, A6)], 2);
        let context = CreateDCW(driver.as_ptr(), name.as_ptr(), 0, mode.as_ptr());
        let sizes = [2, 4, 6, 8, 10, 88, 110, 112].map(|index| GetDeviceCaps(context, index));
        let expected = [2, 105, 148, 1240, 1748, 300, 1240, 0];
        check("la página", sizes, expected);
        check("tipo", GetObjectType(context), 3);
        // A hundred millimeters, in tenths.
        let mut point = [[1000, -1000]];
        SetMapMode(context, 2);
        LPtoDP(context, point.as_mut_ptr(), 1);
        SetMapMode(context, 1);
        let is_near = point[0].iter().all(|at| (at - 1181).abs() <= 2);
        check("milímetros", (point[0], is_near).1, true);
        check("sin documento", done(StartPage(context).max(0)), Err(6));

        let (title, output) = (wide("Prueba año"), wide(PATH));
        let asked = document(&title, output.as_ptr());
        check("empieza", StartDocW(context, &asked) > 0, true);
        check("página", StartPage(context), 1);
        check("en blanco", GetPixel(context, 5, 5), 0xFF_FFFF);
        draw(context, "Página primera");
        check("dibujada", GetPixel(context, 200, 500), 0x0000FF);
        check("otra a la vez", StartPage(context), -1);
        check("acaba", EndPage(context), 1);
        // The second one lies down.
        let mode = settings(&[(at::PAPER, A6), (at::ORIENTATION, 2)], 3);
        check("se tumba", ResetDCW(context, mode.as_ptr()), context);
        check("más ancha", GetDeviceCaps(context, 8), 1748);
        check("segunda", StartPage(context), 1);
        draw(context, "Segunda");
        check("acaba también", EndPage(context), 1);
        // And the third one is gray.
        let gray = settings(&[(at::PAPER, A6), (at::COLOR, 1)], 2 | 0x800);
        ResetDCW(context, gray.as_ptr());
        StartPage(context);
        draw(context, "Gris");
        EndPage(context);
        check("todo", EndDoc(context), 1);
        let file = std::fs::read(PATH).unwrap_or_default();
        let ends = file.starts_with(b"%PDF-1.") && file.ends_with(b"%%EOF\n");
        check("es un PDF", ends, true);
        let count = |wanted: &[u8]| {
            file.windows(wanted.len())
                .filter(|at| *at == wanted)
                .count()
        };
        let found = [
            count(b"/Type /Page "),
            count(b"/MediaBox [0 0 297.64 419.53]"),
            count(b"/MediaBox [0 0 419.53 297.64]"),
            count(b"/DeviceGray"),
        ];
        check("sus páginas", found, [3, 2, 1, 1]);

        // One that is cancelled leaves nothing.
        let output = wide(r"C:\Users\usuario\Documents\anulado.pdf");
        StartDocW(context, &document(&title, output.as_ptr()));
        StartPage(context);
        check("anulado", AbortDoc(context), 1);
        let is_there = std::path::Path::new(r"C:\Users\usuario\Documents\anulado.pdf").exists();
        check("sin archivo", is_there, false);
        let output = wide(r"C:\no existe\a.pdf");
        let status = StartDocW(context, &document(&title, output.as_ptr()));
        check("sin carpeta", (status, done(0)), (-1, Err(3)));

        let mut size = [0i32; 2];
        let target = size.as_mut_ptr().cast();
        check("a la antigua", Escape(context, 12, 0, null(), target), 1);
        check("tamaño", size, [1240, 1748]);
        check("borrado", done(DeleteDC(context)), Ok(()));
    }
}

unsafe fn defaults() {
    const DEFAULT: u32 = 0x400;
    const CONTEXT: u32 = 0x100;
    unsafe {
        let mut asked = Print {
            size: size_of::<Print>() as u32,
            flags: DEFAULT | CONTEXT,
            ..Print::default()
        };
        check("de siempre", PrintDlgW(&mut asked), 1);
        check("su contexto", GetDeviceCaps(asked.context, 8), 2480);
        let names = GlobalLock(asked.names);
        let found = [0, 1, 2].map(|at| read(names.add(*names.add(at) as usize)));
        let expected = ["winspool", PRINTER, "PORTPROMPT:"].map(String::from);
        check("nombres", found, expected);
        GlobalUnlock(asked.names);
        check("no otra vez", PrintDlgW(&mut asked), 0);
        check("porque ya hay", CommDlgExtendedError(), 0x1003);
        DeleteDC(asked.context);
        GlobalFree(asked.names);
        GlobalFree(asked.mode);
        asked.size = 7;
        check(
            "tamaño malo",
            (PrintDlgW(&mut asked), CommDlgExtendedError()),
            (0, 1),
        );

        const MILLIMETERS: u32 = 8;
        let mut page = Page {
            size: size_of::<Page>() as u32,
            flags: DEFAULT | MILLIMETERS,
            ..Page::default()
        };
        let ok = PageSetupDlgW(&mut page);
        check("página de siempre", (ok, page.paper), (1, [21000, 29700]));
        check("márgenes", page.margins.left, 2500);
        GlobalFree(page.names);
        GlobalFree(page.mode);
    }
}

pub fn run() {
    unsafe {
        list();
        modes();
        pages();
        defaults();
    }
}

/// The dialog boxes, with keys: first the page and then what to print.
pub fn dialogs() {
    const MARGINS: u32 = 2;
    const MILLIMETERS: u32 = 8;
    const CONTEXT: u32 = 0x100;
    unsafe {
        let mut page = Page {
            size: size_of::<Page>() as u32,
            flags: MARGINS | MILLIMETERS,
            margins: Rect {
                left: 1000,
                top: 1500,
                right: 1000,
                bottom: 1550,
            },
            ..Page::default()
        };
        let ok = PageSetupDlgW(&mut page);
        println!("página: {ok} {:?} {:?}", page.paper, page.margins);
        let mut asked = Print {
            size: size_of::<Print>() as u32,
            mode: page.mode,
            names: page.names,
            flags: CONTEXT,
            least: 1,
            most: 20,
            from: 1,
            to: 20,
            copies: 1,
            ..Print::default()
        };
        let ok = PrintDlgW(&mut asked);
        let (flags, from, to) = (asked.flags & 0x13, asked.from, asked.to);
        println!(
            "imprimir: {ok} {flags:#x} {from}-{to}, {} copias",
            asked.copies
        );
        if ok == 0 {
            return;
        }
        let title = wide("Mi informe");
        let job = StartDocW(asked.context, &document(&title, null()));
        println!("documento: {:?}", done(job.max(0)));
        StartPage(asked.context);
        draw(asked.context, "¡Impreso en mi-os!");
        println!("página: {}", EndPage(asked.context));
        println!("fin: {}", EndDoc(asked.context));
        let folder = r"C:\Users\usuario\Documents";
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let size = file.metadata().map_or(0, |data| data.len());
            println!("archivo: {:?} {}", file.file_name(), size > 1000);
        }
    }
}
