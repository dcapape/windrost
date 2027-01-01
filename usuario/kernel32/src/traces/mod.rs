//! Traces (ETW). This part is for those that emit events; `sessions` starts and stops the sessions
//! that collect them, and `reading` reads them. The event log is in `event_log.rs`.

mod reading;
mod sessions;

use crate::other::GetCurrentProcessorNumber;
use crate::thread::GetCurrentThreadId;
use crate::{error, fail};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::etl::{INSTANCE_INFO, message};
use comun::nt::Status;
use comun::trace::{
    EventHeader, GENERATION_AT, Guid, LARGEST_EVENT, Notice, Piece, Provider, State, extra,
    header_flag, is_wanted, operation, property,
};
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtTrace(operation: u32, a: u64, b: u64, c: u64, d: u64, e: u64) -> Status;
    fn NtClose(handle: u64) -> Status;
    fn RtlNtStatusToDosErrorNoTeb(status: Status) -> u32;
    fn RtlCaptureStackBackTrace(skip: u32, most: u32, target: *mut u64, hash: *mut u32) -> u16;
}

/// The error of an answer of the kernel, that these functions return instead of recording it.
fn error_of(status: Status) -> u32 {
    // SAFETY: it only takes a number.
    unsafe { RtlNtStatusToDosErrorNoTeb(status) }
}

fn address<T>(value: &T) -> u64 {
    &raw const *value as u64
}

/// The same, for what the kernel fills in.
fn room_of<T>(value: &mut T) -> u64 {
    &raw mut *value as u64
}

// --- Who emits ---

struct Registration {
    guid: Guid,
    /// That of the kernel.
    handle: u64,
    callback: u64,
    context: u64,
    is_classic: bool,
    /// What there is in `state` is of when the shared page said this.
    generation: AtomicU32,
    state: Lock<State>,
    /// The thread that is telling the program something.
    teller: AtomicU32,
    is_gone: AtomicBool,
    /// What says what the events are like, with those of TraceLogging.
    traits: Lock<Vec<u8>>,
    uses_kinds: AtomicBool,
}

struct All {
    next: u64,
    all: BTreeMap<u64, Arc<Registration>>,
    /// Of the classes of the old events: whose they are and how many there have been.
    classes: BTreeMap<u64, (Guid, u32)>,
}

static ALL: Lock<All> = Lock::new(All {
    next: 1,
    all: BTreeMap::new(),
    classes: BTreeMap::new(),
});

impl All {
    fn number(&mut self) -> u64 {
        // Neither zero nor something that looks like a pointer.
        self.next += 1;
        self.next << 4
    }
}

fn find(handle: u64) -> Option<Arc<Registration>> {
    ALL.lock().all.get(&handle).cloned()
}

fn generation() -> u32 {
    const SHARED: usize = 0x7FFE_0000;
    // SAFETY: the shared page is always there, and only the kernel writes in it.
    unsafe { &*((SHARED + GENERATION_AT) as *const AtomicU32) }.load(SeqCst)
}

impl Registration {
    fn state(&self) -> State {
        let now = generation();
        if self.generation.load(SeqCst) != now {
            let mut state = State::default();
            // SAFETY: there is room for the answer.
            let status =
                unsafe { NtTrace(operation::STATE, self.handle, room_of(&mut state), 0, 0, 0) };
            if status == Status::SUCCESS {
                *self.state.lock() = state;
                self.generation.store(now, SeqCst);
            }
            return state;
        }
        *self.state.lock()
    }

    /// Tells the program everything that it does not know yet.
    fn tell(&self) {
        let own = GetCurrentThreadId();
        if self.teller.load(SeqCst) == own {
            // From inside what it is being told: the rest comes when it returns.
            return;
        }
        while self
            .teller
            .compare_exchange(0, own, SeqCst, SeqCst)
            .is_err()
        {
            crate::thread::SwitchToThread();
        }
        while !self.is_gone.load(SeqCst) {
            let (mut notice, mut data) = (Notice::default(), [0_u64; 128]);
            let (to, room) = (room_of(&mut data), size_of_val(&data) as u64);
            let status = unsafe {
                let place = room_of(&mut notice);
                NtTrace(operation::NEXT_NOTICE, self.handle, place, to, room, 0)
            };
            if status != Status::SUCCESS {
                break;
            }
            // SAFETY: the program has given its function for this.
            unsafe {
                match self.is_classic {
                    true => self.tell_classic(&notice),
                    false => self.tell_new(&notice, to),
                }
            }
        }
        self.teller.store(0, SeqCst);
    }

    unsafe fn tell_new(&self, notice: &Notice, data: u64) {
        /// The last ones are what the program that listens wants to say, and what it was given.
        type Callback = extern "system" fn(*const Guid, u32, u8, u64, u64, *const [u64; 2], u64);
        const NOBODY: Guid = [0; 16];
        let state = &notice.state;
        // `EVENT_FILTER_DESCRIPTOR`
        let filter = [
            data,
            u64::from(notice.filter_size) | u64::from(notice.filter_type) << 32,
        ];
        let filter = match notice.filter_size {
            0 => core::ptr::null(),
            _ => &raw const filter,
        };
        let any = match (state.is_on, state.any) {
            // Nothing in particular is everything.
            (1, 0) => u64::MAX,
            (_, any) => any,
        };
        // SAFETY: it is the function that the program has given.
        let callback: Callback = unsafe { core::mem::transmute(self.callback) };
        let level = state.level as u8;
        callback(
            &NOBODY,
            notice.code,
            level,
            any,
            state.all,
            filter,
            self.context,
        );
    }

    unsafe fn tell_classic(&self, notice: &Notice) {
        type Callback = extern "system" fn(u32, u64, *mut u32, *mut Node) -> u32;
        const ENABLE: u32 = 4;
        const DISABLE: u32 = 5;
        let mut node = Node {
            size: size_of::<Node>() as u32,
            session: session_handle(&notice.state),
            guid: self.guid,
            ..Node::default()
        };
        let request = match notice.code {
            0 => DISABLE,
            1 => ENABLE,
            _ => return,
        };
        let mut size = node.size;
        // SAFETY: it is the function that the program has given.
        let callback: Callback = unsafe { core::mem::transmute(self.callback) };
        callback(request, self.context, &mut size, &mut node);
    }
}

/// `WNODE_HEADER`
#[derive(Default, Clone, Copy)]
#[repr(C)]
struct Node {
    size: u32,
    provider: u32,
    /// `HistoricalContext`
    session: u64,
    time: i64,
    guid: Guid,
    clock: u32,
    flags: u32,
}

/// `TRACE_ENABLE_CONTEXT`: what the old programs know a session by.
fn session_handle(state: &State) -> u64 {
    u64::from(state.session) | u64::from(state.level & 0xFF) << 16 | state.any << 32
}

/// A thread that the kernel creates when something changes.
extern "system" fn told(number: u64) -> u32 {
    if let Some(one) = find(number) {
        one.tell();
    }
    0
}

unsafe fn register(
    guid: *const Guid,
    callback: u64,
    context: u64,
    is_classic: bool,
    handle: *mut u64,
) -> u32 {
    if guid.is_null() || handle.is_null() || is_classic && callback == 0 {
        return error::INVALID_PARAMETER;
    }
    let guid = unsafe { guid.read_unaligned() };
    let number = ALL.lock().number();
    let new = Provider {
        guid,
        routine: match callback {
            0 => 0,
            _ => told as *const () as u64,
        },
        cookie: number,
        is_classic: is_classic.into(),
    };
    let mut kernel = 0_u64;
    // SAFETY: there is room for the handle.
    let status = unsafe {
        let place = room_of(&mut kernel);
        NtTrace(operation::REGISTER, place, address(&new), 0, 0, 0)
    };
    if status != Status::SUCCESS {
        return error_of(status);
    }
    let one = Arc::new(Registration {
        guid,
        handle: kernel,
        callback,
        context,
        is_classic,
        generation: AtomicU32::new(generation().wrapping_sub(1)),
        state: Lock::new(State::default()),
        teller: AtomicU32::new(0),
        is_gone: AtomicBool::new(false),
        traits: Lock::new(Vec::new()),
        uses_kinds: AtomicBool::new(false),
    });
    ALL.lock().all.insert(number, one.clone());
    unsafe { handle.write_unaligned(number) };
    if callback != 0 {
        one.tell();
    }
    0
}

fn unregister(handle: u64) -> u32 {
    let Some(one) = ALL.lock().all.remove(&handle) else {
        return error::INVALID_HANDLE;
    };
    one.is_gone.store(true, SeqCst);
    // The program may free what its function uses as soon as this returns.
    let own = GetCurrentThreadId();
    while ![0, own].contains(&one.teller.load(SeqCst)) {
        crate::thread::SwitchToThread();
    }
    // SAFETY: it is no longer in the list, so nobody else closes it.
    unsafe { NtClose(one.handle) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventRegister(
    provider: *const Guid,
    callback: u64,
    context: u64,
    handle: *mut u64,
) -> u32 {
    unsafe { register(provider, callback, context, false, handle) }
}

#[unsafe(no_mangle)]
pub extern "system" fn EventUnregister(handle: u64) -> u32 {
    unregister(handle)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventSetInformation(
    handle: u64,
    class: u32,
    data: *const u8,
    size: u32,
) -> u32 {
    const BINARY: u32 = 0;
    const TRAITS: u32 = 2;
    const USE_KINDS: u32 = 3;
    let Some(one) = find(handle) else {
        return error::INVALID_HANDLE;
    };
    if data.is_null() && size != 0 {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    let data = match size {
        0 => &[][..],
        _ => unsafe { core::slice::from_raw_parts(data, size as usize) },
    };
    match class {
        // Which file the texts of the events are in, which is nowhere noted down.
        BINARY => return error::NOT_SUPPORTED,
        TRAITS => {
            let is_right = data.len() > 2 && data[..2] == (data.len() as u16).to_le_bytes();
            if !is_right {
                return error::INVALID_PARAMETER;
            }
            *one.traits.lock() = data.to_vec();
        }
        USE_KINDS => match data {
            [is_used, ..] => one.uses_kinds.store(*is_used != 0, SeqCst),
            [] => return error::INVALID_PARAMETER,
        },
        _ => return error::INVALID_PARAMETER,
    }
    0
}

// --- The events ---

/// `EVENT_DESCRIPTOR`
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Descriptor {
    id: u16,
    version: u8,
    channel: u8,
    level: u8,
    opcode: u8,
    task: u16,
    keyword: u64,
}

/// `EVENT_DATA_DESCRIPTOR`
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Data {
    at: u64,
    size: u32,
    kind: u32,
}

fn is_on(handle: u64, level: u8, keyword: u64) -> bool {
    find(handle).is_some_and(|one| is_wanted(&one.state(), level, keyword))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventEnabled(handle: u64, event: *const Descriptor) -> u8 {
    let Some(event) = (unsafe { event.as_ref() }) else {
        return 0;
    };
    is_on(handle, event.level, event.keyword).into()
}

#[unsafe(no_mangle)]
pub extern "system" fn EventProviderEnabled(handle: u64, level: u8, keyword: u64) -> u8 {
    is_on(handle, level, keyword).into()
}

unsafe fn write(
    handle: u64,
    event: &Descriptor,
    flags: u16,
    [activity, related]: [*const Guid; 2],
    count: u32,
    data: *const Data,
) -> u32 {
    /// `MAX_EVENT_DATA_DESCRIPTORS`
    const MOST: u32 = 128;
    const ARITHMETIC_OVERFLOW: u32 = 534;
    const EVENT_METADATA: u8 = 1;
    const PROVIDER_METADATA: u8 = 2;
    let Some(one) = find(handle) else {
        return error::INVALID_HANDLE;
    };
    if count > MOST || count != 0 && data.is_null() {
        return error::INVALID_PARAMETER;
    }
    let state = one.state();
    if !is_wanted(&state, event.level, event.keyword) {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let data = match count {
        0 => &[][..],
        _ => unsafe { core::slice::from_raw_parts(data, count as usize) },
    };
    let sizes = data.iter().map(|piece| piece.size as usize);
    if sizes.sum::<usize>() > LARGEST_EVENT - size_of::<EventHeader>() {
        return ARITHMETIC_OVERFLOW;
    }
    let traits = one.traits.lock().clone();
    let has_kinds = !traits.is_empty() || one.uses_kinds.load(SeqCst);
    let mut pieces = Vec::with_capacity(data.len() + 5);
    let mut add = |kind: u16, data: &[u8]| {
        pieces.push(Piece {
            at: data.as_ptr() as u64,
            size: data.len() as u32,
            kind: kind.into(),
        });
    };
    let related = unsafe { related.as_ref() };
    if let Some(related) = related {
        add(extra::RELATED_ACTIVITY, related);
    }
    if state.properties & property::SID != 0 {
        add(extra::SID, crate::security::USER);
    }
    let mut session = 0;
    if state.properties & property::TERMINAL_SESSION != 0 {
        let process = crate::process::GetCurrentProcessId();
        unsafe { crate::processes::ProcessIdToSessionId(process, &mut session) };
    }
    let session = session.to_le_bytes();
    if state.properties & property::TERMINAL_SESSION != 0 {
        add(extra::TERMINAL_SESSION, &session);
    }
    // Before the addresses goes a number that joins it with another one, when there are two.
    let mut stack = [[0_u8; 8]; 1 + 64];
    if state.properties & property::STACK != 0 {
        let mut frames = [0_u64; 64];
        // SAFETY: there is room for as many as it is told.
        let count =
            unsafe { RtlCaptureStackBackTrace(1, 64, frames.as_mut_ptr(), core::ptr::null_mut()) };
        for (to, frame) in stack[1..].iter_mut().zip(frames) {
            *to = frame.to_le_bytes();
        }
        add(extra::STACK, stack[..1 + count as usize].as_flattened());
    }
    if has_kinds && !traits.is_empty() {
        add(extra::PROVIDER_TRAITS, &traits);
    }
    for piece in data {
        let kind = match (has_kinds, piece.kind as u8) {
            (true, EVENT_METADATA) => extra::EVENT_SCHEMA,
            // They are those that have already been given.
            (true, PROVIDER_METADATA) if !traits.is_empty() => continue,
            (true, PROVIDER_METADATA) => extra::PROVIDER_TRAITS,
            _ => 0,
        };
        pieces.push(Piece {
            at: piece.at,
            size: piece.size,
            kind: kind.into(),
        });
    }
    let header = EventHeader {
        // The kernel knows its size: here goes the processor.
        size: GetCurrentProcessorNumber() as u16,
        flags: flags | header_flag::IS_64_BIT,
        id: event.id,
        version: event.version,
        channel: event.channel,
        level: event.level,
        opcode: event.opcode,
        task: event.task,
        keyword: event.keyword,
        activity: match unsafe { activity.as_ref() } {
            Some(activity) => *activity,
            None => own_activity().to_ne_bytes(),
        },
        ..EventHeader::default()
    };
    unsafe { emit(operation::WRITE, one.handle, &header, &pieces) }
}

unsafe fn emit(operation: u32, target: u64, header: &EventHeader, pieces: &[Piece]) -> u32 {
    let (at, count) = (pieces.as_ptr() as u64, pieces.len() as u64);
    // SAFETY: the pieces are valid during the call. If one is not, the kernel says so.
    let status = unsafe { NtTrace(operation, target, address(header), at, count, 0) };
    error_of(status)
}

const NONE: *const Guid = core::ptr::null();

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventWrite(
    handle: u64,
    event: *const Descriptor,
    count: u32,
    data: *const Data,
) -> u32 {
    unsafe { EventWriteTransfer(handle, event, NONE, NONE, count, data) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventWriteTransfer(
    handle: u64,
    event: *const Descriptor,
    activity: *const Guid,
    related: *const Guid,
    count: u32,
    data: *const Data,
) -> u32 {
    let Some(event) = (unsafe { event.as_ref() }) else {
        return error::INVALID_PARAMETER;
    };
    unsafe { write(handle, event, 0, [activity, related], count, data) }
}

/// The filter says which sessions do not want it. Here the program never knows which one is which.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventWriteEx(
    handle: u64,
    event: *const Descriptor,
    _filter: u64,
    _flags: u32,
    activity: *const Guid,
    related: *const Guid,
    count: u32,
    data: *const Data,
) -> u32 {
    unsafe { EventWriteTransfer(handle, event, activity, related, count, data) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventWriteString(
    handle: u64,
    level: u8,
    keyword: u64,
    text: *const u16,
) -> u32 {
    if text.is_null() {
        return error::INVALID_PARAMETER;
    }
    let event = Descriptor {
        level,
        keyword,
        ..Descriptor::default()
    };
    // With its null.
    let size = (unsafe { crate::text::wide(text) }.len() + 1) * 2;
    let data = Data {
        at: text as u64,
        size: size as u32,
        kind: 0,
    };
    let flags = header_flag::STRING_ONLY;
    unsafe { write(handle, &event, flags, [NONE, NONE], 1, &data) }
}

/// The activity each thread is in. Those that are in none are not listed.
static ACTIVITIES: Lock<BTreeMap<u32, u128>> = Lock::new(BTreeMap::new());

fn own_activity() -> u128 {
    let activities = ACTIVITIES.lock();
    activities.get(&GetCurrentThreadId()).copied().unwrap_or(0)
}

fn set_activity(new: u128) -> u128 {
    let thread = GetCurrentThreadId();
    let mut activities = ACTIVITIES.lock();
    let old = match new {
        0 => activities.remove(&thread),
        new => activities.insert(thread, new),
    };
    old.unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EventActivityIdControl(what: u32, id: *mut u128) -> u32 {
    const GET: u32 = 1;
    const SET: u32 = 2;
    const CREATE: u32 = 3;
    const EXCHANGE: u32 = 4;
    const CREATE_AND_SET: u32 = 5;
    if id.is_null() {
        return error::INVALID_PARAMETER;
    }
    let create = || {
        let mut bytes = [0; 16];
        comun::random::fill(&mut bytes);
        u128::from_ne_bytes(bytes)
    };
    unsafe {
        let given = id.read_unaligned();
        let answer = match what {
            GET => own_activity(),
            SET => {
                set_activity(given);
                return 0;
            }
            CREATE => create(),
            EXCHANGE => set_activity(given),
            CREATE_AND_SET => set_activity(create()),
            _ => return error::INVALID_PARAMETER,
        };
        id.write_unaligned(answer);
    }
    0
}

// --- The old form, with classes of events ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterTraceGuidsW(
    request: u64,
    context: u64,
    provider: *const Guid,
    count: u32,
    classes: *mut Class,
    _image: *const u16,
    _resource: *const u16,
    handle: *mut u64,
) -> u32 {
    if count != 0 && classes.is_null() {
        return error::INVALID_PARAMETER;
    }
    for index in 0..count as usize {
        // SAFETY: the caller guarantees that there are that many.
        unsafe {
            let class = &mut *classes.add(index);
            let Some(guid) = class.guid.as_ref() else {
                return error::INVALID_PARAMETER;
            };
            let mut all = ALL.lock();
            class.handle = all.number();
            all.classes.insert(class.handle, (*guid, 0));
        }
    }
    unsafe { register(provider, request, context, true, handle) }
}

/// `TRACE_GUID_REGISTRATION`
#[repr(C)]
pub struct Class {
    guid: *const Guid,
    handle: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterTraceGuidsA(
    request: u64,
    context: u64,
    provider: *const Guid,
    count: u32,
    classes: *mut Class,
    _image: *const u8,
    _resource: *const u8,
    handle: *mut u64,
) -> u32 {
    let none = core::ptr::null();
    unsafe {
        RegisterTraceGuidsW(
            request, context, provider, count, classes, none, none, handle,
        )
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterTraceGuids(handle: u64) -> u32 {
    unregister(handle)
}

/// From what the program receives when someone listens to it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTraceLoggerHandle(node: *const u8) -> u64 {
    match unsafe { node.cast::<Node>().as_ref() } {
        Some(node) if node.size as usize >= size_of::<Node>() => node.session,
        Some(_) => {
            fail(error::BAD_LENGTH);
            u64::MAX
        }
        None => {
            fail(error::INVALID_PARAMETER);
            u64::MAX
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTraceEnableFlags(session: u64) -> u32 {
    (session >> 32) as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTraceEnableLevel(session: u64) -> u8 {
    (session >> 16) as u8
}

/// The number of the session, inside what a program knows it by.
fn session_of(handle: u64) -> Option<u64> {
    Some(handle & 0xFFFF).filter(|number| ![0, 0xFFFF].contains(number))
}

/// `EVENT_TRACE_HEADER`, and the beginning of `EVENT_INSTANCE_HEADER`.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct OldHeader {
    size: u16,
    field_types: u16,
    kind: u8,
    level: u8,
    version: u16,
    thread: u32,
    process: u32,
    time: i64,
    guid: Guid,
    clock: u32,
    flags: u32,
}

/// `TRACE_EVENT_INSTANCE_INFO`, as it is read.
#[repr(C)]
struct Instance {
    number: u32,
    parent: u32,
    parent_class: Guid,
}

/// Emits one of the old ones, with what goes after its header.
unsafe fn write_old(
    session: u64,
    header: &OldHeader,
    start: u64,
    header_size: usize,
    class: Guid,
    instance: Option<&Instance>,
) -> u32 {
    const USE_TIME: u32 = 0x200;
    const IS_EVENT: u32 = 0x2_0000;
    const USE_POINTERS: u32 = 0x10_0000;
    const INVALID_FLAG_NUMBER: u32 = 186;
    const MOST: usize = 16;
    let Some(session) = session_of(session) else {
        return error::INVALID_HANDLE;
    };
    if (header.size as usize) < header_size {
        return error::BAD_LENGTH;
    }
    if header.flags & IS_EVENT == 0 {
        return INVALID_FLAG_NUMBER;
    }
    let (rest, size) = (
        start + header_size as u64,
        header.size as usize - header_size,
    );
    let mut pieces = Vec::new();
    if let Some(instance) = instance {
        pieces.push(Piece {
            at: address(instance),
            size: size_of::<Instance>() as u32,
            kind: INSTANCE_INFO.into(),
        });
    }
    if header.flags & USE_POINTERS != 0 {
        // `MOF_FIELD`: where each one is.
        let count = (size / size_of::<Data>()).min(MOST);
        // SAFETY: the caller guarantees it, with the size.
        let fields = unsafe { core::slice::from_raw_parts(rest as *const Data, count) };
        pieces.extend(fields.iter().map(|field| Piece {
            at: field.at,
            size: field.size,
            kind: 0,
        }));
    } else if size != 0 {
        pieces.push(Piece {
            at: rest,
            size: size as u32,
            kind: 0,
        });
    }
    let header = EventHeader {
        size: GetCurrentProcessorNumber() as u16,
        flags: header_flag::CLASSIC | header_flag::IS_64_BIT,
        time: match header.flags & USE_TIME {
            0 => 0,
            _ => header.time,
        },
        provider: class,
        version: header.version as u8,
        level: header.level,
        opcode: header.kind,
        ..EventHeader::default()
    };
    unsafe { emit(operation::WRITE_TO, session, &header, &pieces) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TraceEvent(session: u64, event: *const OldHeader) -> u32 {
    const USE_GUID_POINTER: u32 = 0x8_0000;
    let Some(header) = (unsafe { event.as_ref() }) else {
        return error::INVALID_PARAMETER;
    };
    let class = match header.flags & USE_GUID_POINTER {
        0 => header.guid,
        _ => {
            let [low, _] = [0, 8].map(|at| {
                let mut half = [0; 8];
                half.copy_from_slice(&header.guid[at..at + 8]);
                u64::from_le_bytes(half)
            });
            match unsafe { (low as *const Guid).as_ref() } {
                Some(guid) => *guid,
                None => return error::INVALID_PARAMETER,
            }
        }
    };
    let size = size_of::<OldHeader>();
    unsafe { write_old(session, header, event as u64, size, class, None) }
}

/// `EVENT_INSTANCE_INFO`
#[repr(C)]
pub struct InstanceId {
    class: u64,
    number: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateTraceInstanceId(class: u64, target: *mut InstanceId) -> u32 {
    let Some(target) = (unsafe { target.as_mut() }) else {
        return error::INVALID_PARAMETER;
    };
    let mut all = ALL.lock();
    let Some((_, count)) = all.classes.get_mut(&class) else {
        return error::INVALID_PARAMETER;
    };
    *count += 1;
    target.class = class;
    target.number = *count;
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TraceEventInstance(
    session: u64,
    event: *const OldHeader,
    own: *const InstanceId,
    parent: *const InstanceId,
) -> u32 {
    /// Of `EVENT_INSTANCE_HEADER`.
    const SIZE: usize = 56;
    let (Some(header), Some(own)) = (unsafe { (event.as_ref(), own.as_ref()) }) else {
        return error::INVALID_PARAMETER;
    };
    let parent = unsafe { parent.as_ref() };
    let class_of = |one: &InstanceId| ALL.lock().classes.get(&one.class).map(|one| one.0);
    let Some(class) = class_of(own) else {
        return error::INVALID_PARAMETER;
    };
    let instance = Instance {
        number: own.number,
        parent: parent.map_or(0, |one| one.number),
        parent_class: parent.and_then(class_of).unwrap_or_default(),
    };
    unsafe { write_old(session, header, event as u64, SIZE, class, Some(&instance)) }
}

// --- Messages ---

/// The pieces come in `list`, where each one is and how long it is, up to a null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TraceMessageVa(
    session: u64,
    flags: u32,
    who: *const Guid,
    number: u16,
    list: *const u64,
) -> u32 {
    const HAS_GUID: u32 = message::GUID as u32;
    const HAS_COMPONENT: u32 = message::COMPONENT as u32;
    const MOST: usize = 128;
    let Some(session) = session_of(session) else {
        return error::INVALID_HANDLE;
    };
    if flags & (HAS_GUID | HAS_COMPONENT) == HAS_GUID | HAS_COMPONENT {
        return error::INVALID_PARAMETER;
    }
    let mut provider = Guid::default();
    if !who.is_null() {
        // SAFETY: the caller guarantees it, with the flags.
        unsafe {
            if flags & HAS_GUID != 0 {
                provider = who.read_unaligned();
            } else if flags & HAS_COMPONENT != 0 {
                provider[..4].copy_from_slice(&who.cast::<[u8; 4]>().read());
            }
        }
    }
    let mut pieces = Vec::new();
    let mut next = list;
    while !next.is_null() && pieces.len() < MOST {
        // SAFETY: the list ends in a null.
        let at = unsafe { next.read() };
        if at == 0 {
            break;
        }
        pieces.push(Piece {
            at,
            size: unsafe { next.add(1).read() } as u32,
            kind: 0,
        });
        next = unsafe { next.add(2) };
    }
    let header = EventHeader {
        size: GetCurrentProcessorNumber() as u16,
        flags: header_flag::MESSAGE | header_flag::IS_64_BIT,
        // What the message says of itself.
        property: flags as u16 | message::IS_64_BIT,
        id: number,
        provider,
        ..EventHeader::default()
    };
    unsafe { emit(operation::WRITE_TO, session, &header, &pieces) }
}

/// The same, with the pieces as arguments: they are on the stack, after the four that go in
/// registers.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn TraceMessage(
    session: u64,
    flags: u32,
    who: *const Guid,
    number: u16,
) -> u32 {
    core::arch::naked_asm!(
        "lea rax, [rsp + 0x28]",
        "sub rsp, 0x38",
        "mov [rsp + 0x20], rax",
        "call {list}",
        "add rsp, 0x38",
        "ret",
        list = sym TraceMessageVa,
    )
}
