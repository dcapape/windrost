//! `std::exception_ptr`: an exception kept to be thrown again later, maybe in another thread. It is
//! a `shared_ptr` to the record of the exception, which goes with the thrown object behind.

use crate::crt::*;
use crate::seh;
use crate::throw::{Class, Exception};
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

/// `EXCEPTION_RECORD`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Record {
    code: u32,
    flags: u32,
    chained: u64,
    address: u64,
    count: u32,
    parameters: [u64; 15],
}

const CXX: u32 = 0xE06D_7363;
const NONCONTINUABLE: u32 = 1;
const MAGIC: u64 = 0x1993_0520;
const LAST_MAGIC: u64 = 0x1993_0522;
/// Exceptions of .NET, which cannot be kept.
const MANAGED: [u32; 2] = [0xE043_4F4D, 0xE043_4352];

// Parameters of a C++ exception.
const OBJECT: usize = 1;
const INFO: usize = 2;
const IMAGE: usize = 3;

/// `CatchableType`: how to copy the object.
#[repr(C)]
struct Kind {
    flags: u32,
    descriptor: u32,
    base: [i32; 3],
    size: u32,
    copy: u32,
}

const SIMPLE: u32 = 1;
const VIRTUAL_BASE: u32 = 4;

impl Record {
    fn is_cxx(&self) -> bool {
        self.code == CXX && self.count == 4 && (MAGIC..=LAST_MAGIC).contains(&self.parameters[0])
    }

    /// The one of a C++ object.
    fn of(object: *const u8, info: *const u8) -> Self {
        let mut image = 0;
        // SAFETY: it only looks for the module.
        unsafe { RtlPcToFileHeader(info, &mut image) };
        let mut parameters = [0; 15];
        parameters[..4].copy_from_slice(&[MAGIC, object.addr() as u64, info.addr() as u64, image]);
        Self {
            code: CXX,
            flags: NONCONTINUABLE,
            chained: 0,
            address: 0,
            count: 4,
            parameters,
        }
    }

    /// `ThrowInfo`: flags, destructor, compatibility and list of types.
    unsafe fn info(&self) -> *const [u32; 4] {
        self.parameters[INFO] as *const [u32; 4]
    }

    /// The type of the object itself, which is the first.
    unsafe fn kind(&self) -> &Kind {
        unsafe {
            let image = self.parameters[IMAGE];
            let list = (image + (*self.info())[3] as u64) as *const [u32; 2];
            if self.info().is_null() || (*list)[0] == 0 {
                abort();
            }
            &*((image + (*list)[1] as u64) as *const Kind)
        }
    }

    unsafe fn copy_object(&self, to: *mut u8) {
        unsafe {
            let kind = self.kind();
            let object = self.parameters[OBJECT] as *const u8;
            if kind.flags & SIMPLE != 0 || kind.copy == 0 {
                ptr::copy_nonoverlapping(object, to, kind.size as usize);
                return;
            }
            let copy = self.parameters[IMAGE] + kind.copy as u64;
            let part = __AdjustPointer(object, &kind.base);
            if kind.flags & VIRTUAL_BASE != 0 {
                let copy: extern "C" fn(*mut u8, *mut u8, i32) = core::mem::transmute(copy);
                copy(to, part, 1);
            } else {
                let copy: extern "C" fn(*mut u8, *mut u8) = core::mem::transmute(copy);
                copy(to, part);
            }
        }
    }
}

/// What the pointers share. It starts like `std::_Ref_count_base`.
#[repr(C, align(16))]
pub struct Kept {
    table: *const u8,
    uses: AtomicU32,
    weak: AtomicU32,
    record: Record,
}

unsafe extern "C" {
    static vt_exception_ptr: u8;
}

impl Kept {
    unsafe fn write(block: *mut u8, mut record: Record) -> *mut Self {
        let kept = block.cast::<Self>();
        record.flags |= NONCONTINUABLE;
        record.chained = 0;
        record.address = 0;
        let count = (record.count as usize).min(record.parameters.len());
        record.parameters[count..].fill(0);
        unsafe {
            kept.write(Self {
                table: &raw const vt_exception_ptr,
                uses: AtomicU32::new(1),
                weak: AtomicU32::new(1),
                record,
            });
        }
        kept
    }
}

/// Destroys the object, when nobody uses it.
pub unsafe extern "C" fn kept_destroy(this: *mut Kept) {
    unsafe {
        let record = &(*this).record;
        if !record.is_cxx() || record.parameters[OBJECT] == 0 {
            return;
        }
        let destructor = (*record.info())[1];
        if destructor != 0 {
            let destructor = record.parameters[IMAGE] + destructor as u64;
            let destructor: extern "C" fn(u64) = core::mem::transmute(destructor);
            destructor(record.parameters[OBJECT]);
        }
    }
}

pub unsafe extern "C" fn kept_delete(this: *mut Kept) {
    unsafe { free(this.cast()) };
}

/// The rest of the table of `_Ref_count_base`, which nobody calls.
pub extern "C" fn kept_nothing(_this: *mut Kept) -> u64 {
    0
}

#[repr(C)]
pub struct Pointer {
    record: *const Record,
    kept: *mut Kept,
}

impl Pointer {
    const NULL: Self = Self {
        record: ptr::null(),
        kept: ptr::null_mut(),
    };

    unsafe fn new(kept: *mut Kept) -> Self {
        Self {
            record: unsafe { &raw const (*kept).record },
            kept,
        }
    }

    /// Keeps one, or what went wrong if it is not possible.
    unsafe fn keep(record: &Record) -> Self {
        unsafe {
            if !record.is_cxx() {
                let block = malloc(size_of::<Kept>());
                if block.is_null() {
                    return Self::out_of_memory();
                }
                return Self::new(Kept::write(block, *record));
            }
            let block = malloc(size_of::<Kept>() + record.kind().size as usize);
            if block.is_null() {
                return Self::out_of_memory();
            }
            let object = block.add(size_of::<Kept>());
            let inner = core::cell::Cell::new(None);
            let failed = seh::catch(
                || record.copy_object(object),
                || {
                    // The copy threw something: that is what is kept, unless it is not possible
                    // either.
                    let current = *__current_exception();
                    inner.set(current.as_ref().map(|record| Self::keep(record)));
                },
            );
            if failed {
                free(block);
                return inner.take().unwrap_or(Self::NULL);
            }
            let mut record = *record;
            record.parameters[OBJECT] = object.addr() as u64;
            Self::new(Kept::write(block, record))
        }
    }

    /// There is always one ready for when there is no memory.
    fn out_of_memory() -> Self {
        static READY: comun::user::Lock<Option<Ready>> = comun::user::Lock::new(None);
        struct Ready {
            _exception: alloc::boxed::Box<Exception>,
            kept: alloc::boxed::Box<Kept>,
        }
        let mut ready = READY.lock();
        let ready = ready.get_or_insert_with(|| {
            let text = c"bad allocation".as_ptr().cast();
            let exception = alloc::boxed::Box::new(Exception::fixed(Class::BadAlloc, text));
            let object = (&raw const *exception).cast();
            let record = Record::of(object, Class::BadAlloc.description().info());
            let kept = alloc::boxed::Box::new(Kept {
                table: &raw const vt_exception_ptr,
                // One more, so that it never disappears.
                uses: AtomicU32::new(1),
                weak: AtomicU32::new(1),
                record,
            });
            Ready {
                _exception: exception,
                kept,
            }
        });
        ready.kept.uses.fetch_add(1, Ordering::Relaxed);
        // SAFETY: it is always there.
        unsafe { Self::new(&raw mut *ready.kept) }
    }

    unsafe fn copy(&self) -> Self {
        unsafe {
            if let Some(kept) = self.kept.as_ref() {
                kept.uses.fetch_add(1, Ordering::Relaxed);
            }
            ptr::read(self)
        }
    }
}

/// A slot of the table of what is shared.
unsafe fn call(kept: *mut Kept, slot: usize) {
    unsafe {
        let function = *(*kept).table.cast::<u64>().add(slot);
        let function: extern "C" fn(*mut Kept) = core::mem::transmute(function);
        function(kept);
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        // SAFETY: while there is a pointer, what it points to is still there.
        unsafe {
            let Some(kept) = self.kept.as_ref() else {
                return;
            };
            if kept.uses.fetch_sub(1, Ordering::AcqRel) == 1 {
                call(self.kept, 0);
                if kept.weak.fetch_sub(1, Ordering::AcqRel) == 1 {
                    call(self.kept, 1);
                }
            }
        }
    }
}

//= void ::__ExceptionPtrCreate(void*)
pub unsafe extern "C" fn create(this: *mut Pointer) {
    unsafe { this.write(Pointer::NULL) };
}

//= void ::__ExceptionPtrDestroy(void*)
pub unsafe extern "C" fn destroy(this: *mut Pointer) {
    unsafe { this.drop_in_place() };
}

//= void ::__ExceptionPtrCopy(void*,const void*)
pub unsafe extern "C" fn copy(this: *mut Pointer, from: *const Pointer) {
    unsafe { this.write((*from).copy()) };
}

//= void ::__ExceptionPtrAssign(void*,const void*)
pub unsafe extern "C" fn assign(this: *mut Pointer, from: *const Pointer) {
    unsafe { *this = (*from).copy() };
}

//= bool ::__ExceptionPtrCompare(const void*,const void*)
pub unsafe extern "C" fn compare(first: *const Pointer, second: *const Pointer) -> bool {
    unsafe { (*first).record == (*second).record }
}

//= bool ::__ExceptionPtrToBool(const void*)
pub unsafe extern "C" fn is_set(this: *const Pointer) -> bool {
    unsafe { !(*this).record.is_null() }
}

//= void ::__ExceptionPtrSwap(void*,void*)
pub unsafe extern "C" fn swap(first: *mut Pointer, second: *mut Pointer) {
    unsafe { ptr::swap(first, second) };
}

//= void ::__ExceptionPtrCurrentException(void*)
pub unsafe extern "C" fn current(this: *mut Pointer) {
    unsafe {
        if let Some(record) = (*__current_exception()).as_ref()
            && !MANAGED.contains(&record.code)
        {
            *this = Pointer::keep(record);
        }
    }
}

//= void ::__ExceptionPtrCopyException(void*,const void*,const void*)
pub unsafe extern "C" fn copy_exception(this: *mut Pointer, object: *const u8, info: *const u8) {
    unsafe { *this = Pointer::keep(&Record::of(object, info)) };
}

//= void ::__ExceptionPtrRethrow(const void*)
pub unsafe extern "C" fn rethrow(this: *const Pointer) -> ! {
    unsafe {
        let Some(record) = (*this).record.as_ref() else {
            let text = c"bad exception".as_ptr().cast();
            Exception::fixed(Class::BadException, text).throw(Class::BadException);
        };
        let mut record = *record;
        if record.is_cxx() {
            if record.parameters[OBJECT] == 0 || record.info().is_null() {
                abort();
            }
            // Windows leaves the copy on the stack. Whoever catches it destroys it, but nobody
            // frees its block.
            let object = crate::throw::allocate(record.kind().size as usize);
            record.copy_object(object);
            record.parameters[OBJECT] = object.addr() as u64;
        }
        let parameters = record.parameters.as_ptr();
        RaiseException(record.code, record.flags, record.count, parameters);
        abort()
    }
}

//= void _Rethrow_future_exception(exception_ptr)
pub unsafe extern "C" fn rethrow_future(pointer: *mut Pointer) -> ! {
    unsafe { rethrow(pointer) }
}
