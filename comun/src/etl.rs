//! The files of traces (`.etl`), as those of Windows, and the blocks that whoever reads a session
//! receives, which are the same.
//!
//! Microsoft only documents a part of it (`TRACE_LOGFILE_HEADER`, `EVENT_HEADER`,
//! `EVENT_TRACE_HEADER`). The rest is taken from public descriptions and readers, and checked with
//! files made by a real Windows.
//!
//! A file is a row of blocks. Each one has a `BlockHeader` and then events, that start at
//! multiples of 8. The first event of the first block is what the session was like (`LogHeader`).

use crate::mof::class;
use crate::trace::{EventHeader, Guid, header_flag};

/// `WMI_BUFFER_HEADER`
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct BlockHeader {
    /// What it takes in the file.
    pub size: u32,
    pub saved: u32,
    pub current: u32,
    pub references: i32,
    /// When it was delivered, with the clock of the session.
    pub time: i64,
    pub number: i64,
    pub clock: u64,
    pub processor: u16,
    pub session: u16,
    /// In the first block, how the rest are compressed.
    pub state: u32,
    /// How much of it is used, this included, once it is not compressed.
    pub filled: u32,
    pub flags: u16,
    pub kind: u16,
    pub reference: [i64; 2],
}

pub mod block_flag {
    /// The last one of those that are delivered at once.
    pub const FLUSH_MARKER: u16 = 1;
    pub const EVENTS_LOST: u16 = 2;
    /// `processor` has the 16 bits.
    pub const PROCESSOR_INDEX: u16 = 0x20;
    pub const COMPRESSED: u16 = 0x40;
}

pub mod block_kind {
    pub const GENERIC: u16 = 0;
    pub const HEADER: u16 = 4;
}

/// What `state` has in every file, compressed or not: `COMPRESSION_FORMAT_XPRESS`.
pub const XPRESS: u32 = 3;
/// What is left at the end of a block. The size of an event is never this one.
pub const FILLER: u8 = 0xFF;

/// `TRACE_LOGFILE_HEADER`
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct LogHeader {
    pub block_size: u32,
    pub version: [u8; 4],
    pub build: u32,
    pub processors: u32,
    pub ended: i64,
    pub tick: u32,
    pub max_file: u32,
    pub mode: u32,
    pub blocks: u32,
    pub start_blocks: u32,
    pub pointer_size: u32,
    pub lost_events: u32,
    pub speed_mhz: u32,
    /// Where the texts are. In a file they mean nothing: they go after this.
    pub name: u64,
    pub file: u64,
    pub zone: Zone,
    pub booted: i64,
    pub frequency: i64,
    pub started: i64,
    /// One of `trace::clock`.
    pub clock: u32,
    pub lost_blocks: u32,
}

/// `TIME_ZONE_INFORMATION`, and the gap behind it.
pub type Zone = [u32; 44];

const _: () = assert!(size_of::<BlockHeader>() == 0x48 && size_of::<LogHeader>() == 0x118);

impl Default for LogHeader {
    fn default() -> Self {
        // SAFETY: it is made of integers.
        unsafe { core::mem::zeroed() }
    }
}

/// What whoever reads a session receives when it starts.
#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct Live {
    pub header: LogHeader,
    /// What the clock said when it started.
    pub counter: i64,
}

/// The kinds of header, in the third byte of each event. Of those that come in pairs, this is the
/// one of 64 bits: they only differ in the size of the pointers that the data has.
pub mod kind {
    pub const SYSTEM_32: u8 = 1;
    pub const SYSTEM: u8 = 2;
    pub const COMPACT_32: u8 = 3;
    pub const COMPACT: u8 = 4;
    pub const CLASSIC_32: u8 = 0x0A;
    pub const INSTANCE_32: u8 = 0x0B;
    pub const PERFORMANCE_32: u8 = 0x10;
    pub const PERFORMANCE: u8 = 0x11;
    pub const EVENT_32: u8 = 0x12;
    pub const EVENT: u8 = 0x13;
    pub const CLASSIC: u8 = 0x14;
    pub const INSTANCE: u8 = 0x15;
}

/// The fourth byte: that of all of them, and that of the messages.
const IS_EVENT: u8 = 0xC0;
const IS_MESSAGE: u8 = 0x90;

/// `TRACE_MESSAGE_*`: what comes before the data of a message, in this order.
pub mod message {
    pub const SEQUENCE: u16 = 1;
    pub const GUID: u16 = 2;
    pub const COMPONENT: u16 = 4;
    pub const TIME: u16 = 8;
    /// The same, for those of before Windows Vista.
    pub const COUNTER: u16 = 0x10;
    pub const WHO: u16 = 0x20;
    pub const IS_32_BIT: u16 = 0x40;
    pub const IS_64_BIT: u16 = 0x80;
}

/// `EVENT_HEADER_EXT_TYPE_INSTANCE_INFO`: its number, that of its parent, and the class of this one.
pub const INSTANCE_INFO: u16 = 4;
const INSTANCE_SIZE: usize = 24;

const EVENT_SIZE: usize = 0x50;
const CLASSIC_SIZE: usize = 0x30;
const SYSTEM_SIZE: usize = 0x20;
const COMPACT_SIZE: usize = 0x18;
const PERFORMANCE_SIZE: usize = 0x10;
const MESSAGE_SIZE: usize = 8;
const EXTRA_SIZE: usize = 8;

/// Who the events of the kernel that do not say it are of.
pub const NOBODY: u32 = u32::MAX;

/// `EVENT_TRACE_GROUP_*`: how the classes of the kernel are kept.
const GROUPS: [(u8, Guid); 19] = [
    (0x00, class::EVENT_TRACE),
    (0x01, class::DISK_IO),
    (0x02, class::PAGE_FAULT),
    (0x03, class::PROCESS),
    (0x04, class::FILE_IO),
    (0x05, class::THREAD),
    (0x06, class::TCP_IP),
    (0x08, class::UDP_IP),
    (0x09, class::REGISTRY),
    (0x0B, class::CONFIG),
    (0x0F, class::PERF_INFO),
    (0x10, HEAP),
    (0x11, OBJECT),
    (0x14, class::IMAGE),
    (0x17, CRITICAL_SECTION),
    (0x18, STACK_WALK),
    (0x1A, class::ALPC),
    (0x1B, class::SPLIT_IO),
    (0x1C, THREAD_POOL),
];

/// 222962ab-6180-4b88-a825-346b75f2a24a
const HEAP: Guid = [
    0xAB, 0x62, 0x29, 0x22, 0x80, 0x61, 0x88, 0x4B, 0xA8, 0x25, 0x34, 0x6B, 0x75, 0xF2, 0xA2, 0x4A,
];
/// 89497f50-effe-4440-8cf2-ce6b1cdcaca7
const OBJECT: Guid = [
    0x50, 0x7F, 0x49, 0x89, 0xFE, 0xEF, 0x40, 0x44, 0x8C, 0xF2, 0xCE, 0x6B, 0x1C, 0xDC, 0xAC, 0xA7,
];
/// 3ac66736-cc59-4cff-8115-8df50e39816b
const CRITICAL_SECTION: Guid = [
    0x36, 0x67, 0xC6, 0x3A, 0x59, 0xCC, 0xFF, 0x4C, 0x81, 0x15, 0x8D, 0xF5, 0x0E, 0x39, 0x81, 0x6B,
];
/// def2fe46-7bd6-4b80-bd94-f57fe20d0ce3
const STACK_WALK: Guid = [
    0x46, 0xFE, 0xF2, 0xDE, 0xD6, 0x7B, 0x80, 0x4B, 0xBD, 0x94, 0xF5, 0x7F, 0xE2, 0x0D, 0x0C, 0xE3,
];
/// c861d0e2-a2c1-4d36-9f9c-970bab943a12
const THREAD_POOL: Guid = [
    0xE2, 0xD0, 0x61, 0xC8, 0xC1, 0xA2, 0x36, 0x4D, 0x9F, 0x9C, 0x97, 0x0B, 0xAB, 0x94, 0x3A, 0x12,
];

/// When a program is loaded, which goes with what processes do and not with the images.
const LOAD: (u16, u8) = (0x030A, 10);

/// `HookId`: how an event of the kernel is kept.
pub fn hook_of(provider: &Guid, opcode: u8) -> Option<u16> {
    if (*provider, opcode) == (class::IMAGE, LOAD.1) {
        return Some(LOAD.0);
    }
    let (group, _) = GROUPS.iter().find(|one| one.1 == *provider)?;
    Some(u16::from(*group) << 8 | u16::from(opcode))
}

/// The class of one, or zeros if it is not one of those that are documented.
pub fn class_of(hook: u16) -> Guid {
    if hook == LOAD.0 {
        return class::IMAGE;
    }
    let group = (hook >> 8) as u8;
    let found = GROUPS.iter().find(|one| one.0 == group);
    found.map(|one| one.1).unwrap_or_default()
}

pub fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: it is only used with structures that have no gaps.
    unsafe { core::slice::from_raw_parts((&raw const *value).cast(), size_of::<T>()) }
}

/// A structure of integers at the start of some bytes.
fn read<T: Copy>(bytes: &[u8]) -> Option<T> {
    let bytes = bytes.get(..size_of::<T>())?;
    // SAFETY: it is only used with integers, and with structures made of them.
    Some(unsafe { bytes.as_ptr().cast::<T>().read_unaligned() })
}

impl BlockHeader {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        read(bytes)
    }

    /// Whether it can be one, or it is room that has not been used.
    pub fn is_valid(&self) -> bool {
        let is_compressed = self.flags & block_flag::COMPRESSED != 0;
        self.size as usize >= size_of::<Self>() && (is_compressed || self.used() <= self.size)
    }

    /// How much of it is used, once it is not compressed.
    pub fn used(&self) -> u32 {
        match self.filled {
            0 => self.saved,
            filled => filled,
        }
    }

    pub fn processor(&self) -> u16 {
        match self.flags & block_flag::PROCESSOR_INDEX {
            0 => self.processor & 0xFF,
            _ => self.processor,
        }
    }
}

// --- Writing ---

/// How an event is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Event,
    Classic,
    Instance,
    Message(u16),
    /// Of the kernel, with who it is of or without it.
    System(u16),
    Performance(u16),
}

/// One that is going to be written.
#[derive(Clone, Copy)]
pub struct New<'a, I> {
    /// Of a message, `property` has what is wanted of it (`message`).
    pub header: &'a EventHeader,
    pub extras: I,
    pub data: &'a [u8],
    /// If it is of the kernel.
    pub hook: Option<u16>,
    /// Of a message, if it has one.
    pub sequence: u32,
}

impl<'a, I: Iterator<Item = (u16, &'a [u8])> + Clone> New<'a, I> {
    fn instance(&self) -> Option<&'a [u8]> {
        let mut extras = self.extras.clone();
        let (_, data) =
            extras.find(|one| one.0 == INSTANCE_INFO && one.1.len() == INSTANCE_SIZE)?;
        Some(data)
    }

    fn form(&self) -> Form {
        let header = self.header;
        let is_of_somebody = header.thread != NOBODY || header.process != NOBODY;
        match self.hook {
            Some(hook) if is_of_somebody => Form::System(hook),
            Some(hook) => Form::Performance(hook),
            None if header.flags & header_flag::MESSAGE != 0 => Form::Message(header.property),
            None if header.flags & header_flag::CLASSIC == 0 => Form::Event,
            None if self.instance().is_some() => Form::Instance,
            None => Form::Classic,
        }
    }

    /// How much it takes, without what is left up to a multiple of 8.
    pub fn size(&self) -> usize {
        let header = match self.form() {
            Form::Event => {
                let sizes = self.extras.clone().map(|(_, data)| extra_size(data.len()));
                EVENT_SIZE + sizes.sum::<usize>()
            }
            Form::Classic => CLASSIC_SIZE,
            Form::Instance => CLASSIC_SIZE + INSTANCE_SIZE,
            Form::Message(flags) => MESSAGE_SIZE + message_size(flags),
            Form::System(_) => SYSTEM_SIZE,
            Form::Performance(_) => PERFORMANCE_SIZE,
        };
        header + self.data.len()
    }

    /// Writes it, piece by piece. Its size has to fit in 16 bits.
    pub fn write(&self, mut put: impl FnMut(&[u8])) {
        let size = self.size() as u16;
        let header = self.header;
        let version = u16::from(header.version);
        // `EVENT_TRACE_HEADER`, up to the time.
        let classic = |kind: u8, put: &mut dyn FnMut(&[u8])| {
            put(&size.to_le_bytes());
            put(&[kind, IS_EVENT, header.opcode, header.level]);
            put(&version.to_le_bytes());
            put(&header.thread.to_le_bytes());
            put(&header.process.to_le_bytes());
            put(&header.time.to_le_bytes());
            put(&header.provider);
            put(&header.kernel_time.to_le_bytes());
            put(&header.user_time.to_le_bytes());
        };
        match self.form() {
            Form::Event => {
                let count = self.extras.clone().count();
                let mut own = *header;
                own.size = size;
                own.kind = u16::from_le_bytes([kind::EVENT, IS_EVENT]);
                own.flags &= !header_flag::EXTENDED;
                if count != 0 {
                    own.flags |= header_flag::EXTENDED;
                }
                put(bytes_of(&own));
                for (index, (kind, data)) in self.extras.clone().enumerate() {
                    let whole = extra_size(data.len());
                    let is_followed = u16::from(index + 1 != count);
                    for part in [whole as u16, kind, is_followed, data.len() as u16] {
                        put(&part.to_le_bytes());
                    }
                    put(data);
                    put(&[0; 8][..whole - EXTRA_SIZE - data.len()]);
                }
            }
            Form::Classic => classic(kind::CLASSIC, &mut put),
            Form::Instance => {
                classic(kind::INSTANCE, &mut put);
                put(self.instance().unwrap_or(&[0; INSTANCE_SIZE]));
            }
            Form::Message(flags) => {
                put(&size.to_le_bytes());
                put(&[0, IS_MESSAGE]);
                put(&header.id.to_le_bytes());
                put(&flags.to_le_bytes());
                let has = |flag: u16| flags & flag != 0;
                if has(message::SEQUENCE) {
                    put(&self.sequence.to_le_bytes());
                }
                if has(message::GUID) {
                    put(&header.provider);
                } else if has(message::COMPONENT) {
                    put(&header.provider[..4]);
                }
                if has(message::TIME | message::COUNTER) {
                    put(&header.time.to_le_bytes());
                }
                if has(message::WHO) {
                    put(&header.thread.to_le_bytes());
                    put(&header.process.to_le_bytes());
                }
            }
            Form::System(hook) | Form::Performance(hook) => {
                let is_of_somebody = matches!(self.form(), Form::System(_));
                put(&version.to_le_bytes());
                put(&[
                    match is_of_somebody {
                        true => kind::SYSTEM,
                        false => kind::PERFORMANCE,
                    },
                    IS_EVENT,
                ]);
                put(&size.to_le_bytes());
                put(&hook.to_le_bytes());
                if is_of_somebody {
                    put(&header.thread.to_le_bytes());
                    put(&header.process.to_le_bytes());
                }
                put(&header.time.to_le_bytes());
                if is_of_somebody {
                    put(&header.kernel_time.to_le_bytes());
                    put(&header.user_time.to_le_bytes());
                }
            }
        }
        put(self.data);
    }
}

fn extra_size(data: usize) -> usize {
    (EXTRA_SIZE + data).next_multiple_of(8)
}

fn message_size(flags: u16) -> usize {
    let has = |flag: u16, size: usize| if flags & flag != 0 { size } else { 0 };
    let who = match flags & message::GUID {
        0 => has(message::COMPONENT, 4),
        _ => 16,
    };
    has(message::SEQUENCE, 4)
        + who
        + has(message::TIME | message::COUNTER, 8)
        + has(message::WHO, 8)
}

/// How much the first event of a file takes, with its texts of so many units.
pub fn first_size(name: usize, file: usize) -> usize {
    SYSTEM_SIZE + size_of::<LogHeader>() + (name + file + 2) * 2
}

/// Writes it. The texts are added later, each one with its null.
pub fn write_first(live: &Live, texts: usize, mut put: impl FnMut(&[u8])) {
    let size = SYSTEM_SIZE + size_of::<LogHeader>() + texts;
    let header = EventHeader {
        time: live.counter,
        version: 2,
        ..EventHeader::default()
    };
    let new = New {
        header: &header,
        extras: core::iter::empty(),
        data: bytes_of(&live.header),
        hook: Some(0),
        sequence: 0,
    };
    let mut place = 0;
    new.write(|bytes| {
        // The size also counts the texts.
        match place {
            4 => put(&(size as u16).to_le_bytes()),
            _ => put(bytes),
        }
        place += bytes.len();
    });
}

// --- Reading ---

/// An event that has been read.
#[derive(Clone, Copy, Debug)]
pub struct Found<'a> {
    pub header: EventHeader,
    /// With what is left up to a multiple of 8.
    pub size: usize,
    /// Some messages do not say it.
    pub has_time: bool,
    pub data: &'a [u8],
    extras: &'a [u8],
    instance: Option<&'a [u8]>,
}

/// It does not make sense.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wrong;

impl<'a> Found<'a> {
    /// The one that these bytes start with. `None` if there are no more in the block.
    pub fn read(bytes: &'a [u8]) -> Option<Result<Self, Wrong>> {
        let start: [u8; 8] = bytes.get(..8)?.try_into().ok()?;
        // What is left is filled with zeros or with this.
        if start == [0; 8] || start == [FILLER; 8] {
            return None;
        }
        Some(Self::parse(bytes, start).ok_or(Wrong))
    }

    fn parse(bytes: &'a [u8], start: [u8; 8]) -> Option<Self> {
        let half = |at: usize| u16::from_le_bytes([start[at], start[at + 1]]);
        let kind = start[2];
        if start[3] == IS_MESSAGE {
            return Self::message(bytes, half(0).into(), half(4), half(6));
        }
        if start[3] != IS_EVENT {
            return None;
        }
        let (size, header) = match kind {
            kind::SYSTEM_32 | kind::SYSTEM => (half(4), SYSTEM_SIZE),
            kind::COMPACT_32 | kind::COMPACT => (half(4), COMPACT_SIZE),
            kind::PERFORMANCE_32 | kind::PERFORMANCE => (half(4), PERFORMANCE_SIZE),
            kind::CLASSIC_32 | kind::CLASSIC => (half(0), CLASSIC_SIZE),
            kind::INSTANCE_32 | kind::INSTANCE => (half(0), CLASSIC_SIZE + INSTANCE_SIZE),
            kind::EVENT_32 | kind::EVENT => (half(0), EVENT_SIZE),
            _ => return None,
        };
        let whole = bytes.get(..size.into())?;
        let (head, mut data) = whole.split_at_checked(header)?;
        let word = |at: usize| read::<u32>(&head[at..]);
        let is_32 = matches!(
            kind,
            kind::SYSTEM_32
                | kind::COMPACT_32
                | kind::PERFORMANCE_32
                | kind::CLASSIC_32
                | kind::INSTANCE_32
        );
        let mut found = EventHeader {
            size,
            kind: half(2),
            flags: header_flag::CLASSIC
                | match is_32 {
                    true => header_flag::IS_32_BIT,
                    false => header_flag::IS_64_BIT,
                },
            ..EventHeader::default()
        };
        let mut extras: &[u8] = &[];
        let mut instance = None;
        match kind {
            kind::EVENT_32 | kind::EVENT => {
                found = read(head)?;
                if found.flags & header_flag::EXTENDED != 0 {
                    let mut rest = data;
                    loop {
                        let (one, next) = split_extra(rest)?;
                        rest = next;
                        if !one.is_followed {
                            break;
                        }
                    }
                    (extras, data) = data.split_at(data.len() - rest.len());
                }
            }
            kind::CLASSIC_32 | kind::CLASSIC | kind::INSTANCE_32 | kind::INSTANCE => {
                (found.opcode, found.level, found.version) = (start[4], start[5], start[6]);
                (found.thread, found.process) = (word(8)?, word(12)?);
                found.time = read(&head[16..])?;
                found.provider = read(&head[24..])?;
                (found.kernel_time, found.user_time) = (word(40)?, word(44)?);
                if header > CLASSIC_SIZE {
                    instance = Some(&head[CLASSIC_SIZE..]);
                }
            }
            _ => {
                let hook = half(6);
                (found.version, found.opcode) = (start[0], hook as u8);
                found.provider = class_of(hook);
                (found.thread, found.process) = (NOBODY, NOBODY);
                let mut time = 8;
                if header > PERFORMANCE_SIZE {
                    (found.thread, found.process) = (word(8)?, word(12)?);
                    time = 16;
                }
                if header == SYSTEM_SIZE {
                    (found.kernel_time, found.user_time) = (word(24)?, word(28)?);
                }
                found.time = read(&head[time..])?;
            }
        }
        Some(Self {
            header: found,
            size: whole.len().next_multiple_of(8),
            has_time: true,
            data,
            extras,
            instance,
        })
    }

    fn message(bytes: &'a [u8], size: usize, id: u16, flags: u16) -> Option<Self> {
        let whole = bytes.get(..size)?;
        let (head, data) = whole.split_at_checked(MESSAGE_SIZE + message_size(flags))?;
        let mut rest = &head[MESSAGE_SIZE..];
        let mut next = |size: usize| {
            let (one, others) = rest.split_at_checked(size)?;
            rest = others;
            Some(one)
        };
        let has = |flag: u16| flags & flag != 0;
        let mut header = EventHeader {
            size: size as u16,
            kind: u16::from_le_bytes([0, IS_MESSAGE]),
            flags: header_flag::MESSAGE
                | match has(message::IS_32_BIT) {
                    true => header_flag::IS_32_BIT,
                    false => header_flag::IS_64_BIT,
                },
            id,
            ..EventHeader::default()
        };
        if has(message::SEQUENCE) {
            next(4)?;
        }
        if has(message::GUID) {
            header.provider = read(next(16)?)?;
        } else if has(message::COMPONENT) {
            header.provider[..4].copy_from_slice(next(4)?);
        }
        let has_time = has(message::TIME | message::COUNTER);
        if has_time {
            header.time = read(next(8)?)?;
        }
        if has(message::WHO) {
            header.thread = read(next(4)?)?;
            header.process = read(next(4)?)?;
        }
        Some(Self {
            header,
            size: size.next_multiple_of(8),
            has_time,
            data,
            extras: &[],
            instance: None,
        })
    }

    /// Its kind and its data.
    pub fn extras(&self) -> impl Iterator<Item = (u16, &'a [u8])> + use<'a> {
        let mut rest = self.extras;
        let own = core::iter::from_fn(move || {
            let (one, next) = split_extra(rest)?;
            rest = next;
            Some((one.kind, one.data))
        });
        let instance = self.instance.map(|data| (INSTANCE_INFO, data));
        instance.into_iter().chain(own)
    }
}

struct FoundExtra<'a> {
    kind: u16,
    is_followed: bool,
    data: &'a [u8],
}

fn split_extra(bytes: &[u8]) -> Option<(FoundExtra<'_>, &[u8])> {
    let [_, kind, linkage, size]: [u16; 4] = read(bytes)?;
    let data = bytes.get(EXTRA_SIZE..EXTRA_SIZE + usize::from(size))?;
    let one = FoundExtra {
        kind,
        is_followed: linkage & 1 != 0,
        data,
    };
    // The last one can reach the end, if there is no data.
    Some((one, bytes.get(extra_size(size.into())..).unwrap_or(&[])))
}

impl Live {
    /// What the first block of a file says, and its texts, each one with its null.
    pub fn read(block: &[u8]) -> Option<(Self, &[u8])> {
        const ZONE: usize = 0x48;
        let event = Found::read(block.get(size_of::<BlockHeader>()..)?)?.ok()?;
        let is_first = event.header.provider == class::EVENT_TRACE && event.header.opcode == 0;
        if !is_first {
            return None;
        }
        let word = |at: usize| read::<u32>(event.data.get(at..)?);
        let mut header = LogHeader::default();
        // The pointers of 32 bits are smaller.
        let gap = match word(0x2C)? {
            4 => 8,
            8 => 0,
            _ => return None,
        };
        let size = size_of::<LogHeader>() - gap;
        let (own, texts) = event.data.split_at_checked(size)?;
        // SAFETY: it is made of integers.
        let target = unsafe {
            core::slice::from_raw_parts_mut((&raw mut header).cast::<u8>(), size_of::<LogHeader>())
        };
        target[..ZONE - 16].copy_from_slice(&own[..ZONE - 16]);
        target[ZONE..].copy_from_slice(&own[ZONE - gap..]);
        let counter = event.header.time;
        Some((Self { header, counter }, texts))
    }
}

/// When the first event of a block that is not compressed was.
pub fn first_time(events: &[u8]) -> Option<i64> {
    // Its header is enough, and it can be cut.
    let start: [u8; 8] = events.get(..8)?.try_into().ok()?;
    if start[3] == IS_MESSAGE {
        let flags = u16::from_le_bytes([start[6], start[7]]);
        let has_time = flags & (message::TIME | message::COUNTER) != 0;
        let before = message_size(flags & (message::SEQUENCE | message::GUID | message::COMPONENT));
        return has_time.then(|| read(events.get(MESSAGE_SIZE + before..)?))?;
    }
    let at = match (start[2], start[3]) {
        (kind::PERFORMANCE_32 | kind::PERFORMANCE, IS_EVENT) => 8,
        (_, IS_EVENT) => 16,
        _ => return None,
    };
    read(events.get(at..)?)
}

/// Undoes the plain LZ77 of XPRESS (MS-XCA), until one of the two ends. Gives how much there is in
/// `target`, or nothing if it does not make sense.
pub fn expand(source: &[u8], target: &mut [u8]) -> Option<usize> {
    let mut to = 0;
    expand_from(source, target, &mut to)?;
    Some(to)
}

/// The same, of something that is cut: what can be known of it.
pub fn expand_start(source: &[u8], target: &mut [u8]) -> usize {
    let mut to = 0;
    _ = expand_from(source, target, &mut to);
    to
}

fn expand_from(source: &[u8], target: &mut [u8], done: &mut usize) -> Option<()> {
    /// The length that says that there is more of it behind, in each of its places.
    const MOST: [usize; 3] = [7, 15, 255];
    let (mut from, mut to) = (0, 0);
    let (mut flags, mut left) = (0_u32, 0);
    // A byte is shared by two lengths.
    let mut shared: Option<u8> = None;
    while to < target.len() && from < source.len() {
        *done = to;
        if left == 0 {
            flags = read(source.get(from..)?)?;
            from += 4;
            left = 32;
            continue;
        }
        left -= 1;
        if flags >> left & 1 == 0 {
            target[to] = source[from];
            (from, to) = (from + 1, to + 1);
            continue;
        }
        let both = usize::from(read::<u16>(source.get(from..)?)?);
        from += 2;
        let (distance, mut length) = ((both >> 3) + 1, both & 7);
        if length == MOST[0] {
            length = match shared.take() {
                Some(byte) => usize::from(byte >> 4),
                None => {
                    let byte = *source.get(from)?;
                    from += 1;
                    shared = Some(byte);
                    usize::from(byte & 15)
                }
            };
            if length == MOST[1] {
                length = usize::from(*source.get(from)?);
                from += 1;
                if length == MOST[2] {
                    length = usize::from(read::<u16>(source.get(from..)?)?);
                    from += 2;
                    if length == 0 {
                        length = read::<u32>(source.get(from..)?)? as usize;
                        from += 4;
                    }
                    length = length.checked_sub(MOST[0] + MOST[1])?;
                }
                length += MOST[1];
            }
            length += MOST[0];
        }
        let start = to.checked_sub(distance)?;
        let end = (to + length + 3).min(target.len());
        // What it copies can be what it has just written.
        for at in 0..end - to {
            target[to + at] = target[start + at];
        }
        to = end;
    }
    *done = to;
    Some(())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;

    type Extras<'a> = &'a [(u16, &'a [u8])];

    fn written(header: &EventHeader, extras: Extras, data: &[u8], hook: Option<u16>) -> Vec<u8> {
        let new = New {
            header,
            extras: extras.iter().copied(),
            data,
            hook,
            sequence: 5,
        };
        let mut bytes = Vec::new();
        new.write(|piece| bytes.extend_from_slice(piece));
        assert_eq!(bytes.len(), new.size());
        bytes
    }

    const SOMEBODY: EventHeader = EventHeader {
        size: 0,
        kind: 0,
        flags: header_flag::IS_64_BIT,
        property: 0,
        thread: 7,
        process: 8,
        time: 99,
        provider: class::PROCESS,
        id: 3,
        version: 2,
        channel: 0,
        level: 4,
        opcode: 10,
        task: 0,
        keyword: 6,
        kernel_time: 1,
        user_time: 2,
        activity: [9; 16],
    };

    fn check(bytes: &[u8], expected: &EventHeader, extras: Extras) {
        let found = Found::read(bytes).unwrap().unwrap();
        assert_eq!(found.header.size as usize, bytes.len());
        assert_eq!(found.size, bytes.len().next_multiple_of(8));
        assert_eq!(found.data, b"datos");
        let own = found.header;
        assert_eq!(
            (own.provider, own.opcode, own.thread, own.process, own.time),
            (
                expected.provider,
                expected.opcode,
                expected.thread,
                expected.process,
                expected.time
            )
        );
        assert_eq!(first_time(bytes), Some(expected.time));
        assert_eq!(found.extras().collect::<Vec<_>>(), extras);
        // Cut anywhere, it is never read as if it were whole.
        for end in 8..bytes.len() {
            assert!(matches!(Found::read(&bytes[..end]), Some(Err(Wrong))));
        }
    }

    #[test]
    fn every_form() {
        let bytes = written(&SOMEBODY, &[], b"datos", None);
        assert_eq!(bytes[..4], [0x55, 0, 0x13, 0xC0]);
        check(&bytes, &SOMEBODY, &[]);
        let extras: Extras = &[(2, b"abc"), (3, &[1; 8]), (11, &[])];
        let bytes = written(&SOMEBODY, extras, b"datos", None);
        assert_eq!(bytes[0x50..0x5B], *b"\x10\0\x02\0\x01\0\x03\0abc");
        check(&bytes, &SOMEBODY, extras);

        let classic = EventHeader {
            flags: header_flag::CLASSIC,
            ..SOMEBODY
        };
        check(&written(&classic, &[], b"datos", None), &classic, &[]);
        let extras: Extras = &[(INSTANCE_INFO, &[3; 24])];
        let bytes = written(&classic, extras, b"datos", None);
        assert_eq!(bytes.len(), 0x48 + 5);
        check(&bytes, &classic, extras);

        let bytes = written(&classic, &[], b"datos", Some(0x030B));
        assert_eq!(bytes[..8], [2, 0, 2, 0xC0, 0x25, 0, 0x0B, 3]);
        let expected = EventHeader {
            opcode: 11,
            ..classic
        };
        check(&bytes, &expected, &[]);
        let nobody = EventHeader {
            thread: NOBODY,
            process: NOBODY,
            opcode: 11,
            ..classic
        };
        let bytes = written(&nobody, &[], b"datos", Some(0x030B));
        assert_eq!(bytes.len(), 0x15);
        check(&bytes, &nobody, &[]);
    }

    #[test]
    fn messages() {
        let asked = |property: u16| EventHeader {
            flags: header_flag::MESSAGE,
            property,
            opcode: 0,
            ..SOMEBODY
        };
        let all = message::SEQUENCE | message::GUID | message::TIME | message::WHO;
        let bytes = written(&asked(all), &[], b"datos", None);
        assert_eq!(bytes[..12], [0x31, 0, 0, 0x90, 3, 0, 0x2B, 0, 5, 0, 0, 0]);
        check(&bytes, &asked(all), &[]);
        let bytes = written(&asked(message::COMPONENT), &[], b"datos", None);
        let found = Found::read(&bytes).unwrap().unwrap();
        assert!(!found.has_time && found.header.thread == 0);
        assert_eq!(found.header.provider[..5], [0xD0, 0xA8, 0x6F, 0x3D, 0]);
        assert_eq!((found.data, found.header.id), (&b"datos"[..], 3));
        assert_eq!(first_time(&bytes), None);
    }

    #[test]
    fn nothing_and_nonsense() {
        assert!(Found::read(&[0; 64]).is_none() && Found::read(&[FILLER; 64]).is_none());
        assert!(Found::read(&[1; 4]).is_none());
        assert!(matches!(Found::read(&[1; 64]), Some(Err(Wrong))));
        // The extra data goes beyond the event.
        let mut bytes = written(&SOMEBODY, &[(2, b"abc")], b"", None);
        bytes[0x56] = 200;
        assert!(matches!(Found::read(&bytes), Some(Err(Wrong))));
    }

    #[test]
    fn hooks() {
        for (guid, opcode, hook) in [
            (class::IMAGE, 10, 0x030A),
            (class::IMAGE, 3, 0x1403),
            (class::PROCESS, 1, 0x0301),
            (class::THREAD, 36, 0x0524),
            (class::UDP_IP, 10, 0x080A),
            (class::PERF_INFO, 46, 0x0F2E),
        ] {
            assert_eq!(hook_of(&guid, opcode), Some(hook));
            assert_eq!(class_of(hook), guid);
        }
        assert_eq!(hook_of(&[1; 16], 1), None);
        assert_eq!(class_of(0x7F01), Guid::default());
    }

    #[test]
    fn first_block() {
        let mut live = Live {
            counter: 1234,
            ..Live::default()
        };
        live.header.pointer_size = 8;
        live.header.zone[0] = 77;
        live.header.booted = 55;
        live.header.lost_blocks = 3;
        let mut block = Vec::from([0; size_of::<BlockHeader>()]);
        write_first(&live, 8, |bytes| block.extend_from_slice(bytes));
        block.extend_from_slice(b"a\0\0\0b\0\0\0");
        assert_eq!(block.len(), 0x48 + first_size(1, 1));
        let (read, texts) = Live::read(&block).unwrap();
        assert_eq!((read.counter, read.header.booted), (1234, 55));
        assert_eq!((read.header.zone[0], read.header.lost_blocks), (77, 3));
        assert_eq!(texts, b"a\0\0\0b\0\0\0");
        // The same one, made by a Windows of 32 bits.
        let at = 0x48 + SYSTEM_SIZE;
        block[at + 0x2C] = 4;
        block.drain(at + 0x40..at + 0x48);
        block[0x4C] -= 8;
        let (read, texts) = Live::read(&block).unwrap();
        assert_eq!((read.header.zone[0], read.header.booted), (77, 55));
        assert_eq!((read.header.lost_blocks, texts.len()), (3, 8));
        assert!(Live::read(&block[..200]).is_none());
    }

    /// The examples of MS-XCA.
    #[test]
    fn expanded() {
        let letters = b"abcdefghijklmnopqrstuvwxyz";
        let source = [&[0x3F, 0, 0, 0][..], letters].concat();
        let mut target = [0; 26];
        assert_eq!(expand(&source, &mut target), Some(26));
        assert_eq!(&target, letters);
        let source = b"\xFF\xFF\xFF\x1Fabc\x17\x00\x0F\xFF\x26\x01";
        let mut target = [0; 300];
        assert_eq!(expand(source, &mut target), Some(300));
        assert!(target.chunks(3).all(|three| three == b"abc"));
        assert_eq!(expand(b"\xFF\xFF\xFF\xFF\x17\x00\x00", &mut target), None);
        assert_eq!(expand(&source[..8], &mut target), None);
        assert_eq!(expand_start(&source[..8], &mut target), 3);
    }
}
