//! What is used from Windows for the windows, with Rust types. `firewall.exe`, `fontview.exe` and
//! `viewer.exe` also use this file.

use ordenes::registry::{until_null, wide};
use std::ffi::{CStr, c_char};
use std::ptr::{null, null_mut};

pub type Procedure = unsafe extern "system" fn(usize, u32, usize, isize) -> isize;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// `MSG`.
#[repr(C)]
#[derive(Default)]
pub struct Message {
    pub window: usize,
    pub message: u32,
    pub w: usize,
    pub l: isize,
    pub time: u32,
    pub point: Point,
    pub private: u32,
}

/// `WNDCLASSW`.
#[repr(C)]
pub struct Class {
    pub style: u32,
    pub procedure: Procedure,
    pub extra: [i32; 2],
    pub instance: usize,
    pub icon: usize,
    pub cursor: usize,
    pub background: usize,
    pub menu: *const u16,
    pub name: *const u16,
}

/// `NMHDR`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Notice {
    pub from: Window,
    pub id: usize,
    pub code: i32,
}

/// `OPENFILENAMEW`.
#[repr(C)]
struct FileDialog {
    size: u32,
    owner: usize,
    instance: usize,
    filter: *const u16,
    custom: *mut u16,
    custom_size: u32,
    filter_index: u32,
    file: *mut u16,
    file_size: u32,
    title_file: *mut u16,
    title_file_size: u32,
    folder: *const u16,
    title: *const u16,
    flags: u32,
    offsets: [u16; 2],
    extension: *const u16,
    data: isize,
    hook: usize,
    template: *const u16,
    reserved: *mut u16,
    reserved_size: u32,
    more_flags: u32,
}

/// `BITMAPINFOHEADER`.
#[repr(C)]
#[derive(Default)]
pub struct BitmapHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    depth: u16,
    rest: [u32; 6],
}

impl BitmapHeader {
    /// Of 32 bits per pixel, and starting at the top.
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            size: size_of::<Self>() as u32,
            width,
            height: -height,
            planes: 1,
            depth: 32,
            rest: [0; 6],
        }
    }
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn RegisterClassW(class: *const Class) -> u16;
    pub fn LoadCursorW(module: usize, name: usize) -> usize;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: usize,
        menu: usize,
        instance: usize,
        parameter: usize,
    ) -> usize;
    pub fn DefWindowProcW(window: usize, message: u32, w: usize, l: isize) -> isize;
    fn SendMessageW(window: usize, message: u32, w: usize, l: isize) -> isize;
    fn PostMessageW(window: usize, message: u32, w: usize, l: isize) -> i32;
    fn PostQuitMessage(code: i32);
    fn GetMessageW(message: *mut Message, window: usize, first: u32, last: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn DestroyWindow(window: usize) -> i32;
    fn ShowWindow(window: usize, how: i32) -> i32;
    fn SetForegroundWindow(window: usize) -> i32;
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn IsIconic(window: usize) -> i32;
    fn MoveWindow(window: usize, x: i32, y: i32, width: i32, height: i32, paint: i32) -> i32;
    fn GetClientRect(window: usize, area: *mut Rect) -> i32;
    fn GetWindowRect(window: usize, area: *mut Rect) -> i32;
    fn InvalidateRect(window: usize, area: *const Rect, erase: i32) -> i32;
    fn GetWindowTextLengthW(window: usize) -> i32;
    fn GetWindowTextW(window: usize, text: *mut u16, size: i32) -> i32;
    fn SetWindowTextW(window: usize, text: *const u16) -> i32;
    fn GetFocus() -> usize;
    fn SetFocus(window: usize) -> usize;
    fn SetCapture(window: usize) -> usize;
    fn ReleaseCapture() -> i32;
    fn SetCursor(cursor: usize) -> usize;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn ScreenToClient(window: usize, point: *mut Point) -> i32;
    fn GetKeyState(key: i32) -> i16;
    fn FillRect(context: usize, area: *const Rect, brush: usize) -> i32;
    fn GetSysColorBrush(color: i32) -> usize;
    fn SystemParametersInfoW(what: u32, w: u32, l: *mut Rect, flags: u32) -> i32;
    fn CreateMenu() -> usize;
    fn CreatePopupMenu() -> usize;
    fn AppendMenuW(menu: usize, flags: u32, id: usize, text: *const u16) -> i32;
    fn SetMenuDefaultItem(menu: usize, item: u32, by_position: u32) -> i32;
    fn DestroyMenu(menu: usize) -> i32;
    fn TrackPopupMenu(
        menu: usize,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        window: usize,
        area: *const Rect,
    ) -> i32;
    fn MessageBoxW(window: usize, text: *const u16, title: *const u16, flags: u32) -> i32;
    fn OpenClipboard(window: usize) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, data: usize) -> usize;
    fn CloseClipboard() -> i32;
    pub fn DialogBoxIndirectParamW(
        instance: usize,
        template: *const u32,
        owner: usize,
        procedure: Procedure,
        parameter: isize,
    ) -> isize;
    pub fn EndDialog(dialog: usize, result: isize) -> i32;
    fn GetDlgItem(dialog: usize, id: i32) -> usize;
    fn SetWindowPos(
        window: usize,
        after: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    pub fn SetWindowLongPtrW(window: usize, at: i32, value: isize) -> isize;
    pub fn GetWindowLongPtrW(window: usize, at: i32) -> isize;
    pub fn SetTimer(window: usize, id: usize, milliseconds: u32, procedure: usize) -> usize;
}

#[link(name = "gdi32")]
unsafe extern "system" {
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
        precision: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> usize;
    pub fn CreateDIBSection(
        context: usize,
        information: *const BitmapHeader,
        usage: u32,
        bits: *mut *mut u32,
        section: usize,
        offset: u32,
    ) -> usize;
    fn DeleteObject(object: usize) -> i32;
}

#[link(name = "comctl32")]
unsafe extern "system" {
    fn InitCommonControlsEx(what: *const [u32; 2]) -> i32;
    fn ImageList_Create(width: i32, height: i32, flags: u32, count: i32, grow: i32) -> usize;
    fn ImageList_Add(list: usize, image: usize, mask: usize) -> i32;
    fn ImageList_GetIcon(list: usize, index: i32, flags: u32) -> usize;
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn GetOpenFileNameW(dialog: *mut FileDialog) -> i32;
    fn GetSaveFileNameW(dialog: *mut FileDialog) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> usize;
    fn GlobalLock(block: usize) -> *mut u16;
    fn GlobalUnlock(block: usize) -> i32;
    fn LoadLibraryW(name: *const u16) -> usize;
    fn GetProcAddress(module: usize, name: *const c_char) -> usize;
}

pub mod wm {
    pub const DESTROY: u32 = 0x02;
    pub const SIZE: u32 = 0x05;
    pub const SET_FOCUS: u32 = 0x07;
    pub const SET_REDRAW: u32 = 0x0B;
    pub const ERASE: u32 = 0x14;
    pub const SET_CURSOR: u32 = 0x20;
    pub const SET_FONT: u32 = 0x30;
    pub const NOTIFY: u32 = 0x4E;
    pub const CONTEXT_MENU: u32 = 0x7B;
    pub const KEY_DOWN: u32 = 0x100;
    pub const ALT_KEY_DOWN: u32 = 0x104;
    pub const INIT_DIALOG: u32 = 0x110;
    pub const COMMAND: u32 = 0x111;
    pub const TIMER: u32 = 0x113;
    pub const MOUSE_MOVE: u32 = 0x200;
    pub const LEFT_DOWN: u32 = 0x201;
    pub const LEFT_UP: u32 = 0x202;
    pub const CAPTURE_CHANGED: u32 = 0x215;
    /// Propios.
    pub const RELOAD: u32 = 0x8000;
    pub const EDIT_LABEL: u32 = 0x8001;
}

pub mod ws {
    pub const CHILD: u32 = 0x4000_0000;
    pub const VISIBLE: u32 = 0x1000_0000;
    pub const CLIP_CHILDREN: u32 = 0x0200_0000;
    pub const OVERLAPPED: u32 = 0x00CF_0000;
    pub const VSCROLL: u32 = 0x0020_0000;
    pub const GROUP: u32 = 0x0002_0000;
    pub const TAB_STOP: u32 = 0x0001_0000;
    pub const BORDER: u32 = 0x0080_0000;
}

/// A window or a control. Zero if there is none.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Window(pub usize);

// SAFETY of this block: the pointers are valid during each call, and a window number that is no
// longer valid only makes the function fail.
impl Window {
    pub fn create(
        class: &str,
        title: &str,
        style: u32,
        size: (i32, i32),
        parent: Self,
        menu: usize,
    ) -> Self {
        const DEFAULT: i32 = i32::MIN;
        let at = if parent == Self(0) { DEFAULT } else { 0 };
        let (class, title) = (wide(class), wide(title));
        Self(unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                style,
                at,
                at,
                size.0,
                size.1,
                parent.0,
                menu,
                0,
                0,
            )
        })
    }

    pub fn send(self, message: u32, w: usize, l: isize) -> isize {
        unsafe { SendMessageW(self.0, message, w, l) }
    }

    /// Sends a structure, which the control may fill in.
    pub fn send_with<T>(self, message: u32, w: usize, data: &mut T) -> isize {
        self.send(message, w, &raw mut *data as isize)
    }

    pub fn post(self, message: u32, w: usize, l: isize) {
        unsafe { PostMessageW(self.0, message, w, l) };
    }

    pub fn text(self) -> String {
        unsafe {
            let mut text = vec![0; GetWindowTextLengthW(self.0) as usize + 1];
            GetWindowTextW(self.0, text.as_mut_ptr(), text.len() as i32);
            until_null(&text)
        }
    }

    pub fn set_text(self, text: &str) {
        unsafe { SetWindowTextW(self.0, wide(text).as_ptr()) };
    }

    pub fn place(self, area: Rect) {
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        unsafe { MoveWindow(self.0, area.left, area.top, width.max(0), height.max(0), 1) };
    }

    /// Below the others of its parent, without painting over them.
    pub fn put_behind(self) {
        const STYLE: i32 = -16;
        const CLIP_SIBLINGS: isize = 0x0400_0000;
        const BOTTOM: usize = 1;
        const ONLY_THE_ORDER: u32 = 1 | 2 | 0x10;
        // SAFETY: they carry no pointers.
        unsafe {
            let style = GetWindowLongPtrW(self.0, STYLE);
            SetWindowLongPtrW(self.0, STYLE, style | CLIP_SIBLINGS);
            SetWindowPos(self.0, BOTTOM, 0, 0, 0, 0, ONLY_THE_ORDER);
        }
    }

    pub fn client(self) -> Rect {
        let mut area = Rect::default();
        unsafe { GetClientRect(self.0, &mut area) };
        area
    }

    pub fn area(self) -> Rect {
        let mut area = Rect::default();
        unsafe { GetWindowRect(self.0, &mut area) };
        area
    }

    pub fn repaint(self) {
        unsafe { InvalidateRect(self.0, null(), 1) };
    }

    /// Makes many changes in a control without drawing each one.
    pub fn quietly<T>(self, change: impl FnOnce() -> T) -> T {
        self.send(wm::SET_REDRAW, 0, 0);
        let result = change();
        self.send(wm::SET_REDRAW, 1, 0);
        self.repaint();
        result
    }

    pub fn show(self) {
        const NORMAL: i32 = 1;
        unsafe { ShowWindow(self.0, NORMAL) };
    }

    pub fn bring_to_front(self) {
        const RESTORE: i32 = 9;
        unsafe {
            if IsIconic(self.0) != 0 {
                ShowWindow(self.0, RESTORE);
            }
            SetForegroundWindow(self.0);
        }
    }

    pub fn close(self) {
        unsafe { DestroyWindow(self.0) };
    }

    pub fn focus(self) {
        unsafe { SetFocus(self.0) };
    }

    pub fn focused() -> Self {
        Self(unsafe { GetFocus() })
    }

    /// With any title, if none is given.
    pub fn find(class: &str, title: Option<&str>) -> Option<Self> {
        let title = title.map(wide);
        let title = title.as_ref().map_or(null(), |title| title.as_ptr());
        let found = unsafe { FindWindowW(wide(class).as_ptr(), title) };
        (found != 0).then_some(Self(found))
    }

    /// A control of a dialog.
    pub fn item(self, id: u16) -> Self {
        Self(unsafe { GetDlgItem(self.0, id.into()) })
    }

    /// Where the mouse is, from the corner of the window.
    pub fn mouse(self) -> Point {
        let mut point = mouse();
        unsafe { ScreenToClient(self.0, &mut point) };
        point
    }

    pub fn capture(self) {
        unsafe { SetCapture(self.0) };
    }

    // --- Cuadros ---

    fn message(self, text: &str, flags: u32) -> i32 {
        let title = wide(crate::title());
        unsafe { MessageBoxW(self.0, wide(text).as_ptr(), title.as_ptr(), flags) }
    }

    pub fn error(self, text: &str) {
        self.message(text, 0x10);
    }

    pub fn inform(self, text: &str) {
        self.message(text, 0x40);
    }

    pub fn ask(self, text: &str) -> bool {
        const YES_NO: u32 = 4;
        const WARNING: u32 = 0x30;
        const YES: i32 = 6;
        self.message(text, YES_NO | WARNING) == YES
    }

    /// Asks for a file to open it or to save it. `filter` is as Windows wants it: names and
    /// patterns, each one with its null.
    pub fn ask_file(
        self,
        title: &str,
        (filter, extension): (&str, &str),
        save: bool,
    ) -> Option<String> {
        const MUST_EXIST: u32 = 0x1000 | 0x800;
        const ASK_OVERWRITE: u32 = 0x2 | 0x800;
        const KEEP_FOLDER: u32 = 0x8;
        const EXPLORER: u32 = 0x8_0000;
        const HIDE_READ_ONLY: u32 = 0x4;
        let mut file = vec![0; 32768];
        let title = wide(title);
        let (filter, extension) = (wide(filter), wide(extension));
        let flags = if save { ASK_OVERWRITE } else { MUST_EXIST };
        let mut dialog = FileDialog {
            size: size_of::<FileDialog>() as u32,
            owner: self.0,
            instance: 0,
            filter: filter.as_ptr(),
            custom: null_mut(),
            custom_size: 0,
            filter_index: 1,
            file: file.as_mut_ptr(),
            file_size: file.len() as u32,
            title_file: null_mut(),
            title_file_size: 0,
            folder: null(),
            title: title.as_ptr(),
            flags: flags | KEEP_FOLDER | EXPLORER | HIDE_READ_ONLY,
            offsets: [0; 2],
            extension: extension.as_ptr(),
            data: 0,
            hook: 0,
            template: null(),
            reserved: null_mut(),
            reserved_size: 0,
            more_flags: 0,
        };
        let chosen = unsafe {
            match save {
                true => GetSaveFileNameW(&mut dialog),
                false => GetOpenFileNameW(&mut dialog),
            }
        };
        (chosen != 0).then(|| until_null(&file))
    }

    pub fn copy(self, text: &str) {
        const MOVEABLE: u32 = 2;
        const UNICODE: u32 = 13;
        let text = wide(text);
        // SAFETY: the block has the size of the text, and becomes the clipboard's.
        unsafe {
            if OpenClipboard(self.0) == 0 {
                return;
            }
            EmptyClipboard();
            let block = GlobalAlloc(MOVEABLE, 2 * text.len());
            let data = GlobalLock(block);
            if !data.is_null() {
                data.copy_from_nonoverlapping(text.as_ptr(), text.len());
                GlobalUnlock(block);
                SetClipboardData(UNICODE, block);
            }
            CloseClipboard();
        }
    }
}

// --- Mouse, keyboard and messages ---

pub fn mouse() -> Point {
    let mut point = Point::default();
    // SAFETY: the pointer is valid during the call.
    unsafe { GetCursorPos(&mut point) };
    point
}

pub fn release_mouse() {
    // SAFETY: no lleva punteros.
    unsafe { ReleaseCapture() };
}

pub mod cursor {
    pub const ARROW: usize = 32512;
    pub const WAIT: usize = 32514;
    pub const SIDES: usize = 32644;
}

pub fn set_cursor(name: usize) {
    // SAFETY: the name is the number of one of the Windows ones.
    unsafe { SetCursor(LoadCursorW(0, name)) };
}

pub fn is_pressed(key: i32) -> bool {
    // SAFETY: no lleva punteros.
    unsafe { GetKeyState(key) < 0 }
}

/// Handles the messages until the program is closed. `filter` can keep some.
pub fn run_messages(filter: impl Fn(&Message) -> bool) {
    let mut message = Message::default();
    // SAFETY: the pointer is valid during the calls.
    unsafe {
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            if !filter(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

pub fn quit() {
    // SAFETY: no lleva punteros.
    unsafe { PostQuitMessage(0) };
}

/// The size of the screen, without the taskbar.
pub fn work_area() -> (i32, i32) {
    const GET_WORK_AREA: u32 = 0x30;
    let mut area = Rect::default();
    // SAFETY: it is the structure it asks for.
    unsafe { SystemParametersInfoW(GET_WORK_AREA, 0, &mut area, 0) };
    (area.right - area.left, area.bottom - area.top)
}

// --- Dibujo ---

/// Windows colors for `fill`.
pub const FACE: i32 = 15;
pub const WHITE: i32 = 5;

/// A function that not every system has, or zero. What the program is linked to has to be everywhere,
/// also in Windows.
pub fn lookup(library: &str, name: &CStr) -> usize {
    // SAFETY: both texts end in a null.
    unsafe {
        match LoadLibraryW(wide(library).as_ptr()) {
            0 => 0,
            module => GetProcAddress(module, name.as_ptr()),
        }
    }
}

/// The program knows how to draw itself with dark colors, if they are chosen.
pub fn use_dark_colors() {
    let function = lookup("user32.dll", c"MiosUseDarkColors");
    if function != 0 {
        // SAFETY: it is the one of windrost, which carries no pointers.
        unsafe {
            let use_them: extern "system" fn(i32) -> i32 = std::mem::transmute(function);
            use_them(1);
        }
    }
}

pub fn fill(context: usize, area: Rect, color: i32) {
    // SAFETY: the pointer is valid during the call.
    unsafe { FillRect(context, &area, GetSysColorBrush(color)) };
}

pub fn font(name: &str, height: i32) -> usize {
    const CLEAR_TYPE: u32 = 5;
    let name = wide(name);
    // SAFETY: the name ends in a null.
    unsafe {
        CreateFontW(
            -height,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            CLEAR_TYPE,
            0,
            name.as_ptr(),
        )
    }
}

pub fn delete_font(font: usize) {
    // SAFETY: it carries no pointers, and no control uses it any more.
    unsafe { DeleteObject(font) };
}

pub fn start_controls() {
    const LISTS: u32 = 1;
    const TREES: u32 = 2;
    // SAFETY: it is the structure it asks for.
    unsafe { InitCommonControlsEx(&[8, LISTS | TREES]) };
}

/// List of images of `side` pixels per side. The colors are `AARRGGBB`.
pub fn images(side: usize, all: &[Vec<u32>]) -> usize {
    const COLOR_32: u32 = 0x20;
    let header = BitmapHeader::new(side as i32, side as i32);
    // SAFETY: the bitmap has room for all the pixels, and the list keeps a copy.
    unsafe {
        let list = ImageList_Create(side as i32, side as i32, COLOR_32, all.len() as i32, 1);
        for image in all {
            assert_eq!(image.len(), side * side);
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(0, &header, 0, &mut bits, 0, 0);
            if !bits.is_null() {
                bits.copy_from_nonoverlapping(image.as_ptr(), image.len());
                ImageList_Add(list, bitmap, 0);
                DeleteObject(bitmap);
            }
        }
        list
    }
}

pub fn icon(images: usize, index: i32) -> usize {
    // SAFETY: no lleva punteros.
    unsafe { ImageList_GetIcon(images, index, 0) }
}

// --- Menus ---

/// What there can be in a menu.
pub enum Entry {
    /// With its number. The shortcut goes after a tab.
    Command(&'static str, u16),
    Line,
    Menu(&'static str, &'static [Entry]),
}

fn fill_menu(menu: usize, entries: &[Entry]) -> usize {
    const SEPARATOR: u32 = 0x800;
    const POPUP: u32 = 0x10;
    for entry in entries {
        let (flags, id, text) = match entry {
            Entry::Command(text, id) => (0, *id as usize, *text),
            Entry::Line => (SEPARATOR, 0, ""),
            // SAFETY: it carries no pointers. The menu becomes the property of the one that
            // contains it.
            Entry::Menu(text, inside) => unsafe {
                (POPUP, fill_menu(CreatePopupMenu(), inside), *text)
            },
        };
        // SAFETY: the text ends in a null.
        unsafe { AppendMenuW(menu, flags, id, wide(text).as_ptr()) };
    }
    menu
}

/// The menu of a window.
pub fn menu_bar(entries: &[Entry]) -> usize {
    // SAFETY: no lleva punteros.
    fill_menu(unsafe { CreateMenu() }, entries)
}

/// Opens a menu and sends the window whatever is chosen. `bold` is the command of the double click.
pub fn pop_up(window: Window, entries: &[Entry], at: Point, bold: Option<u16>) {
    // SAFETY: the menu is from here.
    unsafe {
        let menu = fill_menu(CreatePopupMenu(), entries);
        if let Some(bold) = bold {
            SetMenuDefaultItem(menu, bold.into(), 0);
        }
        TrackPopupMenu(menu, 0, at.x, at.y, 0, window.0, null());
        DestroyMenu(menu);
    }
}
