//! Avisos de cambios (`SHChangeNotifyRegister`): una ventana se entera de lo que cambia en unas
//! carpetas. Lo del disco lo cuenta el núcleo, lo haga quien lo haga; lo que se anuncia con
//! `SHChangeNotify` solo llega a las ventanas del mismo programa.

use crate::bin;
use crate::items::{self, Place};
use crate::lazy::lazy;
use crate::narrow::given;
use crate::text::*;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::notify;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use core::{ptr, slice};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CancelIoEx(file: u64, operation: *const Overlapped) -> i32;
    fn CloseHandle(handle: u64) -> i32;
    fn CreateEventW(security: u64, manual: i32, signaled: i32, name: *const u16) -> u64;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn GetCurrentProcessId() -> u32;
    fn GetOverlappedResult(
        file: u64,
        operation: *const Overlapped,
        count: *mut u32,
        wait: i32,
    ) -> i32;
    fn ReadDirectoryChangesW(
        folder: u64,
        buffer: *mut u32,
        size: u32,
        with_folders: i32,
        filter: u32,
        count: *mut u32,
        operation: *mut Overlapped,
        routine: u64,
    ) -> i32;
    fn SetEvent(event: u64) -> i32;
    fn WaitForMultipleObjects(count: u32, objects: *const u64, all: i32, ms: u32) -> u32;
}

lazy! { c"user32.dll":
    fn PostMessageW(window: u64, message: u32, wide: u64, long: u64) -> i32;
    fn SendMessageW(window: u64, message: u32, wide: u64, long: u64) -> i64;
}

// Qué ha pasado (`SHCNE_*`).
const RENAMED: u32 = 1;
const CREATED: u32 = 2;
const DELETED: u32 = 4;
const FOLDER_CREATED: u32 = 8;
const FOLDER_DELETED: u32 = 0x10;
const CHANGED: u32 = 0x2000;
const FOLDER_RENAMED: u32 = 0x2_0000;
/// Los que interesan se mire la carpeta que se mire.
const FOR_ALL: u32 = 0x0C05_81E0;

/// `SHChangeNotifyEntry`, which has no gap at the end: a list of them goes by 12 bytes.
#[repr(C, packed(1))]
pub struct Watched {
    list: *const u8,
    with_folders: i32,
}

/// Una carpeta de las que se miran.
struct Folder {
    path: Vec<u16>,
    with_folders: bool,
}

impl Folder {
    unsafe fn new(watched: &Watched) -> Option<Self> {
        let with_folders = watched.with_folders != 0;
        let path = match unsafe { items::resolve(watched.list) }? {
            Place::Path(path) => path,
            // Desde el escritorio y desde el equipo se llega a todo.
            Place::Desktop | Place::Computer if with_folders => wide(r"C:\"),
            Place::Desktop => items::desktop(),
            Place::Computer => return None,
            // It has to exist to be watched.
            Place::Bin => bin::create(b'C' as u16).unwrap_or_else(|_| bin::whole()),
        };
        Some(Self { path, with_folders })
    }

    /// ¿Es ella o está dentro?
    fn covers(&self, path: &[u16]) -> bool {
        let base = self.path.strip_suffix(&[BACKSLASH]).unwrap_or(&self.path);
        let Some((start, rest)) = path.split_at_checked(base.len()) else {
            return false;
        };
        same(start, base)
            && match rest {
                [] | [BACKSLASH] => true,
                [BACKSLASH, rest @ ..] => self.with_folders || !rest.contains(&BACKSLASH),
                _ => false,
            }
    }
}

struct Registration {
    id: u32,
    window: u64,
    message: u32,
    events: u32,
    /// Quiere lo que se anuncia con `SHChangeNotify`.
    announced: bool,
    /// Con la forma nueva recibe un identificador que abre con `SHChangeNotification_Lock`.
    by_handle: bool,
    folders: Vec<Folder>,
    /// Se activa para que acaben sus hilos.
    stop: u64,
}

impl Drop for Registration {
    fn drop(&mut self) {
        // SAFETY: ya no lo usa ningún hilo.
        unsafe { CloseHandle(self.stop) };
    }
}

static REGISTRATIONS: Lock<Vec<Arc<Registration>>> = Lock::new(Vec::new());

/// Un cambio, con las listas de lo que ha cambiado: dos si es un nombre nuevo.
pub struct Change {
    lists: [*const u8; 2],
    event: i32,
    _contents: [Option<Vec<u8>>; 2],
}

impl Change {
    /// `items` van sin los dos ceros del final.
    fn new(event: u32, items: [Option<Vec<u8>>; 2]) -> Self {
        let contents = items.map(|item| item.map(|list| [&list[..], &[0, 0]].concat()));
        let start = |list: &Option<Vec<u8>>| list.as_ref().map_or(ptr::null(), |l| l.as_ptr());
        Self {
            lists: [start(&contents[0]), start(&contents[1])],
            event: event as i32,
            _contents: contents,
        }
    }
}

impl Registration {
    fn tell(&self, event: u32, items: [Option<Vec<u8>>; 2]) {
        if self.events & event == 0 {
            return;
        }
        let change = Box::new(Change::new(event, items));
        // SAFETY: si la ventana ya no existe, solo falla.
        unsafe {
            if !self.by_handle {
                let lists = change.lists.as_ptr() as u64;
                SendMessageW(self.window, self.message, lists, event as u64);
                return;
            }
            let handle = Box::into_raw(change);
            let process = GetCurrentProcessId() as u64;
            if PostMessageW(self.window, self.message, handle as u64, process) == 0 {
                drop(Box::from_raw(handle));
            }
        }
    }
}

/// `OVERLAPPED`.
#[repr(C)]
struct Overlapped {
    result: [u64; 3],
    event: u64,
}

/// En palabras de 32 bits, porque cada aviso empieza en una.
const ROOM: usize = 4096;

/// Lo que se está mirando de una carpeta: los archivos o las carpetas, que el aviso no distingue.
struct Look {
    folder: u64,
    is_folders: bool,
    with_folders: bool,
    operation: Overlapped,
    buffer: [u32; ROOM],
    is_waiting: bool,
}

impl Look {
    unsafe fn new(folder: &Folder, is_folders: bool) -> Self {
        const LIST: u32 = 1;
        const SHARE_ALL: u32 = 7;
        const OPEN: u32 = 3;
        const FOLDER_OVERLAPPED: u32 = 0x4200_0000;
        let name = terminated(&folder.path);
        // SAFETY: el nombre acaba en nulo.
        let (handle, event) = unsafe {
            let flags = FOLDER_OVERLAPPED;
            let handle = CreateFileW(name.as_ptr(), LIST, SHARE_ALL, 0, OPEN, flags, 0);
            (handle, CreateEventW(0, 1, 0, ptr::null()))
        };
        Self {
            folder: handle,
            is_folders,
            with_folders: folder.with_folders,
            operation: Overlapped {
                result: [0; 3],
                event,
            },
            buffer: [0; ROOM],
            is_waiting: false,
        }
    }

    /// Pide el siguiente aviso. No se puede mover hasta que llegue.
    unsafe fn ask(&mut self) -> bool {
        const FILES: u32 =
            notify::FILE_NAME | notify::SIZE | notify::LAST_WRITE | notify::ATTRIBUTES;
        let filter = match self.is_folders {
            true => notify::DIRECTORY_NAME,
            false => FILES,
        };
        let size = size_of_val(&self.buffer) as u32;
        // SAFETY: quien llama no lo suelta hasta que acabe.
        let asked = unsafe {
            ReadDirectoryChangesW(
                self.folder,
                self.buffer.as_mut_ptr(),
                size,
                self.with_folders as i32,
                filter,
                ptr::null_mut(),
                &mut self.operation,
                0,
            )
        };
        self.is_waiting = asked != 0;
        self.is_waiting
    }

    /// Lo que ha llegado: qué ha pasado y a quién, con su nombre desde la carpeta.
    unsafe fn news(&mut self) -> Vec<(u32, Vec<u16>)> {
        const HEADER: usize = 12;
        let mut count = 0;
        self.is_waiting = false;
        // SAFETY: la operación es suya, y ya ha acabado.
        let ok = unsafe { GetOverlappedResult(self.folder, &self.operation, &mut count, 1) };
        let mut news = Vec::new();
        if ok == 0 || count == 0 {
            return news;
        }
        // SAFETY: es la misma memoria, vista byte a byte.
        let bytes =
            unsafe { slice::from_raw_parts(self.buffer.as_ptr().cast::<u8>(), count as usize) };
        let mut at = 0;
        while let Some(record) = bytes.get(at..)
            && let Some(header) = record.first_chunk::<HEADER>()
        {
            let word = |at: usize| {
                u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
            };
            let name = record.get(HEADER..HEADER + word(8) as usize).unwrap_or(&[]);
            let units = name.as_chunks::<2>().0.iter();
            let name = units.map(|&unit| u16::from_le_bytes(unit)).collect();
            news.push((word(4), name));
            match word(0) {
                0 => break,
                next => at += next as usize,
            }
        }
        news
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        // SAFETY: antes de soltar la memoria se espera a que el núcleo termine con ella.
        unsafe {
            if self.is_waiting {
                CancelIoEx(self.folder, &self.operation);
                GetOverlappedResult(self.folder, &self.operation, &mut 0, 1);
            }
            CloseHandle(self.folder);
            CloseHandle(self.operation.event);
        }
    }
}

struct Watcher {
    registration: Arc<Registration>,
    /// Cuál de sus carpetas.
    folder: usize,
    looks: [Look; 2],
}

/// La lista de una ruta, que puede que ya no exista.
fn list_of(path: &[u16]) -> Option<Vec<u8>> {
    let known = items::from_path(path).ok();
    known.or_else(|| items::simple(path))
}

/// El hilo que mira una carpeta.
unsafe extern "system" fn watch(watcher: u64) -> u32 {
    // SAFETY: es el que ha preparado `SHChangeNotifyRegister`, y se queda en su sitio.
    let mut watcher = unsafe { Box::from_raw(watcher as *mut Watcher) };
    let Watcher {
        registration,
        folder,
        looks,
    } = &mut *watcher;
    let base = &registration.folders[*folder].path;
    let base = base.strip_suffix(&[BACKSLASH]).unwrap_or(base);
    let whole = |name: &[u16]| [base, &[BACKSLASH], name].concat();
    let events = [
        registration.stop,
        looks[0].operation.event,
        looks[1].operation.event,
    ];
    let mut before = [None, None];
    loop {
        // SAFETY: los objetos viven mientras viva el hilo.
        let which = unsafe { WaitForMultipleObjects(3, events.as_ptr(), 0, u32::MAX) };
        let at = match which {
            1 | 2 => which as usize - 1,
            _ => return 0,
        };
        let look = &mut looks[at];
        // SAFETY: su suceso dice que ha acabado.
        let news = unsafe { look.news() };
        let kinds = match look.is_folders {
            true => [FOLDER_CREATED, FOLDER_DELETED, FOLDER_RENAMED],
            false => [CREATED, DELETED, RENAMED],
        };
        // Primero se pide lo siguiente, para no perderse nada.
        // SAFETY: no se mueve hasta que el hilo acaba.
        let goes_on = unsafe { look.ask() };
        for (action, name) in news {
            let item = list_of(&whole(&name));
            match action {
                notify::ADDED => registration.tell(kinds[0], [item, None]),
                notify::REMOVED => registration.tell(kinds[1], [item, None]),
                notify::RENAMED_OLD_NAME => before[at] = item,
                notify::RENAMED_NEW_NAME => {
                    registration.tell(kinds[2], [before[at].take(), item]);
                }
                _ => registration.tell(CHANGED, [item, None]),
            }
        }
        if !goes_on {
            return 0;
        }
    }
}

comun::numbered! {
    SHChangeNotifyRegister: SHChangeNotifyRegister = 2;
    SHChangeNotifyDeregister: SHChangeNotifyDeregister = 4;
}

unsafe extern "system" fn SHChangeNotifyRegister(
    window: u64,
    sources: u32,
    events: u32,
    message: u32,
    count: i32,
    entries: *const Watched,
) -> u32 {
    const DISK: u32 = 1;
    const ANNOUNCED: u32 = 2;
    const NEW_DELIVERY: u32 = 0x8000;
    static NEXT: AtomicU32 = AtomicU32::new(1);
    if window == 0 || count <= 0 || entries.is_null() {
        return 0;
    }
    // SAFETY: lo garantiza quien llama.
    let folders: Vec<Folder> = unsafe {
        let entries = slice::from_raw_parts(entries, count as usize);
        entries.iter().filter_map(|one| Folder::new(one)).collect()
    };
    // SAFETY: no tiene requisitos.
    let stop = unsafe { CreateEventW(0, 1, 0, ptr::null()) };
    if folders.is_empty() || stop == 0 {
        return 0;
    }
    let registration = Arc::new(Registration {
        id: NEXT.fetch_add(1, Relaxed),
        window,
        message,
        events,
        announced: sources & ANNOUNCED != 0,
        by_handle: sources & NEW_DELIVERY != 0,
        folders,
        stop,
    });
    let watched = if sources & DISK != 0 {
        registration.folders.len()
    } else {
        0
    };
    for at in 0..watched {
        let folder = &registration.folders[at];
        // SAFETY: desde que se pide el primer aviso, no se mueve de su sitio.
        unsafe {
            let mut watcher = Box::new(Watcher {
                registration: registration.clone(),
                folder: at,
                looks: [Look::new(folder, false), Look::new(folder, true)],
            });
            // Desde aquí ya se cuenta todo, aunque el hilo tarde en empezar.
            if !watcher.looks.iter_mut().all(|look| look.ask()) {
                continue;
            }
            let watcher = Box::into_raw(watcher);
            match CreateThread(0, 0, watch, watcher as u64, 0, ptr::null_mut()) {
                0 => drop(Box::from_raw(watcher)),
                thread => _ = CloseHandle(thread),
            }
        }
    }
    let id = registration.id;
    REGISTRATIONS.lock().push(registration);
    id
}

extern "system" fn SHChangeNotifyDeregister(id: u32) -> i32 {
    let mut registrations = REGISTRATIONS.lock();
    let Some(at) = registrations.iter().position(|one| one.id == id) else {
        return 0;
    };
    let registration = registrations.swap_remove(at);
    drop(registrations);
    // SAFETY: es suyo, y sigue abierto.
    unsafe { SetEvent(registration.stop) };
    1
}

/// Avisa a una ventana de aquí de lo que cambie en una carpeta. Devuelve su número, o cero.
pub fn tell_window(window: u64, list: &[u8], message: u32) -> u32 {
    const DISK_AND_ANNOUNCED: u32 = 3;
    const EVENTS: u32 =
        RENAMED | CREATED | DELETED | FOLDER_CREATED | FOLDER_DELETED | CHANGED | FOLDER_RENAMED;
    let watched = Watched {
        list: list.as_ptr(),
        with_folders: 0,
    };
    // SAFETY: la lista acaba en ceros.
    unsafe { SHChangeNotifyRegister(window, DISK_AND_ANNOUNCED, EVENTS, message, 1, &watched) }
}

pub fn forget(id: u32) {
    if id != 0 {
        SHChangeNotifyDeregister(id);
    }
}

/// Da las listas de un cambio y lo que ha pasado. Valen hasta `SHChangeNotification_Unlock`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHChangeNotification_Lock(
    change: *mut Change,
    process: u32,
    lists: *mut *const [*const u8; 2],
    event: *mut i32,
) -> *mut Change {
    // SAFETY: es lo que recibió la ventana en su mensaje.
    unsafe {
        if change.is_null() || process != GetCurrentProcessId() {
            return ptr::null_mut();
        }
        if !lists.is_null() {
            *lists = &raw const (*change).lists;
        }
        if !event.is_null() {
            *event = (*change).event;
        }
    }
    change
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHChangeNotification_Unlock(change: *mut Change) -> i32 {
    if change.is_null() {
        return 0;
    }
    // SAFETY: lo dio `SHChangeNotification_Lock`, y el programa ya no lo usa.
    drop(unsafe { Box::from_raw(change) });
    1
}

/// Un programa anuncia algo que ha cambiado.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHChangeNotify(event: u32, flags: u32, first: u64, second: u64) {
    const LIST: u32 = 0;
    const NARROW_PATH: u32 = 1;
    const NUMBERS: u32 = 3;
    const PATH: u32 = 5;
    const KIND: u32 = 0xFF;
    let registrations: Vec<_> = REGISTRATIONS.lock().clone();
    if registrations.is_empty() {
        return;
    }
    // SAFETY: lo garantiza quien llama.
    let item = |value: u64| unsafe {
        match flags & KIND {
            _ if value == 0 => None,
            LIST => Some(items::content(value as *const u8).to_vec()),
            NARROW_PATH => given(value as *const u8).and_then(|path| list_of(&path)),
            PATH => list_of(units(value as *const u16)),
            _ => None,
        }
    };
    let changed = match flags & KIND {
        // Los dos números van juntos en un elemento.
        NUMBERS => {
            let numbers = [first as u32, second as u32];
            let bytes = numbers.iter().flat_map(|number| number.to_le_bytes());
            [Some([10, 0].into_iter().chain(bytes).collect()), None]
        }
        _ => [item(first), item(second)],
    };
    let paths: Vec<Vec<u16>> = changed
        .iter()
        .flatten()
        .filter_map(|list| {
            let list = [&list[..], &[0, 0]].concat();
            // SAFETY: acaba en los dos ceros.
            match unsafe { items::resolve(list.as_ptr()) }? {
                Place::Path(path) => Some(path),
                Place::Desktop => Some(items::desktop()),
                Place::Computer => Some(wide(r"C:\")),
                Place::Bin => Some(bin::whole()),
            }
        })
        .collect();
    for registration in registrations.iter().filter(|one| one.announced) {
        let folders = &registration.folders;
        let is_covered = |path: &Vec<u16>| folders.iter().any(|folder| folder.covers(path));
        if event & FOR_ALL != 0 || paths.iter().any(is_covered) {
            registration.tell(event, changed.clone());
        }
    }
}
