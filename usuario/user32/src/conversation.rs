//! DDE, la forma antigua de hablar entre programas, con la biblioteca que la lleva. Aquí no
//! hay con quién hablar: empezar falla, y lo demás pide lo que daría al empezar.

const SYSTEM_ERROR: u32 = 0x400F;
const NOT_INITIALIZED: u32 = 0x4003;

#[unsafe(no_mangle)]
pub extern "system" fn DdeInitializeA(_id: u64, _callback: u64, _flags: u32, _: u32) -> u32 {
    SYSTEM_ERROR
}

#[unsafe(no_mangle)]
pub extern "system" fn DdeGetLastError(_id: u32) -> u32 {
    NOT_INITIALIZED
}

macro_rules! without_conversation {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            0
        }
    )* };
}

without_conversation! {
    DdeCreateDataHandle DdeGetData DdeAddData DdeAccessData DdeUnaccessData DdeNameService
    DdePostAdvise DdeQueryStringW DdeQueryStringA DdeCreateStringHandleA DdeKeepStringHandle
    DdeCmpStringHandles DdeAbandonTransaction DdeConnectList DdeDisconnectList
    DdeQueryNextServer DdeQueryConvInfo DdeEnableCallback DdeReconnect DdeSetUserHandle
    DdeImpersonateClient
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalUnlock(block: u64) -> i32;
}

/// Contesta a un mensaje con el mismo bloque con el que llegó, si los dos llevan uno.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReuseDDElParam(
    packed: u64,
    message: u32,
    next: u32,
    low: u64,
    high: u64,
) -> u64 {
    const EXECUTE: u32 = 0x3E8;
    // WM_DDE_ADVISE, ACK, DATA y POKE.
    let uses_block = |message: u32| matches!(message, 0x3E2 | 0x3E4 | 0x3E5 | 0x3E7);
    if uses_block(next) && uses_block(message) {
        // SAFETY: es el bloque de un mensaje; de otra cosa no se puede leer.
        unsafe {
            let target = GlobalLock(packed).cast::<[u64; 2]>();
            if target.is_null() {
                return 0;
            }
            target.write_unaligned([low, high]);
            GlobalUnlock(packed);
        }
        return packed;
    }
    match next {
        EXECUTE => high,
        _ => low & 0xFFFF | (high & 0xFFFF) << 16,
    }
}
