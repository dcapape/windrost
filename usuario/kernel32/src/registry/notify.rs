//! `RegNotifyChangeKeyValue`.
//!
//! Cada punto del diario (ver `store.rs`) tiene un suceso con nombre, que activa quien
//! escribe el siguiente bloque, sea del proceso que sea. Quien quiere enterarse de los
//! cambios de una clave guarda una suma de su contenido, espera a ese suceso y vuelve a
//! calcularla: si es otra, avisa; si no, espera al siguiente. Lo hace un hilo por aviso.
//!
//! Escribir lo mismo que había no cuenta como un cambio, y en Windows tampoco.

use super::store::{SUM_START, Store, sum, with};
use super::tree::{Id, Tree};
use super::{HANDLES, NOTIFY, Result, places, to_bytes};
use crate::file::Handle;
use crate::process::DuplicateHandle;
use crate::sync::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use crate::thread::CreateThread;
use crate::{FALSE, GetLastError, TRUE};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::CURRENT_PROCESS;
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

/// Claves creadas o borradas.
const NAMES: u32 = 1;
/// Valores creados, cambiados o borrados.
const VALUES: u32 = 4;
/// Con las de atributos y permisos, que aquí no cambian nunca, y la que dice que el aviso
/// no depende del hilo que lo pide: aquí nunca depende.
pub const KNOWN: u32 = 0x1000_000F;

/// Un aviso pedido y todavía no dado.
pub struct Watch {
    places: Vec<Id>,
    subtree: bool,
    filter: u32,
    /// El contenido de la clave al pedirlo.
    before: u64,
    /// El suceso, con el número que le da el programa y una copia propia.
    asked: u64,
    event: Handle,
    /// Se activa para que el hilo deje de esperar.
    stop: Handle,
    /// Si al dejar de esperar no hay que activar el suceso.
    replaced: AtomicBool,
}

fn new_event() -> Result<Handle> {
    // SAFETY: sin nombre ni permisos.
    match unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) } {
        0 => Err(GetLastError()),
        event => Ok(Handle(event)),
    }
}

/// Suma de lo que se vigila de una clave.
fn content(tree: &Tree, id: Id, subtree: bool, filter: u32, start: u64) -> u64 {
    let Some(key) = tree.get(id) else {
        return start;
    };
    let mut total = sum(start, &id.to_le_bytes());
    if filter & VALUES != 0 {
        for value in &key.values {
            let sizes = [value.kind, value.name.len() as u32, value.data.len() as u32];
            for number in sizes {
                total = sum(total, &number.to_le_bytes());
            }
            total = sum(sum(total, &to_bytes(&value.name)), &value.data);
        }
    }
    for &child in &key.children {
        if filter & NAMES != 0 {
            total = sum(total, &child.to_le_bytes());
        }
        if subtree {
            total = content(tree, child, true, filter, total);
        }
    }
    total
}

impl Watch {
    fn content(&self, tree: &Tree) -> u64 {
        content_of(tree, &self.places, self.subtree, self.filter)
    }

    /// Suceso por el que seguir esperando, o `None` si la clave ya ha cambiado.
    fn pending(&self, store: &Store) -> Result<Option<Handle>> {
        let exists = self.places.iter().any(|&id| store.tree.get(id).is_some());
        if !exists || self.content(&store.tree) != self.before {
            return Ok(None);
        }
        store.next_change().map(Some)
    }

    /// Espera hasta que haya que avisar.
    fn wait(&self) {
        // Si algo falla se avisa: el programa mirará la clave y verá qué pasa.
        while let Ok(Some(change)) = with(|store| self.pending(store)) {
            let objects = [change.0, self.stop.0];
            // SAFETY: son dos sucesos de aquí.
            if unsafe { WaitForMultipleObjects(2, objects.as_ptr(), FALSE, INFINITE) } != 0 {
                return;
            }
        }
    }

    /// Cerrar la clave también activa el suceso.
    pub fn key_closed(&self) {
        SetEvent(self.stop.0);
    }
}

fn content_of(tree: &Tree, places: &[Id], subtree: bool, filter: u32) -> u64 {
    places.iter().fold(SUM_START, |total, &id| {
        content(tree, id, subtree, filter, total)
    })
}

extern "system" fn run(watch: *const Watch) -> u32 {
    // SAFETY: es la referencia que `start` ha dejado para este hilo.
    let watch = unsafe { Arc::from_raw(watch) };
    watch.wait();
    // Antes de avisar: el programa puede pedir otro en cuanto se active el suceso.
    for open in HANDLES.lock().open.values_mut() {
        open.watches.retain(|other| !Arc::ptr_eq(other, &watch));
    }
    if !watch.replaced.load(Ordering::Acquire) {
        SetEvent(watch.event.0);
    }
    0
}

/// Vigila una clave: con otro hilo, que activará `event`, o con este si es cero.
pub fn start(key: u64, subtree: bool, filter: u32, event: u64) -> Result {
    let copy = if event == 0 {
        new_event()?
    } else {
        const SAME_ACCESS: u32 = 2;
        let mut copy = 0;
        let own = CURRENT_PROCESS;
        // SAFETY: el puntero es válido durante la llamada.
        let ok = unsafe { DuplicateHandle(own, event, own, &mut copy, 0, FALSE, SAME_ACCESS) };
        if ok == FALSE {
            return Err(crate::error::INVALID_HANDLE);
        }
        Handle(copy)
    };
    let stop = new_event()?;
    let watch = with(|store| {
        let places = places(&store.tree, key, NOTIFY)?;
        let before = content_of(&store.tree, &places, subtree, filter);
        let mut watch = Watch {
            places,
            subtree,
            filter,
            before,
            asked: event,
            event: copy,
            stop,
            replaced: AtomicBool::new(false),
        };
        let mut handles = HANDLES.lock();
        let Some(open) = handles.open.get_mut(&key) else {
            // Una predefinida: no se puede cerrar.
            return Ok(Arc::new(watch));
        };
        // Hay programas que lo vuelven a pedir sin que el anterior haya avisado. El nuevo
        // ocupa su lugar, y parte de lo que había entonces para no perder ningún cambio.
        let old = open.watches.iter().position(|other| {
            event != 0 && other.asked == event && (other.subtree, other.filter) == (subtree, filter)
        });
        if let Some(old) = old {
            let old = open.watches.swap_remove(old);
            old.replaced.store(true, Ordering::Release);
            SetEvent(old.stop.0);
            watch.before = old.before;
        }
        let watch = Arc::new(watch);
        open.watches.push(watch.clone());
        Ok(watch)
    })?;
    if event == 0 {
        watch.wait();
        for open in HANDLES.lock().open.values_mut() {
            open.watches.retain(|other| !Arc::ptr_eq(other, &watch));
        }
        return Ok(());
    }
    let argument = Arc::into_raw(watch);
    // SAFETY: el hilo recibe la referencia que se acaba de soltar.
    let thread = unsafe {
        let start = run as *const () as u64;
        CreateThread(ptr::null(), 0, start, argument as u64, 0, ptr::null_mut())
    };
    if thread == 0 {
        // SAFETY: el hilo no ha llegado a existir.
        drop(unsafe { Arc::from_raw(argument) });
        return Err(crate::error::NOT_ENOUGH_MEMORY);
    }
    drop(Handle(thread));
    Ok(())
}
