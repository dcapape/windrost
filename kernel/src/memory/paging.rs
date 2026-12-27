//! Tablas de páginas de cuatro niveles. Cada proceso tiene su tabla raíz; la
//! mitad alta de todas apunta a las mismas tablas del núcleo.

use super::{OutOfMemory, PAGE_SIZE, frames, phys_to_virt};
use crate::arch::{cpu, processor};
use crate::sync::SpinLock;
use core::ops::Range;
use core::sync::atomic::{AtomicU64, Ordering};

const PRESENT: u64 = 1 << 0;
pub const WRITE: u64 = 1 << 1;
/// Accesible en modo usuario.
pub const USER: u64 = 1 << 2;
/// Sin caché, para registros de dispositivos.
pub const NO_CACHE: u64 = 1 << 3 | 1 << 4;
const HUGE: u64 = 1 << 7;
pub const NO_EXECUTE: u64 = 1 << 63;
const ADDRESS: u64 = 0x000F_FFFF_FFFF_F000;

const ENTRIES: usize = 512;
/// Entradas de la raíz que son del proceso; las demás, del núcleo.
const USER_ENTRIES: usize = ENTRIES / 2;

/// Serializa los cambios en las tablas.
static TABLES: SpinLock<()> = SpinLock::new(());

/// La raíz que dejó Limine. La usan los hilos del núcleo.
static KERNEL_ROOT: AtomicU64 = AtomicU64::new(0);

fn slot(table: u64, virt: u64, level: u32) -> *mut u64 {
    let index = (virt >> (12 + 9 * level)) as usize % ENTRIES;
    // SAFETY: `table` es una tabla de 512 entradas, accesible por el mapa directo.
    unsafe { phys_to_virt::<u64>(table).add(index) }
}

/// Prepara las zonas del núcleo. Sus tablas de segundo nivel se crean ya, para
/// que las compartan todos los procesos.
pub(super) fn init(regions: &[u64]) -> Result<(), OutOfMemory> {
    let root = cpu::cr3();
    KERNEL_ROOT.store(root, Ordering::Relaxed);
    for &base in regions {
        let entry = slot(root, base, 3);
        // SAFETY: la tabla activa siempre es válida.
        unsafe {
            assert!(*entry == 0, "la zona {base:#x} ya está ocupada");
            *entry = frames::allocate()? | PRESENT | WRITE;
        }
    }
    Ok(())
}

pub fn kernel_root() -> u64 {
    KERNEL_ROOT.load(Ordering::Relaxed)
}

/// Para las direcciones del núcleo vale cualquier raíz: usa la que esté activa.
pub fn current_root() -> u64 {
    cpu::cr3()
}

/// Crea la raíz de un proceso, con la mitad baja vacía.
pub(super) fn new_root() -> Result<u64, OutOfMemory> {
    let root = frames::allocate()?;
    // SAFETY: las dos tablas tienen 512 entradas y no se solapan.
    unsafe {
        phys_to_virt::<u64>(kernel_root())
            .add(USER_ENTRIES)
            .copy_to_nonoverlapping(
                phys_to_virt::<u64>(root).add(USER_ENTRIES),
                ENTRIES - USER_ENTRIES,
            );
    }
    Ok(root)
}

/// Libera la mitad baja de una raíz, con toda su memoria, y la propia raíz.
///
/// # Safety
/// La raíz debe venir de `new_root` y no puede estar activa.
pub(super) unsafe fn free_root(root: u64) {
    assert!(root != cpu::cr3(), "no se puede liberar la tabla activa");
    /// Libera lo que cuelga de las primeras `count` entradas de una tabla.
    unsafe fn free_entries(table: u64, count: usize, level: u32) {
        for index in 0..count {
            // SAFETY: son tablas del proceso, que ya nadie usa.
            unsafe {
                let entry = *phys_to_virt::<u64>(table).add(index);
                if entry & PRESENT != 0 {
                    if level > 0 {
                        free_entries(entry & ADDRESS, ENTRIES, level - 1);
                    }
                    frames::free(entry & ADDRESS);
                }
            }
        }
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        free_entries(root, USER_ENTRIES, 3);
        frames::free(root);
    }
}

/// Mapea una página. Mapear encima de otra es un error del núcleo.
pub fn map(root: u64, virt: u64, phys: u64, flags: u64) -> Result<(), OutOfMemory> {
    assert!(
        (virt | phys).is_multiple_of(PAGE_SIZE),
        "página sin alinear"
    );
    let _lock = TABLES.lock();
    // El permiso de usuario debe estar en todos los niveles; manda el último.
    let user = if virt >> 63 == 0 { USER } else { 0 };
    let mut table = root;
    for level in (1..=3).rev() {
        let entry = slot(table, virt, level);
        // SAFETY: se recorren tablas válidas con el cerrojo tomado.
        unsafe {
            if *entry & PRESENT == 0 {
                *entry = frames::allocate()? | PRESENT | WRITE | user;
            }
            assert!(
                *entry & HUGE == 0,
                "{virt:#x} está dentro de una página grande"
            );
            table = *entry & ADDRESS;
        }
    }
    let entry = slot(table, virt, 0);
    // SAFETY: igual que arriba.
    unsafe {
        assert!(*entry & PRESENT == 0, "{virt:#x} ya está mapeada");
        *entry = phys | flags | PRESENT;
    }
    Ok(())
}

/// Reserva un marco lleno de ceros y lo mapea.
pub fn map_new(root: u64, virt: u64, flags: u64) -> Result<(), OutOfMemory> {
    let phys = frames::allocate()?;
    map(root, virt, phys, flags).inspect_err(|_| {
        // SAFETY: el marco no ha llegado a mapearse.
        unsafe { frames::free(phys) };
    })
}

/// Quita una página y devuelve el marco que ocupaba. Las tablas intermedias se
/// conservan: volverán a hacer falta en la misma zona.
///
/// # Safety
/// No puede quedar nadie usando esa memoria.
pub unsafe fn unmap(root: u64, virt: u64) -> Option<u64> {
    let phys = remove(root, virt)?;
    processor::forget(root, virt..virt + PAGE_SIZE);
    Some(phys)
}

/// Como `unmap`, pero puede que algún procesador aún recuerde la página: su marco no se
/// puede tocar hasta llamar a `processor::forget`.
fn remove(root: u64, virt: u64) -> Option<u64> {
    let _lock = TABLES.lock();
    let (entry, level) = find(root, virt)?;
    assert!(level == 0, "{virt:#x} está dentro de una página grande");
    // SAFETY: `find` devuelve una entrada válida.
    Some(unsafe { entry.replace(0) } & ADDRESS)
}

/// Quita las páginas que haya en un rango y libera su memoria. Devuelve cuántas eran.
/// Avisa a los demás procesadores una vez cada muchas, y no en cada una.
///
/// # Safety
/// No puede quedar nadie usando esa memoria.
pub unsafe fn release(root: u64, range: Range<u64>) -> u64 {
    const BATCH: usize = 128;
    let mut removed = [0; BATCH];
    let (mut waiting, mut total) = (0, 0);
    let (mut page, mut first) = (range.start, range.start);
    while page < range.end {
        if let Some(frame) = remove(root, page) {
            removed[waiting] = frame;
            waiting += 1;
        }
        // Salta de una vez lo que no tenga ni tablas: puede ser enorme.
        let step = granularity(root, page);
        page = (page / step + 1) * step;
        if waiting == BATCH || page >= range.end && waiting > 0 {
            processor::forget(root, first..page.min(range.end));
            for &frame in &removed[..waiting] {
                // SAFETY: ya no la recuerda nadie.
                unsafe { frames::free(frame) };
            }
            total += waiting as u64;
            (waiting, first) = (0, page);
        }
    }
    total
}

/// Cambia los permisos de una página y devuelve su entrada anterior. Hasta llamar a
/// `processor::forget`, algún procesador puede seguir con los de antes.
pub(super) fn set_flags(root: u64, virt: u64, flags: u64) -> Option<u64> {
    let _lock = TABLES.lock();
    let (entry, level) = find(root, virt)?;
    assert!(level == 0, "{virt:#x} está dentro de una página grande");
    // SAFETY: `find` devuelve una entrada válida.
    Some(unsafe { entry.replace(*entry & ADDRESS | flags | PRESENT) })
}

/// Entrada de una página de 4 KiB, si está mapeada.
pub(super) fn entry(root: u64, virt: u64) -> Option<u64> {
    let _lock = TABLES.lock();
    let (entry, level) = find(root, virt)?;
    // SAFETY: `find` devuelve una entrada válida.
    (level == 0).then(|| unsafe { *entry })
}

/// Tamaño de lo que describe la última entrada que existe para una dirección:
/// una página, o todo un tramo sin mapear.
pub(super) fn granularity(root: u64, virt: u64) -> u64 {
    let _lock = TABLES.lock();
    let mut table = root;
    for level in (1..=3).rev() {
        // SAFETY: se recorren tablas válidas con el cerrojo tomado.
        let value = unsafe { *slot(table, virt, level) };
        if value & PRESENT == 0 || value & HUGE != 0 {
            return PAGE_SIZE << (9 * level);
        }
        table = value & ADDRESS;
    }
    PAGE_SIZE
}

/// Dirección física del marco al que apunta una entrada.
pub(super) fn address_of(entry: u64) -> u64 {
    entry & ADDRESS
}

/// Dirección física a la que corresponde una virtual.
pub fn translate(root: u64, virt: u64) -> Option<u64> {
    let _lock = TABLES.lock();
    let (entry, level) = find(root, virt)?;
    let offset_mask = (PAGE_SIZE << (9 * level)) - 1;
    // SAFETY: `find` devuelve una entrada válida.
    Some(unsafe { *entry } & ADDRESS & !offset_mask | virt & offset_mask)
}

/// Entrada final de una dirección y su nivel (0: página de 4 KiB).
fn find(root: u64, virt: u64) -> Option<(*mut u64, u32)> {
    let mut table = root;
    for level in (0..=3).rev() {
        let entry = slot(table, virt, level);
        // SAFETY: se recorren tablas válidas; el llamante tiene el cerrojo.
        let value = unsafe { *entry };
        if value & PRESENT == 0 {
            return None;
        }
        if level == 0 || value & HUGE != 0 {
            return Some((entry, level));
        }
        table = value & ADDRESS;
    }
    None
}
