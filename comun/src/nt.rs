//! Constantes y estructuras de la API nativa de Windows, según la documentación
//! pública de Microsoft (Windows SDK, `winternl.h`).

/// Números de las llamadas al sistema. En Windows cambian de una versión a otra
/// y solo los conoce `ntdll`, así que estos son propios de mi-os.
pub mod syscall {
    pub const TERMINATE_PROCESS: u32 = 0;
    pub const DISPLAY_STRING: u32 = 1;
    pub const WRITE_FILE: u32 = 2;
    pub const READ_FILE: u32 = 3;
    pub const CLOSE: u32 = 4;
    pub const ALLOCATE_VIRTUAL_MEMORY: u32 = 5;
    pub const FREE_VIRTUAL_MEMORY: u32 = 6;
    pub const PROTECT_VIRTUAL_MEMORY: u32 = 7;
    pub const CREATE_FILE: u32 = 8;
    pub const QUERY_INFORMATION_FILE: u32 = 9;
    pub const SET_INFORMATION_FILE: u32 = 10;
    pub const QUERY_DIRECTORY_FILE: u32 = 11;
    pub const CREATE_SECTION: u32 = 12;
    pub const MAP_VIEW_OF_SECTION: u32 = 13;
    pub const UNMAP_VIEW_OF_SECTION: u32 = 14;
    pub const DELAY_EXECUTION: u32 = 15;
    pub const YIELD_EXECUTION: u32 = 16;
    pub const QUERY_SYSTEM_TIME: u32 = 17;
    pub const QUERY_PERFORMANCE_COUNTER: u32 = 18;
    pub const QUERY_VOLUME_INFORMATION_FILE: u32 = 19;
}

/// Código `NTSTATUS`.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Status(pub u32);

impl Status {
    pub const SUCCESS: Self = Self(0);
    pub const IMAGE_NOT_AT_BASE: Self = Self(0x4000_0003);
    pub const DATATYPE_MISALIGNMENT: Self = Self(0x8000_0002);
    pub const BREAKPOINT: Self = Self(0x8000_0003);
    pub const SINGLE_STEP: Self = Self(0x8000_0004);
    pub const NO_MORE_FILES: Self = Self(0x8000_0006);
    pub const NOT_IMPLEMENTED: Self = Self(0xC000_0002);
    pub const INVALID_INFO_CLASS: Self = Self(0xC000_0003);
    pub const INFO_LENGTH_MISMATCH: Self = Self(0xC000_0004);
    pub const ACCESS_VIOLATION: Self = Self(0xC000_0005);
    pub const INVALID_HANDLE: Self = Self(0xC000_0008);
    pub const INVALID_PARAMETER: Self = Self(0xC000_000D);
    pub const NO_SUCH_FILE: Self = Self(0xC000_000F);
    pub const END_OF_FILE: Self = Self(0xC000_0011);
    pub const NO_MEMORY: Self = Self(0xC000_0017);
    pub const CONFLICTING_ADDRESSES: Self = Self(0xC000_0018);
    pub const INVALID_SYSTEM_SERVICE: Self = Self(0xC000_001C);
    pub const ILLEGAL_INSTRUCTION: Self = Self(0xC000_001D);
    pub const ACCESS_DENIED: Self = Self(0xC000_0022);
    pub const OBJECT_TYPE_MISMATCH: Self = Self(0xC000_0024);
    pub const NOT_COMMITTED: Self = Self(0xC000_002D);
    pub const OBJECT_NAME_INVALID: Self = Self(0xC000_0033);
    pub const OBJECT_NAME_NOT_FOUND: Self = Self(0xC000_0034);
    pub const OBJECT_NAME_COLLISION: Self = Self(0xC000_0035);
    pub const OBJECT_PATH_NOT_FOUND: Self = Self(0xC000_003A);
    pub const SHARING_VIOLATION: Self = Self(0xC000_0043);
    pub const INVALID_PAGE_PROTECTION: Self = Self(0xC000_0045);
    pub const DELETE_PENDING: Self = Self(0xC000_0056);
    pub const INVALID_IMAGE_FORMAT: Self = Self(0xC000_007B);
    pub const DISK_FULL: Self = Self(0xC000_007F);
    pub const ARRAY_BOUNDS_EXCEEDED: Self = Self(0xC000_008C);
    pub const FLOAT_INVALID_OPERATION: Self = Self(0xC000_0090);
    pub const INTEGER_DIVIDE_BY_ZERO: Self = Self(0xC000_0094);
    pub const INTEGER_OVERFLOW: Self = Self(0xC000_0095);
    pub const PRIVILEGED_INSTRUCTION: Self = Self(0xC000_0096);
    pub const FILE_IS_A_DIRECTORY: Self = Self(0xC000_00BA);
    pub const NOT_SUPPORTED: Self = Self(0xC000_00BB);
    pub const STACK_OVERFLOW: Self = Self(0xC000_00FD);
    pub const DIRECTORY_NOT_EMPTY: Self = Self(0xC000_0101);
    pub const FILE_CORRUPT: Self = Self(0xC000_0102);
    pub const NOT_A_DIRECTORY: Self = Self(0xC000_0103);
    pub const CANNOT_DELETE: Self = Self(0xC000_0121);
    pub const DLL_NOT_FOUND: Self = Self(0xC000_0135);
    pub const ENTRYPOINT_NOT_FOUND: Self = Self(0xC000_0139);
    pub const DLL_INIT_FAILED: Self = Self(0xC000_0142);
    pub const IO_DEVICE_ERROR: Self = Self(0xC000_0185);
    pub const STACK_BUFFER_OVERRUN: Self = Self(0xC000_0409);

    /// Éxito o información; los avisos y errores tienen el bit alto a uno.
    pub fn is_success(self) -> bool {
        (self.0 as i32) >= 0
    }

    pub fn ok(self) -> Result<Self, Self> {
        if self.is_success() {
            Ok(self)
        } else {
            Err(self)
        }
    }
}

/// Seudoidentificador del proceso actual.
pub const CURRENT_PROCESS: u64 = u64::MAX;

pub mod memory {
    pub const COMMIT: u32 = 0x1000;
    pub const RESERVE: u32 = 0x2000;
    pub const DECOMMIT: u32 = 0x4000;
    pub const RELEASE: u32 = 0x8000;

    pub const NO_ACCESS: u32 = 0x01;
    pub const READ_ONLY: u32 = 0x02;
    pub const READ_WRITE: u32 = 0x04;
    pub const EXECUTE: u32 = 0x10;
    pub const EXECUTE_READ: u32 = 0x20;
    pub const EXECUTE_READ_WRITE: u32 = 0x40;

    /// Atributo de sección: imagen ejecutable.
    pub const SEC_IMAGE: u32 = 0x0100_0000;
}

pub mod file {
    pub const READ_DATA: u32 = 0x0001;
    pub const WRITE_DATA: u32 = 0x0002;
    pub const APPEND_DATA: u32 = 0x0004;
    pub const READ_ATTRIBUTES: u32 = 0x0080;
    pub const WRITE_ATTRIBUTES: u32 = 0x0100;
    pub const DELETE: u32 = 0x0001_0000;
    pub const SYNCHRONIZE: u32 = 0x0010_0000;
    pub const GENERIC_ALL: u32 = 0x1000_0000;
    pub const GENERIC_WRITE: u32 = 0x4000_0000;
    pub const GENERIC_READ: u32 = 0x8000_0000;

    pub const SHARE_READ: u32 = 1;
    pub const SHARE_WRITE: u32 = 2;
    pub const SHARE_DELETE: u32 = 4;

    pub const SUPERSEDE: u32 = 0;
    pub const OPEN: u32 = 1;
    pub const CREATE: u32 = 2;
    pub const OPEN_IF: u32 = 3;
    pub const OVERWRITE: u32 = 4;
    pub const OVERWRITE_IF: u32 = 5;

    /// Resultado de abrir, en `IoStatus::information`.
    pub const SUPERSEDED: u64 = 0;
    pub const OPENED: u64 = 1;
    pub const CREATED: u64 = 2;
    pub const OVERWRITTEN: u64 = 3;

    pub const DIRECTORY_FILE: u32 = 0x0001;
    pub const SYNCHRONOUS: u32 = 0x0020;
    pub const NON_DIRECTORY_FILE: u32 = 0x0040;
    pub const DELETE_ON_CLOSE: u32 = 0x1000;

    pub const ATTRIBUTE_READ_ONLY: u32 = 0x01;
    pub const ATTRIBUTE_DIRECTORY: u32 = 0x10;
    pub const ATTRIBUTE_ARCHIVE: u32 = 0x20;
    pub const ATTRIBUTE_NORMAL: u32 = 0x80;

    // Clases de información.
    pub const DIRECTORY_INFORMATION: u32 = 1;
    pub const BASIC_INFORMATION: u32 = 4;
    pub const STANDARD_INFORMATION: u32 = 5;
    pub const DISPOSITION_INFORMATION: u32 = 13;
    pub const POSITION_INFORMATION: u32 = 14;
    pub const END_OF_FILE_INFORMATION: u32 = 20;
    /// Clase de volumen.
    pub const DEVICE_INFORMATION: u32 = 4;

    /// Posiciones especiales de `NtReadFile` y `NtWriteFile`.
    pub const AT_END: i64 = -1;
    pub const AT_CURRENT_POSITION: i64 = -2;

    pub const DEVICE_DISK: u32 = 0x07;
    pub const DEVICE_CONSOLE: u32 = 0x50;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnicodeString {
    /// En bytes, sin contar el nulo final.
    pub length: u16,
    pub maximum_length: u16,
    pub buffer: *mut u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ObjectAttributes {
    pub length: u32,
    pub root_directory: u64,
    pub object_name: *const UnicodeString,
    pub attributes: u32,
    pub security_descriptor: u64,
    pub security_quality_of_service: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct IoStatus {
    pub status: u64,
    pub information: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileBasicInformation {
    pub creation_time: i64,
    pub last_access_time: i64,
    pub last_write_time: i64,
    pub change_time: i64,
    pub attributes: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileStandardInformation {
    pub allocation_size: i64,
    pub end_of_file: i64,
    pub links: u32,
    pub delete_pending: u8,
    pub directory: u8,
    pub reserved: u16,
}

/// Va seguida del nombre, en UTF-16.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileDirectoryInformation {
    pub next_entry_offset: u32,
    pub file_index: u32,
    pub creation_time: i64,
    pub last_access_time: i64,
    pub last_write_time: i64,
    pub change_time: i64,
    pub end_of_file: i64,
    pub allocation_size: i64,
    pub attributes: u32,
    pub name_length: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DeviceInformation {
    pub device_type: u32,
    pub characteristics: u32,
}

/// Bloque de entorno del hilo; en modo usuario, GS apunta a él.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Teb {
    pub exception_list: u64,
    pub stack_base: u64,
    pub stack_limit: u64,
    pub reserved0: [u64; 3],
    pub self_pointer: u64,
    pub environment: u64,
    pub process_id: u64,
    pub thread_id: u64,
    pub rpc_handle: u64,
    pub tls_pointer: u64,
    pub peb: u64,
    pub last_error: u32,
}

/// Bloque de entorno del proceso.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Peb {
    pub flags: u64,
    pub mutant: u64,
    pub image_base: u64,
    pub loader_data: u64,
    pub parameters: *mut ProcessParameters,
    pub sub_system_data: u64,
    pub process_heap: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ProcessParameters {
    pub maximum_length: u32,
    pub length: u32,
    pub flags: u32,
    pub debug_flags: u32,
    pub console: u64,
    pub console_flags: u64,
    pub standard_input: u64,
    pub standard_output: u64,
    pub standard_error: u64,
    pub current_directory: UnicodeString,
    pub current_directory_handle: u64,
    pub dll_path: UnicodeString,
    pub image_path: UnicodeString,
    pub command_line: UnicodeString,
    pub environment: *mut u16,
}

// Posiciones que los programas de Windows dan por fijas.
const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(Teb, self_pointer) == 0x30);
    assert!(offset_of!(Teb, peb) == 0x60);
    assert!(offset_of!(Teb, last_error) == 0x68);
    assert!(offset_of!(Peb, image_base) == 0x10);
    assert!(offset_of!(Peb, process_heap) == 0x30);
    assert!(offset_of!(ProcessParameters, standard_output) == 0x28);
    assert!(offset_of!(ProcessParameters, command_line) == 0x70);
    assert!(offset_of!(ProcessParameters, environment) == 0x80);
    assert!(size_of::<FileDirectoryInformation>() == 64);
    assert!(size_of::<ObjectAttributes>() == 48);
};
