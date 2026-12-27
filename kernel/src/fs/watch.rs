//! Avisos de lo que cambia en una carpeta. Desde la primera vez que alguien pregunta con un
//! identificador, se guarda para él lo que pasa hasta que vuelve a preguntar.

use super::{Files, OpenFile, READ_ACCESS, Result, with_files};
use crate::pipe::Completion;
use crate::process::Process;
use crate::wait::Event;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Status, notify};

/// Lo que se guarda sin que nadie lo lea. Si hay más, se dice que hay que mirarlo todo.
const MAX_STORED: usize = 64 * 1024;

/// Lo que espera uno de los identificadores abiertos de una carpeta.
pub struct Watch {
    id: u64,
    filter: u32,
    with_folders: bool,
    /// Lo que mide el primer sitio que dieron para los avisos.
    room: usize,
    /// Los avisos, ya escritos como los quiere el programa.
    stored: Vec<u8>,
    /// Dónde empieza el último.
    last: usize,
    /// Se han perdido avisos.
    lost: bool,
    requests: VecDeque<Request>,
    done: Arc<Event>,
}

struct Request {
    completion: Completion,
    buffer: u64,
    size: usize,
}

/// Una petición que ha terminado. Se avisa ya sin el disco ocupado, porque avisar puede
/// despertar a otro o soltar el proceso, que cierra sus archivos.
pub struct Ended {
    request: Request,
    status: Status,
    data: Vec<u8>,
}

impl Ended {
    pub fn announce(self) {
        let Request {
            completion, buffer, ..
        } = &self.request;
        let mut status = self.status;
        if !self.data.is_empty() {
            let written = completion.process.space.lock().write(*buffer, &self.data);
            status = written.err().unwrap_or(status);
        }
        // Si el proceso ya no tiene ahí su memoria, no hay a quién decírselo.
        let _ = completion.finish(status, self.data.len() as u64);
    }
}

impl Watch {
    fn store(&mut self, action: u32, name: &str) {
        const HEADER: usize = 12;
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut record = Vec::with_capacity(HEADER + name.len());
        for value in [0, action, name.len() as u32] {
            record.extend(value.to_le_bytes());
        }
        record.extend(name);
        // Escribir muchas veces seguidas en un archivo es un solo cambio.
        if action == notify::MODIFIED && self.stored.get(self.last..) == Some(&record[..]) {
            return;
        }
        let start = self.stored.len().next_multiple_of(4);
        if self.lost || start + record.len() > self.room.clamp(HEADER, MAX_STORED) {
            self.lost = true;
            self.stored.clear();
            self.last = 0;
            return;
        }
        self.stored.resize(start, 0);
        if start > 0 {
            let distance = (start - self.last) as u32;
            self.stored[self.last..][..4].copy_from_slice(&distance.to_le_bytes());
        }
        self.last = start;
        self.stored.extend(record);
    }

    /// Contesta a quien espere, si hay algo que contarle.
    fn answer(&mut self, ended: &mut Vec<Ended>) {
        if self.stored.is_empty() && !self.lost {
            return;
        }
        let Some(request) = self.requests.pop_front() else {
            return;
        };
        let fits = !self.lost && self.stored.len() <= request.size;
        let data = core::mem::take(&mut self.stored);
        self.lost = false;
        self.last = 0;
        ended.push(Ended {
            request,
            status: if fits {
                Status::SUCCESS
            } else {
                Status::NOTIFY_ENUM_DIR
            },
            data: if fits { data } else { Vec::new() },
        });
    }

    fn end(self, status: Status) -> impl Iterator<Item = Ended> {
        self.requests.into_iter().map(move |request| Ended {
            request,
            status,
            data: Vec::new(),
        })
    }
}

/// La carpeta de una ruta y el nombre.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('\\').unwrap_or(("", path))
}

impl Files {
    /// Ha cambiado algo de un archivo. `filter` dice de qué clase es el cambio.
    pub fn note(&mut self, path: &str, action: u32, filter: u32) {
        for watch in &mut self.watches {
            let mut open = self.open.iter();
            let folder = open.find(|shared| shared.handles.iter().any(|h| h.id == watch.id));
            let Some(folder) = folder.filter(|_| watch.filter & filter != 0) else {
                continue;
            };
            let inside = path
                .strip_prefix(folder.path.trim_end_matches('\\'))
                .and_then(|rest| rest.strip_prefix('\\'));
            let Some(name) = inside.filter(|name| watch.with_folders || !name.contains('\\'))
            else {
                continue;
            };
            watch.store(action, name);
            watch.answer(&mut self.ended);
        }
    }

    /// Ha aparecido, desaparecido o cambiado de nombre.
    pub fn note_name(&mut self, path: &str, action: u32, is_directory: bool) {
        let filter = if is_directory {
            notify::DIRECTORY_NAME
        } else {
            notify::FILE_NAME
        };
        self.note(path, action, filter);
    }

    pub fn note_renamed(&mut self, old: &str, new: &str, is_directory: bool) {
        let is_same_folder = split(old).0 == split(new).0;
        let (from, to) = if is_same_folder {
            (notify::RENAMED_OLD_NAME, notify::RENAMED_NEW_NAME)
        } else {
            (notify::REMOVED, notify::ADDED)
        };
        self.note_name(old, from, is_directory);
        self.note_name(new, to, is_directory);
    }

    pub fn note_written(&mut self, id: u64) {
        if self.watches.is_empty() {
            return;
        }
        if let Ok(path) = self.shared(id).map(|shared| shared.path.clone()) {
            self.note(&path, notify::MODIFIED, notify::SIZE | notify::LAST_WRITE);
        }
    }

    /// Se cierra el identificador con el que se miraba.
    pub fn stop_watching(&mut self, id: u64) {
        for watch in self.watches.extract_if(.., |watch| watch.id == id) {
            self.ended.extend(watch.end(Status::NOTIFY_CLEANUP));
        }
    }
}

impl OpenFile {
    /// Pide el siguiente cambio de la carpeta. Lo que se busca y dónde lo dice la primera
    /// llamada, como en Windows.
    pub fn watch(
        &self,
        mut completion: Completion,
        (buffer, size): (u64, usize),
        filter: u32,
        with_folders: bool,
    ) -> Result {
        self.require(READ_ACCESS)?;
        if filter == 0 || filter & !notify::ALL != 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        let done = with_files(|files| {
            if !files.shared(self.id)?.entry.is_directory() {
                return Err(Status::INVALID_PARAMETER);
            }
            if let Some(watch) = files.watches.iter().find(|watch| watch.id == self.id) {
                return Ok(watch.done.clone());
            }
            let done = Arc::new(Event::new(true, false));
            files.watches.push(Watch {
                id: self.id,
                filter,
                with_folders,
                room: size,
                stored: Vec::new(),
                last: 0,
                lost: false,
                requests: VecDeque::new(),
                done: done.clone(),
            });
            Ok(done)
        })?;
        completion.event.get_or_insert(done);
        completion.start()?;
        with_files(|files| {
            let mut watches = files.watches.iter_mut();
            let watch = watches.find(|watch| watch.id == self.id);
            let watch = watch.ok_or(Status::INVALID_HANDLE)?;
            watch.requests.push_back(Request {
                completion,
                buffer,
                size,
            });
            watch.answer(&mut files.ended);
            Ok(())
        })
    }

    /// Lo que se activa cuando cambia algo, si es una carpeta que se mira.
    pub fn changed(&self) -> Option<Arc<Event>> {
        let find = |files: &mut Files| {
            let watch = files.watches.iter().find(|watch| watch.id == self.id);
            Ok(watch.map(|watch| watch.done.clone()))
        };
        with_files(find).ok().flatten()
    }

    /// Anula las esperas de un proceso, o la que tenga ese `IO_STATUS_BLOCK`. Devuelve si
    /// había alguna.
    pub fn cancel(&self, process: &Process, io_status: u64) -> bool {
        let cancelled = with_files(|files| {
            let mut watches = files.watches.iter_mut();
            let Some(watch) = watches.find(|watch| watch.id == self.id) else {
                return Ok(false);
            };
            let before = files.ended.len();
            let mut kept = VecDeque::new();
            for request in core::mem::take(&mut watch.requests) {
                let Completion {
                    process: owner,
                    io_status: place,
                    ..
                } = &request.completion;
                if owner.id != process.id || io_status != 0 && *place != io_status {
                    kept.push_back(request);
                    continue;
                }
                files.ended.push(Ended {
                    request,
                    status: Status::CANCELLED,
                    data: Vec::new(),
                });
            }
            watch.requests = kept;
            Ok(files.ended.len() > before)
        });
        cancelled.unwrap_or(false)
    }
}
