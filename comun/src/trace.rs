//! Traces (ETW): what `kernel32` and the kernel say to each other, and how they are kept in a file.
//!
//! The format of the files of Windows is not described anywhere, so this one is of our own.

pub type Guid = [u8; 16];

pub mod operation {
    /// Starts a session: its `Settings`, which receive what is chosen in the end.
    pub const START: u32 = 0;
    /// What is asked, the session or 0 to look for it by its name, and its `Settings`.
    pub const CONTROL: u32 = 1;
    /// Where the sessions go, how many fit, and where to say how many there are.
    pub const LIST: u32 = 2;
    /// The session, and `Enable`.
    pub const ENABLE: u32 = 3;
    /// Where the handle goes, and `Provider`.
    pub const REGISTER: u32 = 4;
    /// A provider, and where its `State` goes.
    pub const STATE: u32 = 5;
    /// A provider, where the `Notice` goes, and where its data goes and how much fits.
    pub const NEXT_NOTICE: u32 = 6;
    /// A provider, the header of the event, and its pieces and how many.
    pub const WRITE: u32 = 7;
    /// The same, for a session.
    pub const WRITE_TO: u32 = 8;
    /// Where the handle goes, the name of the session and its length, and where the
    /// `FileHeader` goes.
    pub const OPEN_READER: u32 = 9;
    /// A reader, and where a block goes and how much fits.
    pub const READ: u32 = 10;
    /// A `question`, the provider, and where the answer goes, how much fits and how much there is.
    pub const PROVIDERS: u32 = 11;
    /// Waits for a provider to have been told everything, that many milliseconds at most.
    pub const WAIT_TOLD: u32 = 12;
}

/// What can be asked of a session.
pub mod control {
    pub const QUERY: u32 = 0;
    pub const STOP: u32 = 1;
    pub const UPDATE: u32 = 2;
    pub const FLUSH: u32 = 3;
    pub const NEXT_FILE: u32 = 4;
}

pub mod question {
    /// The identifiers of all of them.
    pub const LIST: u32 = 0;
    /// Who has registered one, and for whom it is on (`TRACE_GUID_INFO`).
    pub const INFO: u32 = 1;
}

/// `LogFileMode`.
pub mod mode {
    pub const SEQUENTIAL: u32 = 0x1;
    pub const CIRCULAR: u32 = 0x2;
    pub const APPEND: u32 = 0x4;
    pub const NEW_FILE: u32 = 0x8;
    pub const MS_FLUSH_TIMER: u32 = 0x10;
    pub const PREALLOCATE: u32 = 0x20;
    pub const REAL_TIME: u32 = 0x100;
    pub const DELAY_OPEN: u32 = 0x200;
    pub const BUFFERING: u32 = 0x400;
    pub const PRIVATE: u32 = 0x800;
    pub const USE_KBYTES: u32 = 0x2000;
    pub const PRIVATE_IN_PROCESS: u32 = 0x2_0000;
    pub const SYSTEM_LOGGER: u32 = 0x200_0000;
}

/// The only one that can be called like that, and its identifier: `SystemTraceControlGuid`,
/// 9e814aad-3204-11d2-9a82-006008a86939.
pub const KERNEL_LOGGER: &str = "NT Kernel Logger";
pub const SYSTEM_CONTROL: Guid = [
    0xAD, 0x4A, 0x81, 0x9E, 0x04, 0x32, 0xD2, 0x11, 0x9A, 0x82, 0x00, 0x60, 0x08, 0xA8, 0x69, 0x39,
];

/// `EnableFlags`: what is wanted of what the kernel does.
pub mod source {
    pub const PROCESS: u32 = 0x1;
    pub const THREAD: u32 = 0x2;
    pub const IMAGE_LOAD: u32 = 0x4;
    pub const SWITCH: u32 = 0x10;
    pub const SYSTEM_CALL: u32 = 0x80;
    pub const DISK_IO: u32 = 0x100;
    pub const DISK_FILE_IO: u32 = 0x200;
    pub const DISK_IO_INIT: u32 = 0x400;
    pub const DISPATCHER: u32 = 0x800;
    pub const PAGE_FAULTS: u32 = 0x1000;
    pub const VIRTUAL_ALLOC: u32 = 0x4000;
    pub const NETWORK: u32 = 0x1_0000;
    pub const ALPC: u32 = 0x10_0000;
    pub const PROFILE: u32 = 0x100_0000;
    pub const FILE_IO: u32 = 0x200_0000;
    pub const FILE_IO_INIT: u32 = 0x400_0000;
    /// It is not one: the configuration of the machine is not wanted.
    pub const NO_CONFIG: u32 = 0x1000_0000;
    /// Those that there are.
    pub const ALL: u32 = PROCESS
        | THREAD
        | IMAGE_LOAD
        | SWITCH
        | SYSTEM_CALL
        | DISK_IO
        | DISK_FILE_IO
        | DISK_IO_INIT
        | DISPATCHER
        | PAGE_FAULTS
        | VIRTUAL_ALLOC
        | NETWORK
        | ALPC
        | PROFILE
        | FILE_IO
        | FILE_IO_INIT
        | NO_CONFIG;
}

/// `ClientContext`: with what the events are dated.
pub mod clock {
    pub const COUNTER: u32 = 1;
    pub const SYSTEM_TIME: u32 = 2;
}

/// `EnableProperty`: what is added to the events.
pub mod property {
    pub const SID: u32 = 1;
    pub const TERMINAL_SESSION: u32 = 2;
    pub const STACK: u32 = 4;
    pub const IGNORE_KEYWORD_0: u32 = 0x10;
}

/// `ExtType`, in `EVENT_HEADER_EXTENDED_DATA_ITEM`.
pub mod extra {
    pub const RELATED_ACTIVITY: u16 = 1;
    pub const SID: u16 = 2;
    pub const TERMINAL_SESSION: u16 = 3;
    pub const STACK: u16 = 6;
    pub const EVENT_SCHEMA: u16 = 11;
    pub const PROVIDER_TRAITS: u16 = 12;
}

/// `Flags`, in `EVENT_HEADER`.
pub mod header_flag {
    pub const EXTENDED: u16 = 1;
    pub const STRING_ONLY: u16 = 4;
    pub const MESSAGE: u16 = 8;
    pub const IS_64_BIT: u16 = 0x40;
    pub const CLASSIC: u16 = 0x100;
}

/// Events larger than this are rejected, as in Windows.
pub const LARGEST_EVENT: usize = 64 << 10;
/// Where the shared page says how many times what is listened to has changed. It is only ours.
pub const GENERATION_AT: usize = 0xF00;

/// A session: what is asked of it and how it is going.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Settings {
    /// The texts, without a null. They have room for `TEXT` units, and receive those there are.
    pub name: u64,
    pub file: u64,
    pub name_length: u32,
    pub file_length: u32,
    pub id: u32,
    pub mode: u32,
    pub guid: Guid,
    /// In bytes.
    pub block_size: u32,
    pub least: u32,
    pub most: u32,
    /// In MB, or in KB with `USE_KBYTES`.
    pub max_file: u32,
    /// In seconds, or in milliseconds with `MS_FLUSH_TIMER`.
    pub flush_timer: u32,
    pub clock: u32,
    pub enable_flags: u32,
    pub blocks: u32,
    pub free_blocks: u32,
    pub lost_events: u32,
    pub written_blocks: u32,
    pub lost_blocks: u32,
    pub lost_real_time: u32,
    pub unused: u32,
    pub started: i64,
}

pub const TEXT: usize = 1024;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Enable {
    pub provider: Guid,
    /// 0 turns it off, 1 turns it on and 2 asks it for how it is.
    pub code: u32,
    pub level: u32,
    pub any: u64,
    pub all: u64,
    pub properties: u32,
    /// Of one of the old ones, `any` has its flags.
    pub is_classic: u32,
    /// Data for the provider.
    pub filter: u64,
    pub filter_size: u32,
    pub filter_type: u32,
    /// The only processes that count, if there is any.
    pub processes: u64,
    pub process_count: u32,
    /// Those events that count, or those that do not.
    pub event_count: u32,
    pub events: u64,
    pub events_in: u32,
    pub unused: u32,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Provider {
    pub guid: Guid,
    /// What a new thread of the process runs when there are notices, with `cookie`.
    pub routine: u64,
    pub cookie: u64,
    pub is_classic: u64,
}

/// What a provider has to say, for all the sessions at once.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct State {
    pub is_on: u32,
    pub level: u32,
    pub any: u64,
    pub all: u64,
    pub properties: u32,
    /// The session of one of the old ones.
    pub session: u32,
}

#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct Notice {
    pub state: State,
    pub code: u32,
    pub filter_type: u32,
    pub filter_size: u32,
    pub unused: u32,
}

/// `EVENT_HEADER`.
#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct EventHeader {
    pub size: u16,
    pub kind: u16,
    pub flags: u16,
    pub property: u16,
    pub thread: u32,
    pub process: u32,
    pub time: i64,
    pub provider: Guid,
    pub id: u16,
    pub version: u8,
    pub channel: u8,
    pub level: u8,
    pub opcode: u8,
    pub task: u16,
    pub keyword: u64,
    pub kernel_time: u32,
    pub user_time: u32,
    pub activity: Guid,
}

/// A piece of an event: of its data with kind 0, or one of the `extra`.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Piece {
    pub at: u64,
    pub size: u32,
    pub kind: u32,
}

/// Of a file, or of a session that is read while it runs. The first block of a file has it, and
/// then the name of the session and that of the file.
#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct FileHeader {
    pub magic: [u8; 8],
    pub block_size: u32,
    pub mode: u32,
    pub guid: Guid,
    pub started: i64,
    pub ended: i64,
    pub booted: i64,
    /// What the counter said when it started.
    pub counter: i64,
    pub frequency: i64,
    pub clock: u32,
    pub processors: u32,
    pub max_file: u32,
    pub blocks: u32,
    pub lost_events: u32,
    pub lost_blocks: u32,
    pub session: u32,
    pub name_length: u32,
    pub file_length: u32,
    pub unused: u32,
}

pub const MAGIC: [u8; 8] = *b"WINDROST";

/// Of each block of events.
#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct BlockHeader {
    /// How much of it is used, this included.
    pub used: u32,
    pub session: u32,
    /// They grow. In a circular file, the first one can be anywhere.
    pub number: u32,
    pub lost_events: u32,
}

/// Before each event. Then come its header, the extra pieces, each one with its `ExtraHeader`, and
/// the data. Everything starts at a multiple of 8.
#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct Record {
    /// All of it, with what is left up to a multiple of 8.
    pub size: u32,
    pub data_size: u32,
    pub extras: u16,
    pub processor: u16,
    pub unused: u32,
}

#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct ExtraHeader {
    pub kind: u16,
    pub size: u16,
    pub unused: u32,
}

/// Whether an event is one of those asked for.
pub fn is_wanted(state: &State, level: u8, keyword: u64) -> bool {
    let is_level = level == 0 || state.level == 0 || u32::from(level) <= state.level;
    let is_keyword = match keyword {
        0 => state.properties & property::IGNORE_KEYWORD_0 == 0,
        _ => (state.any == 0 || keyword & state.any != 0) && keyword & state.all == state.all,
    };
    state.is_on != 0 && is_level && is_keyword
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts() {
        assert_eq!(size_of::<EventHeader>(), 80);
        assert_eq!(size_of::<Record>() % 8, 0);
        assert_eq!(size_of::<BlockHeader>() % 8, 0);
    }

    #[test]
    fn wanted() {
        let state = State {
            is_on: 1,
            level: 3,
            any: 6,
            all: 4,
            ..State::default()
        };
        assert!(is_wanted(&state, 3, 4) && is_wanted(&state, 0, 0));
        assert!(!is_wanted(&state, 4, 4) && !is_wanted(&state, 3, 2));
        assert!(!is_wanted(&State { is_on: 0, ..state }, 3, 4));
    }
}
