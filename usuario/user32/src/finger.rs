//! The fingers on a touch screen. Its driver, which is another program (`usuario/touchscreen`), posts
//! the messages of each one (`WM_POINTERDOWN` and the others) to the window where it falls. Here is
//! what programs ask about them, and the `WM_TOUCH` of the windows that prefer it.
//!
//! As in Windows, whoever does not know what to do with a finger leaves its first message to
//! `DefWindowProc`, and then it is used as a mouse. That is also up to the driver, which asks here what
//! has happened.

use crate::message::send;
use crate::native::*;
use crate::window::{screen, with};
use crate::{Bool, FALSE, TRUE, input, system};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;

/// From `WM_POINTERUPDATE` to `WM_POINTERCAPTURECHANGED`, which are those of a finger.
pub const FIRST: u32 = UPDATE;
pub const LAST: u32 = LOST;
const UPDATE: u32 = 0x245;
const DOWN: u32 = 0x246;
const UP: u32 = 0x247;
const ENTER: u32 = 0x249;
const LEAVE: u32 = 0x24A;
const LOST: u32 = 0x24C;
/// `WM_TOUCH`.
pub const TOUCH: u32 = 0x240;

/// Those of `wparam`, in its upper half, and the three that only `POINTER_INFO` has.
mod flag {
    pub const NEW: u32 = 0x1;
    pub const IN_CONTACT: u32 = 0x4;
    pub const FIRST_BUTTON: u32 = 0x10;
    pub const PRIMARY: u32 = 0x2000;
    pub const DOWN: u32 = 0x1_0000;
    pub const UPDATE: u32 = 0x2_0000;
    pub const UP: u32 = 0x4_0000;
}

/// Whether the program has done something with a finger. The driver gets it as a number.
#[derive(Clone, Copy, PartialEq)]
pub enum Answer {
    NotYet = 0,
    Used = 1,
    NotWanted = 2,
}

#[derive(Clone, Copy)]
struct Finger {
    window: u64,
    thread: u32,
    flags: u32,
    place: Point,
    time: u32,
    /// Each message is a frame of its own.
    frame: u32,
    answer: Answer,
    /// The function of the window has got its first message.
    is_delivered: bool,
}

#[derive(Default)]
struct State {
    /// By their number.
    fingers: BTreeMap<u32, Finger>,
    last_frame: u32,
    /// The messages that are being attended, from the outside in: the thread, and whether that one has
    /// reached `DefWindowProc`.
    attended: Vec<(u32, bool)>,
    /// What `WM_TOUCH` carries, by its handle.
    touches: BTreeMap<u64, TouchInput>,
    last_touch: u64,
}

static STATE: Lock<State> = Lock::new(State {
    fingers: BTreeMap::new(),
    last_frame: 0,
    attended: Vec::new(),
    touches: BTreeMap::new(),
    last_touch: 0,
});

const fn number_of(wparam: u64) -> u32 {
    wparam as u32 & 0xFFFF
}

/// The thread wants another message. If it had a finger whose first one it has not finished with, it has
/// kept it: it is following it in a loop of its own. If it has not even given it to its window, it is
/// one of those that only look at the mouse, like that of the menus.
pub fn go_on() {
    let thread = thread_id();
    for finger in STATE.lock().fingers.values_mut() {
        if finger.thread == thread && finger.answer == Answer::NotYet {
            finger.answer = match finger.is_delivered {
                true => Answer::Used,
                false => Answer::NotWanted,
            };
        }
    }
}

/// A message has come out of the queue: from now on, it is what there is to know of its finger.
pub fn retrieved(message: &Message) {
    let what = match message.message {
        DOWN => flag::DOWN,
        UPDATE => flag::UPDATE,
        UP => flag::UP,
        ENTER => flag::UPDATE,
        _ => return,
    };
    let mut state = STATE.lock();
    state.last_frame = state.last_frame.wrapping_add(1).max(1);
    let (number, frame) = (number_of(message.wparam), state.last_frame);
    let before = state.fingers.get(&number).copied();
    let before = before.filter(|_| ![ENTER, DOWN].contains(&message.message));
    let finger = Finger {
        window: message.window,
        thread: thread_id(),
        flags: (message.wparam >> 16) as u32 & 0xFFFF | what,
        place: Point {
            x: low(message.lparam),
            y: high(message.lparam),
        },
        time: message.time,
        frame,
        answer: before.map_or(Answer::NotYet, |before| before.answer),
        is_delivered: before.is_some_and(|before| before.is_delivered),
    };
    // One whose first message is still on its way has not been left to `DefWindowProc` by anybody.
    if message.message != ENTER {
        state.fingers.insert(number, finger);
    }
}

/// Gives one of those messages to the function of its window, which is what `go` does.
pub fn deliver(window: u64, message: u32, wparam: u64, go: impl FnOnce() -> u64) -> u64 {
    let (number, thread) = (number_of(wparam), thread_id());
    {
        let mut state = STATE.lock();
        state.attended.push((thread, false));
        if message == DOWN
            && let Some(finger) = state.fingers.get_mut(&number)
            && finger.window == window
        {
            finger.is_delivered = true;
        }
    }
    let result = go();
    let mut state = STATE.lock();
    let at = state.attended.iter().rposition(|one| one.0 == thread);
    let is_unwanted = at.is_some_and(|at| state.attended.remove(at).1);
    let mut is_used = false;
    match message {
        DOWN => {
            if let Some(finger) = state.fingers.get_mut(&number)
                && finger.window == window
                && finger.answer == Answer::NotYet
            {
                is_used = !is_unwanted;
                finger.answer = match is_unwanted {
                    true => Answer::NotWanted,
                    false => Answer::Used,
                };
            }
        }
        LEAVE | LOST => _ = state.fingers.remove(&number),
        _ => {}
    }
    drop(state);
    // Nobody is going to click on it.
    if is_used && wparam >> 16 & u64::from(flag::PRIMARY) != 0 {
        const CLIENT: u64 = 1;
        input::activate_by_click(window, CLIENT | u64::from(DOWN) << 16);
    }
    result
}

/// The one that is being attended has reached `DefWindowProc`.
fn leave() {
    let thread = thread_id();
    let mut state = STATE.lock();
    let mut all = state.attended.iter_mut().rev();
    if let Some(one) = all.find(|one| one.0 == thread) {
        one.1 = true;
    }
}

/// The function of a window has left that message to `DefWindowProc`. If the window wants `WM_TOUCH`,
/// this is where it gets it.
pub fn not_wanted(window: u64, message: u32, wparam: u64) {
    if let Some(Some(_)) = with(window, |window| window.touch)
        && matches!(message, UPDATE | DOWN | UP)
    {
        let thread = thread_id();
        let handle = {
            let mut state = STATE.lock();
            let Some(finger) = state.fingers.get(&number_of(wparam)) else {
                return;
            };
            let input = TouchInput::new(number_of(wparam), finger);
            state.last_touch += 1;
            let handle = state.last_touch | TOUCH_HANDLES;
            state.touches.insert(handle, input);
            // There are programs that never close them.
            while state.touches.len() > MOST_TOUCHES {
                state.touches.pop_first();
            }
            state.attended.push((thread, false));
            handle
        };
        send(window, TOUCH, 1, handle);
        let mut state = STATE.lock();
        let at = state.attended.iter().rposition(|one| one.0 == thread);
        if !at.is_some_and(|at| state.attended.remove(at).1) {
            return;
        }
    }
    leave();
}

pub fn touch_not_wanted(handle: u64) {
    STATE.lock().touches.remove(&handle);
    leave();
}

/// What the driver is told.
pub fn answer(number: u64) -> u64 {
    let state = STATE.lock();
    let finger = state.fingers.get(&number_of(number));
    finger.map_or(Answer::NotYet, |finger| finger.answer) as u64
}

// --- WM_TOUCH ---

const TOUCH_HANDLES: u64 = 0x70_0000_0000;
const MOST_TOUCHES: usize = 1024;

/// `TOUCHINPUT`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TouchInput {
    x: i32,
    y: i32,
    source: u64,
    number: u32,
    flags: u32,
    mask: u32,
    time: u32,
    extra: u64,
    size: [u32; 2],
}

const _: () = assert!(size_of::<TouchInput>() == 48);

impl TouchInput {
    /// It measures in hundredths of a pixel.
    fn new(number: u32, finger: &Finger) -> Self {
        const MOVE: u32 = 1;
        const DOWN: u32 = 2;
        const UP: u32 = 4;
        const IN_RANGE: u32 = 8;
        const PRIMARY: u32 = 0x10;
        /// The time is known.
        const HAS_TIME: u32 = 1;
        let has = |flag| finger.flags & flag != 0;
        let mut flags = match () {
            () if has(flag::UP) => UP,
            () if has(flag::DOWN) => DOWN | IN_RANGE,
            () => MOVE | IN_RANGE,
        };
        if has(flag::PRIMARY) {
            flags |= PRIMARY;
        }
        Self {
            x: finger.place.x * 100,
            y: finger.place.y * 100,
            source: SCREEN,
            number,
            flags,
            mask: HAS_TIME,
            time: finger.time,
            extra: 0,
            size: [0; 2],
        }
    }
}

/// Another process, or none.
fn is_own(window: u64) -> bool {
    let is_own = with(window, |_| ()).is_some();
    if !is_own {
        set_error(error::INVALID_WINDOW);
    }
    is_own
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterTouchWindow(window: u64, flags: u32) -> Bool {
    if !is_own(window) {
        return FALSE;
    }
    with(window, |window| window.touch = Some(flags));
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterTouchWindow(window: u64) -> Bool {
    if !is_own(window) {
        return FALSE;
    }
    with(window, |window| window.touch = None);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsTouchWindow(window: u64, flags: *mut u32) -> Bool {
    let wanted = with(window, |window| window.touch).flatten();
    // SAFETY: the caller guarantees it.
    if let Some(flags) = unsafe { flags.as_mut() } {
        *flags = wanted.unwrap_or(0);
    }
    wanted.is_some() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTouchInputInfo(
    handle: u64,
    count: u32,
    target: *mut TouchInput,
    size: i32,
) -> Bool {
    if target.is_null() || count == 0 || size as usize != size_of::<TouchInput>() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    let Some(input) = STATE.lock().touches.get(&handle).copied() else {
        set_error(error::INVALID_HANDLE);
        return FALSE;
    };
    // SAFETY: the caller guarantees that there is room for at least one.
    unsafe { target.write_unaligned(input) };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseTouchInputHandle(handle: u64) -> Bool {
    if STATE.lock().touches.remove(&handle).is_some() {
        return TRUE;
    }
    set_error(error::INVALID_HANDLE);
    FALSE
}

// --- What programs ask about a finger ---

/// `PT_TOUCH`.
const KIND: u32 = 2;
/// What is given as the handle of the screen: to programs, all of them are one.
const SCREEN: u64 = 0x5_0005;
/// In hundredths of a millimetre, an inch.
const INCH: i32 = 2540;
const DOTS: i32 = 96;

/// `POINTER_INFO`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Information {
    kind: u32,
    number: u32,
    frame: u32,
    flags: u32,
    device: u64,
    window: u64,
    place: Point,
    place_in_hundredths: Point,
    raw: Point,
    raw_in_hundredths: Point,
    time: u32,
    history: u32,
    data: i32,
    keys: u32,
    counter: u64,
    change: u32,
}

/// `POINTER_TOUCH_INFO`. How large the finger is or how hard it presses is not known, and its mask says
/// so.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TouchInformation {
    pointer: Information,
    flags: u32,
    mask: u32,
    area: Rect,
    raw_area: Rect,
    orientation: u32,
    pressure: u32,
}

const _: () = assert!(size_of::<Information>() == 96 && size_of::<TouchInformation>() == 144);

fn in_hundredths(at: Point) -> Point {
    Point {
        x: at.x * INCH / DOTS,
        y: at.y * INCH / DOTS,
    }
}

impl Information {
    fn new(number: u32, finger: &Finger) -> Self {
        /// `POINTER_CHANGE_FIRSTBUTTON_DOWN` and `_UP`.
        const PRESSED: u32 = 1;
        const RELEASED: u32 = 2;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn QueryPerformanceCounter(target: *mut u64) -> Bool;
        }
        let mut counter = 0;
        // SAFETY: the pointer is valid during the call.
        unsafe { QueryPerformanceCounter(&mut counter) };
        let in_hundredths = in_hundredths(finger.place);
        Self {
            kind: KIND,
            number,
            frame: finger.frame,
            flags: finger.flags,
            device: SCREEN,
            window: finger.window,
            place: finger.place,
            place_in_hundredths: in_hundredths,
            raw: finger.place,
            raw_in_hundredths: in_hundredths,
            time: finger.time,
            history: 1,
            data: 0,
            keys: 0,
            counter,
            change: match finger.flags {
                flags if flags & flag::DOWN != 0 => PRESSED,
                flags if flags & flag::UP != 0 => RELEASED,
                _ => 0,
            },
        }
    }
}

impl TouchInformation {
    fn new(pointer: Information) -> Self {
        let Point { x, y } = pointer.place;
        let area = Rect::sized(x, y, 1, 1);
        Self {
            pointer,
            flags: 0,
            mask: 0,
            area,
            raw_area: area,
            orientation: 0,
            pressure: 0,
        }
    }
}

fn find(number: u32) -> Option<Information> {
    let state = STATE.lock();
    let found = state.fingers.get(&number);
    let found = found.map(|finger| Information::new(number, finger));
    drop(state);
    if found.is_none() {
        set_error(error::INVALID_PARAMETER);
    }
    found
}

/// That one and then the others that are on the same window, as they were the last time: what has
/// already been told about them does not happen again.
fn frame_of(number: u32) -> Option<Vec<Information>> {
    let first = find(number)?;
    let state = STATE.lock();
    let others = state.fingers.iter().filter(|(other, finger)| {
        **other != number
            && finger.window == first.window
            && finger.flags & flag::IN_CONTACT != 0
            && finger.is_delivered
    });
    let others = others.map(|(&other, finger)| {
        let flags = finger.flags & !(flag::DOWN | flag::NEW) | flag::UPDATE | flag::FIRST_BUTTON;
        Information {
            frame: first.frame,
            change: 0,
            ..Information::new(other, &Finger { flags, ..*finger })
        }
    });
    Some([first].into_iter().chain(others).collect())
}

fn give<T>(target: *mut T, value: Option<T>) -> Bool {
    match value {
        Some(value) if !target.is_null() => {
            // SAFETY: the caller guarantees that it is valid.
            unsafe { target.write_unaligned(value) };
            TRUE
        }
        Some(_) => {
            set_error(error::INVALID_PARAMETER);
            FALSE
        }
        None => FALSE,
    }
}

/// Gives as many as fit in what `count` says, and there says how many there are.
fn give_all<T>(target: *mut T, count: *mut u32, all: Option<Vec<T>>) -> Bool {
    let Some(all) = all else {
        return FALSE;
    };
    // SAFETY: the caller guarantees that it is valid, if it is not null.
    let Some(count) = (unsafe { count.as_mut() }) else {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    };
    let room = core::mem::replace(count, all.len() as u32) as usize;
    if target.is_null() {
        return TRUE;
    }
    let fits = all.len() <= room;
    for (at, one) in all.into_iter().take(room).enumerate() {
        // SAFETY: the caller guarantees that there is room for all of them.
        unsafe { target.add(at).write_unaligned(one) };
    }
    if !fits {
        set_error(error::INSUFFICIENT_BUFFER);
    }
    fits as Bool
}

/// The same with the history of each one, which only has the last message: the older ones that arrived
/// together are already one in the queue.
fn give_history<T>(
    target: *mut T,
    entries: *mut u32,
    count: *mut u32,
    all: Option<Vec<T>>,
) -> Bool {
    if all.is_some() {
        // SAFETY: the caller guarantees that it is valid, if it is not null.
        match unsafe { entries.as_mut() } {
            Some(0) if !target.is_null() => {
                set_error(error::INSUFFICIENT_BUFFER);
                return FALSE;
            }
            Some(entries) => *entries = 1,
            None => {
                set_error(error::INVALID_PARAMETER);
                return FALSE;
            }
        }
    }
    give_all(target, count, all)
}

fn as_touches(all: Vec<Information>) -> Vec<TouchInformation> {
    all.into_iter().map(TouchInformation::new).collect()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerType(number: u32, target: *mut u32) -> Bool {
    give(target, find(number).map(|one| one.kind))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerCursorId(number: u32, target: *mut u32) -> Bool {
    give(target, find(number).map(|_| 0))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerInfo(number: u32, target: *mut Information) -> Bool {
    give(target, find(number))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerTouchInfo(number: u32, target: *mut TouchInformation) -> Bool {
    give(target, find(number).map(TouchInformation::new))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerInfoHistory(
    number: u32,
    entries: *mut u32,
    target: *mut Information,
) -> Bool {
    give_all(target, entries, find(number).map(|one| [one].into()))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerTouchInfoHistory(
    number: u32,
    entries: *mut u32,
    target: *mut TouchInformation,
) -> Bool {
    let found = find(number).map(|one| [TouchInformation::new(one)].into());
    give_all(target, entries, found)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerFrameInfo(
    number: u32,
    count: *mut u32,
    target: *mut Information,
) -> Bool {
    give_all(target, count, frame_of(number))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerFrameTouchInfo(
    number: u32,
    count: *mut u32,
    target: *mut TouchInformation,
) -> Bool {
    give_all(target, count, frame_of(number).map(as_touches))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerFrameInfoHistory(
    number: u32,
    entries: *mut u32,
    count: *mut u32,
    target: *mut Information,
) -> Bool {
    give_history(target, entries, count, frame_of(number))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerFrameTouchInfoHistory(
    number: u32,
    entries: *mut u32,
    count: *mut u32,
    target: *mut TouchInformation,
) -> Bool {
    give_history(target, entries, count, frame_of(number).map(as_touches))
}

/// Each message is a frame: there are no others to skip.
#[unsafe(no_mangle)]
pub extern "system" fn SkipPointerFrameMessages(number: u32) -> Bool {
    find(number).is_some() as Bool
}

// --- The screen ---

pub fn is_there() -> bool {
    crate::mouse::options().has_touch_screen != 0
}

/// `SM_DIGITIZER`: one that is ready, for several fingers.
pub fn kinds() -> i32 {
    const INTEGRATED_TOUCH: i32 = 0x01;
    const SEVERAL: i32 = 0x40;
    const READY: i32 = 0x80;
    match is_there() {
        true => INTEGRATED_TOUCH | SEVERAL | READY,
        false => 0,
    }
}

/// How many fingers at once. It is what almost all of them can see, and nobody has asked this one.
pub fn most() -> u16 {
    const MOST: u16 = 10;
    if is_there() { MOST } else { 0 }
}

/// `POINTER_DEVICE_INFO`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DeviceInformation {
    orientation: u32,
    device: u64,
    kind: u32,
    monitor: u64,
    first_cursor: u32,
    most: u16,
    name: [u16; 520],
}

fn describe() -> DeviceInformation {
    /// `POINTER_DEVICE_TYPE_TOUCH`.
    const TOUCH: u32 = 3;
    const NEAREST: u32 = 2;
    let mut name = [0; 520];
    let text = "HID-compliant touch screen".encode_utf16();
    name.iter_mut().zip(text).for_each(|(to, unit)| *to = unit);
    DeviceInformation {
        orientation: 0,
        device: SCREEN,
        kind: TOUCH,
        monitor: system::MonitorFromWindow(0, NEAREST),
        first_cursor: 0,
        most: most(),
        name,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerDevices(count: *mut u32, target: *mut DeviceInformation) -> Bool {
    let all = is_there().then(describe).into_iter().collect();
    give_all(target, count, Some(all))
}

fn known(device: u64) -> Option<()> {
    let is_it = device == SCREEN && is_there();
    if !is_it {
        set_error(error::INVALID_PARAMETER);
    }
    is_it.then_some(())
}

#[unsafe(no_mangle)]
pub extern "system" fn GetPointerDevice(device: u64, target: *mut DeviceInformation) -> Bool {
    give(target, known(device).map(|()| describe()))
}

/// How large it is, in hundredths of a millimetre, and what part of the desktop it shows.
#[unsafe(no_mangle)]
pub extern "system" fn GetPointerDeviceRects(
    device: u64,
    whole: *mut Rect,
    shown: *mut Rect,
) -> Bool {
    let Some(()) = known(device) else {
        return FALSE;
    };
    let screen = screen();
    let Point { x, y } = in_hundredths(Point {
        x: screen.right,
        y: screen.bottom,
    });
    let done = [
        give(whole, Some(Rect::sized(0, 0, x, y))),
        give(shown, Some(screen)),
    ];
    done.iter().all(|&done| done != FALSE) as Bool
}
