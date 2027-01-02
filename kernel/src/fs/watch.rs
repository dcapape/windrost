//! Notifications of what changes in a folder. From the first time someone asks with a handle, what
//! happens is kept for it until it asks again.

use super::{Files, OpenFile, READ_ACCESS, Result};
use crate::pipe::Completion;
use crate::process::Process;
use crate::security;
use crate::wait::Event;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Status, file, integrity, notify};

/// What is kept without anyone reading it. If there is more, the answer is that everything has to
/// be looked at.
const MAX_STORED: usize = 64 * 1024;

/// What one of the open handles of a folder is waiting for.
pub struct Watch {
    id: u64,
    filter: u32,
    with_folders: bool,
    /// Who asked for it, who is not told about folders that it cannot list.
    who: security::Who,
    /// Size of the first buffer given for the notifications.
    room: usize,
    /// The notifications, already written the way the program wants them.
    stored: Vec<u8>,
    /// Where the last one starts.
    last: usize,
    /// Notifications have been lost.
    lost: bool,
    requests: VecDeque<Request>,
    done: Arc<Event>,
}

struct Request {
    completion: Completion,
    buffer: u64,
    size: usize,
}

/// A request that has finished. It is notified once the disk is no longer busy, because notifying
/// can wake someone else or drop the process, which closes its files.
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
        // If the process no longer has its memory there, there is nobody to tell.
        let _ = completion.finish(status, self.data.len() as u64);
    }
}

impl Watch {
    /// Whether it is that of an open handle.
    pub fn is_of(&self, id: u64) -> bool {
        self.id == id
    }

    fn store(&mut self, action: u32, name: &str) {
        const HEADER: usize = 12;
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut record = Vec::with_capacity(HEADER + name.len());
        for value in [0, action, name.len() as u32] {
            record.extend(value.to_le_bytes());
        }
        record.extend(name);
        // Writing many times in a row to a file is a single change.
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

    /// Answers whoever is waiting, if there is something to tell.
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

/// The folder of a path and the name.
fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('\\').unwrap_or(("", path))
}

impl Files {
    /// Something in a file has changed. `filter` tells what kind of change it is.
    pub fn note(&mut self, path: &str, action: u32, filter: u32) {
        for watch in &mut self.watches {
            let mut open = self.open.iter();
            let folder = open.find_map(|shared| {
                let handle = shared.handles.iter().find(|h| h.id == watch.id)?;
                Some(&shared.names[handle.name])
            });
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
            let (holder, _) = split(path);
            let is_listed = !name.contains('\\')
                || watch.who.level >= integrity::HIGH
                || watch.who.is_usual() && !self.permissions.has(holder)
                || self.letter != 'C'
                || self
                    .permissions
                    .granted(holder, true, watch.who.identity(), None)
                    & file::READ_DATA
                    != 0;
            if !is_listed {
                continue;
            }
            watch.store(action, name);
            watch.answer(&mut self.ended);
        }
    }

    /// It has appeared, disappeared or changed its name.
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
        if let Ok(path) = self.path(id) {
            self.note(&path, notify::MODIFIED, notify::SIZE | notify::LAST_WRITE);
        }
    }

    /// The handle used for watching is closed.
    pub fn stop_watching(&mut self, id: u64) {
        for watch in self.watches.extract_if(.., |watch| watch.id == id) {
            self.ended.extend(watch.end(Status::NOTIFY_CLEANUP));
        }
    }
}

impl Files {
    /// The drive is no longer there.
    pub fn stop_all_watching(&mut self) {
        for watch in core::mem::take(&mut self.watches) {
            self.ended.extend(watch.end(Status::NOTIFY_CLEANUP));
        }
    }
}

impl OpenFile {
    /// Asks for the next change in the folder. What to look for and where is set by the first call,
    /// as in Windows.
    pub fn watch(
        &self,
        mut completion: Completion,
        (buffer, size): (u64, usize),
        filter: u32,
        with_folders: bool,
    ) -> Result {
        self.require(READ_ACCESS)?;
        // The computer does not say what changes.
        if self.is_outside() {
            return Err(Status::INVALID_DEVICE_REQUEST);
        }
        if filter == 0 || filter & !notify::ALL != 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        let done = self.files(|files| {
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
                who: security::who(),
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
        self.files(|files| {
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

    /// What is signaled when something changes, if it is a watched folder.
    pub fn changed(&self) -> Option<Arc<Event>> {
        let find = |files: &mut Files| {
            let watch = files.watches.iter().find(|watch| watch.id == self.id);
            Ok(watch.map(|watch| watch.done.clone()))
        };
        self.files(find).ok().flatten()
    }

    /// Cancels the waits of a process, or the one with that `IO_STATUS_BLOCK`. Returns whether
    /// there was any.
    pub fn cancel(&self, process: &Process, io_status: u64) -> bool {
        let cancelled = self.files(|files| {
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
