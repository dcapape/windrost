//! Activation contexts: which version of each component the manifest of a program asks for. In
//! windrost there is only one version of each thing (of the controls, the new ones), so they are
//! created, activated and deactivated, but searching them only finds the settings of the program.

use crate::elevation::manifest_at;
use crate::file::GetFileAttributesW;
use crate::module::GetModuleFileNameW;
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, INVALID_HANDLE, TRUE, error, fail};
use alloc::boxed::Box;
use alloc::string::String;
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
    /// Where its manifest is: the file, and which one of those it has inside.
    source: Vec<u16>,
    resource: Option<u32>,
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
    let mut path: Vec<u16> = Vec::new();
    if has_source {
        // If it is relative and says from which folder, it is from that one.
        let folder = match request.flags & HAS_FOLDER {
            0 => &[],
            _ => unsafe { wide(request.folder) },
        };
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
    if !has_source {
        path = path_of(request.module);
    }
    let resource = request.flags & HAS_RESOURCE != 0;
    let context = Context {
        source: path,
        // Those that have a name instead of a number are not looked for.
        resource: resource.then_some(request.resource as u32),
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
            resource: request.resource,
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
    /// Instead of a context, `handle` is a module or an address in one: the one that was active
    /// when it was loaded, which is not recorded. Then it is none, as for most.
    const OF_MODULE: u32 = 8 | 0x10;
    /// Otherwise, whoever asks for the context has to release it.
    const NO_REFERENCE: u32 = 0x8000_0000;
    const BASIC: u32 = 1;
    const DETAILED: u32 = 2;
    const RUN_LEVEL: u32 = 5;
    // The size of each answer: the context and its options; what is known of it, with everything
    // zero and no texts; and the permissions it asks for, those of whoever opens it.
    let mut answer = [0; 64];
    let needed = match class {
        BASIC => 16,
        DETAILED => 64,
        RUN_LEVEL => 12,
        _ => return fail(error::INVALID_PARAMETER),
    };
    let mut active = handle;
    if class == BASIC {
        if flags & OF_MODULE != 0 {
            active = 0;
        }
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
        if class == BASIC && flags & NO_REFERENCE == 0 {
            AddRefActCtx(active);
        }
    }
    TRUE
}

/// Specific to windrost, for `user32.dll`: whether the manifest of the active context, or that of
/// the program, asks for the new controls of `comctl32.dll`.
#[unsafe(no_mangle)]
pub extern "system" fn MiosAsksForNewControls() -> Bool {
    let mut active = 0;
    // SAFETY: the place is valid, and the context does not go away until it is released.
    let manifest = unsafe {
        GetCurrentActCtx(&mut active);
        let manifest = match context(active) {
            Some(context) => manifest_at(&context.source, context.resource),
            None => manifest_at(&path_of(0), None),
        };
        ReleaseActCtx(active);
        manifest
    };
    let asks = |manifest: String| {
        let manifest = manifest.to_ascii_lowercase();
        manifest.contains("microsoft.windows.common-controls")
    };
    manifest.is_some_and(asks) as Bool
}

/// What a program says about itself in its manifest: whether it copes with long paths, with each
/// screen having its own scale… Without a context, that of the program.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryActCtxSettingsW(
    flags: u32,
    handle: u64,
    space: *const u16,
    name: *const u16,
    target: *mut u16,
    size: usize,
    written: *mut usize,
) -> Bool {
    const KEY_NOT_FOUND: u32 = 14007;
    const USUAL: &str = "http://schemas.microsoft.com/SMI/2005/WindowsSettings";
    if flags != 0 || name.is_null() || handle == INVALID_HANDLE {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees that they are texts and a context.
    let (space, name, manifest) = unsafe {
        let space = match space.is_null() {
            true => String::from(USUAL),
            false => String::from_utf16_lossy(wide(space)),
        };
        let manifest = match context(handle) {
            Some(context) => manifest_at(&context.source, context.resource),
            None => manifest_at(&path_of(0), None),
        };
        (space, String::from_utf16_lossy(wide(name)), manifest)
    };
    let found = manifest.and_then(|manifest| setting(&manifest, &space, &name));
    let Some(value) = found else {
        return fail(KEY_NOT_FOUND);
    };
    let value: Vec<u16> = value.encode_utf16().chain([0]).collect();
    // SAFETY: the caller guarantees that there is room for as much as it says.
    unsafe {
        if !written.is_null() {
            *written = value.len();
        }
        if target.is_null() || size < value.len() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(value.as_ptr(), value.len());
    }
    TRUE
}

/// The path of a module, ending in a null.
fn path_of(module: u64) -> Vec<u16> {
    const LONGEST: usize = 32768;
    let mut path = alloc::vec![0; LONGEST];
    // SAFETY: there is room.
    let length = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), LONGEST as u32) };
    path.truncate(length as usize);
    path.push(0);
    path
}

/// The text of an element of `windowsSettings` that is in a namespace.
fn setting(manifest: &str, space: &str, name: &str) -> Option<String> {
    /// One that is open: its name and what its namespaces are called.
    struct Open<'a> {
        name: &'a str,
        spaces: Vec<(&'a str, &'a str)>,
    }
    let mut open: Vec<Open> = Vec::new();
    let mut rest = manifest;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let end = match rest.starts_with("<!--") {
            true => "-->",
            false => ">",
        };
        let (tag, after) = rest.split_once(end)?;
        rest = after;
        let tag = &tag[1..];
        if tag.starts_with(['!', '?']) {
            continue;
        }
        if tag.starts_with('/') {
            open.pop();
            continue;
        }
        let is_empty = tag.ends_with('/');
        let tag = tag.trim_end_matches('/');
        let (whole, mut attributes) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        let mut spaces = Vec::new();
        while let Some((key, value)) = attributes.split_once('=') {
            let value = value.trim_start();
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, after) = value[1..].split_once(quote)?;
            attributes = after;
            let key = key.trim();
            if key == "xmlns" {
                spaces.push(("", value));
            } else if let Some(prefix) = key.strip_prefix("xmlns:") {
                spaces.push((prefix, value));
            }
        }
        let (prefix, local) = whole.split_once(':').unwrap_or(("", whole));
        let is_inside = open.last().is_some_and(|one| one.name == "windowsSettings");
        if is_inside && local == name {
            let outer = open.iter().rev().flat_map(|one| &one.spaces);
            let mut known = spaces.iter().chain(outer);
            let own = known.find(|(one, _)| *one == prefix).map(|(_, own)| *own);
            if own == Some(space) {
                let text = if is_empty {
                    ""
                } else {
                    rest.split('<').next()?
                };
                return Some(String::from(text.trim()));
            }
        }
        if !is_empty {
            open.push(Open {
                name: local,
                spaces,
            });
        }
    }
    None
}
