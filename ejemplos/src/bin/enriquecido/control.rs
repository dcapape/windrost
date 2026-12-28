//! What the tests share: the control, its structures and the notifications it sends.

use std::cell::Cell;
use std::ptr::null;

pub type Handle = u64;
pub type Procedure = unsafe extern "system" fn(Handle, u32, u64, u64) -> u64;

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
struct Class {
    style: u32,
    procedure: Option<Procedure>,
    class_extra: i32,
    window_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    name: *const u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Message {
    window: Handle,
    message: u32,
    wparam: u64,
    lparam: u64,
    time: u32,
    x: i32,
    y: i32,
    private: u32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: Handle,
        menu: Handle,
        instance: Handle,
        parameter: u64,
    ) -> Handle;
    pub fn GetClassInfoW(instance: Handle, name: *const u16, class: *mut [u64; 9]) -> i32;
    pub fn DestroyWindow(window: Handle) -> i32;
    pub fn DefWindowProcW(window: Handle, message: u32, wparam: u64, lparam: u64) -> u64;
    pub fn SendMessageW(window: Handle, message: u32, wparam: u64, lparam: u64) -> u64;
    pub fn SendMessageA(window: Handle, message: u32, wparam: u64, lparam: u64) -> u64;
    pub fn GetMessageW(message: *mut Message, window: Handle, first: u32, last: u32) -> i32;
    pub fn TranslateMessage(message: *const Message) -> i32;
    pub fn DispatchMessageW(message: *const Message) -> u64;
    pub fn PostQuitMessage(code: i32);
    pub fn GetClientRect(window: Handle, area: *mut Rect) -> i32;
    pub fn MoveWindow(window: Handle, x: i32, y: i32, w: i32, h: i32, redraw: i32) -> i32;
    pub fn SetFocus(window: Handle) -> Handle;
    pub fn ShowWindow(window: Handle, how: i32) -> i32;
    pub fn GetDC(window: Handle) -> Handle;
    pub fn ReleaseDC(window: Handle, context: Handle) -> i32;
    fn GetKeyboardState(keys: *mut [u8; 256]) -> i32;
    fn SetKeyboardState(keys: *const [u8; 256]) -> i32;
    fn GetWindowLongPtrW(window: Handle, at: i32) -> i64;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn LoadLibraryW(name: *const u16) -> Handle;
    fn GetLastError() -> u32;
    fn GetModuleHandleW(name: *const u16) -> Handle;
}

pub const POPUP: u32 = 0x8000_0000;
pub const CHILD: u32 = 0x4000_0000;
pub const VISIBLE: u32 = 0x1000_0000;
pub const BORDER: u32 = 0x0080_0000;
pub const VERTICAL: u32 = 0x0020_0000;
pub const HORIZONTAL: u32 = 0x0010_0000;

/// Control styles.
pub mod es {
    pub const MULTILINE: u32 = 0x4;
    pub const PASSWORD: u32 = 0x20;
    pub const AUTO_VERTICAL: u32 = 0x40;
    pub const AUTO_HORIZONTAL: u32 = 0x80;
    pub const KEEP_SELECTION: u32 = 0x100;
    pub const READ_ONLY: u32 = 0x800;
    pub const WANT_RETURN: u32 = 0x1000;
}

pub const SET_TEXT: u32 = 0xC;
pub const GET_TEXT: u32 = 0xD;
pub const GET_TEXT_LENGTH: u32 = 0xE;
pub const NOTIFY: u32 = 0x4E;
pub const KEY_DOWN: u32 = 0x100;
pub const CHARACTER: u32 = 0x102;
pub const COMMAND: u32 = 0x111;

/// Text box messages.
pub mod em {
    pub const GET_SELECTION: u32 = 0xB0;
    pub const SET_SELECTION: u32 = 0xB1;
    pub const IS_MODIFIED: u32 = 0xB8;
    pub const SET_MODIFIED: u32 = 0xB9;
    pub const LINE_COUNT: u32 = 0xBA;
    pub const LINE_START: u32 = 0xBB;
    pub const LINE_LENGTH: u32 = 0xC1;
    pub const REPLACE: u32 = 0xC2;
    pub const GET_LINE: u32 = 0xC4;
    pub const CAN_UNDO: u32 = 0xC6;
    pub const UNDO: u32 = 0xC7;
    pub const LINE_OF: u32 = 0xC9;
    pub const FORGET_UNDO: u32 = 0xCD;
    pub const GET_LIMIT: u32 = 0xD5;
    pub const PLACE_OF: u32 = 0xD6;
    pub const FROM_POINT: u32 = 0xD7;
    pub const GET_AREA: u32 = 0xB2;
    pub const SET_AREA: u32 = 0xB3;
    pub const SCROLL_LINES: u32 = 0xB6;
    pub const FIRST_LINE: u32 = 0xCE;
    pub const SET_MARGINS: u32 = 0xD3;
    // Those of the rich text box.
    pub const GET_RANGE: u32 = 0x434;
    pub const SET_LONG_LIMIT: u32 = 0x435;
    pub const LONG_LINE_OF: u32 = 0x436;
    pub const SET_RANGE: u32 = 0x437;
    pub const FORMAT_RANGE: u32 = 0x439;
    pub const GET_FORMAT: u32 = 0x43A;
    pub const GET_EVENTS: u32 = 0x43B;
    pub const GET_PARAGRAPH: u32 = 0x43D;
    pub const SELECTED_TEXT: u32 = 0x43E;
    pub const SELECTION_TYPE: u32 = 0x442;
    pub const SET_BACK: u32 = 0x443;
    pub const SET_FORMAT: u32 = 0x444;
    pub const SET_EVENTS: u32 = 0x445;
    pub const SET_PARAGRAPH: u32 = 0x447;
    pub const STREAM_IN: u32 = 0x449;
    pub const STREAM_OUT: u32 = 0x44A;
    pub const TEXT_RANGE: u32 = 0x44B;
    pub const FIND_BREAK: u32 = 0x44C;
    pub const SET_OPTIONS: u32 = 0x44D;
    pub const GET_OPTIONS: u32 = 0x44E;
    pub const SET_UNDO_LIMIT: u32 = 0x452;
    pub const REDO: u32 = 0x454;
    pub const CAN_REDO: u32 = 0x455;
    pub const UNDO_NAME: u32 = 0x456;
    pub const REDO_NAME: u32 = 0x457;
    pub const STOP_GROUP: u32 = 0x458;
    pub const SET_MODE: u32 = 0x459;
    pub const GET_MODE: u32 = 0x45A;
    pub const FIND_LINKS: u32 = 0x45B;
    pub const FINDS_LINKS: u32 = 0x45C;
    pub const GET_TEXT_EX: u32 = 0x45E;
    pub const TEXT_LENGTH_EX: u32 = 0x45F;
    pub const SET_TEXT_EX: u32 = 0x461;
    pub const FIND: u32 = 0x47B;
    pub const FIND_EX: u32 = 0x47C;
    pub const REQUEST_SIZE: u32 = 0x441;
    pub const SET_TARGET: u32 = 0x448;
    pub const GET_SCROLL: u32 = 0x4DD;
    pub const SET_SCROLL: u32 = 0x4DE;
    pub const SET_SIZE: u32 = 0x4DF;
    pub const GET_ZOOM: u32 = 0x4E0;
    pub const SET_ZOOM: u32 = 0x4E1;
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn error() -> u32 {
    // SAFETY: it only reads a number.
    unsafe { GetLastError() }
}

/// Reads a field of a structure given by Windows.
///
/// # Safety
/// The address is that of a structure that has that field.
pub unsafe fn field<T: Copy>(address: u64, at: usize) -> T {
    // SAFETY: the caller guarantees it.
    unsafe { ((address as usize + at) as *const T).read_unaligned() }
}

/// `CHARFORMAT2W`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Format {
    pub size: u32,
    pub mask: u32,
    pub effects: u32,
    pub height: i32,
    pub offset: i32,
    pub color: u32,
    pub charset: u8,
    pub pitch: u8,
    pub face: [u16; 32],
    /// The one that C++ leaves after `CHARFORMATW`.
    pub gap: u16,
    pub weight: u16,
    pub spacing: i16,
    pub back: u32,
    pub language: u32,
    pub cookie: u32,
    pub style: i16,
    pub kerning: u16,
    pub underline: u8,
    pub animation: u8,
    pub author: u8,
    pub underline_color: u8,
}

impl Format {
    pub fn new(mask: u32, effects: u32) -> Self {
        Self {
            size: size_of::<Self>() as u32,
            mask,
            effects,
            ..Self::default()
        }
    }

    pub fn name(&self) -> String {
        let end = self.face.iter().position(|&unit| unit == 0);
        String::from_utf16_lossy(&self.face[..end.unwrap_or(32)])
    }

    pub fn face(name: &str) -> Self {
        let mut new = Self::new(0x2000_0000, 0);
        for (target, unit) in new.face.iter_mut().zip(name.encode_utf16()) {
            *target = unit;
        }
        new
    }
}

/// `PARAFORMAT2`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Paragraph {
    pub size: u32,
    pub mask: u32,
    pub numbering: u16,
    pub effects: u16,
    pub start: i32,
    pub right: i32,
    pub offset: i32,
    pub alignment: u16,
    pub tab_count: i16,
    pub tabs: [i32; 32],
    pub before: i32,
    pub after: i32,
    pub line_spacing: i32,
    pub style: i16,
    pub rule: u8,
    pub outline: u8,
    pub shading: [u16; 2],
    pub number_start: u16,
    pub number_style: u16,
    pub number_tab: u16,
    pub border: [u16; 3],
}

impl Paragraph {
    pub fn new(mask: u32) -> Self {
        // SAFETY: all its fields are numbers.
        let empty: Self = unsafe { std::mem::zeroed() };
        Self {
            size: size_of::<Self>() as u32,
            mask,
            ..empty
        }
    }
}

thread_local! {
    pub static LOGGING: Cell<bool> = const { Cell::new(false) };
    /// What is replied to `EN_PROTECTED`.
    pub static FORBID: Cell<bool> = const { Cell::new(false) };
    /// To write the rectangle of `EN_REQUESTRESIZE`.
    pub static REQUESTED: Cell<bool> = const { Cell::new(false) };
}

/// Writes the notifications while an action lasts.
pub fn logged<T>(action: impl FnOnce() -> T) -> T {
    LOGGING.set(true);
    let result = action();
    LOGGING.set(false);
    result
}

/// Writes the notifications of the control it contains.
pub unsafe extern "system" fn listener(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    // SAFETY: it is the data that Windows sends.
    unsafe {
        match message {
            NOTIFY => {
                let code: u32 = field(l, 16);
                if code == 0x701 && REQUESTED.get() {
                    println!("    tamaño pedido: {:?}", field::<Rect>(l, 24));
                } else if LOGGING.get() {
                    let (a, b): (i32, i32) = match code {
                        0x702 => (field(l, 24), field(l, 28)),
                        0x704 | 0x70B => (field(l, 44), field(l, 48)),
                        _ => (0, 0),
                    };
                    let more: u32 = match code {
                        0x702 => field::<u16>(l, 32) as u32,
                        0x700 | 0x704 | 0x70B => field(l, 24),
                        _ => 0,
                    };
                    println!("    aviso {code:#x}: {a} {b} {more:#x}");
                }
                return (code == 0x704 && FORBID.get()) as u64;
            }
            COMMAND if LOGGING.get() => println!("    orden {:#x}", w >> 16 & 0xFFFF),
            _ => {}
        }
        DefWindowProcW(window, message, w, l)
    }
}

pub fn register(name: &str, procedure: Procedure) {
    let name = wide(name);
    // SAFETY: the pointers are valid during the call.
    unsafe {
        RegisterClassW(&Class {
            style: 3,
            procedure: Some(procedure),
            class_extra: 0,
            window_extra: 0,
            instance: GetModuleHandleW(null()),
            icon: 0,
            cursor: 0,
            background: 16,
            menu: null(),
            name: name.as_ptr(),
        });
    }
}

pub fn create(
    class: &str,
    title: &str,
    style: u32,
    [x, y, w, h]: [i32; 4],
    parent: Handle,
    id: u64,
) -> Handle {
    let (class, title) = (wide(class), wide(title));
    // SAFETY: the pointers are valid during the call.
    unsafe {
        let instance = GetModuleHandleW(null());
        let (class, title) = (class.as_ptr(), title.as_ptr());
        CreateWindowExW(0, class, title, style, x, y, w, h, parent, id, instance, 0)
    }
}

pub struct Rich(pub Handle);

impl Rich {
    /// A multiline one, inside a window that is not seen.
    pub fn new() -> Self {
        Self::with_style(es::MULTILINE | es::AUTO_VERTICAL | es::WANT_RETURN | VERTICAL)
    }

    pub fn with_style(style: u32) -> Self {
        let parent = create("madre", "", POPUP, [-4000, -3000, 500, 400], 0, 0);
        let area = [0, 0, 400, 300];
        Self(create(
            "RICHEDIT50W",
            "",
            CHILD | VISIBLE | style,
            area,
            parent,
            7,
        ))
    }

    pub fn send(&self, message: u32, w: u64, l: u64) -> i64 {
        // SAFETY: the caller gives valid pointers if the message needs them.
        unsafe { SendMessageW(self.0, message, w, l) as i64 }
    }

    /// Sends a message that receives or returns a structure.
    pub fn with<T: ?Sized>(&self, message: u32, w: u64, data: &mut T) -> i64 {
        self.send(message, w, (&raw mut *data).cast::<u8>() as u64)
    }

    /// Sends and writes the reply, with the notifications.
    pub fn ask(&self, name: &str, message: u32, w: u64, l: u64) -> i64 {
        let answer = logged(|| self.send(message, w, l));
        println!("  {name}: {answer}");
        answer
    }

    pub fn set(&self, text: &str) -> i64 {
        self.send(SET_TEXT, 0, wide(text).as_ptr() as u64)
    }

    pub fn text(&self) -> String {
        let mut text = vec![0u16; 5000];
        let count = self.send(GET_TEXT, 5000, text.as_mut_ptr() as u64);
        String::from_utf16_lossy(&text[..count as usize])
    }

    pub fn select(&self, first: i32, last: i32) -> i64 {
        self.with(em::SET_RANGE, 0, &mut [first, last])
    }

    pub fn selection(&self) -> [i32; 2] {
        let mut range = [0; 2];
        self.with(em::GET_RANGE, 0, &mut range);
        range
    }

    pub fn replace(&self, text: &str) {
        self.send(em::REPLACE, 1, wide(text).as_ptr() as u64);
    }

    pub fn show(&self, name: &str) {
        println!("  {name}: {:?} {:?}", self.text(), self.selection());
    }

    /// The format of the selection, or the default one.
    pub fn format(&self, chosen: bool) -> Format {
        let mut format = Format::new(0, 0);
        self.with(em::GET_FORMAT, chosen as u64, &mut format);
        format
    }

    pub fn set_format(&self, scope: u64, mut format: Format) -> i64 {
        self.with(em::SET_FORMAT, scope, &mut format)
    }

    pub fn paragraph(&self) -> Paragraph {
        let mut format = Paragraph::new(0);
        self.with(em::GET_PARAGRAPH, 0, &mut format);
        format
    }

    pub fn set_paragraph(&self, mut format: Paragraph) -> i64 {
        self.with(em::SET_PARAGRAPH, 0, &mut format)
    }

    pub fn type_text(&self, text: &str) {
        for unit in text.encode_utf16() {
            self.send(CHARACTER, unit as u64, 1);
        }
    }

    pub fn back(&self, times: usize) {
        for _ in 0..times {
            self.key(0x08, &[]);
        }
    }

    /// The text as it stores it, without changing the line breaks.
    pub fn raw(&self) -> String {
        let mut text = vec![0u16; 5000];
        let asked = [10000u32, 0, 1200, 0, 0, 0, 0];
        let (asked, target) = (asked.as_ptr() as u64, text.as_mut_ptr() as u64);
        let count = self.send(em::GET_TEXT_EX, asked, target);
        String::from_utf16_lossy(&text[..count as usize])
    }

    /// Presses a key with others already pressed.
    pub fn key(&self, code: u64, held: &[usize]) {
        // SAFETY: the pointers are valid.
        unsafe {
            let mut keys = [0; 256];
            GetKeyboardState(&mut keys);
            let before = keys;
            for &key in held {
                keys[key] = 0x80;
            }
            SetKeyboardState(&keys);
            self.send(KEY_DOWN, code, 1);
            SetKeyboardState(&before);
        }
    }

    pub fn style(&self) -> u32 {
        // SAFETY: it only reads a number.
        unsafe { GetWindowLongPtrW(self.0, -16) as u32 }
    }
}

impl Drop for Rich {
    fn drop(&mut self) {
        // SAFETY: it only carries a window.
        unsafe { DestroyWindow(self.0) };
    }
}
