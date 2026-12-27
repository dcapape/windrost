//! Espacio de direcciones de un proceso: la mitad baja es suya y la alta, la del
//! núcleo.
//!
//! El núcleo nunca usa directamente un puntero de usuario: `read` y `write`
//! recorren las tablas de páginas, comprueban los permisos y copian por el mapa
//! directo. Un puntero malo da un error, no un fallo de página.

use super::paging::{self, NO_EXECUTE, USER, WRITE};
use super::{PAGE_SIZE, frames, phys_to_virt};
use crate::arch::processor;
use alloc::collections::BTreeMap;
use comun::nt::{MemoryBasicInformation, Status, memory};
use core::mem::{MaybeUninit, size_of};
use core::ops::Range;
use core::slice;
use core::sync::atomic::{AtomicU64, Ordering};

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
    /// Zonas reservadas, por su inicio.
    regions: BTreeMap<u64, Region>,
    /// Páginas con memoria. También crecen al leer una pila, con `&self`.
    pages: AtomicU64,
    peak_pages: AtomicU64,
    /// Bytes de direcciones reservadas.
    reserved: u64,
    peak_reserved: u64,
}

/// Cuánto ocupa un proceso, en bytes.
#[derive(Clone, Copy, Default)]
pub struct Usage {
    pub memory: u64,
    pub peak_memory: u64,
    pub reserved: u64,
    pub peak_reserved: u64,
}

#[derive(Clone, Copy)]
struct Region {
    size: u64,
    /// La que se pidió al reservarla, solo para informar de ella.
    protection: u32,
    kind: u32,
    /// En una pila, la dirección más baja a la que puede crecer.
    stack_limit: Option<u64>,
}

/// Qué ha pasado al tocar una página sin memoria.
pub enum Touch {
    /// Era de una pila: ya la tiene.
    Done,
    /// La pila ha llegado a su límite.
    Overflow,
    NotMine,
}

/// Parte de la pila que se aparta para poder atender su propio desbordamiento.
const STACK_RESERVE: u64 = 0x8000;
const STACK_SIZES: core::ops::RangeInclusive<u64> = 0x2_0000..=0x400_0000;

fn page_flags(protection: u32) -> Result<u64, Status> {
    Ok(match protection {
        // Presente, pero no para el modo usuario.
        memory::NO_ACCESS => NO_EXECUTE,
        memory::READ_ONLY => USER | NO_EXECUTE,
        memory::READ_WRITE | memory::WRITE_COPY => USER | WRITE | NO_EXECUTE,
        memory::EXECUTE | memory::EXECUTE_READ => USER,
        memory::EXECUTE_READ_WRITE | memory::EXECUTE_WRITE_COPY => USER | WRITE,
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
            pages: AtomicU64::new(0),
            peak_pages: AtomicU64::new(0),
            reserved: 0,
            peak_reserved: 0,
        })
    }

    pub fn usage(&self) -> Usage {
        Usage {
            memory: self.pages.load(Ordering::Relaxed) * PAGE_SIZE,
            peak_memory: self.peak_pages.load(Ordering::Relaxed) * PAGE_SIZE,
            reserved: self.reserved,
            peak_reserved: self.peak_reserved,
        }
    }

    /// Da memoria a una página que no la tenía, y la cuenta.
    fn add_page(&self, page: u64, flags: u64) -> Result<(), Status> {
        paging::map_new(self.root, page, flags).map_err(|_| Status::NO_MEMORY)?;
        let pages = self.pages.fetch_add(1, Ordering::Relaxed) + 1;
        self.peak_pages.fetch_max(pages, Ordering::Relaxed);
        Ok(())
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
                if before.is_some_and(|(&other, region)| other + region.size > start) {
                    return Err(Status::CONFLICTING_ADDRESSES);
                }
                (start, end)
            }
            None => {
                let size = size.next_multiple_of(PAGE_SIZE);
                let mut start = LOWEST;
                for (&other, region) in &self.regions {
                    if start + size <= other {
                        break;
                    }
                    start = (other + region.size).next_multiple_of(GRANULARITY);
                }
                if start + size > HIGHEST {
                    return Err(Status::NO_MEMORY);
                }
                (start, start + size)
            }
        };
        let region = Region {
            size: end - start,
            protection: memory::READ_WRITE,
            kind: memory::PRIVATE,
            stack_limit: None,
        };
        self.regions.insert(start, region);
        self.reserved += end - start;
        self.peak_reserved = self.peak_reserved.max(self.reserved);
        Ok((start, end - start))
    }

    /// Anota qué es una reserva, para `query`.
    pub fn describe(&mut self, base: u64, kind: u32, protection: u32) {
        if let Some(region) = self.regions.get_mut(&base) {
            (region.kind, region.protection) = (kind, protection);
        }
    }

    /// Reserva una pila, que recibe memoria según se usa. Devuelve su inicio y su
    /// cima.
    pub fn reserve_stack(&mut self, size: u64) -> Result<(u64, u64), Status> {
        let size = size
            .clamp(*STACK_SIZES.start(), *STACK_SIZES.end())
            .next_multiple_of(GRANULARITY);
        let (base, size) = self.reserve(None, size)?;
        if let Some(region) = self.regions.get_mut(&base) {
            region.stack_limit = Some(base + STACK_RESERVE);
        }
        // La primera página se usa siempre.
        self.commit(base + size - PAGE_SIZE, PAGE_SIZE, memory::READ_WRITE)
            .inspect_err(|_| {
                let _ = self.release(base);
            })?;
        Ok((base, base + size))
    }

    /// Da memoria a una página de pila que aún no la tenía.
    pub fn touch(&mut self, address: u64) -> Touch {
        let Some((&base, region)) = self.regions.range_mut(..=address).next_back() else {
            return Touch::NotMine;
        };
        match &mut region.stack_limit {
            Some(limit) if address < base + region.size => {
                if address < *limit {
                    // Queda sitio para atender la excepción, pero solo una vez.
                    let last = base + PAGE_SIZE;
                    if *limit == last {
                        return Touch::NotMine;
                    }
                    *limit = last;
                    return Touch::Overflow;
                }
            }
            _ => return Touch::NotMine,
        }
        if self.grow(address) {
            Touch::Done
        } else {
            Touch::NotMine
        }
    }

    /// Si la memoria admite ahora mismo el acceso que ha fallado. `error` es el código que
    /// da la CPU en un fallo de página.
    pub fn allows(&self, address: u64, error: u64) -> bool {
        const WRITING: u64 = 1 << 1;
        const EXECUTING: u64 = 1 << 4;
        if address >= HIGHEST {
            return false;
        }
        paging::entry(self.root, address).is_some_and(|entry| {
            entry & USER != 0
                && (error & WRITING == 0 || entry & WRITE != 0)
                && (error & EXECUTING == 0 || entry & NO_EXECUTE == 0)
        })
    }

    fn grow(&self, address: u64) -> bool {
        let page = address / PAGE_SIZE * PAGE_SIZE;
        let region = self.regions.range(..=page).next_back();
        let is_stack = region.is_some_and(|(&base, region)| {
            page < base + region.size && region.stack_limit.is_some_and(|limit| page >= limit)
        });
        is_stack
            && paging::entry(self.root, page).is_none()
            && frames::stats().0 > KERNEL_RESERVE
            && self.add_page(page, USER | WRITE | NO_EXECUTE).is_ok()
    }

    /// Describe las páginas iguales que hay a partir de una dirección.
    pub fn query(&self, address: u64) -> Result<MemoryBasicInformation, Status> {
        if address >= HIGHEST {
            return Err(Status::INVALID_PARAMETER);
        }
        let page = address / PAGE_SIZE * PAGE_SIZE;
        let region = self.regions.range(..=page).next_back();
        let Some((&start, region)) = region.filter(|(start, r)| page < **start + r.size) else {
            let next = self.regions.range(page..).next();
            return Ok(MemoryBasicInformation {
                base: page,
                size: next.map_or(HIGHEST, |(&start, _)| start) - page,
                state: memory::FREE,
                protection: memory::NO_ACCESS,
                ..Default::default()
            });
        };
        let state_of = |page| match paging::entry(self.root, page) {
            Some(entry) => (memory::COMMIT, protection_of(entry)),
            None => (memory::RESERVE, 0),
        };
        let (state, protection) = state_of(page);
        let end = start + region.size;
        let mut last = page + PAGE_SIZE;
        while last < end && state_of(last) == (state, protection) {
            // Lo que no tiene ni tablas se salta de una vez.
            let step = match state {
                memory::RESERVE => paging::granularity(self.root, last),
                _ => PAGE_SIZE,
            };
            last = (last / step + 1) * step;
        }
        Ok(MemoryBasicInformation {
            base: page,
            allocation_base: start,
            allocation_protection: region.protection,
            size: last.min(end) - page,
            state,
            protection,
            kind: region.kind,
            ..Default::default()
        })
    }

    /// ¿Está el rango entero dentro de una sola reserva?
    fn check_reserved(&self, range: &Range<u64>) -> Result<(), Status> {
        let region = self.regions.range(..=range.start).next_back();
        match region {
            Some((&start, region)) if range.end <= start + region.size => Ok(()),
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
        let mut changed = false;
        for page in each_page(&range) {
            match paging::set_flags(self.root, page, flags) {
                Some(old) => changed |= protection_of(old) != protection,
                // La comprobación anterior deja margen también para las tablas.
                None => self.add_page(page, flags)?,
            }
        }
        if changed {
            processor::forget(self.root, range.clone());
        }
        Ok(range)
    }

    pub fn decommit(&mut self, base: u64, size: u64) -> Result<Range<u64>, Status> {
        let range = pages(base, size)?;
        self.check_reserved(&range)?;
        // SAFETY: son páginas del proceso, y solo él podía estar usándolas.
        let released = unsafe { paging::release(self.root, range.clone()) };
        self.pages.fetch_sub(released, Ordering::Relaxed);
        Ok(range)
    }

    /// Libera una reserva entera, con su memoria.
    pub fn release(&mut self, base: u64) -> Result<Range<u64>, Status> {
        let region = self.regions.get(&base).ok_or(Status::INVALID_PARAMETER)?;
        let size = region.size;
        let range = self.decommit(base, size)?;
        self.regions.remove(&base);
        self.reserved -= size;
        Ok(range)
    }

    /// Inicio de la reserva que contiene una dirección.
    pub fn region_of(&self, address: u64) -> Option<u64> {
        let (&start, region) = self.regions.range(..=address).next_back()?;
        (address < start + region.size).then_some(start)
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
        processor::forget(self.root, range.clone());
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
            let entry = paging::entry(self.root, current)
                .or_else(|| {
                    // Puede ser una parte de la pila que aún no se ha usado.
                    self.grow(current)
                        .then(|| paging::entry(self.root, current))?
                })
                .ok_or(Status::ACCESS_VIOLATION)?;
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

/// Lee un entero de 1, 2, 4 u 8 bytes del proceso actual sin tomar su cerrojo, para
/// poder hacerlo con las interrupciones desactivadas.
pub fn peek(root: u64, address: u64, size: usize) -> Option<u64> {
    if !matches!(size, 1 | 2 | 4 | 8) || !address.is_multiple_of(size as u64) || address >= HIGHEST
    {
        return None;
    }
    let entry = paging::entry(root, address).filter(|entry| entry & USER != 0)?;
    let source: *const u8 = phys_to_virt(paging::address_of(entry) + address % PAGE_SIZE);
    let mut bytes = [0; 8];
    // SAFETY: es memoria de una página presente, y el valor alineado cabe en ella.
    unsafe { source.copy_to_nonoverlapping(bytes.as_mut_ptr(), size) };
    Some(u64::from_le_bytes(bytes))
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
