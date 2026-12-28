//! Activación, foco y captura del ratón, y los avisos que llevan.

use crate::message::send;
use crate::native::*;
use crate::window::{self, IsChild, root, with};
use crate::{Bool, FALSE, TRUE};

/// Mensajes propios: que el hilo dueño coloque la ventana, o la muestre como diga `wparam`.
/// Están fuera de los de Windows y de los que reparte `RegisterWindowMessage`. No llevan
/// punteros, para que valgan también entre procesos. `LOW_KEY` y `LOW_MOUSE` van entre los dos.
pub const PLACE: u32 = 0x0001_0001;
pub const SHOW: u32 = 0x0001_0004;
/// A `WM_COPYDATA` from another process, with its section in `lparam`.
pub const COPY_DATA: u32 = 0x0001_0005;

/// Avisa de dónde está ahora la zona de dibujo.
pub fn moved(window: u64) {
    if let Some(info) = info(window) {
        let origin = self::info(info.parent).map_or((0, 0), |p| (p.client.left, p.client.top));
        let (x, y) = (info.client.left - origin.0, info.client.top - origin.1);
        send(window, wm::MOVE, 0, pack(x, y));
    }
}

/// Avisa del tamaño. `kind` es 0, 1 si está minimizada o 2 si está maximizada.
pub fn sized(window: u64, kind: u64) {
    if let Some(info) = info(window) {
        let size = match kind {
            1 => 0,
            _ => pack(info.client.width(), info.client.height()),
        };
        send(window, wm::SIZE, kind, size);
    }
}

/// Pone una ventana principal en primer plano y con el teclado.
pub fn activate(window: u64, by_mouse: bool) {
    let Some(description) = info(window) else {
        return;
    };
    let before = state();
    if before.active == window && before.foreground == window {
        return;
    }
    let mut old = 0u64;
    let asked = [address(&mut old), 0, 0, 0];
    if request(operation::SET_FOREGROUND, window, asked).is_err() {
        return;
    }
    if description.thread != thread_id() {
        return; // el núcleo avisa a su hilo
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

/// Ya es la ventana activa: falta decírselo.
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
    // El teclado no se queda en otra ventana, aunque el programa no pase el aviso a
    // `DefWindowProcW`, que es quien lo trae.
    let now = state();
    if now.active == window && (now.focus == 0 || root(now.focus) != window) {
        SetFocus(window);
    }
}

fn inactive(window: u64, next: u64) {
    send(window, wm::NC_ACTIVATE, 0, next);
    send(window, wm::ACTIVATE, 0, next);
}

/// El primer plano ha pasado a otro hilo.
pub fn deactivated(window: u64, next: u64) {
    inactive(window, next);
    send(window, wm::ACTIVATE_APP, 0, 0);
    let focus = state().focus;
    if focus != 0 {
        let _ = request(operation::SET_FOCUS, 0, [0; 4]);
        send(focus, wm::KILL_FOCUS, next, 0);
    }
}

/// Atiende un aviso del núcleo.
pub fn handle(message: &Message) {
    let window = message.window;
    match message.message {
        ACTIVATED => {
            // Alt+Tab también recupera las minimizadas.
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
    // Puede haberlo cambiado al enterarse.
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

/// Cada hilo tiene su entrada.
#[unsafe(no_mangle)]
pub extern "system" fn AttachThreadInput(from: u32, to: u32, _: Bool) -> Bool {
    (from != to) as Bool
}

/// Ventana que se ha quedado bloqueada por un diálogo suyo.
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

/// La ventana, o una de dentro, tiene el teclado.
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

/// Quita el modo activo del marco si se pide, para `FlashWindow`.
#[unsafe(no_mangle)]
pub extern "system" fn FlashWindow(window: u64, _: Bool) -> Bool {
    with(window, |window| window.active).unwrap_or(false) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FlashWindowEx(request: *const u64) -> Bool {
    // El segundo campo, tras el tamaño y su relleno, es la ventana.
    FlashWindow(unsafe { *request.add(1) }, TRUE)
}
