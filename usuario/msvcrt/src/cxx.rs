//! C++ exceptions, which are also the panics of Rust programs built with the Microsoft compiler.
//!
//! The compiler leaves one table per function: it divides its code into states, and says what has
//! to be destroyed on leaving each one and which states each `try` covers. The body of each `catch`
//! and each destruction is a separate function, which receives the frame of its own.

use crate::compact::{Action, Compact};
use crate::errno::thread_data;
use crate::memory::{free, malloc};
use crate::sys::RtlUnwindEx;
use comun::nt::{Context, Dispatcher, ExceptionRecord};
use core::ffi::CStr;
use core::mem::{MaybeUninit, transmute};
use core::sync::atomic::{AtomicU64, Ordering};
use core::{ptr, slice};

/// Code of C++ exceptions: "msc" with an error bit.
const CXX: u32 = 0xE06D_7363;
const VERSION: u64 = 0x1993_0520;
const LAST_VERSION: u64 = 0x1993_0522;
/// Run something once the stack is unwound, and continue where it says.
const CONSOLIDATE: u32 = 0x8000_0029;
const CONTINUE_SEARCH: i32 = 1;
/// Outside any `try` and with nothing to destroy.
const NO_STATE: i32 = -1;

// --- Compiler tables. Addresses are relative to the image ---

/// Main table of a function.
#[repr(C)]
struct FunctionInfo {
    version: u32,
    states: u32,
    unwind: u32,
    try_count: u32,
    tries: u32,
    range_count: u32,
    ranges: u32,
    help: i32,
    declared: u32,
    flags: u32,
}

/// Its exceptions only come from `throw`: it does not handle those of the CPU.
const ONLY_CXX: u32 = 1;
const NOEXCEPT: u32 = 4;

/// On leaving a state: what to run and which one to move to.
#[repr(C)]
struct Unwind {
    to: i32,
    action: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Try {
    pub low: i32,
    pub high: i32,
    /// The `catch` blocks take the states from `high` to this one.
    pub catch_high: i32,
    pub catch_count: u32,
    pub catches: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WideCatch {
    flags: u32,
    kind: u32,
    object: i32,
    code: u32,
    parent: i32,
}

/// A `catch`, from either form of the tables.
#[derive(Clone, Copy)]
pub struct Catch {
    pub flags: u32,
    /// Zero in `catch (...)`.
    pub kind: u32,
    /// Where the object goes in the function's frame, or zero.
    pub object: i32,
    pub code: u32,
    /// Where its own frame stores that of the function.
    pub parent: i32,
    /// Where the function goes on, if the code of the `catch` only says which one of these.
    pub goes_on: [u64; 2],
}

const BY_REFERENCE: u32 = 8;
/// In a `catch (...)`: only for C++ exceptions.
const STANDARD: u32 = 0x40;

/// State from one address up to that of the next entry.
#[repr(C)]
struct Range {
    start: u32,
    state: i32,
}

/// What is known about the thrown object.
#[repr(C)]
pub struct ThrowInfo {
    flags: u32,
    destructor: u32,
    compatible: u32,
    kinds: u32,
}

/// One of the types it can be caught as.
#[repr(C)]
struct Kind {
    flags: u32,
    kind: u32,
    /// Where the part of that type is inside the object.
    base: Base,
    size: u32,
    copy: u32,
}

const SIMPLE: u32 = 1;
const ONLY_BY_REFERENCE: u32 = 2;
const VIRTUAL_BASE: u32 = 4;

#[repr(C)]
struct Base {
    offset: i32,
    table: i32,
    entry: i32,
}

impl Base {
    unsafe fn of(&self, object: u64) -> u64 {
        let mut address = object.wrapping_add_signed(self.offset as i64);
        if self.table >= 0 {
            unsafe {
                let table = *((object + self.table as u64) as *const u64);
                let entry = *(table.wrapping_add_signed(self.entry as i64) as *const i32);
                address = address.wrapping_add_signed(self.table as i64 + entry as i64);
            }
        }
        address
    }
}

/// Table of an image. It lives as long as the image.
unsafe fn table<T>(image: u64, offset: u32, count: u32) -> &'static [T] {
    if count == 0 || offset == 0 {
        return &[];
    }
    unsafe { slice::from_raw_parts((image + offset as u64) as *const T, count as usize) }
}

/// Name of a type, which goes after two pointers.
unsafe fn type_name(image: u64, kind: u32) -> &'static CStr {
    unsafe { CStr::from_ptr((image + kind as u64 + 16) as *const _) }
}

// --- The thrown object ---

/// A thrown object, as it travels in the exception.
#[derive(Clone, Copy, PartialEq)]
pub struct Thrown {
    object: u64,
    info: u64,
    image: u64,
}

impl Thrown {
    fn of(record: &ExceptionRecord) -> Option<Self> {
        let [version, object, info, image, ..] = record.parameters;
        let known = record.code == CXX
            && record.parameter_count >= 4
            && (VERSION..=LAST_VERSION).contains(&version)
            && info != 0;
        known.then_some(Self {
            object,
            info,
            image,
        })
    }

    unsafe fn info(&self) -> &ThrowInfo {
        unsafe { &*(self.info as *const ThrowInfo) }
    }

    /// How a typed `catch` catches the thrown object, if it can.
    unsafe fn kind_for(&self, catch: &Catch, image: u64) -> Option<&'static Kind> {
        unsafe {
            let info = self.info();
            // Something const or volatile is only caught by one that is too.
            if info.flags & 7 & !catch.flags != 0 {
                return None;
            }
            let count = *((self.image + info.kinds as u64) as *const u32);
            let name = type_name(image, catch.kind);
            table::<u32>(self.image, info.kinds + 4, count)
                .iter()
                .map(|&offset| &*((self.image + offset as u64) as *const Kind))
                .find(|kind| {
                    type_name(self.image, kind.kind) == name
                        && (kind.flags & ONLY_BY_REFERENCE == 0 || catch.flags & BY_REFERENCE != 0)
                })
        }
    }

    /// Leaves in `target` the object the `catch` will see.
    unsafe fn give(&self, catch: &Catch, kind: &Kind, target: u64) {
        unsafe {
            let part = kind.base.of(self.object);
            if catch.flags & BY_REFERENCE != 0 {
                *(target as *mut u64) = part;
            } else if kind.flags & SIMPLE != 0 || kind.copy == 0 {
                let from = if kind.flags & SIMPLE != 0 {
                    self.object
                } else {
                    part
                };
                ptr::copy_nonoverlapping(from as *const u8, target as *mut u8, kind.size as usize);
                // What is thrown can be a pointer to an object.
                let pointer = target as *mut u64;
                if kind.flags & SIMPLE != 0 && kind.size == 8 && *pointer != 0 {
                    *pointer = kind.base.of(*pointer);
                }
            } else {
                let copy = self.image + kind.copy as u64;
                if kind.flags & VIRTUAL_BASE != 0 {
                    let copy: extern "system" fn(u64, u64, u32) = transmute(copy);
                    copy(target, part, 1);
                } else {
                    let copy: extern "system" fn(u64, u64) = transmute(copy);
                    copy(target, part);
                }
            }
        }
    }

    unsafe fn destroy(&self) {
        unsafe {
            let destructor = self.info().destructor;
            if destructor != 0 {
                let destructor: extern "system" fn(u64) = transmute(self.image + destructor as u64);
                destructor(self.object);
            }
        }
    }
}

// --- The running `catch` blocks ---

/// A `catch` that is running. Meanwhile, the function is still on the stack, stopped where the
/// exception was thrown, but it has already left that `try`.
pub struct Catching {
    /// Frame of the function, or of the `catch` that contains this one.
    frame: u64,
    /// State it is really in.
    state: i32,
    /// Nothing if it was not from C++.
    thrown: Option<Thrown>,
    /// What `__current_exception` said before.
    previous: [u64; 2],
}

/// Ends the `catch` of a frame, if there is one. `flying` is what is being thrown, which must not
/// be destroyed even if it came from it.
unsafe fn finish_catch(frame: u64, flying: Option<Thrown>) {
    let catches = &mut thread_data().catches;
    let Some(index) = catches.iter().rposition(|catch| catch.frame == frame) else {
        return;
    };
    let Catching {
        thrown, previous, ..
    } = catches.remove(index);
    let used = thrown == flying || catches.iter().any(|catch| catch.thrown == thrown);
    thread_data().exception = previous;
    if let Some(thrown) = thrown
        && !used
    {
        unsafe { thrown.destroy() };
    }
}

// --- The stack walk ---

/// The tables of a function, in one of their two forms.
#[derive(Clone, Copy)]
enum Tables {
    Wide(&'static FunctionInfo),
    Compact(Compact),
}

/// At which point of a function with tables a stack frame is.
struct Place {
    image: u64,
    tables: Tables,
    /// Where the function starts, or the piece of it that has this frame.
    begin: u32,
    /// Frame of the function, also if it is that of one of its `catch` blocks.
    function: u64,
    state: i32,
    /// If it is a `catch` that shares the states of its function, of which `try`.
    inside: Option<Try>,
}

impl Place {
    unsafe fn new(dispatcher: &Dispatcher, frame: u64, compact: bool) -> Self {
        unsafe {
            let image = dispatcher.image_base;
            let table_at = *(dispatcher.handler_data as *const u32);
            let pc = (dispatcher.control_pc - image) as u32;
            let begin = (*dispatcher.function).begin;
            let mut place = if compact {
                let tables = Compact::new(image, table_at);
                Self {
                    image,
                    tables: Tables::Compact(tables),
                    begin,
                    function: tables.function(frame),
                    state: tables.state(begin, pc),
                    inside: None,
                }
            } else {
                let info = &*((image + table_at as u64) as *const FunctionInfo);
                let ranges = table::<Range>(image, info.ranges, info.range_count);
                let range = ranges.iter().take_while(|range| range.start <= pc).last();
                let mut place = Self {
                    image,
                    tables: Tables::Wide(info),
                    begin,
                    function: frame,
                    state: range.map_or(NO_STATE, |range| range.state),
                    inside: None,
                };
                for block in table::<Try>(image, info.tries, info.try_count) {
                    if let Some(catch) = place.catches(block).find(|catch| catch.code == begin) {
                        place.function =
                            *(frame.wrapping_add_signed(catch.parent as i64) as *const u64);
                        place.inside = Some(*block);
                    }
                }
                place
            };
            let catches = &thread_data().catches;
            if let Some(catch) = catches.iter().rfind(|catch| catch.frame == frame) {
                place.state = catch.state;
            }
            place
        }
    }

    unsafe fn tries(&self) -> impl Iterator<Item = Try> + use<> {
        let (wide, compact) = match self.tables {
            Tables::Wide(info) => {
                let tries = unsafe { table::<Try>(self.image, info.tries, info.try_count) };
                (Some(tries.iter().copied()), None)
            }
            Tables::Compact(tables) => (None, Some(unsafe { tables.tries() })),
        };
        wide.into_iter()
            .flatten()
            .chain(compact.into_iter().flatten())
    }

    unsafe fn catches(&self, block: &Try) -> impl Iterator<Item = Catch> + use<> {
        let (wide, compact) = match self.tables {
            Tables::Wide(_) => {
                let catches =
                    unsafe { table::<WideCatch>(self.image, block.catches, block.catch_count) };
                let catches = catches.iter().map(|catch| Catch {
                    flags: catch.flags,
                    kind: catch.kind,
                    object: catch.object,
                    code: catch.code,
                    parent: catch.parent,
                    goes_on: [0; 2],
                });
                (Some(catches), None)
            }
            Tables::Compact(tables) => (None, Some(unsafe { tables.catches(block, self.begin) })),
        };
        wide.into_iter()
            .flatten()
            .chain(compact.into_iter().flatten())
    }

    fn wide_flags(info: &FunctionInfo) -> u32 {
        // The tables of the first version end earlier.
        if info.version as u64 & 0x1FFF_FFFF == LAST_VERSION {
            info.flags
        } else {
            0
        }
    }

    fn only_cxx(&self) -> bool {
        match &self.tables {
            Tables::Wide(info) => Self::wide_flags(info) & ONLY_CXX != 0,
            Tables::Compact(tables) => tables.only_cxx(),
        }
    }

    fn noexcept(&self) -> bool {
        match &self.tables {
            Tables::Wide(info) => Self::wide_flags(info) & NOEXCEPT != 0,
            Tables::Compact(tables) => tables.noexcept(),
        }
    }

    /// Is it a state of this frame? Those of a `catch` are not those of its function, which is also
    /// on the stack, further up.
    fn owns(&self, state: i32) -> bool {
        match self.inside {
            Some(block) => state > block.high && state <= block.catch_high,
            None => state > NO_STATE,
        }
    }

    /// On leaving a state: which one to move to and what to do.
    unsafe fn next(&self, state: i32) -> (i32, Action) {
        match self.tables {
            Tables::Wide(info) => {
                let states = unsafe { table::<Unwind>(self.image, info.unwind, info.states) };
                let next = &states[state as usize];
                let action = match next.action {
                    0 => Action::Nothing,
                    action => Action::Run(self.image + action as u64),
                };
                (next.to, action)
            }
            Tables::Compact(tables) => unsafe { tables.next(state) },
        }
    }

    /// Destroys whatever there is until it reaches `target` or leaves the frame.
    unsafe fn unwind(&self, target: i32) {
        let mut state = self.state;
        // As in Windows, an exception is pending only while the destructors run: if a filter of
        // the program keeps it, nothing is left counted.
        thread_data().flying += 1;
        while state != target && self.owns(state) {
            unsafe {
                let (to, action) = self.next(state);
                match action {
                    Action::Nothing => {}
                    Action::Run(code) => {
                        call(code, self.function);
                    }
                    Action::Destroy {
                        code,
                        object,
                        pointer,
                    } => {
                        let mut object = self.function + object as u64;
                        if pointer {
                            object = *(object as *const u64);
                        }
                        let destructor: extern "system" fn(u64) = transmute(code);
                        destructor(object);
                    }
                }
                state = to;
            }
        }
        thread_data().flying -= 1;
    }

    /// The first `catch` that wants the exception. Inner `try` blocks go before outer ones.
    unsafe fn find(&self, thrown: Option<&Thrown>) -> Option<(Try, Catch)> {
        unsafe {
            for block in self.tries() {
                if !(block.low..=block.high).contains(&self.state) || !self.owns(block.low) {
                    continue;
                }
                for catch in self.catches(&block) {
                    let any = catch.kind == 0 || type_name(self.image, catch.kind).is_empty();
                    if any && (thrown.is_some() || catch.flags & STANDARD == 0) {
                        return Some((block, catch));
                    }
                    let Some(thrown) = thrown else {
                        continue;
                    };
                    if let Some(kind) = thrown.kind_for(&catch, self.image) {
                        if catch.object != 0 {
                            let target = self.function.wrapping_add_signed(catch.object as i64);
                            thrown.give(&catch, kind, target);
                        }
                        return Some((block, catch));
                    }
                }
            }
        }
        None
    }
}

/// Calls a piece of a function, which receives the function's frame in the second argument. The
/// `catch` blocks return where to continue.
unsafe fn call(code: u64, function: u64) -> u64 {
    // SAFETY: the compiler makes them with this form.
    let code: extern "system" fn(u64, u64) -> u64 = unsafe { transmute(code) };
    code(function, function)
}

/// What is stored in the exception used to unwind the stack.
mod saved {
    pub const RUN: usize = 0;
    pub const FRAME: usize = 1;
    pub const CODE: usize = 2;
    pub const FUNCTION: usize = 3;
    pub const STATE: usize = 4;
    pub const THROWN: usize = 5; // and the next two
    pub const GOES_ON: usize = 8; // and the next one
    /// The record and the context of what was caught, which are still on the stack.
    pub const RECORD: usize = 10;
    pub const CONTEXT: usize = 11;
    pub const COUNT: u32 = 12;
}

/// Nothing is left below the target's frame: runs the `catch`.
unsafe extern "system" fn run_catch(record: *const ExceptionRecord) -> u64 {
    unsafe {
        let saved = (*record).parameters;
        thread_data().exception = [saved[saved::RECORD], saved[saved::CONTEXT]];
        let next = call(saved[saved::CODE], saved[saved::FUNCTION]);
        finish_catch(saved[saved::FRAME], None);
        // With the compact tables it can be which one of two addresses.
        if saved[saved::GOES_ON] != 0 && next < 2 {
            saved[saved::GOES_ON + next as usize]
        } else {
            next
        }
    }
}

/// The exception that leads to a `catch`, and what was thrown by the one that caused it.
fn is_ours(record: &ExceptionRecord) -> bool {
    record.code == CONSOLIDATE && record.parameters[saved::RUN] == run_catch as *const () as u64
}

fn flying(record: &ExceptionRecord) -> Option<Thrown> {
    let [object, info, image] = [0, 1, 2].map(|i| record.parameters[saved::THROWN + i]);
    (is_ours(record) && info != 0).then_some(Thrown {
        object,
        info,
        image,
    })
}

/// Handler of C++ functions with something to catch or destroy.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __CxxFrameHandler3(
    record: *mut ExceptionRecord,
    frame: u64,
    context: *mut Context,
    dispatcher: *mut Dispatcher,
) -> i32 {
    unsafe { handle(record, frame, context, &*dispatcher, false) }
}

/// The same, for functions with the compact tables.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn __CxxFrameHandler4(
    record: *mut ExceptionRecord,
    frame: u64,
    context: *mut Context,
    dispatcher: *mut Dispatcher,
) -> i32 {
    unsafe { handle(record, frame, context, &*dispatcher, true) }
}

unsafe fn handle(
    record: *mut ExceptionRecord,
    frame: u64,
    context: *mut Context,
    dispatcher: &Dispatcher,
    compact: bool,
) -> i32 {
    unsafe {
        let record = &mut *record;
        let place = Place::new(dispatcher, frame, compact);
        if record.flags & (ExceptionRecord::UNWINDING | ExceptionRecord::EXIT_UNWIND) != 0 {
            unwind_frame(record, frame, &place);
            return CONTINUE_SEARCH;
        }

        let thrown = Thrown::of(record);
        if thrown.is_none() && place.only_cxx() {
            return CONTINUE_SEARCH;
        }
        let Some((block, catch)) = place.find(thrown.as_ref()) else {
            if thrown.is_some() && place.noexcept() {
                terminate();
            }
            return CONTINUE_SEARCH;
        };
        let code = place.image + catch.code as u64;
        let mut unwinding = ExceptionRecord {
            code: CONSOLIDATE,
            flags: ExceptionRecord::NONCONTINUABLE,
            parameter_count: saved::COUNT,
            ..ExceptionRecord::default()
        };
        let parameters = &mut unwinding.parameters;
        parameters[saved::RUN] = run_catch as *const () as u64;
        parameters[saved::FRAME] = frame;
        parameters[saved::CODE] = code;
        parameters[saved::FUNCTION] = place.function;
        parameters[saved::STATE] = block.low as u64;
        parameters[saved::GOES_ON..][..2].copy_from_slice(&catch.goes_on);
        parameters[saved::RECORD] = record as *const ExceptionRecord as u64;
        parameters[saved::CONTEXT] = context as u64;
        if let Some(thrown) = thrown {
            let values = [thrown.object, thrown.info, thrown.image];
            parameters[saved::THROWN..][..3].copy_from_slice(&values);
        }
        let mut context = MaybeUninit::<Context>::uninit();
        RtlUnwindEx(
            frame,
            code,
            &mut unwinding,
            0,
            context.as_mut_ptr().cast(),
            0,
        );
    }
    CONTINUE_SEARCH
}

unsafe fn unwind_frame(record: &ExceptionRecord, frame: u64, place: &Place) {
    unsafe {
        if record.flags & ExceptionRecord::TARGET_UNWIND == 0 {
            finish_catch(frame, flying(record));
            place.unwind(NO_STATE);
        } else if is_ours(record) {
            let state = record.parameters[saved::STATE] as i32;
            let thrown = flying(record);
            finish_catch(frame, thrown);
            place.unwind(state);
            let data = thread_data();
            data.catches.push(Catching {
                frame,
                state: place.next(state).0,
                thrown,
                previous: data.exception,
            });
        }
    }
}

// --- What the program calls ---

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RaiseException(code: u32, flags: u32, count: u32, parameters: *const u64);
    fn RtlPcToFileHeader(address: u64, base: *mut u64) -> u64;
}

/// `throw`. With nothing to throw it is a `throw;`, which rethrows what has been caught.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _CxxThrowException(object: u64, info: *const ThrowInfo) -> ! {
    let mut thrown = Thrown {
        object,
        info: info as u64,
        image: 0,
    };
    if info.is_null() {
        match thread_data().catches.last().and_then(|catch| catch.thrown) {
            Some(last) => thrown = last,
            None => terminate(),
        }
    } else {
        unsafe { RtlPcToFileHeader(info as u64, &mut thrown.image) };
    }
    raise(&thrown)
}

/// Throws something described with tables that do not belong to any image.
pub unsafe fn throw_from(image: u64, object: u64, info: *const ThrowInfo) -> ! {
    raise(&Thrown {
        object,
        info: info as u64,
        image,
    })
}

fn raise(thrown: &Thrown) -> ! {
    let parameters = [VERSION, thrown.object, thrown.info, thrown.image];
    // SAFETY: the parameters are those the handler expects.
    unsafe { RaiseException(CXX, ExceptionRecord::NONCONTINUABLE, 4, parameters.as_ptr()) };
    terminate()
}

/// What the program wants to do before terminating because of an unhandled exception.
static TERMINATE: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn terminate() -> ! {
    // Only once, in case it returns or ends up here itself.
    let handler = TERMINATE.swap(0, Ordering::AcqRel);
    if handler != 0 {
        // SAFETY: the program set it with this form.
        let handler: extern "C" fn() = unsafe { transmute(handler) };
        handler();
    }
    crate::process::abort()
}

#[unsafe(no_mangle)]
pub extern "C" fn set_terminate(handler: u64) -> u64 {
    TERMINATE.swap(handler, Ordering::AcqRel)
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_terminate() -> u64 {
    TERMINATE.load(Ordering::Acquire)
}

#[unsafe(no_mangle)]
pub extern "C" fn __std_terminate() -> ! {
    terminate()
}

/// How to tell a program of the store that there is no memory. Here it is always told in the same way.
#[unsafe(no_mangle)]
pub extern "C" fn _SetWinRTOutOfMemoryExceptionCallback(_callback: u64) {}

/// The exception of the `catch` that is running. The program's startup code also stores here the one
/// nobody has handled.
#[unsafe(no_mangle)]
pub extern "C" fn __current_exception() -> *mut u64 {
    &raw mut thread_data().exception[0]
}

#[unsafe(no_mangle)]
pub extern "C" fn __current_exception_context() -> *mut u64 {
    &raw mut thread_data().exception[1]
}

/// What `std::exception` carries: a text and whether it has to be freed.
#[repr(C)]
pub struct ExceptionText {
    text: *mut u8,
    owned: bool,
}

impl ExceptionText {
    pub fn fixed(text: &'static CStr) -> Self {
        Self::borrowed(text.as_ptr().cast())
    }

    pub fn borrowed(text: *const u8) -> Self {
        Self {
            text: text.cast_mut(),
            owned: false,
        }
    }

    pub fn owned(text: *const u8) -> Self {
        Self {
            text: text.cast_mut(),
            owned: true,
        }
    }

    pub fn text(&self) -> *const u8 {
        self.text
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_exception_copy(
    source: *const ExceptionText,
    target: *mut ExceptionText,
) {
    unsafe {
        let ExceptionText { mut text, owned } = source.read();
        if owned && !text.is_null() {
            let bytes = CStr::from_ptr(text.cast()).to_bytes_with_nul();
            text = malloc(bytes.len());
            if !text.is_null() {
                text.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            }
        }
        target.write(ExceptionText { text, owned });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_exception_destroy(target: *mut ExceptionText) {
    unsafe {
        if (*target).owned {
            free((*target).text);
        }
        target.write(ExceptionText {
            text: ptr::null_mut(),
            owned: false,
        });
    }
}

/// The part of an object located at `place`, the description carried by a pointer to member.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __AdjustPointer(object: u64, place: *const [i32; 3]) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let [offset, table, entry] = *place;
        let base = Base {
            offset,
            table,
            entry,
        };
        base.of(object)
    }
}

/// Destroys the thrown object, if it is from C++ and knows how to destroy itself.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __DestructExceptionObject(record: *const ExceptionRecord, _throws: u8) {
    // SAFETY: the caller guarantees it.
    unsafe {
        if let Some(thrown) = record.as_ref().and_then(Thrown::of) {
            thrown.destroy();
        }
    }
}
