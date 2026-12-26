//! Bus PCI, por los puertos de configuración clásicos.

use super::port::{inl, outl};
use crate::sync::SpinLock;

const ADDRESS: u16 = 0xCF8;
const DATA: u16 = 0xCFC;

const COMMAND: u8 = 0x04;
const COMMAND_PORTS: u32 = 1 << 0;
const COMMAND_MEMORY: u32 = 1 << 1;
const COMMAND_BUS_MASTER: u32 = 1 << 2;
const FIRST_BAR: u8 = 0x10;

/// Los dos puertos se usan siempre a la vez.
static PORTS: SpinLock<()> = SpinLock::new(());

/// Una función de un dispositivo.
#[derive(Clone, Copy)]
pub struct Device(u32);

impl Device {
    pub fn read(self, register: u8) -> u32 {
        let _lock = PORTS.lock();
        // SAFETY: leer la configuración no cambia el dispositivo.
        unsafe {
            outl(ADDRESS, self.0 | register as u32);
            inl(DATA)
        }
    }

    fn write(self, register: u8, value: u32) {
        let _lock = PORTS.lock();
        // SAFETY: solo lo usan `enable` y `enable_ports`.
        unsafe {
            outl(ADDRESS, self.0 | register as u32);
            outl(DATA, value);
        }
    }

    /// Fabricante y modelo.
    pub fn id(self) -> (u16, u16) {
        let id = self.read(0);
        (id as u16, (id >> 16) as u16)
    }

    /// Clase y subclase, y la interfaz de programación.
    pub fn class(self) -> (u16, u8) {
        let class = self.read(0x08);
        ((class >> 16) as u16, (class >> 8) as u8)
    }

    /// Primer puerto de una de sus zonas, si es de puertos.
    pub fn ports(self, bar: u8) -> Option<u16> {
        let value = self.read(FIRST_BAR + bar * 4);
        let port = (value & 0xFFFC) as u16;
        (value & 1 != 0 && port != 0).then_some(port)
    }

    /// Dirección física de los registros, si la primera zona es de memoria.
    pub fn memory(self) -> Option<u64> {
        let low = self.read(FIRST_BAR);
        if low & 1 != 0 {
            return None;
        }
        let high = match low >> 1 & 3 {
            2 => self.read(FIRST_BAR + 4),
            _ => 0,
        };
        let address = (high as u64) << 32 | (low & !0xF) as u64;
        (address != 0).then_some(address)
    }

    /// Deja que responda en memoria y que lea y escriba la RAM por su cuenta.
    pub fn enable(self) {
        self.allow(COMMAND_MEMORY | COMMAND_BUS_MASTER);
    }

    /// Como `enable`, para los que responden en puertos.
    pub fn enable_ports(self) {
        self.allow(COMMAND_PORTS | COMMAND_BUS_MASTER);
    }

    fn allow(self, what: u32) {
        // La mitad alta es el estado: al escribir unos se borran avisos.
        let command = self.read(COMMAND) & 0xFFFF;
        self.write(COMMAND, command | what);
    }
}

/// Todas las funciones presentes en el bus.
pub fn devices() -> impl Iterator<Item = Device> {
    const HEADER_TYPE: u8 = 0x0C;
    const MULTIPLE_FUNCTIONS: u32 = 1 << 23;
    let present = |device: &Device| device.id().0 != 0xFFFF;
    (0..256u32 * 32)
        .map(|index| Device(1 << 31 | index << 11))
        .filter(present)
        .flat_map(move |device| {
            let multiple = device.read(HEADER_TYPE) & MULTIPLE_FUNCTIONS != 0;
            let count = if multiple { 8 } else { 1 };
            (0..count)
                .map(move |function| Device(device.0 | function << 8))
                .filter(present)
        })
}
