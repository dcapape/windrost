//! Consultas de archivos que no necesitan una llamada propia al núcleo.

use crate::syscalls::{NtClose, NtCreateFile, NtQueryInformationFile};
use comun::nt::{
    FileBasicInformation, FileStandardInformation, IoStatus, ObjectAttributes, Status, file, link,
};
use core::ptr;

/// `FILE_STAT_INFORMATION`.
#[repr(C)]
struct Stat {
    identity: u64,
    created: i64,
    accessed: i64,
    written: i64,
    changed: i64,
    allocated: i64,
    size: i64,
    attributes: u32,
    reparse_tag: u32,
    links: u32,
    /// Lo que se puede hacer con él: aquí, siempre todo.
    access: u32,
}

/// Datos de un archivo por su nombre, sin que el programa lo abra. Solo `Stat`. De un enlace,
/// los del propio enlace.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtQueryInformationByName(
    attributes: *const ObjectAttributes,
    io: *mut IoStatus,
    buffer: *mut u8,
    length: u32,
    class: u32,
) -> Status {
    const STAT: u32 = 68;
    const FULL_ACCESS: u32 = 0x1F_01FF;
    if class != STAT {
        return Status::INVALID_INFO_CLASS;
    }
    if (length as usize) < size_of::<Stat>() {
        return Status::INFO_LENGTH_MISMATCH;
    }
    let mut handle = 0;
    let mut state = IoStatus::default();
    let access = file::READ_ATTRIBUTES | file::SYNCHRONIZE;
    let share = file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE;
    // SAFETY: los punteros son de quien llama o de aquí, y valen durante cada llamada.
    unsafe {
        let status = NtCreateFile(
            &mut handle,
            access,
            attributes,
            &mut state,
            ptr::null(),
            0,
            share,
            file::OPEN,
            file::OPEN_REPARSE_POINT,
            0,
            0,
        );
        if status.ok().is_err() {
            return status;
        }
        let query = |target: *mut u8, size: usize, class| {
            let mut state = IoStatus::default();
            NtQueryInformationFile(handle, &mut state, target, size as u32, class).ok()
        };
        let mut basic = FileBasicInformation::default();
        let mut standard = FileStandardInformation::default();
        let mut identity = 0_u64;
        let result = query(
            (&raw mut basic).cast(),
            size_of_val(&basic),
            file::BASIC_INFORMATION,
        )
        .and_then(|_| {
            let size = size_of_val(&standard);
            let class = file::STANDARD_INFORMATION;
            query((&raw mut standard).cast(), size, class)
        })
        .and_then(|_| {
            let class = file::IDENTITY_INFORMATION;
            query((&raw mut identity).cast(), 8, class)
        });
        NtClose(handle);
        if let Err(status) = result {
            return status;
        }
        buffer.cast::<Stat>().write_unaligned(Stat {
            identity,
            created: basic.creation_time,
            accessed: basic.last_access_time,
            written: basic.last_write_time,
            changed: basic.change_time,
            allocated: standard.allocation_size,
            size: standard.end_of_file,
            attributes: basic.attributes,
            reparse_tag: match basic.attributes & file::ATTRIBUTE_REPARSE_POINT {
                0 => 0,
                _ => link::TAG,
            },
            links: standard.links,
            access: FULL_ACCESS,
        });
        *io = IoStatus {
            status: 0,
            information: size_of::<Stat>() as u64,
        };
    }
    Status::SUCCESS
}

/// Aún no se cuenta nada de los objetos.
#[unsafe(no_mangle)]
pub extern "system" fn NtQueryObject(_: u64, _: u32, _: u64, _: u32, _: u64) -> Status {
    Status::INVALID_INFO_CLASS
}
