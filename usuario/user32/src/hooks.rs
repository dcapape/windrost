//! Ganchos (`SetWindowsHookEx`): funciones del programa que ven los mensajes de un hilo
//! suyo antes que las ventanas. Para todos los programas a la vez solo hay los que ven el
//! teclado y el ratón antes que nadie (`WH_KEYBOARD_LL` y `WH_MOUSE_LL`): a esos les pregunta
//! el núcleo, en el hilo que los ha puesto.

use crate::native::{
    LOW_KEY, LOW_MOUSE, Message, Point, error, operation, request, set_error, thread_id,
};
use crate::{Bool, FALSE, TRUE};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Qué ve cada uno.
mod kind {
    /// Lo que pasa por el bucle de un cuadro, un menú o una barra.
    pub const FILTER: i32 = -1;
    /// Lo mismo, y antes. Es de todos los programas, pero aquí solo del que lo pone.
    pub const SYSTEM_FILTER: i32 = 6;
    pub const KEYBOARD: i32 = 2;
    pub const GET_MESSAGE: i32 = 3;
    /// Lo que se manda a las ventanas, antes de que lo atiendan.
    pub const SENT: i32 = 4;
    pub const MOUSE: i32 = 7;
    /// Lo mismo que `SENT`, con lo que han contestado.
    pub const ANSWERED: i32 = 12;
    /// El teclado y el ratón de todos los programas.
    pub const LOW_KEYBOARD: i32 = 13;
    pub const LOW_MOUSE: i32 = 14;
}

/// Lo primero que recibe la función: si el mensaje se quita de la cola o solo se mira.
const ACTION: i32 = 0;
const NO_REMOVE: i32 = 3;

pub type Procedure = unsafe extern "system" fn(i32, u64, u64) -> u64;

#[derive(Clone, Copy)]
struct Hook {
    handle: u64,
    kind: i32,
    thread: u32,
    procedure: Procedure,
}

struct Hooks {
    /// Los últimos en ponerse, al final: son los primeros en enterarse.
    all: Vec<Hook>,
    /// Los que están corriendo en cada hilo, unos dentro de otros.
    running: BTreeMap<u32, Vec<Hook>>,
    next: u64,
}

static HOOKS: Lock<Hooks> = Lock::new(Hooks {
    all: Vec::new(),
    running: BTreeMap::new(),
    next: 0x1_0001,
});

/// Cuántos hay puestos: casi siempre ninguno, y así no se busca en cada mensaje.
static COUNT: AtomicUsize = AtomicUsize::new(0);

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowsHookExW(
    kind: i32,
    procedure: Option<Procedure>,
    _module: u64,
    thread: u32,
) -> u64 {
    let own = thread_id();
    // Los de todo el sistema son del hilo que los pone.
    let (is_known, thread) = match kind {
        kind::KEYBOARD | kind::GET_MESSAGE | kind::SENT | kind::MOUSE | kind::ANSWERED => {
            (thread != 0, thread)
        }
        kind::FILTER | kind::SYSTEM_FILTER => match thread {
            0 => (true, own),
            _ => (true, thread),
        },
        kind::LOW_KEYBOARD | kind::LOW_MOUSE => (thread == 0, own),
        _ => (false, thread),
    };
    let Some(procedure) = procedure.filter(|_| is_known) else {
        const INVALID_FILTER: u32 = 1427;
        set_error(match procedure {
            None => INVALID_FILTER,
            Some(_) => error::INVALID_PARAMETER,
        });
        return 0;
    };
    let mut hooks = HOOKS.lock();
    let handle = hooks.next;
    hooks.next += 2;
    hooks.all.push(Hook {
        handle,
        kind,
        thread,
        procedure,
    });
    COUNT.store(hooks.all.len(), Relaxed);
    drop(hooks);
    tell_kernel(kind, true);
    handle
}

/// Le dice al núcleo si este hilo tiene algún gancho de los de todo el sistema.
fn tell_kernel(kind: i32, on: bool) {
    let low = match kind {
        kind::LOW_KEYBOARD => LOW_KEY,
        kind::LOW_MOUSE => LOW_MOUSE,
        _ => return,
    };
    let _ = request(operation::LOW_HOOK, 0, [low as u64, on as u64, 0, 0]);
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowsHookExA(
    kind: i32,
    procedure: Option<Procedure>,
    module: u64,
    thread: u32,
) -> u64 {
    SetWindowsHookExW(kind, procedure, module, thread)
}

#[unsafe(no_mangle)]
pub extern "system" fn UnhookWindowsHookEx(handle: u64) -> Bool {
    let mut hooks = HOOKS.lock();
    let found = hooks.all.iter().position(|hook| hook.handle == handle);
    if let Some(at) = found {
        let gone = hooks.all.remove(at);
        COUNT.store(hooks.all.len(), Relaxed);
        let same = |hook: &Hook| (hook.kind, hook.thread) == (gone.kind, gone.thread);
        let last = !hooks.all.iter().any(same);
        drop(hooks);
        if last && gone.thread == thread_id() {
            tell_kernel(gone.kind, false);
        }
        return TRUE;
    }
    drop(hooks);
    const INVALID_HOOK: u32 = 1404;
    set_error(INVALID_HOOK);
    FALSE
}

/// Pasa el aviso al que se puso antes que el que está corriendo. Como en Windows, no
/// importa qué gancho se diga.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallNextHookEx(_: u64, code: i32, wparam: u64, lparam: u64) -> u64 {
    let current = {
        let hooks = HOOKS.lock();
        let running = hooks.running.get(&thread_id());
        running.and_then(|running| running.last().copied())
    };
    match current {
        // SAFETY: los datos son los que ha recibido quien llama.
        Some(hook) => unsafe { call(hook.kind, hook.handle, code, wparam, lparam) },
        None => 0,
    }
}

/// Llama al último gancho de este hilo que se pusiera antes que `before`.
unsafe fn call(kind: i32, before: u64, code: i32, wparam: u64, lparam: u64) -> u64 {
    if COUNT.load(Relaxed) == 0 {
        return 0;
    }
    let thread = thread_id();
    let hook = {
        let mut hooks = HOOKS.lock();
        // Los números van en aumento, así que vale aunque `before` ya no esté.
        let mine =
            |hook: &&Hook| (hook.kind, hook.thread) == (kind, thread) && hook.handle < before;
        let Some(hook) = hooks.all.iter().rev().find(mine).copied() else {
            return 0;
        };
        hooks.running.entry(thread).or_default().push(hook);
        hook
    };
    // SAFETY: es una función del programa con lo que espera. No se tiene ningún cerrojo.
    let result = unsafe { (hook.procedure)(code, wparam, lparam) };
    let mut hooks = HOOKS.lock();
    if let Some(running) = hooks.running.get_mut(&thread) {
        running.pop();
        if running.is_empty() {
            hooks.running.remove(&thread);
        }
    }
    result
}

/// Enseña un mensaje a los dos que filtran. Si alguno contesta que sí, no hay que atenderlo.
///
/// # Safety
///
/// `message` tiene que ser un mensaje que se pueda cambiar.
pub unsafe fn filter(message: *mut Message, code: i32) -> bool {
    [kind::SYSTEM_FILTER, kind::FILTER]
        .into_iter()
        // SAFETY: es lo que esperan.
        .any(|kind| unsafe { call(kind, u64::MAX, code, 0, message as u64) } != 0)
}

/// Quita el que tenga esa función.
#[unsafe(no_mangle)]
pub extern "system" fn UnhookWindowsHook(kind: i32, procedure: Option<Procedure>) -> Bool {
    let handle = {
        let hooks = HOOKS.lock();
        let is_it = |hook: &&Hook| {
            let same = procedure.is_some_and(|own| own as usize == hook.procedure as usize);
            hook.kind == kind && same
        };
        hooks.all.iter().rev().find(is_it).map(|hook| hook.handle)
    };
    UnhookWindowsHookEx(handle.unwrap_or(0))
}

/// `KBDLLHOOKSTRUCT`.
#[repr(C)]
struct LowKey {
    key: u32,
    scan: u32,
    flags: u32,
    time: u32,
    extra: u64,
}

/// `MSLLHOOKSTRUCT`.
#[repr(C)]
struct LowMouse {
    at: Point,
    data: u32,
    flags: u32,
    time: u32,
    extra: u64,
}

/// Contesta al núcleo, que enseña una tecla o algo del ratón antes de dárselo a nadie. Si no
/// es cero, no lo recibe ninguna ventana.
pub fn low(message: &Message) -> u64 {
    let (wparam, lparam, time) = (message.wparam, message.lparam, message.time);
    let kind = wparam as u32 as u64;
    // SAFETY: cada gancho recibe lo que le corresponde, y vive hasta que vuelve.
    unsafe {
        if message.message == LOW_KEY {
            let data = LowKey {
                key: (wparam >> 32) as u32,
                scan: lparam as u32,
                flags: (lparam >> 32) as u32,
                time,
                extra: 0,
            };
            let data = &raw const data as u64;
            return call(kind::LOW_KEYBOARD, u64::MAX, ACTION, kind, data);
        }
        let data = LowMouse {
            at: Point {
                x: lparam as i32,
                y: (lparam >> 32) as i32,
            },
            data: (wparam >> 32) as u32,
            flags: 0,
            time,
            extra: 0,
        };
        call(
            kind::LOW_MOUSE,
            u64::MAX,
            ACTION,
            kind,
            &raw const data as u64,
        )
    }
}

/// `MOUSEHOOKSTRUCTEX`.
#[repr(C)]
struct Mouse {
    at: Point,
    window: u64,
    hit: u32,
    extra: u64,
    data: u32,
}

/// Enseña a los ganchos un mensaje del teclado o del ratón. Devuelve si lo descartan.
pub fn discards(message: &Message, is_mouse: bool, keep: bool) -> bool {
    const FIRST_OUTSIDE: u32 = 0xA0;
    const LAST_OUTSIDE: u32 = 0xAD;
    const FIRST_KEY: u32 = 0x100;
    const LAST_KEY: u32 = 0x107;
    const CLIENT: u32 = 1;
    let code = if keep { NO_REMOVE } else { ACTION };
    let newest = u64::MAX;
    // SAFETY: cada gancho recibe lo que le corresponde, y vive hasta que vuelve.
    unsafe {
        if is_mouse {
            let is_outside = (FIRST_OUTSIDE..=LAST_OUTSIDE).contains(&message.message);
            let data = Mouse {
                at: Point {
                    x: message.x,
                    y: message.y,
                },
                window: message.window,
                hit: match is_outside {
                    true => message.wparam as u32,
                    false => CLIENT,
                },
                extra: 0,
                data: message.wparam as u32 & 0xFFFF_0000,
            };
            let data = &raw const data as u64;
            return call(kind::MOUSE, newest, code, message.message as u64, data) != 0;
        }
        let is_key = (FIRST_KEY..=LAST_KEY).contains(&message.message);
        let is_character = !matches!(message.message & 3, 0 | 1);
        is_key
            && !is_character
            && call(kind::KEYBOARD, newest, code, message.wparam, message.lparam) != 0
    }
}

/// Enseña a los ganchos lo que va a recibir el programa, que pueden cambiarlo.
pub fn retrieved(message: &mut Message, keep: bool) {
    let message = &raw mut *message as u64;
    // SAFETY: el mensaje vive hasta que vuelve.
    unsafe { call(kind::GET_MESSAGE, u64::MAX, ACTION, !keep as u64, message) };
}

/// `CWPRETSTRUCT`. Sin lo primero es `CWPSTRUCT`.
#[repr(C)]
struct Sent {
    result: u64,
    lparam: u64,
    wparam: u64,
    message: u32,
    window: u64,
}

/// Enseña a los ganchos un mensaje mandado a una ventana, antes y después de que lo
/// atienda con `deliver`. No pueden cambiarlo. Windows no hace lo que dice su documentación:
/// avisa de los que vienen de otro hilo, no de los propios.
pub fn sent(
    window: u64,
    (message, wparam, lparam): (u32, u64, u64),
    is_foreign: bool,
    deliver: impl FnOnce() -> u64,
) -> u64 {
    if COUNT.load(Relaxed) == 0 {
        return deliver();
    }
    let mut data = Sent {
        result: 0,
        lparam,
        wparam,
        message,
        window,
    };
    // SAFETY: los datos viven hasta que vuelve cada gancho.
    unsafe {
        let before = &raw const data.lparam as u64;
        call(kind::SENT, u64::MAX, ACTION, is_foreign as u64, before);
        data.result = deliver();
        let after = &raw const data as u64;
        call(kind::ANSWERED, u64::MAX, ACTION, is_foreign as u64, after);
    }
    data.result
}
