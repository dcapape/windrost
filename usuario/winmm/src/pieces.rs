//! Archivos hechos de trozos con nombre (RIFF), como los `.wav`: `mmio*`. Se leen y se
//! escriben los del disco y los que están en la memoria.

use alloc::boxed::Box;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        how: u32,
        attributes: u32,
        template: u64,
    ) -> u64;
    fn DeleteFileW(name: *const u16) -> i32;
    fn ReadFile(file: u64, target: *mut u8, count: u32, done: *mut u32, overlapped: u64) -> i32;
    fn SetFilePointer(file: u64, offset: i32, high: u64, from: u32) -> u32;
    fn WriteFile(file: u64, source: *const u8, count: u32, done: *mut u32, overlapped: u64) -> i32;
}

const FILE_NOT_FOUND: u32 = 257;
const CANNOT_CLOSE: u32 = 260;
const CANNOT_WRITE: u32 = 262;
const CANNOT_SEEK: u32 = 263;
const CHUNK_NOT_FOUND: u32 = 265;

const fn code(name: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*name)
}

/// `MMIOINFO`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Info {
    flags: u32,
    kind: u32,
    procedure: u64,
    error: u32,
    task: u64,
    size: i32,
    buffer: *mut u8,
    next: *mut u8,
    end_read: *mut u8,
    end_write: *mut u8,
    buffer_offset: i32,
    offset: i32,
    own: [u32; 3],
    reserved: [u32; 2],
    id: u64,
}

/// `MMCKINFO`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Piece {
    id: u32,
    size: u32,
    kind: u32,
    start: u32,
    flags: u32,
}

enum Source {
    Disk(u64),
    /// Dónde empieza, cuánto mide y por dónde va.
    Memory(*mut u8, i32, i32),
}

pub struct File {
    source: Source,
    info: Info,
}

impl File {
    unsafe fn read(&mut self, target: *mut u8, count: i32) -> i32 {
        // SAFETY: lo garantiza quien llama.
        unsafe {
            match &mut self.source {
                Source::Disk(file) => {
                    let mut done = 0;
                    match ReadFile(*file, target, count.max(0) as u32, &mut done, 0) {
                        0 => -1,
                        _ => done as i32,
                    }
                }
                Source::Memory(start, size, at) => {
                    let count = count.min(*size - *at).max(0);
                    target.copy_from_nonoverlapping(start.add(*at as usize), count as usize);
                    *at += count;
                    count
                }
            }
        }
    }

    unsafe fn write(&mut self, source: *const u8, count: i32) -> i32 {
        // SAFETY: lo garantiza quien llama.
        unsafe {
            match &mut self.source {
                Source::Disk(file) => {
                    let mut done = 0;
                    match WriteFile(*file, source, count.max(0) as u32, &mut done, 0) {
                        0 => -1,
                        _ => done as i32,
                    }
                }
                Source::Memory(start, size, at) => {
                    if count > *size - *at {
                        return -1;
                    }
                    start
                        .add(*at as usize)
                        .copy_from_nonoverlapping(source, count.max(0) as usize);
                    *at += count.max(0);
                    count
                }
            }
        }
    }

    fn seek(&mut self, offset: i32, from: u32) -> i32 {
        match &mut self.source {
            // SAFETY: el archivo está abierto.
            Source::Disk(file) => unsafe { SetFilePointer(*file, offset, 0, from) as i32 },
            Source::Memory(_, size, at) => {
                let start = [0, *at, *size].get(from as usize).copied();
                match start.and_then(|start| start.checked_add(offset)) {
                    Some(new) if (0..=*size).contains(&new) => {
                        *at = new;
                        new
                    }
                    _ => -1,
                }
            }
        }
    }
}

unsafe fn of<'a>(file: u64) -> Option<&'a mut File> {
    // SAFETY: quien llama da lo que devolvió `mmioOpen`, o nada.
    unsafe { (file as *mut File).as_mut() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioOpenW(name: *mut u16, info: *mut Info, flags: u32) -> u64 {
    const WRITE: u32 = 1;
    const READ_AND_WRITE: u32 = 2;
    const DELETE: u32 = 0x200;
    const CREATE: u32 = 0x1000;
    const EXISTS: u32 = 0x4000;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut own = match info.as_ref() {
            Some(info) => *info,
            None => core::mem::zeroed(),
        };
        let fail = |error: u32| {
            if let Some(info) = info.as_mut() {
                info.error = error;
            }
            0
        };
        let source = if name.is_null() {
            let in_memory = own.kind == code(b"MEM ") || own.kind == 0 && !own.buffer.is_null();
            match in_memory && !own.buffer.is_null() {
                true => Source::Memory(own.buffer, own.size, 0),
                // Un archivo ya abierto va en lo primero propio.
                false if own.own[0] != 0 => Source::Disk(own.own[0] as u64),
                false => return fail(FILE_NOT_FOUND),
            }
        } else {
            if flags & DELETE != 0 {
                return DeleteFileW(name) as u64;
            }
            const SHARE_ALL: u32 = 3;
            const CREATE_ALWAYS: u32 = 2;
            const OPEN_EXISTING: u32 = 3;
            let access = match flags & 3 {
                WRITE => 0x4000_0000,
                READ_AND_WRITE => 0xC000_0000,
                _ if flags & CREATE != 0 => 0xC000_0000,
                _ => 0x8000_0000,
            };
            let how = if flags & CREATE != 0 {
                CREATE_ALWAYS
            } else {
                OPEN_EXISTING
            };
            let file = CreateFileW(name, access, SHARE_ALL, 0, how, 0x80, 0);
            if file == u64::MAX {
                return fail(FILE_NOT_FOUND);
            }
            if flags & EXISTS != 0 {
                CloseHandle(file);
                return 1;
            }
            Source::Disk(file)
        };
        own.flags = flags;
        own.error = 0;
        if let Some(info) = info.as_mut() {
            info.error = 0;
        }
        Box::into_raw(Box::new(File { source, info: own })) as u64
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioOpenA(name: *mut u8, info: *mut Info, flags: u32) -> u64 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut wide = crate::text::wide(name);
        let name = match name.is_null() {
            true => ptr::null_mut(),
            false => wide.as_mut_ptr(),
        };
        mmioOpenW(name, info, flags)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioClose(file: u64, flags: u32) -> u32 {
    const KEEP_OPEN: u32 = 0x10;
    if file == 0 {
        return CANNOT_CLOSE;
    }
    // SAFETY: lo hizo `mmioOpen`, y no se vuelve a usar.
    unsafe {
        let file = Box::from_raw(file as *mut File);
        if let Source::Disk(handle) = file.source
            && flags & KEEP_OPEN == 0
        {
            CloseHandle(handle);
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioRead(file: u64, target: *mut u8, count: i32) -> i32 {
    unsafe { of(file).map_or(-1, |file| file.read(target, count)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioWrite(file: u64, source: *const u8, count: i32) -> i32 {
    unsafe { of(file).map_or(-1, |file| file.write(source, count)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioSeek(file: u64, offset: i32, from: i32) -> i32 {
    unsafe { of(file).map_or(-1, |file| file.seek(offset, from as u32)) }
}

/// Se escribe siempre directamente: no queda nada pendiente.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioFlush(file: u64, _flags: u32) -> u32 {
    match unsafe { of(file) } {
        Some(_) => 0,
        None => CANNOT_WRITE,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioGetInfo(file: u64, target: *mut Info, _: u32) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(file) = of(file) else {
            return super::INVALID_HANDLE;
        };
        file.info.offset = file.seek(0, 1);
        *target = file.info;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioSetInfo(file: u64, info: *const Info, _: u32) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(file) = of(file) else {
            return super::INVALID_HANDLE;
        };
        file.info = *info;
    }
    0
}

/// Busca un trozo por su nombre y se pone donde empieza su contenido.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioDescend(
    file: u64,
    piece: *mut Piece,
    parent: *const Piece,
    flags: u32,
) -> u32 {
    const FIND_CHUNK: u32 = 0x10;
    const FIND_RIFF: u32 = 0x20;
    const FIND_LIST: u32 = 0x40;
    const HEADER: i32 = 8;
    let is_group = |id: u32| id == code(b"RIFF") || id == code(b"LIST");
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(file) = of(file) else {
            return super::INVALID_HANDLE;
        };
        let piece = &mut *piece;
        let wanted = match flags {
            flags if flags & FIND_CHUNK != 0 => Some((piece.id, None)),
            flags if flags & FIND_RIFF != 0 => Some((code(b"RIFF"), Some(piece.kind))),
            flags if flags & FIND_LIST != 0 => Some((code(b"LIST"), Some(piece.kind))),
            _ => None,
        };
        let limit = parent
            .as_ref()
            .map(|parent| parent.start as i64 + parent.size as i64);
        loop {
            let at = file.seek(0, 1);
            if at < 0 {
                return CANNOT_SEEK;
            }
            if limit.is_some_and(|limit| at as i64 >= limit) {
                return CHUNK_NOT_FOUND;
            }
            let mut head = [0u32; 3];
            if file.read(head.as_mut_ptr().cast(), HEADER) != HEADER {
                return CHUNK_NOT_FOUND;
            }
            let mut found = Piece {
                id: head[0],
                size: head[1],
                kind: 0,
                start: (at + HEADER) as u32,
                flags: 0,
            };
            if is_group(found.id) {
                if file.read((&raw mut head[2]).cast(), 4) != 4 {
                    return CHUNK_NOT_FOUND;
                }
                found.kind = head[2];
            }
            let fits = match wanted {
                None => true,
                Some((id, kind)) => {
                    id == found.id && kind.is_none_or(|kind| kind == 0 || kind == found.kind)
                }
            };
            if fits {
                *piece = found;
                return 0;
            }
            // Los trozos ocupan siempre un número par de bytes.
            let next = found.start as i64 + found.size as i64 + (found.size & 1) as i64;
            if i32::try_from(next).map_or(-1, |next| file.seek(next, 0)) < 0 {
                return CHUNK_NOT_FOUND;
            }
        }
    }
}

const CHANGED: u32 = 0x1000_0000;

/// Sale de un trozo y se pone en el siguiente. Si se estaba escribiendo, apunta cuánto mide.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioAscend(file: u64, piece: *mut Piece, _: u32) -> u32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(file) = of(file) else {
            return super::INVALID_HANDLE;
        };
        let piece = &mut *piece;
        if piece.flags & CHANGED != 0 {
            let at = file.seek(0, 1);
            let size = (at - piece.start as i32).max(0) as u32;
            if size & 1 != 0 && file.write([0].as_ptr(), 1) != 1 {
                return CANNOT_WRITE;
            }
            if size != piece.size {
                piece.size = size;
                file.seek(piece.start as i32 - 4, 0);
                if file.write((&raw const size).cast(), 4) != 4 {
                    return CANNOT_WRITE;
                }
            }
            piece.flags &= !CHANGED;
        }
        let next = piece.start + piece.size + (piece.size & 1);
        match file.seek(next as i32, 0) {
            -1 => CANNOT_SEEK,
            _ => 0,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioCreateChunk(file: u64, piece: *mut Piece, flags: u32) -> u32 {
    const RIFF: u32 = 0x20;
    const LIST: u32 = 0x40;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(file) = of(file) else {
            return super::INVALID_HANDLE;
        };
        let piece = &mut *piece;
        if flags & (RIFF | LIST) != 0 {
            piece.id = code(if flags & RIFF != 0 { b"RIFF" } else { b"LIST" });
        }
        let at = file.seek(0, 1);
        if at < 0 {
            return CANNOT_SEEK;
        }
        piece.start = at as u32 + 8;
        piece.flags = CHANGED;
        let head = [piece.id, piece.size, piece.kind];
        let count = if flags & (RIFF | LIST) != 0 { 12 } else { 8 };
        match file.write(head.as_ptr().cast(), count) == count {
            true => 0,
            false => CANNOT_WRITE,
        }
    }
}

/// Cuatro letras en un número. Las que faltan son espacios.
fn four(letters: impl Iterator<Item = u8>, upper: bool) -> u32 {
    let mut name = [b' '; 4];
    for (slot, letter) in name.iter_mut().zip(letters) {
        *slot = if upper {
            letter.to_ascii_uppercase()
        } else {
            letter
        };
    }
    code(&name)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioStringToFOURCCA(text: *const u8, flags: u32) -> u32 {
    // SAFETY: el texto acaba en nulo.
    let letters = (0..4).map_while(|at| Some(unsafe { *text.add(at) }).filter(|&c| c != 0));
    four(letters, flags & 0x10 != 0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn mmioStringToFOURCCW(text: *const u16, flags: u32) -> u32 {
    // SAFETY: el texto acaba en nulo.
    let letters = (0..4).map_while(|at| Some(unsafe { *text.add(at) }).filter(|&c| c != 0));
    four(letters.map(|unit| unit as u8), flags & 0x10 != 0)
}

/// Pasa al siguiente trozo de lo que se lee por adelantado, que aquí no se hace.
#[unsafe(no_mangle)]
pub extern "system" fn mmioAdvance(_file: u64, _info: u64, _flags: u32) -> u32 {
    const UNBUFFERED: u32 = 266;
    UNBUFFERED
}
