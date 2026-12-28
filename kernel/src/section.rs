//! Memoria que comparten varios procesos (`NtCreateSection`): suelta, o el contenido de un
//! archivo. Las páginas se reservan o se leen la primera vez que alguien las toca, y las de un
//! archivo se escriben en él al quitar cada vista.

use crate::fs::OpenFile;
use crate::memory::{PAGE_SIZE, frames, phys_to_virt, user};
use crate::sync::Mutex;
use alloc::collections::BTreeMap;
use alloc::collections::btree_map::Entry;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Status, memory};
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

type Result<T = ()> = core::result::Result<T, Status>;

/// Cuántas páginas de un archivo se leen de una vez.
const CLUSTER: u64 = 16;
/// Cuántas se escriben juntas.
const TOGETHER: usize = 16;

/// Cuántos archivos hay así. Sin ninguno, leer y escribir no tiene que mirar nada.
static MAPPED_FILES: AtomicUsize = AtomicUsize::new(0);

struct Page {
    frame: u64,
    /// Alguien ha podido cambiarla después de guardarla.
    changed: bool,
}

/// Lo que se comparte. De un archivo solo hay uno, aunque lo pidan varios procesos.
pub struct Body {
    file: Option<Arc<OpenFile>>,
    /// Con permiso para escribir en el archivo, si alguien lo ha dado.
    writer: Mutex<Option<Arc<OpenFile>>>,
    /// Las que alguien ha tocado, por su número.
    pages: Mutex<BTreeMap<u64, Page>>,
    /// Las vistas con las que se puede cambiar.
    writers: AtomicUsize,
    /// Páginas pedidas al sistema al crearlo.
    charged: AtomicU64,
}

/// Una sección, que es lo que tiene identificador y nombre.
pub struct Section {
    pub body: Arc<Body>,
    pub size: u64,
    /// Lo máximo que se puede hacer con ella.
    protection: u32,
}

fn writes(protection: u32) -> bool {
    matches!(protection, memory::READ_WRITE | memory::EXECUTE_READ_WRITE)
}

impl Section {
    pub fn new(file: Option<Arc<OpenFile>>, size: u64, protection: u32, kind: u32) -> Result<Self> {
        let (body, size) = match file {
            Some(file) => Self::of_file(&file, size, writes(protection))?,
            None if size == 0 => return Err(Status::INVALID_PARAMETER),
            None => {
                let pages = match kind & memory::SEC_RESERVE {
                    0 => size.div_ceil(PAGE_SIZE),
                    _ => 0,
                };
                user::charge_shared(pages)?;
                let size = size
                    .checked_next_multiple_of(PAGE_SIZE)
                    .ok_or(Status::SECTION_TOO_BIG)?;
                (Arc::new(Body::new(None, pages)), size)
            }
        };
        Ok(Self {
            body,
            size,
            protection,
        })
    }

    fn of_file(file: &OpenFile, wanted: u64, changes: bool) -> Result<(Arc<Body>, u64)> {
        if changes && !file.can_write() || !file.can_read() {
            return Err(Status::ACCESS_DENIED);
        }
        let current = file.entry()?.size as u64;
        let size = if wanted == 0 { current } else { wanted };
        if size == 0 {
            return Err(Status::MAPPED_FILE_SIZE_ZERO);
        }
        if size > current {
            // Pedir más que el archivo lo alarga.
            match changes {
                true => file.set_size(size)?,
                false => return Err(Status::SECTION_TOO_BIG),
            }
        }
        let file = Arc::new(file.for_section()?);
        let body = file.body(|| Arc::new(Body::new(Some(file.clone()), 0)))?;
        if changes {
            let old = body.writer.lock().replace(file);
            // Cerrar el archivo pide otros cerrojos.
            drop(old);
        }
        Ok((body, size))
    }

    /// Si se puede ver con esos permisos.
    pub fn allows(&self, protection: u32) -> bool {
        !writes(protection) || writes(self.protection)
    }
}

impl Body {
    fn new(file: Option<Arc<OpenFile>>, charged: u64) -> Self {
        if file.is_some() {
            MAPPED_FILES.fetch_add(1, Ordering::Relaxed);
        }
        Self {
            file,
            writer: Mutex::new(None),
            pages: Mutex::new(BTreeMap::new()),
            writers: AtomicUsize::new(0),
            charged: AtomicU64::new(charged),
        }
    }

    /// El marco de una página, que es de todos. Con `changing`, se va a escribir en él.
    pub fn frame(&self, index: u64, changing: bool) -> Result<u64> {
        let mut pages = self.pages.lock();
        if let Some(file) = &self.file
            && !pages.contains_key(&index)
        {
            load(file, index, &mut pages)?;
        }
        let page = match pages.entry(index) {
            Entry::Occupied(page) => page.into_mut(),
            Entry::Vacant(place) => {
                let frame = frames::allocate_spare().map_err(|_| Status::NO_MEMORY)?;
                let changed = false;
                place.insert(Page { frame, changed })
            }
        };
        page.changed |= changing;
        Ok(page.frame)
    }

    pub fn add_writer(&self) {
        self.writers.fetch_add(1, Ordering::Relaxed);
    }

    /// Se ha quitado una vista con la que se podía cambiar, y ya no la recuerda ningún
    /// procesador: lo cambiado va al archivo.
    pub fn remove_writer(&self) {
        self.writers.fetch_sub(1, Ordering::Relaxed);
        // Si el disco falla no hay a quién decírselo: tampoco lo dice Windows.
        let _ = self.flush();
    }

    /// Escribe lo cambiado en el archivo. Mientras quede quien pueda seguir cambiándolo, esas
    /// páginas se volverán a escribir la próxima vez.
    pub fn flush(&self) -> Result {
        let Some(writer) = self.writer.lock().clone() else {
            return Ok(());
        };
        let mut pages = self.pages.lock();
        // Quien quiera cambiar una página pasa antes por ese cerrojo.
        let is_last = self.writers.load(Ordering::Relaxed) == 0;
        let size = writer.entry()?.size as u64;
        let mut waiting: Vec<u8> = Vec::new();
        let mut start = 0;
        let mut result = Ok(());
        let mut write = |start: u64, data: &mut Vec<u8>| {
            if !data.is_empty() {
                let done = writer.write(Some(start), data).map(|_| ());
                result = result.and(done);
                data.clear();
            }
        };
        for (&index, page) in pages.iter_mut().filter(|(_, page)| page.changed) {
            let place = index * PAGE_SIZE;
            // El archivo ha podido encoger.
            let Some(left) = size.checked_sub(place).filter(|&left| left > 0) else {
                break;
            };
            let follows = start + waiting.len() as u64 == place;
            if !follows || waiting.len() >= TOGETHER * PAGE_SIZE as usize {
                write(start, &mut waiting);
            }
            if waiting.is_empty() {
                start = place;
            }
            // SAFETY: el marco es de aquí, y mide una página.
            let data = unsafe {
                let source = phys_to_virt::<u8>(page.frame);
                core::slice::from_raw_parts(source, left.min(PAGE_SIZE) as usize)
            };
            waiting.extend_from_slice(data);
            page.changed &= !is_last;
        }
        write(start, &mut waiting);
        result
    }

    /// Pasa por las páginas que ya tienen marco de una parte del archivo: cuál es, dónde empieza
    /// en ella y qué trozo de lo pedido le toca.
    fn each(&self, offset: u64, length: usize, mut action: impl FnMut(*mut u8, usize, usize)) {
        let pages = self.pages.lock();
        let end = offset + length as u64;
        for (&index, page) in pages.range(offset / PAGE_SIZE..end.div_ceil(PAGE_SIZE)) {
            let place = index * PAGE_SIZE;
            let (first, last) = (place.max(offset), (place + PAGE_SIZE).min(end));
            let target = phys_to_virt::<u8>(page.frame + (first - place));
            action(target, (first - offset) as usize, (last - first) as usize);
        }
    }
}

/// Lee una página de un archivo y las que tiene detrás. Lo que pasa del final es cero.
fn load(file: &OpenFile, index: u64, pages: &mut BTreeMap<u64, Page>) -> Result {
    const PAGE: usize = PAGE_SIZE as usize;
    let mut data = alloc::vec![0; CLUSTER as usize * PAGE];
    let mut done = 0;
    while done < data.len() {
        let count = file.read(index * PAGE_SIZE + done as u64, &mut data[done..])?;
        if count == 0 {
            break;
        }
        done += count;
    }
    // Siempre la que se pide, aunque esté más allá.
    for (number, source) in (index..).zip(data.as_chunks::<PAGE>().0) {
        let is_wanted = number == index;
        if !is_wanted && ((number - index) as usize * PAGE >= done || pages.contains_key(&number)) {
            continue;
        }
        let frame = match frames::allocate_spare() {
            Ok(frame) => frame,
            // Las demás solo eran por adelantar.
            Err(_) if !is_wanted => break,
            Err(_) => return Err(Status::NO_MEMORY),
        };
        // SAFETY: el marco es nuevo, y `source` mide una página.
        unsafe { phys_to_virt::<u8>(frame).copy_from_nonoverlapping(source.as_ptr(), PAGE) };
        let changed = false;
        pages.insert(number, Page { frame, changed });
    }
    Ok(())
}

impl Drop for Body {
    /// Cada vista guarda uno, así que ya no lo ve nadie.
    fn drop(&mut self) {
        for page in self.pages.lock().values() {
            // SAFETY: igual.
            unsafe { frames::free(page.frame) };
        }
        user::discharge_shared(self.charged.load(Ordering::Relaxed));
        if self.file.is_some() {
            MAPPED_FILES.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// El de un archivo abierto, si alguien lo tiene.
fn of(file: &OpenFile) -> Option<Arc<Body>> {
    match MAPPED_FILES.load(Ordering::Relaxed) {
        0 => None,
        _ => file.mapped(),
    }
}

/// Se ha escrito en un archivo: quien lo vea así tiene que ver lo nuevo.
pub fn written(file: &OpenFile, offset: u64, data: &[u8]) {
    if let Some(body) = of(file) {
        body.each(offset, data.len(), |target, start, length| {
            let source = &data[start..start + length];
            // SAFETY: `each` da sitio para `length` bytes de una página.
            unsafe { target.copy_from_nonoverlapping(source.as_ptr(), length) };
        });
    }
}

/// Lo mismo al revés: lo leído tiene que llevar los cambios que aún no están en el disco.
pub fn refresh(file: &OpenFile, offset: u64, data: &mut [u8]) {
    if let Some(body) = of(file) {
        body.each(offset, data.len(), |source, start, length| {
            let target = &mut data[start..start + length];
            // SAFETY: igual.
            unsafe { source.copy_to_nonoverlapping(target.as_mut_ptr(), length) };
        });
    }
}

/// Si alguien lo está viendo: entonces no se puede encoger.
pub fn is_mapped(file: &OpenFile) -> bool {
    of(file).is_some()
}
