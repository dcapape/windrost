//! Property sheets: dialog boxes with one tab per page, and wizards with "Atrás" and "Siguiente".
//! Each page is a dialog of the program; what surrounds it is put here.

// The program has the address of each page, so they cannot move with the list.
#![allow(clippy::vec_box, clippy::borrowed_box)]

use crate::base::{Header, client, place_in, send, wide};
use crate::native::*;
use crate::template::{self, Template};
use crate::{Bool, FALSE, TRUE};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr;

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateDialogIndirectParamW(
        module: u64,
        template: *const u32,
        owner: u64,
        procedure: u64,
        parameter: u64,
    ) -> u64;
    fn CreateDialogIndirectParamA(
        module: u64,
        template: *const u32,
        owner: u64,
        procedure: u64,
        parameter: u64,
    ) -> u64;
    fn EnableWindow(window: u64, enable: Bool) -> Bool;
    fn GetNextDlgTabItem(dialog: u64, control: u64, previous: Bool) -> u64;
    fn IsChild(parent: u64, window: u64) -> Bool;
    fn IsDialogMessageW(dialog: u64, message: *const Message) -> Bool;
    fn IsWindowEnabled(window: u64) -> Bool;
    fn IsWindowVisible(window: u64) -> Bool;
    fn MapDialogRect(dialog: u64, area: *mut Rect) -> Bool;
    fn SetPropW(window: u64, name: *const u16, value: u64) -> Bool;
    fn AdjustWindowRectEx(area: *mut Rect, style: u32, menu: Bool, ex_style: u32) -> Bool;
    fn GetSysColor(index: i32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindResourceW(module: u64, name: u64, kind: u64) -> u64;
    fn FindResourceA(module: u64, name: u64, kind: u64) -> u64;
    fn LoadResource(module: u64, resource: u64) -> u64;
    fn LockResource(data: u64) -> *const u16;
}

type DialogProcedure = unsafe extern "system" fn(u64, u32, u64, u64) -> i64;
type PageCallback = unsafe extern "system" fn(u64, u32, u64) -> u32;
type SheetCallback = unsafe extern "system" fn(u64, u32, u64) -> i32;

/// `PROPSHEETPAGEW`. The one ending in `A` has the same size.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PageData {
    size: u32,
    flags: u32,
    instance: u64,
    template: u64,
    icon: u64,
    title: u64,
    procedure: u64,
    parameter: u64,
    callback: Option<PageCallback>,
    users: *mut u32,
    header_title: u64,
    header_subtitle: u64,
    context: u64,
    header_bitmap: u64,
}

/// Options of a page.
mod psp {
    pub const INDIRECT: u32 = 1;
    pub const USE_TITLE: u32 = 8;
    pub const HAS_HELP: u32 = 0x20;
    pub const USE_USERS: u32 = 0x40;
    pub const USE_CALLBACK: u32 = 0x80;
    pub const PREMATURE: u32 = 0x400;
    pub const HIDE_HEADER: u32 = 0x800;
    pub const USE_HEADER_TITLE: u32 = 0x1000;
    pub const USE_HEADER_SUBTITLE: u32 = 0x2000;
}

/// `PROPSHEETHEADERW`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SheetData {
    size: u32,
    flags: u32,
    parent: u64,
    instance: u64,
    icon: u64,
    caption: u64,
    count: u32,
    start: u64,
    pages: u64,
    callback: Option<SheetCallback>,
    pictures: [u64; 3],
}

/// Options of the sheet.
mod psh {
    pub const TITLE_WITH_PROPERTIES: u32 = 1;
    pub const USE_ICON: u32 = 2;
    pub const USE_ICON_ID: u32 = 4;
    pub const PAGES_AS_DATA: u32 = 8;
    pub const WIZARD_HAS_FINISH: u32 = 0x10;
    pub const START_BY_NAME: u32 = 0x40;
    pub const NO_APPLY: u32 = 0x80;
    pub const USE_CALLBACK: u32 = 0x100;
    pub const HAS_HELP: u32 = 0x200;
    pub const MODELESS: u32 = 0x400;
    pub const HEADER_WIZARDS: u32 = 0x2000 | 0x4000 | 0x0100_0000;
    pub const WIZARDS: u32 = 0x20 | 0x0040_0000 | HEADER_WIZARDS;
}

/// Notifications to the pages.
mod psn {
    pub const SET_ACTIVE: i32 = -200;
    pub const KILL_ACTIVE: i32 = -201;
    pub const APPLY: i32 = -202;
    pub const RESET: i32 = -203;
    pub const HELP: i32 = -205;
    pub const BACK: i32 = -206;
    pub const NEXT: i32 = -207;
    pub const FINISH: i32 = -208;
    pub const QUERY_CANCEL: i32 = -209;
    pub const QUERY_FOCUS: i32 = -213;
}

/// Commands to the sheet, from `WM_USER + 100`.
mod psm {
    pub const SET_CURRENT: u32 = 0x465;
    pub const REMOVE: u32 = 0x466;
    pub const ADD: u32 = 0x467;
    pub const CHANGED: u32 = 0x468;
    pub const RESTART: u32 = 0x469;
    pub const REBOOT: u32 = 0x46A;
    pub const CANCEL_TO_CLOSE: u32 = 0x46B;
    pub const SIBLINGS: u32 = 0x46C;
    pub const UNCHANGED: u32 = 0x46D;
    pub const APPLY: u32 = 0x46E;
    pub const SET_TITLE_A: u32 = 0x46F;
    pub const SET_WIZARD_BUTTONS: u32 = 0x470;
    pub const PRESS: u32 = 0x471;
    pub const SET_CURRENT_ID: u32 = 0x472;
    pub const SET_FINISH_A: u32 = 0x473;
    pub const TABS: u32 = 0x474;
    pub const IS_DIALOG_MESSAGE: u32 = 0x475;
    pub const CURRENT_WINDOW: u32 = 0x476;
    pub const INSERT: u32 = 0x477;
    pub const SET_TITLE_W: u32 = 0x478;
    pub const SET_FINISH_W: u32 = 0x479;
    pub const SET_HEADER_A: u32 = 0x47D;
    pub const SET_HEADER_W: u32 = 0x47E;
    pub const SET_SUBTITLE_A: u32 = 0x47F;
    pub const SET_SUBTITLE_W: u32 = 0x480;
    pub const WINDOW_TO_INDEX: u32 = 0x481;
    pub const INDEX_TO_WINDOW: u32 = 0x482;
    pub const PAGE_TO_INDEX: u32 = 0x483;
    pub const INDEX_TO_PAGE: u32 = 0x484;
    pub const ID_TO_INDEX: u32 = 0x485;
    pub const INDEX_TO_ID: u32 = 0x486;
    pub const RESULT: u32 = 0x487;
    pub const RECALCULATE: u32 = 0x488;
    pub const SET_NEXT_TEXT: u32 = 0x489;
    pub const SHOW_BUTTONS: u32 = 0x48A;
    pub const ENABLE_BUTTONS: u32 = 0x48B;
    pub const SET_BUTTON_TEXT: u32 = 0x48C;
}

mod id {
    pub const OK: i32 = 1;
    pub const CANCEL: i32 = 2;
    pub const HELP: i32 = 9;
    pub const TABS: i32 = 0x3020;
    pub const APPLY: i32 = 0x3021;
    pub const BACK: i32 = 0x3023;
    pub const NEXT: i32 = 0x3024;
    pub const FINISH: i32 = 0x3025;
    pub const LINE: i32 = 0x3026;
    pub const HEADER_LINE: i32 = 0x3027;
}

/// A page the program has made and has not yet put in a sheet, or that is already in one.
pub struct Page {
    /// What the program gave, which is given back to it when the page starts.
    data: PageData,
    narrow: bool,
    title: Vec<u16>,
    header: [Vec<u16>; 2],
    window: u64,
    changed: bool,
}

/// A text of the program, or the number of one of its resources.
unsafe fn text_of(text: u64, instance: u64, narrow: bool) -> Vec<u16> {
    // SAFETY: the caller guarantees it.
    unsafe {
        if text == 0 {
            return Vec::new();
        }
        if text < 0x1_0000 {
            let mut buffer = [0u16; 256];
            let count = LoadStringW(instance, text as u32, buffer.as_mut_ptr(), 256);
            return buffer[..count.max(0) as usize].to_vec();
        }
        if narrow {
            let bytes = core::ffi::CStr::from_ptr(text as *const _).to_bytes();
            let text = alloc::string::String::from_utf8_lossy(bytes);
            return text.encode_utf16().collect();
        }
        let text = text as *const u16;
        let length = (0..).find(|&at| *text.add(at) == 0).unwrap_or(0);
        core::slice::from_raw_parts(text, length).to_vec()
    }
}

impl Page {
    unsafe fn new(source: *const PageData, narrow: bool) -> Option<Box<Self>> {
        const LEAST: usize = 72;
        const ADDED: u32 = 0;
        // SAFETY: the caller guarantees it. Old programs give fewer fields.
        unsafe {
            let size = source.cast::<u32>().read_unaligned() as usize;
            if size < LEAST {
                return None;
            }
            let mut data: PageData = core::mem::zeroed();
            let target = (&raw mut data).cast::<u8>();
            target.copy_from_nonoverlapping(source.cast(), size.min(size_of::<PageData>()));
            let text = |flag: u32, text: u64| match data.flags & flag {
                0 => Vec::new(),
                _ => text_of(text, data.instance, narrow),
            };
            let title = text(psp::USE_TITLE, data.title);
            let header = [
                text(psp::USE_HEADER_TITLE, data.header_title),
                text(psp::USE_HEADER_SUBTITLE, data.header_subtitle),
            ];
            let mut page = Box::new(Self {
                data,
                narrow,
                title,
                header,
                window: 0,
                changed: false,
            });
            if data.flags & psp::USE_USERS != 0
                && let Some(users) = data.users.as_mut()
            {
                *users += 1;
            }
            page.tell(ADDED);
            Some(page)
        }
    }

    fn tell(&mut self, what: u32) -> u32 {
        let data = &raw const self.data as u64;
        match self.data.callback {
            Some(callback) if self.data.flags & psp::USE_CALLBACK != 0 => {
                // SAFETY: it is the function the program has given for this.
                unsafe { callback(0, what, data) }
            }
            _ => 1,
        }
    }

    fn template(&self) -> Option<Template> {
        const DIALOG: u64 = 5;
        // SAFETY: what the program gave is valid as long as the page exists.
        unsafe {
            let source = if self.data.flags & psp::INDIRECT != 0 {
                self.data.template as *const u16
            } else {
                let find = if self.narrow {
                    FindResourceA
                } else {
                    FindResourceW
                };
                let resource = find(self.data.instance, self.data.template, DIALOG);
                if resource == 0 {
                    return None;
                }
                LockResource(LoadResource(self.data.instance, resource))
            };
            (!source.is_null()).then(|| Template::read(source))
        }
    }

    fn title(&self) -> Vec<u16> {
        match self.data.flags & psp::USE_TITLE {
            0 => self
                .template()
                .map_or(Vec::new(), |template| template.title),
            _ => self.title.clone(),
        }
    }

    /// Makes the window of the page.
    fn create(&mut self, sheet: u64) -> bool {
        const CREATE: u32 = 2;
        if self.window != 0 {
            return true;
        }
        if self.tell(CREATE) == 0 {
            return false;
        }
        let Some(template) = self.template() else {
            return false;
        };
        let template = template.into_page();
        let make = match self.narrow {
            true => CreateDialogIndirectParamA,
            false => CreateDialogIndirectParamW,
        };
        let data = &raw const self.data as u64;
        // SAFETY: the template is our own, and the function, the program's.
        self.window = unsafe {
            let procedure = self.data.procedure;
            make(
                self.data.instance,
                template.as_ptr(),
                sheet,
                procedure,
                data,
            )
        };
        self.window != 0
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        const RELEASED: u32 = 1;
        if self.window != 0 {
            // SAFETY: it is the window of the page.
            unsafe { DestroyWindow(self.window) };
        }
        self.tell(RELEASED);
        if self.data.flags & psp::USE_USERS != 0 {
            // SAFETY: the counter belongs to the program.
            if let Some(users) = unsafe { self.data.users.as_mut() } {
                *users -= 1;
            }
        }
    }
}

struct Sheet {
    window: u64,
    flags: u32,
    instance: u64,
    callback: Option<SheetCallback>,
    pages: Vec<Box<Page>>,
    current: Option<usize>,
    tabs: u64,
    /// The size of the pages.
    size: Point,
    result: i64,
    applied: bool,
    is_over: bool,
    /// The font of the title of a page.
    bold: u64,
    icon: u64,
}

const MARGIN: i32 = 7;
const BUTTON: Point = Point { x: 75, y: 23 };
const HEADER_HEIGHT: i32 = 58;

/// Where the sheet keeps its state: `DWLP_USER`.
const STATE: i32 = 16;

/// The state. After calling the program it has to be requested again.
fn of<'a>(window: u64) -> Option<&'a mut Sheet> {
    // SAFETY: `starting` sets it and `finished` removes it, both on the window's thread.
    unsafe { (GetWindowLongPtrW(window, STATE) as *mut Sheet).as_mut() }
}

impl Sheet {
    fn is_wizard(&self) -> bool {
        self.flags & psh::WIZARDS != 0
    }

    /// Whether the visible page has its title at the top.
    fn header(&self) -> Option<&Page> {
        let page = self.pages.get(self.current?)?;
        let shown = self.flags & psh::HEADER_WIZARDS != 0
            && page.data.flags & psp::HIDE_HEADER == 0
            && page.header.iter().any(|text| !text.is_empty());
        shown.then_some(page)
    }

    fn has_headers(&self) -> bool {
        self.flags & psh::HEADER_WIZARDS != 0
            && self
                .pages
                .iter()
                .any(|page| page.header.iter().any(|text| !text.is_empty()))
    }

    /// The size of the largest page, in pixels.
    fn measure(&self) -> Point {
        let mut largest = Point { x: 212, y: 114 };
        for template in self.pages.iter().filter_map(|page| page.template()) {
            largest.x = largest.x.max(template.width);
            largest.y = largest.y.max(template.height);
        }
        let mut area = Rect::new(0, 0, largest.x, largest.y);
        // SAFETY: the rectangle is our own.
        unsafe { MapDialogRect(self.window, &mut area) };
        Point {
            x: area.right,
            y: area.bottom,
        }
    }
}

fn control(sheet: u64, id: i32) -> u64 {
    // SAFETY: it has no requirements.
    unsafe { GetDlgItem(sheet, id) }
}

fn add_control(sheet: &Sheet, class: &str, text: &str, style: u32, id: i32) -> u64 {
    let (class, text) = (wide(class), wide(text));
    // SAFETY: the texts end in a null.
    unsafe {
        let font = send(sheet.window, wm::GET_FONT, 0, 0);
        let style = style | ws::CHILD | ws::CLIP_SIBLINGS;
        let (class, text) = (class.as_ptr(), text.as_ptr());
        let (window, id) = (sheet.window, id as u64);
        let made = CreateWindowExW(
            0,
            class,
            text,
            style,
            0,
            0,
            0,
            0,
            window,
            id,
            sheet.instance,
            0,
        );
        send(made, wm::SET_FONT, font, 0);
        made
    }
}

/// Puts the buttons and the tabs.
fn furnish(sheet: &mut Sheet) {
    const TAB_STOP: u32 = 0x1_0000;
    const DEFAULT: u32 = 1;
    const ETCHED: u32 = 0x10;
    let button = |sheet: &Sheet, text: &str, extra: u32, id: i32| {
        add_control(sheet, "Button", text, TAB_STOP | extra, id);
    };
    let shown = ws::VISIBLE;
    if sheet.is_wizard() {
        // No one sees them, but there are programs that look for them, with their pages.
        sheet.tabs = add_control(sheet, "SysTabControl32", "", ws::DISABLED, id::TABS);
        button(sheet, "< &Atrás", shown, id::BACK);
        button(sheet, "&Siguiente >", shown | DEFAULT, id::NEXT);
        let finish = if sheet.flags & psh::WIZARD_HAS_FINISH != 0 {
            shown
        } else {
            0
        };
        button(sheet, "&Finalizar", finish, id::FINISH);
        add_control(sheet, "Static", "", shown | ETCHED, id::LINE);
        add_control(sheet, "Static", "", ETCHED, id::HEADER_LINE);
    } else {
        sheet.tabs = add_control(sheet, "SysTabControl32", "", shown | TAB_STOP, id::TABS);
        button(sheet, "Aceptar", shown | DEFAULT, id::OK);
    }
    button(sheet, "Cancelar", shown, id::CANCEL);
    if !sheet.is_wizard() && sheet.flags & psh::NO_APPLY == 0 {
        button(sheet, "A&plicar", shown | ws::DISABLED, id::APPLY);
    }
    let page_help = |page: &Box<Page>| page.data.flags & psp::HAS_HELP != 0;
    if sheet.flags & psh::HAS_HELP != 0 || sheet.pages.iter().any(page_help) {
        button(sheet, "Ayuda", shown, id::HELP);
    }
}

/// `TCITEMW`.
#[repr(C)]
struct Tab {
    mask: u32,
    states: [u32; 2],
    text: *const u16,
    count: i32,
    image: i32,
    data: u64,
}

const TAB_INSERT: u32 = 0x133E;
const TAB_DELETE: u32 = 0x1308;
const TAB_CURRENT: u32 = 0x130B;
const TAB_SET_CURRENT: u32 = 0x130C;
const TAB_ADJUST: u32 = 0x1328;

fn put_tab(tabs: u64, at: usize, title: &[u16]) {
    const TEXT: u32 = 1;
    let text: Vec<u16> = title.iter().copied().chain([0]).collect();
    let tab = Tab {
        mask: TEXT,
        states: [0; 2],
        text: text.as_ptr(),
        count: 0,
        image: -1,
        data: 0,
    };
    send(tabs, TAB_INSERT, at as u64, &raw const tab as u64);
}

fn move_to(window: u64, area: &Rect) {
    let flags = swp::NO_ORDER | swp::NO_ACTIVATE;
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    // SAFETY: it has no requirements.
    unsafe { SetWindowPos(window, 0, area.left, area.top, width, height, flags) };
}

/// Where the visible page goes.
fn page_area(sheet: &Sheet) -> Rect {
    if sheet.is_wizard() {
        let area = client(sheet.window);
        let top = if sheet.header().is_some() {
            HEADER_HEIGHT + 2
        } else {
            0
        };
        let bottom = area.bottom - BUTTON.y - 2 * MARGIN - 4;
        return Rect::new(0, top, area.right, bottom);
    }
    let mut area = place_in(sheet.tabs, sheet.window);
    send(sheet.tabs, TAB_ADJUST, 0, &raw mut area as u64);
    area
}

/// Places everything, and gives the window its size.
fn arrange(sheet: &mut Sheet) {
    sheet.size = sheet.measure();
    let size = sheet.size;
    let (inner_width, inner_height) = if sheet.is_wizard() {
        let header = if sheet.has_headers() {
            HEADER_HEIGHT + 2
        } else {
            0
        };
        move_to(sheet.tabs, &Rect::sized(0, header, size.x, size.y));
        (size.x, size.y + header + BUTTON.y + 2 * MARGIN + 4)
    } else {
        let mut outer = Rect::new(0, 0, size.x, size.y);
        send(sheet.tabs, TAB_ADJUST, 1, &raw mut outer as u64);
        let (width, height) = (outer.right - outer.left, outer.bottom - outer.top);
        move_to(sheet.tabs, &Rect::sized(MARGIN, MARGIN, width, height));
        (width + 2 * MARGIN, height + BUTTON.y + 3 * MARGIN)
    };
    const STYLE: i32 = -16;
    const EX_STYLE: i32 = -20;
    // SAFETY: the rectangles are our own.
    unsafe {
        let style = GetWindowLongPtrW(sheet.window, STYLE) as u32;
        let ex_style = GetWindowLongPtrW(sheet.window, EX_STYLE) as u32;
        let mut outer = Rect::new(0, 0, inner_width, inner_height);
        AdjustWindowRectEx(&mut outer, style, FALSE, ex_style);
        let (width, height) = (outer.right - outer.left, outer.bottom - outer.top);
        let flags = swp::NO_ORDER | swp::NO_ACTIVATE | swp::NO_MOVE;
        SetWindowPos(sheet.window, 0, 0, 0, width, height, flags);
    }
    place_buttons(sheet);
}

/// From right to left, the visible ones.
fn place_buttons(sheet: &Sheet) {
    let area = client(sheet.window);
    let top = area.bottom - MARGIN - BUTTON.y;
    let mut right = area.right - MARGIN;
    let order = [
        id::HELP,
        id::APPLY,
        id::CANCEL,
        id::OK,
        id::FINISH,
        id::NEXT,
        id::BACK,
    ];
    const STYLE: i32 = -16;
    for number in order {
        let button = control(sheet.window, number);
        // SAFETY: it only reads a number.
        let style = unsafe { GetWindowLongPtrW(button, STYLE) } as u32;
        if button == 0 || style & ws::VISIBLE == 0 {
            continue;
        }
        move_to(
            button,
            &Rect::sized(right - BUTTON.x, top, BUTTON.x, BUTTON.y),
        );
        // "Atrás" and "Siguiente" go together.
        let gap = if number == id::NEXT { 0 } else { MARGIN };
        right -= BUTTON.x + gap;
    }
    if sheet.is_wizard() {
        let line = top - MARGIN - 2;
        move_to(
            control(sheet.window, id::LINE),
            &Rect::sized(0, line, area.right, 2),
        );
        let header = control(sheet.window, id::HEADER_LINE);
        move_to(header, &Rect::sized(0, HEADER_HEIGHT, area.right, 2));
    }
}

/// `PSHNOTIFY`.
#[repr(C)]
struct Notice {
    header: Header,
    parameter: u64,
}

/// Notifies a page. It leaves the answer in its window.
fn tell(sheet: u64, page: u64, code: i32, parameter: u64) -> i64 {
    const RESULT: i32 = 0;
    let notice = Notice {
        header: Header {
            window: sheet,
            id: 0,
            code,
        },
        parameter,
    };
    // SAFETY: it is the window of a page, which is a dialog.
    unsafe {
        SetWindowLongPtrW(page, RESULT, 0);
        match SendMessageW(page, wm::NOTIFY, 0, &raw const notice as u64) {
            0 => 0,
            _ => GetWindowLongPtrW(page, RESULT) as i32 as i64,
        }
    }
}

fn current_window(sheet: u64) -> u64 {
    of(sheet)
        .and_then(|sheet| sheet.pages.get(sheet.current?).map(|page| page.window))
        .unwrap_or(0)
}

/// Asks the visible page whether it can be left.
fn may_leave(sheet: u64) -> bool {
    let page = current_window(sheet);
    page == 0 || tell(sheet, page, psn::KILL_ACTIVE, 0) == 0
}

/// Shows a page. If it does not want to appear, tries the next one it says.
fn show(window: u64, wanted: usize, forward: bool) -> bool {
    let mut wanted = wanted;
    let old = current_window(window);
    let was = of(window).and_then(|sheet| sheet.current);
    for _ in 0..of(window).map_or(0, |sheet| sheet.pages.len()) {
        let Some(sheet) = of(window) else {
            return false;
        };
        let Some(page) = sheet.pages.get_mut(wanted) else {
            break;
        };
        // The page can call the sheet while it is being made: nothing stays borrowed.
        let page: *mut Page = &raw mut **page;
        // SAFETY: the box does not move; a page does not remove itself while being created.
        if !unsafe { (*page).create(window) } {
            break;
        }
        sheet.current = Some(wanted);
        // SAFETY: same as above.
        let new = unsafe { (*page).window };
        mark_as_tab(sheet, new);
        const NOT_THIS: i64 = -1;
        let answer = tell(window, new, psn::SET_ACTIVE, 0);
        let Some(sheet) = of(window) else {
            return false;
        };
        match answer {
            0 => {
                put_in_front(sheet, old, new, wanted);
                return true;
            }
            NOT_THIS => match forward {
                true => wanted += 1,
                false if wanted > 0 => wanted -= 1,
                false => break,
            },
            // It wants another one to be shown, and says which by its number.
            other => match index_of_id(sheet, other as u64) {
                Some(other) => wanted = other,
                None => break,
            },
        }
    }
    // The one that was there stays.
    if let Some(sheet) = of(window) {
        sheet.current = was;
        if let Some(was) = was {
            send(sheet.tabs, TAB_SET_CURRENT, was as u64, 0);
            if old != 0 {
                tell(window, old, psn::SET_ACTIVE, 0);
            }
        }
    }
    false
}

/// Those that go in a tab have its same background.
fn mark_as_tab(sheet: &Sheet, page: u64) {
    if !sheet.is_wizard() {
        let name = wide("mi-os: en una pestaña");
        // SAFETY: the name ends in a null.
        unsafe { SetPropW(page, name.as_ptr(), 1) };
    }
}

fn put_in_front(sheet: &mut Sheet, old: u64, new: u64, at: usize) {
    const TOP: u64 = 0;
    const HIDE: i32 = 0;
    const SHOW: i32 = 5;
    let window = sheet.window;
    let area = page_area(sheet);
    let has_header = sheet.header().is_some();
    if sheet.tabs != 0 && send(sheet.tabs, TAB_CURRENT, 0, 0) as i32 != at as i32 {
        send(sheet.tabs, TAB_SET_CURRENT, at as u64, 0);
    }
    if sheet.is_wizard() {
        let title = sheet.pages[at].title();
        if !title.is_empty() {
            set_text(window, &title);
        }
    }
    // SAFETY: they are our own windows.
    unsafe {
        let line = control(window, id::HEADER_LINE);
        ShowWindow(line, if has_header { SHOW } else { HIDE });
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        SetWindowPos(
            new,
            TOP,
            area.left,
            area.top,
            width,
            height,
            swp::SHOW | swp::NO_ACTIVATE,
        );
        if old != 0 && old != new {
            ShowWindow(old, HIDE);
        }
        if has_header || old != 0 {
            InvalidateRect(window, ptr::null(), 1);
        }
        focus_page(window, new);
    }
}

/// The keyboard moves to the page, unless it is on the tabs.
fn focus_page(sheet: u64, page: u64) {
    // SAFETY: no tienen requisitos.
    unsafe {
        let tabs = control(sheet, id::TABS);
        if tabs != 0 && GetFocus() == tabs || IsWindowVisible(sheet) == 0 {
            return;
        }
        let first = GetNextDlgTabItem(page, 0, FALSE);
        let asked = tell(sheet, page, psn::QUERY_FOCUS, first);
        let target = match asked {
            0 => first,
            other => other as u64,
        };
        if target != 0 && IsWindow(target) != 0 {
            SetFocus(target);
        }
    }
}

fn set_text(window: u64, text: &[u16]) {
    let text: Vec<u16> = text.iter().copied().chain([0]).collect();
    // SAFETY: it ends in a null.
    unsafe { SetWindowTextW(window, text.as_ptr()) };
}

fn index_of_id(sheet: &Sheet, id: u64) -> Option<usize> {
    let same = |page: &Box<Page>| page.data.template == id && page.data.flags & psp::INDIRECT == 0;
    sheet.pages.iter().position(same)
}

fn index_of_window(sheet: &Sheet, window: u64) -> Option<usize> {
    sheet.pages.iter().position(|page| page.window == window)
}

/// Asks all of them to save. Returns whether they could.
fn apply(window: u64, closing: bool) -> bool {
    const NOT_VALID: i64 = 0;
    if !may_leave(window) {
        return false;
    }
    let count = of(window).map_or(0, |sheet| sheet.pages.len());
    for at in 0..count {
        let Some(page) = of(window).and_then(|sheet| sheet.pages.get(at)) else {
            return false;
        };
        let page = page.window;
        if page != 0 && tell(window, page, psn::APPLY, closing as u64) != NOT_VALID {
            show(window, at, true);
            return false;
        }
    }
    if let Some(sheet) = of(window) {
        sheet.applied = true;
        for page in &mut sheet.pages {
            page.changed = false;
        }
    }
    // SAFETY: it has no requirements.
    unsafe { EnableWindow(control(window, id::APPLY), FALSE) };
    if !closing {
        let page = current_window(window);
        if page != 0 {
            tell(window, page, psn::SET_ACTIVE, 0);
        }
    }
    true
}

fn finish(window: u64, result: i64) {
    let Some(sheet) = of(window) else {
        return;
    };
    sheet.is_over = true;
    // Restarting outweighs having saved.
    if sheet.result == 0 || result == 0 && !sheet.applied {
        sheet.result = result;
    }
    // Those that wait are removed by `wait`; the others, by the program when it sees that it has
    // finished.
    if sheet.flags & psh::MODELESS == 0 {
        // SAFETY: it wakes whoever is waiting for a message.
        unsafe { PostMessageW(window, 0, 0, 0) };
    }
}

fn cancel(window: u64, by_closing: bool) {
    let page = current_window(window);
    if page != 0 && tell(window, page, psn::QUERY_CANCEL, 0) != 0 {
        return;
    }
    let pages: Vec<u64> = of(window)
        .map(|sheet| sheet.pages.iter().map(|page| page.window).collect())
        .unwrap_or_default();
    for page in pages.into_iter().filter(|&page| page != 0) {
        tell(window, page, psn::RESET, by_closing as u64);
    }
    let applied = of(window).is_some_and(|sheet| sheet.applied && !sheet.is_wizard());
    finish(window, applied as i64);
}

/// "Atrás" and "Siguiente".
fn step(window: u64, forward: bool) {
    let page = current_window(window);
    let code = if forward { psn::NEXT } else { psn::BACK };
    if forward && !may_leave(window) {
        return;
    }
    let answer = tell(window, page, code, 0);
    let Some(sheet) = of(window) else {
        return;
    };
    let current = sheet.current.unwrap_or(0);
    let wanted = match answer {
        -1 => return,
        0 if forward => Some(current + 1),
        0 => current.checked_sub(1),
        other => index_of_id(sheet, other as u64),
    };
    if let Some(wanted) = wanted.filter(|&at| at < sheet.pages.len()) {
        show(window, wanted, forward);
    }
}

fn press(window: u64, number: i32) {
    const PRESSED: u32 = 3;
    let callback = of(window).and_then(|sheet| {
        let used = sheet.flags & psh::USE_CALLBACK != 0;
        sheet.callback.filter(|_| used)
    });
    let button = match number {
        id::BACK => 0,
        id::NEXT => 1,
        id::FINISH => 2,
        id::OK => 3,
        id::APPLY => 4,
        id::CANCEL => 5,
        id::HELP => 6,
        _ => return,
    };
    if let Some(callback) = callback {
        // SAFETY: it is the function the program has given.
        unsafe { callback(window, PRESSED, button) };
    }
    match number {
        id::BACK => step(window, false),
        id::NEXT => step(window, true),
        id::FINISH => {
            let page = current_window(window);
            if may_leave(window) && tell(window, page, psn::FINISH, 0) == 0 {
                finish(window, 1);
            }
        }
        id::OK => {
            if apply(window, true) {
                finish(window, 1);
            }
        }
        id::APPLY => {
            apply(window, false);
        }
        id::CANCEL => cancel(window, false),
        _ => {
            tell(window, current_window(window), psn::HELP, 0);
        }
    }
}

/// Changes the buttons of a wizard.
fn set_wizard_buttons(window: u64, buttons: u32) {
    const BACK: u32 = 1;
    const NEXT: u32 = 2;
    const FINISH: u32 = 4;
    const DISABLED_FINISH: u32 = 8;
    const HIDE: i32 = 0;
    const SHOW: i32 = 5;
    let Some(sheet) = of(window) else {
        return;
    };
    let always = sheet.flags & psh::WIZARD_HAS_FINISH != 0;
    let finishes = buttons & (FINISH | DISABLED_FINISH) != 0;
    // SAFETY: they are our own windows.
    unsafe {
        EnableWindow(control(window, id::BACK), (buttons & BACK != 0) as Bool);
        EnableWindow(control(window, id::NEXT), (buttons & NEXT != 0) as Bool);
        EnableWindow(
            control(window, id::FINISH),
            (buttons & DISABLED_FINISH == 0) as Bool,
        );
        // Without both at once, one takes the place of the other.
        ShowWindow(
            control(window, id::NEXT),
            if finishes && !always { HIDE } else { SHOW },
        );
        ShowWindow(
            control(window, id::FINISH),
            if finishes || always { SHOW } else { HIDE },
        );
    }
    let default = if finishes && buttons & NEXT == 0 {
        id::FINISH
    } else {
        id::NEXT
    };
    const SET_DEFAULT: u32 = 0x401;
    send(window, SET_DEFAULT, default as u64, 0);
    place_buttons(sheet);
}

fn insert(window: u64, after: Option<usize>, page: u64) -> bool {
    let Some(sheet) = of(window).filter(|_| page != 0) else {
        return false;
    };
    let at = after.unwrap_or(sheet.pages.len()).min(sheet.pages.len());
    // SAFETY: `CreatePropertySheetPage` made it, and from now on it belongs to the sheet.
    let page = unsafe { Box::from_raw(page as *mut Page) };
    if sheet.tabs != 0 {
        put_tab(sheet.tabs, at, &page.title());
    }
    let is_premature = page.data.flags & psp::PREMATURE != 0;
    sheet.pages.insert(at, page);
    if let Some(current) = &mut sheet.current
        && *current >= at
    {
        *current += 1;
    }
    if is_premature {
        let page: *mut Page = &raw mut *sheet.pages[at];
        // SAFETY: the box does not move even if the list changes.
        unsafe { (*page).create(window) };
    }
    true
}

fn remove(window: u64, at: usize) {
    let Some(sheet) = of(window).filter(|sheet| at < sheet.pages.len()) else {
        return;
    };
    if sheet.current == Some(at) {
        let other = if at + 1 < sheet.pages.len() {
            Some(at + 1)
        } else {
            at.checked_sub(1)
        };
        match other {
            Some(other) => {
                show(window, other, at < other);
            }
            None => sheet.current = None,
        }
    }
    let Some(sheet) = of(window).filter(|sheet| at < sheet.pages.len()) else {
        return;
    };
    let page = sheet.pages.remove(at);
    if let Some(current) = &mut sheet.current
        && *current > at
    {
        *current -= 1;
    }
    if sheet.tabs != 0 {
        send(sheet.tabs, TAB_DELETE, at as u64, 0);
    }
    drop(page);
}

fn set_title(window: u64, how: u64, title: Vec<u16>) {
    const WITH_PROPERTIES: u64 = psh::TITLE_WITH_PROPERTIES as u64;
    let title = match how & WITH_PROPERTIES {
        0 => title,
        _ => "Propiedades: ".encode_utf16().chain(title).collect(),
    };
    set_text(window, &title);
}

/// The title of the page, on a light band.
fn paint(window: u64) {
    const WINDOW_COLOR: i32 = 5;
    const TEXT_COLOR: i32 = 8;
    const BREAK: u32 = 0x10;
    const TRANSPARENT: i32 = 1;
    let mut paint = Paint::default();
    // SAFETY: the pointers are valid, and each `Begin` has its `End`.
    unsafe {
        let context = BeginPaint(window, &mut paint);
        if let Some(sheet) = of(window)
            && let Some(page) = sheet.header()
        {
            let area = client(window);
            let band = Rect::new(0, 0, area.right, HEADER_HEIGHT);
            FillRect(context, &band, GetSysColorBrush(WINDOW_COLOR));
            SetBkMode(context, TRANSPARENT);
            SetTextColor(context, GetSysColor(TEXT_COLOR));
            let font = send(window, wm::GET_FONT, 0, 0);
            let places = [(sheet.bold, 22, 10, 28), (font, 44, 28, HEADER_HEIGHT - 2)];
            for (text, (font, left, top, bottom)) in page.header.iter().zip(places) {
                let old = SelectObject(context, font);
                let mut area = Rect::new(left, top, area.right - 22, bottom);
                let count = text.len() as i32;
                DrawTextW(context, text.as_ptr(), count, &mut area, BREAK);
                SelectObject(context, old);
            }
        }
        EndPaint(window, &paint);
    }
}

/// The same font, in bold.
fn bold(font: u64) -> u64 {
    // SAFETY: the data of a font fits.
    unsafe {
        let mut data: LogFont = core::mem::zeroed();
        let size = size_of::<LogFont>() as i32;
        GetObjectW(font, size, (&raw mut data).cast());
        data.weight = 700;
        CreateFontIndirectW(&data)
    }
}

fn starting(window: u64, state: u64) {
    const INITIALIZED: u32 = 1;
    // SAFETY: it is the state prepared by `open`; `finished` frees it.
    unsafe { SetWindowLongPtrW(window, STATE, state as i64) };
    let Some(sheet) = of(window) else {
        return;
    };
    sheet.window = window;
    sheet.bold = bold(send(window, wm::GET_FONT, 0, 0));
    if sheet.icon != 0 {
        const SET_ICON: u32 = 0x80;
        send(window, SET_ICON, 0, sheet.icon);
    }
    furnish(sheet);
    if sheet.tabs != 0 {
        for (at, page) in sheet.pages.iter().enumerate() {
            put_tab(sheet.tabs, at, &page.title());
        }
    }
    arrange(sheet);
    center(window);
    let used = sheet.flags & psh::USE_CALLBACK != 0;
    if let Some(callback) = sheet.callback.filter(|_| used) {
        // SAFETY: it is the function the program has given.
        unsafe { callback(window, INITIALIZED, 0) };
    }
    let Some(sheet) = of(window) else {
        return;
    };
    for at in 0..sheet.pages.len() {
        let Some(page) = of(window).and_then(|sheet| sheet.pages.get_mut(at)) else {
            return;
        };
        if page.data.flags & psp::PREMATURE != 0 {
            let page: *mut Page = &raw mut **page;
            // SAFETY: the box does not move.
            unsafe { (*page).create(window) };
        }
    }
    let Some(sheet) = of(window) else {
        return;
    };
    if sheet.is_wizard() {
        const BACK_AND_NEXT: u32 = 3;
        set_wizard_buttons(window, BACK_AND_NEXT);
    }
    let start = sheet.current.take().unwrap_or(0).min(sheet.pages.len() - 1);
    show(window, start, true);
}

/// In the middle of its owner, or of the screen.
fn center(window: u64) {
    const NEAREST: u32 = 2;
    let (own, other) = (place_in(window, 0), {
        // SAFETY: it has no requirements.
        let parent = unsafe { GetParent(window) };
        (parent != 0).then(|| place_in(parent, 0))
    });
    let mut monitor = Monitor {
        size: size_of::<Monitor>() as u32,
        ..Monitor::default()
    };
    let (width, height) = (own.right - own.left, own.bottom - own.top);
    // SAFETY: the pointers are valid.
    unsafe {
        let at = Point {
            x: own.left,
            y: own.top,
        };
        GetMonitorInfoW(MonitorFromPoint(at, NEAREST), &mut monitor);
        let work = monitor.work;
        let around = other.unwrap_or(work);
        let x = (around.left + around.right - width) / 2;
        let y = (around.top + around.bottom - height) / 2;
        let x = x.min(work.right - width).max(work.left);
        let y = y.min(work.bottom - height).max(work.top);
        let flags = swp::NO_SIZE | swp::NO_ORDER | swp::NO_ACTIVATE;
        SetWindowPos(window, 0, x, y, 0, 0, flags);
    }
}

fn finished(window: u64) {
    let state = {
        // SAFETY: from now on nobody else finds it.
        unsafe { SetWindowLongPtrW(window, STATE, 0) as *mut Sheet }
    };
    if !state.is_null() {
        // SAFETY: `open` made it, and it is freed only once.
        unsafe {
            let sheet = Box::from_raw(state);
            DeleteObject(sheet.bold);
        }
    }
}

/// If the focus is on the page, the keys belong to it and to the sheet at the same time.
fn is_dialog_message(window: u64, message: u64) -> bool {
    const CHANGE: [u64; 2] = [key::TAB, key::PAGE_DOWN];
    let Some(message) = (unsafe { (message as *const Message).as_ref() }) else {
        return false;
    };
    // SAFETY: no tienen requisitos.
    unsafe {
        if message.message == wm::KEY_DOWN
            && GetKeyState(key::CONTROL) < 0
            && (CHANGE.contains(&message.wparam) || message.wparam == key::PAGE_UP)
            && (message.window == window || IsChild(window, message.window) != 0)
            && let Some(sheet) = of(window).filter(|sheet| !sheet.is_wizard())
        {
            let count = sheet.pages.len();
            let current = sheet.current.unwrap_or(0);
            let back = message.wparam == key::PAGE_UP || GetKeyState(key::SHIFT) < 0;
            let step = if back { count - 1 } else { 1 };
            if may_leave(window) {
                show(window, (current + step) % count, !back);
            }
            return true;
        }
        IsDialogMessageW(window, message) != 0
    }
}

/// Function of the dialog that contains everything.
unsafe extern "system" fn procedure(window: u64, message: u32, wparam: u64, lparam: u64) -> i64 {
    const INITIALIZE: u32 = 0x110;
    const RESULT: i32 = 0;
    const TAB_CHANGED: i32 = -551;
    const TAB_CHANGING: i32 = -552;
    const SYSTEM_COMMAND: u32 = 0x112;
    const CLOSE: u64 = 0xF060;
    let answer = |value: i64| {
        // SAFETY: it is a dialog.
        unsafe { SetWindowLongPtrW(window, RESULT, value) };
        TRUE as i64
    };
    let narrow_text = |text: u64| unsafe { text_of(text, 0, true) };
    let wide_text = |text: u64| unsafe { text_of(text, 0, false) };
    match message {
        INITIALIZE => {
            starting(window, lparam);
            return FALSE as i64;
        }
        wm::NC_DESTROY => {
            finished(window);
            return FALSE as i64;
        }
        wm::PAINT if of(window).is_some_and(|sheet| sheet.header().is_some()) => paint(window),
        SYSTEM_COMMAND if wparam & 0xFFF0 == CLOSE => cancel(window, true),
        wm::COMMAND if wparam >> 16 == 0 && lparam != 0 || wparam <= id::CANCEL as u64 => {
            let number = (wparam & 0xFFFF) as i32;
            let button = control(window, number);
            // SAFETY: it has no requirements.
            if button != 0 && unsafe { IsWindowEnabled(button) } != 0 {
                press(window, number);
            } else if button == 0 && number == id::OK {
                // Enter in a wizard.
                let next = control(window, id::NEXT);
                // SAFETY: no tienen requisitos.
                let goes_on = unsafe { IsWindowVisible(next) != 0 && IsWindowEnabled(next) != 0 };
                press(window, if goes_on { id::NEXT } else { id::FINISH });
            }
        }
        wm::NOTIFY => {
            // SAFETY: it is a notification, which starts with its header.
            let header = unsafe { &*(lparam as *const Header) };
            if of(window).is_none_or(|sheet| sheet.tabs == 0 || sheet.tabs != header.window) {
                return FALSE as i64;
            }
            match header.code {
                TAB_CHANGING => return answer(!may_leave(window) as i64),
                TAB_CHANGED => {
                    let at = send(header.window, TAB_CURRENT, 0, 0) as usize;
                    show(window, at, true);
                }
                _ => return FALSE as i64,
            }
        }
        psm::SET_CURRENT | psm::SET_CURRENT_ID => {
            let Some(sheet) = of(window) else {
                return FALSE as i64;
            };
            let at = match message {
                psm::SET_CURRENT_ID => index_of_id(sheet, lparam),
                _ if lparam != 0 => {
                    let page = lparam as *const Page;
                    sheet
                        .pages
                        .iter()
                        .position(|own| ptr::eq(&raw const **own, page))
                }
                _ => Some(wparam as usize),
            };
            let done = at.is_some_and(|at| may_leave(window) && show(window, at, true));
            return answer(done as i64);
        }
        psm::ADD => return answer(insert(window, None, lparam) as i64),
        psm::INSERT => {
            let Some(sheet) = of(window) else {
                return FALSE as i64;
            };
            let after = match wparam {
                0..0x1_0000 => Some(wparam as usize),
                page => {
                    let same = |own: &Box<Page>| ptr::eq(&raw const **own, page as *const Page);
                    sheet.pages.iter().position(same).map(|at| at + 1)
                }
            };
            return answer(insert(window, after, lparam) as i64);
        }
        psm::REMOVE => {
            let page = lparam as *const Page;
            let at = of(window).and_then(|sheet| match lparam {
                0 => Some(wparam as usize),
                _ => sheet
                    .pages
                    .iter()
                    .position(|own| ptr::eq(&raw const **own, page)),
            });
            if let Some(at) = at {
                remove(window, at);
            }
        }
        psm::CHANGED | psm::UNCHANGED => {
            if let Some(sheet) = of(window) {
                if let Some(at) = index_of_window(sheet, wparam) {
                    sheet.pages[at].changed = message == psm::CHANGED;
                }
                let any = sheet.pages.iter().any(|page| page.changed);
                // SAFETY: it has no requirements.
                unsafe { EnableWindow(control(window, id::APPLY), any as Bool) };
            }
        }
        psm::RESTART | psm::REBOOT => {
            const RESTART: i64 = 2;
            const REBOOT: i64 = 3;
            if let Some(sheet) = of(window) {
                let new = if message == psm::REBOOT {
                    REBOOT
                } else {
                    RESTART
                };
                sheet.result = sheet.result.max(new);
            }
        }
        psm::CANCEL_TO_CLOSE => {
            set_text(
                control(window, id::OK),
                &"Cerrar".encode_utf16().collect::<Vec<_>>(),
            );
            // SAFETY: it has no requirements.
            unsafe { EnableWindow(control(window, id::CANCEL), FALSE) };
        }
        psm::SIBLINGS => {
            let windows: Vec<u64> = of(window)
                .map(|sheet| sheet.pages.iter().map(|page| page.window).collect())
                .unwrap_or_default();
            for page in windows.into_iter().filter(|&page| page != 0) {
                let found = send(page, psm::SIBLINGS, wparam, lparam);
                if found != 0 {
                    return answer(found as i64);
                }
            }
            return answer(0);
        }
        psm::APPLY => return answer(apply(window, false) as i64),
        psm::SET_TITLE_A => set_title(window, wparam, narrow_text(lparam)),
        psm::SET_TITLE_W => set_title(window, wparam, wide_text(lparam)),
        psm::SET_WIZARD_BUTTONS => set_wizard_buttons(window, lparam as u32),
        psm::SHOW_BUTTONS | psm::ENABLE_BUTTONS => {
            const NUMBERS: [(u64, i32); 4] = [
                (1, id::BACK),
                (2, id::NEXT),
                (4, id::FINISH),
                (0x10, id::CANCEL),
            ];
            for (bit, number) in NUMBERS.into_iter().filter(|(bit, _)| lparam & bit != 0) {
                let button = control(window, number);
                let on = wparam & bit != 0;
                // SAFETY: they are our own windows.
                unsafe {
                    match message {
                        psm::SHOW_BUTTONS => ShowWindow(button, if on { 5 } else { 0 }),
                        _ => EnableWindow(button, on as Bool),
                    };
                }
            }
            if let Some(sheet) = of(window) {
                place_buttons(sheet);
            }
        }
        psm::PRESS => {
            let all = [
                id::BACK,
                id::NEXT,
                id::FINISH,
                id::OK,
                id::APPLY,
                id::CANCEL,
                id::HELP,
            ];
            if let Some(&number) = all.get(wparam as usize) {
                press(window, number);
            }
        }
        psm::SET_FINISH_A | psm::SET_FINISH_W => {
            const ONLY_FINISH: u32 = 4;
            set_wizard_buttons(window, ONLY_FINISH);
            if lparam != 0 {
                let text = match message {
                    psm::SET_FINISH_A => narrow_text(lparam),
                    _ => wide_text(lparam),
                };
                set_text(control(window, id::FINISH), &text);
            }
            // SAFETY: it has no requirements.
            unsafe { ShowWindow(control(window, id::BACK), 0) };
        }
        psm::SET_NEXT_TEXT => set_text(control(window, id::NEXT), &wide_text(lparam)),
        psm::SET_BUTTON_TEXT => {
            let number = match wparam {
                1 => id::BACK,
                2 => id::NEXT,
                4 => id::FINISH,
                0x10 => id::CANCEL,
                _ => return FALSE as i64,
            };
            set_text(control(window, number), &wide_text(lparam));
        }
        psm::SET_HEADER_A | psm::SET_HEADER_W | psm::SET_SUBTITLE_A | psm::SET_SUBTITLE_W => {
            let text = match message {
                psm::SET_HEADER_A | psm::SET_SUBTITLE_A => narrow_text(lparam),
                _ => wide_text(lparam),
            };
            let which = matches!(message, psm::SET_SUBTITLE_A | psm::SET_SUBTITLE_W) as usize;
            let page = of(window).and_then(|sheet| sheet.pages.get_mut(wparam as usize));
            if let Some(page) = page {
                page.header[which] = text;
                crate::base::redraw(window);
            }
        }
        psm::TABS => return answer(of(window).map_or(0, |sheet| sheet.tabs) as i64),
        psm::IS_DIALOG_MESSAGE => return answer(is_dialog_message(window, lparam) as i64),
        // With this the program sees that one that does not wait has finished.
        psm::CURRENT_WINDOW => {
            let is_over = of(window).is_none_or(|sheet| sheet.is_over);
            return answer(if is_over {
                0
            } else {
                current_window(window) as i64
            });
        }
        psm::RESULT => return answer(of(window).map_or(-1, |sheet| sheet.result)),
        psm::RECALCULATE => {
            if let Some(sheet) = of(window) {
                arrange(sheet);
                let (area, page) = (page_area(sheet), current_window(window));
                move_to(page, &area);
            }
            return answer(1);
        }
        psm::WINDOW_TO_INDEX | psm::PAGE_TO_INDEX | psm::ID_TO_INDEX => {
            let at = of(window).and_then(|sheet| match message {
                psm::WINDOW_TO_INDEX => index_of_window(sheet, wparam),
                psm::ID_TO_INDEX => index_of_id(sheet, lparam),
                _ => {
                    let page = lparam as *const Page;
                    sheet
                        .pages
                        .iter()
                        .position(|own| ptr::eq(&raw const **own, page))
                }
            });
            return answer(at.map_or(-1, |at| at as i64));
        }
        psm::INDEX_TO_WINDOW | psm::INDEX_TO_PAGE | psm::INDEX_TO_ID => {
            let page = of(window).and_then(|sheet| sheet.pages.get(wparam as usize));
            return answer(page.map_or(0, |page| match message {
                psm::INDEX_TO_WINDOW => page.window as i64,
                psm::INDEX_TO_PAGE => &raw const **page as i64,
                _ => page.data.template as i64,
            }));
        }
        _ => return FALSE as i64,
    }
    TRUE as i64
}

unsafe fn open(source: *const SheetData, narrow: bool) -> i64 {
    const FAILED: i64 = -1;
    const LEAST: usize = 72;
    const PRECREATE: u32 = 2;
    /// Popup, with a title, with a system menu and with the dialog frame.
    const STYLE: u32 = 0x8000_0000 | 0x00C0_0000 | 0x0008_0000 | 0x80;
    const VISIBLE: u32 = 0x1000_0000;
    // SAFETY: the caller guarantees it. Old programs give fewer fields.
    unsafe {
        let size = source.cast::<u32>().read_unaligned() as usize;
        if size < LEAST {
            return FAILED;
        }
        let mut data: SheetData = core::mem::zeroed();
        let target = (&raw mut data).cast::<u8>();
        target.copy_from_nonoverlapping(source.cast(), size.min(size_of::<SheetData>()));

        let mut pages = Vec::new();
        let mut at = data.pages;
        for _ in 0..data.count {
            if data.flags & psh::PAGES_AS_DATA != 0 {
                let page = at as *const PageData;
                pages.extend(Page::new(page, narrow));
                at += page.cast::<u32>().read_unaligned() as u64;
            } else {
                let page = (at as *const u64).read_unaligned();
                if page != 0 {
                    pages.push(Box::from_raw(page as *mut Page));
                }
                at += 8;
            }
        }
        if pages.is_empty() {
            return FAILED;
        }
        let caption = text_of(data.caption, data.instance, narrow);
        let caption: Vec<u16> = match data.flags & psh::TITLE_WITH_PROPERTIES {
            0 => caption,
            _ => "Propiedades: ".encode_utf16().chain(caption).collect(),
        };
        let mut sheet = Sheet {
            window: 0,
            flags: data.flags,
            instance: data.instance,
            callback: data.callback,
            pages,
            current: None,
            tabs: 0,
            size: Point::default(),
            result: 0,
            applied: false,
            is_over: false,
            bold: 0,
            icon: icon_of(&data),
        };
        sheet.current = match data.flags & psh::START_BY_NAME {
            0 => Some(data.start as usize),
            _ if data.start < 0x1_0000 => index_of_id(&sheet, data.start),
            _ => {
                let wanted = text_of(data.start, 0, narrow);
                let same = |page: &Box<Page>| {
                    page.data.template >= 0x1_0000
                        && page.data.flags & psp::INDIRECT == 0
                        && text_of(page.data.template, 0, page.narrow) == wanted
                };
                sheet.pages.iter().position(same)
            }
        };
        let mut template = template::empty(STYLE | VISIBLE, &caption);
        if let Some(callback) = data
            .callback
            .filter(|_| data.flags & psh::USE_CALLBACK != 0)
        {
            callback(0, PRECREATE, template.as_mut_ptr() as u64);
        }
        let state = Box::into_raw(Box::new(sheet)) as u64;
        let (instance, parent) = (data.instance, data.parent);
        let procedure = procedure as DialogProcedure as usize as u64;
        let made =
            CreateDialogIndirectParamW(instance, template.as_ptr(), parent, procedure, state);
        match made {
            0 => FAILED,
            _ if data.flags & psh::MODELESS != 0 => made as i64,
            _ => wait(made, parent),
        }
    }
}

/// Runs a sheet until it ends, with its owner disabled, and destroys it.
fn wait(window: u64, owner: u64) -> i64 {
    // SAFETY: the pointers are our own, and the functions have no further requirements.
    unsafe {
        let blocked = owner != 0 && EnableWindow(owner, FALSE) == 0;
        let mut message: Message = core::mem::zeroed();
        while of(window).is_some_and(|sheet| !sheet.is_over) {
            match GetMessageW(&mut message, 0, 0, 0) {
                -1 => break,
                0 => {
                    // The program is closing: whoever opened it has to find out too.
                    PostQuitMessage(message.wparam as i32);
                    break;
                }
                _ => {}
            }
            if !is_dialog_message(window, &raw const message as u64) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let result = of(window).map_or(0, |sheet| sheet.result);
        if blocked {
            EnableWindow(owner, TRUE);
        }
        DestroyWindow(window);
        result
    }
}

fn icon_of(data: &SheetData) -> u64 {
    match data.flags & (psh::USE_ICON | psh::USE_ICON_ID) {
        0 => 0,
        flags if flags & psh::USE_ICON != 0 => data.icon,
        // SAFETY: whoever gave the data guarantees it.
        _ => unsafe { LoadIconW(data.instance, data.icon) },
    }
}

/// With those that wait, returns whether anything was saved; with the others, their window.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropertySheetW(data: *const SheetData) -> i64 {
    unsafe { open(data, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PropertySheetA(data: *const SheetData) -> i64 {
    unsafe { open(data, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePropertySheetPageW(page: *const PageData) -> u64 {
    unsafe { Page::new(page, false) }.map_or(0, |page| Box::into_raw(page) as u64)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePropertySheetPageA(page: *const PageData) -> u64 {
    unsafe { Page::new(page, true) }.map_or(0, |page| Box::into_raw(page) as u64)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DestroyPropertySheetPage(page: u64) -> Bool {
    if page == 0 {
        return FALSE;
    }
    // SAFETY: `CreatePropertySheetPage` made it, and it is not in any sheet.
    drop(unsafe { Box::from_raw(page as *mut Page) });
    TRUE
}
