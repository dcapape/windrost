//! `imm32.dll` of windrost. In Windows it connects programs with the input method editor, the one that
//! composes Chinese, Japanese or Korean characters. Here there is none: a window has no input
//! context, and whatever is asked about one gets the same answer that Windows gives for a null
//! context. Letters arrive all the same, through `WM_CHAR`.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

comun::runtime!();

type Bool = i32;
const FALSE: Bool = 0;
const TRUE: Bool = 1;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

#[link(name = "user32")]
unsafe extern "system" {
    fn IsWindow(window: u64) -> Bool;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_imm32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// The given context cannot be from here.
fn no_context() -> Bool {
    const INVALID_HANDLE: u32 = 6;
    // SAFETY: it has no requirements.
    unsafe { SetLastError(INVALID_HANDLE) };
    FALSE
}

/// Functions that change a context.
macro_rules! no_context {
    ($($name:ident($($kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $kind),*) -> Bool {
            no_context()
        }
    )* };
}

no_context! {
    ImmSetCompositionStringW(u64, u32, u64, u32, u64, u32);
    ImmSetCompositionWindow(u64, u64);
    ImmSetCompositionFontW(u64, u64);
    ImmSetCandidateWindow(u64, u64);
    ImmSetOpenStatus(u64, Bool);
    ImmSetConversionStatus(u64, u32, u32);
    ImmDestroyContext(u64);
    ImmGetCandidateWindow(u64, u32, u64);
    ImmGetCompositionWindow(u64, u64);
    ImmGetCompositionFontW(u64, u64);
    ImmGetCompositionFontA(u64, u64);
    ImmSetCompositionFontA(u64, u64);
    ImmSetCompositionStringA(u64, u32, u64, u32, u64, u32);
    ImmSetStatusWindowPos(u64, u64);
    ImmGetStatusWindowPos(u64, u64);
}

/// Without an editor to use it, a context of one's own would be useless: none is given.
#[unsafe(no_mangle)]
pub extern "system" fn ImmCreateContext() -> u64 {
    0
}

/// Questions about the editor of a keyboard. The existing one has none, and the answer is zero: no
/// window, no name, no file and no options.
macro_rules! no_editor {
    ($($name:ident($($kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $kind),*) -> u32 {
            0
        }
    )* };
}

no_editor! {
    ImmGetIMEFileNameW(u64, u64, u32);
    ImmGetIMEFileNameA(u64, u64, u32);
    ImmGetDescriptionW(u64, u64, u32);
    ImmGetDescriptionA(u64, u64, u32);
    ImmGetProperty(u64, u32);
    ImmIsIME(u64);
    ImmConfigureIMEW(u64, u64, u32, u64);
    ImmConfigureIMEA(u64, u64, u32, u64);
    ImmRegisterWordW(u64, u64, u32, u64);
    ImmRegisterWordA(u64, u64, u32, u64);
    ImmUnregisterWordW(u64, u64, u32, u64);
    ImmUnregisterWordA(u64, u64, u32, u64);
    ImmIsUIMessageW(u64, u32, u64, u64);
    ImmIsUIMessageA(u64, u32, u64, u64);
    ImmGetCandidateListW(u64, u32, u64, u32);
    ImmGetCandidateListA(u64, u32, u64, u32);
    ImmGetCandidateListCountW(u64, u64);
    ImmGetCandidateListCountA(u64, u64);
    ImmGetGuideLineW(u64, u32, u64, u32);
    ImmGetGuideLineA(u64, u32, u64, u32);
    ImmGetConversionListW(u64, u64, u64, u64, u32, u32);
    ImmGetConversionListA(u64, u64, u64, u64, u32, u32);
}

#[unsafe(no_mangle)]
pub extern "system" fn ImmGetDefaultIMEWnd(_window: u64) -> u64 {
    0
}

/// The key that the editor has kept. None is kept: this is the one that says so.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetVirtualKey(_window: u64) -> u32 {
    const PROCESS_KEY: u32 = 0xE5;
    PROCESS_KEY
}

#[unsafe(no_mangle)]
pub extern "system" fn ImmGetCompositionStringA(_: u64, _: u32, _: u64, _: u32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn ImmEscapeA(_: u64, _: u64, _: u32, _: u64) -> i64 {
    no_context() as i64
}

/// What it asks for is already so.
#[unsafe(no_mangle)]
pub extern "system" fn ImmDisableLegacyIME() -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ImmGetContext(_window: u64) -> u64 {
    0
}

/// Always succeeds, in Windows too.
#[unsafe(no_mangle)]
pub extern "system" fn ImmReleaseContext(_window: u64, _context: u64) -> Bool {
    TRUE
}

/// Returns the context that the window had.
#[unsafe(no_mangle)]
pub extern "system" fn ImmAssociateContext(_window: u64, _context: u64) -> u64 {
    0
}

/// Removing the context from a window leaves it as it is. There is none to set, not even the one
/// that Windows gives it on creation.
#[unsafe(no_mangle)]
pub extern "system" fn ImmAssociateContextEx(window: u64, context: u64, flags: u32) -> Bool {
    const DEFAULT: u32 = 0x10;
    // SAFETY: it has no requirements.
    (context == 0 && flags & DEFAULT == 0 && unsafe { IsWindow(window) } != 0) as Bool
}

/// How many bytes the text being composed takes.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetCompositionStringW(
    _context: u64,
    _what: u32,
    _target: u64,
    _size: u32,
) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn ImmNotifyIME(_context: u64, _action: u32, _index: u32, _: u32) -> Bool {
    FALSE
}

/// There is no mode to report, and both destinations stay as they were.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetConversionStatus(_context: u64, _mode: u64, _sentence: u64) -> Bool {
    FALSE
}

/// The input editor is closed.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetOpenStatus(_context: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn ImmEscapeW(_layout: u64, _context: u64, _escape: u32, _data: u64) -> i64 {
    no_context() as i64
}

/// What it asks for is already so.
#[unsafe(no_mangle)]
pub extern "system" fn ImmDisableIME(_thread: u32) -> Bool {
    TRUE
}

/// What an editor and its windows do to each other.
macro_rules! no_contexts {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            no_context() as u64
        }
    )* };
}

no_contexts! {
    ImmCreateIMCC ImmDestroyIMCC ImmLockIMC ImmLockIMCC ImmUnlockIMC ImmUnlockIMCC ImmReSizeIMCC
    ImmGetIMCCLockCount ImmGetIMCCSize ImmGetIMCLockCount ImmGenerateMessage ImmCreateSoftKeyboard
    ImmDestroySoftKeyboard ImmShowSoftKeyboard ImmInstallIMEA ImmInstallIMEW ImmRequestMessageA
    ImmRequestMessageW ImmSimulateHotKey ImmGetHotKey ImmSetHotKey
}

no_editor! {
    ImmEnumRegisterWordA(u64, u64, u64, u32, u64, u64);
    ImmEnumRegisterWordW(u64, u64, u64, u32, u64, u64);
    ImmGetRegisterWordStyleA(u64, u32, u64);
    ImmGetRegisterWordStyleW(u64, u32, u64);
    ImmGetImeMenuItemsA(u64, u32, u32, u64, u64, u32);
    ImmGetImeMenuItemsW(u64, u32, u32, u64, u64, u32);
}

/// There is none to enumerate, and that is a successful end.
#[unsafe(no_mangle)]
pub extern "system" fn ImmEnumInputContext(_thread: u32, _told: u64, _data: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ImmDisableTextFrameService(_thread: u32) -> Bool {
    TRUE
}
