//! Espacio de direcciones de un proceso: la mitad baja es suya y la alta, la del
//! núcleo.
//!
//! El núcleo nunca usa directamente un puntero de usuario: `read` y `write`
//! recorren las tablas de páginas, comprueban los permisos y copian por el mapa
//! directo. Un puntero malo da un error, no un fallo de página.

use super::paging::{self, NO_EXECUTE, USER, WRITE};
use super::{PAGE_SIZE, frames, phys_to_virt};
use alloc::collections::BTreeMap;
use comun::nt::{Status, memory};
use core::mem::{MaybeUninit, size_of};
use core::ops::Range;
use core::slice;

/// Las reservas empiezan en múltiplos de 64 KiB, como en Windows.
pub const GRANULARITY: u64 = 0x1_0000;
const LOWEST: u64 = 0x1_0000;
/// Se dejan sin usar los últimos 64 KiB: así una instrucción `syscall` nunca
/// puede volver a una dirección no canónica.
pub const HIGHEST: u64 = 0x0000_7FFF_FFFF_0000;
/// Marcos que no se dan a los procesos, para que el núcleo no se quede sin nada.
const KERNEL_RESERVE: usize = 1024;

pub struct AddressSpace {
    root: u64,
    /// Zonas reservadas: inicio y tamaño.
    regions: BTreeMap<u64, u64>,
}

fn page_flags(protection: u32) -> Result<u64, Status> {
    Ok(match protection {
        // Presente, pero no para el modo usuario.
        memory::NO_ACCESS => NO_EXECUTE,
        memory::READ_ONLY => USER | NO_EXECUTE,
        memory::READ_WRITE => USER | WRITE | NO_EXECUTE,
        memory::EXECUTE | memory::EXECUTE_READ => USER,
        memory::EXECUTE_READ_WRITE => USER | WRITE,
        _ => return Err(Status::INVALID_PAGE_PROTECTION),
    })
}

fn protection_of(entry: u64) -> u32 {
    match (
        entry & USER != 0,
        entry & WRITE != 0,
        entry & NO_EXECUTE == 0,
    ) {
        (false, ..) => memory::NO_ACCESS,
        (_, false, false) => memory::READ_ONLY,
        (_, true, false) => memory::READ_WRITE,
        (_, false, true) => memory::EXECUTE_READ,
        (_, true, true) => memory::EXECUTE_READ_WRITE,
    }
}

/// Páginas completas que toca un rango.
fn pages(base: u64, size: u64) -> Result<Range<u64>, Status> {
    let end = base.checked_add(size).ok_or(Status::INVALID_PARAMETER)?;
    if size == 0 || end > HIGHEST {
        return Err(Status::INVALID_PARAMETER);
    }
    Ok(base / PAGE_SIZE * PAGE_SIZE..end.next_multiple_of(PAGE_SIZE))
}

fn each_page(range: &Range<u64>) -> impl Iterator<Item = u64> + use<> {
    range.clone().step_by(PAGE_SIZE as usize)
}

impl AddressSpace {
    pub fn new() -> Result<Self, Status> {
        Ok(Self {
            root: paging::new_root().map_err(|_| Status::NO_MEMORY)?,
            regions: BTreeMap::new(),
        })
    }

    pub fn root(&self) -> u64 {
        self.root
    }

    /// Aparta direcciones sin darles memoria. Devuelve el inicio y el tamaño.
    pub fn reserve(&mut self, base: Option<u64>, size: u64) -> Result<(u64, u64), Status> {
        if size == 0 || size > HIGHEST {
            return Err(Status::INVALID_PARAMETER);
        }
        let (start, end) = match base {
            Some(base) => {
                let start = base / GRANULARITY * GRANULARITY;
                let end = pages(base, size)?.end;
                if start < LOWEST {
                    return Err(Status::INVALID_PARAMETER);
                }
                let before = self.regions.range(..end).next_back();
                if before.is_some_and(|(&other, &length)| other + length > start) {
                    return Err(Status::CONFLICTING_ADDRESSES);
                }
                (start, end)
            }
            None => {
                let size = size.next_multiple_of(PAGE_SIZE);
                let mut start = LOWEST;
                for (&other, &length) in &self.regions {
                    if start + size <= other {
                        break;
                    }
                    start = (other + length).next_multiple_of(GRANULARITY);
                }
                if start + size > HIGHEST {
                    return Err(Status::NO_MEMORY);
                }
                (start, start + size)
            }
        };
        self.regions.insert(start, end - start);
        Ok((start, end - start))
    }

    /// ¿Está el rango entero dentro de una sola reserva?
    fn check_reserved(&self, range: &Range<u64>) -> Result<(), Status> {
        let region = self.regions.range(..=range.start).next_back();
        match region {
            Some((&start, &size)) if range.end <= start + size => Ok(()),
            _ => Err(Status::CONFLICTING_ADDRESSES),
        }
    }

    /// Da memoria llena de ceros a un rango reservado. Las páginas que ya la
    /// tuvieran conservan su contenido. Devuelve el rango redondeado.
    pub fn commit(&mut self, base: u64, size: u64, protection: u32) -> Result<Range<u64>, Status> {
        let flags = page_flags(protection)?;
        let range = pages(base, size)?;
        self.check_reserved(&range)?;
        let wanted = ((range.end - range.start) / PAGE_SIZE) as usize;
        if wanted + KERNEL_RESERVE > frames::stats().0 {
            return Err(Status::NO_MEMORY);
        }
        for page in each_page(&range) {
            if paging::set_flags(self.root, page, flags).is_none() {
                // La comprobación anterior deja margen también para las tablas.
                paging::map_new(self.root, page, flags).map_err(|_| Status::NO_MEMORY)?;
            }
        }
        Ok(range)
    }

    pub fn decommit(&mut self, base: u64, size: u64) -> Result<Range<u64>, Status> {
        let range = pages(base, size)?;
        self.check_reserved(&range)?;
        let mut page = range.start;
        while page < range.end {
            // SAFETY: son páginas del proceso, y solo él podía estar usándolas.
            unsafe {
                if let Some(frame) = paging::unmap(self.root, page) {
                    frames::free(frame);
                }
            }
            // Salta de una vez lo que no tenga ni tablas: puede ser enorme.
            let step = paging::granularity(self.root, page);
            page = (page / step + 1) * step;
        }
        Ok(range)
    }

    /// Libera una reserva entera, con su memoria.
    pub fn release(&mut self, base: u64) -> Result<Range<u64>, Status> {
        let size = *self.regions.get(&base).ok_or(Status::INVALID_PARAMETER)?;
        let range = self.decommit(base, size)?;
        self.regions.remove(&base);
        Ok(range)
    }

    /// Inicio de la reserva que contiene una dirección.
    pub fn region_of(&self, address: u64) -> Option<u64> {
        let (&start, &size) = self.regions.range(..=address).next_back()?;
        (address < start + size).then_some(start)
    }

    /// Cambia la protección y devuelve la que tenía la primera página.
    pub fn protect(
        &mut self,
        base: u64,
        size: u64,
        protection: u32,
    ) -> Result<(Range<u64>, u32), Status> {
        let flags = page_flags(protection)?;
        let range = pages(base, size)?;
        if each_page(&range).any(|page| paging::entry(self.root, page).is_none()) {
            return Err(Status::NOT_COMMITTED);
        }
        let mut old = None;
        for page in each_page(&range) {
            old = old.or(paging::set_flags(self.root, page, flags));
        }
        Ok((range, protection_of(old.unwrap_or_default())))
    }

    /// Recorre el rango página a página, con su puntero por el mapa directo.
    fn access(
        &self,
        address: u64,
        length: usize,
        required: u64,
        mut copy: impl FnMut(*mut u8, Range<usize>),
    ) -> Result<(), Status> {
        let end = address.checked_add(length as u64);
        if end.is_none_or(|end| end > HIGHEST) {
            return Err(Status::ACCESS_VIOLATION);
        }
        let mut done = 0;
        while done < length {
            let current = address + done as u64;
            let entry = paging::entry(self.root, current).ok_or(Status::ACCESS_VIOLATION)?;
            if entry & required != required {
                return Err(Status::ACCESS_VIOLATION);
            }
            let offset = current % PAGE_SIZE;
            let count = (length - done).min((PAGE_SIZE - offset) as usize);
            let pointer = phys_to_virt(paging::address_of(entry) + offset);
            copy(pointer, done..done + count);
            done += count;
        }
        Ok(())
    }

    /// Copia de la memoria del proceso, si él mismo podría leerla.
    pub fn read(&self, address: u64, buffer: &mut [u8]) -> Result<(), Status> {
        self.access(address, buffer.len(), USER, |source, range| {
            let target = &mut buffer[range];
            // SAFETY: `access` da `target.len()` bytes de una página del proceso.
            unsafe { source.copy_to_nonoverlapping(target.as_mut_ptr(), target.len()) };
        })
    }

    /// Copia a la memoria del proceso, si él mismo podría escribirla.
    pub fn write(&self, address: u64, data: &[u8]) -> Result<(), Status> {
        self.store(address, data, USER | WRITE)
    }

    /// Como `write`, pero sin mirar la protección: para preparar el proceso.
    pub fn initialize(&self, address: u64, data: &[u8]) -> Result<(), Status> {
        self.store(address, data, 0)
    }

    fn store(&self, address: u64, data: &[u8], required: u64) -> Result<(), Status> {
        self.access(address, data.len(), required, |target, range| {
            let source = &data[range];
            // SAFETY: `access` da `source.len()` bytes de una página del proceso.
            unsafe { target.copy_from_nonoverlapping(source.as_ptr(), source.len()) };
        })
    }

    /// Lee una estructura.
    ///
    /// # Safety
    /// Cualquier combinación de bytes debe ser un `T` válido.
    pub unsafe fn read_value<T: Copy>(&self, address: u64) -> Result<T, Status> {
        let mut value = MaybeUninit::<T>::zeroed();
        // SAFETY: está inicializado a ceros y tiene ese tamaño.
        let bytes = unsafe { slice::from_raw_parts_mut(value.as_mut_ptr().cast(), size_of::<T>()) };
        self.read(address, bytes)?;
        // SAFETY: lo garantiza quien llama.
        Ok(unsafe { value.assume_init() })
    }

    /// Escribe una estructura, que no debe tener relleno sin inicializar.
    pub fn write_value<T: Copy>(&self, address: u64, value: &T) -> Result<(), Status> {
        self.write(address, bytes_of(value))
    }
}

/// Los bytes de una estructura `repr(C)` sin relleno entre campos.
pub fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: es memoria inicializada que vive lo mismo que `value`.
    unsafe { slice::from_raw_parts((&raw const *value).cast(), size_of::<T>()) }
}

impl Drop for AddressSpace {
    fn drop(&mut self) {
        // SAFETY: el proceso ha terminado y ninguna CPU usa ya estas tablas.
        unsafe { paging::free_root(self.root) };
    }
}
