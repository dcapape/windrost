//! Printing and page setup. There is a single printer, that of `gdi32`, which saves to PDF.

use crate::dialog::*;
use crate::error::{DIALOG_FAILURE, NO_DEFAULT_PRINTER, STRUCT_SIZE, fail, set};
use crate::native::*;
use alloc::string::String;
use alloc::vec::Vec;

/// `PRINTDLG`, the same in its two forms.
#[repr(C)]
pub struct Print {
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
    instance: u64,
    data: u64,
    hook: Option<Procedure>,
    setup_hook: Option<Procedure>,
    template: u64,
    setup_template: u64,
    loaded: u64,
    setup_loaded: u64,
}

/// `PRINTDLGEX`.
#[repr(C)]
pub struct PrintEx {
    size: u32,
    owner: u64,
    mode: u64,
    names: u64,
    context: u64,
    flags: u32,
    more_flags: u32,
    excluded: u32,
    ranges: u32,
    most_ranges: u32,
    /// First and last page of each one.
    range: *mut [u32; 2],
    least: u32,
    most: u32,
    copies: u32,
    instance: u64,
    template: u64,
    callback: u64,
    pages: u32,
    page: u64,
    start: u32,
    result: u32,
}

/// `PAGESETUPDLG`.
#[repr(C)]
pub struct Page {
    size: u32,
    owner: u64,
    mode: u64,
    names: u64,
    flags: u32,
    paper: Point,
    least: Rect,
    margins: Rect,
    instance: u64,
    data: u64,
    hook: Option<Procedure>,
    paint: u64,
    template: u64,
    loaded: u64,
}

/// Options of `PrintDlg`.
mod flag {
    pub const SELECTION: u32 = 0x1;
    pub const PAGES: u32 = 0x2;
    pub const NO_SELECTION: u32 = 0x4;
    pub const NO_PAGES: u32 = 0x8;
    pub const COLLATE: u32 = 0x10;
    pub const TO_FILE: u32 = 0x20;
    pub const SETUP: u32 = 0x40;
    pub const RETURN_CONTEXT: u32 = 0x100;
    pub const RETURN_INFORMATION: u32 = 0x200;
    pub const RETURN_DEFAULT: u32 = 0x400;
    pub const SHOW_HELP: u32 = 0x800;
    pub const HOOK: u32 = 0x1000;
    pub const TEMPLATE: u32 = 0x4000;
    pub const TEMPLATE_HANDLE: u32 = 0x1_0000;
    /// The copies are for the printer, and this one does not make them.
    pub const PRINTER_COPIES: u32 = 0x4_0000;
    pub const CURRENT: u32 = 0x40_0000;
}

/// Those of `PageSetupDlg`.
mod setup {
    pub const LEAST: u32 = 0x1;
    pub const MARGINS: u32 = 0x2;
    pub const INCHES: u32 = 0x4;
    pub const MILLIMETERS: u32 = 0x8;
    pub const NO_MARGINS: u32 = 0x10;
    pub const NO_ORIENTATION: u32 = 0x100;
    pub const NO_PAPER: u32 = 0x200;
    pub const RETURN_DEFAULT: u32 = 0x400;
    pub const SHOW_HELP: u32 = 0x800;
    pub const HOOK: u32 = 0x2000;
    pub const TEMPLATE: u32 = 0x8000;
    pub const TEMPLATE_HANDLE: u32 = 0x2_0000;
}

/// The usual numbers of the controls.
mod id {
    pub const PROPERTIES: u64 = 0x401;
    pub const COLLATE: u64 = 0x411;
    pub const ALL: u64 = 0x420;
    pub const SELECTION: u64 = 0x421;
    pub const PAGES: u64 = 0x422;
    pub const UPRIGHT: u64 = 0x420;
    pub const LANDSCAPE: u64 = 0x421;
    pub const PRINTER: u64 = 0x473;
    pub const PAPER: u64 = 0x471;
    pub const FROM: u64 = 0x480;
    pub const TO: u64 = 0x481;
    pub const COPIES: u64 = 0x482;
    /// Left, top, right and bottom.
    pub const MARGINS: [u64; 4] = [0x483, 0x484, 0x485, 0x486];
}

const NONE: u64 = 0xFFFF;
const GROUP_BOX: u32 = 7;
const RADIO: u32 = 9 | ws::TAB_STOP;
const NUMBER: u32 = 0x2000;
const DROP_LIST: u32 = 0x3 | ws::VERTICAL_SCROLL | ws::TAB_STOP;
const ADD_LINE: u32 = 0x143;
const SELECTED: u32 = 0x147;
const SELECT: u32 = 0x14E;

/// The default printer, in the program's form and with its null.
fn printer(narrow: bool) -> Vec<u8> {
    let mut name = alloc::vec![0; 256];
    let mut size = name.len() as u32;
    // SAFETY: the size is what fits.
    if unsafe { GetDefaultPrinterA(name.as_mut_ptr(), &mut size) } == 0 {
        return Vec::new();
    }
    name.truncate(size as usize);
    match narrow {
        true => name,
        false => {
            let text = String::from_utf8_lossy(&name);
            text.encode_utf16().flat_map(u16::to_le_bytes).collect()
        }
    }
}

/// What `DocumentProperties` is asked for.
mod how {
    pub const WRITE: u32 = 2;
    pub const ASK: u32 = 4;
    pub const READ: u32 = 8;
}

fn ask_printer(owner: u64, target: *mut u8, source: *const u8, mode: u32, narrow: bool) -> i32 {
    let name = printer(narrow);
    if name.is_empty() {
        return -1;
    }
    // SAFETY: the name ends in a null, and both pointers have the size of some settings.
    unsafe {
        match narrow {
            true => DocumentPropertiesA(owner, 0, name.as_ptr(), target, source, mode),
            false => DocumentPropertiesW(owner, 0, name.as_ptr().cast(), target, source, mode),
        }
    }
}

/// The settings (`DEVMODE`), in the program's form.
#[derive(Clone)]
struct Settings {
    data: Vec<u8>,
    narrow: bool,
}

/// Where each number is, from the end of the first name.
mod at {
    pub const ORIENTATION: usize = 12;
    pub const PAPER: usize = 14;
    pub const LENGTH: usize = 16;
    pub const WIDTH: usize = 18;
    pub const COPIES: usize = 22;
    pub const COLLATE: usize = 36;
}

impl Settings {
    /// Those of a block of the program, or the usual ones.
    fn read(block: u64, narrow: bool) -> Option<Self> {
        // SAFETY: the block belongs to the program, and without one there is nothing to read.
        unsafe {
            if block == 0 {
                return Self::review(core::ptr::null(), narrow);
            }
            let settings = Self::review(GlobalLock(block) as *const u8, narrow);
            GlobalUnlock(block);
            settings
        }
    }

    /// The printer completes what is missing and corrects what it cannot do.
    unsafe fn review(source: *const u8, narrow: bool) -> Option<Self> {
        let size = ask_printer(0, core::ptr::null_mut(), source, 0, narrow);
        let mut data = alloc::vec![0; usize::try_from(size).ok().filter(|&size| size > 0)?];
        let mode = if source.is_null() {
            how::WRITE
        } else {
            how::WRITE | how::READ
        };
        ask_printer(0, data.as_mut_ptr(), source, mode, narrow);
        Some(Self { data, narrow })
    }

    fn place(&self, at: usize) -> usize {
        at + if self.narrow { 32 } else { 64 }
    }

    fn get(&self, at: usize) -> i16 {
        let at = self.place(at);
        i16::from_le_bytes([self.data[at], self.data[at + 1]])
    }

    fn set(&mut self, at: usize, value: i16) {
        let at = self.place(at);
        self.data[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn is_landscape(&self) -> bool {
        self.get(at::ORIENTATION) == 2
    }

    fn turn(&mut self, landscape: bool) {
        self.set(at::ORIENTATION, 1 + landscape as i16);
    }

    fn choose(&mut self, paper: &Paper) {
        self.set(at::PAPER, paper.number);
        self.set(at::LENGTH, paper.size.y as i16);
        self.set(at::WIDTH, paper.size.x as i16);
        // The printer puts the name of the paper.
        // SAFETY: they are whole.
        if let Some(new) = unsafe { Self::review(self.data.as_ptr(), self.narrow) } {
            *self = new;
        }
    }

    /// The size of the paper as it is going to be read, in tenths of a millimeter.
    fn paper(&self) -> Point {
        let (width, length) = (self.get(at::WIDTH) as i32, self.get(at::LENGTH) as i32);
        match self.is_landscape() {
            true => Point {
                x: length,
                y: width,
            },
            false => Point {
                x: width,
                y: length,
            },
        }
    }

    /// Leaves them in the block of the program, or in a new one.
    fn give(&self, block: &mut u64) {
        give_block(block, &self.data);
    }
}

fn give_block(block: &mut u64, data: &[u8]) {
    const MOVEABLE_ZERO: u32 = 0x42;
    // SAFETY: it is written in a block where it fits.
    unsafe {
        if *block != 0 && GlobalSize(*block) < data.len() {
            GlobalFree(core::mem::take(block));
        }
        if *block == 0 {
            *block = GlobalAlloc(MOVEABLE_ZERO, data.len());
        }
        let target = GlobalLock(*block) as *mut u8;
        if !target.is_null() {
            target.copy_from_nonoverlapping(data.as_ptr(), data.len());
            GlobalUnlock(*block);
        }
    }
}

/// `DEVNAMES`: the driver, the printer and its port, with where each one starts.
fn give_names(block: &mut u64, narrow: bool) {
    const HEAD: usize = 8;
    const DEFAULT: u16 = 1;
    let unit = if narrow { 1 } else { 2 };
    let encode = |text: &str| -> Vec<u8> {
        match narrow {
            true => text.bytes().chain([0]).collect(),
            false => wide(text).into_iter().flat_map(u16::to_le_bytes).collect(),
        }
    };
    let texts = [encode("winspool"), printer(narrow), encode("PORTPROMPT:")];
    let mut data = Vec::new();
    let mut place = HEAD;
    for text in &texts {
        data.extend(((place / unit) as u16).to_le_bytes());
        place += text.len();
    }
    data.extend(DEFAULT.to_le_bytes());
    data.extend(texts.concat());
    give_block(block, &data);
}

struct Paper {
    number: i16,
    /// In tenths of a millimeter.
    size: Point,
    name: Vec<u16>,
}

/// The papers the printer has.
fn papers() -> Vec<Paper> {
    const NUMBERS: u16 = 2;
    const SIZES: u16 = 3;
    const NAMES: u16 = 16;
    const ROOM: usize = 64;
    let name = printer(false);
    // SAFETY: each destination has the size that is asked for before.
    unsafe {
        let ask = |what: u16, target: *mut u8| {
            DeviceCapabilitiesW(name.as_ptr().cast(), 0, what, target, 0)
        };
        let count = ask(NUMBERS, core::ptr::null_mut()).max(0) as usize;
        let mut numbers = alloc::vec![0i16; count];
        let mut sizes = alloc::vec![Point::default(); count];
        let mut names = alloc::vec![0u16; count * ROOM];
        ask(NUMBERS, numbers.as_mut_ptr().cast());
        ask(SIZES, sizes.as_mut_ptr().cast());
        ask(NAMES, names.as_mut_ptr().cast());
        let all = numbers.into_iter().zip(sizes).zip(names.chunks(ROOM));
        all.map(|((number, size), name)| Paper {
            number,
            size,
            name: until_end(name).to_vec(),
        })
        .collect()
    }
}

/// The context the program asks for, if it asks for one.
fn make_context(flags: u32, settings: &Settings) -> u64 {
    let name = printer(settings.narrow);
    let (name, mode) = (name.as_ptr(), settings.data.as_ptr());
    let none = core::ptr::null();
    // SAFETY: the name ends in a null and the settings are whole.
    unsafe {
        match (
            flags & (flag::RETURN_CONTEXT | flag::RETURN_INFORMATION),
            settings.narrow,
        ) {
            (0, _) => 0,
            (_, true) => CreateDCA(none, name, 0, mode),
            (_, false) => CreateDCW(none, name, 0, mode),
        }
    }
}

// Printing.

/// What the user chooses, with either of the two functions.
struct Chosen {
    flags: u32,
    from: u32,
    to: u32,
    least: u32,
    most: u32,
    copies: u32,
    settings: Settings,
    hook: Option<Procedure>,
    /// The structure of the program.
    asked: u64,
    owner: u64,
}

fn start(dialog: u64, given: u64) {
    keep(dialog, given as *mut Chosen);
    let Some(chosen) = state::<Chosen>(dialog) else {
        return;
    };
    set_title(dialog, "Imprimir");
    let group = |text: &str, area: Rect| add(dialog, "Button", text, GROUP_BOX, area, NONE);
    group("Impresora", at(12, 8, 456, 64));
    label(dialog, "&Nombre:", at(24, 36, 60, 18));
    let list = add(
        dialog,
        "ComboBox",
        "",
        DROP_LIST,
        at(90, 32, 256, 120),
        id::PRINTER,
    );
    let name = printer(false);
    send(list, ADD_LINE, 0, name.as_ptr() as u64);
    send(list, SELECT, 0, 0);
    button(
        dialog,
        "&Propiedades…",
        at(356, 31, 100, 26),
        id::PROPERTIES,
    );

    group("Páginas", at(12, 82, 222, 116));
    let radio = |text: &str, area: Rect, id: u64, style: u32| {
        add(dialog, "Button", text, RADIO | style, area, id)
    };
    let all = radio("&Todas", at(24, 104, 190, 20), id::ALL, ws::GROUP);
    let part = radio("&Selección", at(24, 130, 190, 20), id::SELECTION, 0);
    let pages = radio("&De la", at(24, 158, 58, 20), id::PAGES, 0);
    let from = edit(dialog, at(86, 156, 48, 24), id::FROM, NUMBER | ws::GROUP);
    label(dialog, "&a la", at(142, 160, 30, 18));
    let to = edit(dialog, at(174, 156, 48, 24), id::TO, NUMBER);

    group("Copias", at(246, 82, 222, 116));
    label(dialog, "&Número de copias:", at(258, 108, 130, 18));
    let copies = edit(dialog, at(394, 104, 60, 24), id::COPIES, NUMBER);
    let collate = check_box(dialog, "&Intercalar", at(258, 140, 190, 20), id::COLLATE);

    button(dialog, "Imprimir", at(284, 210, 88, 26), OK);
    button(dialog, "Cancelar", at(380, 210, 88, 26), CANCEL);
    if chosen.flags & flag::SHOW_HELP != 0 {
        button(dialog, "Ay&uda", at(12, 210, 88, 26), HELP);
    }
    fit(dialog, 480, 248);

    let can_part = chosen.flags & flag::NO_SELECTION == 0;
    let can_pages = chosen.flags & flag::NO_PAGES == 0;
    enable(part, can_part);
    for control in [pages, from, to] {
        enable(control, can_pages);
    }
    let first = match chosen.flags {
        flags if flags & flag::SELECTION != 0 && can_part => part,
        flags if flags & flag::PAGES != 0 && can_pages => pages,
        _ => all,
    };
    check(first, true);
    if can_pages {
        for (control, number) in [(from, chosen.from), (to, chosen.to)] {
            if number != 0 && number != 0xFFFF {
                set_text(control, &units(&alloc::format!("{number}")));
            }
        }
    }
    set_text(copies, &units(&alloc::format!("{}", chosen.copies.max(1))));
    check(collate, chosen.flags & flag::COLLATE != 0);
    let makes_copies = chosen.flags & flag::PRINTER_COPIES == 0;
    enable(copies, makes_copies);
    enable(collate, makes_copies);
    // SAFETY: no lleva punteros.
    unsafe { SetFocus(item(dialog, OK)) };
}

fn number_in(control: u64) -> Option<u32> {
    String::from_utf16_lossy(&text_of(control))
        .trim()
        .parse()
        .ok()
}

fn accept(dialog: u64) {
    let Some(chosen) = state::<Chosen>(dialog) else {
        return;
    };
    const WAYS: u32 = flag::SELECTION | flag::PAGES | flag::CURRENT;
    let mut flags = chosen.flags & !(WAYS | flag::COLLATE | flag::TO_FILE);
    if is_checked(item(dialog, id::PAGES)) {
        let numbers = [id::FROM, id::TO].map(|id| number_in(item(dialog, id)));
        // With only the first one, it is that page.
        let (from, to) = match numbers {
            [Some(from), Some(to)] => (from.min(to), from.max(to)),
            [Some(one), None] | [None, Some(one)] => (one, one),
            [None, None] => {
                ask(dialog, "Escribe qué páginas quieres imprimir.", WARNING);
                return;
            }
        };
        let limits = chosen.least..=chosen.most;
        if chosen.most >= chosen.least && !(limits.contains(&from) && limits.contains(&to)) {
            let (least, most) = (chosen.least, chosen.most);
            let text = alloc::format!("Las páginas tienen que estar entre la {least} y la {most}.");
            ask(dialog, &text, WARNING);
            return;
        }
        flags |= flag::PAGES;
        (chosen.from, chosen.to) = (from, to);
    } else if is_checked(item(dialog, id::SELECTION)) {
        flags |= flag::SELECTION;
    }
    let copies = number_in(item(dialog, id::COPIES));
    let Some(copies) = copies.filter(|copies| (1..=9999).contains(copies)) else {
        ask(
            dialog,
            "El número de copias tiene que estar entre 1 y 9999.",
            WARNING,
        );
        return;
    };
    chosen.copies = copies;
    if is_checked(item(dialog, id::COLLATE)) {
        flags |= flag::COLLATE;
    }
    chosen.flags = flags;
    // SAFETY: no lleva punteros.
    unsafe { EndDialog(dialog, 1) };
}

fn show_properties(dialog: u64) {
    let Some(chosen) = state::<Chosen>(dialog) else {
        return;
    };
    let mut new = chosen.settings.clone();
    let (target, source) = (new.data.as_mut_ptr(), chosen.settings.data.as_ptr());
    let mode = how::WRITE | how::ASK | how::READ;
    let answer = ask_printer(dialog, target, source, mode, new.narrow);
    if answer == OK as i32 {
        chosen.settings = new;
    }
}

unsafe extern "system" fn procedure(dialog: u64, message: u32, w: u64, l: u64) -> u64 {
    if message == wm::INIT_DIALOG {
        start(dialog, l);
    }
    let Some(chosen) = state::<Chosen>(dialog) else {
        return 0;
    };
    if let Some(hook) = chosen.hook {
        let is_first = message == wm::INIT_DIALOG;
        let l = if is_first { chosen.asked } else { l };
        // SAFETY: it is the function the program has given.
        let done = unsafe { hook(dialog, message, w, l) };
        if done != 0 && !is_first {
            return done;
        }
    }
    match message {
        wm::COMMAND => {
            const CLICKED: u64 = 0;
            const EDITED: u64 = 0x300;
            match (w & 0xFFFF, w >> 16 & 0xFFFF) {
                (OK, CLICKED) => accept(dialog),
                // SAFETY: no lleva punteros.
                (CANCEL, CLICKED) => _ = unsafe { EndDialog(dialog, 0) },
                (HELP, CLICKED) => ask_help(chosen.owner, chosen.asked),
                (id::PROPERTIES, CLICKED) => show_properties(dialog),
                // Writing a page chooses that option.
                (id::FROM | id::TO, EDITED) => {
                    // SAFETY: no lleva punteros.
                    let writes = unsafe { GetFocus() } == l;
                    if writes {
                        for id in [id::ALL, id::SELECTION, id::PAGES] {
                            check(item(dialog, id), id == id::PAGES);
                        }
                    }
                }
                _ => return 0,
            }
            1
        }
        wm::DESTROY => {
            forget(dialog);
            0
        }
        _ => 0,
    }
}

unsafe fn print(asked: *mut Print, narrow: bool) -> i32 {
    const DEFAULT_FAILURE: u32 = 0x1003;
    set(0);
    let Some(given) = (unsafe { asked.as_mut() }) else {
        return fail(STRUCT_SIZE);
    };
    if given.size as usize != size_of::<Print>() {
        return fail(STRUCT_SIZE);
    }
    let returns_default = given.flags & flag::RETURN_DEFAULT != 0;
    if returns_default && (given.mode != 0 || given.names != 0) {
        return fail(DEFAULT_FAILURE);
    }
    let Some(mut settings) = Settings::read(given.mode, narrow) else {
        return fail(NO_DEFAULT_PRINTER);
    };
    if given.flags & flag::SETUP != 0 && !returns_default {
        let mut page = Setup::new(setup::NO_MARGINS, settings.clone(), given.owner);
        match page.open(&Source::Own) {
            1 => settings = page.settings,
            -1 => return fail(DIALOG_FAILURE),
            _ => return 0,
        }
    } else if !returns_default {
        let loaded = given.flags & flag::TEMPLATE_HANDLE != 0;
        let source = unsafe {
            Source::read(
                given.flags,
                (flag::TEMPLATE, flag::TEMPLATE_HANDLE),
                if loaded { given.loaded } else { given.instance },
                given.template,
                narrow,
            )
        };
        let mut chosen = Chosen {
            flags: given.flags,
            from: given.from as u32,
            to: given.to as u32,
            least: given.least as u32,
            most: given.most as u32,
            copies: given.copies as u32,
            settings,
            hook: given.hook.filter(|_| given.flags & flag::HOOK != 0),
            asked: asked as u64,
            owner: given.owner,
        };
        let parameter = &raw mut chosen as u64;
        match source.open(given.owner, PLAIN, open_procedure(&source), parameter, true) {
            1 => {}
            -1 => return fail(DIALOG_FAILURE),
            _ => return 0,
        }
        given.flags = chosen.flags;
        (given.from, given.to) = (chosen.from as u16, chosen.to as u16);
        given.copies = chosen.copies as u16;
        settings = chosen.settings;
    }
    // The program makes the copies: what the settings say is only one.
    settings.set(at::COPIES, 1);
    settings.set(at::COLLATE, (given.flags & flag::COLLATE != 0) as i16);
    settings.give(&mut given.mode);
    give_names(&mut given.names, narrow);
    given.context = make_context(given.flags, &settings);
    1
}

/// With a template of the program, the controls are already there.
fn open_procedure(source: &Source) -> Procedure {
    unsafe extern "system" fn foreign(dialog: u64, message: u32, w: u64, l: u64) -> u64 {
        if message == wm::INIT_DIALOG {
            mark_foreign(dialog);
        }
        unsafe { procedure(dialog, message, w, l) }
    }
    match source.is_foreign() {
        true => foreign,
        false => procedure,
    }
}

pub unsafe extern "system" fn PrintDlgW(asked: *mut Print) -> i32 {
    unsafe { print(asked, false) }
}

pub unsafe extern "system" fn PrintDlgA(asked: *mut Print) -> i32 {
    unsafe { print(asked, true) }
}

/// This one gives an `HRESULT`, and what the user has done goes in the structure.
unsafe fn print_ex(asked: *mut PrintEx, narrow: bool) -> i32 {
    const INVALID: i32 = 0x8007_0057_u32 as i32;
    const E_FAIL: i32 = 0x8000_4005_u32 as i32;
    const CANCELLED: u32 = 0;
    const PRINTED: u32 = 1;
    set(0);
    let Some(given) = (unsafe { asked.as_mut() }) else {
        return INVALID;
    };
    // SAFETY: it only looks at whether the window exists.
    let has_owner = unsafe { IsWindow(given.owner) } != 0;
    if given.size as usize != size_of::<PrintEx>() || !has_owner {
        return INVALID;
    }
    let can_pages = given.flags & flag::NO_PAGES == 0;
    if can_pages && (given.most_ranges == 0 || given.range.is_null()) {
        return INVALID;
    }
    given.result = CANCELLED;
    let Some(mut settings) = Settings::read(given.mode, narrow) else {
        set(NO_DEFAULT_PRINTER);
        return E_FAIL;
    };
    if given.flags & flag::RETURN_DEFAULT == 0 {
        // SAFETY: the program says how many there are.
        let first = match can_pages && given.ranges > 0 {
            true => unsafe { *given.range },
            false => [0; 2],
        };
        let mut chosen = Chosen {
            flags: given.flags,
            from: first[0],
            to: first[1],
            least: given.least,
            most: given.most,
            copies: given.copies,
            settings,
            hook: None,
            asked: asked as u64,
            owner: given.owner,
        };
        let parameter = &raw mut chosen as u64;
        match run(given.owner, PLAIN, procedure, parameter) {
            1 => given.result = PRINTED,
            -1 => return E_FAIL,
            _ => return 0,
        }
        given.flags = chosen.flags;
        given.copies = chosen.copies;
        if chosen.flags & flag::PAGES != 0 {
            given.ranges = 1;
            // SAFETY: at least one fits.
            unsafe { *given.range = [chosen.from, chosen.to] };
        }
        settings = chosen.settings;
    }
    settings.set(at::COPIES, 1);
    settings.set(at::COLLATE, (given.flags & flag::COLLATE != 0) as i16);
    settings.give(&mut given.mode);
    give_names(&mut given.names, narrow);
    given.context = make_context(given.flags, &settings);
    0
}

pub unsafe extern "system" fn PrintDlgExW(asked: *mut PrintEx) -> i32 {
    unsafe { print_ex(asked, false) }
}

pub unsafe extern "system" fn PrintDlgExA(asked: *mut PrintEx) -> i32 {
    unsafe { print_ex(asked, true) }
}

// Page setup.

struct Setup {
    flags: u32,
    settings: Settings,
    papers: Vec<Paper>,
    /// Left, top, right and bottom, in the units of the program.
    margins: [i32; 4],
    least: [i32; 4],
    hook: Option<Procedure>,
    asked: u64,
    owner: u64,
}

impl Setup {
    fn new(flags: u32, settings: Settings, owner: u64) -> Self {
        Self {
            flags,
            settings,
            papers: papers(),
            margins: [0; 4],
            least: [0; 4],
            hook: None,
            asked: 0,
            owner,
        }
    }

    fn open(&mut self, source: &Source) -> i64 {
        let parameter = &raw mut *self as u64;
        let act = if source.is_foreign() {
            foreign_setup
        } else {
            setup_procedure
        };
        source.open(self.owner, PLAIN, act, parameter, true)
    }

    fn is_metric(&self) -> bool {
        self.flags & setup::MILLIMETERS != 0
    }

    /// From tenths of a millimeter to the units of the program.
    fn convert(&self, tenths: i32) -> i32 {
        match self.is_metric() {
            true => tenths * 10,
            false => (tenths * 1000 + 127) / 254,
        }
    }

    /// Of the units of the program: hundredths of a millimeter or thousandths of an inch.
    fn write(&self, value: i32) -> String {
        let (whole, digits) = if self.is_metric() {
            (100, 2)
        } else {
            (1000, 3)
        };
        let text = alloc::format!("{},{:0digits$}", value / whole, value % whole);
        text.trim_end_matches('0').trim_end_matches(',').into()
    }

    fn read(&self, text: &str) -> Option<i32> {
        let text = text.trim().replace(',', ".");
        let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
        let digits = if self.is_metric() { 2 } else { 3 };
        let whole: i32 = if whole.is_empty() {
            0
        } else {
            whole.parse().ok()?
        };
        if text.is_empty() || !(0..=1000).contains(&whole) {
            return None;
        }
        let mut value = whole;
        let mut part = part.chars();
        for _ in 0..digits {
            value = value * 10 + part.next().map_or(Some(0), |c| c.to_digit(10))? as i32;
        }
        Some(value)
    }
}

fn start_setup(dialog: u64, given: u64) {
    keep(dialog, given as *mut Setup);
    let Some(state) = state::<Setup>(dialog) else {
        return;
    };
    set_title(dialog, "Configurar página");
    let has_margins = state.flags & setup::NO_MARGINS == 0;
    let group = |text: &str, area: Rect| add(dialog, "Button", text, GROUP_BOX, area, NONE);
    group("Papel", at(12, 8, 396, 64));
    label(dialog, "&Tamaño:", at(24, 36, 70, 18));
    let list = add(
        dialog,
        "ComboBox",
        "",
        DROP_LIST,
        at(100, 32, 296, 220),
        id::PAPER,
    );
    for paper in &state.papers {
        let (width, height) = (paper.size.x, paper.size.y);
        let size = alloc::format!(" ({} × {} mm)", width as f32 / 10.0, height as f32 / 10.0);
        let line: Vec<u16> = paper.name.iter().copied().chain(wide(&size)).collect();
        send(list, ADD_LINE, 0, line.as_ptr() as u64);
    }
    let number = state.settings.get(at::PAPER);
    let current = state.papers.iter().position(|paper| paper.number == number);
    if let Some(current) = current {
        send(list, SELECT, current as u64, 0);
    }
    enable(list, state.flags & setup::NO_PAPER == 0);

    group("Orientación", at(12, 82, 134, 92));
    let radio = |text: &str, area: Rect, id: u64, style: u32| {
        add(dialog, "Button", text, RADIO | style, area, id)
    };
    let upright = radio("&Vertical", at(24, 106, 110, 20), id::UPRIGHT, ws::GROUP);
    let across = radio("&Horizontal", at(24, 134, 110, 20), id::LANDSCAPE, 0);
    let landscape = state.settings.is_landscape();
    check(upright, !landscape);
    check(across, landscape);
    for control in [upright, across] {
        enable(control, state.flags & setup::NO_ORIENTATION == 0);
    }

    let unit = if state.is_metric() {
        "milímetros"
    } else {
        "pulgadas"
    };
    group(&alloc::format!("Márgenes ({unit})"), at(158, 82, 250, 92));
    let names = ["&Izquierdo:", "&Superior:", "&Derecho:", "In&ferior:"];
    let places = [(170, 108), (170, 138), (290, 108), (290, 138)];
    for (side, (name, (x, y))) in names.into_iter().zip(places).enumerate() {
        label(dialog, name, at(x, y + 3, 64, 18));
        let first = if side == 0 { ws::GROUP } else { 0 };
        let control = edit(dialog, at(x + 64, y, 46, 24), id::MARGINS[side], first);
        if has_margins {
            set_text(control, &units(&state.write(state.margins[side])));
        }
        enable(control, has_margins);
    }
    button(dialog, "Aceptar", at(224, 186, 88, 26), OK);
    button(dialog, "Cancelar", at(320, 186, 88, 26), CANCEL);
    if state.flags & setup::SHOW_HELP != 0 {
        button(dialog, "Ay&uda", at(12, 186, 88, 26), HELP);
    }
    fit(dialog, 420, 224);
}

fn accept_setup(dialog: u64) {
    let Some(state) = state::<Setup>(dialog) else {
        return;
    };
    let mut settings = state.settings.clone();
    let line = send(item(dialog, id::PAPER), SELECTED, 0, 0) as i32;
    if let Some(paper) = usize::try_from(line)
        .ok()
        .and_then(|at| state.papers.get(at))
    {
        settings.choose(paper);
    }
    settings.turn(is_checked(item(dialog, id::LANDSCAPE)));
    if state.flags & setup::NO_MARGINS == 0 {
        let paper = settings.paper();
        let mut margins = [0; 4];
        for (margin, (id, least)) in margins
            .iter_mut()
            .zip(id::MARGINS.into_iter().zip(state.least))
        {
            let control = item(dialog, id);
            let read = state.read(&String::from_utf16_lossy(&text_of(control)));
            let Some(value) = read.filter(|&value| value >= least) else {
                let text = match read {
                    Some(_) => "La impresora no llega a unos márgenes tan pequeños.",
                    None => "Los márgenes tienen que ser números.",
                };
                ask(dialog, text, WARNING);
                // SAFETY: no lleva punteros.
                unsafe { SetFocus(control) };
                return;
            };
            *margin = value;
        }
        let fits = |first: i32, last: i32, size: i32| first + last < state.convert(size);
        if !fits(margins[0], margins[2], paper.x) || !fits(margins[1], margins[3], paper.y) {
            ask(dialog, "Los márgenes no dejan sitio en el papel.", WARNING);
            return;
        }
        state.margins = margins;
    }
    state.settings = settings;
    // SAFETY: no lleva punteros.
    unsafe { EndDialog(dialog, 1) };
}

unsafe extern "system" fn foreign_setup(dialog: u64, message: u32, w: u64, l: u64) -> u64 {
    if message == wm::INIT_DIALOG {
        mark_foreign(dialog);
    }
    unsafe { setup_procedure(dialog, message, w, l) }
}

unsafe extern "system" fn setup_procedure(dialog: u64, message: u32, w: u64, l: u64) -> u64 {
    if message == wm::INIT_DIALOG {
        start_setup(dialog, l);
    }
    let Some(state) = state::<Setup>(dialog) else {
        return 0;
    };
    if let Some(hook) = state.hook {
        let is_first = message == wm::INIT_DIALOG;
        let l = if is_first { state.asked } else { l };
        // SAFETY: it is the function the program has given.
        let done = unsafe { hook(dialog, message, w, l) };
        if done != 0 && !is_first {
            return done;
        }
    }
    match (message, w & 0xFFFF, w >> 16 & 0xFFFF) {
        (wm::COMMAND, OK, 0) => accept_setup(dialog),
        // SAFETY: no lleva punteros.
        (wm::COMMAND, CANCEL, 0) => _ = unsafe { EndDialog(dialog, 0) },
        (wm::COMMAND, HELP, 0) => ask_help(state.owner, state.asked),
        (wm::DESTROY, ..) => {
            forget(dialog);
            return 0;
        }
        _ => return wm::INIT_DIALOG.eq(&message) as u64,
    }
    1
}

/// Whether the system measures in millimeters.
fn is_metric() -> bool {
    const USER: u32 = 0x400;
    const MEASURE: u32 = 0xD;
    const METRIC: u16 = b'0' as u16;
    let mut text = [0; 4];
    // SAFETY: what is stated fits.
    unsafe { GetLocaleInfoW(USER, MEASURE, text.as_mut_ptr(), text.len() as i32) };
    text[0] == METRIC
}

unsafe fn page_setup(asked: *mut Page, narrow: bool) -> i32 {
    const DEFAULT_FAILURE: u32 = 0x1003;
    set(0);
    let Some(given) = (unsafe { asked.as_mut() }) else {
        return fail(STRUCT_SIZE);
    };
    if given.size as usize != size_of::<Page>() {
        return fail(STRUCT_SIZE);
    }
    let returns_default = given.flags & setup::RETURN_DEFAULT != 0;
    if returns_default && (given.mode != 0 || given.names != 0) {
        return fail(DEFAULT_FAILURE);
    }
    let Some(settings) = Settings::read(given.mode, narrow) else {
        return fail(NO_DEFAULT_PRINTER);
    };
    if given.flags & (setup::INCHES | setup::MILLIMETERS) == 0 {
        given.flags |= if is_metric() {
            setup::MILLIMETERS
        } else {
            setup::INCHES
        };
    }
    let sides = |area: &Rect| [area.left, area.top, area.right, area.bottom];
    let mut state = Setup::new(given.flags, settings, given.owner);
    state.margins = match given.flags & setup::MARGINS {
        // An inch, as in Windows.
        0 => [if state.is_metric() { 2500 } else { 1000 }; 4],
        _ => sides(&given.margins),
    };
    if given.flags & setup::LEAST != 0 {
        state.least = sides(&given.least);
    }
    state.hook = given.hook.filter(|_| given.flags & setup::HOOK != 0);
    state.asked = asked as u64;
    if !returns_default {
        let loaded = given.flags & setup::TEMPLATE_HANDLE != 0;
        let source = unsafe {
            Source::read(
                given.flags,
                (setup::TEMPLATE, setup::TEMPLATE_HANDLE),
                if loaded { given.loaded } else { given.instance },
                given.template,
                narrow,
            )
        };
        match state.open(&source) {
            1 => {}
            -1 => return fail(DIALOG_FAILURE),
            _ => return 0,
        }
    }
    let paper = state.settings.paper();
    given.paper = Point {
        x: state.convert(paper.x),
        y: state.convert(paper.y),
    };
    let area = |[left, top, right, bottom]: [i32; 4]| Rect {
        left,
        top,
        right,
        bottom,
    };
    (given.margins, given.least) = (area(state.margins), area(state.least));
    state.settings.give(&mut given.mode);
    give_names(&mut given.names, narrow);
    1
}

pub unsafe extern "system" fn PageSetupDlgW(asked: *mut Page) -> i32 {
    unsafe { page_setup(asked, false) }
}

pub unsafe extern "system" fn PageSetupDlgA(asked: *mut Page) -> i32 {
    unsafe { page_setup(asked, true) }
}
