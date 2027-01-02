//! What is dragged, from one thread to another, which may be of another program. In Windows, COM
//! carries the calls. Here each thread that takes part has a hidden window, its receiver, and they
//! ask each other for things with `WM_COPYDATA`, which also works between programs.
//!
//! Whoever waits for an answer attends meanwhile to what it is asked. That way, the target can ask
//! for the data in the middle of a call of the source.

use crate::clipboard::{CreateFormatEnumerator, offered, read_stream};
use crate::drag::{Point, call_target, has_target};
use crate::lazy::lazy;
use crate::medium::*;
use crate::object::{Object, Table, add_reference, interface, method, query, release};
use crate::{E_INVALIDARG, S_OK};
use alloc::vec::Vec;
use comun::user::Lock;
use core::slice;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

const COPY_DATA: u32 = 0x4A;
const DV_E_FORMATETC: i32 = 0x8004_0064_u32 as i32;
const DV_E_TYMED: i32 = 0x8004_0069_u32 as i32;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const OLE_E_ADVISENOTSUPPORTED: i32 = 0x8004_0003_u32 as i32;
const RPC_E_DISCONNECTED: i32 = 0x8001_0108_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
    fn GetModuleHandleW(name: *const u16) -> u64;
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalUnlock(block: u64) -> i32;
}

lazy! { c"user32.dll":
    fn CreateWindowExW(extended: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, width: i32, height: i32, parent: u64, menu: u64, module: u64, extra: u64) -> u64;
    fn DefWindowProcW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
    fn FindWindowExW(parent: u64, after: u64, class: *const u16, title: *const u16) -> u64;
    fn GetWindowThreadProcessId(window: u64, process: *mut u32) -> u32;
    fn IsWindow(window: u64) -> i32;
    fn RegisterClassW(class: *const WindowClass) -> u16;
    fn SendMessageTimeoutW(window: u64, message: u32, wparam: u64, lparam: u64, flags: u32, ms: u32, result: *mut u64) -> u64;
    fn SendMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> u64;
}

/// `WNDCLASSW`.
#[repr(C)]
pub struct WindowClass {
    style: u32,
    procedure: unsafe extern "system" fn(u64, u32, u64, u64) -> u64,
    extra: [i32; 2],
    module: u64,
    icon: u64,
    cursor: u64,
    background: u64,
    menu: u64,
    name: *const u16,
}

/// `COPYDATASTRUCT`.
#[repr(C)]
struct CopyData {
    kind: u64,
    size: u32,
    data: *const u8,
}

/// What is asked. Each one has its numbers, and maybe data after them.
pub mod ask {
    // Of the target: the window and, except for the first and `LEAVE`, `[keys, point, allowed]`.
    // `ENTER` and `DROP` end with the receiver of the source and the number of the data.
    pub const HAS_TARGET: u64 = 0x5744_0001;
    pub const ENTER: u64 = 0x5744_0002;
    pub const OVER: u64 = 0x5744_0003;
    pub const LEAVE: u64 = 0x5744_0004;
    pub const DROP: u64 = 0x5744_0005;
    // Of the source: the number of the data and the format. `GET` and `LIST` end with where to
    // leave the answer, which is a `REPLY` with what was asked and the medium.
    pub const GET: u64 = 0x5744_0011;
    pub const HAS: u64 = 0x5744_0012;
    pub const LIST: u64 = 0x5744_0013;
    pub const SET: u64 = 0x5744_0014;
    pub const RELEASE: u64 = 0x5744_0015;
    pub const REPLY: u64 = 0x5744_0021;
}

/// All of them carry the same count of numbers.
const NUMBERS: usize = 8;
type Numbers = [u64; NUMBERS];

/// Goes with every answer: a window that no longer exists answers zero.
const ANSWERED: u64 = 1 << 63;

/// What a program that does not attend is waited for.
#[derive(Clone, Copy, PartialEq)]
pub enum Patience {
    /// Dropping may copy gigabytes, or ask the user.
    Endless,
    Short,
}

fn padded(numbers: &[u64]) -> Numbers {
    let mut all = [0; NUMBERS];
    all[..numbers.len()].copy_from_slice(numbers);
    all
}

/// Asks a receiver for something. `None` if it is not there or does not answer.
pub fn request(
    receiver: u64,
    what: u64,
    numbers: &[u64],
    data: &[u8],
    patience: Patience,
) -> Option<u32> {
    const ABORT_IF_HUNG: u32 = 2;
    const SHORT_MS: u32 = 3000;
    let mut all: Vec<u8> = Vec::with_capacity(size_of::<Numbers>() + data.len());
    all.extend(
        padded(numbers)
            .iter()
            .flat_map(|number| number.to_le_bytes()),
    );
    all.extend(data);
    let copy = CopyData {
        kind: what,
        size: u32::try_from(all.len()).ok()?,
        data: all.as_ptr(),
    };
    let copy = &raw const copy as u64;
    let mut answer = 0;
    // SAFETY: what it points to lasts for the whole call.
    unsafe {
        match patience {
            Patience::Endless => answer = SendMessageW(receiver, COPY_DATA, 0, copy),
            Patience::Short => {
                let flags = ABORT_IF_HUNG;
                SendMessageTimeoutW(receiver, COPY_DATA, 0, copy, flags, SHORT_MS, &mut answer);
            }
        }
    }
    (answer & ANSWERED != 0).then_some(answer as u32)
}

// --- The receivers ---

/// Class of their windows. The title is the number of the thread.
const CLASS: &str = "WindrostDragReceiver";

static RECEIVERS: Lock<Vec<(u32, u64)>> = Lock::new(Vec::new());

fn terminated(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn title_of(thread: u32) -> Vec<u16> {
    terminated(&alloc::format!("{thread}"))
}

/// The receiver of this thread, which lasts as long as it does. Zero if it cannot be made.
pub fn own_receiver() -> u64 {
    const MESSAGE_ONLY: u64 = -3i64 as u64;
    // SAFETY: the texts end in a null, and the class is of this DLL, which is not unloaded.
    unsafe {
        let thread = GetCurrentThreadId();
        let known = RECEIVERS.lock().iter().find(|own| own.0 == thread).copied();
        if let Some((_, window)) = known
            && IsWindow(window) != 0
        {
            return window;
        }
        let (class, title) = (terminated(CLASS), title_of(thread));
        let module = GetModuleHandleW(terminated("combase.dll").as_ptr());
        // From the second time on it fails, and it does not matter.
        RegisterClassW(&WindowClass {
            style: 0,
            procedure,
            extra: [0; 2],
            module,
            icon: 0,
            cursor: 0,
            background: 0,
            menu: 0,
            name: class.as_ptr(),
        });
        let (class, title) = (class.as_ptr(), title.as_ptr());
        let window = CreateWindowExW(0, class, title, 0, 0, 0, 0, 0, MESSAGE_ONLY, 0, module, 0);
        let mut receivers = RECEIVERS.lock();
        receivers.retain(|own| own.0 != thread);
        if window != 0 {
            receivers.push((thread, window));
        }
        window
    }
}

/// The receiver of the thread of a window, if it has one.
pub fn receiver_of(window: u64) -> u64 {
    // SAFETY: the texts end in a null.
    unsafe {
        let thread = GetWindowThreadProcessId(window, core::ptr::null_mut());
        if thread == 0 {
            return 0;
        }
        FindWindowExW(0, 0, terminated(CLASS).as_ptr(), title_of(thread).as_ptr())
    }
}

/// The thread is ending, and its window goes with it.
pub fn finish(thread: u32) {
    RECEIVERS.lock().retain(|own| own.0 != thread);
}

unsafe extern "system" fn procedure(window: u64, message: u32, wparam: u64, lparam: u64) -> u64 {
    if message != COPY_DATA {
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    }
    // SAFETY: whoever sends the message answers for its structure, and the sizes are checked.
    unsafe {
        let Some(copy) = (lparam as *const CopyData).as_ref() else {
            return 0;
        };
        if copy.data.is_null() || (copy.size as usize) < size_of::<Numbers>() {
            return 0;
        }
        let all = slice::from_raw_parts(copy.data, copy.size as usize);
        let (numbers, data) = all.split_at(size_of::<Numbers>());
        let numbers = numbers.as_ptr().cast::<Numbers>().read_unaligned();
        attend(copy.kind, &numbers, data).map_or(0, |answer| ANSWERED | answer as u64)
    }
}

/// A point, in one number.
pub fn packed(point: Point) -> u64 {
    point.x as u32 as u64 | (point.y as u32 as u64) << 32
}

fn unpacked(point: u64) -> Point {
    Point {
        x: point as i32,
        y: (point >> 32) as i32,
    }
}

unsafe fn attend(what: u64, numbers: &Numbers, data: &[u8]) -> Option<u32> {
    let [first, second, third, fourth, fifth, sixth, ..] = *numbers;
    unsafe {
        match what {
            ask::HAS_TARGET => Some(has_target(first) as u32),
            ask::ENTER | ask::OVER | ask::LEAVE | ask::DROP => {
                let brought = match what {
                    ask::ENTER | ask::DROP => Carried::create(fifth, sixth),
                    _ => 0,
                };
                let (keys, point, allowed) = (second as u32, unpacked(third), fourth as u32);
                let effect = call_target(what, first, brought, keys, point, allowed);
                release(brought);
                effect
            }
            ask::GET => Some(give(first, &unpack_format(second, third), fourth, fifth) as u32),
            ask::HAS => Some(held(first).map_or(RPC_E_DISCONNECTED, |object| {
                type Has = unsafe extern "system" fn(u64, *const Format) -> i32;
                let status = method::<Has>(object, 5)(object, &unpack_format(second, third));
                release(object);
                status
            }) as u32),
            ask::LIST => Some(give_list(first, fourth, fifth) as u32),
            ask::SET => Some(put(first, &unpack_format(second, third), fourth as u32, data) as u32),
            ask::RELEASE => {
                drop_one(first);
                Some(0)
            }
            ask::REPLY => {
                let mut waiting = WAITING.lock();
                let asked = waiting.iter_mut().find(|asked| asked.0 == first)?;
                asked.1 = Some((second as u32, data.to_vec()));
                Some(0)
            }
            _ => None,
        }
    }
}

fn pack_format(format: &Format) -> [u64; 2] {
    [
        format.format as u64 | (format.aspect as u64) << 32,
        format.index as u32 as u64 | (format.medium as u64) << 32,
    ]
}

fn unpack_format(first: u64, second: u64) -> Format {
    Format {
        format: first as u16,
        // Which device it is for is an address of the other program.
        device: 0,
        aspect: (first >> 32) as u32,
        index: second as i32,
        medium: (second >> 32) as u32,
    }
}

// --- The side of the source: the data that others are using ---

struct Held {
    number: u64,
    object: u64,
    /// The drag itself, and the objects that stand for it in other threads.
    uses: u32,
}

static HELD: Lock<Vec<Held>> = Lock::new(Vec::new());

/// Gives a number to the data, with which other threads ask for them.
pub unsafe fn hold(object: u64) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let number = NEXT.fetch_add(1, Relaxed);
    unsafe { add_reference(object) };
    HELD.lock().push(Held {
        number,
        object,
        uses: 1,
    });
    number
}

/// Someone else is going to use it.
pub fn add_one(number: u64) {
    let mut held = HELD.lock();
    if let Some(held) = held.iter_mut().find(|held| held.number == number) {
        held.uses += 1;
    }
}

pub fn drop_one(number: u64) {
    let last = {
        let mut all = HELD.lock();
        let Some(at) = all.iter().position(|held| held.number == number) else {
            return;
        };
        all[at].uses -= 1;
        (all[at].uses == 0).then(|| all.swap_remove(at).object)
    };
    if let Some(object) = last {
        // SAFETY: it is the reference of `hold`. The lock is not held: it may call the program.
        unsafe { release(object) };
    }
}

/// The object with that number, with a reference.
fn held(number: u64) -> Option<u64> {
    let all = HELD.lock();
    let object = all.iter().find(|held| held.number == number)?.object;
    // SAFETY: while it is in the list it is alive.
    unsafe { add_reference(object) };
    Some(object)
}

/// A text as it is in memory.
pub fn bytes(text: &[u16]) -> &[u8] {
    // SAFETY: each unit is two bytes, and any value is good.
    unsafe { slice::from_raw_parts(text.as_ptr().cast(), size_of_val(text)) }
}

/// What a block has.
unsafe fn bytes_of(block: u64) -> Option<Vec<u8>> {
    unsafe {
        let start = GlobalLock(block);
        if start.is_null() {
            return None;
        }
        let data = slice::from_raw_parts(start, GlobalSize(block)).to_vec();
        GlobalUnlock(block);
        Some(data)
    }
}

/// The data of an object in one format, and the medium in which it gives them.
pub unsafe fn data_in(object: u64, format: &Format) -> Result<(u32, Vec<u8>), i32> {
    type Get = unsafe extern "system" fn(u64, *const Format, *mut Medium) -> i32;
    let mut format = *format;
    format.medium &= MEMORY | STREAM;
    if format.medium == 0 {
        return Err(DV_E_TYMED);
    }
    let mut medium = Medium::default();
    unsafe {
        let status = method::<Get>(object, 3)(object, &format, &mut medium);
        if status < 0 {
            return Err(status);
        }
        let kind = medium.kind;
        let data = match kind {
            _ if medium.value == 0 => None,
            MEMORY => bytes_of(medium.value),
            STREAM => {
                let block = read_stream(medium.value);
                let data = match block {
                    0 => None,
                    block => bytes_of(block),
                };
                free_block(block);
                data
            }
            _ => None,
        };
        ReleaseStgMedium(&mut medium);
        data.map(|data| (kind, data)).ok_or(DV_E_FORMATETC)
    }
}

/// Leaves an answer with data in the receiver that asked for them.
fn reply(receiver: u64, asked: u64, medium: u32, data: &[u8]) -> i32 {
    let numbers = [asked, medium as u64];
    match request(receiver, ask::REPLY, &numbers, data, Patience::Short) {
        Some(_) => S_OK,
        None => RPC_E_DISCONNECTED,
    }
}

unsafe fn give(number: u64, format: &Format, receiver: u64, asked: u64) -> i32 {
    let Some(object) = held(number) else {
        return RPC_E_DISCONNECTED;
    };
    unsafe {
        let found = data_in(object, format);
        release(object);
        match found {
            Ok((medium, data)) => reply(receiver, asked, medium, &data),
            Err(status) => status,
        }
    }
}

unsafe fn give_list(number: u64, receiver: u64, asked: u64) -> i32 {
    let Some(object) = held(number) else {
        return RPC_E_DISCONNECTED;
    };
    let formats = unsafe {
        let formats = offered(object);
        release(object);
        formats
    };
    let numbers = formats.iter().flat_map(pack_format);
    let data: Vec<u8> = numbers.flat_map(u64::to_le_bytes).collect();
    reply(receiver, asked, 0, &data)
}

/// What a target tells the source, such as what it has done in the end.
unsafe fn put(number: u64, format: &Format, kind: u32, data: &[u8]) -> i32 {
    type Set = unsafe extern "system" fn(u64, *const Format, *mut Medium, i32) -> i32;
    let Some(object) = held(number) else {
        return RPC_E_DISCONNECTED;
    };
    unsafe {
        let mut medium = medium_with(kind, data);
        let status = method::<Set>(object, 7)(object, format, &mut medium, 1);
        if status < 0 {
            ReleaseStgMedium(&mut medium);
        }
        release(object);
        status
    }
}

unsafe fn medium_with(kind: u32, data: &[u8]) -> Medium {
    let block = new_block(data);
    let mut stream = 0;
    if kind == STREAM && block != 0 {
        const WITH_ITS_BLOCK: i32 = 1;
        unsafe { crate::block::CreateStreamOnHGlobal(block, WITH_ITS_BLOCK, &mut stream) };
    }
    Medium {
        kind,
        value: if kind == STREAM { stream } else { block },
        owner: 0,
    }
}

// --- The side of the target: the data of another thread, as `IDataObject` ---

const DATA_OBJECT: u128 = interface(0x10E);

/// What each request that is waiting for data has received.
#[allow(clippy::type_complexity)]
static WAITING: Lock<Vec<(u64, Option<(u32, Vec<u8>)>)>> = Lock::new(Vec::new());

struct Carried {
    source: u64,
    number: u64,
}

impl Carried {
    fn create(source: u64, number: u64) -> u64 {
        Object::create(&TABLE, Self { source, number })
    }

    fn ask(&self, what: u64, numbers: [u64; 4], data: &[u8]) -> i32 {
        let [first, second, third, fourth] = numbers;
        let numbers = [self.number, first, second, third, fourth];
        let answer = request(self.source, what, &numbers, data, Patience::Endless);
        answer.map_or(RPC_E_DISCONNECTED, |status| status as i32)
    }

    /// Asks for something that comes with data.
    fn fetch(&self, what: u64, format: [u64; 2]) -> Result<(u32, Vec<u8>), i32> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        // The receiver of this thread, which is the one that attends while it waits.
        let receiver = own_receiver();
        let asked = NEXT.fetch_add(1, Relaxed);
        WAITING.lock().push((asked, None));
        let status = self.ask(what, [format[0], format[1], receiver, asked], &[]);
        let mut waiting = WAITING.lock();
        let at = waiting.iter().position(|one| one.0 == asked);
        let received = at.and_then(|at| waiting.swap_remove(at).1);
        match status {
            S_OK => received.ok_or(RPC_E_DISCONNECTED),
            status => Err(status),
        }
    }
}

impl Drop for Carried {
    fn drop(&mut self) {
        let numbers = [self.number];
        request(self.source, ask::RELEASE, &numbers, &[], Patience::Short);
    }
}

type This = Object<Carried>;

static TABLE: Table<12> = Table([
    carried_query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    carried_get as *const (),
    carried_get_here as *const (),
    carried_has as *const (),
    carried_canonical as *const (),
    carried_set as *const (),
    carried_list as *const (),
    no_notices as *const (),
    no_notices as *const (),
    no_notices as *const (),
]);

unsafe extern "system" fn carried_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DATA_OBJECT]) }
}

unsafe extern "system" fn carried_get(
    this: u64,
    format: *const Format,
    target: *mut Medium,
) -> i32 {
    if format.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = Medium::default();
        let carried = &This::at(this).data;
        match carried.fetch(ask::GET, pack_format(&*format)) {
            Ok((kind, data)) => {
                *target = medium_with(kind, &data);
                S_OK
            }
            Err(status) => status,
        }
    }
}

extern "system" fn carried_get_here(_: u64, _: *const Format, _: *mut Medium) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn carried_has(this: u64, format: *const Format) -> i32 {
    if format.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        // What cannot be carried is not offered either.
        if (*format).medium & (MEMORY | STREAM) == 0 {
            return DV_E_TYMED;
        }
        let [first, second] = pack_format(&*format);
        This::at(this)
            .data
            .ask(ask::HAS, [first, second, 0, 0], &[])
    }
}

unsafe extern "system" fn carried_canonical(_: u64, from: *const Format, into: *mut Format) -> i32 {
    const SAME: i32 = 0x0004_0130;
    unsafe {
        *into = *from;
        (*into).device = 0;
    }
    SAME
}

unsafe extern "system" fn carried_set(
    this: u64,
    format: *const Format,
    from: *mut Medium,
    give: i32,
) -> i32 {
    if format.is_null() || from.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let data = match (*from).kind {
            MEMORY => bytes_of((*from).value),
            _ => return DV_E_TYMED,
        };
        let Some(data) = data else {
            return E_INVALIDARG;
        };
        let [first, second] = pack_format(&*format);
        let numbers = [first, second, MEMORY as u64, 0];
        let status = This::at(this).data.ask(ask::SET, numbers, &data);
        // If it fails, the data still belong to whoever calls.
        if status >= 0 && give != 0 {
            ReleaseStgMedium(from);
        }
        status
    }
}

unsafe extern "system" fn carried_list(this: u64, direction: u32, target: *mut u64) -> i32 {
    const READ: u32 = 1;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if direction != READ {
            return E_NOTIMPL;
        }
        let data = match This::at(this).data.fetch(ask::LIST, [0; 2]) {
            Ok((_, data)) => data,
            Err(status) => return status,
        };
        let numbers = data.as_chunks::<8>().0.iter();
        let numbers: Vec<u64> = numbers.map(|&number| u64::from_le_bytes(number)).collect();
        let pairs = numbers.as_chunks::<2>().0.iter();
        let formats: Vec<Format> = pairs.map(|&[a, b]| unpack_format(a, b)).collect();
        CreateFormatEnumerator(formats.len() as u32, formats.as_ptr(), target)
    }
}

extern "system" fn no_notices(_: u64, _: u64, _: u64, _: u64, _: u64) -> i32 {
    OLE_E_ADVISENOTSUPPORTED
}
