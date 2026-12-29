//! The object of any window: what can be known from outside, without the program saying anything.
//! There are two for each window: the whole of it and its content, which is inside the first.

use crate::*;
use alloc::boxed::Box;
use alloc::vec::Vec;

/// Which part of the window (`OBJID_*`).
const WHOLE: i32 = 0;
const CONTENT: i32 = -4;

const UNKNOWN_NAME: i32 = 0x8002_0006_u32 as i32;
const MEMBER_NOT_FOUND: i32 = 0x8002_0003_u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// `GUITHREADINFO`.
#[repr(C)]
struct ThreadInput {
    size: u32,
    flags: u32,
    active: u64,
    focus: u64,
    rest: [u64; 4],
    caret: Rect,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn IsWindow(window: u64) -> i32;
    fn IsWindowVisible(window: u64) -> i32;
    fn IsWindowEnabled(window: u64) -> i32;
    fn GetWindow(window: u64, which: u32) -> u64;
    fn GetAncestor(window: u64, which: u32) -> u64;
    fn GetDesktopWindow() -> u64;
    fn GetWindowTextW(window: u64, target: *mut u16, room: i32) -> i32;
    fn GetWindowTextLengthW(window: u64) -> i32;
    fn GetClassNameW(window: u64, target: *mut u16, room: i32) -> i32;
    fn GetWindowRect(window: u64, target: *mut Rect) -> i32;
    fn GetClientRect(window: u64, target: *mut Rect) -> i32;
    fn ClientToScreen(window: u64, point: *mut Point) -> i32;
    fn GetGUIThreadInfo(thread: u32, target: *mut ThreadInput) -> i32;
    fn SetFocus(window: u64) -> u64;
}

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocStringLen(text: *const u16, size: u32) -> *mut u16;
}

/// Each table is seen as the start of an object of its own: from the second one, the first is
/// one place back.
#[repr(C)]
struct Standard {
    accessible: &'static [usize; 28],
    window_side: &'static [usize; 5],
    count: AtomicU32,
    part: i32,
    window: u64,
}

macro_rules! table {
    ($($function:path)*) => { [$($function as *const () as usize),*] };
}

static ACCESSIBLE_TABLE: Lazy<28> = Lazy(|| {
    table![query_interface add_ref release_own type_count no_type no_names no_call parent child_count
        child name absent_text absent_text role state absent_text no_topic absent_text focus
        no_selection absent_text select location navigate hit_test no_action no_text no_text]
});
static WINDOW_TABLE: Lazy<5> =
    Lazy(|| table![query_from_window add_ref_from_window release_from_window window_of no_help]);

/// The address of a function is not known when compiling: the table is built the first time.
struct Lazy<const N: usize>(fn() -> [usize; N]);

impl<const N: usize> Lazy<N> {
    /// They last as long as the program and there are two kinds: each object does not need its own.
    fn get(&self, kept: &Lock<Option<&'static [usize; N]>>) -> &'static [usize; N] {
        *kept
            .lock()
            .get_or_insert_with(|| Box::leak(Box::new((self.0)())))
    }
}

static ACCESSIBLE_KEPT: Lock<Option<&'static [usize; 28]>> = Lock::new(None);
static WINDOW_KEPT: Lock<Option<&'static [usize; 5]>> = Lock::new(None);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateStdAccessibleObject(
    window: u64,
    part: i32,
    interface: *const Id,
    target: *mut u64,
) -> i32 {
    if target.is_null() || interface.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        if IsWindow(window) == 0 {
            return E_INVALIDARG;
        }
        // The title, the bars and the rest are not described.
        if part != WHOLE && part != CONTENT {
            return E_NOTIMPL;
        }
        let object = Box::into_raw(Box::new(Standard {
            accessible: ACCESSIBLE_TABLE.get(&ACCESSIBLE_KEPT),
            window_side: WINDOW_TABLE.get(&WINDOW_KEPT),
            count: AtomicU32::new(1),
            part,
            window,
        }));
        let status = query_interface(object, interface, target);
        release_own(object);
        status
    }
}

// --- `IUnknown` ---

unsafe extern "system" fn query_interface(
    this: *mut Standard,
    interface: *const Id,
    target: *mut u64,
) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe {
        let found = match *interface {
            UNKNOWN | DISPATCH | ACCESSIBLE => this as u64,
            OLE_WINDOW => (&raw const (*this).window_side) as u64,
            _ => {
                *target = 0;
                return E_NOINTERFACE;
            }
        };
        (*this).count.fetch_add(1, Relaxed);
        *target = found;
    }
    S_OK
}

unsafe extern "system" fn add_ref(this: *mut Standard) -> u32 {
    // SAFETY: COM guarantees it.
    unsafe { (*this).count.fetch_add(1, Relaxed) + 1 }
}

unsafe extern "system" fn release_own(this: *mut Standard) -> u32 {
    // SAFETY: COM guarantees it, and nobody else has it when it reaches zero.
    unsafe {
        let left = (*this)
            .count
            .fetch_sub(1, core::sync::atomic::Ordering::AcqRel)
            - 1;
        if left == 0 {
            drop(Box::from_raw(this));
        }
        left
    }
}

// --- `IOleWindow` ---

fn from_window(this: *mut u64) -> *mut Standard {
    this.wrapping_sub(1).cast()
}

unsafe extern "system" fn query_from_window(
    this: *mut u64,
    interface: *const Id,
    target: *mut u64,
) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe { query_interface(from_window(this), interface, target) }
}

unsafe extern "system" fn add_ref_from_window(this: *mut u64) -> u32 {
    // SAFETY: COM guarantees it.
    unsafe { add_ref(from_window(this)) }
}

unsafe extern "system" fn release_from_window(this: *mut u64) -> u32 {
    // SAFETY: COM guarantees it.
    unsafe { release_own(from_window(this)) }
}

unsafe extern "system" fn window_of(this: *mut u64, target: *mut u64) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe { *target = (*from_window(this)).window };
    S_OK
}

extern "system" fn no_help(_this: u64, _enters: i32) -> i32 {
    E_NOTIMPL
}

// --- `IDispatch`: only for scripts ---

unsafe extern "system" fn type_count(_this: u64, target: *mut u32) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe { *target = 0 };
    S_OK
}

unsafe extern "system" fn no_type(
    _this: u64,
    _which: u32,
    _language: u32,
    target: *mut u64,
) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe { *target = 0 };
    E_NOTIMPL
}

extern "system" fn no_names() -> i32 {
    UNKNOWN_NAME
}

extern "system" fn no_call() -> i32 {
    MEMBER_NOT_FOUND
}

// --- `IAccessible` ---

impl Standard {
    /// The windows directly inside this one.
    fn windows(&self) -> Vec<u64> {
        const FIRST_CHILD: u32 = 5;
        const NEXT: u32 = 2;
        // SAFETY: they have no requirements.
        let step = |window: u64, how| unsafe { GetWindow(window, how) };
        let mut found = Vec::new();
        let mut next = step(self.window, FIRST_CHILD);
        // If the order changes meanwhile, one may come up twice.
        while next != 0 && !found.contains(&next) {
            found.push(next);
            next = step(next, NEXT);
        }
        found
    }

    fn rectangle(&self) -> Option<Rect> {
        let mut place = Rect::default();
        // SAFETY: the pointers are valid during the calls.
        unsafe {
            if self.part == WHOLE {
                return (GetWindowRect(self.window, &mut place) != 0).then_some(place);
            }
            let mut corner = Point { x: 0, y: 0 };
            let done = GetClientRect(self.window, &mut place) != 0
                && ClientToScreen(self.window, &mut corner) != 0;
            done.then_some(Rect {
                left: corner.x,
                top: corner.y,
                right: corner.x + place.right,
                bottom: corner.y + place.bottom,
            })
        }
    }

    fn role(&self) -> i32 {
        const WINDOW: i32 = 9;
        const CLIENT: i32 = 10;
        const KNOWN: [(&str, i32); 13] = [
            ("Button", 43),
            ("Static", 41),
            ("Edit", 42),
            ("RichEdit20W", 42),
            ("RICHEDIT50W", 42),
            ("ListBox", 33),
            ("SysListView32", 33),
            ("ComboBox", 46),
            ("SysTreeView32", 35),
            ("SysTabControl32", 60),
            ("ToolbarWindow32", 22),
            ("msctls_statusbar32", 23),
            ("msctls_progress32", 48),
        ];
        if self.part == WHOLE {
            return WINDOW;
        }
        let mut name = [0; 64];
        // SAFETY: the size is that of the array.
        let size = unsafe { GetClassNameW(self.window, name.as_mut_ptr(), name.len() as i32) };
        let name = alloc::string::String::from_utf16_lossy(&name[..size.max(0) as usize]);
        let known = KNOWN
            .iter()
            .find(|(class, _)| class.eq_ignore_ascii_case(&name));
        known.map_or(CLIENT, |&(_, role)| role)
    }

    fn has_focus(&self) -> bool {
        // SAFETY: the structure is valid during the call, and says its size.
        unsafe {
            let mut input: ThreadInput = core::mem::zeroed();
            input.size = size_of::<ThreadInput>() as u32;
            GetGUIThreadInfo(0, &mut input) != 0 && input.focus == self.window
        }
    }

    unsafe fn give(&self, window: u64, part: u32, target: *mut u64) -> i32 {
        // SAFETY: the caller guarantees it.
        unsafe { AccessibleObjectFromWindow(window, part, &DISPATCH, target) }
    }
}

/// Is it about the object itself? If not, it is about a child, which has its own object.
unsafe fn is_self(which: *const Variant) -> bool {
    // SAFETY: COM guarantees it.
    unsafe { (*which).kind == EMPTY || (*which).kind == NUMBER && (*which).value as u32 == 0 }
}

unsafe extern "system" fn parent(this: &Standard, target: *mut u64) -> i32 {
    const PARENT: u32 = 1;
    // SAFETY: COM guarantees it.
    unsafe {
        *target = 0;
        if this.part == CONTENT {
            return this.give(this.window, WHOLE as u32, target);
        }
        match GetAncestor(this.window, PARENT) {
            0 => S_FALSE,
            above if above == GetDesktopWindow() => S_FALSE,
            above => this.give(above, CONTENT as u32, target),
        }
    }
}

unsafe extern "system" fn child_count(this: &Standard, target: *mut i32) -> i32 {
    let count = match this.part {
        // Its content.
        WHOLE => 1,
        _ => this.windows().len() as i32,
    };
    // SAFETY: COM guarantees it.
    unsafe { *target = count };
    S_OK
}

unsafe extern "system" fn child(this: &Standard, which: *const Variant, target: *mut u64) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe {
        *target = 0;
        if (*which).kind != NUMBER {
            return E_INVALIDARG;
        }
        let number = (*which).value as u32 as usize;
        if this.part == WHOLE {
            return match number {
                1 => this.give(this.window, CONTENT as u32, target),
                _ => E_INVALIDARG,
            };
        }
        match number
            .checked_sub(1)
            .and_then(|at| this.windows().get(at).copied())
        {
            Some(window) => this.give(window, WHOLE as u32, target),
            None => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn name(
    this: &Standard,
    which: *const Variant,
    target: *mut *mut u16,
) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe {
        *target = ptr::null_mut();
        if !is_self(which) {
            return E_INVALIDARG;
        }
        let size = GetWindowTextLengthW(this.window).max(0) as usize;
        let mut text = alloc::vec![0u16; size + 1];
        let size = GetWindowTextW(this.window, text.as_mut_ptr(), text.len() as i32);
        if size <= 0 {
            return S_FALSE;
        }
        *target = SysAllocStringLen(text.as_ptr(), size as u32);
    }
    S_OK
}

/// The value, the description, the help, the shortcut and what it does: it is not known.
unsafe extern "system" fn absent_text(
    _this: &Standard,
    _which: *const Variant,
    target: *mut u64,
) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe { *target = 0 };
    S_FALSE
}

unsafe extern "system" fn no_topic(
    _this: &Standard,
    file: *mut u64,
    _which: *const Variant,
    topic: *mut i32,
) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe { (*file, *topic) = (0, 0) };
    S_FALSE
}

unsafe extern "system" fn role(
    this: &Standard,
    which: *const Variant,
    target: *mut Variant,
) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe {
        *target = Variant::NONE;
        if !is_self(which) {
            return E_INVALIDARG;
        }
        *target = Variant::number(this.role());
    }
    S_OK
}

unsafe extern "system" fn state(
    this: &Standard,
    which: *const Variant,
    target: *mut Variant,
) -> i32 {
    const UNAVAILABLE: i32 = 1;
    const FOCUSED: i32 = 4;
    const INVISIBLE: i32 = 0x8000;
    const FOCUSABLE: i32 = 0x10_0000;
    // SAFETY: COM guarantees it.
    unsafe {
        *target = Variant::NONE;
        if !is_self(which) {
            return E_INVALIDARG;
        }
        let is_enabled = IsWindowEnabled(this.window) != 0;
        let mut state = if is_enabled { FOCUSABLE } else { UNAVAILABLE };
        if IsWindowVisible(this.window) == 0 {
            state |= INVISIBLE;
        }
        if this.has_focus() {
            state |= FOCUSED;
        }
        *target = Variant::number(state);
    }
    S_OK
}

unsafe extern "system" fn focus(this: &Standard, target: *mut Variant) -> i32 {
    let has_focus = this.has_focus();
    // SAFETY: COM guarantees it.
    unsafe {
        *target = if has_focus {
            Variant::number(0)
        } else {
            Variant::NONE
        };
    }
    if has_focus { S_OK } else { S_FALSE }
}

unsafe extern "system" fn no_selection(_this: &Standard, target: *mut Variant) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe { *target = Variant::NONE };
    S_FALSE
}

unsafe extern "system" fn select(this: &Standard, how: i32, which: *const Variant) -> i32 {
    const TAKE_FOCUS: i32 = 1;
    // SAFETY: COM guarantees it.
    unsafe {
        if how != TAKE_FOCUS || !is_self(which) {
            return E_INVALIDARG;
        }
        SetFocus(this.window);
    }
    S_OK
}

unsafe extern "system" fn location(
    this: &Standard,
    left: *mut i32,
    top: *mut i32,
    width: *mut i32,
    height: *mut i32,
    which: *const Variant,
) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe {
        (*left, *top, *width, *height) = (0, 0, 0, 0);
        if !is_self(which) {
            return E_INVALIDARG;
        }
        let Some(place) = this.rectangle() else {
            return E_FAIL;
        };
        (*left, *top) = (place.left, place.top);
        (*width, *height) = (place.right - place.left, place.bottom - place.top);
    }
    S_OK
}

unsafe extern "system" fn navigate(
    _this: &Standard,
    _direction: i32,
    _start: *const Variant,
    target: *mut Variant,
) -> i32 {
    // SAFETY: COM guarantees it.
    unsafe { *target = Variant::NONE };
    E_NOTIMPL
}

/// What is at a point: a window inside, this one or nothing.
unsafe extern "system" fn hit_test(this: &Standard, x: i32, y: i32, target: *mut Variant) -> i32 {
    let has = |place: Rect| {
        (place.left..place.right).contains(&x) && (place.top..place.bottom).contains(&y)
    };
    // SAFETY: COM guarantees it.
    unsafe {
        *target = Variant::NONE;
        if !this.rectangle().is_some_and(has) {
            return S_FALSE;
        }
        if this.part == CONTENT {
            for window in this.windows() {
                let mut place = Rect::default();
                let is_there = IsWindowVisible(window) != 0
                    && GetWindowRect(window, &mut place) != 0
                    && has(place);
                let mut object = 0;
                if is_there && this.give(window, WHOLE as u32, &mut object) >= 0 {
                    (*target).kind = OBJECT;
                    (*target).value = object;
                    return S_OK;
                }
            }
        }
        *target = Variant::number(0);
    }
    S_OK
}

extern "system" fn no_action(_this: u64, _which: u64) -> i32 {
    MEMBER_NOT_FOUND
}

extern "system" fn no_text(_this: u64, _which: u64, _text: u64) -> i32 {
    MEMBER_NOT_FOUND
}
