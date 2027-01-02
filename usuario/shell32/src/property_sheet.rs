//! The properties window of a file, a folder, a disk or several of them, with the sheet from
//! `comctl32.dll`.

use crate::info::{FileInfo, SHGetFileInfoW, shown_name};
use crate::items::Found;
use crate::lazy::lazy;
use crate::operation::{DIRECTORY, REPARSE, full, split, within};
use crate::page_handlers::Handlers;
use crate::text::*;
use crate::wininet::dates::{FileTimeToSystemTime, SystemTime};
use crate::words::StrFormatByteSizeW;
use crate::{bin, drive, effective_page, link, security_page};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        parameter: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn FindClose(search: u64) -> i32;
    fn FindFirstFileW(path: *const u16, target: *mut Found) -> u64;
    fn FindNextFileW(search: u64, target: *mut Found) -> i32;
    fn GetDiskFreeSpaceExW(
        path: *const u16,
        usable: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    fn GetFileAttributesExW(path: *const u16, level: u32, target: *mut Details) -> i32;
    fn GetTickCount64() -> u64;
    fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
    fn SystemTimeToTzSpecificLocalTime(
        zone: u64,
        time: *const SystemTime,
        local: *mut SystemTime,
    ) -> i32;
}

lazy! { c"user32.dll":
    fn DestroyIcon(icon: u64) -> i32;
    fn EnableWindow(window: u64, enable: i32) -> i32;
    fn GetDlgItem(dialog: u64, id: i32) -> u64;
    fn GetParent(window: u64) -> u64;
    fn KillTimer(window: u64, id: u64) -> i32;
    fn SendDlgItemMessageW(dialog: u64, id: i32, message: u32, wparam: u64, lparam: u64) -> i64;
    fn SendMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> i64;
    fn SetDlgItemTextW(dialog: u64, id: i32, text: *const u16) -> i32;
    fn SetForegroundWindow(window: u64) -> i32;
    fn SetTimer(window: u64, id: u64, period: u32, routine: u64) -> u64;
    fn GetWindowLongPtrW(window: u64, index: i32) -> i64;
    fn SetWindowLongPtrW(window: u64, index: i32, value: i64) -> i64;
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CoInitialize(reserved: u64) -> i32;
    fn CoUninitialize();
}

lazy! { c"comctl32.dll":
    fn CreatePropertySheetPageW(page: *const Page) -> u64;
    fn PropertySheetW(data: *const Sheet) -> i64;
}

/// `FILETIME`: the low half first.
type Time = [u32; 2];

/// `WIN32_FILE_ATTRIBUTE_DATA`.
#[repr(C)]
#[derive(Default)]
struct Details {
    attributes: u32,
    created: Time,
    accessed: Time,
    modified: Time,
    /// The high half first.
    size: [u32; 2],
}

type Procedure = unsafe extern "system" fn(u64, u32, u64, i64) -> i64;

/// `PROPSHEETPAGEW`, the part that all versions have.
#[repr(C)]
pub struct Page {
    size: u32,
    flags: u32,
    instance: u64,
    template: *const u32,
    icon: u64,
    title: *const u16,
    procedure: Procedure,
    pub parameter: u64,
    callback: u64,
    users: u64,
}

impl Page {
    /// The template and the title have to last as long as the sheet.
    fn new(template: &[u32], title: &[u16], procedure: Procedure, parameter: u64) -> Self {
        const TEMPLATE_IN_MEMORY: u32 = 1;
        const WITH_TITLE: u32 = 8;
        Self {
            size: size_of::<Self>() as u32,
            flags: TEMPLATE_IN_MEMORY | WITH_TITLE,
            instance: 0,
            template: template.as_ptr(),
            icon: 0,
            title: title.as_ptr(),
            procedure,
            parameter,
            callback: 0,
            users: 0,
        }
    }
}

/// `PROPSHEETHEADERW`.
#[repr(C)]
pub struct Sheet {
    size: u32,
    flags: u32,
    parent: u64,
    instance: u64,
    icon: u64,
    caption: *const u16,
    count: u32,
    start: u64,
    pages: *const u64,
    callback: u64,
    pictures: [u64; 3],
}

const READ_ONLY: u32 = 1;
const HIDDEN: u32 = 2;
const NORMAL: u32 = 0x80;

/// The state of a box that is neither checked nor unchecked.
const HALF: i64 = 2;

mod id {
    pub const ICON: i32 = 101;
    pub const NAME: i32 = 102;
    pub const KIND: i32 = 103;
    pub const PLACE: i32 = 104;
    pub const SIZE: i32 = 105;
    pub const EXTRA_LABEL: i32 = 106;
    pub const EXTRA: i32 = 107;
    pub const CREATED: i32 = 108;
    pub const MODIFIED: i32 = 109;
    pub const ACCESSED: i32 = 110;
    pub const READ_ONLY: i32 = 111;
    pub const HIDDEN: i32 = 112;
    pub const REASON: i32 = 113;
}

/// What has been counted of a folder so far.
#[derive(Default)]
struct Count {
    pending: Vec<Vec<u16>>,
    bytes: u64,
    files: u64,
    folders: u64,
}

struct State {
    /// Each one with its attributes.
    all: Vec<(Vec<u16>, u32)>,
    count: Count,
}

impl Count {
    /// Counts what is directly in one of the pending folders.
    fn advance(&mut self) {
        let Some(folder) = self.pending.pop() else {
            return;
        };
        let mut found = Found::new();
        // SAFETY: the text ends in a null and `found` has the size of the structure.
        unsafe {
            let pattern = terminated(&within(&folder, &[b'*' as u16]));
            let search = FindFirstFileW(pattern.as_ptr(), &mut found);
            if search == u64::MAX {
                return; // it cannot be read: the rest is counted
            }
            loop {
                let name = found.name();
                if found.attributes & DIRECTORY == 0 {
                    self.files += 1;
                    self.bytes += ((found.size[0] as u64) << 32) | found.size[1] as u64;
                } else if !matches!(name, [DOT] | [DOT, DOT]) {
                    self.folders += 1;
                    // What is on the other side of a link is not in this folder.
                    if found.attributes & REPARSE == 0 {
                        self.pending.push(within(&folder, name));
                    }
                }
                if FindNextFileW(search, &mut found) == 0 {
                    break;
                }
            }
            FindClose(search);
        }
    }

    /// What has been counted goes in that control.
    fn show(&self, dialog: u64, control: i32) {
        set_text(dialog, id::SIZE, &size_text(self.bytes));
        let count = |number, one: &str, many: &str| match number {
            1 => format!("1 {one}"),
            _ => format!("{} {many}", grouped(number)),
        };
        let files = count(self.files, "archivo", "archivos");
        let folders = count(self.folders, "carpeta", "carpetas");
        set_text(dialog, control, &wide(&format!("{files}, {folders}")));
    }
}

/// A number with its thousands separators.
fn grouped(number: u64) -> String {
    let digits = format!("{number}");
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    text
}

pub fn short_size(bytes: u64) -> Vec<u16> {
    let mut text = [0; 64];
    // SAFETY: the available room is stated.
    unsafe { StrFormatByteSizeW(bytes as i64, text.as_mut_ptr(), text.len() as u32) };
    let text = until_end(&text).iter();
    text.map(|&c| if c == DOT { b',' as u16 } else { c })
        .collect()
}

fn size_text(bytes: u64) -> Vec<u16> {
    if bytes < 1024 {
        return short_size(bytes); // these are already the bytes
    }
    let all = wide(&format!(" ({} bytes)", grouped(bytes)));
    [short_size(bytes), all].concat()
}

fn until_end(text: &[u16]) -> &[u16] {
    let end = text.iter().position(|&c| c == 0);
    &text[..end.unwrap_or(text.len())]
}

/// Local date and time. Empty if the disk does not store it.
fn date_text(time: &Time) -> Vec<u16> {
    const DAYS: [&str; 7] = [
        "domingo",
        "lunes",
        "martes",
        "miércoles",
        "jueves",
        "viernes",
        "sábado",
    ];
    const MONTHS: [&str; 12] = [
        "enero",
        "febrero",
        "marzo",
        "abril",
        "mayo",
        "junio",
        "julio",
        "agosto",
        "septiembre",
        "octubre",
        "noviembre",
        "diciembre",
    ];
    if *time == [0; 2] {
        return Vec::new();
    }
    let whole = time[0] as u64 | (time[1] as u64) << 32;
    let (mut parts, mut t) = (SystemTime::default(), SystemTime::default());
    // SAFETY: the pointers are valid; without a zone, the user's is used.
    let done = unsafe {
        FileTimeToSystemTime(&whole, &mut parts) != 0
            && SystemTimeToTzSpecificLocalTime(0, &parts, &mut t) != 0
    };
    if !done {
        return Vec::new();
    }
    let day = DAYS[t.week_day as usize % 7];
    let month = MONTHS[(t.month as usize + 11) % 12];
    wide(&format!(
        "{day}, {} de {month} de {}, {}:{:02}:{:02}",
        t.day, t.year, t.hour, t.minute, t.second
    ))
}

pub fn set_text(dialog: u64, control: i32, text: &[u16]) {
    // SAFETY: the text ends in a null.
    unsafe { SetDlgItemTextW(dialog, control, terminated(text).as_ptr()) };
}

/// Whether a box is checked. Nothing if it is so in some and not in others.
fn is_checked(dialog: u64, control: i32) -> Option<bool> {
    const GET_CHECK: u32 = 0xF0;
    // SAFETY: no lleva punteros.
    match unsafe { SendDlgItemMessageW(dialog, control, GET_CHECK, 0, 0) } {
        HALF => None,
        checked => Some(checked != 0),
    }
}

/// Its name. In the Recycle Bin, the one it had.
fn own_name(path: &[u16]) -> Vec<u16> {
    match bin::about(path) {
        Some(deleted) => deleted.name().to_vec(),
        None => shown_name(path),
    }
}

fn details(path: &[u16]) -> Option<Details> {
    let mut details = Details::default();
    // SAFETY: the text ends in a null and level 0 is that structure.
    let done = unsafe { GetFileAttributesExW(terminated(path).as_ptr(), 0, &mut details) };
    (done != 0).then_some(details)
}

// --- The page ---

/// A control: its class, style, place in dialog units (which follow the font), number and text.
pub type Control<'a> = (u16, u32, [u16; 4], i32, &'a str);

/// The controls of the first page. Several things have no dates.
fn template(are_several: bool) -> Vec<u32> {
    const BORDER: u32 = 0x80_0000;
    const TAB_STOP: u32 = 0x1_0000;
    const BUTTON: u16 = 0x80;
    const EDIT: u16 = 0x81;
    const STATIC: u16 = 0x82;
    /// Read-only, and it scrolls if it does not fit: this way it can be copied.
    const FIELD: u32 = 0x800 | 0x80 | TAB_STOP;
    const SHOWS_ICON: u32 = 3;
    const LINE: u32 = 0x10;
    const ENDS_IN_DOTS: u32 = 0x4000 | 0x80; // and without underlined letters
    const CHECK: u32 = 3 | TAB_STOP;
    const NONE: i32 = 0xFFFF;
    let line = |y| (STATIC, LINE, [8, y, 211, 1], NONE, "");
    let label = |y, text| (STATIC, 0, [8, y, 50, 10], NONE, text);
    let value = |y, id| (STATIC, ENDS_IN_DOTS, [60, y, 159, 10], id, "");
    let mut controls: Vec<Control> = Vec::from([
        (STATIC, SHOWS_ICON, [8, 7, 21, 20], id::ICON, ""),
        (EDIT, FIELD | BORDER, [60, 10, 159, 14], id::NAME, ""),
        line(34),
        label(42, "Tipo:"),
        value(42, id::KIND),
        label(56, "Ubicación:"),
        (EDIT, FIELD, [58, 56, 161, 10], id::PLACE, ""),
        label(70, "Tamaño:"),
        value(70, id::SIZE),
        (STATIC, 0, [8, 84, 50, 10], id::EXTRA_LABEL, ""),
        value(84, id::EXTRA),
    ]);
    let mut y = 86;
    if !are_several {
        controls.extend([
            line(100),
            label(108, "Creado:"),
            value(108, id::CREATED),
            label(122, "Modificado:"),
            value(122, id::MODIFIED),
            label(136, "Último acceso:"),
            value(136, id::ACCESSED),
        ]);
        y = 152;
    }
    let area = |x| [x, y + 7, 70, 12];
    controls.extend([
        line(y),
        label(y + 8, "Atributos:"),
        (BUTTON, CHECK, area(60), id::READ_ONLY, "Solo lectura"),
        (BUTTON, CHECK, area(140), id::HIDDEN, "Oculto"),
        line(y + 26),
        (STATIC, 0, [8, y + 30, 211, 18], id::REASON, ""),
    ]);
    page_template(&controls)
}

const CHILD: u32 = 0x5000_0000; // and visible

/// `DLGTEMPLATE` of a page with those controls.
pub fn page_template(controls: &[Control]) -> Vec<u32> {
    template_of(CHILD, "", [227, 200], controls)
}

/// The one of a window of its own.
pub fn dialog_template(title: &str, size: [u16; 2], controls: &[Control]) -> Vec<u32> {
    /// With title, its button to close, a thin border and in the middle of its owner.
    const WINDOW: u32 = 0x90C8_0880;
    template_of(WINDOW, title, size, controls)
}

fn template_of(style: u32, title: &str, size: [u16; 2], controls: &[Control]) -> Vec<u32> {
    const FONT: u32 = 0x40;
    let mut data: Vec<u16> = Vec::new();
    let style = style | FONT;
    data.extend([style as u16, (style >> 16) as u16, 0, 0]);
    // How many controls, position, size, menu, class and title.
    data.extend([controls.len() as u16, 0, 0, size[0], size[1], 0, 0]);
    data.extend(terminated(&wide(title)));
    data.push(8);
    data.extend(terminated(&wide("MS Shell Dlg")));
    for &(class, style, place, id, text) in controls {
        data.resize(data.len().next_multiple_of(2), 0);
        let style = style | CHILD;
        data.extend([style as u16, (style >> 16) as u16, 0, 0]);
        data.extend(place);
        data.extend([id as u16, 0xFFFF, class]);
        data.extend(terminated(&wide(text)));
        data.push(0);
    }
    data.resize(data.len().next_multiple_of(2), 0);
    let pairs = data.as_chunks::<2>().0.iter();
    pairs
        .map(|pair| pair[0] as u32 | (pair[1] as u32) << 16)
        .collect()
}

const TIMER: u64 = 1;
/// `DWLP_USER`: what each dialog stores.
pub const OWN: i32 = 16;

/// Its icon and the name of its kind.
fn show_kind(dialog: u64, path: &[u16]) -> Vec<u16> {
    const ICON_AND_KIND: u32 = 0x500;
    const SET_ICON: u32 = 0x170;
    let mut information = FileInfo::new();
    // SAFETY: the text ends in a null, and the icon becomes owned here.
    unsafe {
        let size = size_of::<FileInfo>() as u32;
        let text = terminated(path);
        SHGetFileInfoW(text.as_ptr(), 0, &mut information, size, ICON_AND_KIND);
        SendDlgItemMessageW(dialog, id::ICON, SET_ICON, information.icon, 0);
    }
    let kind = until_end(&information.kind).to_vec();
    set_text(dialog, id::KIND, &kind);
    kind
}

/// Marks the attributes that they have.
fn show_attributes(dialog: u64, all: &[(Vec<u16>, u32)]) {
    const SET_CHECK: u32 = 0xF1;
    const SET_STYLE: u32 = 0xF4;
    const THREE_STATES: u64 = 6;
    // Nothing is changed on what is in the Recycle Bin.
    let is_enabled = all.iter().all(|(path, _)| bin::about(path).is_none());
    for (control, attribute) in [(id::READ_ONLY, READ_ONLY), (id::HIDDEN, HIDDEN)] {
        let with = all.iter().filter(|(_, own)| own & attribute != 0).count();
        let checked = match with {
            0 => 0,
            with if with == all.len() => 1,
            _ => HALF as u64,
        };
        // SAFETY: no lleva punteros.
        unsafe {
            if checked == HALF as u64 {
                SendDlgItemMessageW(dialog, control, SET_STYLE, THREE_STATES, 0);
            }
            SendDlgItemMessageW(dialog, control, SET_CHECK, checked, 0);
            EnableWindow(GetDlgItem(dialog, control), is_enabled as i32);
        }
    }
}

/// Counting is done in short turns, so that the window responds even if there is a lot.
fn start_counting(dialog: u64) {
    // SAFETY: it carries no pointers.
    unsafe { SetTimer(dialog, TIMER, 10, 0) };
}

fn size_of_file(found: &Details) -> u64 {
    ((found.size[0] as u64) << 32) | found.size[1] as u64
}

/// The folder where it is. In the Recycle Bin, the one where it was.
fn own_folder(path: &[u16]) -> Vec<u16> {
    match bin::about(path) {
        Some(deleted) => deleted.folder().to_vec(),
        None => split(path).0.to_vec(),
    }
}

/// What several things have in common, and what they add up to.
fn start_several(dialog: u64, state: &mut State) {
    let Some(((first, _), rest)) = state.all.split_first() else {
        return;
    };
    let kind = show_kind(dialog, first);
    let kind_of = |path: &[u16]| {
        const KIND: u32 = 0x400;
        let (mut information, text) = (FileInfo::new(), terminated(path));
        let size = size_of::<FileInfo>() as u32;
        // SAFETY: the text ends in a null and the size is the right one.
        unsafe { SHGetFileInfoW(text.as_ptr(), 0, &mut information, size, KIND) };
        until_end(&information.kind).to_vec()
    };
    let text = match rest.iter().all(|(path, _)| kind_of(path) == kind) {
        true => [wide("Todos de tipo "), kind].concat(),
        false => wide("Varios tipos"),
    };
    set_text(dialog, id::KIND, &text);
    let folder = own_folder(first);
    let text = match rest.iter().all(|(path, _)| own_folder(path) == folder) {
        true => [wide("Todos en "), folder].concat(),
        false => wide("Varias carpetas"),
    };
    set_text(dialog, id::PLACE, &text);
    for (path, attributes) in &mut state.all {
        let Some(found) = details(path) else {
            continue;
        };
        *attributes = found.attributes;
        if found.attributes & DIRECTORY == 0 {
            state.count.files += 1;
            state.count.bytes += size_of_file(&found);
            continue;
        }
        state.count.folders += 1;
        // What is on the other side of a link is not in this folder.
        if found.attributes & REPARSE == 0 {
            state.count.pending.push(path.clone());
        }
    }
    show_attributes(dialog, &state.all);
    state.count.show(dialog, id::NAME);
    start_counting(dialog);
}

fn start(dialog: u64, state: &mut State) {
    let [(path, attributes)] = &mut state.all[..] else {
        return start_several(dialog, state);
    };
    let path = &path.clone();
    let deleted = bin::about(path);
    set_text(dialog, id::NAME, &own_name(path));
    show_kind(dialog, path);
    let Some(found) = details(path) else {
        return;
    };
    *attributes = found.attributes;
    show_attributes(dialog, &state.all);
    let dates = [
        (id::CREATED, &found.created),
        (id::MODIFIED, &found.modified),
        (id::ACCESSED, &found.accessed),
    ];
    for (control, time) in dates {
        set_text(dialog, control, &date_text(time));
    }
    if matches!(path[..], [_, COLON] | [_, COLON, BACKSLASH]) {
        let (mut total, mut free) = (0, 0);
        let root = terminated(&[path[0], COLON, BACKSLASH]);
        // SAFETY: the pointers are valid.
        unsafe { GetDiskFreeSpaceExW(root.as_ptr(), ptr::null_mut(), &mut total, &mut free) };
        set_text(dialog, id::PLACE, &root[..3]);
        set_text(dialog, id::SIZE, &size_text(total));
        set_text(dialog, id::EXTRA_LABEL, &wide("Libre:"));
        set_text(dialog, id::EXTRA, &size_text(free));
        set_text(dialog, id::REASON, &wide(drive::why_only_read(&root)));
        return;
    }
    set_text(dialog, id::PLACE, &own_folder(path));
    if found.attributes & DIRECTORY != 0 {
        set_text(dialog, id::EXTRA_LABEL, &wide("Contiene:"));
        state.count.pending.push(path.clone());
        start_counting(dialog);
        return;
    }
    set_text(dialog, id::SIZE, &size_text(size_of_file(&found)));
    if let Some(deleted) = deleted {
        let time = [deleted.time as u32, (deleted.time >> 32) as u32];
        set_text(dialog, id::EXTRA_LABEL, &wide("Eliminado:"));
        set_text(dialog, id::EXTRA, &date_text(&time));
    } else if link::is_link(path)
        && let Ok(link) = link::load(path)
    {
        set_text(dialog, id::EXTRA_LABEL, &wide("Destino:"));
        set_text(dialog, id::EXTRA, &link::target(&link, path));
    }
}

/// Saves the attributes if they have changed.
fn apply(dialog: u64, state: &mut State) {
    let wanted = [(id::READ_ONLY, READ_ONLY), (id::HIDDEN, HIDDEN)]
        .map(|(control, attribute)| (is_checked(dialog, control), attribute));
    for (path, attributes) in &mut state.all {
        let mut new = *attributes & !NORMAL;
        for (is_on, attribute) in wanted {
            match is_on {
                Some(true) => new |= attribute,
                Some(false) => new &= !attribute,
                None => {} // each one keeps its own
            }
        }
        if new == *attributes & !NORMAL {
            continue;
        }
        let settable = match new & !(DIRECTORY | REPARSE) {
            0 => NORMAL,
            settable => settable,
        };
        // SAFETY: the text ends in a null.
        if unsafe { SetFileAttributesW(terminated(path).as_ptr(), settable) } != 0 {
            *attributes = new;
        }
    }
}

unsafe extern "system" fn procedure(dialog: u64, message: u32, wparam: u64, lparam: i64) -> i64 {
    const NC_DESTROY: u32 = 0x82;
    const NOTIFY: u32 = 0x4E;
    const INITIALIZE: u32 = 0x110;
    const COMMAND: u32 = 0x111;
    const TIMER_MESSAGE: u32 = 0x113;
    const APPLY: i32 = -202;
    const CHANGED: u32 = 0x400 + 104;
    // SAFETY: the state belongs to `show`, which waits for the dialog to end, and is used on one
    // thread.
    unsafe {
        if message == INITIALIZE {
            let state = (*(lparam as *const Page)).parameter;
            SetWindowLongPtrW(dialog, OWN, state as i64);
            start(dialog, &mut *(state as *mut State));
            SetForegroundWindow(GetParent(dialog));
            return 1;
        }
        let Some(state) = (GetWindowLongPtrW(dialog, OWN) as *mut State).as_mut() else {
            return 0;
        };
        match message {
            TIMER_MESSAGE => {
                const TURN: u64 = 30;
                let end = GetTickCount64() + TURN;
                while !state.count.pending.is_empty() && GetTickCount64() < end {
                    state.count.advance();
                }
                let is_one = matches!(state.all[..], [_]);
                state
                    .count
                    .show(dialog, if is_one { id::EXTRA } else { id::NAME });
                if state.count.pending.is_empty() {
                    KillTimer(dialog, TIMER);
                }
                1
            }
            COMMAND if matches!(wparam as i32, id::READ_ONLY | id::HIDDEN) => {
                SendMessageW(GetParent(dialog), CHANGED, dialog, 0);
                1
            }
            // The number of the notification comes after the window and the control.
            NOTIFY if *((lparam + 16) as *const i32) == APPLY => {
                apply(dialog, state);
                SetWindowLongPtrW(dialog, 0, 0);
                1
            }
            NC_DESTROY => {
                const GET_ICON: u32 = 0x171;
                DestroyIcon(SendDlgItemMessageW(dialog, id::ICON, GET_ICON, 0, 0) as u64);
                SetWindowLongPtrW(dialog, OWN, 0);
                0
            }
            _ => 0,
        }
    }
}

/// Shows a sheet with those pages, which become its own, and waits for it to close.
pub fn show_sheet(caption: &[u16], pages: &[u64]) -> bool {
    const TITLE_WITH_PROPERTIES: u32 = 1;
    let caption = terminated(caption);
    // SAFETY: everything lives until it is closed.
    unsafe {
        PropertySheetW(&Sheet {
            size: size_of::<Sheet>() as u32,
            flags: TITLE_WITH_PROPERTIES,
            parent: 0,
            instance: 0,
            icon: 0,
            caption: caption.as_ptr(),
            count: pages.len() as u32,
            start: 0,
            pages: pages.as_ptr(),
            callback: 0,
            pictures: [0; 3],
        }) >= 0
    }
}

/// Shows the window and waits for it to close. It has a thread of its own, so whoever requests it
/// carries on.
unsafe extern "system" fn show(paths: u64) -> u32 {
    // SAFETY: it was handed over by `open`, and everything lives until it is closed.
    unsafe {
        // The pages of other programs are objects of this thread.
        let has_com = CoInitialize(0) >= 0;
        let paths = *Box::from_raw(paths as *mut Vec<Vec<u16>>);
        let are_several = paths.len() > 1;
        let mut caption = own_name(&paths[0]);
        if are_several {
            caption.extend(wide(", …"));
        }
        // What is in the Recycle Bin and the drives without permissions do not have that page.
        let are_deleted = paths.iter().any(|path| bin::about(path).is_some());
        let mut security = security_page::State::new(&paths).filter(|_| !are_deleted);
        let handlers = match are_deleted {
            true => Handlers::default(),
            false => Handlers::of_paths(&paths, |path| {
                details(path).is_some_and(|found| found.attributes & DIRECTORY != 0)
            }),
        };
        let has_effective = security.is_some() && !are_several;
        let effective = has_effective.then(|| effective_page::State::new(&paths[0]));
        let mut state = State {
            all: paths.into_iter().map(|path| (path, 0)).collect(),
            count: Count::default(),
        };
        let (general, title) = (template(are_several), terminated(&wide("General")));
        let mut pages = Vec::from([Page::new(
            &general,
            &title,
            procedure,
            &raw mut state as u64,
        )]);
        let (rules, title) = (
            security_page::template(),
            terminated(&wide(security_page::TITLE)),
        );
        if let Some(security) = &mut security {
            let state = &raw mut *security as u64;
            pages.push(Page::new(&rules, &title, security_page::procedure, state));
        }
        let (access, title) = (
            effective_page::template(),
            terminated(&wide(effective_page::TITLE)),
        );
        if let Some(effective) = &effective {
            let state = &raw const *effective as u64;
            pages.push(Page::new(&access, &title, effective_page::procedure, state));
        }
        let mut pages: Vec<u64> = pages
            .iter()
            .map(|page| CreatePropertySheetPageW(page))
            .collect();
        pages.extend(handlers.pages());
        show_sheet(&caption, &pages);
        drop(handlers);
        if has_com {
            CoUninitialize();
        }
    }
    0
}

/// Opens the window of what is at those full paths, all in the same one. False if any is missing.
pub fn open(paths: &[Vec<u16>]) -> bool {
    if paths.is_empty() || paths.iter().any(|path| details(path).is_none()) {
        return false;
    }
    let paths = Box::into_raw(Box::new(paths.to_vec())) as u64;
    // SAFETY: the thread keeps the paths; if it is not created, they are freed here.
    unsafe {
        let thread = CreateThread(0, 0, show, paths, 0, ptr::null_mut());
        if thread == 0 {
            drop(Box::from_raw(paths as *mut Vec<Vec<u16>>));
            return false;
        }
        CloseHandle(thread);
    }
    true
}

comun::numbered! {
    SHObjectProperties: SHObjectProperties = 178;
}

/// It always opens on the first page, whichever one is requested.
unsafe extern "system" fn SHObjectProperties(
    _window: u64,
    kind: u32,
    name: *const u16,
    _page: *const u16,
) -> i32 {
    const PATH: u32 = 2;
    if kind != PATH {
        return 0; // printers and volumes by their number
    }
    full(unsafe { units(name) }).is_ok_and(|path| open(&[path])) as i32
}
