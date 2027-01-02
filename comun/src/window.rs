//! What `user32` and `gdi32` ask of the kernel. On Windows it is the `win32k.sys` part, which is
//! not documented: the operations are specific to windrost.

/// Windows `RECT`. The right and bottom edges are excluded.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn sized(left: i32, top: i32, width: i32, height: i32) -> Self {
        Self::new(
            left,
            top,
            left.saturating_add(width),
            top.saturating_add(height),
        )
    }

    pub const fn width(&self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    pub const fn height(&self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }

    pub const fn is_empty(&self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }

    pub const fn contains(&self, x: i32, y: i32) -> bool {
        self.left <= x && x < self.right && self.top <= y && y < self.bottom
    }

    pub const fn offset(&self, x: i32, y: i32) -> Self {
        Self::new(
            self.left.saturating_add(x),
            self.top.saturating_add(y),
            self.right.saturating_add(x),
            self.bottom.saturating_add(y),
        )
    }

    pub fn intersect(&self, other: &Self) -> Self {
        let common = Self::new(
            self.left.max(other.left),
            self.top.max(other.top),
            self.right.min(other.right),
            self.bottom.min(other.bottom),
        );
        match common.is_empty() {
            true => Self::default(),
            false => common,
        }
    }

    /// The smallest one that contains both. An empty one does not count.
    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Self::new(
            self.left.min(other.left),
            self.top.min(other.top),
            self.right.max(other.right),
            self.bottom.max(other.bottom),
        )
    }
}

/// Windows `MSG`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Message {
    pub window: u64,
    pub message: u32,
    pub reserved0: u32,
    pub wparam: u64,
    pub lparam: u64,
    pub time: u32,
    pub x: i32,
    pub y: i32,
    pub reserved1: u32,
}

/// What `GET_MESSAGE` returns.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Retrieved {
    pub message: Message,
    pub kind: u32,
    pub reserved: u32,
    /// What to reply with, if it is `SENT`.
    pub reply: u64,
}

impl Retrieved {
    pub const NONE: u32 = 0;
    /// To be delivered as is.
    pub const POSTED: u32 = 1;
    /// Sent with `SendMessage` by another thread, which waits for a reply.
    pub const SENT: u32 = 2;
    /// From the mouse, in screen coordinates: it remains to be known which part of the window it is
    /// over.
    pub const MOUSE: u32 = 3;
    /// A notification for `user32`: `ACTIVATED` or `DEACTIVATED`.
    pub const SYSTEM: u32 = 4;
    /// The awaited reply has arrived, in `message.lparam`.
    pub const REPLIED: u32 = 5;
    /// Whoever had to reply no longer exists.
    pub const FAILED: u32 = 6;
}

/// What is sent, without a window, to a thread with system-wide hooks. They are not Windows
/// messages. If it replies anything other than zero, nobody else receives it.
///
/// The two halves of `wparam` hold the message and the key, or how far the wheel turns; those of
/// `lparam`, its code and its options, or where the pointer is.
pub const LOW_KEY: u32 = 0x0001_0002;
pub const LOW_MOUSE: u32 = 0x0001_0003;

/// Notifications of `Retrieved::SYSTEM`.
pub const ACTIVATED: u32 = 1;
pub const DEACTIVATED: u32 = 2;
/// The mouse capture has ended without the program releasing it.
pub const CAPTURE_LOST: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NewWindow {
    pub class: *const u16,
    pub title: *const u16,
    pub class_length: u32,
    pub title_length: u32,
    pub style: u32,
    pub ex_style: u32,
    pub parent: u64,
    pub owner: u64,
    /// Relative to the client area of the parent, or to the screen.
    pub frame: Rect,
    /// Client area, relative to the corner of the window.
    pub client: Rect,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct WindowInfo {
    /// In screen coordinates.
    pub frame: Rect,
    pub client: Rect,
    /// What remains to be drawn, relative to the client area.
    pub update: Rect,
    pub parent: u64,
    pub owner: u64,
    pub process: u32,
    pub thread: u32,
    pub style: u32,
    pub ex_style: u32,
    /// The background has to be erased before drawing.
    pub erase: u32,
    /// Visible, as are all the ones that contain it.
    pub visible: u32,
}

/// Change of position, size or order.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Placement {
    pub frame: Rect,
    pub client: Rect,
    /// The window that will be above it, or `TOP`, `BOTTOM`...
    pub after: u64,
    pub flags: u32,
    pub reserved: u32,
}

impl Placement {
    pub const TOP: u64 = 0;
    pub const BOTTOM: u64 = 1;
    pub const TOPMOST: u64 = u64::MAX;
    pub const NOT_TOPMOST: u64 = u64::MAX - 1;

    pub const BOUNDS: u32 = 1;
    pub const ORDER: u32 = 2;
}

/// Pixels that go from the program's memory to the window.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Present {
    /// First pixel of the whole window, not just of what changes.
    pub pixels: *const u32,
    pub width: u32,
    pub height: u32,
    pub changed: Rect,
}

/// How many times per second a program is told that the screen is renewed. No machine says when it
/// really is: it goes by the clock.
pub const REFRESH_RATE: u32 = 60;

/// What the frame of a window takes of its client area, for `SET_GLASS`. There the opacity of each
/// pixel counts, with its color already multiplied by it: the frame is seen behind.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Glass {
    /// Left, right, top and bottom, as in `MARGINS`. With any negative one, it takes everything.
    pub margins: [i32; 4],
    /// That of the frame.
    pub color: u32,
    /// In the rest of the client area the opacity counts too, and what is under the window is seen.
    pub is_clear: u32,
    /// The top of the frame, with its title and its buttons, from the corner of the window.
    pub strip: *const u32,
    pub strip_width: u32,
    pub strip_height: u32,
}

/// How the composition of the screen is going, for `COMPOSITION`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Composition {
    /// How many times something has been composed.
    pub frames: u64,
    /// The last one, by the clock of `NtQueryPerformanceCounter`.
    pub last: i64,
    /// Whether something is yet to be composed.
    pub is_pending: u32,
    pub reserved: u32,
}

/// What is changed of a thumbnail, for `SET_THUMBNAIL`: `DWM_THUMBNAIL_PROPERTIES` without packing.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct ThumbnailChange {
    /// Which of the following count.
    pub which: u32,
    /// Relative to the client area of the window that shows it.
    pub place: Rect,
    /// The part of the other one that is seen.
    pub part: Rect,
    pub opacity: u32,
    pub is_visible: u32,
    pub only_client: u32,
}

impl ThumbnailChange {
    pub const PLACE: u32 = 1;
    pub const PART: u32 = 2;
    pub const OPACITY: u32 = 4;
    pub const IS_VISIBLE: u32 = 8;
    pub const ONLY_CLIENT: u32 = 16;
    pub const ALL: u32 = 31;
}

/// State of the input as seen by a thread.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct InputState {
    pub focus: u64,
    pub active: u64,
    pub capture: u64,
    pub foreground: u64,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Operations of `WINDOW_CONTROL`: `(operation, window, a, b, c, d)`.
pub mod operation {
    /// `(*NewWindow, *u64)`
    pub const CREATE: u32 = 0;
    pub const DESTROY: u32 = 1;
    /// `(*WindowInfo)`
    pub const INFO: u32 = 2;
    /// `(style, ex_style)`
    pub const SET_STYLE: u32 = 3;
    /// `(*u16, longitud)`
    pub const SET_TITLE: u32 = 4;
    /// `(*u16, capacidad, *u32 longitud, clase en vez de título)`
    pub const GET_TEXT: u32 = 5;
    /// `(*Placement)`
    pub const PLACE: u32 = 6;
    /// `(*Present)`
    pub const PRESENT: u32 = 7;
    /// `(*Rect o cero, borrar)`
    pub const INVALIDATE: u32 = 8;
    /// `(*Rect o cero)`
    pub const VALIDATE: u32 = 9;
    /// `(*Retrieved, primero, último, WAIT | KEEP...)`
    pub const GET_MESSAGE: u32 = 10;
    /// `(mensaje, wparam, lparam)`
    pub const POST: u32 = 11;
    /// `(hilo, mensaje, wparam, lparam)`
    pub const POST_THREAD: u32 = 12;
    /// `(mensaje, wparam, lparam, *u64 con qué recoger la respuesta)`
    pub const SEND: u32 = 13;
    /// `(respuesta, milisegundos, *Retrieved)`
    pub const AWAIT_REPLY: u32 = 14;
    /// `(respuesta, resultado)`
    pub const REPLY: u32 = 15;
    /// `(identificador, milisegundos, función)`
    pub const SET_TIMER: u32 = 16;
    pub const KILL_TIMER: u32 = 17;
    /// Gives the thread's focus to the window.
    pub const SET_FOCUS: u32 = 18;
    /// Brings the window to the foreground. `(*u64 the previous one)`
    pub const SET_FOREGROUND: u32 = 19;
    pub const SET_CAPTURE: u32 = 20;
    /// `(*InputState)`
    pub const STATE: u32 = 21;
    /// `(*[u8; 256], el estado de ahora mismo y no el del último mensaje)`
    pub const KEYS: u32 = 22;
    /// `(forma)`
    pub const SET_CURSOR: u32 = 23;
    /// `(x, y)`
    pub const MOVE_CURSOR: u32 = 24;
    /// Windows it contains, from top to bottom. `(*u64, capacity, *u32 how many)`
    pub const CHILDREN: u32 = 25;
    /// `(x, y, *u64)`
    pub const FROM_POINT: u32 = 26;
    /// An object to wait on for messages to arrive. `(*u64)`
    pub const QUEUE: u32 = 27;
    /// Character of a keyboard message. `(lparam, *u32)`
    pub const CHARACTER: u32 = 28;
    /// Notifies when the mouse leaves the window. `(poner o quitar)`
    pub const TRACK: u32 = 29;
    /// `(opacidad, color transparente, LAYER_*)`
    pub const SET_LAYER: u32 = 30;
    /// `(código)`
    pub const QUIT: u32 = 31;
    pub const SET_PARENT: u32 = 32;
    /// `(formato, *u8, longitud)`. Without a format, empties it.
    pub const SET_CLIPBOARD: u32 = 33;
    /// `(formato, *u8, capacidad, *u32 longitud)`
    pub const GET_CLIPBOARD: u32 = 34;
    /// `(*u32, capacidad, *u32 cuántos, *u32 número de cambios)`
    pub const CLIPBOARD_FORMATS: u32 = 35;
    /// Kinds of messages waiting. `(*u32)`
    pub const QUEUE_STATUS: u32 = 36;
    /// Pixels of the border that are not seen, except at the top. `(width)`
    pub const SET_MARGIN: u32 = 37;
    /// The window is the new one that sees clipboard changes. `(*u64 the previous one, to change
    /// it)`
    pub const CLIPBOARD_VIEWER: u32 = 38;
    /// Input from a simulated mouse, as in `mouse_event`. `(opciones, x, y, rueda)`
    pub const MOUSE: u32 = 39;
    /// A `WM_PAINT` even if nothing remains to be drawn.
    pub const REPAINT: u32 = 40;
    /// Whether the window's program has stopped attending to it. `(*u32)`
    pub const IS_HUNG: u32 = 41;
    /// A simulated key, as in `SendInput`: its code on the keyboard or, if it has none, the
    /// character it types. `(code, character, options)`
    pub const KEY: u32 = 42;
    /// The part of the screen that the bars leave free. `(*Rect, cambiarla)`
    pub const WORK_AREA: u32 = 43;
    /// This thread wants to see everyone's keyboard or mouse before anyone else. `(LOW_KEY or
    /// LOW_MOUSE, yes or no)`
    pub const LOW_HOOK: u32 = 44;
    /// A pointer drawn by the program, with the color multiplied by the opacity. `(*u32, width and
    /// height, column and row of the active point, *motion)`, 32 bits each. The motion, if there is
    /// one, is three 64-bit numbers: how many images it has, where the steps are and how many there
    /// are. Each step is the number of its image and its milliseconds.
    pub const CURSOR_IMAGE: u32 = 45;
    /// The only part of the window that is seen, relative to its corner. `(*Rect, how many, to trim
    /// it)`
    pub const SET_REGION: u32 = 46;
    /// A system-wide shortcut. `(number, keys that go with it, key)`
    pub const ADD_HOT_KEY: u32 = 47;
    /// `(número)`
    pub const REMOVE_HOT_KEY: u32 = 48;
    /// The current mode and the sizes there are. `(*DisplayMode, *[u32; 2], capacity, *u32 how
    /// many)`
    pub const DISPLAY_MODES: u32 = 49;
    /// `(*DisplayMode or zero for the chosen one, display::*)`
    pub const SET_DISPLAY_MODE: u32 = 50;
    /// `(*DisplayColors)`
    pub const DISPLAY_COLORS: u32 = 51;
    pub const SET_DISPLAY_COLORS: u32 = 52;
    /// The one that a program has set. `(*[u16; 768])`
    pub const DISPLAY_RAMP: u32 = 53;
    pub const SET_DISPLAY_RAMP: u32 = 54;
    /// The keyboards that can be typed with. `(*Chosen, capacity, *u32 how many, *u32 the one in
    /// use)`
    pub const KEYBOARDS: u32 = 55;
    /// `(*Chosen, how many, the one in use)`
    pub const SET_KEYBOARDS: u32 = 56;
    /// The layout of an `HKL`, or of the one in use with zero. `(HKL, *u16, capacity, *u32 how
    /// many)`
    pub const KEYBOARD_LAYOUT: u32 = 57;
    /// `(HKL, or keyboard::NEXT or keyboard::PREVIOUS)`
    pub const USE_KEYBOARD: u32 = 58;
    /// `(*KeyboardOptions)`
    pub const KEYBOARD_OPTIONS: u32 = 59;
    pub const SET_KEYBOARD_OPTIONS: u32 = 60;
    /// Powers off or reboots after asking the programs, and does not wait for it. `(what is asked of
    /// NtShutdownSystem, whether they cannot refuse)`
    pub const END: u32 = 61;
    /// `(*MouseOptions)`
    pub const MOUSE_OPTIONS: u32 = 62;
    pub const SET_MOUSE_OPTIONS: u32 = 63;
    /// `(*PointerLook)`
    pub const POINTER_LOOK: u32 = 64;
    pub const SET_POINTER_LOOK: u32 = 65;
    /// Puts an image in the place of one of the shapes of the system, which goes where the window
    /// does. The rest is as in `CURSOR_IMAGE`. Without a shape, it puts back those of windrost.
    pub const SYSTEM_CURSOR: u32 = 66;
    /// What is seen in a part of the screen, without the pointer, from top to bottom. The part has to
    /// be inside the screen. `(*u32, *Rect)`
    pub const SCREEN_PIXELS: u32 = 67;
    /// The window is told, with `message::ATTENTION`, of each Ctrl+Alt+Del, which nobody else sees.
    /// Only for the system.
    pub const WATCH_ATTENTION: u32 = 80;
    /// As if Ctrl+Alt+Del had been pressed. Only for the system.
    pub const ASK_ATTENTION: u32 = 81;
    /// Waits until what has been drawn so far is on the screen, and until its next renewal.
    pub const WAIT_COMPOSITION: u32 = 82;
    /// `(*Composition)`
    pub const COMPOSITION: u32 = 83;
    /// `(*Glass, or zero to take it away)`
    pub const SET_GLASS: u32 = 84;
    /// A cloaked window is not seen, and does not know it. `(yes or no)`
    pub const SET_CLOAK: u32 = 85;
    /// `(*u32)`
    pub const IS_CLOAKED: u32 = 86;
    /// The window shows another one, reduced and always up to date. `(the other one, *u64 its
    /// number)`
    pub const ADD_THUMBNAIL: u32 = 87;
    /// `(number, *ThumbnailChange)`
    pub const SET_THUMBNAIL: u32 = 88;
    /// `(number)`
    pub const REMOVE_THUMBNAIL: u32 = 89;
    /// How large the other window is. `(number, *[i32; 2])`
    pub const THUMBNAIL_SIZE: u32 = 90;

    /// For `GET_MESSAGE`.
    pub const WAIT: u32 = 1;
    /// Leave it in the queue.
    pub const KEEP: u32 = 2;
    /// Only what other threads have sent.
    pub const ONLY_SENT: u32 = 4;

    /// For `SET_LAYER`.
    pub const LAYER_ALPHA: u32 = 1;
    pub const LAYER_KEY: u32 = 2;
    /// The opacity is in each pixel.
    pub const LAYER_PIXELS: u32 = 4;
}

/// Window styles that the kernel understands.
pub mod style {
    pub const VISIBLE: u32 = 0x1000_0000;
    pub const DISABLED: u32 = 0x0800_0000;
    pub const CHILD: u32 = 0x4000_0000;
    pub const MINIMIZED: u32 = 0x2000_0000;

    pub const EX_TOPMOST: u32 = 0x8;
    pub const EX_TRANSPARENT: u32 = 0x20;
    pub const EX_TOOL: u32 = 0x80;
    pub const EX_LAYERED: u32 = 0x8_0000;
    pub const EX_NO_ACTIVATE: u32 = 0x0800_0000;
}

/// Messages sent by the kernel.
pub mod message {
    pub const PAINT: u32 = 0x000F;
    pub const QUIT: u32 = 0x0012;
    pub const KEY_FIRST: u32 = 0x0100;
    pub const KEY_DOWN: u32 = 0x0100;
    pub const KEY_UP: u32 = 0x0101;
    pub const SYSTEM_KEY_DOWN: u32 = 0x0104;
    pub const SYSTEM_KEY_UP: u32 = 0x0105;
    pub const KEY_LAST: u32 = 0x0109;
    pub const TIMER: u32 = 0x0113;
    pub const HOT_KEY: u32 = 0x0312;
    pub const NC_MOUSE_FIRST: u32 = 0x00A0;
    pub const NC_MOUSE_LAST: u32 = 0x00AD;
    pub const POINTER_UPDATE: u32 = 0x0245;
    /// What the thread of a window has done with the finger of `wparam`. The driver of the touch screens
    /// asks it, and `user32` answers (`finger::Answer`). It is one of those of its `notice.rs`.
    pub const ABOUT_FINGER: u32 = 0x0001_000E;
    pub const MOUSE_FIRST: u32 = 0x0200;
    pub const MOUSE_MOVE: u32 = 0x0200;
    pub const LEFT_DOWN: u32 = 0x0201;
    pub const LEFT_UP: u32 = 0x0202;
    pub const RIGHT_DOWN: u32 = 0x0204;
    pub const RIGHT_UP: u32 = 0x0205;
    pub const MIDDLE_DOWN: u32 = 0x0207;
    pub const MIDDLE_UP: u32 = 0x0208;
    pub const WHEEL: u32 = 0x020A;
    pub const MOUSE_LAST: u32 = 0x020E;
    pub const MOUSE_LEAVE: u32 = 0x02A3;
    /// Ctrl+Alt+Del, for the window of `WATCH_ATTENTION`. It is not one of Windows.
    pub const ATTENTION: u32 = 0x8001;
}

/// Options of a simulated key, those of `KEYBDINPUT`.
pub mod pretended {
    pub const EXTENDED: u32 = 1;
    pub const UP: u32 = 2;
    pub const CHARACTER: u32 = 4;
    pub const SCAN: u32 = 8;
}

/// Keys that accompany a shortcut, those of `RegisterHotKey`.
pub mod with_key {
    pub const ALT: u32 = 1;
    pub const CONTROL: u32 = 2;
    pub const SHIFT: u32 = 4;
    pub const WINDOWS: u32 = 8;
    pub const ALL: u32 = 15;
    /// No repetirlo mientras siga pulsado.
    pub const NO_REPEAT: u32 = 0x4000;
}

/// Pointer shapes.
pub mod cursor {
    pub const NONE: u32 = 0;
    pub const ARROW: u32 = 1;
    pub const TEXT: u32 = 2;
    pub const WAIT: u32 = 3;
    pub const CROSS: u32 = 4;
    pub const HAND: u32 = 5;
    pub const SIZE_NS: u32 = 6;
    pub const SIZE_WE: u32 = 7;
    pub const SIZE_NWSE: u32 = 8;
    pub const SIZE_NESW: u32 = 9;
    pub const SIZE_ALL: u32 = 10;
    pub const NO: u32 = 11;
    pub const LAST: u32 = NO;
}

/// What to do with a mode of the screen. With nothing, it is only checked.
pub mod display {
    pub const SET: u32 = 1;
    /// It is the one there will be from now on.
    pub const SAVE: u32 = 2;
    /// Only until the program ends.
    pub const BORROW: u32 = 4;
}

/// A mode of the screen: the size as it is seen, and the quarter turns.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DisplayMode {
    pub width: u32,
    pub height: u32,
    /// `DMDO_*`.
    pub turn: u32,
}

impl DisplayMode {
    pub const NONE: Self = Self {
        width: 0,
        height: 0,
        turn: 0,
    };

    /// The size it has for the card.
    pub fn unturned(&self) -> (u32, u32) {
        match self.turn % 2 {
            0 => (self.width, self.height),
            _ => (self.height, self.width),
        }
    }
}

/// The colors the screen is shown with. The strengths and the brightness are percentages.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DisplayColors {
    pub brightness: u32,
    /// The night light: whether it is on now, and how warm it is.
    pub is_warm: u32,
    pub warmth: u32,
    /// Whether it turns on and off by itself, and at which minutes of the day.
    pub is_scheduled: u32,
    pub start: u32,
    pub end: u32,
    pub is_tinted: u32,
    /// `0xRRGGBB`.
    pub tint: u32,
    pub tint_strength: u32,
}

impl DisplayColors {
    /// The part of a color that is shown when it is not changed.
    pub const WHOLE: u32 = 1 << 16;
    /// With less it would not be possible to see how to raise it.
    pub const DARKEST: u32 = 10;
    const DAY: u32 = 24 * 60;

    pub const PLAIN: Self = Self {
        brightness: 100,
        is_warm: 0,
        warmth: 50,
        is_scheduled: 0,
        start: 21 * 60,
        end: 7 * 60,
        is_tinted: 0,
        tint: 0xF2_CEA0,
        tint_strength: 50,
    };

    pub fn is_valid(&self) -> bool {
        (Self::DARKEST..=100).contains(&self.brightness)
            && self.warmth <= 100
            && self.tint_strength <= 100
            && self.start < Self::DAY
            && self.end < Self::DAY
            && self.tint <= 0xFF_FFFF
    }

    pub fn numbers(&self) -> [u32; 9] {
        [
            self.brightness,
            self.is_warm,
            self.warmth,
            self.is_scheduled,
            self.start,
            self.end,
            self.is_tinted,
            self.tint,
            self.tint_strength,
        ]
    }

    pub fn from_numbers(numbers: [u32; 9]) -> Self {
        let [
            brightness,
            is_warm,
            warmth,
            is_scheduled,
            start,
            end,
            is_tinted,
            tint,
            tint_strength,
        ] = numbers;
        Self {
            brightness,
            is_warm,
            warmth,
            is_scheduled,
            start,
            end,
            is_tinted,
            tint,
            tint_strength,
        }
    }

    /// Whether the night light has to be on at that minute of the day.
    pub fn is_night(&self, minute: u32) -> bool {
        match self.start <= self.end {
            true => (self.start..self.end).contains(&minute),
            false => minute >= self.start || minute < self.end,
        }
    }

    /// How much of the red, the green and the blue is shown, out of `WHOLE`.
    pub fn parts(&self) -> [u32; 3] {
        /// What the warmest one takes away from each color, as a percentage: it is the white of a
        /// candle.
        const WARMEST: [u32; 3] = [0, 45, 90];
        core::array::from_fn(|color| {
            let mut part = Self::WHOLE as u64 * self.brightness as u64 / 100;
            if self.is_warm != 0 {
                part = part * (100 * 100 - WARMEST[color] * self.warmth) as u64 / (100 * 100);
            }
            if self.is_tinted != 0 {
                let missing = 255 - (self.tint >> (16 - 8 * color) & 0xFF);
                part = part * (255 * 100 - missing * self.tint_strength) as u64 / (255 * 100);
            }
            part as u32
        })
    }
}
