//! What the control needs from outside: a real window or, if it has none, the program that hosts
//! it, which answers through `ITextHost`.
//!
//! A windowless control is named by a number that cannot be that of any window. The functions here
//! have the same names as those in `base.rs` and replace them: with a window they do the same. The
//! program is only called with what cannot call the control back, or from `flush`, when nobody has
//! the state borrowed.

use crate::base;
use crate::format::Letter;
use crate::native::*;
use crate::object::{method, release};
use crate::rich::Rich;
use crate::system::*;
use core::cell::{Cell, UnsafeCell};

/// The number of those without a window starts with this.
const MARK: u64 = 1 << 62;
const S_OK: i32 = 0;

/// The functions of `ITextHost` that are used, by their place in the table.
mod at {
    pub const SHOW_BAR: usize = 5;
    pub const ENABLE_BAR: usize = 6;
    pub const BAR_RANGE: usize = 7;
    pub const BAR_PLACE: usize = 8;
    pub const INVALIDATE: usize = 9;
    pub const VIEW_CHANGE: usize = 10;
    pub const CREATE_CARET: usize = 11;
    pub const SHOW_CARET: usize = 12;
    pub const PLACE_CARET: usize = 13;
    pub const SET_TIMER: usize = 14;
    pub const KILL_TIMER: usize = 15;
    pub const CAPTURE: usize = 17;
    pub const FOCUS: usize = 18;
    pub const CURSOR: usize = 19;
    pub const TO_CLIENT: usize = 20;
    pub const TO_SCREEN: usize = 21;
    pub const CLIENT: usize = 24;
    pub const COLOR: usize = 28;
    pub const EXTENT: usize = 34;
    pub const NOTIFY: usize = 38;
    // From `ITextHost2`.
    pub const WINDOW: usize = 43;
    pub const DESTROY_CARET: usize = 52;
}

/// The units of the program's measurements: hundredths of a millimeter.
pub const PER_INCH: i32 = 2540;

/// What is known about the program that hosts a windowless control.
pub struct Host {
    /// Its `ITextHost`, which is not counted as a reference, or zero if it is no longer there.
    pub object: Cell<u64>,
    /// It is also an `ITextHost2`.
    is_new: bool,
    pub control: UnsafeCell<Option<Rich>>,
    /// Where the control is, and where it is being drawn if not there.
    client: Cell<Rect>,
    pub drawn: Cell<Option<Rect>>,
    pub is_active: Cell<bool>,
    pub is_clear: Cell<bool>,
    /// The scroll bars stay, disabled, even if they are not needed.
    pub keeps_bars: Cell<bool>,
    /// What has to be redrawn.
    dirty: Cell<Option<Rect>>,
    /// How the scroll bars are: whether they are visible, their limit and their position.
    bars: Cell<[(bool, i32, i32); 2]>,
    /// What is answered to the last message.
    pub outcome: Cell<i32>,
}

/// The program of a windowless control, or nothing if it has a window.
pub fn host<'a>(window: u64) -> Option<&'a Host> {
    // SAFETY: the number is that of a control that lives while it is in use.
    (window & MARK != 0).then(|| unsafe { &*((window & !MARK) as *const Host) })
}

impl Host {
    pub fn new(object: u64) -> Self {
        const HOST_2: u128 = 0x13E6_70F5_1A5A_11CF_ABEB_00AA_00B6_5EA1;
        type Query =
            unsafe extern "system" fn(u64, *const (u32, u16, u16, [u8; 8]), *mut u64) -> i32;
        let id = (
            (HOST_2 >> 96) as u32,
            (HOST_2 >> 80) as u16,
            (HOST_2 >> 64) as u16,
            (HOST_2 as u64).to_be_bytes(),
        );
        let mut found = 0;
        // SAFETY: it is an object of the program's. The reference it gives is returned.
        let is_new = unsafe {
            let result = method::<Query>(object, 0)(object, &id, &mut found);
            if result == S_OK {
                release(found);
            }
            result == S_OK && found == object
        };
        Self {
            object: Cell::new(object),
            is_new,
            control: UnsafeCell::new(None),
            client: Cell::default(),
            drawn: Cell::new(None),
            is_active: Cell::new(false),
            is_clear: Cell::new(false),
            keeps_bars: Cell::new(false),
            dirty: Cell::new(None),
            bars: Cell::default(),
            outcome: Cell::new(S_OK),
        }
    }

    /// The number by which it is named.
    pub fn window(&self) -> u64 {
        core::ptr::from_ref(self) as u64 | MARK
    }

    /// Calls one of its functions with up to four pieces of data. If it is no longer there, gives
    /// zero.
    pub fn call(&self, index: usize, data: [u64; 4]) -> u64 {
        type Function = unsafe extern "system" fn(u64, u64, u64, u64, u64) -> u64;
        let object = self.object.get();
        if object == 0 {
            return 0;
        }
        let [a, b, c, d] = data;
        // SAFETY: the function is in that interface, and the extra data are not looked at.
        unsafe { method::<Function>(object, index)(object, a, b, c, d) }
    }

    /// What is given by a function that leaves it in its first argument, if it gives it.
    pub fn get<T: Copy + Default>(&self, index: usize) -> Option<T> {
        let mut value = T::default();
        let is_there = self.object.get() != 0;
        let result = self.call(index, [&raw mut value as u64, 0, 0, 0]) as i32;
        (is_there && result == S_OK).then_some(value)
    }

    /// Checks where the control is. It is done before each message.
    pub fn measure(&self) {
        let place = match self.is_active.get() {
            true => self.get::<Rect>(at::CLIENT),
            false => None,
        };
        let place = place.or_else(|| {
            let size = self.extent(crate::rich::screen_dpi())?;
            Some(Rect::new(0, 0, size.x, size.y))
        });
        if let Some(place) = place {
            self.client.set(place);
        }
    }

    /// What the program says it occupies, in pixels.
    pub fn extent(&self, dpi: i32) -> Option<Point> {
        let pixels = |units: i32| (units as i64 * dpi as i64 / PER_INCH as i64) as i32;
        let size = self.get::<Point>(at::EXTENT)?;
        Some(Point {
            x: pixels(size.x),
            y: pixels(size.y),
        })
    }

    /// Asks for whatever has changed to be drawn.
    pub fn flush(&self) {
        let Some(area) = self.dirty.take() else {
            return;
        };
        // Without being activated, it is not known where it will be drawn.
        let area = match self.is_active.get() {
            true => &raw const area as u64,
            false => 0,
        };
        self.call(at::INVALIDATE, [area, 0, 0, 0]);
        self.call(at::VIEW_CHANGE, [0; 4]);
    }

    /// Says how a scroll bar has ended up, if it has changed.
    pub fn set_bar(&self, bar: usize, is_on: bool, info: &ScrollInfo) {
        const BOTH_ARROWS: u64 = 3;
        if !self.is_active.get() {
            return;
        }
        let (most, page) = (info.maximum + 1, info.page as i32);
        let is_needed = most > page;
        let seen = is_on && (is_needed || self.keeps_bars.get());
        let mut bars = self.bars.get();
        let old = bars[bar];
        bars[bar] = (seen, most, info.position);
        self.bars.set(bars);
        let id = bar as u64;
        if old.0 != seen {
            self.call(at::SHOW_BAR, [id, seen as u64, 0, 0]);
        }
        if !seen {
            return;
        }
        if old.1 != most || !old.0 {
            let arrows = if is_needed { 0 } else { BOTH_ARROWS };
            self.call(at::ENABLE_BAR, [id, arrows, 0, 0]);
            self.call(at::BAR_RANGE, [id, 0, most as u64, 1]);
        }
        if old.2 != info.position || !old.0 {
            self.call(at::BAR_PLACE, [id, info.position as u64, 1, 0]);
        }
    }

    /// Forgets the scroll bars, so as to report them again.
    pub fn forget_bars(&self) {
        self.bars.take();
    }
}

// The ones in `base.rs`.

pub fn client(window: u64) -> Rect {
    match host(window) {
        Some(host) => host.drawn.get().unwrap_or(host.client.get()),
        None => base::client(window),
    }
}

/// A windowless control has no style.
pub fn style_of(window: u64) -> u32 {
    match host(window) {
        Some(host) if host.keeps_bars.get() => crate::rich::es::KEEP_BARS,
        Some(_) => 0,
        None => base::style_of(window),
    }
}

pub fn set_style(window: u64, style: u32) {
    if host(window).is_none() {
        base::set_style(window, style);
    }
}

pub fn is_enabled(window: u64) -> bool {
    host(window).is_some() || base::is_enabled(window)
}

pub fn redraw(window: u64) {
    match host(window) {
        Some(_) => redraw_part(window, &client(window)),
        None => base::redraw(window),
    }
}

pub fn redraw_part(window: u64, area: &Rect) {
    let Some(host) = host(window) else {
        return base::redraw_part(window, area);
    };
    let all = host.dirty.get().map_or(*area, |old| {
        Rect::new(
            old.left.min(area.left),
            old.top.min(area.top),
            old.right.max(area.right),
            old.bottom.max(area.bottom),
        )
    });
    host.dirty.set(Some(all));
}

pub fn from_screen(window: u64, x: i32, y: i32) -> Point {
    let Some(host) = host(window) else {
        return base::from_screen(window, x, y);
    };
    let mut at = Point { x, y };
    host.call(at::TO_CLIENT, [&raw mut at as u64, 0, 0, 0]);
    at
}

pub fn to_screen(window: u64, x: i32, y: i32) -> Point {
    let Some(host) = host(window) else {
        return base::to_screen(window, x, y);
    };
    let mut at = Point { x, y };
    host.call(at::TO_SCREEN, [&raw mut at as u64, 0, 0, 0]);
    at
}

pub fn pointer_in(window: u64) -> Point {
    let mut at = Point::default();
    // SAFETY: the pointer is valid.
    unsafe { GetCursorPos(&mut at) };
    from_screen(window, at.x, at.y)
}

pub fn notify_with<T>(window: u64, code: i32, data: &mut T) -> u64 {
    match host(window) {
        // With `S_FALSE` it says no.
        Some(host) => {
            let data = &raw mut *data as u64;
            (host.call(at::NOTIFY, [code as u64, data, 0, 0]) as i32 != S_OK) as u64
        }
        None => base::notify_with(window, code, data),
    }
}

/// A notification that with a window goes through `WM_COMMAND`.
pub fn command(window: u64, code: u32) {
    if let Some(host) = host(window) {
        /// `CHANGENOTIFY`: the text has changed.
        #[repr(C)]
        struct Change {
            kind: u32,
            cookie: u64,
        }
        const TEXT_CHANGED: u32 = 1;
        let change = Change {
            kind: TEXT_CHANGED,
            cookie: 0,
        };
        let data = match code {
            crate::rich::en::CHANGE => &raw const change as u64,
            _ => 0,
        };
        host.call(at::NOTIFY, [code as u64, data, 0, 0]);
        return;
    }
    let id = base::id_of(window) & 0xFFFF;
    base::send(
        base::parent_of(window),
        wm::COMMAND,
        id | (code as u64) << 16,
        window,
    );
}

// The Windows ones.

/// What the control does not handle.
pub unsafe fn otherwise(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    const NOT_MINE: i32 = 1;
    match host(window) {
        Some(host) => {
            host.outcome.set(NOT_MINE);
            0
        }
        None => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// It cannot be written to: the key was of no use.
pub fn refuse_key(window: u64) {
    const KEY_IGNORED: i32 = 0x0004_0201;
    if let Some(host) = host(window) {
        host.outcome.set(KEY_IGNORED);
    }
}

pub fn is_visible(window: u64) -> bool {
    match host(window) {
        Some(host) => host.is_active.get(),
        // SAFETY: it only checks whether the window is visible.
        None => unsafe { IsWindowVisible(window) != 0 },
    }
}

/// The keyboard already belongs to the control.
pub fn has_focus(window: u64) -> bool {
    match host(window) {
        Some(_) => crate::rich::rich(window).is_some_and(|rich| rich.has_focus),
        None => base::has_focus(window),
    }
}

pub fn take_focus(window: u64) {
    match host(window) {
        Some(host) => _ = host.call(at::FOCUS, [0; 4]),
        // SAFETY: no lleva punteros.
        None => _ = unsafe { SetFocus(window) },
    }
}

pub fn capture(window: u64, is_on: bool) {
    match host(window) {
        Some(host) => _ = host.call(at::CAPTURE, [is_on as u64, 0, 0, 0]),
        // SAFETY: no llevan punteros.
        None if is_on => _ = unsafe { SetCapture(window) },
        None => _ = unsafe { ReleaseCapture() },
    }
}

/// Sets the timer, or removes it if no interval is given.
pub fn timer(window: u64, id: u64, pace: Option<u32>) {
    // SAFETY: the timer belongs to this window.
    match (host(window), pace) {
        (Some(host), Some(pace)) => _ = host.call(at::SET_TIMER, [id, pace as u64, 0, 0]),
        (Some(host), None) => _ = host.call(at::KILL_TIMER, [id, 0, 0, 0]),
        (None, Some(pace)) => _ = unsafe { SetTimer(window, id, pace, 0) },
        (None, None) => _ = unsafe { KillTimer(window, id) },
    }
}

pub fn set_cursor(window: u64, cursor: u64, is_text: bool) {
    match host(window) {
        Some(host) => _ = host.call(at::CURSOR, [cursor, is_text as u64, 0, 0]),
        // SAFETY: it is a system pointer.
        None => _ = unsafe { SetCursor(cursor) },
    }
}

pub fn system_color(window: u64, index: i32) -> u32 {
    match host(window) {
        Some(host) if host.object.get() != 0 => {
            host.call(at::COLOR, [index as u64, 0, 0, 0]) as u32
        }
        // SAFETY: it only reads a color.
        _ => unsafe { GetSysColor(index) },
    }
}

/// The caret: a new one of a given height.
pub fn create_caret(window: u64, height: i32) {
    if let Some(host) = host(window) {
        host.call(at::CREATE_CARET, [0, 1, height as u64, 0]);
        host.call(at::SHOW_CARET, [1, 0, 0, 0]);
        return;
    }
    // SAFETY: the window has the keyboard.
    unsafe {
        CreateCaret(window, 0, 1, height);
        ShowCaret(window);
    }
}

pub fn place_caret(window: u64, x: i32, y: i32) {
    match host(window) {
        Some(host) => _ = host.call(at::PLACE_CARET, [x as u32 as u64, y as u32 as u64, 0, 0]),
        // SAFETY: it is the one of this window.
        None => _ = unsafe { SetCaretPos(x, y) },
    }
}

pub fn destroy_caret(window: u64) {
    match host(window) {
        Some(host) if host.is_new => _ = host.call(at::DESTROY_CARET, [0; 4]),
        Some(host) => _ = host.call(at::SHOW_CARET, [0; 4]),
        // SAFETY: it is the one of this window.
        None => _ = unsafe { DestroyCaret() },
    }
}

/// The real window it is in, or zero.
pub fn real_window(window: u64) -> u64 {
    match host(window) {
        Some(host) if host.is_new => host.get(at::WINDOW).unwrap_or(0),
        Some(_) => 0,
        None => window,
    }
}

/// The formatting the program gives for whatever does not say otherwise.
pub fn normal_letter(host: &Host, rich: &mut Rich) -> Option<Letter> {
    const CHAR_FORMAT: usize = 26;
    let place = host.get::<u64>(CHAR_FORMAT).filter(|&place| place != 0)?;
    // SAFETY: it is a `CHARFORMATW` of the program's.
    let asked = unsafe { crate::format::read_letter(place, &mut rich.faces) }?;
    let mut letter = rich.normal;
    asked.apply(&mut letter);
    Some(letter)
}
