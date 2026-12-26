//! Funciones que se ponen delante de la de una ventana, sin pisarse unas a otras.

use crate::native::*;
use crate::{Bool, FALSE, TRUE};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;

/// Recibe el mensaje, el número con el que se puso y el dato que la acompaña.
pub type Added = unsafe extern "system" fn(u64, u32, u64, u64, u64, u64) -> u64;

#[derive(Clone, Copy)]
struct Entry {
    function: Added,
    id: u64,
    data: u64,
}

struct Chain {
    /// La función que tenía la ventana.
    original: u64,
    /// Si la ventana es de las que reciben los textos en `u16`.
    is_wide: bool,
    /// La última es la primera que recibe los mensajes.
    entries: Vec<Entry>,
    /// Cuántas quedan por llamar, en cada mensaje que está a medias.
    running: Vec<usize>,
}

static CHAINS: Lock<BTreeMap<u64, Chain>> = Lock::new(BTreeMap::new());

const PROCEDURE: i32 = -4;

fn with<T>(window: u64, action: impl FnOnce(&mut Chain) -> T) -> Option<T> {
    CHAINS.lock().get_mut(&window).map(action)
}

fn same(entry: &Entry, function: Added, id: u64) -> bool {
    entry.function as usize == function as usize && entry.id == id
}

fn set_procedure(window: u64, procedure: u64, is_wide: bool) -> u64 {
    let value = procedure as i64;
    // SAFETY: la función es la de una ventana, y la forma es la que ya tenía.
    unsafe {
        let old = match is_wide {
            true => SetWindowLongPtrW(window, PROCEDURE, value),
            false => SetWindowLongPtrA(window, PROCEDURE, value),
        };
        old as u64
    }
}

pub unsafe extern "system" fn SetWindowSubclass(
    window: u64,
    function: Option<Added>,
    id: u64,
    data: u64,
) -> Bool {
    let Some(function) = function else {
        return FALSE;
    };
    // SAFETY: solo consultan la ventana.
    let is_wide = unsafe {
        if IsWindow(window) == 0 {
            return FALSE;
        }
        IsWindowUnicode(window) != 0
    };
    let known = with(window, |chain| {
        match chain
            .entries
            .iter_mut()
            .find(|entry| same(entry, function, id))
        {
            Some(entry) => entry.data = data,
            None => chain.entries.push(Entry { function, id, data }),
        }
    });
    if known.is_none() {
        let chain = Chain {
            original: 0,
            is_wide,
            entries: alloc::vec![Entry { function, id, data }],
            running: Vec::new(),
        };
        CHAINS.lock().insert(window, chain);
        let procedure = receive as Procedure as usize as u64;
        let original = set_procedure(window, procedure, is_wide);
        with(window, |chain| chain.original = original);
    }
    TRUE
}

pub unsafe extern "system" fn GetWindowSubclass(
    window: u64,
    function: Option<Added>,
    id: u64,
    data: *mut u64,
) -> Bool {
    let found = function.and_then(|function| {
        with(window, |chain| {
            let mut entries = chain.entries.iter();
            entries
                .find(|entry| same(entry, function, id))
                .map(|entry| entry.data)
        })
        .flatten()
    });
    if !data.is_null() {
        unsafe { *data = found.unwrap_or(0) };
    }
    found.is_some() as Bool
}

pub unsafe extern "system" fn RemoveWindowSubclass(
    window: u64,
    function: Option<Added>,
    id: u64,
) -> Bool {
    let Some(function) = function else {
        return FALSE;
    };
    let removed = with(window, |chain| {
        let at = chain
            .entries
            .iter()
            .position(|entry| same(entry, function, id))?;
        chain.entries.remove(at);
        for left in &mut chain.running {
            if at < *left {
                *left -= 1;
            }
        }
        Some(())
    });
    release(window);
    (removed.flatten().is_some()) as Bool
}

/// Devuelve su función a la ventana si ya no hace falta la de aquí. Si otro ha puesto la suya
/// encima, se queda.
fn release(window: u64) {
    let idle = with(window, |chain| {
        let is_idle = chain.entries.is_empty() && chain.running.is_empty();
        is_idle.then_some((chain.original, chain.is_wide))
    });
    let Some((original, is_wide)) = idle.flatten() else {
        return;
    };
    // SAFETY: solo lee un número.
    let current = unsafe { GetWindowLongPtrW(window, PROCEDURE) } as u64;
    if current == receive as Procedure as usize as u64 {
        set_procedure(window, original, is_wide);
        CHAINS.lock().remove(&window);
    }
}

unsafe extern "system" fn receive(window: u64, message: u32, w: u64, l: u64) -> u64 {
    let begun = with(window, |chain| chain.running.push(chain.entries.len()));
    if begun.is_none() {
        // SAFETY: son los datos que han llegado.
        return unsafe { DefWindowProcW(window, message, w, l) };
    }
    // SAFETY: son los datos que han llegado.
    let result = unsafe { DefSubclassProc(window, message, w, l) };
    if message == wm::NC_DESTROY {
        CHAINS.lock().remove(&window);
        return result;
    }
    with(window, |chain| chain.running.pop());
    release(window);
    result
}

/// Pasa el mensaje a la siguiente función, y al final a la de la ventana.
pub unsafe extern "system" fn DefSubclassProc(window: u64, message: u32, w: u64, l: u64) -> u64 {
    enum Next {
        Added(Entry),
        Original(u64, bool),
    }
    let next = with(window, |chain| match chain.running.last_mut() {
        Some(left) if *left > 0 => {
            *left -= 1;
            (Next::Added(chain.entries[*left]), *left + 1)
        }
        _ => (Next::Original(chain.original, chain.is_wide), 0),
    });
    // SAFETY: son los datos que han llegado, para una función de esa ventana.
    unsafe {
        let result = match next {
            Some((Next::Added(entry), before)) => {
                let result = (entry.function)(window, message, w, l, entry.id, entry.data);
                // Por si pasa el mismo mensaje dos veces.
                with(window, |chain| {
                    let count = chain.entries.len();
                    if let Some(left) = chain.running.last_mut() {
                        *left = before.min(count);
                    }
                });
                return result;
            }
            Some((Next::Original(original, true), _)) => {
                CallWindowProcW(original, window, message, w, l)
            }
            Some((Next::Original(original, false), _)) => {
                CallWindowProcA(original, window, message, w, l)
            }
            None => DefWindowProcW(window, message, w, l),
        };
        result
    }
}

comun::numbered! {
    SetWindowSubclass: SetWindowSubclass = 410;
    GetWindowSubclass: GetWindowSubclass = 411;
    RemoveWindowSubclass: RemoveWindowSubclass = 412;
    DefSubclassProc: DefSubclassProc = 413;
}
