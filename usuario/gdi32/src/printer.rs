//! The only printer, which saves what is printed to a PDF document: its paper, its settings
//! (`DEVMODE`) and its drawing contexts. Each page is a bitmap that is drawn on as on any other.

use crate::bitmap::Bitmap;
use crate::context::Context;
use crate::matrix::Device;
use crate::objects::{DEFAULT_BITMAP, Object, table};
use crate::pdf::{Document, Size};
use crate::{Bool, INVALID_HANDLE, INVALID_PARAMETER, Point, fail};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::window::Rect;
use core::ptr;

/// What the user reads in the lists.
pub const NAME: &str = "Guardar como PDF";
pub const DRIVER: &str = "windrost PDF";
/// It asks for the file, as that of Windows does.
pub const PORT: &str = "PORTPROMPT:";
/// Dots per inch.
pub const DENSITY: i32 = 300;

const FAILED: i32 = -1;
const OUT_OF_MEMORY: u32 = 14;
const CANCELLED: u32 = 1223;
const WRITE_FAULT: u32 = 29;

pub struct Paper {
    pub number: i16,
    pub name: &'static str,
    /// In tenths of a millimeter, upright.
    pub size: (i32, i32),
}

const fn paper(number: i16, name: &'static str, width: i32, height: i32) -> Paper {
    let size = (width, height);
    Paper { number, name, size }
}

pub const A4: i16 = 9;
/// Of the size the program says.
const CUSTOM: i16 = 256;

pub const PAPERS: [Paper; 11] = [
    paper(A4, "A4", 2100, 2970),
    paper(8, "A3", 2970, 4200),
    paper(11, "A5", 1480, 2100),
    paper(70, "A6", 1050, 1480),
    paper(13, "B5 (JIS)", 1820, 2570),
    paper(1, "Carta", 2159, 2794),
    paper(5, "Legal", 2159, 3556),
    paper(7, "Ejecutivo", 1841, 2667),
    paper(3, "Tabloide", 2794, 4318),
    paper(27, "Sobre DL", 1100, 2200),
    paper(20, "Sobre n.º 10", 1048, 2413),
];
pub const LEAST: i32 = 254;
pub const MOST: i32 = 8410;

/// What is read and written of a `DEVMODE`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mode {
    pub landscape: bool,
    pub paper: i16,
    /// Of the paper upright.
    pub size: (i32, i32),
    pub copies: i16,
    pub color: bool,
    pub collate: bool,
}

impl Default for Mode {
    fn default() -> Self {
        Self {
            landscape: false,
            paper: A4,
            size: (2100, 2970),
            copies: 1,
            color: true,
            collate: true,
        }
    }
}

mod field {
    pub const ORIENTATION: u32 = 1;
    pub const PAPER: u32 = 2;
    pub const LENGTH: u32 = 4;
    pub const WIDTH: u32 = 8;
    pub const COPIES: u32 = 0x100;
    pub const QUALITY: u32 = 0x400;
    pub const COLOR: u32 = 0x800;
    pub const VERTICAL: u32 = 0x2000;
    pub const COLLATE: u32 = 0x8000;
    pub const FORM: u32 = 0x1_0000;
    pub const ALL: u32 =
        ORIENTATION | PAPER | LENGTH | WIDTH | COPIES | QUALITY | COLOR | VERTICAL | COLLATE | FORM;
}
pub const FIELDS: u32 = field::ALL;

/// How much a `DEVMODE` takes, and the units of its two names.
pub const fn mode_size(narrow: bool) -> usize {
    if narrow { 156 } else { 220 }
}
const NAME_ROOM: usize = 32;

/// Where the numbers after the first name are.
const fn numbers(narrow: bool) -> usize {
    if narrow { 32 } else { 64 }
}

impl Mode {
    /// What there is in a `DEVMODE` of the program, over the usual values.
    pub unsafe fn read(source: *const u8, narrow: bool) -> Self {
        let mut mode = Self::default();
        if source.is_null() {
            return mode;
        }
        let start = numbers(narrow);
        let short = |at: usize| unsafe { source.add(start + at).cast::<i16>().read_unaligned() };
        let fields = unsafe { source.add(start + 8).cast::<u32>().read_unaligned() };
        let has = |field: u32| fields & field != 0;
        const LANDSCAPE: i16 = 2;
        const MONOCHROME: i16 = 1;
        if has(field::ORIENTATION) {
            mode.landscape = short(12) == LANDSCAPE;
        }
        if has(field::PAPER)
            && let Some(paper) = PAPERS.iter().find(|paper| paper.number == short(14))
        {
            (mode.paper, mode.size) = (paper.number, paper.size);
        }
        // The size rules over the number, except when it says the same.
        let sizes = |value: i16| (LEAST..=MOST).contains(&(value as i32));
        let is_custom = !has(field::PAPER) || short(14) == CUSTOM || short(14) == 0;
        if has(field::LENGTH)
            && has(field::WIDTH)
            && is_custom
            && sizes(short(16))
            && sizes(short(18))
        {
            mode.paper = CUSTOM;
            mode.size = (short(18) as i32, short(16) as i32);
        }
        if has(field::COPIES) {
            mode.copies = short(22).max(1);
        }
        if has(field::COLOR) {
            mode.color = short(28) != MONOCHROME;
        }
        if has(field::COLLATE) {
            mode.collate = short(36) != 0;
        }
        mode
    }

    /// Fills in a whole `DEVMODE`.
    pub unsafe fn write(&self, target: *mut u8, narrow: bool) {
        let start = numbers(narrow);
        let form = PAPERS.iter().find(|paper| paper.number == self.paper);
        unsafe {
            target.write_bytes(0, mode_size(narrow));
            put_name(target, NAME, narrow);
            put_name(
                target.add(start + 38),
                form.map_or("", |form| form.name),
                narrow,
            );
            let short = |at: usize, value: i16| {
                target.add(start + at).cast::<i16>().write_unaligned(value);
            };
            // The version of Windows, that of the driver, the size and how much it adds.
            short(0, 0x401);
            short(2, 0x600);
            short(4, mode_size(narrow) as i16);
            target
                .add(start + 8)
                .cast::<u32>()
                .write_unaligned(field::ALL);
            short(12, 1 + self.landscape as i16);
            short(14, self.paper);
            short(16, self.size.1 as i16);
            short(18, self.size.0 as i16);
            short(20, 100);
            short(22, self.copies);
            short(24, 15);
            short(26, DENSITY as i16);
            short(28, 1 + self.color as i16);
            short(30, 1);
            short(32, DENSITY as i16);
            short(34, 0);
            short(36, self.collate as i16);
        }
    }

    /// In tenths of a millimeter, as it is going to be read.
    fn turned(&self) -> (i32, i32) {
        match self.landscape {
            true => (self.size.1, self.size.0),
            false => self.size,
        }
    }

    pub fn page(&self) -> Size {
        let paper = self.turned();
        let pixels = |tenths: i32| (tenths * DENSITY / 254) as usize;
        Size {
            paper,
            width: pixels(paper.0),
            height: pixels(paper.1),
        }
    }
}

/// Up to 31 units and the null, which is already there.
unsafe fn put_name(target: *mut u8, name: &str, narrow: bool) {
    match narrow {
        true => {
            // Without splitting a character in half.
            let end = (0..NAME_ROOM).rev().find(|&at| name.is_char_boundary(at));
            let bytes = &name.as_bytes()[..end.unwrap_or(0).min(name.len())];
            unsafe { target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        }
        false => {
            for (at, unit) in name.encode_utf16().take(NAME_ROOM - 1).enumerate() {
                unsafe { target.cast::<u16>().add(at).write_unaligned(unit) };
            }
        }
    }
}

/// What a context of the printer has besides what the others have.
pub struct Printer {
    mode: Mode,
    document: Option<Document>,
    title: Vec<u16>,
    in_page: bool,
}

impl Printer {
    pub fn size(&self) -> Size {
        self.mode.page()
    }

    /// `GetDeviceCaps`.
    pub fn capability(&self, index: i32) -> i32 {
        let Size {
            paper,
            width,
            height,
        } = self.size();
        match index {
            0 => 0x600,                // DRIVERVERSION
            2 => 2,                    // TECHNOLOGY: impresora
            4 => paper.0 / 10,         // HORZSIZE
            6 => paper.1 / 10,         // VERTSIZE
            8 | 110 => width as i32,   // HORZRES, PHYSICALWIDTH
            10 | 111 => height as i32, // VERTRES, PHYSICALHEIGHT
            12 => match self.mode.color {
                true => 24,
                false => 8,
            },
            14 => 1,                     // PLANES
            24 => -1,                    // NUMCOLORS
            26 => 0,                     // PDEVICESIZE
            28 => 0x1FF,                 // CURVECAPS
            30 => 0xFE,                  // LINECAPS
            32 => 0xFF,                  // POLYGONALCAPS
            34 => 0x7807,                // TEXTCAPS
            36 => 1,                     // CLIPCAPS
            38 => 0x7E99,                // RASTERCAPS
            40 | 42 => DENSITY,          // ASPECTX, ASPECTY
            44 => DENSITY * 1414 / 1000, // ASPECTXY
            88 | 90 => DENSITY,          // LOGPIXELSX, LOGPIXELSY
            120 => 0xFF,                 // SHADEBLENDCAPS
            // There are no margins it cannot reach, nor a scale.
            _ => 0,
        }
    }
}

/// `CreateDC` for the printer. `mode` is its `DEVMODE`, or null.
pub unsafe fn create(mode: *const u8, narrow: bool) -> u64 {
    let mut context = Context::new();
    context.set_printer(Box::new(Printer {
        // SAFETY: the caller guarantees it.
        mode: unsafe { Mode::read(mode, narrow) },
        document: None,
        title: Vec::new(),
        in_page: false,
    }));
    table().add(Object::Context(Box::new(context)))
}

/// What the coordinate modes in millimeters need to know.
pub fn device(printer: &Printer) -> Device {
    let Size {
        paper,
        width,
        height,
    } = printer.size();
    Device {
        pixels: (width as i32, height as i32),
        tenths: (paper.0 as i64, paper.1 as i64),
    }
}

/// `ResetDC`: other paper for the next page.
pub unsafe fn reset(id: u64, mode: *const u8, narrow: bool) -> u64 {
    // SAFETY: the caller guarantees it.
    let mode = unsafe { Mode::read(mode, narrow) };
    let mut table = table();
    let Some(context) = table.context(id) else {
        return fail(INVALID_HANDLE) as u64;
    };
    match context.printer.as_mut() {
        Some(printer) if !printer.in_page => {
            printer.mode = mode;
            let device = device(printer);
            context.state.mapping.device = Some(device);
            id
        }
        _ => fail(INVALID_PARAMETER) as u64,
    }
}

// Asking where.

crate::lazy::lazy! {
    c"comdlg32.dll":
    fn GetSaveFileNameW(asked: *mut Asked) -> Bool;
}
crate::lazy::lazy! {
    c"user32.dll":
    fn GetActiveWindow() -> u64;
}

/// `OPENFILENAMEW`.
#[repr(C)]
pub struct Asked {
    size: u32,
    owner: u64,
    instance: u64,
    filter: *const u16,
    custom: u64,
    custom_size: u32,
    index: u32,
    file: *mut u16,
    file_size: u32,
    title: u64,
    title_size: u32,
    folder: u64,
    heading: *const u16,
    flags: u32,
    places: [u16; 2],
    extension: *const u16,
    data: u64,
    hook: u64,
    template: u64,
    reserved: u64,
    reserved_too: u32,
    more: u32,
}

/// The path chosen by the user, with its null.
fn ask(title: &[u16]) -> Option<Vec<u16>> {
    const OVERWRITE: u32 = 2;
    const NO_READ_ONLY: u32 = 4;
    const KEEP_FOLDER: u32 = 8;
    const PATH_EXISTS: u32 = 0x800;
    const ROOM: usize = 1024;
    let text = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let filter = text("Documento PDF (*.pdf)\0*.pdf\0");
    let heading = text("Guardar la impresión como");
    let extension = text("pdf");
    let mut file = alloc::vec![0u16; ROOM];
    // The name of the document, without what a file cannot have.
    let forbidden = "\\/:*?\"<>|".encode_utf16().collect::<Vec<u16>>();
    let name = title
        .iter()
        .filter(|unit| **unit >= 32 && !forbidden.contains(unit));
    for (target, unit) in file.iter_mut().zip(name.take(100)) {
        *target = *unit;
    }
    let mut asked = Asked {
        size: size_of::<Asked>() as u32,
        // SAFETY: it only reads a number.
        owner: unsafe { GetActiveWindow() },
        instance: 0,
        filter: filter.as_ptr(),
        custom: 0,
        custom_size: 0,
        index: 1,
        file: file.as_mut_ptr(),
        file_size: ROOM as u32,
        title: 0,
        title_size: 0,
        folder: 0,
        heading: heading.as_ptr(),
        flags: OVERWRITE | NO_READ_ONLY | KEEP_FOLDER | PATH_EXISTS,
        places: [0; 2],
        extension: extension.as_ptr(),
        data: 0,
        hook: 0,
        template: 0,
        reserved: 0,
        reserved_too: 0,
        more: 0,
    };
    // SAFETY: what is pointed to lives until it returns.
    let ok = unsafe { GetSaveFileNameW(&mut asked) } != 0;
    ok.then_some(file)
}

/// Text of the program up to its null, without it.
pub unsafe fn text(source: *const u8, narrow: bool) -> Vec<u16> {
    if source.is_null() {
        return Vec::new();
    }
    if narrow {
        let length = unsafe { core::ffi::CStr::from_ptr(source.cast()) }.count_bytes();
        return unsafe { crate::wide(source, length) };
    }
    let source = source.cast::<u16>();
    let length = (0..)
        .take_while(|&at| unsafe { *source.add(at) } != 0)
        .count();
    unsafe { core::slice::from_raw_parts(source, length) }.to_vec()
}

/// Whether two names are the same, without minding capitals.
pub fn is_same(text: &[u16], name: &str) -> bool {
    let lower = |units: &mut dyn Iterator<Item = u16>| {
        let letters = char::decode_utf16(units).map(|letter| letter.unwrap_or('\u{FFFD}'));
        letters.flat_map(char::to_lowercase).collect::<Vec<char>>()
    };
    lower(&mut text.iter().copied()) == lower(&mut name.encode_utf16())
}

/// `DOCINFO`, the same in its two forms.
#[repr(C)]
pub struct Information {
    size: i32,
    title: *const u8,
    output: *const u8,
    kind: *const u8,
    how: u32,
}

pub unsafe fn start(id: u64, information: *const Information, narrow: bool) -> i32 {
    static LAST: core::sync::atomic::AtomicI32 = core::sync::atomic::AtomicI32::new(0);
    let is_free = match table().context(id) {
        Some(context) => context
            .printer
            .as_ref()
            .is_some_and(|p| p.document.is_none()),
        None => false,
    };
    if !is_free {
        fail(INVALID_HANDLE);
        return FAILED;
    }
    let Some(information) = (unsafe { information.as_ref() }) else {
        fail(INVALID_PARAMETER);
        return FAILED;
    };
    // SAFETY: the caller guarantees it.
    let (title, output) = unsafe {
        (
            text(information.title, narrow),
            text(information.output, narrow),
        )
    };
    let to_ask = output.is_empty() || is_same(&output, PORT) || is_same(&output, "FILE:");
    // Without the lock: the dialog draws.
    let path = match to_ask {
        true => ask(&title),
        false => Some(output.into_iter().chain([0]).collect()),
    };
    let Some(path) = path else {
        fail(CANCELLED);
        return FAILED;
    };
    // On failure the error is that of the file.
    let Some(document) = Document::create(path) else {
        return FAILED;
    };
    let mut table = table();
    let Some(printer) = table.context(id).and_then(|c| c.printer.as_mut()) else {
        return FAILED;
    };
    (printer.document, printer.title) = (Some(document), title);
    LAST.fetch_add(1, core::sync::atomic::Ordering::Relaxed) + 1
}

pub fn start_page(id: u64) -> i32 {
    let mut table = table();
    let printer = table.context(id).and_then(|c| c.printer.as_ref());
    let Some(size) = printer
        .filter(|printer| printer.document.is_some() && !printer.in_page)
        .map(|printer| printer.size())
    else {
        fail(INVALID_HANDLE);
        return FAILED;
    };
    let Some(bitmap) = Bitmap::new(size.width as i32, size.height as i32, 32) else {
        fail(OUT_OF_MEMORY);
        return FAILED;
    };
    // The paper is white.
    // SAFETY: it has just been created with this size, and each pixel takes four bytes.
    unsafe {
        bitmap
            .pixels()
            .write_bytes(0xFF, size.width * size.height * 4)
    };
    let area = bitmap.bounds();
    let bitmap = table.add(Object::Bitmap(bitmap));
    if bitmap == 0 {
        fail(OUT_OF_MEMORY);
        return FAILED;
    }
    if let Some(context) = table.context(id) {
        (context.bitmap, context.area) = (bitmap, area);
        if let Some(printer) = &mut context.printer {
            printer.in_page = true;
        }
    }
    1
}

/// The context is going to be deleted: what was half done is lost.
pub fn forget(id: u64) {
    drop(take_page(id));
    drop(take_document(id));
}

/// Takes the page away from the context.
fn take_page(id: u64) -> Option<Bitmap> {
    let mut table = table();
    let context = table.context(id)?;
    let printer = context.printer.as_mut()?;
    if !core::mem::take(&mut printer.in_page) {
        return None;
    }
    context.area = Rect::new(0, 0, 1, 1);
    let bitmap = core::mem::replace(&mut context.bitmap, DEFAULT_BITMAP);
    match table.remove(bitmap)? {
        Object::Bitmap(bitmap) => Some(bitmap),
        _ => None,
    }
}

pub fn end_page(id: u64) -> i32 {
    let Some(page) = take_page(id) else {
        fail(INVALID_HANDLE);
        return FAILED;
    };
    let taken = table().context(id).and_then(|context| {
        let printer = context.printer.as_mut()?;
        Some((printer.document.take()?, printer.mode))
    });
    let Some((mut document, mode)) = taken else {
        return FAILED;
    };
    // The size cannot have changed: `ResetDC` does not work inside a page.
    let size = mode.page();
    // SAFETY: the bitmap is that of `start_page`, without padding between rows.
    let pixels = unsafe {
        core::slice::from_raw_parts(page.pixels().cast::<u32>(), size.width * size.height)
    };
    // Outside the lock, because it takes a while.
    let ok = document.add_page(size, pixels, !mode.color);
    if let Some(printer) = table().context(id).and_then(|c| c.printer.as_mut()) {
        printer.document = Some(document);
    }
    match ok {
        true => 1,
        false => {
            fail(WRITE_FAULT);
            FAILED
        }
    }
}

fn take_document(id: u64) -> Option<(Document, Vec<u16>)> {
    let mut table = table();
    let printer = table.context(id)?.printer.as_mut()?;
    Some((
        printer.document.take()?,
        core::mem::take(&mut printer.title),
    ))
}

pub fn end(id: u64) -> i32 {
    // A page that was left open is also printed.
    if table()
        .context(id)
        .is_some_and(|c| c.printer.as_ref().is_some_and(|p| p.in_page))
    {
        end_page(id);
    }
    match take_document(id) {
        Some((document, title)) => match document.finish(&title) {
            true => 1,
            false => {
                fail(WRITE_FAULT);
                FAILED
            }
        },
        None => {
            fail(INVALID_HANDLE);
            FAILED
        }
    }
}

pub fn abort(id: u64) -> i32 {
    drop(take_page(id));
    match take_document(id) {
        // When dropped, it deletes its file.
        Some(_) => 1,
        None => {
            fail(INVALID_HANDLE);
            FAILED
        }
    }
}

/// `Escape`, from before these functions existed.
pub unsafe fn escape(id: u64, what: i32, size: i32, input: *const u8, output: *mut u8) -> i32 {
    const NEW_FRAME: i32 = 1;
    const ABORT: i32 = 2;
    const NEXT_BAND: i32 = 3;
    const QUERY: i32 = 8;
    const SET_ABORT: i32 = 9;
    const START: i32 = 10;
    const END: i32 = 11;
    const PAPER: i32 = 12;
    const OFFSET: i32 = 13;
    const SCALING: i32 = 14;
    const TECHNOLOGY: i32 = 20;
    let Some(size_of_page) = table()
        .context(id)
        .and_then(|c| Some(c.printer.as_ref()?.size()))
    else {
        return 0;
    };
    let in_page = || {
        table()
            .context(id)
            .is_some_and(|c| c.printer.as_ref().is_some_and(|p| p.in_page))
    };
    match what {
        QUERY if size >= 2 && !input.is_null() => {
            // SAFETY: the caller guarantees it.
            let asked = unsafe { input.cast::<i16>().read_unaligned() } as i32;
            let known = [
                NEW_FRAME, ABORT, NEXT_BAND, QUERY, SET_ABORT, START, END, PAPER, OFFSET, SCALING,
                TECHNOLOGY,
            ];
            known.contains(&asked) as i32
        }
        START => {
            let length = size.max(0) as usize;
            // SAFETY: igual.
            let title = match input.is_null() {
                true => Vec::new(),
                false => unsafe { crate::wide(input, length) },
            };
            let title: Vec<u16> = title
                .into_iter()
                .take_while(|&unit| unit != 0)
                .chain([0])
                .collect();
            let information = Information {
                size: size_of::<Information>() as i32,
                title: title.as_ptr().cast(),
                output: ptr::null(),
                kind: ptr::null(),
                how: 0,
            };
            // SAFETY: the text lives until it returns.
            let job = unsafe { start(id, &information, false) };
            if job > 0 && start_page(id) <= 0 {
                abort(id);
                return FAILED;
            }
            job
        }
        NEW_FRAME => match end_page(id) {
            1 => start_page(id),
            error => error,
        },
        // The whole page is a single band.
        NEXT_BAND => {
            let mut area = Rect::default();
            if in_page() && !output.is_null() {
                area = Rect::new(0, 0, size_of_page.width as i32, size_of_page.height as i32);
                // The second time it is over.
                if core::mem::replace(&mut *BAND.lock(), id) == id {
                    *BAND.lock() = 0;
                    area = Rect::default();
                    end_page(id);
                    start_page(id);
                }
            }
            if !output.is_null() {
                // SAFETY: igual.
                unsafe { output.cast::<Rect>().write_unaligned(area) };
            }
            1
        }
        END => {
            // The page that `NEWFRAME` opened and nobody has drawn on is not printed.
            drop(take_page(id));
            end(id)
        }
        ABORT => abort(id),
        SET_ABORT => 1,
        PAPER | OFFSET | SCALING if !output.is_null() => {
            let point = match what {
                PAPER => Point {
                    x: size_of_page.width as i32,
                    y: size_of_page.height as i32,
                },
                _ => Point::default(),
            };
            // SAFETY: igual.
            unsafe { output.cast::<Point>().write_unaligned(point) };
            1
        }
        TECHNOLOGY if !output.is_null() => {
            // SAFETY: igual.
            unsafe { output.copy_from_nonoverlapping(c"PDF".as_ptr().cast(), 4) };
            1
        }
        _ => 0,
    }
}

/// The context that has already been given its band.
static BAND: comun::user::Lock<u64> = comun::user::Lock::new(0);

/// Whether what `CreateDC` receives is the printer.
pub unsafe fn is_asked(driver: *const u8, device: *const u8, narrow: bool) -> Option<bool> {
    // SAFETY: the caller guarantees it.
    let (driver, device) = unsafe { (text(driver, narrow), text(device, narrow)) };
    if is_same(&device, NAME) {
        return Some(true);
    }
    // Another printer is one that does not exist.
    if is_same(&driver, "winspool") {
        return None;
    }
    Some(false)
}
