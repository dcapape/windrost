//! Activation contexts: which version of each component the manifest of a program asks for. In
//! windrost there is only one version of each thing (of the controls, the new ones), so they are
//! created, activated and deactivated, but searching them never finds anything.

use crate::file::GetFileAttributesW;
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, FALSE, INVALID_HANDLE, TRUE, error, fail};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// `ACTCTX`, the same with texts of both sizes.
#[repr(C)]
pub struct Request<T> {
    size: u32,
    flags: u32,
    source: *const T,
    processor: u16,
    language: u16,
    folder: *const T,
    resource: u64,
    application: *const T,
    module: u64,
}

struct Context {
    uses: AtomicU32,
    /// It is no longer activated, although someone still has it.
    is_dead: AtomicBool,
}

const HAS_FOLDER: u32 = 4;
const HAS_RESOURCE: u32 = 8;
const HAS_MODULE: u32 = 0x80;

unsafe fn create(request: &Request<u16>) -> u64 {
    const SMALLEST: u32 = 0x18;
    let has_source = !request.source.is_null();
    let is_valid = request.size >= SMALLEST && (has_source || request.flags & HAS_MODULE != 0);
    if !is_valid {
        fail(error::INVALID_PARAMETER);
        return INVALID_HANDLE;
    }
    if has_source {
        // If it is relative and says from which folder, it is from that one.
        let folder = match request.flags & HAS_FOLDER {
            0 => &[],
            _ => unsafe { wide(request.folder) },
        };
        let mut path: Vec<u16> = Vec::new();
        let source = unsafe { wide(request.source) };
        let is_absolute = source.get(1) == Some(&(b':' as u16)) || source.starts_with(&[92, 92]);
        if !folder.is_empty() && !is_absolute {
            path.extend_from_slice(folder);
            path.push(b'\\' as u16);
        }
        path.extend_from_slice(source);
        path.push(0);
        // SAFETY: the path ends in a null.
        if unsafe { GetFileAttributesW(path.as_ptr()) } == u32::MAX {
            return INVALID_HANDLE;
        }
    }
    let context = Context {
        uses: AtomicU32::new(1),
        is_dead: AtomicBool::new(false),
    };
    Box::into_raw(Box::new(context)) as u64
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateActCtxW(request: *const Request<u16>) -> u64 {
    match unsafe { request.as_ref() } {
        Some(request) => unsafe { create(request) },
        None => {
            fail(error::INVALID_PARAMETER);
            INVALID_HANDLE
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateActCtxA(request: *const Request<u8>) -> u64 {
    let Some(request) = (unsafe { request.as_ref() }) else {
        fail(error::INVALID_PARAMETER);
        return INVALID_HANDLE;
    };
    // Only those indicated by the options are looked at: the others may not be set.
    let folder = match request.flags & HAS_FOLDER {
        0 => Vec::new(),
        _ => unsafe { to_wide(request.folder) },
    };
    let source = unsafe { to_wide(request.source) };
    let flags = request.flags & (HAS_FOLDER | HAS_RESOURCE | HAS_MODULE);
    unsafe {
        create(&Request {
            size: request.size,
            flags,
            source: pointer(&source),
            processor: 0,
            language: 0,
            folder: pointer(&folder),
            resource: 0,
            application: core::ptr::null(),
            module: request.module,
        })
    }
}

unsafe fn context<'a>(handle: u64) -> Option<&'a Context> {
    let handle = (handle != INVALID_HANDLE).then_some(handle as *const Context)?;
    unsafe { handle.as_ref() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AddRefActCtx(handle: u64) {
    if let Some(context) = unsafe { context(handle) } {
        context.uses.fetch_add(1, Ordering::Relaxed);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReleaseActCtx(handle: u64) {
    if let Some(context) = unsafe { context(handle) }
        && context.uses.fetch_sub(1, Ordering::AcqRel) == 1
    {
        // SAFETY: it was the last one using it.
        drop(unsafe { Box::from_raw(handle as *mut Context) });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ZombifyActCtx(handle: u64) -> Bool {
    match unsafe { context(handle) } {
        Some(context) => {
            context.is_dead.store(true, Ordering::Relaxed);
            TRUE
        }
        None => fail(error::INVALID_PARAMETER),
    }
}

/// The active ones: the thread, the number it was given and the context.
static ACTIVE: Lock<Vec<(u32, u64, u64)>> = Lock::new(Vec::new());

/// Gives a number with which it is later deactivated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ActivateActCtx(handle: u64, cookie: *mut u64) -> Bool {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    if cookie.is_null() || handle == INVALID_HANDLE {
        return fail(error::INVALID_PARAMETER);
    }
    if unsafe { context(handle) }.is_some_and(|one| one.is_dead.load(Ordering::Relaxed)) {
        return fail(error::INVALID_PARAMETER);
    }
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let thread = crate::thread::GetCurrentThreadId();
    unsafe { AddRefActCtx(handle) };
    ACTIVE.lock().push((thread, number, handle));
    unsafe { *cookie = number };
    TRUE
}

/// Those activated afterwards are deactivated too.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeactivateActCtx(_flags: u32, cookie: u64) -> Bool {
    let thread = crate::thread::GetCurrentThreadId();
    let mut removed = Vec::new();
    ACTIVE.lock().retain(|&(owner, number, handle)| {
        let goes = owner == thread && number >= cookie;
        if goes {
            removed.push(handle);
        }
        !goes
    });
    for &handle in &removed {
        unsafe { ReleaseActCtx(handle) };
    }
    match removed.is_empty() {
        true => fail(error::INVALID_PARAMETER),
        false => TRUE,
    }
}

/// The last one activated by this thread, or none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentActCtx(target: *mut u64) -> Bool {
    if target.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let thread = crate::thread::GetCurrentThreadId();
    let active = ACTIVE.lock();
    let mut own = active.iter().rev().filter(|(owner, ..)| *owner == thread);
    let handle = own.next().map_or(0, |&(_, _, handle)| handle);
    unsafe {
        AddRefActCtx(handle);
        *target = handle;
    }
    TRUE
}

macro_rules! nothing_inside {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(
            _flags: u32,
            _extension: u64,
            _section: u32,
            _wanted: u64,
            _target: u64,
        ) -> Bool {
            const SECTION_NOT_FOUND: u32 = 14000;
            fail(SECTION_NOT_FOUND)
        }
    )* };
}

nothing_inside! { FindActCtxSectionStringW FindActCtxSectionStringA FindActCtxSectionGuid }

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryActCtxW(
    flags: u32,
    handle: u64,
    _part: u64,
    class: u32,
    target: *mut u8,
    size: usize,
    written: *mut usize,
) -> Bool {
    const USE_ACTIVE: u32 = 4;
    const BASIC: u32 = 1;
    const DETAILED: u32 = 2;
    const RUN_LEVEL: u32 = 5;
    // The size of each answer: the context and its options; what is known of it, with everything
    // zero and no texts; and the permissions it asks for, those of whoever opens it.
    let mut answer = [0; 88];
    let needed = match class {
        BASIC => 16,
        DETAILED => 88,
        RUN_LEVEL => 12,
        _ => return fail(error::INVALID_PARAMETER),
    };
    if class == BASIC {
        let mut active = handle;
        if flags & USE_ACTIVE != 0 {
            // SAFETY: the pointer is valid during the call.
            unsafe {
                GetCurrentActCtx(&mut active);
                ReleaseActCtx(active);
            }
        }
        answer[..8].copy_from_slice(&active.to_le_bytes());
    }
    if class == RUN_LEVEL {
        const AS_INVOKER: u8 = 1;
        answer[4] = AS_INVOKER;
    }
    unsafe {
        if !written.is_null() {
            *written = needed;
        }
        if target.is_null() || size < needed {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(answer.as_ptr(), needed);
    }
    TRUE
}

/// As if there were none active.
#[unsafe(no_mangle)]
pub extern "system" fn QueryActCtxSettingsW(
    _flags: u32,
    _handle: u64,
    _space: *const u16,
    _name: *const u16,
    _target: *mut u16,
    _size: usize,
    _written: *mut usize,
) -> Bool {
    const KEY_NOT_FOUND: u32 = 14007;
    fail(KEY_NOT_FOUND);
    FALSE
}
