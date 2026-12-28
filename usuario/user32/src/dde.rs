//! DDE, the old way for programs to talk to each other. Here there is nobody to talk to: starting
//! fails, and programs go on without it. Joining the two values of a message does work, because it
//! is also used to send them without this library.

use crate::{Bool, FALSE, TRUE};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalUnlock(block: u64) -> i32;
    fn GlobalFree(block: u64) -> u64;
}

const ADVISE: u32 = 0x3E2;
const ACK: u32 = 0x3E4;
const DATA: u32 = 0x3E5;
const POKE: u32 = 0x3E7;
const EXECUTE: u32 = 0x3E8;

/// The two values of these go in a memory block.
fn uses_block(message: u32) -> bool {
    matches!(message, ADVISE | ACK | DATA | POKE)
}

#[unsafe(no_mangle)]
pub extern "system" fn PackDDElParam(message: u32, low: u64, high: u64) -> u64 {
    const MOVABLE: u32 = 2;
    if message == EXECUTE {
        return high;
    }
    if !uses_block(message) {
        return low & 0xFFFF | (high & 0xFFFF) << 16;
    }
    // SAFETY: the block has room for both.
    unsafe {
        let block = GlobalAlloc(MOVABLE, 16);
        let target = GlobalLock(block).cast::<[u64; 2]>();
        if target.is_null() {
            return 0;
        }
        target.write_unaligned([low, high]);
        GlobalUnlock(block);
        block
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnpackDDElParam(
    message: u32,
    packed: u64,
    low: *mut u64,
    high: *mut u64,
) -> Bool {
    let (first, second) = if message == EXECUTE {
        (0, packed)
    } else if uses_block(message) {
        // SAFETY: it is a block from `PackDDElParam`; no other can be read from.
        unsafe {
            let source = GlobalLock(packed).cast::<[u64; 2]>();
            if source.is_null() {
                return FALSE;
            }
            let [first, second] = source.read_unaligned();
            GlobalUnlock(packed);
            (first, second)
        }
    } else {
        (packed & 0xFFFF, packed >> 16 & 0xFFFF)
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        if !low.is_null() {
            *low = first;
        }
        if !high.is_null() {
            *high = second;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn FreeDDElParam(message: u32, packed: u64) -> Bool {
    // SAFETY: it is a block from `PackDDElParam`; any other is rejected.
    (!uses_block(message) || unsafe { GlobalFree(packed) } == 0) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn DdeInitializeW(_id: u64, _callback: u64, _flags: u32, _: u32) -> u32 {
    const SYSTEM_ERROR: u32 = 0x400F;
    SYSTEM_ERROR
}

/// Everything requires what `DdeInitializeW` returns, and it returns nothing.
macro_rules! without_conversation {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            0
        }
    )* };
}

without_conversation! {
    DdeUninitialize DdeConnect DdeDisconnect DdeCreateStringHandleW DdeFreeStringHandle
    DdeClientTransaction DdeFreeDataHandle
}
