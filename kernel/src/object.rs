//! Objetos a los que un proceso accede por un identificador (`HANDLE`).

use crate::fs::OpenFile;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;

pub const STANDARD_INPUT: u64 = 4;
pub const STANDARD_OUTPUT: u64 = 8;
pub const STANDARD_ERROR: u64 = 12;

#[derive(Clone)]
pub enum Object {
    Console,
    File(Arc<OpenFile>),
    /// Contenido de un ejecutable ya validado, listo para mapearlo.
    Image(Arc<Vec<u8>>),
}

/// Los identificadores son múltiplos de cuatro, como en NT.
pub struct HandleTable(Vec<Option<Object>>);

impl HandleTable {
    /// Tabla con la entrada, la salida y los errores en la consola.
    pub fn with_console() -> Self {
        Self([const { Some(Object::Console) }; 3].into())
    }

    pub fn insert(&mut self, object: Object) -> u64 {
        let index = match self.0.iter().position(Option::is_none) {
            Some(index) => index,
            None => {
                self.0.push(None);
                self.0.len() - 1
            }
        };
        self.0[index] = Some(object);
        (index as u64 + 1) * 4
    }

    fn slot(&mut self, handle: u64) -> Result<&mut Option<Object>, Status> {
        if handle == 0 || !handle.is_multiple_of(4) {
            return Err(Status::INVALID_HANDLE);
        }
        self.0
            .get_mut(handle as usize / 4 - 1)
            .ok_or(Status::INVALID_HANDLE)
    }

    pub fn get(&mut self, handle: u64) -> Result<Object, Status> {
        self.slot(handle)?.clone().ok_or(Status::INVALID_HANDLE)
    }

    /// Saca el objeto de la tabla; se cierra al soltarlo.
    pub fn remove(&mut self, handle: u64) -> Result<Object, Status> {
        self.slot(handle)?.take().ok_or(Status::INVALID_HANDLE)
    }

    pub fn close_all(&mut self) {
        self.0.clear();
    }
}
