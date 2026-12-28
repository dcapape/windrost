//! Espacio de direcciones de un proceso: la mitad baja es suya y la alta, la del
//! núcleo.
//!
//! El núcleo nunca usa directamente un puntero de usuario: `read` y `write`
//! recorren las tablas de páginas, comprueban los permisos y copian por el mapa
//! directo. Un puntero malo da un error, no un fallo de página.
//!
//! Lo que un programa pide no ocupa memoria hasta que lo toca. Lo que lee de un ejecutable es
//! la misma memoria para todos los programas que lo usan, y al escribir en ella recibe una
//! copia.

use super::paging::{self, COPY, NO_EXECUTE, PRESENT, SHARED, USER, WRITE};
use super::{PAGE_SIZE, frames, phys_to_virt};
use crate::arch::processor;
use crate::job::Job;
use crate::pe::Placement;
use crate::section::{Body, Section};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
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

/// Páginas que tienen derecho a un marco propio, de todos los procesos.
static COMMITTED: AtomicU64 = AtomicU64::new(0);

/// Las páginas pedidas entre todos los procesos y cuántas se admiten. Pueden ser más que la
/// memoria que hay, porque casi ningún programa usa todo lo que pide. Si aun así se acaba, el
/// que toque una página nueva recibe una excepción.
pub fn commitment() -> (u64, u64) {
    (
        COMMITTED.load(Ordering::Relaxed),
        2 * frames::stats().1 as u64,
    )
}

/// Pide páginas que no son de ningún proceso, sino de quienes las compartan.
pub fn charge_shared(pages: u64) -> Result<(), Status> {
    let (committed, limit) = commitment();
    if committed.saturating_add(pages) > limit {
        return Err(Status::COMMITMENT_LIMIT);
    }
    COMMITTED.fetch_add(pages, Ordering::Relaxed);
    Ok(())
}

pub fn discharge_shared(pages: u64) {
    COMMITTED.fetch_sub(pages, Ordering::Relaxed);
}

pub struct AddressSpace {
    root: u64,
    /// Zonas reservadas, por su inicio.
    regions: BTreeMap<u64, Region>,
    // Cuentas de páginas. También cambian al leer, con `&self`.
    /// Con un marco propio.
    private: AtomicU64,
    /// Con el de una imagen, que pueden usar otros.
    shared: AtomicU64,
    /// Con derecho a uno propio, lo tengan ya o no.
    committed: AtomicU64,
    peak_used: AtomicU64,
    peak_committed: AtomicU64,
    /// Bytes de direcciones reservadas.
    reserved: u64,
    peak_reserved: u64,
    /// Los trabajos en los que está el proceso, que también llevan la cuenta, y su número.
    jobs: Vec<Arc<Job>>,
    process: u64,
}

/// Cuánto ocupa un proceso, en bytes.
#[derive(Clone, Copy, Default)]
pub struct Usage {
    /// Lo que está usando, con las partes de sus DLL que quizá usan otros.
    pub memory: u64,
    pub peak_memory: u64,
    /// De lo anterior, lo que es solo suyo.
    pub private: u64,
    /// Lo que ha pedido solo para él, aunque aún no lo use.
    pub committed: u64,
    pub peak_committed: u64,
    pub reserved: u64,
    pub peak_reserved: u64,
}

struct Region {
    size: u64,
    /// La que se pidió al reservarla, solo para informar de ella.
    protection: u32,
    kind: u32,
    /// En una pila, la dirección más baja a la que puede crecer.
    stack_limit: Option<u64>,
    /// La imagen de la que sale lo que contiene.
    image: Option<Arc<Placement>>,
    /// La memoria compartida que enseña.
    view: Option<View>,
}

/// Un trozo de una sección puesto en un proceso.
struct View {
    body: Arc<Body>,
    /// Por qué página de la sección empieza.
    first: u64,
    /// Lo que cambie el proceso es solo suyo.
    copies: bool,
    /// Si lo que cambie lo ven los demás.
    writes: bool,
    /// Si se le puede dar permiso para escribir.
    can_write: bool,
}

impl Drop for View {
    fn drop(&mut self) {
        if self.writes {
            self.body.remove_writer();
        }
    }
}

impl Region {
    /// Si lo que contiene es solo del proceso, y no de un archivo ni de una sección.
    fn is_private(&self) -> bool {
        self.image.is_none() && self.view.is_none()
    }
}

/// Qué ha pasado al tocar una página en la que la CPU no ha podido entrar.
pub enum Touch {
    /// Ya puede.
    Done,
    /// La pila ha llegado a su límite.
    Overflow,
    /// Tiene derecho, pero no hay memoria o no se puede leer el disco.
    Failed(Status),
    NotMine,
}

// Lo que da la CPU en un fallo de página.
const WRITING: u64 = 1 << 1;
const EXECUTING: u64 = 1 << 4;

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
        entry & (WRITE | COPY) != 0,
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
            private: AtomicU64::new(0),
            shared: AtomicU64::new(0),
            committed: AtomicU64::new(0),
            peak_used: AtomicU64::new(0),
            peak_committed: AtomicU64::new(0),
            reserved: 0,
            peak_reserved: 0,
            jobs: Vec::new(),
            process: 0,
        })
    }

    /// Lo que ha pedido el proceso cuenta desde ahora también en esos trabajos.
    pub fn join(&mut self, process: u64, jobs: &[Arc<Job>]) {
        self.process = process;
        let committed = self.committed.load(Ordering::Relaxed) * PAGE_SIZE;
        jobs.iter().for_each(|job| job.charge(committed, committed));
        self.jobs.extend_from_slice(jobs);
    }

    pub fn usage(&self) -> Usage {
        let bytes = |pages: &AtomicU64| pages.load(Ordering::Relaxed) * PAGE_SIZE;
        Usage {
            memory: bytes(&self.private) + bytes(&self.shared),
            peak_memory: bytes(&self.peak_used),
            private: bytes(&self.private),
            committed: bytes(&self.committed),
            peak_committed: bytes(&self.peak_committed),
            reserved: self.reserved,
            peak_reserved: self.peak_reserved,
        }
    }

    /// Cuenta páginas pedidas.
    fn charge(&self, pages: u64) {
        COMMITTED.fetch_add(pages, Ordering::Relaxed);
        let committed = self.committed.fetch_add(pages, Ordering::Relaxed) + pages;
        self.peak_committed.fetch_max(committed, Ordering::Relaxed);
        for job in &self.jobs {
            job.charge(pages * PAGE_SIZE, committed * PAGE_SIZE);
        }
    }

    fn discharge(&self, pages: u64) {
        COMMITTED.fetch_sub(pages, Ordering::Relaxed);
        self.committed.fetch_sub(pages, Ordering::Relaxed);
        self.jobs
            .iter()
            .for_each(|job| job.discharge(pages * PAGE_SIZE));
    }

    /// Mapea una página que no tenía marco, y la cuenta.
    fn add_page(&self, page: u64, frame: u64, flags: u64) -> Result<(), Status> {
        paging::map(self.root, page, frame, flags).map_err(|_| Status::NO_MEMORY)?;
        let kind = match flags & SHARED {
            0 => &self.private,
            _ => &self.shared,
        };
        kind.fetch_add(1, Ordering::Relaxed);
        let used = self.private.load(Ordering::Relaxed) + self.shared.load(Ordering::Relaxed);
        self.peak_used.fetch_max(used, Ordering::Relaxed);
        Ok(())
    }

    /// Mapea un marco nuevo, con una copia de otro si se indica.
    fn add_private(&self, page: u64, source: Option<u64>, flags: u64) -> Result<(), Status> {
        let frame = frames::allocate_spare().map_err(|_| Status::NO_MEMORY)?;
        if let Some(source) = source {
            copy_frame(source, frame);
        }
        self.add_page(page, frame, flags).inspect_err(|_| {
            // SAFETY: el marco no ha llegado a mapearse.
            unsafe { frames::free(frame) };
        })
    }

    /// Hace que una página se pueda usar ya, y la devuelve: si no tenía marco se lo da, y
    /// si va a cambiar y es de todos, hace una copia.
    fn settle(&self, page: u64, entry: u64, writing: bool) -> Result<u64, Status> {
        let flags = entry & (USER | WRITE | COPY | NO_EXECUTE);
        let own = match flags & COPY {
            0 => flags,
            _ => flags & !COPY | WRITE,
        };
        let found = self.region(page);
        let view = found.and_then(|(start, region)| {
            let view = region.view.as_ref()?;
            Some((view, view.first + (page - start) / PAGE_SIZE))
        });
        if entry & PRESENT != 0 {
            if !writing || entry & SHARED == 0 || entry & WRITE != 0 {
                return Ok(entry);
            }
            if let Some((view, index)) = view.filter(|(view, _)| !view.copies) {
                // Ahora se sabe que va a cambiar.
                let frame = view.body.frame(index, true)?;
                paging::replace(self.root, page, frame, own | SHARED);
                processor::forget(self.root, page..page + PAGE_SIZE);
                return paging::entry(self.root, page).ok_or(Status::ACCESS_VIOLATION);
            }
            let frame = frames::allocate_spare().map_err(|_| Status::NO_MEMORY)?;
            copy_frame(paging::address_of(entry), frame);
            paging::replace(self.root, page, frame, own);
            processor::forget(self.root, page..page + PAGE_SIZE);
            self.shared.fetch_sub(1, Ordering::Relaxed);
            self.private.fetch_add(1, Ordering::Relaxed);
            self.charge(1);
        } else if let Some((view, index)) = view {
            let frame = view.body.frame(index, writing && !view.copies)?;
            if writing && view.copies {
                self.add_private(page, Some(frame), own)?;
                self.charge(1);
            } else {
                // Mientras no se escriba, no se sabe si cambia.
                let flags = match own & WRITE {
                    0 => own,
                    _ if writing => own,
                    _ => own & !WRITE | COPY,
                };
                self.add_page(page, frame, flags | SHARED)?;
            }
        } else {
            let image = found.and_then(|(_, region)| region.image.as_ref());
            match image {
                Some(image) if !image.is_blank(page) => {
                    let frame = image.frame(page)?;
                    if writing {
                        self.add_private(page, Some(frame), own)?;
                        self.charge(1);
                    } else {
                        let copied = match own & WRITE {
                            0 => own,
                            _ => own & !WRITE | COPY,
                        };
                        self.add_page(page, frame, copied | SHARED)?;
                    }
                }
                _ => {
                    self.add_private(page, None, own)?;
                    if image.is_some() {
                        self.charge(1);
                    }
                }
            }
        }
        paging::entry(self.root, page).ok_or(Status::ACCESS_VIOLATION)
    }

    /// La reserva en la que está una dirección, y dónde empieza.
    fn region(&self, address: u64) -> Option<(u64, &Region)> {
        let (&start, region) = self.regions.range(..=address).next_back()?;
        (address < start + region.size).then_some((start, region))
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
            image: None,
            view: None,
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

    /// Llena una reserva con una imagen, que se irá leyendo según se use.
    pub fn attach(&mut self, base: u64, image: Arc<Placement>) -> Result<(), Status> {
        // Antes que nada, porque de ello depende qué páginas se cuentan.
        let region = self.regions.get_mut(&base);
        region.ok_or(Status::INVALID_PARAMETER)?.image = Some(image.clone());
        for (range, protection) in image.parts() {
            let flags = page_flags(protection)?;
            for page in each_page(&pages(range.start, range.end - range.start)?) {
                if paging::set_flags(self.root, page, flags).is_none() {
                    paging::promise(self.root, page, flags).map_err(|_| Status::NO_MEMORY)?;
                }
            }
        }
        Ok(())
    }

    /// Enseña un trozo de una sección. Devuelve dónde ha quedado y cuánto mide.
    pub fn attach_section(
        &mut self,
        base: Option<u64>,
        section: &Section,
        offset: u64,
        size: u64,
        protection: u32,
    ) -> Result<(u64, u64), Status> {
        if !offset.is_multiple_of(GRANULARITY) {
            return Err(Status::MAPPED_ALIGNMENT);
        }
        let limit = section.size.next_multiple_of(PAGE_SIZE);
        let left = limit.checked_sub(offset).filter(|&left| left > 0);
        let left = left.ok_or(Status::INVALID_VIEW_SIZE)?;
        let size = if size == 0 { left } else { size };
        if size > left {
            return Err(Status::INVALID_VIEW_SIZE);
        }
        if !section.allows(protection) {
            return Err(Status::SECTION_PROTECTION);
        }
        let flags = page_flags(protection)?;
        let copies = matches!(protection, memory::WRITE_COPY | memory::EXECUTE_WRITE_COPY);
        let (base, size) = self.reserve(base, size)?;
        let can_write = !copies && section.allows(memory::READ_WRITE);
        let writes = can_write && flags & WRITE != 0;
        if writes {
            section.body.add_writer();
        }
        let view = View {
            body: section.body.clone(),
            first: offset / PAGE_SIZE,
            copies,
            writes,
            can_write,
        };
        if let Some(region) = self.regions.get_mut(&base) {
            region.view = Some(view);
        }
        self.describe(base, memory::MAPPED, protection);
        for page in each_page(&(base..base + size)) {
            if paging::promise(self.root, page, flags).is_err() {
                self.release(base)?;
                return Err(Status::NO_MEMORY);
            }
        }
        Ok((base, size))
    }

    /// Si es un trozo de una sección, que solo se quita entero y a su manera.
    pub fn is_view(&self, address: u64) -> bool {
        self.region(address)
            .is_some_and(|(_, region)| region.view.is_some())
    }

    /// Lo que enseña, para guardarlo en su archivo.
    pub fn body_of(&self, address: u64) -> Option<Arc<Body>> {
        let view = self.region(address)?.1.view.as_ref()?;
        Some(view.body.clone())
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

    /// Atiende un fallo de página. `error` es el código que da la CPU.
    pub fn touch(&mut self, address: u64, error: u64) -> Touch {
        // Otro hilo del proceso puede haberlo arreglado entre el fallo y ahora.
        if self.allows(address, error) {
            return Touch::Done;
        }
        if address >= HIGHEST {
            return Touch::NotMine;
        }
        let page = address / PAGE_SIZE * PAGE_SIZE;
        let Some(entry) = paging::entry(self.root, page) else {
            return self.touch_stack(address);
        };
        let writing = error & WRITING != 0;
        if entry & USER == 0
            || writing && entry & (WRITE | COPY) == 0
            || error & EXECUTING != 0 && entry & NO_EXECUTE != 0
        {
            return Touch::NotMine;
        }
        match self.settle(page, entry, writing) {
            Ok(_) => Touch::Done,
            Err(error) => Touch::Failed(error),
        }
    }

    /// Da memoria a una página de pila que aún no la tenía.
    fn touch_stack(&mut self, address: u64) -> Touch {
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

    /// Si la memoria admite ahora mismo el acceso que ha fallado.
    fn allows(&self, address: u64, error: u64) -> bool {
        if address >= HIGHEST {
            return false;
        }
        paging::entry(self.root, address).is_some_and(|entry| {
            entry & PRESENT != 0
                && entry & USER != 0
                && (error & WRITING == 0 || entry & WRITE != 0)
                && (error & EXECUTING == 0 || entry & NO_EXECUTE == 0)
        })
    }

    fn grow(&self, address: u64) -> bool {
        let page = address / PAGE_SIZE * PAGE_SIZE;
        let is_stack = self
            .region(page)
            .and_then(|(_, region)| region.stack_limit)
            .is_some_and(|limit| page >= limit);
        let grown = is_stack
            && paging::entry(self.root, page).is_none()
            && self
                .add_private(page, None, USER | WRITE | NO_EXECUTE)
                .is_ok();
        if grown {
            self.charge(1);
        }
        grown
    }

    /// Describe las páginas iguales que hay a partir de una dirección.
    pub fn query(&self, address: u64) -> Result<MemoryBasicInformation, Status> {
        if address >= HIGHEST {
            return Err(Status::INVALID_PARAMETER);
        }
        let page = address / PAGE_SIZE * PAGE_SIZE;
        let Some((start, region)) = self.region(page) else {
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

    /// Da derecho a memoria llena de ceros a un rango reservado: la recibirá al usarla. Las
    /// páginas que ya lo tuvieran conservan su contenido. Devuelve el rango redondeado.
    pub fn commit(&mut self, base: u64, size: u64, protection: u32) -> Result<Range<u64>, Status> {
        let flags = page_flags(protection)?;
        let range = pages(base, size)?;
        self.check_reserved(&range)?;
        let wanted = ((range.end - range.start) / PAGE_SIZE) as usize;
        let (committed, limit) = commitment();
        if wanted + frames::KERNEL_RESERVE > frames::stats().0 || committed + wanted as u64 > limit
        {
            return Err(Status::NO_MEMORY);
        }
        let is_image = self.region(range.start).is_some_and(|r| !r.1.is_private());
        if !self.jobs.is_empty() && !is_image {
            let is_new = |page: &u64| paging::entry(self.root, *page).is_none();
            let new = each_page(&range).filter(is_new).count() as u64 * PAGE_SIZE;
            let own = self.committed.load(Ordering::Relaxed) * PAGE_SIZE;
            let allows = |job: &Arc<Job>| job.allows(self.process, own, new);
            if new > 0 && !self.jobs.iter().all(allows) {
                return Err(Status::COMMITMENT_LIMIT);
            }
        }
        let mut changed = false;
        for page in each_page(&range) {
            match paging::set_flags(self.root, page, flags) {
                Some(old) => changed |= protection_of(old) != protection,
                None => {
                    // La comprobación anterior deja margen también para las tablas.
                    paging::promise(self.root, page, flags).map_err(|_| Status::NO_MEMORY)?;
                    if !is_image {
                        self.charge(1);
                    }
                }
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
        self.private.fetch_sub(released.private, Ordering::Relaxed);
        self.shared.fetch_sub(released.shared, Ordering::Relaxed);
        let is_image = self.region(range.start).is_some_and(|r| !r.1.is_private());
        // De una imagen o de una sección solo cuentan las páginas que ha copiado.
        let lazy = if is_image { 0 } else { released.lazy };
        self.discharge(released.private + lazy);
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

    /// Libera todo, cuando ya no quedan hilos que lo usen.
    pub fn clear(&mut self) {
        let bases: Vec<u64> = self.regions.keys().copied().collect();
        for base in bases {
            let _ = self.release(base);
        }
    }

    /// Inicio de la reserva que contiene una dirección.
    pub fn region_of(&self, address: u64) -> Option<u64> {
        self.region(address).map(|(start, _)| start)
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
        if let Some((&start, region)) = self.regions.range_mut(..=range.start).next_back()
            && base < start + region.size
            && let Some(view) = &mut region.view
            && flags & WRITE != 0
            && !view.copies
            && !view.writes
        {
            if !view.can_write {
                return Err(Status::SECTION_PROTECTION);
            }
            view.body.add_writer();
            view.writes = true;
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
        writing: bool,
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
            // Lo que está pendiente de copiar también admite escrituras.
            let granted = match entry & COPY {
                0 => entry,
                _ => entry | WRITE,
            };
            if granted & required != required {
                return Err(Status::ACCESS_VIOLATION);
            }
            let entry = self.settle(current / PAGE_SIZE * PAGE_SIZE, entry, writing)?;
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
        self.access(address, buffer.len(), USER, false, |source, range| {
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
        self.access(address, data.len(), required, true, |target, range| {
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

fn copy_frame(from: u64, to: u64) {
    let (from, to) = (phys_to_virt::<u8>(from), phys_to_virt::<u8>(to));
    // SAFETY: son dos marcos distintos, y el segundo es nuevo.
    unsafe { to.copy_from_nonoverlapping(from, PAGE_SIZE as usize) };
}

/// Lee un entero de 1, 2, 4 u 8 bytes del proceso actual sin tomar su cerrojo, para
/// poder hacerlo con las interrupciones desactivadas. La página tiene que estar en uso.
pub fn peek(root: u64, address: u64, size: usize) -> Option<u64> {
    if !matches!(size, 1 | 2 | 4 | 8) || !address.is_multiple_of(size as u64) || address >= HIGHEST
    {
        return None;
    }
    const NEEDED: u64 = PRESENT | USER;
    let entry = paging::entry(root, address).filter(|entry| entry & NEEDED == NEEDED)?;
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
        self.discharge(self.committed.load(Ordering::Relaxed));
        // SAFETY: el proceso ha terminado y ninguna CPU usa ya estas tablas.
        unsafe { paging::free_root(self.root) };
    }
}
