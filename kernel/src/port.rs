//! Puertos de finalización: una cola en la que se avisa de las operaciones que
//! terminan, y de la que varios hilos pueden ir sacando avisos.

use crate::process::UserThread;
use crate::scheduler;
use crate::sync::Mutex;
use crate::wait::{self, Waitable};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{CompletionPacket, Status};
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

pub struct Port {
    packets: Mutex<VecDeque<CompletionPacket>>,
    /// Cuántos hay, para mirarlo sin tomar el cerrojo.
    count: AtomicUsize,
}

impl Port {
    pub fn new() -> Self {
        Self {
            packets: Mutex::new(VecDeque::new()),
            count: AtomicUsize::new(0),
        }
    }

    pub fn key(&self) -> usize {
        &raw const self.count as usize
    }

    pub fn is_ready(&self) -> bool {
        self.count.load(Relaxed) > 0
    }

    pub fn post(&self, packet: CompletionPacket) {
        let mut packets = self.packets.lock();
        packets.push_back(packet);
        self.count.store(packets.len(), Relaxed);
        drop(packets);
        scheduler::wake(self.key());
    }

    /// Espera a que haya algún aviso y saca hasta `maximum`. Si la espera termina
    /// por otra cosa, devuelve por cuál.
    pub fn take(
        self: &Arc<Self>,
        thread: &Arc<UserThread>,
        maximum: usize,
        alertable: bool,
        until: Option<u64>,
    ) -> Result<Vec<CompletionPacket>, Status> {
        loop {
            let ready = [Waitable::Port(self.clone())];
            let status = wait::wait(thread, &ready, false, alertable, until);
            if status != Status::SUCCESS {
                return Err(status);
            }
            let mut packets = self.packets.lock();
            // Otro hilo ha podido adelantarse.
            if !packets.is_empty() {
                let count = maximum.min(packets.len());
                let taken = packets.drain(..count).collect();
                self.count.store(packets.len(), Relaxed);
                return Ok(taken);
            }
        }
    }
}

/// Un puerto y la clave con la que avisa un archivo.
type Target = (Arc<Port>, u64);

/// El puerto de un archivo o de un extremo de una canalización, si tiene.
pub struct Link {
    target: Mutex<Option<Target>>,
    /// No avisar de lo que termina antes de volver de la llamada.
    skips: AtomicBool,
}

impl Link {
    pub fn new() -> Self {
        Self {
            target: Mutex::new(None),
            skips: AtomicBool::new(false),
        }
    }

    /// Solo se puede hacer una vez.
    pub fn bind(&self, port: Arc<Port>, key: u64) -> Result<(), Status> {
        let mut target = self.target.lock();
        if target.is_some() {
            return Err(Status::INVALID_PARAMETER);
        }
        *target = Some((port, key));
        Ok(())
    }

    pub fn target(&self) -> Option<Target> {
        self.target.lock().clone()
    }

    /// Una vez activado no se puede quitar.
    pub fn skip(&self) {
        self.skips.store(true, Relaxed);
    }

    pub fn skips(&self) -> bool {
        self.skips.load(Relaxed)
    }
}
