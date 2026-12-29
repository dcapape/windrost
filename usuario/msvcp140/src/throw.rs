//! The C++ exceptions that the library throws, and the categories of `std::error_code`.
//!
//! All the classes derive from `std::exception`: after its table goes the text and whether it has
//! to be freed, and some add an error code. Their tables are in `tables.s`.

use crate::crt::*;
use crate::errors;
use crate::text::Text;
use core::ffi::CStr;
use core::ptr;

/// The classes, in the order of `tables.s`.
#[derive(Clone, Copy)]
#[allow(
    dead_code,
    reason = "some are only the base of others, or only the programs throw them"
)]
pub enum Class {
    Exception,
    BadAlloc,
    BadException,
    BadCast,
    BadFunctionCall,
    LogicError,
    InvalidArgument,
    LengthError,
    OutOfRange,
    FutureError,
    RuntimeError,
    OverflowError,
    RegexError,
    BaseSystemError,
    SystemError,
    Failure,
}

const CLASSES: usize = Class::Failure as usize + 1;

/// Table of a class and what is needed to throw it.
#[repr(C)]
pub struct Description {
    table: *const usize,
    info: *const u8,
    size: usize,
}

unsafe extern "C" {
    static exception_classes: [Description; CLASSES];
    static mut vt_generic_category: u8;
    static mut vt_iostream_category: u8;
    static mut vt_system_category: u8;
}

impl Description {
    pub fn info(&self) -> *const u8 {
        self.info
    }
}

impl Class {
    pub fn description(self) -> &'static Description {
        // SAFETY: it is a constant table.
        unsafe { &exception_classes[self as usize] }
    }
}

/// `std::error_code`, and also `std::error_condition`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Code {
    pub value: i32,
    pub category: *const Category,
}

/// An exception with everything that any of them has.
#[repr(C)]
pub struct Exception {
    table: *const usize,
    text: *const u8,
    owned: bool,
    code: Code,
}

const NO_CODE: Code = Code {
    value: 0,
    category: ptr::null(),
};

impl Exception {
    /// With a text of its own.
    pub fn new(class: Class, text: *const u8) -> Self {
        let mut new = Self::fixed(class, text);
        let borrowed = (text, true);
        // SAFETY: both have the shape that function expects.
        unsafe { __std_exception_copy((&raw const borrowed).cast(), (&raw mut new.text).cast()) };
        new
    }

    /// With a text that is always there.
    pub const fn empty() -> Self {
        Self {
            table: ptr::null(),
            text: ptr::null(),
            owned: false,
            code: NO_CODE,
        }
    }

    pub fn fixed(class: Class, text: *const u8) -> Self {
        Self {
            table: class.description().table,
            text,
            ..Self::empty()
        }
    }

    pub fn throw(mut self, class: Class) -> ! {
        // SAFETY: the handlers copy it before this frame disappears.
        unsafe { _CxxThrowException((&raw mut self).cast(), class.description().info) }
    }
}

fn throw(class: Class, text: *const u8) -> ! {
    Exception::new(class, text).throw(class)
}

/// Copy constructor of a class, for those who catch by value.
pub unsafe extern "C" fn copy<const CLASS: usize>(
    to: *mut Exception,
    from: *const Exception,
) -> *mut Exception {
    unsafe {
        let description = &exception_classes[CLASS];
        ptr::copy_nonoverlapping(from.cast::<u8>(), to.cast(), description.size);
        (*to).table = description.table;
        __std_exception_copy(
            (&raw const (*from).text).cast(),
            (&raw mut (*to).text).cast(),
        );
        to
    }
}

/// Destructor of any of them.
pub unsafe extern "C" fn destroy(this: *mut Exception) {
    unsafe { __std_exception_destroy((&raw mut (*this).text).cast()) };
}

pub unsafe extern "C" fn delete(this: *mut Exception, flags: u32) -> *mut Exception {
    unsafe {
        destroy(this);
        if flags & 1 != 0 {
            free(this.cast());
        }
    }
    this
}

pub unsafe extern "C" fn what(this: *const Exception) -> *const u8 {
    let text = unsafe { (*this).text };
    if text.is_null() {
        c"Unknown exception".as_ptr().cast()
    } else {
        text
    }
}

pub extern "C" fn what_function_call(_this: *const Exception) -> *const u8 {
    c"bad function call".as_ptr().cast()
}

pub unsafe extern "C" fn what_future(this: *const Exception) -> *const u8 {
    let name = errors::future_name(unsafe { (*this).code.value });
    name.map_or(ptr::null(), |name| name.as_ptr().cast())
}

// --- Memory ---

/// `operator new`.
pub fn allocate(size: usize) -> *mut u8 {
    loop {
        // SAFETY: they only receive the size.
        unsafe {
            let block = malloc(size.max(1));
            if !block.is_null() {
                return block;
            }
            if _callnewh(size) == 0 {
                _Xbad_alloc();
            }
        }
    }
}

/// Puts something in a new block.
pub fn boxed<T>(value: T) -> *mut T {
    let block = allocate(size_of::<T>()).cast::<T>();
    // SAFETY: it is a block of that size, aligned to 16 bytes.
    unsafe { block.write(value) };
    block
}

// --- What the library and the headers throw ---

//= void _Xbad_alloc()
pub extern "C" fn _Xbad_alloc() -> ! {
    Exception::fixed(Class::BadAlloc, c"bad allocation".as_ptr().cast()).throw(Class::BadAlloc)
}

//= void _Xinvalid_argument(const char*)
pub extern "C" fn _Xinvalid_argument(text: *const u8) -> ! {
    throw(Class::InvalidArgument, text)
}

//= void _Xlength_error(const char*)
pub extern "C" fn _Xlength_error(text: *const u8) -> ! {
    throw(Class::LengthError, text)
}

pub fn length_error(text: &CStr) -> ! {
    _Xlength_error(text.as_ptr().cast())
}

//= void _Xout_of_range(const char*)
pub extern "C" fn _Xout_of_range(text: *const u8) -> ! {
    throw(Class::OutOfRange, text)
}

//= void _Xoverflow_error(const char*)
pub extern "C" fn _Xoverflow_error(text: *const u8) -> ! {
    throw(Class::OverflowError, text)
}

//= void _Xruntime_error(const char*)
pub extern "C" fn _Xruntime_error(text: *const u8) -> ! {
    throw(Class::RuntimeError, text)
}

pub fn runtime_error(text: &CStr) -> ! {
    _Xruntime_error(text.as_ptr().cast())
}

//= void _Xbad_function_call()
pub extern "C" fn _Xbad_function_call() -> ! {
    Exception::fixed(Class::BadFunctionCall, ptr::null()).throw(Class::BadFunctionCall)
}

//= void _Xregex_error(regex_constants::error_type)
pub extern "C" fn _Xregex_error(kind: i32) -> ! {
    let mut new = Exception::new(Class::RegexError, errors::regex_text(kind).as_ptr().cast());
    new.code.value = kind;
    new.throw(Class::RegexError)
}

/// `std::system_error` and those that derive from it: the text, and what the category says.
fn throw_code(class: Class, code: Code, text: &CStr) -> ! {
    let mut whole = Text::from(text.to_bytes());
    if whole.length() > 0 {
        whole.append(b": ");
    }
    let message = code.message();
    whole.append(message.slice());
    let mut new = Exception::new(class, whole.pointer());
    drop((whole, message));
    new.code = code;
    new.throw(class)
}

/// What `ios_base::clear` throws.
pub fn stream_failure(text: &CStr) -> ! {
    const STREAM: i32 = 1;
    let code = Code {
        value: STREAM,
        category: iostream_category(),
    };
    throw_code(Class::Failure, code, text)
}

//= void _XGetLastError()
pub extern "C" fn _XGetLastError() -> ! {
    let code = Code {
        // SAFETY: it receives nothing.
        value: unsafe { GetLastError() } as i32,
        category: system_category(),
    };
    throw_code(Class::SystemError, code, c"")
}

/// Errors of threads and locks, by the number they have in the headers.
const THREAD_ERRORS: [(i32, &CStr); 7] = [
    (16, c"device or resource busy"),
    (22, c"invalid argument"),
    (3, c"no such process"),
    (12, c"not enough memory"),
    (1, c"operation not permitted"),
    (36, c"resource deadlock would occur"),
    (11, c"resource unavailable try again"),
];

//= void _Throw_Cpp_error(int)
pub extern "C" fn _Throw_Cpp_error(error: i32) -> ! {
    let (value, text) = THREAD_ERRORS[error as usize];
    let code = Code {
        value,
        category: generic_category(),
    };
    throw_code(Class::SystemError, code, text)
}

//= void _Throw_C_error(int)
pub extern "C" fn _Throw_C_error(result: i32) -> ! {
    match result {
        1 | 2 => _Throw_Cpp_error(6),
        3 => _Throw_Cpp_error(0),
        4 => _Throw_Cpp_error(1),
        // SAFETY: it receives nothing.
        _ => unsafe { abort() },
    }
}

//= void _Throw_future_error(const error_code&)
pub unsafe extern "C" fn _Throw_future_error(code: *const Code) -> ! {
    // Its text comes from the code, each time.
    let mut new = Exception::new(Class::FutureError, c"".as_ptr().cast());
    new.code = unsafe { *code };
    new.throw(Class::FutureError)
}

//= bool uncaught_exception()
pub extern "C" fn uncaught_exception() -> bool {
    // SAFETY: it receives nothing.
    unsafe { __uncaught_exception() }
}

//= int uncaught_exceptions()
pub extern "C" fn uncaught_exceptions() -> i32 {
    // SAFETY: it receives nothing.
    unsafe { __uncaught_exceptions() }
}

//= void(*)() get_new_handler()
pub extern "C" fn get_new_handler() -> usize {
    HANDLER.load(core::sync::atomic::Ordering::Acquire)
}

static HANDLER: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// The C library calls one that receives the size and says whether to try again.
extern "C" fn call_handler(_size: usize) -> i32 {
    let handler = get_new_handler();
    if handler != 0 {
        // SAFETY: the program set it with this form.
        let handler: extern "C" fn() = unsafe { core::mem::transmute(handler) };
        handler();
    }
    1
}

//= void(*)() set_new_handler(void(*)())
pub extern "C" fn set_new_handler(handler: usize) -> usize {
    let ours = if handler == 0 {
        0
    } else {
        call_handler as *const () as usize
    };
    // SAFETY: it has the form that function expects.
    unsafe { _set_new_handler(ours) };
    HANDLER.swap(handler, core::sync::atomic::Ordering::AcqRel)
}

// --- Categories ---

/// `std::error_category`. Those of the standard compare equal, even if each module has its own,
/// because instead of their address they carry a number.
#[repr(C)]
pub struct Category {
    table: *const usize,
    address: usize,
}

// SAFETY: they are constant.
unsafe impl Sync for Category {}

static GENERIC: Category = Category {
    table: (&raw const vt_generic_category).cast(),
    address: 3,
};
static IOSTREAM: Category = Category {
    table: (&raw const vt_iostream_category).cast(),
    address: 5,
};
static SYSTEM: Category = Category {
    table: (&raw const vt_system_category).cast(),
    address: 7,
};

pub fn generic_category() -> *const Category {
    &GENERIC
}
pub fn iostream_category() -> *const Category {
    &IOSTREAM
}
pub fn system_category() -> *const Category {
    &SYSTEM
}

/// Positions in the table of a category.
mod slot {
    pub const MESSAGE: usize = 2;
    pub const CONDITION: usize = 3;
}

impl Code {
    fn message(&self) -> Text<u8> {
        type Message = unsafe extern "C" fn(*const Category, *mut Text<u8>, i32) -> *mut Text<u8>;
        let mut text = Text::new();
        // SAFETY: it is in the table of every category.
        unsafe {
            let message = *(*self.category).table.add(slot::MESSAGE);
            let message: Message = core::mem::transmute(message);
            message(self.category, &mut text, self.value);
        }
        text
    }

    unsafe fn is(&self, other: &Code) -> bool {
        self.value == other.value
            && unsafe { (*self.category).address == (*other.category).address }
    }
}

pub extern "C" fn category_delete(this: *mut Category, _flags: u32) -> *mut Category {
    this
}

pub extern "C" fn generic_name(_this: *const Category) -> *const u8 {
    c"generic".as_ptr().cast()
}
pub extern "C" fn iostream_name(_this: *const Category) -> *const u8 {
    c"iostream".as_ptr().cast()
}
pub extern "C" fn system_name(_this: *const Category) -> *const u8 {
    c"system".as_ptr().cast()
}
pub extern "C" fn future_category_name(_this: *const Category) -> *const u8 {
    c"future".as_ptr().cast()
}

pub unsafe extern "C" fn generic_message(
    _this: *const Category,
    to: *mut Text<u8>,
    error: i32,
) -> *mut Text<u8> {
    unsafe { to.write(Text::from(errors::generic_text(error).to_bytes())) };
    to
}

pub unsafe extern "C" fn iostream_message(
    this: *const Category,
    to: *mut Text<u8>,
    error: i32,
) -> *mut Text<u8> {
    if error != 1 {
        return unsafe { generic_message(this, to, error) };
    }
    unsafe { to.write(Text::from(b"iostream stream error")) };
    to
}

pub unsafe extern "C" fn system_message(
    _this: *const Category,
    to: *mut Text<u8>,
    error: i32,
) -> *mut Text<u8> {
    let mut buffer = [0; 1024];
    let length = errors::_Winerror_message(error as u32, buffer.as_mut_ptr(), 1024) as usize;
    let text = match length {
        0 => b"unknown error",
        _ => &buffer[..length],
    };
    unsafe { to.write(Text::from(text)) };
    to
}

pub unsafe extern "C" fn future_message(
    _this: *const Category,
    to: *mut Text<u8>,
    error: i32,
) -> *mut Text<u8> {
    let name = errors::future_name(error).unwrap_or(errors::generic_text(error));
    unsafe { to.write(Text::from(name.to_bytes())) };
    to
}

pub unsafe extern "C" fn category_condition(
    this: *const Category,
    to: *mut Code,
    value: i32,
) -> *mut Code {
    let category = this;
    unsafe { to.write(Code { value, category }) };
    to
}

/// The errors of Windows that have an equivalent in the C library are that one.
pub unsafe extern "C" fn system_condition(
    this: *const Category,
    to: *mut Code,
    value: i32,
) -> *mut Code {
    let mapped = errors::_Winerror_map(value);
    let known = value == 0 || mapped != 0;
    let code = Code {
        value: if known { mapped } else { value },
        category: if known { generic_category() } else { this },
    };
    unsafe { to.write(code) };
    to
}

pub unsafe extern "C" fn category_is_code(
    this: *const Category,
    code: *const Code,
    value: i32,
) -> bool {
    let category = this;
    unsafe { (*code).is(&Code { value, category }) }
}

pub unsafe extern "C" fn category_is_condition(
    this: *const Category,
    value: i32,
    condition: *const Code,
) -> bool {
    type Condition = unsafe extern "C" fn(*const Category, *mut Code, i32) -> *mut Code;
    let mut own = NO_CODE;
    unsafe {
        let default: Condition = core::mem::transmute(*(*this).table.add(slot::CONDITION));
        default(this, &mut own, value);
        own.is(&*condition)
    }
}
