//! Constants and structures of the Windows native API, according to Microsoft's public
//! documentation (Windows SDK, `winternl.h`).

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};

/// System call numbers. On Windows they change from one version to another and only `ntdll` knows
/// them, so these are specific to windrost.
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
    pub const CREATE_THREAD: u32 = 20;
    pub const TERMINATE_THREAD: u32 = 21;
    pub const RESUME_THREAD: u32 = 22;
    pub const QUERY_INFORMATION_THREAD: u32 = 23;
    pub const QUERY_INFORMATION_PROCESS: u32 = 24;
    pub const WAIT_FOR_SINGLE_OBJECT: u32 = 25;
    pub const WAIT_FOR_MULTIPLE_OBJECTS: u32 = 26;
    pub const CREATE_EVENT: u32 = 27;
    pub const SET_EVENT: u32 = 28;
    pub const RESET_EVENT: u32 = 29;
    pub const CREATE_MUTANT: u32 = 30;
    pub const RELEASE_MUTANT: u32 = 31;
    pub const CREATE_SEMAPHORE: u32 = 32;
    pub const RELEASE_SEMAPHORE: u32 = 33;
    pub const DUPLICATE_OBJECT: u32 = 34;
    pub const QUERY_VIRTUAL_MEMORY: u32 = 35;
    pub const WAIT_ON_ADDRESS: u32 = 36;
    pub const WAKE_BY_ADDRESS: u32 = 37;
    pub const CONTINUE: u32 = 38;
    pub const RAISE_EXCEPTION: u32 = 39;
    pub const CREATE_USER_PROCESS: u32 = 40;
    pub const CONSOLE_CONTROL: u32 = 41;
    pub const SET_INFORMATION_OBJECT: u32 = 42;
    pub const OPEN_OBJECT: u32 = 43;
    pub const CREATE_PIPE: u32 = 44;
    pub const FS_CONTROL_FILE: u32 = 45;
    pub const CREATE_NAMED_PIPE: u32 = 46;
    pub const CANCEL_IO: u32 = 47;
    pub const QUEUE_APC: u32 = 48;
    pub const TAKE_APC: u32 = 49;
    pub const CREATE_IO_COMPLETION: u32 = 50;
    pub const SET_IO_COMPLETION: u32 = 51;
    pub const REMOVE_IO_COMPLETION: u32 = 52;
    pub const RESUME_PROCESS: u32 = 53;
    pub const DEVICE_IO_CONTROL: u32 = 54;
    pub const SHUTDOWN_SYSTEM: u32 = 55;
    pub const QUERY_SYSTEM_INFORMATION: u32 = 56;
    pub const OPEN_PROCESS: u32 = 57;
    pub const READ_VIRTUAL_MEMORY: u32 = 58;
    pub const FLUSH_BUFFERS_FILE: u32 = 59;

    // Network. On Windows these are commands to the `afd` driver.
    pub const NETWORK_INFORMATION: u32 = 60;
    pub const CREATE_SOCKET: u32 = 61;
    pub const BIND_SOCKET: u32 = 62;
    pub const CONNECT_SOCKET: u32 = 63;
    pub const SEND_SOCKET: u32 = 64;
    pub const RECEIVE_SOCKET: u32 = 65;
    pub const FINISH_SOCKET: u32 = 66;
    pub const QUERY_SOCKET: u32 = 67;

    pub const SET_INFORMATION_THREAD: u32 = 68;
    pub const SET_INFORMATION_PROCESS: u32 = 69;
    pub const OPEN_THREAD: u32 = 71;
    pub const SUSPEND_THREAD: u32 = 72;
    pub const SUSPEND_PROCESS: u32 = 73;
    pub const GET_CONTEXT_THREAD: u32 = 74;
    pub const CREATE_TIMER: u32 = 75;
    pub const SET_TIMER: u32 = 76;
    pub const CANCEL_TIMER: u32 = 77;
    pub const WRITE_VIRTUAL_MEMORY: u32 = 78;
    pub const NOTIFY_CHANGE_DIRECTORY_FILE: u32 = 79;
    pub const LISTEN_SOCKET: u32 = 80;
    pub const ACCEPT_SOCKET: u32 = 81;
    pub const START_SOCKET: u32 = 82;
    pub const CANCEL_THREAD_IO: u32 = 83;
    pub const SET_SOCKET: u32 = 84;

    // Trabajos.
    pub const CREATE_JOB_OBJECT: u32 = 85;
    pub const ASSIGN_PROCESS_TO_JOB_OBJECT: u32 = 86;
    pub const SET_INFORMATION_JOB_OBJECT: u32 = 87;
    pub const QUERY_INFORMATION_JOB_OBJECT: u32 = 88;
    pub const TERMINATE_JOB_OBJECT: u32 = 89;
    pub const IS_PROCESS_IN_JOB: u32 = 90;

    pub const FLUSH_VIRTUAL_MEMORY: u32 = 91;
    pub const SET_SYSTEM_TIME: u32 = 92;
    pub const SET_NETWORK: u32 = 93;
    // The firewall. On Windows, requests to a service.
    pub const QUERY_FIREWALL: u32 = 120;
    pub const SET_FIREWALL: u32 = 121;

    // Sound. On Windows these are requests to the drivers and to the audio service.
    pub const CREATE_SOUND: u32 = 94;
    pub const WRITE_SOUND: u32 = 95;
    pub const CONTROL_SOUND: u32 = 96;
    pub const QUERY_SOUND: u32 = 97;
    pub const LIST_SOUND: u32 = 98;
    pub const CREATE_RECORDING: u32 = 102;
    pub const READ_SOUND: u32 = 103;

    pub const NETWORK_COUNTERS: u32 = 122;

    pub const CREATE_PAGING_FILE: u32 = 123;

    pub const COMPARE_OBJECTS: u32 = 126;
    pub const CREATE_WAIT_PACKET: u32 = 127;
    pub const ASSOCIATE_WAIT_PACKET: u32 = 128;
    pub const CANCEL_WAIT_PACKET: u32 = 129;
    pub const QUERY_IO_COMPLETION: u32 = 130;
    pub const QUERY_EA_FILE: u32 = 131;
    pub const SET_EA_FILE: u32 = 132;
    pub const SET_VOLUME_INFORMATION_FILE: u32 = 133;

    pub const LOCK_FILE: u32 = 140;
    pub const UNLOCK_FILE: u32 = 141;
    /// Specific to windrost: what is known about an object (`comun::nt::state`).
    pub const QUERY_STATE: u32 = 142;
    pub const LOCK_VIRTUAL_MEMORY: u32 = 143;
    pub const UNLOCK_VIRTUAL_MEMORY: u32 = 144;
    pub const GET_WRITE_WATCH: u32 = 145;
    pub const RESET_WRITE_WATCH: u32 = 146;
    pub const NEXT_PROCESS: u32 = 147;
    pub const NEXT_THREAD: u32 = 148;
    pub const READ_FILE_SCATTER: u32 = 149;
    pub const WRITE_FILE_GATHER: u32 = 150;
    /// Specific to windrost: folders of objects, links and the like.
    pub const CREATE_EXTRA: u32 = 151;
    pub const OBJECT_CONTROL: u32 = 152;
    pub const SET_CONTEXT_THREAD: u32 = 153;
    pub const ALERT_THREAD: u32 = 154;
    /// (operation of `lpc::operation`, port, *structure)
    pub const PORT_CONTROL: u32 = 155;
    /// (operation of `memory::physical`, process, *count or count, *numbers, *addresses)
    pub const PHYSICAL_PAGES: u32 = 156;
    /// What `transaction::operation` says.
    pub const TRANSACTION_CONTROL: u32 = 157;
    pub const TRACE: u32 = 158;
    pub const FIRMWARE_VARIABLE: u32 = 159;
    pub const PROFILE: u32 = 160;
    pub const QUEUE_SPECIAL_APC: u32 = 161;
    /// What `notification::operation` says.
    pub const NOTIFICATION: u32 = 162;

    // Bluetooth. On Windows, also requests to its driver.
    pub const CONTROL_BLUETOOTH: u32 = 99;
    pub const QUERY_BLUETOOTH: u32 = 100;
    pub const LIST_BLUETOOTH: u32 = 101;

    // Wifi. On Windows, also requests to its driver.
    pub const CONTROL_WIFI: u32 = 105;
    pub const QUERY_WIFI: u32 = 106;
    pub const LIST_WIFI: u32 = 107;
    pub const WAIT_WIFI: u32 = 108;

    pub const TOKEN_CONTROL: u32 = 104;
    pub const SECURITY_CONTROL: u32 = 109;
    pub const REDIRECTOR_CONTROL: u32 = 124;
    /// Specific to windrost: the drivers (`comun::driver`).
    pub const DRIVER_CONTROL: u32 = 125;

    // Ventanas.
    pub const WINDOW_CONTROL: u32 = 70;
}

/// `NTSTATUS` code.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Status(pub u32);

impl Status {
    pub const SUCCESS: Self = Self(0);
    pub const SOME_NOT_MAPPED: Self = Self(0x107);
    /// A wait has ended to serve pending calls of the thread.
    pub const USER_APC: Self = Self(0xC0);
    pub const TIMEOUT: Self = Self(0x102);
    pub const PENDING: Self = Self(0x103);
    /// The folder being watched has been closed.
    pub const NOTIFY_CLEANUP: Self = Self(0x10B);
    /// Something has changed, but it is not known what: the whole folder has to be examined.
    pub const NOTIFY_ENUM_DIR: Self = Self(0x10C);
    pub const OBJECT_NAME_EXISTS: Self = Self(0x4000_0000);
    pub const IMAGE_NOT_AT_BASE: Self = Self(0x4000_0003);
    pub const DATATYPE_MISALIGNMENT: Self = Self(0x8000_0002);
    pub const BREAKPOINT: Self = Self(0x8000_0003);
    pub const SINGLE_STEP: Self = Self(0x8000_0004);
    /// There was more data than would fit.
    pub const BUFFER_OVERFLOW: Self = Self(0x8000_0005);
    pub const NO_MORE_FILES: Self = Self(0x8000_0006);
    pub const UNSUCCESSFUL: Self = Self(0xC000_0001);
    pub const NOT_IMPLEMENTED: Self = Self(0xC000_0002);
    pub const INVALID_INFO_CLASS: Self = Self(0xC000_0003);
    pub const INFO_LENGTH_MISMATCH: Self = Self(0xC000_0004);
    pub const ACCESS_VIOLATION: Self = Self(0xC000_0005);
    pub const INVALID_HANDLE: Self = Self(0xC000_0008);
    pub const PARTIAL_COPY: Self = Self(0x8000_000D);
    pub const INVALID_CID: Self = Self(0xC000_000B);
    pub const INVALID_PARAMETER: Self = Self(0xC000_000D);
    pub const NO_SUCH_FILE: Self = Self(0xC000_000F);
    pub const UNRECOGNIZED_VOLUME: Self = Self(0xC000_014F);
    pub const END_OF_FILE: Self = Self(0xC000_0011);
    pub const NO_MEMORY: Self = Self(0xC000_0017);
    /// Two handles of different objects.
    pub const NOT_SAME_OBJECT: Self = Self(0xC000_01AC);
    pub const NOT_MAPPED_VIEW: Self = Self(0xC000_0019);
    /// A section cannot be viewed in a piece like that.
    pub const INVALID_VIEW_SIZE: Self = Self(0xC000_001F);
    pub const SECTION_TOO_BIG: Self = Self(0xC000_0040);
    pub const EXTENDED_NOT_SUPPORTED: Self = Self(0xC000_004F);
    pub const EXTENDED_TOO_LARGE: Self = Self(0xC000_0050);
    pub const NONEXISTENT_EXTENDED: Self = Self(0xC000_0051);
    pub const NO_EXTENDED_ON_FILE: Self = Self(0xC000_0052);
    pub const NO_MORE_EXTENDED: Self = Self(0x8000_0012);
    pub const INVALID_EXTENDED_NAME: Self = Self(0x8000_0013);
    pub const EXTENDED_LIST_INCONSISTENT: Self = Self(0x8000_0014);
    pub const INVALID_VOLUME_LABEL: Self = Self(0xC000_0086);
    pub const SECTION_NOT_IMAGE: Self = Self(0xC000_0049);
    /// The section does not allow those permissions.
    pub const SECTION_PROTECTION: Self = Self(0xC000_004E);
    pub const MAPPED_FILE_SIZE_ZERO: Self = Self(0xC000_011E);
    pub const MAPPED_ALIGNMENT: Self = Self(0xC000_0220);
    /// Some program has it in its memory.
    pub const USER_MAPPED_FILE: Self = Self(0xC000_0243);
    pub const IN_PAGE_ERROR: Self = Self(0xC000_0006);
    pub const CONFLICTING_ADDRESSES: Self = Self(0xC000_0018);
    pub const INVALID_SYSTEM_SERVICE: Self = Self(0xC000_001C);
    pub const INVALID_DEVICE_REQUEST: Self = Self(0xC000_0010);
    pub const ILLEGAL_INSTRUCTION: Self = Self(0xC000_001D);
    pub const ACCESS_DENIED: Self = Self(0xC000_0022);
    pub const PRIVILEGE_NOT_HELD: Self = Self(0xC000_0061);
    pub const NO_TOKEN: Self = Self(0xC000_007C);
    pub const NO_SUCH_LOGON_SESSION: Self = Self(0xC000_005F);
    pub const QUOTA_EXCEEDED: Self = Self(0xC000_0044);
    pub const COMMITMENT_LIMIT: Self = Self(0xC000_012D);
    pub const PROCESS_NOT_IN_JOB: Self = Self(0x0000_0123);
    pub const PROCESS_IN_JOB: Self = Self(0x0000_0124);
    pub const OBJECT_TYPE_MISMATCH: Self = Self(0xC000_0024);
    pub const NOT_COMMITTED: Self = Self(0xC000_002D);
    pub const OBJECT_NAME_INVALID: Self = Self(0xC000_0033);
    pub const OBJECT_NAME_NOT_FOUND: Self = Self(0xC000_0034);
    pub const OBJECT_NAME_COLLISION: Self = Self(0xC000_0035);
    pub const OBJECT_PATH_NOT_FOUND: Self = Self(0xC000_003A);
    pub const SHARING_VIOLATION: Self = Self(0xC000_0043);
    pub const INVALID_PAGE_PROTECTION: Self = Self(0xC000_0045);
    pub const DELETE_PENDING: Self = Self(0xC000_0056);
    pub const INVALID_OWNER: Self = Self(0xC000_005A);
    pub const INVALID_ACL: Self = Self(0xC000_0077);
    pub const INVALID_SID: Self = Self(0xC000_0078);
    pub const INVALID_SECURITY_DESCRIPTOR: Self = Self(0xC000_0079);
    pub const MUTANT_NOT_OWNED: Self = Self(0xC000_0046);
    pub const PROCESS_IS_TERMINATING: Self = Self(0xC000_010A);
    pub const SEMAPHORE_LIMIT_EXCEEDED: Self = Self(0xC000_0047);
    pub const SUSPEND_COUNT_EXCEEDED: Self = Self(0xC000_004A);
    pub const THREAD_IS_TERMINATING: Self = Self(0xC000_004B);
    pub const INVALID_IMAGE_FORMAT: Self = Self(0xC000_007B);
    pub const DISK_FULL: Self = Self(0xC000_007F);
    pub const ARRAY_BOUNDS_EXCEEDED: Self = Self(0xC000_008C);
    pub const FLOAT_INVALID_OPERATION: Self = Self(0xC000_0090);
    pub const INTEGER_DIVIDE_BY_ZERO: Self = Self(0xC000_0094);
    pub const INTEGER_OVERFLOW: Self = Self(0xC000_0095);
    pub const PRIVILEGED_INSTRUCTION: Self = Self(0xC000_0096);
    pub const FILE_IS_A_DIRECTORY: Self = Self(0xC000_00BA);
    pub const BUFFER_TOO_SMALL: Self = Self(0xC000_0023);
    pub const NOT_SUPPORTED: Self = Self(0xC000_00BB);
    pub const INSTANCE_NOT_AVAILABLE: Self = Self(0xC000_00AB);
    pub const PIPE_NOT_AVAILABLE: Self = Self(0xC000_00AC);
    pub const INVALID_PIPE_STATE: Self = Self(0xC000_00AD);
    pub const PIPE_BUSY: Self = Self(0xC000_00AE);
    pub const ILLEGAL_FUNCTION: Self = Self(0xC000_00AF);
    pub const PIPE_DISCONNECTED: Self = Self(0xC000_00B0);
    pub const PIPE_CLOSING: Self = Self(0xC000_00B1);
    pub const PIPE_CONNECTED: Self = Self(0xC000_00B2);
    pub const PIPE_LISTENING: Self = Self(0xC000_00B3);
    pub const INVALID_READ_MODE: Self = Self(0xC000_00B4);
    pub const PIPE_EMPTY: Self = Self(0xC000_00D9);
    pub const NOT_FOUND: Self = Self(0xC000_0225);
    pub const MEDIA_WRITE_PROTECTED: Self = Self(0xC000_00A2);
    pub const VARIABLE_NOT_FOUND: Self = Self(0xC000_0100);
    pub const WMI_GUID_NOT_FOUND: Self = Self(0xC000_0295);
    pub const WMI_INSTANCE_NOT_FOUND: Self = Self(0xC000_0296);
    pub const CANCELLED: Self = Self(0xC000_0120);
    pub const PIPE_BROKEN: Self = Self(0xC000_014B);
    pub const CONTROL_C_EXIT: Self = Self(0xC000_013A);
    /// That of the programs that end because someone signs out.
    pub const SIGNED_OUT: Self = Self(0x4001_0004);
    pub const STACK_OVERFLOW: Self = Self(0xC000_00FD);
    pub const DIRECTORY_NOT_EMPTY: Self = Self(0xC000_0101);
    pub const NOT_A_REPARSE_POINT: Self = Self(0xC000_0275);
    pub const REPARSE_DATA_INVALID: Self = Self(0xC000_0278);
    pub const REPARSE_POINT_NOT_RESOLVED: Self = Self(0xC000_0280);
    pub const FILE_CORRUPT: Self = Self(0xC000_0102);
    pub const DEVICE_BUSY: Self = Self(0x8000_0011);
    pub const NO_SUCH_DEVICE: Self = Self(0xC000_000E);
    pub const DEVICE_NOT_CONNECTED: Self = Self(0xC000_009D);
    pub const DEVICE_DATA_ERROR: Self = Self(0xC000_009C);
    pub const TOO_MANY_LINKS: Self = Self(0xC000_0265);
    pub const NOT_SAME_DEVICE: Self = Self(0xC000_00D4);
    pub const FILE_LOCK_CONFLICT: Self = Self(0xC000_0054);
    pub const NOT_LOCKED: Self = Self(0xC000_002A);
    pub const LOCK_NOT_GRANTED: Self = Self(0xC000_0055);
    pub const RANGE_NOT_LOCKED: Self = Self(0xC000_007E);
    pub const NAME_TOO_LONG: Self = Self(0xC000_0106);
    pub const NOT_A_DIRECTORY: Self = Self(0xC000_0103);
    pub const CANNOT_DELETE: Self = Self(0xC000_0121);
    pub const DLL_NOT_FOUND: Self = Self(0xC000_0135);
    pub const INVALID_DEVICE_STATE: Self = Self(0xC000_0184);
    pub const ENTRYPOINT_NOT_FOUND: Self = Self(0xC000_0139);
    pub const DLL_INIT_FAILED: Self = Self(0xC000_0142);
    pub const IO_DEVICE_ERROR: Self = Self(0xC000_0185);
    pub const IO_TIMEOUT: Self = Self(0xC000_00B5);
    pub const INVALID_BUFFER_SIZE: Self = Self(0xC000_0206);
    pub const INVALID_ADDRESS_COMPONENT: Self = Self(0xC000_0207);
    pub const ADDRESS_ALREADY_EXISTS: Self = Self(0xC000_020A);
    pub const CONNECTION_DISCONNECTED: Self = Self(0xC000_020C);
    pub const CONNECTION_RESET: Self = Self(0xC000_020D);
    pub const CONNECTION_REFUSED: Self = Self(0xC000_0236);
    pub const CONNECTION_INVALID: Self = Self(0xC000_023A);
    pub const CONNECTION_ACTIVE: Self = Self(0xC000_023B);
    /// The computer has not been found, or it does not answer.
    pub const BAD_NETWORK_PATH: Self = Self(0xC000_00BE);
    /// It has nothing shared with that name.
    pub const BAD_NETWORK_NAME: Self = Self(0xC000_00CC);
    pub const NETWORK_ACCESS_DENIED: Self = Self(0xC000_00CA);
    pub const LOGON_FAILURE: Self = Self(0xC000_006D);
    pub const ACCOUNT_RESTRICTION: Self = Self(0xC000_006E);
    pub const NETWORK_UNREACHABLE: Self = Self(0xC000_023C);
    pub const PORT_UNREACHABLE: Self = Self(0xC000_023F);
    pub const CONNECTION_ABORTED: Self = Self(0xC000_0241);
    pub const STACK_BUFFER_OVERRUN: Self = Self(0xC000_0409);
    pub const HOPLIMIT_EXCEEDED: Self = Self(0xC000_A012);
    /// A driver is not going to finish with a request yet.
    pub const MORE_PROCESSING_REQUIRED: Self = Self(0xC000_0016);
    pub const DEVICE_NOT_READY: Self = Self(0xC000_00A3);
    pub const INSUFFICIENT_RESOURCES: Self = Self(0xC000_009A);
    pub const IMAGE_ALREADY_LOADED: Self = Self(0xC000_010E);
    pub const DRIVER_UNABLE_TO_LOAD: Self = Self(0xC000_026C);
    pub const DRIVER_ORDINAL_NOT_FOUND: Self = Self(0xC000_0262);
    /// It uses a function that is not there.
    pub const DRIVER_ENTRYPOINT_NOT_FOUND: Self = Self(0xC000_0263);
    pub const DRIVER_FAILED_PRIOR_UNLOAD: Self = Self(0xC000_038E);
    pub const NO_MORE_ENTRIES: Self = Self(0x8000_001A);
    pub const RETRY: Self = Self(0xC000_022D);
    pub const ALERTED: Self = Self(0x0000_0101);

    /// Success or information; warnings and errors have the high bit set.
    pub fn is_success(self) -> bool {
        (self.0 as i32) >= 0
    }

    /// A real error: with a warning, the operation has been done.
    pub fn is_failure(self) -> bool {
        self.0 >> 30 == 3
    }

    pub fn ok(self) -> Result<Self, Self> {
        if self.is_success() {
            Ok(self)
        } else {
            Err(self)
        }
    }
}

/// What is asked of `NtShutdownSystem`.
pub mod power {
    /// Leave everything ready for power-off. windrost also powers off.
    pub const STOP: u32 = 0;
    pub const REBOOT: u32 = 1;
    pub const OFF: u32 = 2;
    /// Only the programs of whoever has signed in end.
    pub const SIGN_OUT: u32 = 3;
}

/// Types of named object, for `OPEN_OBJECT`.
/// What `QUERY_STATE` can be asked: (handle, what, *four numbers, *text, bytes, *needed).
pub mod state {
    /// Any object: the rights of the handle, how many handles it has and its attributes. The text is
    /// its name.
    pub const OBJECT: u32 = 0;
    /// The text is the name of its type.
    pub const TYPE: u32 = 1;
    /// Whether it turns itself off, and whether it is active.
    pub const EVENT: u32 = 2;
    /// How many times it can still be taken without waiting, whether this thread has it, whether it
    /// was abandoned and which thread has it.
    pub const MUTANT: u32 = 3;
    /// The counter and its maximum.
    pub const SEMAPHORE: u32 = 4;
    /// How long is left, in units of 100 ns, and whether it is active.
    pub const TIMER: u32 = 5;
    /// The attributes and the size.
    pub const SECTION: u32 = 6;
    /// The headers of the program of a section, instead of a text.
    pub const IMAGE: u32 = 7;
}

pub mod object {
    pub const EVENT: u32 = 0;
    pub const MUTANT: u32 = 1;
    pub const SEMAPHORE: u32 = 2;
    pub const TIMER: u32 = 3;
    pub const JOB: u32 = 4;
    pub const SECTION: u32 = 5;
    pub const IO_COMPLETION: u32 = 6;
    pub const DIRECTORY: u32 = 7;
    pub const SYMBOLIC_LINK: u32 = 8;
    pub const KEYED_EVENT: u32 = 9;
    pub const RESERVE: u32 = 10;
    /// A folder that is found by who can enter it.
    pub const NAMESPACE: u32 = 11;
    pub const MAILSLOT: u32 = 12;
    pub const MAILSLOT_SENDER: u32 = 13;
    /// Its data is a byte: whether what is being debugged ends with it.
    pub const DEBUG: u32 = 14;
    /// Its data is `lpc::Options`.
    pub const PORT: u32 = 15;
    pub const TRANSACTION: u32 = 16;
    pub const TRANSACTION_MANAGER: u32 = 17;
    pub const RESOURCE_MANAGER: u32 = 18;
    pub const ENLISTMENT: u32 = 19;
    /// One only for the registry.
    pub const REGISTRY_TRANSACTION: u32 = 20;
    pub const TRACE_PROVIDER: u32 = 21;
    pub const TRACE_READER: u32 = 22;
    pub const PROFILE: u32 = 23;
    /// A whole drive, as `\\.\D:`.
    pub const VOLUME: u32 = 24;
    /// Attribute of `ObjectAttributes`: child processes receive it.
    pub const INHERIT: u32 = 2;
}

/// What `NtObjectControl` does, which takes an object and up to four more arguments.
pub mod control {
    /// (index, *text, bytes, *needed): a name and its type, separated by a zero.
    pub const LIST_DIRECTORY: u32 = 0;
    /// (zero, *text, bytes, *needed): where a link leads.
    pub const READ_LINK: u32 = 1;
    /// (key, 1 to release and 2 if calls can interrupt it, *timeout)
    pub const MEET: u32 = 2;
    /// (whether it stays without anyone having it open)
    pub const MAKE_PERMANENT: u32 = 3;
    /// Instead of the object, a component: (level, whether it is shown)
    pub const SET_FILTER: u32 = 4;
    /// (level). It answers with one or zero.
    pub const QUERY_FILTER: u32 = 5;
    pub const DELETE_NAMESPACE: u32 = 6;
    /// Instead of the object, how much the time advances in each tick, or zero for it to be right.
    pub const SET_CLOCK_RATE: u32 = 7;
    /// Instead of the object, where its handle goes: (*attributes, largest message, *timeout, options
    /// in the low half and capacity in the high one)
    pub const CREATE_MAILSLOT: u32 = 8;
    /// (process): the debug object gets what happens in it.
    pub const DEBUG_PROCESS: u32 = 9;
    /// (process): it stops getting it.
    pub const LEAVE_PROCESS: u32 = 10;
    /// (*what happens, whether calls can interrupt it, *timeout)
    pub const WAIT_DEBUG_EVENT: u32 = 11;
    /// (*who, status)
    pub const ANSWER_DEBUG_EVENT: u32 = 12;
    /// (whether what is being debugged ends with it)
    pub const SET_DEBUG_FLAGS: u32 = 13;
    /// Instead of the object, the most bytes that the cache of the disk may take up.
    pub const LIMIT_FILE_CACHE: u32 = 14;
    /// The cache of the disk gives back all its memory.
    pub const EMPTY_FILE_CACHE: u32 = 15;
    /// Instead of the object, where its handle goes: (0 for the event of when there is little memory, and
    /// 1 for that of when there is plenty)
    pub const MEMORY_EVENT: u32 = 16;
}

/// `DBGUI_WAIT_STATE_CHANGE`: something that has happened in a program that is being debugged.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct StateChange {
    /// One of the constants.
    pub state: u32,
    pub fill: u32,
    pub who: ClientId,
    /// What each one says.
    pub data: [u64; 20],
}

impl StateChange {
    pub const NEW_THREAD: u32 = 2;
    pub const NEW_PROCESS: u32 = 3;
    pub const THREAD_ENDS: u32 = 4;
    pub const PROCESS_ENDS: u32 = 5;
    pub const EXCEPTION: u32 = 6;
    pub const BREAKPOINT: u32 = 7;
    pub const STEP: u32 = 8;
    pub const NEW_IMAGE: u32 = 9;
    pub const IMAGE_LEAVES: u32 = 10;
}

/// What a debugger answers.
pub mod answer {
    use super::Status;

    pub const HANDLED: Status = Status(0x1_0001);
    pub const CONTINUE: Status = Status(0x1_0002);
    pub const LATER: Status = Status(0x4001_0001);
    pub const END_THREAD: Status = Status(0x4001_0003);
    pub const END_PROCESS: Status = Status(0x4001_0004);
    pub const NOT_HANDLED: Status = Status(0x8001_0001);
}

/// Integrity levels, the last number of their `S-1-16-…`.
pub mod integrity {
    pub const LOW: u32 = 0x1000;
    pub const MEDIUM: u32 = 0x2000;
    /// What Windows gives to a program with `uiAccess`, such as the on-screen keyboard: what it fakes
    /// reaches the windows of an administrator, and those of `MEDIUM` cannot tell it what to do. For the
    /// rest it is like them.
    pub const UI_ACCESS: u32 = 0x2100;
    pub const HIGH: u32 = 0x3000;
    pub const SYSTEM: u32 = 0x4000;
}

/// What a handle lets its owner do.
pub mod rights {
    pub const READ_CONTROL: u32 = 0x2_0000;
    pub const SYNCHRONIZE: u32 = 0x10_0000;
    /// Seeing and changing what is noted about it. It takes a privilege.
    pub const SYSTEM_SECURITY: u32 = 0x0100_0000;
    pub const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    pub const GENERIC_ALL: u32 = 1 << 28;
    pub const GENERIC_EXECUTE: u32 = 1 << 29;
    pub const GENERIC_WRITE: u32 = 1 << 30;
    pub const GENERIC_READ: u32 = 1 << 31;
    pub const GENERIC: u32 = 0xF << 28;
    /// Those of whoever creates an object.
    pub const EVERYTHING: u32 = u32::MAX;

    pub mod process {
        pub const TERMINATE: u32 = 1;
        pub const CREATE_THREAD: u32 = 2;
        pub const MEMORY: u32 = 8;
        pub const READ_MEMORY: u32 = 0x10;
        pub const WRITE_MEMORY: u32 = 0x20;
        pub const DUPLICATE_HANDLES: u32 = 0x40;
        pub const CREATE_PROCESS: u32 = 0x80;
        pub const SET_QUOTA: u32 = 0x100;
        pub const SET: u32 = 0x200;
        pub const QUERY: u32 = 0x400;
        pub const SUSPEND: u32 = 0x800;
        pub const QUERY_LIMITED: u32 = 0x1000;
        pub const SET_LIMITED: u32 = 0x2000;
    }

    pub mod thread {
        pub const TERMINATE: u32 = 1;
        pub const SUSPEND: u32 = 2;
        pub const GET_CONTEXT: u32 = 8;
        pub const SET_CONTEXT: u32 = 0x10;
        pub const SET: u32 = 0x20;
        pub const QUERY: u32 = 0x40;
        pub const SET_TOKEN: u32 = 0x80;
        pub const SET_LIMITED: u32 = 0x400;
        pub const QUERY_LIMITED: u32 = 0x800;
    }

    pub mod token {
        pub const ASSIGN: u32 = 1;
        pub const DUPLICATE: u32 = 2;
        pub const IMPERSONATE: u32 = 4;
        pub const QUERY: u32 = 8;
        pub const ADJUST_PRIVILEGES: u32 = 0x20;
        pub const ADJUST_DEFAULT: u32 = 0x80;
    }

    pub mod job {
        pub const ASSIGN: u32 = 1;
        pub const SET: u32 = 2;
        pub const QUERY: u32 = 4;
        pub const TERMINATE: u32 = 8;
    }

    /// Changing the state of an event, of a semaphore or of a timer.
    pub const MODIFY: u32 = 2;

    pub mod section {
        pub const WRITE: u32 = 2;
        pub const READ: u32 = 4;
    }
}

/// Operations of `TOKEN_CONTROL`, specific to windrost. The first argument is the operation, and the
/// second, the object.
pub mod token {
    /// (process, access, *token)
    pub const OPEN_PROCESS: u32 = 0;
    /// (thread, access, *token). Fails if the thread has not taken any.
    pub const OPEN_THREAD: u32 = 1;
    /// (token, access, *copy)
    pub const DUPLICATE: u32 = 2;
    /// (token, *level)
    pub const GET_LEVEL: u32 = 3;
    /// (token, level). It can only go down.
    pub const SET_LEVEL: u32 = 4;
    /// (thread, token or zero for that of its process)
    pub const SET_THREAD: u32 = 5;
    /// (token, 0, *token). The other one of the user: that of an administrator for one of those
    /// that have fewer rights, which is only for looking at it, or the other way round.
    pub const LINKED: u32 = 6;

    /// (token, *two numbers: the privileges that it has and those that are on, a bit for each, and one
    /// if it is to adjust them, for which being able to adjust them is enough).
    pub const PRIVILEGES: u32 = 7;
    /// (token, *three numbers: which ones to turn on, to turn off and to take away).
    pub const ADJUST_PRIVILEGES: u32 = 8;

    /// (token, *`Confinement`, *token). Another one like it, but of a program that is confined.
    pub const CONFINE: u32 = 9;
    /// (token, *data, *size). What `access::Confined` reads; nothing if it is not confined.
    pub const CONFINED: u32 = 10;

    /// (token, *data, *size). Whose it is: a number of eight bytes, which is that of its session, its
    /// user and its groups, one after another.
    pub const IDENTITY: u32 = 11;
    /// (*`Account`, access, *token). That of an account, only for the programs of the system.
    pub const CREATE: u32 = 12;
    /// (token, or zero for nobody). Whose the desktop is from now on. Only for the programs of the
    /// system.
    pub const SET_SESSION: u32 = 13;
    /// (0, *data, *size). Its identifier, or nothing if nobody has signed in.
    pub const SESSION: u32 = 14;
    /// (level, 0, *token). That of whoever has signed in, only for the programs of the system.
    pub const SESSION_TOKEN: u32 = 15;
    /// (one of `boot`, value). What the programs that turn the computer on say, only for those of
    /// the system.
    pub const BOOT: u32 = 16;
    /// (number of a session, *number). Whether some credentials of it are still open. Only for the
    /// programs of the system.
    pub const IS_OPEN: u32 = 17;

    /// Whose the credentials that are going to be made are.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Account {
        pub user: u64,
        /// The identifiers of its groups, one after another.
        pub groups: u64,
        pub groups_size: u32,
        pub level: u32,
        /// The privileges that the local policy gives it, a bit for each, or all ones for those of
        /// its level.
        pub rights: u64,
    }

    /// What a program is confined to. The capabilities are `SID_AND_ATTRIBUTES`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Confinement {
        pub package: u64,
        pub capabilities: u64,
        pub capability_count: u32,
        /// It does not belong to the group of all of them either, only to that of the most confined.
        pub is_less: u32,
        /// Handles that the token keeps open.
        pub handles: u64,
        pub handle_count: u32,
        pub access: u32,
    }

    /// Handles that nobody has to open.
    pub const OF_PROCESS: u64 = -4_i64 as u64;
    pub const OF_THREAD: u64 = -5_i64 as u64;
    pub const IN_USE: u64 = -6_i64 as u64;
}

/// Operations of `SECURITY_CONTROL`, specific to windrost. The first argument is the operation, and the
/// second, the file.
pub mod security {
    /// (file, which parts, *descriptor, size, *needed). In a single block, with positions instead
    /// of pointers.
    pub const QUERY: u32 = 0;
    /// (file, which parts, *descriptor). In any of the two forms.
    pub const SET: u32 = 1;
    /// (*block, size, *needed). Waits for the next thing to note in the security log, which is
    /// what `comun::audit` says. Only for `services.exe`.
    pub const NEXT_NOTE: u32 = 2;
    /// (*block, size). What this program has done with a key, for the same log. The kernel says who
    /// it is, and `services.exe` whether it had to be noted.
    pub const NOTE_KEY: u32 = 3;
}

/// What a sound stream is told, or the card if there is no handle.
pub mod sound {
    /// Frames per second. Each one has two 16-bit samples, left and right.
    pub const RATE: u32 = 48_000;
    /// The volume that leaves the sound as it is, on each side.
    pub const FULL: u32 = 1 << 16;

    pub const START: u32 = 0;
    pub const STOP: u32 = 1;
    /// Forgets what was queued and counts from zero.
    pub const RESET: u32 = 2;
    /// The left one in the lower half and the right one in the upper half.
    pub const VOLUME: u32 = 3;
    /// Only for the card.
    pub const MUTE: u32 = 4;
    /// The event that is set each time some of the sound of a stream is taken, or none.
    pub const EVENT: u32 = 5;
    /// Volume of all the streams of a process, equal on both sides, and whether it is muted. The
    /// process goes in the lower half and the value in the upper half.
    pub const PROCESS_VOLUME: u32 = 6;
    pub const PROCESS_MUTE: u32 = 7;
    /// Whether both sides of the card sound the same.
    pub const MONO: u32 = 8;
}

/// The sound of a process: how it is and how loud.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SoundSession {
    pub process: u32,
    pub is_active: u32,
    pub is_muted: u32,
    pub volume: u32,
}

/// State of a sound stream or of the card.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct SoundInformation {
    pub is_present: u32,
    pub is_running: u32,
    pub is_muted: u32,
    /// Frames that fit, and those that are waiting.
    pub capacity: u32,
    pub queued: u32,
    pub volume: [u32; 2],
    /// Frames already heard.
    pub position: u64,
    /// When, in units of the performance counter.
    pub time: i64,
    /// Only of the card.
    pub is_mono: u32,
    pub can_record: u32,
}

/// What the Bluetooth radio or one of the devices is told, and how they are.
pub mod bluetooth {
    // Of the radio. The value says whether, or for how many milliseconds a search lasts.
    pub const POWER: u32 = 0;
    pub const DISCOVERABLE: u32 = 1;
    pub const CONNECTABLE: u32 = 2;
    pub const SEARCH: u32 = 3;
    // Of a device. All of them return right away: how it goes is seen in its state.
    pub const PAIR: u32 = 4;
    pub const CONNECT: u32 = 5;
    pub const DISCONNECT: u32 = 6;
    pub const REMOVE: u32 = 7;
    pub const ANSWER_NO: u32 = 8;
    pub const ANSWER_YES: u32 = 9;
    pub const ANSWER_NUMBER: u32 = 10;
    /// The text goes apart.
    pub const ANSWER_PIN: u32 = 11;

    // How the radio is.
    pub const OFF: u32 = 0;
    pub const STARTING: u32 = 1;
    pub const ON: u32 = 2;
    /// It does not answer. It is tried again every now and then.
    pub const BROKEN: u32 = 3;

    // What is asked of the user.
    /// Whether the number is the same one that the device shows.
    pub const COMPARE: u32 = 1;
    /// Whether the device can pair.
    pub const CONSENT: u32 = 2;
    pub const TYPE_PIN: u32 = 3;
    /// The six digits that the device shows.
    pub const TYPE_NUMBER: u32 = 4;
    /// Nothing: the number has to be typed in the device.
    pub const SHOW: u32 = 5;

    // How a device is.
    /// It is one of low energy.
    pub const LOW: u32 = 1 << 0;
    pub const PAIRED: u32 = 1 << 1;
    pub const CONNECTED: u32 = 1 << 2;
    /// What it has is being used.
    pub const WORKING: u32 = 1 << 3;
    /// It is pairing or connecting.
    pub const BUSY: u32 = 1 << 4;

    // Why something did not work. The low ones are those of the specification.
    pub const NOT_THERE: u32 = 0x04;
    pub const WRONG_KEY: u32 = 0x05;
    /// The device no longer remembers that it was paired.
    pub const FORGOTTEN: u32 = 0x06;
    pub const NO_ANSWER: u32 = 0x08;
    pub const NOT_ALLOWED: u32 = 0x18;
    /// Nothing that it has can be used here.
    pub const NOTHING_TO_USE: u32 = 0xF0;
    pub const NOT_WORKING: u32 = 0xF1;
    pub const CANCELLED: u32 = 0xF2;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BluetoothInformation {
    pub is_present: u32,
    pub power: u32,
    pub is_discoverable: u32,
    pub is_connectable: u32,
    pub is_searching: u32,
    pub maker: u16,
    pub subversion: u16,
    pub address: u64,
    /// What is being asked of the user, or zero, with a number of its own.
    pub question: u32,
    pub serial: u32,
    pub asker: u64,
    pub number: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BluetoothDevice {
    pub address: u64,
    /// The one with which it is seen, if it is one of those that change, or zero.
    pub air: u64,
    /// When it was seen and used for the last time, as the time of a file, or zero.
    pub seen: i64,
    pub used: i64,
    pub class: u32,
    pub flags: u32,
    pub trouble: u32,
    pub appearance: u16,
    pub service_count: u16,
    pub services: [u16; 32],
    pub name_size: u32,
    pub name: [u8; 248],
}

impl Default for BluetoothDevice {
    fn default() -> Self {
        Self {
            address: 0,
            air: 0,
            seen: 0,
            used: 0,
            class: 0,
            flags: 0,
            trouble: 0,
            appearance: 0,
            service_count: 0,
            services: [0; 32],
            name_size: 0,
            name: [0; 248],
        }
    }
}

/// What the wifi card is told, how it is and what happens in it. Only the service (`wlansvc.exe`) uses
/// all of this: it has the passwords. The programs talk to it.
pub mod wifi {
    // The value says whether.
    pub const POWER: u32 = 0;
    /// The data are the name of a hidden network, or nothing.
    pub const SCAN: u32 = 1;
    /// The data are a `WifiJoin`.
    pub const JOIN: u32 = 2;
    /// The value has the step and, in the high half, the status.
    pub const PROVE: u32 = 3;
    pub const PROVED: u32 = 4;
    pub const SEND_KEY_MESSAGE: u32 = 5;
    /// The data are a `WifiKey`.
    pub const INSTALL: u32 = 6;
    pub const OPEN: u32 = 7;
    /// The value is the reason, one of the low ones.
    pub const LEAVE: u32 = 8;
    /// The most that the data can take up.
    pub const LONGEST: usize = 2048;

    // How the card is.
    pub const OUT: u32 = 0;
    /// Showing that the password is known.
    pub const PROVING: u32 = 1;
    /// Asking to come in.
    pub const ASKING: u32 = 2;
    /// In, but without keys.
    pub const WAITING: u32 = 3;
    pub const CONNECTED: u32 = 4;

    // What happens.
    pub const SCANNED: u32 = 1;
    /// `a` is the step and `b` the status.
    pub const PROOF: u32 = 2;
    pub const ENTERED: u32 = 3;
    pub const KEY_MESSAGE: u32 = 4;
    pub const JOINED: u32 = 5;
    /// `a` is the reason and `b` the number that the network has given, if it has given one.
    pub const LEFT: u32 = 6;
    /// It has been turned on or off.
    pub const SWITCHED: u32 = 7;

    // Why it has left.
    pub const ASKED: u32 = 0;
    pub const SILENT: u32 = 1;
    pub const REFUSED: u32 = 2;
    pub const PUT_OUT: u32 = 3;
    pub const WRONG_PASSWORD: u32 = 4;
    pub const WITHOUT_KEYS: u32 = 5;
    pub const CHANGED: u32 = 6;
    pub const LOST: u32 = 7;

    // How a network is protected.
    pub const IS_OPEN: u32 = 0;
    pub const IS_PASSWORD: u32 = 1;
    pub const IS_PASSWORD_SHA256: u32 = 2;
    pub const IS_SAE: u32 = 3;
    pub const IS_ENHANCED: u32 = 4;
    pub const IS_COMPANY: u32 = 5;
    pub const IS_OLD: u32 = 6;
    pub const IS_UNKNOWN: u32 = 7;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct WifiInformation {
    pub is_present: u32,
    pub is_on: u32,
    pub state: u32,
    pub is_scanning: u32,
    pub mac: [u8; 6],
    /// The one that it is in, or that it is coming into.
    pub network: [u8; 6],
    /// The card cannot do WPA3, or protect the management frames.
    /// It does if it is 1. With 2, it is not known, and it is better to come in another way.
    pub lacks_proof: u32,
    pub lacks_protection: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WifiNetwork {
    pub mac: [u8; 6],
    /// 0, 1 and 2 are those of 2.4, 5 and 6 GHz.
    pub band: u8,
    pub channel: u8,
    pub kind: u32,
    /// In dBm.
    pub signal: i32,
    pub abilities: u16,
    pub interval: u16,
    /// How long ago it was heard, in milliseconds.
    pub age: u32,
    pub name_size: u32,
    pub name: [u8; 32],
    pub elements_size: u32,
    /// Whole. If they do not fit, those of the security are there anyway.
    pub elements: [u8; 1024],
}

impl Default for WifiNetwork {
    fn default() -> Self {
        Self {
            mac: [0; 6],
            band: 0,
            channel: 0,
            kind: 0,
            signal: 0,
            abilities: 0,
            interval: 0,
            age: 0,
            name_size: 0,
            name: [0; 32],
            elements_size: 0,
            elements: [0; 1024],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WifiJoin {
    pub mac: [u8; 6],
    /// It has WPA3, whose messages go first.
    pub has_proof: u8,
    /// Zero in an open one.
    pub asked_size: u8,
    pub asked: [u8; 64],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WifiKey {
    /// Between both, of everyone, and of the orders for everyone.
    pub kind: u8,
    pub number: u8,
    pub key: [u8; 16],
    pub sequence: [u8; 6],
    /// It is of TKIP, and then this is with what its frames are signed.
    pub is_old: u8,
    pub signing: [u8; 16],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct WifiEvent {
    pub kind: u32,
    pub a: u32,
    pub b: u32,
    pub size: u32,
    pub data: [u8; wifi::LONGEST],
}

/// Jobs: groups of processes with common limits.
pub mod job {
    use super::IoCounters;

    // Information classes.
    pub const ACCOUNTING: u32 = 1;
    pub const BASIC_LIMITS: u32 = 2;
    pub const PROCESSES: u32 = 3;
    pub const INTERFACE: u32 = 4;
    pub const END_OF_TIME: u32 = 6;
    pub const PORT: u32 = 7;
    pub const ACCOUNTING_AND_IO: u32 = 8;
    pub const EXTENDED_LIMITS: u32 = 9;
    pub const PROCESSOR_RATE: u32 = 15;

    // Limits.
    pub const PROCESS_TIME: u32 = 0x2;
    pub const JOB_TIME: u32 = 0x4;
    pub const ACTIVE: u32 = 0x8;
    pub const AFFINITY: u32 = 0x10;
    pub const PRIORITY: u32 = 0x20;
    pub const PROCESS_MEMORY: u32 = 0x100;
    pub const JOB_MEMORY: u32 = 0x200;
    pub const BREAKAWAY: u32 = 0x800;
    pub const SILENT_BREAKAWAY: u32 = 0x1000;
    pub const KILL_ON_CLOSE: u32 = 0x2000;
    /// The ones accepted by each of the two ways of giving them.
    pub const BASIC_FLAGS: u32 = 0xFF;
    pub const EXTENDED_FLAGS: u32 = 0x7FFF;

    // What it does not let its processes do.
    pub const NO_READ_CLIPBOARD: u32 = 0x2;
    pub const NO_WRITE_CLIPBOARD: u32 = 0x4;
    pub const NO_EXIT_WINDOWS: u32 = 0x80;
    pub const INTERFACE_FLAGS: u32 = 0xFF;

    // CPU sharing.
    pub const RATE_ENABLED: u32 = 0x1;
    pub const RATE_WEIGHT: u32 = 0x2;
    pub const RATE_HARD: u32 = 0x4;
    pub const RATE_TELLS: u32 = 0x8;
    pub const RATE_RANGE: u32 = 0x10;

    // Notifications on the port.
    pub const MESSAGE_JOB_TIME: u32 = 1;
    pub const MESSAGE_PROCESS_TIME: u32 = 2;
    pub const MESSAGE_ACTIVE_LIMIT: u32 = 3;
    pub const MESSAGE_EMPTY: u32 = 4;
    pub const MESSAGE_NEW: u32 = 6;
    pub const MESSAGE_ENDED: u32 = 7;
    pub const MESSAGE_FAILED: u32 = 8;
    pub const MESSAGE_PROCESS_MEMORY: u32 = 9;
    pub const MESSAGE_JOB_MEMORY: u32 = 10;

    /// `JOBOBJECT_BASIC_AND_IO_ACCOUNTING_INFORMATION`. Without the I/O part it is the other one.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Accounting {
        pub user: i64,
        pub kernel: i64,
        pub period_user: i64,
        pub period_kernel: i64,
        pub faults: u32,
        pub total: u32,
        pub active: u32,
        pub terminated: u32,
        pub io: IoCounters,
    }

    pub const ACCOUNTING_SIZE: usize = 48;

    /// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, which starts like the basic one.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Limits {
        /// In units of 100 ns.
        pub process_time: i64,
        pub job_time: i64,
        pub flags: u32,
        pub padding: u32,
        pub minimum_working_set: u64,
        pub maximum_working_set: u64,
        pub active: u32,
        pub padding2: u32,
        pub affinity: u64,
        /// One from `priority`. In Win32 the numbers are different.
        pub priority: u32,
        pub scheduling: u32,
        pub io: IoCounters,
        pub process_memory: u64,
        pub job_memory: u64,
        pub peak_process: u64,
        pub peak_job: u64,
    }

    pub const BASIC_LIMITS_SIZE: usize = 64;

    const _: () = {
        assert!(size_of::<Accounting>() == 96);
        assert!(size_of::<Limits>() == 144);
    };
}

/// What `ws2_32` and the kernel share.
pub mod network {
    // What is asked of `NtSetNetwork`.
    /// Uses the settings that go with it.
    pub const SET: u32 = 0;
    /// Asks the DHCP server again.
    pub const RENEW: u32 = 1;
    /// Gives back the address it had given, and does not ask for another one until told to.
    pub const RELEASE: u32 = 2;
    // Of these, a `StaticRoute` goes with them.
    pub const ADD_ROUTE: u32 = 3;
    /// The same, with one that was saved: its router may not be within reach yet.
    pub const KEEP_ROUTE: u32 = 4;
    /// Those to that network. Without a router, whichever it is.
    pub const REMOVE_ROUTE: u32 = 5;
    /// Changes the metric.
    pub const CHANGE_ROUTE: u32 = 6;
    /// Of which kind the network is. A `Category` goes with it.
    pub const SET_CATEGORY: u32 = 7;

    pub const TCP: u32 = 1;
    pub const UDP: u32 = 2;
    /// ICMP echoes. The port of the other endpoint is the echo number, and four bytes go before the
    /// data: when sending, how many hops it may pass through and zeros; when receiving, the type,
    /// the code and how many hops the reply had left.
    pub const ECHO: u32 = 3;
    pub const ECHO_HEADER: usize = 4;
    /// The packets of one protocol, which goes after the class; with zero, those of all of them.
    pub const RAW: u32 = 4;
    pub const PROTOCOL_SHIFT: u32 = 16;

    /// State of a socket: it can be read, or sent to, without waiting.
    pub const READABLE: u32 = 1;
    pub const WRITABLE: u32 = 2;

    /// Added to the socket class to make it IPv6.
    pub const LONG: u32 = 0x100;

    // What is changed with `NtSetSocket`.
    /// With a zero, an IPv6 one also works for IPv4.
    pub const ONLY_LONG: u32 = 1;
    /// Receive what is sent to a group, or stop doing so.
    pub const JOIN: u32 = 2;
    pub const LEAVE: u32 = 3;
    /// How many hops what is sent may pass through, to a single host and to a group.
    pub const HOPS: u32 = 4;
    pub const GROUP_HOPS: u32 = 5;
    /// What is sent to a group also reaches the members on this machine.
    pub const GROUP_RETURNS: u32 = 6;
    /// It may not be fragmented along the way.
    pub const WHOLE: u32 = 7;
    /// In a `RAW` one, the program supplies the IP header.
    pub const OWN_HEADER: u32 = 8;
    /// In a `RAW` one, it receives everything that passes through the network card.
    pub const WATCH: u32 = 9;
    /// Reading gives an error if the answer to what was sent was that nobody is listening there, or
    /// that it expired along the way.
    pub const NOBODY_FAILS: u32 = 10;
    pub const FAR_FAILS: u32 = 11;
    /// With each message, tells which address it was sent to, and how many more hops it could pass
    /// through.
    pub const TELLS_PLACE: u32 = 12;
    pub const TELLS_HOPS: u32 = 13;
    /// Drops the connection it had, and can make another one.
    pub const REUSE: u32 = 14;

    /// The number of the network card, which goes with the addresses that are only valid on its
    /// network.
    pub const CARD: u32 = 2;
    // How the card is.
    pub const IS_WIRELESS: u16 = 1;
    /// It is in no network.
    pub const IS_DOWN: u16 = 2;
    /// The network is one of those that are trusted. Until someone says it, it is a public one.
    pub const IS_PRIVATE: u16 = 4;
    /// Someone has said of which kind it is.
    pub const IS_RECOGNIZED: u16 = 8;

    /// Read option: leaves the data where it is.
    pub const PEEK: u32 = 1;
    /// And that an `Arrival` is given instead of an `Endpoint`.
    pub const DETAILS: u32 = 2;

    // What can be left pending on a socket.
    pub const RECEIVE: u32 = 1;
    pub const SEND: u32 = 2;
    pub const ACCEPT: u32 = 3;
    pub const CONNECT: u32 = 4;
    /// The program has already done it on its own: only its completion is announced. `data_length`
    /// holds what it has transferred, and `local_length` how it ended.
    pub const FINISHED: u32 = 5;
}

/// An operation that can be left pending on a socket.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SocketRequest {
    /// The pieces, like `WSABUF`: their size and where they are. When accepting there is one, where
    /// the first data goes and, after it, the two addresses.
    pub buffers: u64,
    pub count: u32,
    /// `PEEK`.
    pub options: u32,
    /// With whom, when sending a datagram and when connecting; or zero.
    pub to: u64,
    /// When receiving, where to leave who sends it, as a `sockaddr_in`, and its size; or zero.
    pub from: u64,
    pub from_length: u64,
    /// When accepting, the socket that takes the connection, how many bytes of its data are
    /// expected and how much is reserved for the first address.
    pub socket: u64,
    pub data_length: u32,
    pub local_length: u32,
    /// When receiving, where to leave the control data, as in `WSAMSG`; or zero.
    pub control: u64,
}

/// Who a message comes from, and what the socket has asked to know about it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Arrival {
    pub from: Endpoint,
    /// How many bytes of `control` are valid.
    pub length: u32,
    /// Varios `WSACMSGHDR`.
    pub control: [u8; Self::MOST],
}

impl Arrival {
    pub const MOST: usize = 64;
}

impl Default for Arrival {
    fn default() -> Self {
        Self {
            from: Endpoint::default(),
            length: 0,
            control: [0; Self::MOST],
        }
    }
}

/// The variable that the programs opened by the kernel have, and that `kernel32` removes. The
/// kernel knows nothing about the registry, so there they still lack the variables saved in it.
pub const FIRST_PROGRAM: &str = "MI_OS_FIRST";

/// A computer of this network and its card.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Neighbor {
    pub address: [u8; 16],
    /// `Endpoint::V4`, with only the first four bytes, or `Endpoint::V6`. Zero if there is none.
    pub family: u16,
    pub mac: [u8; 6],
}

/// How many the kernel remembers.
pub const NEIGHBORS: usize = 16;

/// A route that someone has added.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct StaticRoute {
    pub to: [u8; 16],
    /// The router, or zeros if those machines are on this network.
    pub through: [u8; 16],
    /// `Endpoint::V4`, with only the first four bytes, or `Endpoint::V6`. Zero if there is none.
    pub family: u16,
    /// How many bits have to be equal.
    pub length: u16,
    /// The lowest one is preferred.
    pub metric: u32,
}

/// How many can be added.
pub const ROUTES: usize = 32;

/// What is counted for each version of the protocol.
pub mod counter {
    // IP packets.
    pub const RECEIVED: usize = 0;
    pub const BAD_HEADER: usize = 1;
    /// They were not for this machine.
    pub const FOREIGN: usize = 2;
    pub const UNKNOWN_PROTOCOL: usize = 3;
    pub const DELIVERED: usize = 4;
    pub const SENT: usize = 5;
    /// There was no room to keep them until knowing where the neighbor is.
    pub const DROPPED: usize = 6;
    pub const NO_ROUTE: usize = 7;
    /// Pieces that have arrived, packets that have been joined and those that could not be.
    pub const PIECES: usize = 8;
    pub const JOINED: usize = 9;
    pub const NOT_JOINED: usize = 10;
    /// Packets that have been split, those that could not be, and into how many pieces.
    pub const SPLIT: usize = 11;
    pub const NOT_SPLIT: usize = 12;
    pub const PIECES_MADE: usize = 13;
    // TCP.
    pub const OPENED: usize = 14;
    pub const ACCEPTED: usize = 15;
    pub const FAILED: usize = 16;
    pub const CUT: usize = 17;
    pub const SEGMENTS: usize = 18;
    /// With the repeated ones.
    pub const SEGMENTS_SENT: usize = 19;
    pub const REPEATED: usize = 20;
    pub const BAD_SEGMENTS: usize = 21;
    pub const REFUSALS: usize = 22;
    // UDP.
    pub const DATAGRAMS: usize = 23;
    pub const NO_PORT: usize = 24;
    pub const BAD_DATAGRAMS: usize = 25;
    pub const DATAGRAMS_SENT: usize = 26;
    /// ICMP messages with a bad checksum.
    pub const BAD_MESSAGES: usize = 27;

    pub const COUNT: usize = 28;
}

/// What each protocol has handled since boot.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NetworkCounters {
    /// IPv4 and IPv6.
    pub all: [[u64; counter::COUNT]; 2],
    /// The ICMP messages received and sent, by type.
    pub messages: [[[u32; 256]; 2]; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct NetworkInformation {
    pub address: [u8; 4],
    pub mask: [u8; 4],
    pub gateway: [u8; 4],
    pub dns: [u8; 4],
    pub mac: [u8; 6],
    /// Those of `network` that start with `IS_`.
    pub flags: u16,
    pub traffic: Traffic,
    pub long: LongInformation,
    /// The second one, if there is one.
    pub other_dns: [u8; 4],
    /// It changes every time any address does.
    pub changes: u32,
    /// How many times the DHCP server has given or extended the address.
    pub leases: u32,
    /// The physical address of the router, which tells one network from another. Zeros until it
    /// answers, or if there is none.
    pub router: [u8; 6],
    pub reserved: u16,
    pub settings: NetworkSettings,
    pub neighbors: [Neighbor; NEIGHBORS],
    pub routes: [StaticRoute; ROUTES],
}

/// Of which kind the network with that router is. If it is no longer there, nothing is changed.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Category {
    pub router: [u8; 6],
    pub is_private: u16,
}

/// What someone has chosen for the card. What is left at zero is asked of the network.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NetworkSettings {
    /// Nothing goes in or out through the card.
    pub is_off: u32,
    /// How many bits of the IPv6 address belong to the network.
    pub long_length: u32,
    pub address: [u8; 4],
    pub mask: [u8; 4],
    pub gateway: [u8; 4],
    pub dns: [[u8; 4]; 2],
    /// It is added to those the router allows.
    pub long_address: [u8; 16],
    pub long_gateway: [u8; 16],
    pub long_dns: [[u8; 16]; 2],
    /// How the card is called. The kernel only keeps it, and it ends in a null.
    pub name: [u16; 40],
}

impl NetworkSettings {
    pub const NONE: Self = Self {
        is_off: 0,
        long_length: 0,
        address: [0; 4],
        mask: [0; 4],
        gateway: [0; 4],
        dns: [[0; 4]; 2],
        long_address: [0; 16],
        long_gateway: [0; 16],
        long_dns: [[0; 16]; 2],
        name: [0; 40],
    };
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self::NONE
    }
}

/// The IPv6 part, which is found out separately and may be missing: then it is zero.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LongInformation {
    /// The one that is only valid on this network (`fe80::`).
    pub local: [u8; 16],
    pub addresses: [LongAddress; 4],
    pub gateway: [u8; 16],
    pub dns: [u8; 16],
    pub other_dns: [u8; 16],
}

/// One of those given by the router, or the chosen one, which never expires.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LongAddress {
    pub address: [u8; 16],
    /// How many bits belong to the network. With zero there is no address.
    pub length: u32,
    /// Seconds it has left, and seconds during which it can start being used.
    pub valid: u32,
    pub preferred: u32,
}

/// What has passed through the network card since boot.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Traffic {
    pub received: u64,
    pub received_bytes: u64,
    pub sent: u64,
    pub sent_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SocketInformation {
    pub local: Endpoint,
    pub peer: Endpoint,
    pub state: u32,
    /// `NTSTATUS` because of which it has stopped working, or zero.
    pub error: u32,
    /// How many bytes there are to read.
    pub available: u32,
    /// What fits in a packet to the other endpoint.
    pub largest: u32,
}

/// What is asked of `\Device\Afd` to wait for sockets. It is not in Microsoft's documentation: it
/// comes from the code of `wepoll` and `mio`.
pub mod afd {
    pub const IOCTL_POLL: u32 = 0x12024;

    // Events that can be waited for.
    pub const RECEIVE: u32 = 0x01;
    pub const SEND: u32 = 0x04;
    /// The other side will not send anything else.
    pub const DISCONNECT: u32 = 0x08;
    /// There is a new connection to accept.
    pub const ACCEPT: u32 = 0x80;
    /// The connection has been cut.
    pub const ABORT: u32 = 0x10;
    /// The socket itself has been closed.
    pub const LOCAL_CLOSE: u32 = 0x20;
    pub const CONNECT: u32 = 0x40;
    pub const CONNECT_FAIL: u32 = 0x100;
}

/// `AFD_POLL_INFO` with a single socket, which is how it is used.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AfdPollInfo {
    /// Like the one of `NtDelayExecution`.
    pub timeout: i64,
    pub count: u32,
    pub exclusive: u32,
    pub socket: u64,
    /// The ones waited for and, on completion, the ones that have happened.
    pub events: u32,
    pub status: u32,
}

/// Endpoint of a connection, with the port in host byte order.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Endpoint {
    /// An IPv4 one takes the first four and leaves the rest as zero.
    pub address: [u8; 16],
    /// The network card, in the IPv6 ones that are only valid on its network.
    pub scope: u32,
    pub port: u16,
    /// `V4` o `V6`.
    pub family: u16,
}

impl Endpoint {
    pub const V4: u16 = 2;
    pub const V6: u16 = 23;

    pub fn ip(&self) -> IpAddr {
        match self.family {
            Self::V6 => Ipv6Addr::from(self.address).into(),
            _ => {
                let [a, b, c, d, ..] = self.address;
                Ipv4Addr::new(a, b, c, d).into()
            }
        }
    }

    pub fn socket(&self) -> SocketAddr {
        match self.ip() {
            IpAddr::V6(ip) => SocketAddrV6::new(ip, self.port, 0, self.scope).into(),
            ip => SocketAddr::new(ip, self.port),
        }
    }
}

impl From<SocketAddr> for Endpoint {
    fn from(from: SocketAddr) -> Self {
        let mut address = [0; 16];
        let (family, scope) = match from {
            SocketAddr::V4(from) => {
                address[..4].copy_from_slice(&from.ip().octets());
                (Self::V4, 0)
            }
            SocketAddr::V6(from) => {
                address = from.ip().octets();
                (Self::V6, from.scope_id())
            }
        };
        Self {
            address,
            scope,
            port: from.port(),
            family,
        }
    }
}

/// Pseudo-handle of the current process.
pub const CURRENT_PROCESS: u64 = u64::MAX;
/// Pseudo-handle of the current thread.
pub const CURRENT_THREAD: u64 = u64::MAX - 1;

pub mod memory {
    pub const COMMIT: u32 = 0x1000;
    pub const RESERVE: u32 = 0x2000;
    /// Whoever reserves it wants to know which pages are written to.
    pub const WRITE_WATCH: u32 = 0x20_0000;
    /// The program itself will put there the pages that it has asked for.
    pub const PHYSICAL: u32 = 0x40_0000;

    /// What is done with the pages that a program hands out itself.
    pub mod physical {
        pub const ALLOCATE: u32 = 0;
        pub const FREE: u32 = 1;
        /// In a row from the first address.
        pub const MAP: u32 = 2;
        /// Each one in its address.
        pub const SCATTER: u32 = 3;
    }

    /// `PAGE_TARGETS_INVALID` and `PAGE_TARGETS_NO_UPDATE`, with those that can be executed: where Control Flow
    /// Guard would let calls go. It is not applied here.
    pub const TARGETS: u32 = 0x4000_0000;
    /// With `RESERVE` or `COMMIT`: better at the highest addresses. Nothing is promised about it.
    pub const TOP_DOWN: u32 = 0x10_0000;
    /// By itself: what is in it no longer matters, so it need not be kept. And the other way round.
    pub const RESET: u32 = 0x8_0000;
    pub const RESET_UNDO: u32 = 0x100_0000;
    pub const DECOMMIT: u32 = 0x4000;
    pub const RELEASE: u32 = 0x8000;
    /// With `RESERVE`: a place that is kept for something that will be put there later, whole or in parts.
    pub const RESERVE_PLACEHOLDER: u32 = 0x4_0000;
    /// With `RESERVE`, or for a view: in the place of one of those, which has to be exactly that size.
    pub const REPLACE_PLACEHOLDER: u32 = 0x4000;
    /// With `RELEASE`: several of those in a row become a single one.
    pub const COALESCE_PLACEHOLDERS: u32 = 1;
    /// With `RELEASE`: what there is goes away, and its place is still kept. Of a part of one of those places, it
    /// splits it.
    pub const PRESERVE_PLACEHOLDER: u32 = 2;
    /// Specific to windrost, with the previous one: what goes away is a view.
    pub const VIEW: u32 = 0x1000_0000;
    /// Specific to windrost, with `RESERVE`: a stack, which receives memory as it is used. The start
    /// and size it returns are those of the whole reservation.
    pub const STACK: u32 = 0x0800_0000;

    pub const NO_ACCESS: u32 = 0x01;
    pub const READ_ONLY: u32 = 0x02;
    pub const READ_WRITE: u32 = 0x04;
    pub const EXECUTE: u32 = 0x10;
    pub const EXECUTE_READ: u32 = 0x20;
    pub const EXECUTE_READ_WRITE: u32 = 0x40;
    pub const WRITE_COPY: u32 = 0x08;
    pub const EXECUTE_WRITE_COPY: u32 = 0x80;

    pub const FREE: u32 = 0x1_0000;
    pub const PRIVATE: u32 = 0x2_0000;
    pub const MAPPED: u32 = 0x4_0000;
    pub const IMAGE: u32 = 0x100_0000;

    /// Section attribute: executable image.
    pub const SEC_IMAGE: u32 = 0x0100_0000;
    /// The memory is requested separately, as needed.
    pub const SEC_RESERVE: u32 = 0x0400_0000;
}

pub mod notify {
    // What one wants to know.
    pub const FILE_NAME: u32 = 1;
    pub const DIRECTORY_NAME: u32 = 2;
    pub const ATTRIBUTES: u32 = 4;
    pub const SIZE: u32 = 8;
    pub const LAST_WRITE: u32 = 0x10;
    pub const CREATION: u32 = 0x40;
    pub const SECURITY: u32 = 0x100;
    pub const ALL: u32 = 0xFFF;

    // What has happened.
    pub const ADDED: u32 = 1;
    pub const REMOVED: u32 = 2;
    pub const MODIFIED: u32 = 3;
    pub const RENAMED_OLD_NAME: u32 = 4;
    pub const RENAMED_NEW_NAME: u32 = 5;
}

pub mod file {
    pub const READ_DATA: u32 = 0x0001;
    pub const WRITE_DATA: u32 = 0x0002;
    pub const APPEND_DATA: u32 = 0x0004;
    pub const READ_ATTRIBUTES: u32 = 0x0080;
    pub const WRITE_ATTRIBUTES: u32 = 0x0100;
    pub const READ_EXTENDED: u32 = 0x0008;
    pub const WRITE_EXTENDED: u32 = 0x0010;
    pub const EXECUTE: u32 = 0x0020;
    /// Deleting anything that is in the folder.
    pub const DELETE_CHILD: u32 = 0x0040;
    pub const DELETE: u32 = 0x0001_0000;
    pub const READ_CONTROL: u32 = 0x0002_0000;
    pub const WRITE_DAC: u32 = 0x0004_0000;
    pub const WRITE_OWNER: u32 = 0x0008_0000;
    pub const SYNCHRONIZE: u32 = 0x0010_0000;
    pub const GENERIC_ALL: u32 = 0x1000_0000;
    pub const GENERIC_EXECUTE: u32 = 0x2000_0000;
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

    /// Result of opening, in `IoStatus::information`.
    pub const SUPERSEDED: u64 = 0;
    pub const OPENED: u64 = 1;
    pub const CREATED: u64 = 2;
    pub const OVERWRITTEN: u64 = 3;

    pub const DIRECTORY_FILE: u32 = 0x0001;
    pub const SYNCHRONOUS: u32 = 0x0020;
    /// Either of the two ways of asking for operations that are not left pending.
    pub const SYNCHRONOUS_ANY: u32 = 0x0030;
    pub const NON_DIRECTORY_FILE: u32 = 0x0040;
    pub const DELETE_ON_CLOSE: u32 = 0x1000;
    /// If it is a link, opens the link itself and not what it leads to.
    pub const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

    pub const ATTRIBUTE_READ_ONLY: u32 = 0x01;
    pub const ATTRIBUTE_DIRECTORY: u32 = 0x10;
    pub const ATTRIBUTE_ARCHIVE: u32 = 0x20;
    pub const ATTRIBUTE_NORMAL: u32 = 0x80;
    pub const ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

    // Information classes.
    pub const DIRECTORY_INFORMATION: u32 = 1;
    /// The same with more data before the name: that of the extended attributes, the short name
    /// and the number of the file, or only the name.
    pub const FULL_DIRECTORY_INFORMATION: u32 = 2;
    pub const BOTH_DIRECTORY_INFORMATION: u32 = 3;
    pub const NAMES_INFORMATION: u32 = 12;
    pub const ID_BOTH_DIRECTORY_INFORMATION: u32 = 37;
    pub const ID_FULL_DIRECTORY_INFORMATION: u32 = 38;
    pub const BASIC_INFORMATION: u32 = 4;
    pub const STANDARD_INFORMATION: u32 = 5;
    pub const DISPOSITION_INFORMATION: u32 = 13;
    pub const POSITION_INFORMATION: u32 = 14;
    /// The number that identifies the file in its volume.
    pub const INTERNAL_INFORMATION: u32 = 6;
    pub const EXTENDED_ATTRIBUTES_INFORMATION: u32 = 7;
    pub const ACCESS_INFORMATION: u32 = 8;
    pub const MODE_INFORMATION: u32 = 16;
    pub const ALIGNMENT_INFORMATION: u32 = 17;
    /// `AllInformation` and, after it, what `NAME_INFORMATION` gives.
    pub const ALL_INFORMATION: u32 = 18;
    /// Path without the drive: its length in bytes and the text.
    pub const NAME_INFORMATION: u32 = 9;
    /// The same, as it is written in the folders.
    pub const NORMALIZED_NAME_INFORMATION: u32 = 48;
    pub const RENAME_INFORMATION: u32 = 10;
    /// One more name for the file: the same data as for changing the one it has.
    pub const LINK_INFORMATION: u32 = 11;
    /// The device of its drive: its length in bytes and the text.
    pub const VOLUME_NAME_INFORMATION: u32 = 58;
    /// Specific to windrost: the number that identifies the file in its volume.
    pub const IDENTITY_INFORMATION: u32 = 1000;
    pub const END_OF_FILE_INFORMATION: u32 = 20;
    /// Associates the file with a port: its handle and the key of the notifications.
    pub const COMPLETION_INFORMATION: u32 = 30;
    pub const COMPLETION_NOTIFICATION_INFORMATION: u32 = 41;
    /// How one end of a pipe reads and how it waits: two numbers.
    pub const PIPE_INFORMATION: u32 = 23;
    pub const PIPE_LOCAL_INFORMATION: u32 = 24;
    /// The largest message, the capacity, the size of the next one, how many there are and how long
    /// a read waits.
    pub const MAILSLOT_INFORMATION: u32 = 26;
    /// How long a read waits, as in `NtDelayExecution`.
    pub const MAILSLOT_TIMEOUT: u32 = 27;
    /// Specific to windrost: the processes of the client and of the server of a pipe. Zero if there is
    /// no client.
    pub const PIPE_PROCESSES: u32 = 1001;
    /// Do not notify the port of what completes before the call returns.
    pub const SKIP_PORT_ON_SUCCESS: u32 = 1;
    /// Volume classes.
    pub const VOLUME_INFORMATION: u32 = 1;
    pub const SIZE_INFORMATION: u32 = 3;
    pub const DEVICE_INFORMATION: u32 = 4;
    pub const ATTRIBUTE_INFORMATION: u32 = 5;
    pub const FULL_SIZE_INFORMATION: u32 = 7;

    /// Special positions of `NtReadFile` and `NtWriteFile`.
    pub const AT_END: i64 = -1;
    pub const AT_CURRENT_POSITION: i64 = -2;

    pub const DEVICE_DISK: u32 = 0x07;
    pub const DEVICE_PIPE: u32 = 0x11;
    pub const DEVICE_MAILSLOT: u32 = 0x0C;
    pub const DEVICE_NULL: u32 = 0x15;
    pub const DEVICE_CONSOLE: u32 = 0x50;
    /// One of the characteristics: it is in another computer.
    pub const REMOTE_DEVICE: u32 = 0x10;
}

/// Links to files: what on Windows is a reparse point of the symbolic kind.
pub mod link {
    // Commands of `NtFsControlFile`.
    pub const SET: u32 = 0x9_00A4;
    pub const GET: u32 = 0x9_00A8;

    /// `IO_REPARSE_TAG_SYMLINK`.
    pub const TAG: u32 = 0xA000_000C;
    /// `IO_REPARSE_TAG_MOUNT_POINT`: the one from `mklink /J`, to a folder and with the full path.
    pub const MOUNT_TAG: u32 = 0xA000_0003;
    /// The target is relative to the folder of the link.
    pub const RELATIVE: u16 = 1;
    /// What comes before the texts. From `REPARSE_DATA_BUFFER`, in 16-bit numbers: the tag (two),
    /// the length, a gap, where the target is and how much it takes up, the same for the one shown
    /// to people, and the options (two).
    pub const HEADER: usize = 20;
    pub const MOUNT_HEADER: usize = 16;
    /// The beginning, which does not count towards its length.
    pub const START: usize = 8;
    pub const MAX_SIZE: usize = 16 << 10;
}

/// Orders for a whole drive, which is opened as `\\.\D:`.
pub mod volume {
    // Those of `NtFsControlFile`.
    pub const LOCK: u32 = 0x9_0018;
    pub const UNLOCK: u32 = 0x9_001C;
    pub const DISMOUNT: u32 = 0x9_0020;
    pub const IS_MOUNTED: u32 = 0x9_0028;

    // Those of `NtDeviceIoControlFile`.
    pub const CHECK: u32 = 0x2D_4800;
    pub const CHECK_2: u32 = 0x2D_0800;
    pub const MEDIA_REMOVAL: u32 = 0x2D_4804;
    pub const EJECTION_CONTROL: u32 = 0x2D_0940;
    pub const EJECT: u32 = 0x2D_4808;
    /// The same, from before there were orders for everything that stores (`IOCTL_DISK_EJECT_MEDIA`).
    pub const EJECT_2: u32 = 0x7_4808;
    pub const DEVICE_NUMBER: u32 = 0x2D_1080;
    /// What the device is. It may be given only in part.
    pub const QUERY_PROPERTY: u32 = 0x2D_1400;
    pub const IS_WRITABLE: u32 = 0x7_0024;
    pub const LENGTH: u32 = 0x7_405C;
    /// Specific to windrost: the controller and the place of the USB device where the drive is.
    pub const USB_PLACE: u32 = 0x2D_3FFC;
    /// Specific to windrost, and for an open file or folder: with something other than zero, whoever has it
    /// has asked to be told before the drive goes away, so it does not prevent that.
    pub const STEP_ASIDE: u32 = 0x2D_3FF4;
    /// Specific to windrost: what formatting the drive would do, as `Formattable`.
    pub const ASK_FORMAT: u32 = 0x2D_3FF8;
    /// Specific to windrost: it erases the drive, which whoever asks has to have locked. It takes
    /// `FORMAT_HEAD` bytes, the format and the size of the clusters, or zero, and then the name in
    /// UTF-16. It answers with the letter that the drive has then.
    pub const FORMAT: u32 = 0x2D_FFF4;
    pub const FORMAT_HEAD: usize = 8;
    pub const LONGEST_LABEL: usize = 32;

    pub mod format {
        pub const FAT32: u32 = 1;
        pub const EXFAT: u32 = 2;
        pub const NTFS: u32 = 3;
    }

    /// Why a drive is only read, as `ASK_FORMAT` says it. Zero if it can be changed.
    pub mod only_read {
        pub const DAMAGED: u32 = 1;
        pub const FAILED: u32 = 2;
        pub const IN_USE: u32 = 3;
        pub const LOG: u32 = 4;
        pub const HIBERNATED: u32 = 5;
        pub const UNKNOWN: u32 = 6;
        /// The stick or the card has its switch on.
        pub const PROTECTED: u32 = 7;
        /// Its format is not known.
        pub const STRANGE: u32 = 8;
        /// It is Btrfs or ZFS, which are never changed.
        pub const FOREIGN: u32 = 9;
    }

    /// The answer of `ASK_FORMAT`: how many bytes would be erased, why it cannot be formatted, as a
    /// status, or zero; and why it can only be read, or zero.
    pub const ASK_FORMAT_SIZE: usize = 16;
}

/// Named pipes.
pub mod pipe {
    /// Which way the data goes, seen from the server.
    pub const INBOUND: u32 = 0;
    pub const OUTBOUND: u32 = 1;
    pub const DUPLEX: u32 = 2;

    pub const DISCONNECTED: u32 = 1;
    pub const LISTENING: u32 = 2;
    pub const CONNECTED: u32 = 3;
    pub const CLOSING: u32 = 4;

    // Commands of `NtFsControlFile`.
    pub const DISCONNECT: u32 = 0x11_0004;
    pub const LISTEN: u32 = 0x11_0008;
    pub const PEEK: u32 = 0x11_400C;
    pub const TRANSCEIVE: u32 = 0x11_C017;
    pub const WAIT: u32 = 0x11_0018;

    /// Where the name starts in what `WAIT` receives: before it come the timeout, the length of the
    /// name and whether a timeout is given.
    pub const WAIT_NAME: usize = 14;
    pub const FOLDER: &str = r"\Device\NamedPipe\";
}

/// `FILE_PIPE_LOCAL_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PipeLocalInformation {
    /// One if it is a message pipe.
    pub messages: u32,
    pub configuration: u32,
    pub maximum: u32,
    pub instances: u32,
    pub incoming: u32,
    pub available: u32,
    pub outgoing: u32,
    pub room: u32,
    pub state: u32,
    /// One on the server.
    pub end: u32,
}

/// `FILE_PIPE_PEEK_BUFFER`, without the data, which goes after it.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PipePeek {
    pub state: u32,
    pub available: u32,
    pub messages: u32,
    pub message: u32,
}

/// What `pipe::WAIT` receives before the name.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PipeWait {
    pub timeout: i64,
    pub name_length: u32,
    pub has_timeout: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnicodeString {
    /// In bytes, not counting the final null.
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

/// `FILE_IO_COMPLETION_INFORMATION`: the notification from a port that an operation has completed.
/// In `kernel32` it is an `OVERLAPPED_ENTRY`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CompletionPacket {
    pub key: u64,
    /// Address of the `OVERLAPPED` of the operation.
    pub context: u64,
    pub status: u64,
    pub information: u64,
}

/// The beginning of `FILE_ALL_INFORMATION`: the name goes after it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AllInformation {
    pub basic: FileBasicInformation,
    pub standard: FileStandardInformation,
    pub number: u64,
    pub extended_attributes: u32,
    pub access: u32,
    pub position: u64,
    pub mode: u32,
    pub alignment: u32,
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

/// It is followed by the name, in UTF-16.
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

/// `FILE_RENAME_INFORMATION` and `FILE_LINK_INFORMATION`; the new path goes after it, in UTF-16.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileRenameInformation {
    pub replace: u32,
    pub reserved: u32,
    pub root: u64,
    pub name_length: u32,
}

impl FileRenameInformation {
    pub const NAME: usize = 20;
}

/// `FILE_FS_SIZE_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VolumeSizeInformation {
    pub total: i64,
    pub free: i64,
    pub sectors_per_unit: u32,
    pub sector_size: u32,
}

/// `FILE_FS_FULL_SIZE_INFORMATION`: the free space for whoever asks, and that of all.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VolumeFullSizeInformation {
    pub total: i64,
    pub free: i64,
    pub free_for_all: i64,
    pub sectors_per_unit: u32,
    pub sector_size: u32,
}

/// `FILE_FS_VOLUME_INFORMATION`; the label goes after it, in UTF-16.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VolumeInformation {
    pub created: [u32; 2],
    pub serial: u32,
    /// In bytes.
    pub label_length: u32,
    /// It is a single byte, and the label goes two after it.
    pub supports_objects: u32,
}

impl VolumeInformation {
    pub const LABEL: usize = 18;
}

/// `FILE_FS_ATTRIBUTE_INFORMATION`; the name of the file system goes after it, in UTF-16.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VolumeAttributes {
    pub attributes: u32,
    pub maximum_name: u32,
    /// In bytes.
    pub name_length: u32,
}

/// `PROCESS_DEVICEMAP_INFORMATION`: the drives there are, one per bit, and the kind of each one,
/// with the values of `GetDriveType`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DriveMap {
    pub present: u32,
    pub kinds: [u8; 32],
}

impl DriveMap {
    pub const REMOVABLE: u8 = 2;
    pub const FIXED: u8 = 3;
    pub const REMOTE: u8 = 4;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DeviceInformation {
    pub device_type: u32,
    pub characteristics: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MemoryBasicInformation {
    pub base: u64,
    pub allocation_base: u64,
    pub allocation_protection: u32,
    pub partition: u32,
    pub size: u64,
    pub state: u32,
    pub protection: u32,
    pub kind: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ThreadBasicInformation {
    pub exit_status: u64,
    pub teb: u64,
    pub process_id: u64,
    pub thread_id: u64,
    pub affinity: u64,
    pub priority: i32,
    /// How far it is from that of its process, not a priority.
    pub base_priority: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ProcessBasicInformation {
    pub exit_status: u64,
    pub peb: u64,
    pub affinity: u64,
    pub base_priority: u64,
    pub process_id: u64,
    pub parent_id: u64,
}

/// `CLIENT_ID`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ClientId {
    pub process: u64,
    pub thread: u64,
}

/// Processes that are not programs, with the identifiers they have on Windows: the time the CPU is
/// idle and the kernel threads.
pub const IDLE_PROCESS: u64 = 0;
pub const SYSTEM_PROCESS: u64 = 4;

/// Classes of `NtQuerySystemInformation`.
pub mod system {
    pub const BASIC: u32 = 0;
    pub const PERFORMANCE: u32 = 2;
    pub const TIME_OF_DAY: u32 = 3;
    pub const PROCESSES: u32 = 5;
    pub const PROCESSOR_PERFORMANCE: u32 = 8;
    pub const PAGE_FILE: u32 = 18;
    pub const FILE_CACHE: u32 = 21;
    /// How much the time advances in each tick, how much it should and, in a byte, whether it is
    /// right.
    pub const TIME_ADJUSTMENT: u32 = 28;
    /// The path of a process's program, given its identifier: `ProcessImageName`.
    pub const PROCESS_IMAGE_NAME: u32 = 88;
    // Specific to windrost: how much the disk has worked, who owns each connection and the devices
    // (`comun::device`).
    pub const DISK: u32 = 1000;
    pub const CONNECTIONS: u32 = 1001;
    pub const DEVICES: u32 = 1002;
    /// A number of 64 bits that is another one each time that something changes in the devices.
    pub const DEVICE_CHANGES: u32 = 1003;
}

/// The name Windows gives to the `C:` volume in kernel paths.
pub const VOLUME_DEVICE: &str = r"\Device\HarddiskVolume1";
/// That of the folders of other computers.
pub const NETWORK_DEVICE: &str = r"\Device\Mup";

/// Question and answer of `system::PROCESS_IMAGE_NAME`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ProcessImageName {
    pub process: u64,
    pub name: UnicodeString,
}

/// Answer of `system::DISK`. The times, in units of 100 ns since boot.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DiskInformation {
    pub size: u64,
    pub reads: u64,
    pub writes: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub read_time: i64,
    pub write_time: i64,
    pub idle_time: i64,
    /// From boot to the query.
    pub elapsed: i64,
}

/// One of the connections of `system::CONNECTIONS`. The ports, in host byte order.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ConnectionInformation {
    /// Zero if the program has already closed it and only the goodbye is left.
    pub process: u64,
    pub created: i64,
    /// `network::TCP` o `network::UDP`.
    pub kind: u32,
    /// The one from `MIB_TCP_STATE`; zero for UDP.
    pub state: u32,
    pub local: Endpoint,
    pub peer: Endpoint,
}

/// What `smss.exe` and `wininit.exe` tell the kernel while the computer is being turned on
/// (`token::BOOT`). Each one is a different bit.
pub mod boot {
    use crate::keeper;

    /// Other programs can be opened: there is already a page file, and the files that were waiting
    /// for the restart are in their place.
    pub const READY: u32 = 1;
    /// The desktop does not work: whoever comes next goes on without it.
    pub const WITHOUT_DESKTOP: u32 = 2;
    /// The value says which of those in `keeper::SERVICES` whoever says it opens, a bit for each one.
    /// If one ends, it opens it again.
    pub const KEEPS: u32 = 4;

    pub const KEPT_BY_WININIT: u32 = 1 << keeper::MANAGER_INDEX | 1 << keeper::ACCOUNTS_INDEX;
}

/// Classes of `NtQueryInformationProcess`.
pub mod process {
    pub const BASIC: u32 = 0;
    pub const IO_COUNTERS: u32 = 2;
    pub const MEMORY: u32 = 3;
    pub const TIMES: u32 = 4;
    /// `PROCESS_PRIORITY_CLASS`: two bytes, the second one of those in `priority`.
    pub const PRIORITY_CLASS: u32 = 18;
    pub const HANDLE_COUNT: u32 = 20;
    /// Only for `NtSetInformationProcess`.
    pub const AFFINITY: u32 = 21;
    pub const DRIVES: u32 = 23;
    pub const SESSION: u32 = 24;
    pub const WOW64: u32 = 26;
    /// Whether the computer cannot go on without it. Changing it needs a privilege.
    pub const BREAK_ON_TERMINATION: u32 = 29;
    /// All ones if it is being debugged.
    pub const DEBUG_PORT: u32 = 7;
    pub const DEBUG_OBJECT: u32 = 30;
    /// Whether the programs that it opens would be debugged too.
    pub const DEBUG_FLAGS: u32 = 31;
    /// The path it was opened with, like `C:\\...`.
    pub const WIN32_IMAGE_NAME: u32 = 43;
    pub const COMMAND_LINE: u32 = 60;
    /// Specific to windrost: in what order it is told that the computer is being turned off, and with
    /// what options (`SetProcessShutdownParameters`). Only `csrss.exe` changes it.
    pub const SHUTDOWN: u32 = 0x1000;
}

/// Priority classes of a process.
pub mod priority {
    pub const IDLE: u8 = 1;
    pub const NORMAL: u8 = 2;
    pub const HIGH: u8 = 3;
    pub const REAL_TIME: u8 = 4;
    pub const BELOW_NORMAL: u8 = 5;
    pub const ABOVE_NORMAL: u8 = 6;
}

/// Classes of `NtSetInformationThread`.
pub mod thread {
    /// How far its priority is from that of its process, from -2 to 2, or one of the extremes.
    pub const BASE_PRIORITY: u32 = 3;
    pub const LOWEST_PRIORITY: i32 = -16;
    pub const HIGHEST_PRIORITY: i32 = 16;
    pub const AFFINITY: u32 = 4;
    pub const IMPERSONATION_TOKEN: u32 = 5;
}

/// The session of whoever uses the machine. That of the services is zero.
pub const SESSION: u32 = 1;

/// `SYSTEM_BASIC_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemBasicInformation {
    pub reserved: u32,
    pub timer_resolution: u32,
    pub page_size: u32,
    pub physical_pages: u32,
    pub lowest_page: u32,
    pub highest_page: u32,
    pub granularity: u32,
    pub reserved1: u32,
    pub minimum_address: u64,
    pub maximum_address: u64,
    pub affinity: u64,
    pub processors: u64,
}

/// `SYSTEM_PAGEFILE_INFORMATION`. The sizes are in pages.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SystemPageFileInformation {
    /// How far the next one is, or zero.
    pub next: u32,
    pub total: u32,
    pub used: u32,
    pub peak: u32,
    pub name: UnicodeString,
}

/// The beginning of `SYSTEM_PERFORMANCE_INFORMATION`; the rest is zero.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SystemPerformanceInformation {
    pub idle_time: i64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub other_bytes: u64,
    pub reads: u32,
    pub writes: u32,
    pub others: u32,
    pub available_pages: u32,
    pub committed_pages: u32,
    pub commit_limit: u32,
    pub peak_commitment: u32,
    pub faults: [u32; 13],
    pub paged_pool: u32,
    /// What the kernel takes up.
    pub non_paged_pool: u32,
    pub rest: [u32; 48],
}

const _: () = assert!(size_of::<SystemPerformanceInformation>() == 312);

impl SystemPerformanceInformation {
    /// Where `ResidentSystemCachePage` is in `rest`.
    pub const CACHED: usize = 11;

    /// What the cache of the disk has.
    pub fn cached_pages(&self) -> u32 {
        self.rest[Self::CACHED]
    }
}

/// `SYSTEM_FILECACHE_INFORMATION`. The sizes are in bytes, except the last two, which are in pages.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemFileCacheInformation {
    pub size: u64,
    pub peak: u64,
    pub faults: u32,
    pub fill: u32,
    pub least: u64,
    pub most: u64,
    pub whole: u64,
    pub whole_peak: u64,
    pub reused: u32,
    /// 1 if the largest size is a hard limit, and 4 if the smallest one is.
    pub flags: u32,
}

const _: () = assert!(size_of::<SystemFileCacheInformation>() == 64);

/// `SYSTEM_TIMEOFDAY_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemTimeOfDayInformation {
    pub boot_time: i64,
    pub current_time: i64,
    pub zone_bias: i64,
    pub zone: u32,
    pub reserved: u32,
    pub boot_time_bias: u64,
    pub sleep_time_bias: u64,
}

/// `SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION`. Kernel time includes idle time.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ProcessorPerformanceInformation {
    pub idle_time: i64,
    pub kernel_time: i64,
    pub user_time: i64,
    pub reserved: [i64; 2],
    pub interrupts: u64,
}

/// `IO_COUNTERS`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct IoCounters {
    pub reads: u64,
    pub writes: u64,
    pub others: u64,
    pub read_bytes: u64,
    pub write_bytes: u64,
    pub other_bytes: u64,
}

/// `VM_COUNTERS_EX`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct VmCounters {
    pub peak_virtual_size: u64,
    pub virtual_size: u64,
    pub page_faults: u64,
    pub peak_working_set: u64,
    pub working_set: u64,
    /// The maximum and the current one, of paged and nonpaged memory.
    pub quota: [u64; 4],
    pub pagefile: u64,
    pub peak_pagefile: u64,
    /// Not in `VM_COUNTERS`, which ends at the previous one.
    pub private: u64,
}

/// `KERNEL_USER_TIMES`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ProcessTimes {
    pub created: i64,
    pub exited: i64,
    pub kernel: i64,
    pub user: i64,
}

/// `SYSTEM_PROCESS_INFORMATION`. Its threads go after it, and then its name.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SystemProcessInformation {
    pub next: u32,
    pub threads: u32,
    pub private_working_set: u64,
    pub hard_faults: u32,
    pub peak_threads: u32,
    pub cycles: u64,
    pub created: i64,
    pub user_time: i64,
    pub kernel_time: i64,
    pub name: UnicodeString,
    pub base_priority: u64,
    pub id: u64,
    pub parent: u64,
    pub handles: u32,
    pub session: u32,
    pub key: u64,
    pub memory: VmCounters,
    pub io: IoCounters,
}

const _: () = assert!(size_of::<SystemProcessInformation>() == 256);

/// `SYSTEM_THREAD_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemThreadInformation {
    pub kernel_time: i64,
    pub user_time: i64,
    pub created: i64,
    pub wait_time: u64,
    pub start: u64,
    pub id: ClientId,
    pub priority: i32,
    pub base_priority: i32,
    pub switches: u32,
    pub state: u32,
    pub wait_reason: u64,
}

const _: () = assert!(size_of::<SystemThreadInformation>() == 80);

/// Exit code of what is still running.
pub const STILL_ACTIVE: Status = Status(0x103);

/// `EXCEPTION_RECORD`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ExceptionRecord {
    pub code: u32,
    pub flags: u32,
    pub next: u64,
    pub address: u64,
    pub parameter_count: u32,
    pub reserved: u32,
    pub parameters: [u64; 15],
}

impl ExceptionRecord {
    pub const NONCONTINUABLE: u32 = 1;
    /// The stack is being unwound, not searched for someone to handle the exception.
    pub const UNWINDING: u32 = 2;
    /// Up to the end of the stack.
    pub const EXIT_UNWIND: u32 = 4;
    /// This function is the target.
    pub const TARGET_UNWIND: u32 = 0x20;
}

/// `RUNTIME_FUNCTION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RuntimeFunction {
    pub begin: u32,
    pub end: u32,
    pub unwind: u32,
}

/// `DISPATCHER_CONTEXT`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Dispatcher {
    pub control_pc: u64,
    pub image_base: u64,
    pub function: *const RuntimeFunction,
    pub establisher_frame: u64,
    pub target_ip: u64,
    pub context: *mut Context,
    pub handler: u64,
    pub handler_data: u64,
    pub history: u64,
    pub scope_index: u32,
    pub fill: u32,
}

/// `CONTEXT`: all the registers of a thread.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
pub struct Context {
    pub home: [u64; 6],
    pub flags: u32,
    pub mxcsr: u32,
    pub cs: u16,
    pub ds: u16,
    pub es: u16,
    pub fs: u16,
    pub gs: u16,
    pub ss: u16,
    pub rflags: u32,
    pub debug: [u64; 6],
    /// RAX, RCX, RDX, RBX, RSP, RBP, RSI, RDI and from R8 to R15.
    pub registers: [u64; 16],
    pub rip: u64,
    /// x87 and SSE registers in `fxsave` format.
    pub float: [u8; 512],
    pub vector: [u128; 26],
    pub vector_control: u64,
    pub debug_control: u64,
    pub last_branch: [u64; 4],
}

impl Context {
    /// Full context: control, integer, segments and floating point.
    pub const FULL: u32 = 0x10_000F;
    pub const CONTROL: u32 = 0x10_0001;
    pub const INTEGER: u32 = 0x10_0002;
    pub const FLOAT: u32 = 0x10_0008;
    pub const DEBUG: u32 = 0x10_0010;
    /// `CONTEXT_XSTATE`: a `ContextExtension` comes right after it.
    pub const EXTENDED: u32 = 0x10_0040;
    pub const RSP: usize = 4;

    pub fn is_extended(&self) -> bool {
        self.flags & Self::EXTENDED == Self::EXTENDED
    }
}

/// `CONTEXT_CHUNK`: a part of an extended context, from its `ContextExtension`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ContextPart {
    pub offset: i32,
    pub length: u32,
}

/// `CONTEXT_EX`: where the registers that do not fit in a `CONTEXT` are.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug, Default)]
pub struct ContextExtension {
    pub all: ContextPart,
    pub legacy: ContextPart,
    pub extended: ContextPart,
}

impl ContextExtension {
    /// For the one that goes right after a `CONTEXT`, with the registers at that distance from it.
    pub const fn new(registers: usize) -> Self {
        const LEGACY: usize = size_of::<Context>();
        const EXTENDED: usize = size_of::<ExtendedRegisters>();
        Self {
            all: ContextPart {
                offset: -(LEGACY as i32),
                length: (registers + EXTENDED) as u32,
            },
            legacy: ContextPart {
                offset: -(LEGACY as i32),
                length: LEGACY as u32,
            },
            extended: ContextPart {
                offset: (registers - LEGACY) as i32,
                length: EXTENDED as u32,
            },
        }
    }

    /// Distance from this structure to the registers, if there is room for them.
    pub fn registers(&self) -> Option<i64> {
        let fits = self.extended.length as usize >= size_of::<ExtendedRegisters>();
        fits.then_some(self.extended.offset as i64)
    }
}

/// What `xsave` leaves after the x87 and SSE registers: its header and the upper half of the AVX
/// ones.
#[repr(C, align(64))]
#[derive(Clone, Copy, Debug, Default)]
pub struct ExtendedRegisters {
    /// Which of them are not at zero.
    pub mask: u64,
    pub compaction: u64,
    pub reserved: [u64; 6],
    pub high: [u128; 16],
}

impl ExtendedRegisters {
    /// The bit of the AVX registers in the masks.
    pub const AVX: u64 = 1 << 2;
}

/// What is on the stack on entry to the exception dispatcher: the context, the exception, a frame
/// like the one an interrupt leaves and the AVX registers.
/// What `KiUserApcDispatcher` finds in the fifth `home` of a context if the call was a special one.
pub const SPECIAL_APC: u64 = 1;

#[repr(C, align(64))]
#[derive(Clone, Copy)]
pub struct ExceptionFrame {
    pub context: Context,
    pub extension: ContextExtension,
    pub record: ExceptionRecord,
    pub padding: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
    pub end: u64,
    pub registers: ExtendedRegisters,
}

impl ExceptionFrame {
    pub fn new(
        mut context: Context,
        registers: Option<ExtendedRegisters>,
        record: ExceptionRecord,
    ) -> Self {
        // It may be a copy of one that was extended.
        context.flags &= !(Context::EXTENDED & !Context::FULL);
        if registers.is_some() {
            context.flags |= Context::EXTENDED;
        }
        Self {
            context,
            extension: ContextExtension::new(core::mem::offset_of!(Self, registers)),
            record,
            padding: 0,
            rip: context.rip,
            cs: context.cs as u64,
            rflags: context.rflags as u64,
            rsp: context.registers[Context::RSP],
            ss: context.ss as u64,
            end: 0,
            registers: registers.unwrap_or_default(),
        }
    }
}

/// Thread environment block; in user mode, GS points to it.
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

impl Teb {
    /// The last `NTSTATUS` converted to a Win32 error.
    pub const LAST_STATUS: usize = 0x1250;
    /// The first 64 `TlsAlloc` slots and, separately, a pointer to the rest.
    pub const TLS_SLOTS: usize = 0x1480;
    pub const TLS_EXPANSION: usize = 0x1780;
    pub const FLS_SLOTS: usize = 0x17C8;
    /// Where anyone can leave a pointer. The loader leaves there the name of what it maps.
    pub const ARBITRARY: u64 = 0x28;
    /// The running fiber. If the thread is not a fiber, `NO_FIBER`.
    pub const FIBER: usize = 0x20;
    pub const NO_FIBER: u64 = 0x1E00;
}

/// Selector of the segment whose limit is the processor number.
pub const PROCESSOR_SEGMENT: u32 = 0x53;

/// Process environment block.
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
    /// The critical section of this block.
    pub process_lock: u64,
}

impl Peb {
    /// Subsystem of the program: 2 with windows, 3 for console.
    pub const SUBSYSTEM: u64 = 0x128;
    /// How many processors there are.
    pub const PROCESSORS: u64 = 0xB8;
    /// The critical section of the loader. Chromium looks there at who has it.
    pub const LOADER_LOCK: u64 = 0x110;
    pub const SESSION: u64 = 0x2C0;
}

/// Request of `CREATE_USER_PROCESS`, specific to windrost.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NewProcess {
    pub image_path: UnicodeString,
    pub command_line: UnicodeString,
    pub current_directory: UnicodeString,
    pub environment: *const u16,
    /// In 16-bit units, with the final double null.
    pub environment_length: u64,
    pub standard: [u64; 3],
    pub inherit: u32,
    pub suspended: u32,
    /// Combination of `NewProcess::NEW_GROUP` and `NewProcess::NO_CONSOLE`, and from
    /// `NewProcess::PRIORITY` on its priority class, or zero if none is chosen.
    pub flags: u64,
    /// Resultado.
    pub process: u64,
    pub thread: u64,
    pub process_id: u64,
    pub thread_id: u64,
    /// The new console that still lacks its window, or zero.
    pub console: u64,
    /// The virtual console it opens in, or zero.
    pub pseudo_console: u64,
    /// The process it inherits from, or zero if it is its creator.
    pub parent: u64,
    /// The only handles it inherits, if they are given.
    pub handles: *const u64,
    pub handle_count: u64,
    /// The jobs it is born in, besides those of its creator.
    pub jobs: *const u64,
    pub job_count: u64,
    /// The credentials it runs with, or zero for those of its creator.
    pub token: u64,
    /// The debug object that gets what happens in it, or zero.
    pub debug: u64,
    /// The program, instead of its path, or zero.
    pub section: u64,
}

impl NewProcess {
    /// Starts a group, which also ignores Ctrl+C.
    pub const NEW_GROUP: u64 = 1;
    /// Console notifications do not reach it.
    pub const NO_CONSOLE: u64 = 2;
    /// With a new console, in its own window.
    pub const NEW_CONSOLE: u64 = 4;
    /// Outside the jobs of its creator, if they allow it.
    pub const LEAVES_JOBS: u64 = 8;
    /// The programs that it opens are not debugged.
    pub const DEBUG_ONLY_THIS: u64 = 16;
    /// Someone else will put its threads. What is not given is the usual.
    pub const WITHOUT_THREAD: u64 = 32;
    /// Without a thread either: its memory is a copy of that of its parent.
    pub const COPY: u64 = 64;
    /// Bit where the priority class starts.
    pub const PRIORITY: u32 = 8;
}

/// Console: operations of `CONSOLE_CONTROL`, specific to windrost, and their data, which is that of
/// Win32.
pub mod console {
    /// Reads UTF-16 text: (destination, maximum, *`ReadControl`).
    pub const READ: u32 = 0;
    /// Reads events: (destination, maximum, *read, `PEEK` and `NO_WAIT`).
    pub const READ_RECORDS: u32 = 1;
    /// Adds events: (source, how many).
    pub const WRITE_RECORDS: u32 = 2;
    pub const FLUSH: u32 = 3;
    /// (*how many events there are)
    pub const COUNT: u32 = 4;
    /// (*modo)
    pub const GET_MODE: u32 = 5;
    /// (modo)
    pub const SET_MODE: u32 = 6;
    /// (*`ScreenInfo`)
    pub const GET_SCREEN: u32 = 7;
    /// (columna, fila)
    pub const SET_POSITION: u32 = 8;
    /// (color)
    pub const SET_ATTRIBUTE: u32 = 9;
    /// (height as a percentage, visible)
    pub const SET_CURSOR: u32 = 10;
    /// Reads or writes cells: (*`CharInfo`, how many, column, row).
    pub const READ_CELLS: u32 = 11;
    pub const WRITE_CELLS: u32 = 12;
    /// (destination, maximum, *length) and (source, length)
    pub const GET_TITLE: u32 = 13;
    pub const SET_TITLE: u32 = 14;
    /// Function that handles Ctrl+C in this process: (address)
    pub const SET_HANDLER: u32 = 15;
    /// (yes or no)
    pub const IGNORE_CONTROL_C: u32 = 16;
    /// (suceso, grupo)
    pub const SEND_CONTROL: u32 = 17;
    /// (destination, maximum, *how many)
    pub const PROCESSES: u32 = 18;
    /// Attaches this process to a console or detaches it: (`DETACH`..., process, *new console)
    pub const ATTACH: u32 = 19;
    /// Shows a console in a window of this process: (console, window, *`Host`)
    pub const HOST: u32 = 20;
    /// Resizes a console that has a window: (columns, rows)
    pub const RESIZE: u32 = 21;
    /// Looks at earlier lines, or later ones if negative: (how many)
    pub const LOOK: u32 = 22;
    /// Marca texto: (`UNSELECT`..., columna, fila)
    pub const SELECT: u32 = 23;
    /// The marked text: (destination, maximum, *length)
    pub const SELECTED: u32 = 24;
    /// Terminates the processes attached to the console.
    pub const CLOSE: u32 = 25;
    /// The window where this process's console is seen, or zero: (*window)
    pub const WINDOW: u32 = 26;
    /// A virtual console, which another program shows in its own way: (columns, rows, *handle)
    pub const NEW_PSEUDO: u32 = 27;
    /// What has to be sent to the terminal that shows it: (destination, maximum, *how much). Waits
    /// until there is something, and gives nothing when there is not going to be any more.
    pub const READ_PSEUDO: u32 = 28;
    /// Ends it. With a one, not until all its programs exit: (wait)
    pub const CLOSE_PSEUDO: u32 = 29;
    /// The code pages of what is read and what is written: (*two numbers)
    pub const GET_PAGES: u32 = 30;
    /// Changes one of them: (`FOR_INPUT` or `FOR_OUTPUT`, page, table, how many units it has). The
    /// table gives the letter of each byte and, after them, that of each pair whose first one is
    /// `LEAD`. Then can come those of three bytes, by the two that follow `FIRST_OF_THREE`, or the
    /// first `FOUR_LETTERS` of four, which are those of `four_bytes`. UTF-8 has none.
    pub const SET_PAGE: u32 = 31;
    /// Writes text in UTF-8, whatever the page: (source, how many bytes)
    pub const WRITE: u32 = 32;

    // For `SET_PAGE`.
    pub const FOR_INPUT: u32 = 0;
    pub const FOR_OUTPUT: u32 = 1;

    /// In the table of a page, the first byte of a pair.
    pub const LEAD: u16 = 0xFFFF;
    pub const FIRST_OF_THREE: u8 = 0x8F;
    /// The letters of GB18030 that take four bytes and one unit. Those of two units are in order
    /// from `FOUR_FAR`.
    pub const FOUR_LETTERS: usize = 39_420;
    pub const FOUR_FAR: u32 = 189_000;
    /// The most that a table has.
    pub const LONG_TABLE: usize = 2 << 16;

    /// The place of four bytes. The second one says that there are four: in the pairs it is higher.
    pub fn four_place(bytes: [u8; 4]) -> Option<u32> {
        const STARTS: [u8; 4] = [0x81, 0x30, 0x81, 0x30];
        const COUNTS: [u32; 4] = [126, 10, 126, 10];
        let mut place = 0;
        for at in 0..4 {
            let digit = bytes[at].checked_sub(STARTS[at])? as u32;
            if digit >= COUNTS[at] {
                return None;
            }
            place = place * COUNTS[at] + digit;
        }
        Some(place)
    }

    pub fn four_bytes(place: u32) -> [u8; 4] {
        let [first, second] = [place / 12_600, place / 1260 % 10].map(|digit| digit as u8);
        let [third, fourth] = [place / 10 % 126, place % 10].map(|digit| digit as u8);
        [0x81 + first, 0x30 + second, 0x81 + third, 0x30 + fourth]
    }
    pub const UTF8: u32 = 65001;

    // For `ATTACH`. To that of another process, which with `PARENT` is the one that created this
    // one.
    pub const DETACH: u32 = 0;
    pub const OF_PROCESS: u32 = 1;
    pub const NEW: u32 = 2;
    pub const PARENT: u32 = u32::MAX;

    // For `SELECT`.
    pub const UNSELECT: u32 = 0;
    pub const START: u32 = 1;
    pub const EXTEND: u32 = 2;

    // Messages for the window of a console: the title has changed, and nobody is left.
    pub const TITLE_CHANGED: u32 = 0x8001;
    pub const ENDED: u32 = 0x8002;

    pub const PEEK: u32 = 1;
    pub const NO_WAIT: u32 = 2;

    pub const PROCESSED_INPUT: u32 = 0x1;
    pub const LINE_INPUT: u32 = 0x2;
    pub const ECHO_INPUT: u32 = 0x4;
    /// Special keys arrive as escape sequences.
    pub const VIRTUAL_INPUT: u32 = 0x200;
    pub const DEFAULT_INPUT: u32 = 0x1F7;

    pub const PROCESSED_OUTPUT: u32 = 0x1;
    pub const WRAP_OUTPUT: u32 = 0x2;
    /// Escape sequences are understood.
    pub const VIRTUAL_OUTPUT: u32 = 0x4;
    pub const NO_AUTO_RETURN: u32 = 0x8;
    pub const DEFAULT_OUTPUT: u32 = PROCESSED_OUTPUT | WRAP_OUTPUT;

    pub const CONTROL_C: u32 = 0;
    pub const CONTROL_BREAK: u32 = 1;
    pub const CONTROL_CLOSE: u32 = 2;
    pub const CONTROL_SIGN_OUT: u32 = 5;
    pub const CONTROL_SHUTDOWN: u32 = 6;

    // State of the modifier keys.
    pub const RIGHT_ALT: u32 = 0x1;
    pub const LEFT_ALT: u32 = 0x2;
    pub const RIGHT_CONTROL: u32 = 0x4;
    pub const LEFT_CONTROL: u32 = 0x8;
    pub const SHIFT: u32 = 0x10;
    pub const NUM_LOCK: u32 = 0x20;
    pub const SCROLL_LOCK: u32 = 0x40;
    pub const CAPS_LOCK: u32 = 0x80;
    pub const ENHANCED: u32 = 0x100;

    /// `INPUT_RECORD`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct InputRecord {
        pub kind: u16,
        pub padding: u16,
        pub down: u32,
        pub repeat: u16,
        pub key: u16,
        pub scan: u16,
        pub character: u16,
        pub state: u32,
    }

    impl InputRecord {
        pub const KEY: u16 = 1;
    }

    /// What changes a text read.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct ReadControl {
        /// Units already in the destination and on the screen.
        pub initial: u32,
        /// Control characters that end the read: one bit for each.
        pub wakeup: u32,
        /// Result: units read.
        pub count: u32,
        /// Result: the state of the keys, such as Shift, when one of those characters ended it.
        pub state: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct ScreenInfo {
        pub columns: u16,
        pub rows: u16,
        pub column: u16,
        pub row: u16,
        pub attribute: u16,
        pub cursor_size: u16,
        pub cursor_visible: u32,
    }

    /// What is received by whoever shows a console in its window.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Host {
        pub input: u64,
        pub output: u64,
        /// What each letter measures.
        pub width: u32,
        pub height: u32,
    }

    /// `CHAR_INFO`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct CharInfo {
        pub character: u16,
        pub attribute: u16,
    }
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

// Positions that Windows programs take as fixed.
const _: () = {
    use core::mem::offset_of;
    assert!(offset_of!(Teb, self_pointer) == 0x30);
    assert!(offset_of!(Teb, peb) == 0x60);
    assert!(offset_of!(Teb, last_error) == 0x68);
    assert!(size_of::<Context>() == 0x4D0);
    assert!(offset_of!(Context, registers) == 0x78);
    assert!(offset_of!(Context, rip) == 0xF8);
    assert!(offset_of!(Context, float) == 0x100);
    assert!(size_of::<ExceptionRecord>() == 0x98);
    assert!(size_of::<ContextExtension>() == 0x20);
    assert!(size_of::<ExtendedRegisters>() == 0x140);
    assert!(offset_of!(ExceptionFrame, extension) == size_of::<Context>());
    // `ntdll` repeats these two in assembly.
    assert!(offset_of!(ExceptionFrame, record) == 0x4F0);
    assert!(offset_of!(ExceptionFrame, rip) == 0x590);
    assert!(offset_of!(Peb, image_base) == 0x10);
    assert!(offset_of!(Peb, process_heap) == 0x30);
    assert!(offset_of!(ProcessParameters, standard_output) == 0x28);
    assert!(offset_of!(ProcessParameters, command_line) == 0x70);
    assert!(offset_of!(ProcessParameters, environment) == 0x80);
    assert!(size_of::<FileDirectoryInformation>() == 64);
    assert!(size_of::<ObjectAttributes>() == 48);
};

/// Windows version that is declared: 10, as Windows does to programs that do not say they know a
/// newer one.
pub const WINDOWS_VERSION: [u32; 3] = [10, 0, 19045];
