//! Printing, with the functions of `winspool.drv`. There is a single printer, which saves to PDF
//! (`printer.rs`): it prints what is drawn, not data already prepared for a machine.

use crate::printer::{
    self, DENSITY, DRIVER, FIELDS, Information, LEAST, MOST, Mode, NAME, PAPERS, PORT, is_same,
    mode_size, text,
};
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, TRUE, fail};
use alloc::vec::Vec;
use comun::user::Lock;

const FAILED: i32 = -1;
const INVALID_PRINTER_NAME: u32 = 1801;
const INVALID_DATATYPE: u32 = 1804;
const NO_ROOM: u32 = 122;
const INVALID_LEVEL: u32 = 124;

macro_rules! pages {
    ($($name:ident => $action:path;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(context: u64) -> i32 {
            $action(context)
        }
    )* };
}

pages! {
    StartPage => printer::start_page;
    EndPage => printer::end_page;
    EndDoc => printer::end;
    AbortDoc => printer::abort;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StartDocW(context: u64, document: *const Information) -> i32 {
    unsafe { printer::start(context, document, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StartDocA(context: u64, document: *const Information) -> i32 {
    unsafe { printer::start(context, document, true) }
}

/// Printing does not wait for anything, so there is never a moment to ask whether to stop.
#[unsafe(no_mangle)]
pub extern "system" fn SetAbortProc(context: u64, _ask: u64) -> i32 {
    match crate::objects::table().context(context) {
        Some(context) if context.printer.is_some() => 1,
        _ => {
            fail(INVALID_HANDLE);
            FAILED
        }
    }
}

// `winspool.drv`.

/// The printers opened by the program. None gives anything different from the others.
static OPEN: Lock<Vec<u64>> = Lock::new(Vec::new());

fn is_open(printer: u64) -> bool {
    OPEN.lock().contains(&printer)
}

unsafe fn open(name: *const u8, target: *mut u64, narrow: bool) -> Bool {
    if target.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    let name = unsafe { text(name, narrow) };
    // After a comma, how it is wanted. Without a name, it is the print server of this computer.
    let name = name
        .split(|&unit| unit == b',' as u16)
        .next()
        .unwrap_or_default();
    if !name.is_empty() && !is_same(name, NAME) {
        return fail(INVALID_PRINTER_NAME);
    }
    let mut all = OPEN.lock();
    let new = all.iter().max().map_or(0x5000_0010, |last| last + 0x10);
    all.push(new);
    // SAFETY: igual.
    unsafe { *target = new };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenPrinterW(name: *const u16, target: *mut u64, _: u64) -> Bool {
    unsafe { open(name.cast(), target, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenPrinterA(name: *const u8, target: *mut u64, _: u64) -> Bool {
    unsafe { open(name, target, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenPrinter2W(
    name: *const u16,
    target: *mut u64,
    _defaults: u64,
    _options: u64,
) -> Bool {
    unsafe { open(name.cast(), target, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenPrinter2A(
    name: *const u8,
    target: *mut u64,
    _defaults: u64,
    _options: u64,
) -> Bool {
    unsafe { open(name, target, true) }
}

#[unsafe(no_mangle)]
pub extern "system" fn ClosePrinter(printer: u64) -> Bool {
    let mut all = OPEN.lock();
    match all.iter().position(|&one| one == printer) {
        Some(at) => {
            all.swap_remove(at);
            TRUE
        }
        None => fail(INVALID_HANDLE),
    }
}

/// A field of the structures that say what a printer is like.
enum Field<'a> {
    Text(&'a str),
    /// A pointer to nothing.
    Nothing,
    Number(u32),
    /// A pointer to the settings.
    Mode,
}

/// Writes structures one after another and, at the end of the memory, what they point to.
struct Writer {
    narrow: bool,
    fixed: Vec<u8>,
    /// What is pointed to, and where its pointers are.
    rest: Vec<u8>,
    pointers: Vec<(usize, usize)>,
}

impl Writer {
    fn new(narrow: bool) -> Self {
        Self {
            narrow,
            fixed: Vec::new(),
            rest: Vec::new(),
            pointers: Vec::new(),
        }
    }

    fn align(data: &mut Vec<u8>, to: usize) {
        data.resize(data.len().next_multiple_of(to), 0);
    }

    fn point(&mut self, content: &[u8]) {
        Self::align(&mut self.fixed, 8);
        Self::align(&mut self.rest, 8);
        self.pointers.push((self.fixed.len(), self.rest.len()));
        self.fixed.extend([0; 8]);
        self.rest.extend(content);
    }

    fn add(&mut self, fields: &[Field]) {
        for field in fields {
            match field {
                Field::Number(number) => self.fixed.extend(number.to_le_bytes()),
                Field::Nothing => {
                    Self::align(&mut self.fixed, 8);
                    self.fixed.extend([0; 8]);
                }
                Field::Text(text) if self.narrow => {
                    let text: Vec<u8> = text.bytes().chain([0]).collect();
                    self.point(&text);
                }
                Field::Text(text) => {
                    let units = text.encode_utf16().chain([0]);
                    let text: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
                    self.point(&text);
                }
                Field::Mode => {
                    let mut mode = alloc::vec![0; mode_size(self.narrow)];
                    // SAFETY: it has the size it asks for.
                    unsafe { Mode::default().write(mode.as_mut_ptr(), self.narrow) };
                    self.point(&mode);
                }
            }
        }
        // Each structure starts aligned.
        if fields
            .iter()
            .any(|field| !matches!(field, Field::Number(_)))
        {
            Self::align(&mut self.fixed, 8);
        }
    }

    /// Copies it all if it fits, and always says how much it takes.
    unsafe fn give(mut self, target: *mut u8, size: u32, needed: *mut u32) -> Bool {
        if needed.is_null() {
            return fail(INVALID_PARAMETER);
        }
        Self::align(&mut self.fixed, 8);
        let start = self.fixed.len();
        let whole = start + self.rest.len();
        // SAFETY: the caller guarantees it, here and below.
        unsafe { *needed = whole as u32 };
        if whole > size as usize || target.is_null() && whole > 0 {
            return fail(NO_ROOM);
        }
        for (at, content) in &self.pointers {
            let address = target as u64 + (start + content) as u64;
            self.fixed[*at..at + 8].copy_from_slice(&address.to_le_bytes());
        }
        unsafe {
            target.copy_from_nonoverlapping(self.fixed.as_ptr(), start);
            let rest = target.add(start);
            rest.copy_from_nonoverlapping(self.rest.as_ptr(), self.rest.len());
        }
        TRUE
    }
}

/// It is the default one, it is of this computer and it prints without going through a file.
const ATTRIBUTES: u32 = 0x4 | 0x40 | 0x200;

/// `PRINTER_INFO_*`.
fn describe(writer: &mut Writer, level: u32) -> bool {
    use Field::*;
    const FOR_PROGRAMS: u32 = 0x80_0000;
    const TIMEOUT: u32 = 45000;
    match level {
        1 => writer.add(&[
            Number(FOR_PROGRAMS),
            Text("Guardar como PDF,windrost PDF,"),
            Text(NAME),
            Text(""),
        ]),
        2 => writer.add(&[
            Nothing,
            Text(NAME),
            Text(""),
            Text(PORT),
            Text(DRIVER),
            Text(""),
            Text(""),
            Mode,
            Text(""),
            Text("winprint"),
            Text("RAW"),
            Text(""),
            Nothing,
            Number(ATTRIBUTES),
            Number(1),
            Number(0),
            Number(0),
            Number(0),
            Number(0),
            Number(0),
            Number(0),
        ]),
        // No access control.
        3 => writer.add(&[Nothing]),
        4 => writer.add(&[Text(NAME), Nothing, Number(ATTRIBUTES)]),
        5 => writer.add(&[
            Text(NAME),
            Text(PORT),
            Number(ATTRIBUTES),
            Number(TIMEOUT),
            Number(TIMEOUT),
        ]),
        6 => writer.add(&[Number(0)]),
        8 | 9 => writer.add(&[Mode]),
        _ => return false,
    }
    true
}

unsafe fn enumerate(
    flags: u32,
    server: *const u8,
    level: u32,
    (target, size): (*mut u8, u32),
    needed: *mut u32,
    count: *mut u32,
    narrow: bool,
) -> Bool {
    const DEFAULT: u32 = 1;
    const LOCAL: u32 = 2;
    const NAMED: u32 = 8;
    if needed.is_null() || count.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it, here and below.
    unsafe { (*needed, *count) = (0, 0) };
    if !matches!(level, 1 | 2 | 4 | 5) {
        return fail(INVALID_LEVEL);
    }
    let is_here = flags & (DEFAULT | LOCAL) != 0
        || flags & NAMED != 0 && unsafe { text(server, narrow) }.is_empty();
    if !is_here {
        return TRUE;
    }
    let mut writer = Writer::new(narrow);
    describe(&mut writer, level);
    let done = unsafe { writer.give(target, size, needed) };
    if done == TRUE {
        unsafe { *count = 1 };
    }
    done
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumPrintersW(
    flags: u32,
    name: *const u16,
    level: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    count: *mut u32,
) -> Bool {
    unsafe {
        enumerate(
            flags,
            name.cast(),
            level,
            (target, size),
            needed,
            count,
            false,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumPrintersA(
    flags: u32,
    name: *const u8,
    level: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    count: *mut u32,
) -> Bool {
    unsafe { enumerate(flags, name, level, (target, size), needed, count, true) }
}

unsafe fn get(
    printer: u64,
    level: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    narrow: bool,
) -> Bool {
    if !is_open(printer) {
        return fail(INVALID_HANDLE);
    }
    let mut writer = Writer::new(narrow);
    match describe(&mut writer, level) {
        true => unsafe { writer.give(target, size, needed) },
        false => fail(INVALID_LEVEL),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrinterW(
    printer: u64,
    level: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe { get(printer, level, target, size, needed, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrinterA(
    printer: u64,
    level: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe { get(printer, level, target, size, needed, true) }
}

unsafe fn driver(
    printer: u64,
    level: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    narrow: bool,
) -> Bool {
    use Field::*;
    const FILE: &str = r"C:\Windows\System32\winspool.drv";
    if !is_open(printer) {
        return fail(INVALID_HANDLE);
    }
    let mut writer = Writer::new(narrow);
    match level {
        1 => writer.add(&[Text(DRIVER)]),
        2 => writer.add(&[
            Number(3),
            Text(DRIVER),
            Text("Windows x64"),
            Text(FILE),
            Text(FILE),
            Text(FILE),
        ]),
        _ => return fail(INVALID_LEVEL),
    }
    unsafe { writer.give(target, size, needed) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrinterDriverW(
    printer: u64,
    _environment: u64,
    level: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe { driver(printer, level, target, size, needed, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPrinterDriverA(
    printer: u64,
    _environment: u64,
    level: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe { driver(printer, level, target, size, needed, true) }
}

/// `FORM_INFO_1`: the papers, in thousandths of a millimeter.
unsafe fn forms(
    printer: u64,
    level: u32,
    (target, size): (*mut u8, u32),
    needed: *mut u32,
    count: *mut u32,
    narrow: bool,
) -> Bool {
    use Field::*;
    const BUILT_IN: u32 = 1;
    if !is_open(printer) {
        return fail(INVALID_HANDLE);
    }
    if level != 1 {
        return fail(INVALID_LEVEL);
    }
    if count.is_null() {
        return fail(INVALID_PARAMETER);
    }
    let mut writer = Writer::new(narrow);
    for paper in &PAPERS {
        let (width, height) = (paper.size.0 as u32 * 100, paper.size.1 as u32 * 100);
        writer.add(&[
            Number(BUILT_IN),
            Text(paper.name),
            Number(width),
            Number(height),
            Number(0),
            Number(0),
            Number(width),
            Number(height),
        ]);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let done = writer.give(target, size, needed);
        *count = if done == TRUE { PAPERS.len() as u32 } else { 0 };
        done
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumFormsW(
    printer: u64,
    level: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    count: *mut u32,
) -> Bool {
    unsafe { forms(printer, level, (target, size), needed, count, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumFormsA(
    printer: u64,
    level: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
    count: *mut u32,
) -> Bool {
    unsafe { forms(printer, level, (target, size), needed, count, true) }
}

/// The document is written as it is printed: there is never anything waiting.
macro_rules! no_jobs {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            printer: u64,
            _first: u32,
            _most: u32,
            _level: u32,
            _target: *mut u8,
            _size: u32,
            needed: *mut u32,
            count: *mut u32,
        ) -> Bool {
            if !is_open(printer) {
                return fail(INVALID_HANDLE);
            }
            if needed.is_null() || count.is_null() {
                return fail(INVALID_PARAMETER);
            }
            // SAFETY: the caller guarantees it.
            unsafe { (*needed, *count) = (0, 0) };
            TRUE
        }
    )* };
}

no_jobs! { EnumJobsW EnumJobsA }

/// Data for a machine, which this one does not know how to read.
macro_rules! no_raw_data {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(printer: u64, _level: u32, _document: u64) -> u32 {
            let error = if is_open(printer) { INVALID_DATATYPE } else { INVALID_HANDLE };
            fail(error) as u32
        }
    )* };
}

no_raw_data! { StartDocPrinterW StartDocPrinterA }

// The settings.

crate::lazy::lazy! {
    c"comdlg32.dll":
    fn PageSetupDlgW(asked: *mut Setup) -> Bool;
}

crate::lazy::lazy! {
    c"kernel32.dll":
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalUnlock(block: u64) -> Bool;
    fn GlobalFree(block: u64) -> u64;
}

/// `PAGESETUPDLGW`.
#[repr(C)]
#[derive(Default)]
pub struct Setup {
    size: u32,
    owner: u64,
    mode: u64,
    names: u64,
    flags: u32,
    /// The paper and the two sets of margins.
    sizes: [i32; 10],
    instance: u64,
    data: u64,
    hooks: [u64; 2],
    templates: [u64; 2],
}

/// Shows the settings to the user, without the margins, which belong to each program.
fn prompt(owner: u64, mode: Mode) -> Option<Mode> {
    const MOVEABLE: u32 = 2;
    const NO_MARGINS: u32 = 0x10;
    // SAFETY: the block has the size of a `DEVMODEW`, and only the dialog changes it.
    unsafe {
        let block = GlobalAlloc(MOVEABLE, mode_size(false));
        mode.write(GlobalLock(block), false);
        GlobalUnlock(block);
        let mut asked = Setup {
            size: size_of::<Setup>() as u32,
            owner,
            mode: block,
            flags: NO_MARGINS,
            ..Setup::default()
        };
        let accepted = PageSetupDlgW(&mut asked) != 0;
        let mode = Mode::read(GlobalLock(asked.mode), false);
        GlobalUnlock(asked.mode);
        GlobalFree(asked.mode);
        if asked.names != 0 {
            GlobalFree(asked.names);
        }
        accepted.then_some(mode)
    }
}

unsafe fn properties(
    window: u64,
    printer: u64,
    name: *const u8,
    output: *mut u8,
    input: *const u8,
    mode: u32,
    narrow: bool,
) -> i32 {
    const WRITE: u32 = 2;
    const ASK: u32 = 4;
    const READ: u32 = 8;
    const OK: i32 = 1;
    const CANCEL: i32 = 2;
    // SAFETY: the caller guarantees it, here and below.
    if !is_open(printer) && !is_same(&unsafe { text(name, narrow) }, NAME) {
        fail(INVALID_HANDLE);
        return FAILED;
    }
    if mode == 0 {
        return mode_size(narrow) as i32;
    }
    let mut chosen = match mode & READ {
        0 => Mode::default(),
        _ => unsafe { Mode::read(input, narrow) },
    };
    if mode & ASK != 0 {
        match prompt(window, chosen) {
            Some(mode) => chosen = mode,
            None => return CANCEL,
        }
    }
    if mode & WRITE != 0 && !output.is_null() {
        unsafe { chosen.write(output, narrow) };
    }
    OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DocumentPropertiesW(
    window: u64,
    printer: u64,
    name: *const u16,
    output: *mut u8,
    input: *const u8,
    mode: u32,
) -> i32 {
    unsafe { properties(window, printer, name.cast(), output, input, mode, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DocumentPropertiesA(
    window: u64,
    printer: u64,
    name: *const u8,
    output: *mut u8,
    input: *const u8,
    mode: u32,
) -> i32 {
    unsafe { properties(window, printer, name, output, input, mode, true) }
}

unsafe fn capabilities(name: *const u8, what: u16, output: *mut u8, narrow: bool) -> i32 {
    // SAFETY: the caller guarantees it, here and below.
    if !is_same(&unsafe { text(name, narrow) }, NAME) {
        fail(INVALID_PRINTER_NAME);
        return FAILED;
    }
    /// The only place the paper comes from: it chooses it itself.
    const AUTOMATIC: u16 = 15;
    let pack = |both: i32| both << 16 | both;
    let write = |data: &[u8]| {
        if !output.is_null() {
            unsafe { output.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
        }
    };
    // Texts in boxes of a fixed size.
    let names = |names: &mut dyn Iterator<Item = &str>, room: usize| {
        let mut data = Vec::new();
        for name in names {
            let mut one: Vec<u8> = match narrow {
                true => name.bytes().collect(),
                false => name.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            };
            one.resize(if narrow { room } else { room * 2 }, 0);
            data.extend(one);
        }
        write(&data);
    };
    let all = PAPERS.len() as i32;
    match what {
        1 => FIELDS as i32,
        2 => {
            let data = PAPERS.iter().flat_map(|paper| paper.number.to_le_bytes());
            write(&data.collect::<Vec<u8>>());
            all
        }
        3 => {
            let sizes = PAPERS.iter().flat_map(|paper| [paper.size.0, paper.size.1]);
            write(&sizes.flat_map(i32::to_le_bytes).collect::<Vec<u8>>());
            all
        }
        4 => pack(LEAST),
        5 => pack(MOST),
        6 => {
            write(&AUTOMATIC.to_le_bytes());
            1
        }
        8 => mode_size(narrow) as i32,
        10 => 0x401,
        11 => 0x600,
        12 => {
            names(&mut ["Automático"].into_iter(), 24);
            1
        }
        13 => {
            write(&[DENSITY.to_le_bytes(), DENSITY.to_le_bytes()].concat());
            1
        }
        16 => {
            names(&mut PAPERS.iter().map(|paper| paper.name), 64);
            all
        }
        17 => 90,
        18 => 1,
        32 => 1,
        // Both sides, what it adds to the settings and sorting copies.
        7 | 9 | 22 => 0,
        _ => FAILED,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeviceCapabilitiesW(
    name: *const u16,
    _port: u64,
    what: u16,
    output: *mut u8,
    _mode: u64,
) -> i32 {
    unsafe { capabilities(name.cast(), what, output, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeviceCapabilitiesA(
    name: *const u8,
    _port: u64,
    what: u16,
    output: *mut u8,
    _mode: u64,
) -> i32 {
    unsafe { capabilities(name, what, output, true) }
}

/// The name with its null. `size` is in characters.
unsafe fn default_printer(target: *mut u8, size: *mut u32, narrow: bool) -> Bool {
    if size.is_null() {
        return fail(INVALID_PARAMETER);
    }
    let name: Vec<u8> = match narrow {
        true => NAME.bytes().chain([0]).collect(),
        false => NAME
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect(),
    };
    let units = if narrow { name.len() } else { name.len() / 2 } as u32;
    // SAFETY: the caller guarantees it.
    unsafe {
        let room = core::mem::replace(&mut *size, units);
        if target.is_null() || room < units {
            return fail(NO_ROOM);
        }
        target.copy_from_nonoverlapping(name.as_ptr(), name.len());
    }
    TRUE
}

pub unsafe extern "system" fn GetDefaultPrinterW(name: *mut u8, size: *mut u32) -> Bool {
    unsafe { default_printer(name, size, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDefaultPrinterA(name: *mut u8, size: *mut u32) -> Bool {
    unsafe { default_printer(name, size, true) }
}

unsafe fn set_default(name: *const u8, narrow: bool) -> Bool {
    // SAFETY: the caller guarantees it.
    let name = unsafe { text(name, narrow) };
    match name.is_empty() || is_same(&name, NAME) {
        true => TRUE,
        false => fail(INVALID_PRINTER_NAME),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDefaultPrinterW(name: *const u16) -> Bool {
    unsafe { set_default(name.cast(), false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDefaultPrinterA(name: *const u8) -> Bool {
    unsafe { set_default(name, true) }
}

/// Whether some settings are of this printer.
unsafe fn is_valid(mode: *const u8, size: usize, narrow: bool) -> Bool {
    // SAFETY: the caller guarantees it.
    let own = || is_same(&unsafe { text(mode, narrow) }, NAME);
    if !mode.is_null() && size >= mode_size(narrow) && own() {
        TRUE
    } else {
        FALSE
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidDevmodeW(mode: *const u8, size: usize) -> Bool {
    unsafe { is_valid(mode, size, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidDevmodeA(mode: *const u8, size: usize) -> Bool {
    unsafe { is_valid(mode, size, true) }
}

comun::numbered! {
    GetDefaultPrinterW: GetDefaultPrinterW = 203;
}
