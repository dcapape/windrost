//! Activation, focus and mouse capture, and the messages that go with them.

use crate::message::send;
use crate::native::*;
use crate::window::{self, IsChild, root, with};
use crate::{Bool, FALSE, TRUE};

/// Own messages: for the owner thread to place the window, or show it as `wparam` says. They are
/// outside those of Windows and those `RegisterWindowMessage` hands out. They carry no pointers, so
/// that they also work between processes. `LOW_KEY` and `LOW_MOUSE` go between the two.
pub const PLACE: u32 = 0x0001_0001;
pub const SHOW: u32 = 0x0001_0004;
/// For the owner thread to destroy a window whose parent, from another thread, is being destroyed.
pub const DESTROY: u32 = 0x0001_0006;
/// A `WM_COPYDATA` from another process, with its section in `lparam`.
pub const COPY_DATA: u32 = 0x0001_0005;
/// `WM_GETTEXT` and `WM_SETTEXT`, the same way.
pub const GET_TEXT: u32 = 0x0001_0007;
pub const SET_TEXT: u32 = 0x0001_0008;
/// `WM_SETTINGCHANGE` with a text, the same way.
pub const SETTING_CHANGE: u32 = 0x0001_0009;
/// The drives that have come or gone, whose letters are in `lparam`.
pub const DRIVES_CHANGED: u32 = 0x0001_000D;
/// Something is being dragged over a text box: `wparam` is the stage and `lparam` the point.
pub const DROP_OVER: u32 = 0x0001_000A;
/// A text dropped on one, in a section. `wparam` is where, twice, plus one if it is moved.
pub const DROP_TEXT: u32 = 0x0001_000B;
/// A `WM_DROPFILES` from another process, with its block in a section and its size in `wparam`.
pub const DROP_FILES: u32 = 0x0001_000C;

/// What the thread of a window has done with the finger of `wparam`, which the driver of the touch
/// screens asks (see `finger::Answer`).
pub const ABOUT_FINGER: u32 = 0x0001_000A;

/// Notifies where the client area is now.
pub fn moved(window: u64) {
    if let Some(info) = info(window) {
        let origin = self::info(info.parent).map_or((0, 0), |p| (p.client.left, p.client.top));
        let (x, y) = (info.client.left - origin.0, info.client.top - origin.1);
        send(window, wm::MOVE, 0, pack(x, y));
    }
}

/// Notifies the size. `kind` is 0, 1 if it is minimized or 2 if it is maximized.
pub fn sized(window: u64, kind: u64) {
    if let Some(info) = info(window) {
        let size = match kind {
            1 => 0,
            _ => pack(info.client.width(), info.client.height()),
        };
        send(window, wm::SIZE, kind, size);
    }
}

/// Puts a top-level window in the foreground and with the keyboard.
pub fn activate(window: u64, by_mouse: bool) {
    let Some(description) = info(window) else {
        return;
    };
    let before = state();
    if before.active == window && before.foreground == window {
        return;
    }
    let is_own = description.thread == thread_id();
    if is_own && crate::hooks::prevents_activation(window, before.active, by_mouse) {
        return;
    }
    let mut old = 0u64;
    let asked = [address(&mut old), 0, 0, 0];
    if request(operation::SET_FOREGROUND, window, asked).is_err() {
        return;
    }
    if !is_own {
        return; // the kernel notifies its thread
    }
    let placement = Placement {
        flags: Placement::ORDER,
        ..Placement::default()
    };
    let _ = request(
        operation::PLACE,
        window,
        [&raw const placement as u64, 0, 0, 0],
    );
    activated(window, before.active, old, by_mouse);
}

/// It is already the active window: it still has to be told.
fn activated(window: u64, before: u64, foreground: u64, by_mouse: bool) {
    if before != 0 && before != window {
        inactive(before, window);
    }
    let process = |window: u64| info(window).map(|info| info.process);
    if process(foreground) != process(window) || before == 0 {
        send(window, wm::ACTIVATE_APP, 1, 0);
    }
    send(window, wm::NC_ACTIVATE, 1, 0);
    let minimized = info(window).is_some_and(|info| info.style & style::MINIMIZED != 0);
    let how = if by_mouse { 2 } else { 1 };
    send(window, wm::ACTIVATE, how | (minimized as u64) << 16, before);
    // The keyboard does not stay in another window, even if the program does not pass the message
    // to `DefWindowProcW`, which is what brings it.
    let now = state();
    if now.active == window && (now.focus == 0 || root(now.focus) != window) {
        SetFocus(window);
    }
}

fn inactive(window: u64, next: u64) {
    send(window, wm::NC_ACTIVATE, 0, next);
    send(window, wm::ACTIVATE, 0, next);
}

/// The foreground has moved to another thread.
pub fn deactivated(window: u64, next: u64) {
    inactive(window, next);
    send(window, wm::ACTIVATE_APP, 0, 0);
    let focus = state().focus;
    if focus != 0 {
        let _ = request(operation::SET_FOCUS, 0, [0; 4]);
        send(focus, wm::KILL_FOCUS, next, 0);
    }
}

/// Handles a notification from the kernel.
pub fn handle(message: &Message) {
    let window = message.window;
    match message.message {
        ACTIVATED => {
            // Alt+Tab also restores minimized ones.
            if window::IsIconic(window) != 0 {
                window::ShowWindow(window, 9);
            }
            let before = state();
            if before.foreground == window && before.active != window {
                let _ = request(
                    operation::SET_FOREGROUND,
                    window,
                    [address(&mut 0u64), 0, 0, 0],
                );
                activated(window, before.active, 0, false);
            }
        }
        DEACTIVATED => deactivated(window, message.wparam),
        CAPTURE_LOST => {
            send(window, wm::CAPTURE_CHANGED, 0, message.wparam);
        }
        _ => {}
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetFocus(window: u64) -> u64 {
    let before = state();
    let old = before.focus;
    if old == window && window != 0 {
        return old;
    }
    if window != 0 {
        let Some(info) = info(window) else {
            return 0;
        };
        if info.thread != thread_id() || info.style & (style::DISABLED | style::MINIMIZED) != 0 {
            return 0;
        }
        let top = root(window);
        if before.active != top {
            activate(top, false);
            if state().focus == window {
                return old;
            }
        }
    }
    let old = state().focus;
    if request(operation::SET_FOCUS, window, [0; 4]).is_err() {
        return 0;
    }
    if old != 0 && old != window {
        send(old, wm::KILL_FOCUS, window, 0);
    }
    // It may have changed it on finding out.
    if window != 0 && state().focus == window {
        send(window, wm::SET_FOCUS, old, 0);
    }
    old
}

#[unsafe(no_mangle)]
pub extern "system" fn GetFocus() -> u64 {
    state().focus
}

#[unsafe(no_mangle)]
pub extern "system" fn GetActiveWindow() -> u64 {
    state().active
}

#[unsafe(no_mangle)]
pub extern "system" fn SetActiveWindow(window: u64) -> u64 {
    let old = state().active;
    activate(window, false);
    old
}

#[unsafe(no_mangle)]
pub extern "system" fn GetForegroundWindow() -> u64 {
    state().foreground
}

#[unsafe(no_mangle)]
pub extern "system" fn SetForegroundWindow(window: u64) -> Bool {
    if info(window).is_none() {
        return FALSE;
    }
    activate(root(window), false);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn AllowSetForegroundWindow(_: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SwitchToThisWindow(window: u64, _: Bool) {
    if window::IsIconic(window) != 0 {
        window::ShowWindow(window, 9);
    }
    SetForegroundWindow(window);
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCapture() -> u64 {
    state().capture
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCapture(window: u64) -> u64 {
    let old = state().capture;
    if request(operation::SET_CAPTURE, window, [0; 4]).is_err() {
        return 0;
    }
    if old != 0 {
        send(old, wm::CAPTURE_CHANGED, 0, window);
    }
    old
}

#[unsafe(no_mangle)]
pub extern "system" fn ReleaseCapture() -> Bool {
    if state().capture != 0 {
        SetCapture(0);
    }
    TRUE
}

/// Each thread has its own input.
#[unsafe(no_mangle)]
pub extern "system" fn AttachThreadInput(from: u32, to: u32, _: Bool) -> Bool {
    (from != to) as Bool
}

/// Window that has been blocked by one of its dialogs.
pub fn blocked(window: u64) {
    let owned = |&other: &u64| {
        info(other).is_some_and(|info| {
            info.owner == window && info.visible != 0 && info.style & style::DISABLED == 0
        })
    };
    if let Some(dialog) = children(0).into_iter().find(owned) {
        activate(dialog, false);
    }
}

/// The window, or one inside it, has the keyboard.
pub fn has_focus(window: u64) -> bool {
    let focus = state().focus;
    focus != 0 && (focus == window || IsChild(window, focus) != 0)
}

#[repr(C)]
pub struct ThreadInput {
    size: u32,
    flags: u32,
    active: u64,
    focus: u64,
    capture: u64,
    menu_owner: u64,
    move_size: u64,
    caret: u64,
    caret_area: Rect,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGUIThreadInfo(_: u32, target: *mut ThreadInput) -> Bool {
    let state = state();
    unsafe {
        *target = ThreadInput {
            size: size_of::<ThreadInput>() as u32,
            flags: 0,
            active: state.active,
            focus: state.focus,
            capture: state.capture,
            menu_owner: 0,
            move_size: 0,
            caret: 0,
            caret_area: Rect::default(),
        }
    };
    TRUE
}

/// Removes the active look of the frame if requested, for `FlashWindow`.
#[unsafe(no_mangle)]
pub extern "system" fn FlashWindow(window: u64, _: Bool) -> Bool {
    with(window, |window| window.active).unwrap_or(false) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FlashWindowEx(request: *const u64) -> Bool {
    // The second field, after the size and its padding, is the window.
    FlashWindow(unsafe { *request.add(1) }, TRUE)
}
