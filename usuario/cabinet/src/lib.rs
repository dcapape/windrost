//! `cabinet.dll`: opening `.cab` files for programs that carry one inside. The program itself reads and writes,
//! through the functions that it gives (`FDICreate`). The format is that of `msiexec`.
//!
//! What is not here: making `.cab` files (`FCI`), those that continue in another one, and the functions that
//! compress loose data.

#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any function of Windows.
#![allow(clippy::missing_safety_doc)]

#[path = "../../msi/src/engine/cab.rs"]
mod cab;

use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_void};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ptr;

comun::numbers_above!(200);

comun::numbered! {
    FDICreate: FDICreate = 20;
    FDIIsCabinet: FDIIsCabinet = 21;
    FDICopy: FDICopy = 22;
    FDIDestroy: FDIDestroy = 23;
}

type Allocate = extern "C" fn(u32) -> *mut c_void;
type Free = extern "C" fn(*mut c_void);
type Open = extern "C" fn(*const c_char, i32, i32) -> isize;
type Transfer = extern "C" fn(isize, *mut c_void, u32) -> u32;
type Close = extern "C" fn(isize) -> i32;
type Move = extern "C" fn(isize, i32, i32) -> i32;
type Notify = extern "C" fn(i32, *mut Notification) -> isize;

/// `ERF`.
#[repr(C)]
pub struct Error {
    what: i32,
    of_the_program: i32,
    is_error: i32,
}

const CABINET_NOT_FOUND: i32 = 1;
const NOT_A_CABINET: i32 = 2;
const CORRUPT_CABINET: i32 = 4;
const USER_ABORT: i32 = 11;

pub struct Decompressor {
    read: Transfer,
    write: Transfer,
    close: Close,
    seek: Move,
    open: Open,
    error: *mut Error,
}

impl Decompressor {
    fn fail(&self, what: i32) -> i32 {
        if !self.error.is_null() {
            let error = Error {
                what,
                of_the_program: 0,
                is_error: 1,
            };
            // SAFETY: the one who created it keeps it.
            unsafe { self.error.write(error) };
        }
        0
    }
}

/// `FDICABINETINFO`.
#[repr(C)]
pub struct Information {
    size: i32,
    folders: u16,
    files: u16,
    set: u16,
    number: u16,
    has_reserved: i32,
    has_previous: i32,
    has_next: i32,
}

/// `FDINOTIFICATION`.
#[repr(C)]
pub struct Notification {
    size: i32,
    texts: [*const c_char; 3],
    data: *mut c_void,
    file: isize,
    date: u16,
    time: u16,
    attributes: u16,
    set: u16,
    cabinet: u16,
    folder: u16,
    error: i32,
}

/// The file of the program, which it knows how to read.
struct Source<'a> {
    of: &'a Decompressor,
    file: isize,
}

impl Read for Source<'_> {
    fn read(&mut self, target: &mut [u8]) -> io::Result<usize> {
        let size = target.len().min(i32::MAX as usize) as u32;
        match (self.of.read)(self.file, target.as_mut_ptr().cast(), size) {
            count if count <= size => Ok(count as usize),
            _ => Err(io::ErrorKind::Other.into()),
        }
    }
}

impl Seek for Source<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let (distance, from) = match to {
            SeekFrom::Start(at) => (at as i64, 0),
            SeekFrom::Current(distance) => (distance, 1),
            SeekFrom::End(distance) => (distance, 2),
        };
        let distance = i32::try_from(distance).map_err(io::Error::other)?;
        let at = (self.of.seek)(self.file, distance, from);
        u64::try_from(at).map_err(io::Error::other)
    }
}

fn information(source: &mut Source) -> io::Result<Information> {
    let mut header = [0; 36];
    source.read_exact(&mut header)?;
    let short = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
    let flags = i32::from(short(30));
    if !header.starts_with(b"MSCF") || short(24) != 0x103 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Information {
        size: (u32::from(short(8)) | u32::from(short(10)) << 16) as i32,
        folders: short(26),
        files: short(28),
        set: short(32),
        number: short(34),
        has_reserved: (flags & 4 != 0) as i32,
        has_previous: (flags & 1 != 0) as i32,
        has_next: (flags & 2 != 0) as i32,
    })
}

pub unsafe extern "C" fn FDICreate(
    _allocate: Option<Allocate>,
    _free: Option<Free>,
    open: Option<Open>,
    read: Option<Transfer>,
    write: Option<Transfer>,
    close: Option<Close>,
    seek: Option<Move>,
    _processor: i32,
    error: *mut Error,
) -> *mut Decompressor {
    let (Some(open), Some(read), Some(write), Some(close), Some(seek)) =
        (open, read, write, close, seek)
    else {
        return ptr::null_mut();
    };
    Box::into_raw(Box::new(Decompressor {
        read,
        write,
        close,
        seek,
        open,
        error,
    }))
}

pub unsafe extern "C" fn FDIDestroy(decompressor: *mut Decompressor) -> i32 {
    if decompressor.is_null() {
        return 0;
    }
    drop(unsafe { Box::from_raw(decompressor) });
    1
}

pub unsafe extern "C" fn FDIIsCabinet(
    decompressor: *const Decompressor,
    file: isize,
    target: *mut Information,
) -> i32 {
    let Some(of) = (unsafe { decompressor.as_ref() }) else {
        return 0;
    };
    match information(&mut Source { of, file }) {
        Ok(found) => {
            if !target.is_null() {
                unsafe { target.write(found) };
            }
            1
        }
        Err(_) => of.fail(NOT_A_CABINET),
    }
}

/// A file that the program has opened to write in it what comes out.
struct Target<'a> {
    of: &'a Decompressor,
    notify: Notify,
    notification: Notification,
    _name: CString,
    is_open: bool,
    stopped: &'a Cell<bool>,
}

impl Write for Target<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let size = data.len().min(1 << 15);
        let source = data.as_ptr().cast_mut().cast();
        match (self.of.write)(self.notification.file, source, size as u32) {
            count if count as usize == size => Ok(size),
            _ => Err(io::ErrorKind::WriteZero.into()),
        }
    }

    /// It is called once, when it is complete. The program closes it.
    fn flush(&mut self) -> io::Result<()> {
        const CLOSE: i32 = 3;
        self.is_open = false;
        match (self.notify)(CLOSE, &mut self.notification) {
            0 | -1 => {
                self.stopped.set(true);
                Err(io::ErrorKind::Interrupted.into())
            }
            _ => Ok(()),
        }
    }
}

impl Drop for Target<'_> {
    fn drop(&mut self) {
        if self.is_open {
            (self.of.close)(self.notification.file);
        }
    }
}

pub unsafe extern "C" fn FDICopy(
    decompressor: *const Decompressor,
    name: *const c_char,
    folder: *const c_char,
    _flags: i32,
    notify: Option<Notify>,
    _decrypt: *const c_void,
    data: *mut c_void,
) -> i32 {
    /// `_O_BINARY`, and `_S_IREAD`.
    const HOW: (i32, i32) = (0x8000, 0x100);
    const CABINET: i32 = 0;
    const COPY: i32 = 2;
    /// What is given instead of a file to stop.
    const STOP: isize = -1;
    let Some(of) = (unsafe { decompressor.as_ref() }) else {
        return 0;
    };
    let Some(notify) = notify.filter(|_| !name.is_null()) else {
        return of.fail(USER_ABORT);
    };
    let text = |text: *const c_char| match text.is_null() {
        true => &[][..],
        false => unsafe { CStr::from_ptr(text) }.to_bytes(),
    };
    let path = [text(folder), text(name)].concat();
    // Neither of the two had a zero inside.
    let path = CString::new(path).unwrap_or_default();
    let file = (of.open)(path.as_ptr(), HOW.0, HOW.1);
    if file == STOP {
        return of.fail(CABINET_NOT_FOUND);
    }
    let done = copy(
        of,
        file,
        folder,
        |kind, notification| {
            notification.data = data;
            match kind {
                true => notify(COPY, notification),
                false => notify(CABINET, notification),
            }
        },
        notify,
    );
    (of.close)(file);
    match done {
        Ok(()) => 1,
        Err(what) => of.fail(what),
    }
}

/// `ask` is told whether it is about a file or about the whole.
fn copy(
    of: &Decompressor,
    file: isize,
    folder: *const c_char,
    ask: impl Fn(bool, &mut Notification) -> isize,
    notify: Notify,
) -> Result<(), i32> {
    let mut source = Source { of, file };
    let whole = information(&mut source).map_err(|_| NOT_A_CABINET)?;
    source.rewind().map_err(|_| CORRUPT_CABINET)?;
    let empty = || Notification {
        size: 0,
        texts: [c"".as_ptr(), c"".as_ptr(), folder],
        data: ptr::null_mut(),
        file: 0,
        date: 0,
        time: 0,
        attributes: 0,
        set: whole.set,
        cabinet: whole.number,
        folder: 0,
        error: 0,
    };
    if ask(false, &mut empty()) == -1 {
        return Err(USER_ABORT);
    }
    let stopped = Cell::new(false);
    let mut cabinet = cab::Cabinet::open(source).map_err(|_| CORRUPT_CABINET)?;
    let done = cabinet.extract(
        |entry| {
            let name = CString::new(&*entry.stored_name).unwrap_or_default();
            let mut notification = Notification {
                size: entry.size as i32,
                texts: [name.as_ptr(), ptr::null(), ptr::null()],
                date: entry.date,
                time: entry.time,
                attributes: entry.attributes,
                ..empty()
            };
            match ask(true, &mut notification) {
                0 => Ok(None),
                -1 => {
                    stopped.set(true);
                    Err(io::ErrorKind::Interrupted.into())
                }
                target => {
                    notification.file = target;
                    // Whether it has to be run later, which hardly any file says.
                    const RUN: u16 = 0x40;
                    notification.size = (entry.attributes & RUN != 0) as i32;
                    notification.attributes &= !RUN;
                    Ok(Some(Target {
                        of,
                        notify,
                        notification,
                        _name: name,
                        is_open: true,
                        stopped: &stopped,
                    }))
                }
            }
        },
        |_| Ok(()),
    );
    done.map_err(|_| match stopped.get() {
        true => USER_ABORT,
        false => CORRUPT_CABINET,
    })
}
