//! 32-bit programs. `wow64.dll` has what is needed between their code and that of the DLLs of windrost, which
//! is the usual one; here is what the loader does differently.

use super::*;
use comun::nt::{Context, ExceptionRecord};
use comun::wow64::{CODE_32, FOLDER, Hooks};
use core::mem::MaybeUninit;

static ACTIVE: AtomicBool = AtomicBool::new(false);
static HOOKS: Lock<Option<&'static Hooks>> = Lock::new(None);

pub fn is_active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

fn hooks() -> Option<&'static Hooks> {
    match is_active() {
        true => *HOOKS.lock(),
        false => None,
    }
}

/// Loads `wow64.dll`, before anything that the program asks for.
pub fn start() -> Result {
    let mut pending = Vec::new();
    let name: Vec<u16> = [SYSTEM, "wow64.dll"].concat().encode_utf16().collect();
    let base = load(&name, &mut pending)?.base;
    initialize(pending)?;
    let Export::Address(get) = find_export(base, Symbol::Name(c"wow64_hooks"))? else {
        return Err(Status::ENTRYPOINT_NOT_FOUND);
    };
    let mut hooks = Box::new(MaybeUninit::uninit());
    // SAFETY: the function has this form, and fills it.
    let hooks: &'static Hooks = unsafe {
        let get: extern "system" fn(*mut Hooks) = transmute(get);
        get(hooks.as_mut_ptr());
        Box::leak(hooks).assume_init_ref()
    };
    *HOOKS.lock() = Some(hooks);
    ACTIVE.store(true, Ordering::Release);
    attach();
    Ok(())
}

/// What 64-bit code receives when it asks a 32-bit DLL for a function.
pub fn export(base: u64, name: &CStr, address: u64) -> u64 {
    match hooks() {
        // SAFETY: the name is valid during the call.
        Some(hooks) if is_32(base) => unsafe { (hooks.export)(name.as_ptr(), address) },
        _ => address,
    }
}

/// The current thread starts.
pub fn attach() {
    if let Some(hooks) = hooks() {
        // SAFETY: its environment blocks are ready.
        unsafe { (hooks.attach)() };
    }
}

pub fn detach() {
    if let Some(hooks) = hooks() {
        // SAFETY: nothing of the program runs in this thread any more.
        unsafe { (hooks.detach)() };
    }
}

/// Like Windows, those that are always the ones of the system, even if the program brings others.
const ONLY_OF_SYSTEM: [&str; 24] = [
    "advapi32",
    "combase",
    "comdlg32",
    "gdi32",
    "gdiplus",
    "imagehlp",
    "imm32",
    "kernel32",
    "kernelbase",
    "msvcrt",
    "normaliz",
    "ntdll",
    "ole32",
    "oleaut32",
    "psapi",
    "rpcrt4",
    "sechost",
    "setupapi",
    "shcore",
    "shell32",
    "shlwapi",
    "user32",
    "wldap32",
    "ws2_32",
];

/// Those that the programs of then always ask for like this, with `LoadLibrary`, and do not do without: the
/// ones with a stand-in that has what they look for.
pub(super) fn has_stand_in(name: &[u16]) -> bool {
    const LOOKED_FOR: [&str; 14] = [
        "avicap32.dll",
        "dbghelp.dll",
        "lz32.dll",
        "msacm32.dll",
        "mscms.dll",
        "mswsock.dll",
        "msvfw32.dll",
        "rstrtmgr.dll",
        "sensapi.dll",
        "urlmon.dll",
        "wininet.dll",
        "winspool.drv",
        "wintrust.dll",
        "wtsapi32.dll",
    ];
    let is = |other: &str| same_name(name, &other.encode_utf16().collect::<Vec<_>>());
    is_active() && LOOKED_FOR.into_iter().any(is)
}

/// A DLL of 32-bit code: next to the program, or where those of Windows are. It goes before those of
/// windrost, which are not the same inside: the C++ library of one that brings it has other names.
pub(super) fn find(name: &[u16]) -> Result<Option<&'static Module>> {
    if !is_active() {
        return Ok(None);
    }
    let file = file_name(name);
    if let Some(module) = find_module(file) {
        return Ok(Some(module));
    }
    let is_of_system = ONLY_OF_SYSTEM.into_iter().any(|one| {
        let one: Vec<u16> = one.encode_utf16().chain(".dll".encode_utf16()).collect();
        same_name(file, &one)
    });
    if is_of_system {
        return Ok(None);
    }
    let mut candidates: Vec<Vec<u16>> = Vec::new();
    if file.len() != name.len() {
        candidates.push(name.to_vec());
    } else {
        let program = path::units(&program().full_name);
        let folder = &program[..program.len() - file_name(program).len()];
        let inside = |folder: &[u16]| {
            let separator: &[u16] = match folder.last() {
                Some(&last) if last == b'\\' as u16 => &[],
                _ => &[b'\\' as u16],
            };
            [folder, separator, name].concat()
        };
        candidates.push(inside(folder));
        let folders = FOLDERS.lock();
        candidates.extend(folders.loading.last().map(|one| inside(one)));
        candidates.extend(folders.first.as_ref().map(|one| inside(one)));
        drop(folders);
        candidates.push(inside(&FOLDER.encode_utf16().collect::<Vec<_>>()));
    }
    match map_first(&candidates, |base, _| is_32(base)) {
        // There is one of 64 bits: the usual way says whether it is valid.
        Err(Status::INVALID_IMAGE_FORMAT) => Ok(None),
        other => other,
    }
}

/// The address for 32-bit code of a function that has been looked for in a module.
pub(super) fn link(base: u64, symbol: Symbol, found: Result<u64>) -> Result<u64> {
    if let Ok(address) = found
        && module_at(address).is_some_and(|module| is_32(module.base))
    {
        return found;
    }
    let (Some(hooks), false) = (hooks(), is_32(base) && found.is_err()) else {
        return found;
    };
    let name = match symbol {
        Symbol::Name(name) => name,
        Symbol::Ordinal(ordinal) => match name_of(base, ordinal) {
            Some(name) => name,
            None => return Err(Status::ENTRYPOINT_NOT_FOUND),
        },
    };
    let address = found.unwrap_or(0);
    let with = |name: &CStr| {
        // SAFETY: the text is valid during the call.
        match unsafe { (hooks.link)(name.as_ptr(), address) } {
            0 => Err(Status::ENTRYPOINT_NOT_FOUND),
            address => Ok(address as u64),
        }
    };
    with(name).or_else(|status| with(other_name(name).ok_or(status)?))
}

/// The name of the function with that number.
fn name_of(base: u64, ordinal: u32) -> Option<&'static CStr> {
    // SAFETY: the export table is from an already validated image.
    unsafe {
        let (offset, _) = directory(base, DIRECTORY_EXPORTS)?;
        let exports = &*at::<ExportDirectory>(base, offset);
        let index = ordinal.checked_sub(exports.ordinal_base)?;
        let ordinals = at::<u16>(base, exports.ordinals);
        let position = (0..exports.name_count as usize)
            .find(|&position| *ordinals.add(position) as u32 == index)?;
        let name = *at::<u32>(base, exports.names).add(position);
        Some(CStr::from_ptr(at::<c_char>(base, name)))
    }
}

/// The address for 32-bit code of a `stub`.
pub fn plain(address: u64) -> u64 {
    // SAFETY: the function has no arguments and does not return.
    hooks().map_or(0, |hooks| unsafe { (hooks.plain)(address) as u64 })
}

/// Prepares the thread-local storage of an image, and returns where its functions are.
pub unsafe fn add_tls(directory: u64) -> *const u64 {
    /// Fourth field of `IMAGE_TLS_DIRECTORY32`.
    const CALLBACKS: u64 = 12;
    if let Some(hooks) = hooks() {
        unsafe { (hooks.add_tls)(directory) };
    }
    unsafe { *((directory + CALLBACKS) as *const u32) as u64 as *const u64 }
}

pub unsafe fn notify(base: u64, entry: u64, callbacks: u64, reason: u32, reserved: u64) -> bool {
    hooks().is_none_or(|hooks| unsafe {
        (hooks.notify)(base, entry, callbacks, reason, reserved) != 0
    })
}

/// Runs the program.
pub fn run(entry: u64) -> u32 {
    // SAFETY: everything that the program needs is loaded.
    hooks().map_or(0, |hooks| unsafe { (hooks.run)(entry) })
}

/// Offers an exception to 32-bit code, if that is where the registers are or if the walk of the stack has
/// reached where it called. `None` if it is not its turn.
pub unsafe fn dispatch(
    record: *mut ExceptionRecord,
    context: *mut Context,
    walk: &Context,
) -> Option<bool> {
    let hooks = hooks()?;
    let stack = match walk {
        _ if walk.cs == CODE_32 => 0,
        _ if (hooks.gate[0]..hooks.gate[1]).contains(&walk.rip) => walk.registers[Context::RSP],
        _ => return None,
    };
    Some(unsafe { (hooks.dispatch)(record, context, stack) } != 0)
}
