//! What the DLLs that carry COM objects from one program to another are made of. No call leaves the
//! program, so none of their objects gets to be created: `NdrDllGetClassObject` gives none, and
//! those DLLs then look in the rest of their classes.

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const CLASS_NOT_AVAILABLE: i32 = 0x8004_0111_u32 as i32;

#[link(name = "combase")]
unsafe extern "system" {
    fn CoTaskMemAlloc(size: usize) -> *mut u8;
    fn CoTaskMemFree(block: *mut u8);
}

#[unsafe(no_mangle)]
pub extern "system" fn NdrOleAllocate(size: usize) -> *mut u8 {
    // SAFETY: it has no requirements.
    unsafe { CoTaskMemAlloc(size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrOleFree(block: *mut u8) {
    // SAFETY: the caller guarantees it.
    unsafe { CoTaskMemFree(block) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrDllGetClassObject(
    _class: u64,
    _interface: u64,
    target: *mut u64,
    _files: u64,
    _own_class: u64,
    _factory: u64,
) -> i32 {
    if !target.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { *target = 0 };
    }
    CLASS_NOT_AVAILABLE
}

macro_rules! answers {
    ($($answer:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            $answer
        }
    )*)* };
}

answers! {
    S_OK => { NdrDllCanUnloadNow }
    // They are the tables of objects that do not exist. Neither are they written in the registry:
    // they would say that something works which does not.
    E_NOTIMPL => {
        NdrDllRegisterProxy NdrDllUnregisterProxy CStdStubBuffer_QueryInterface
        CStdStubBuffer_Connect CStdStubBuffer_Invoke CStdStubBuffer_DebugServerQueryInterface
        IUnknown_QueryInterface_Proxy NdrStubForwardingFunction CreateProxyFromTypeInfo
        CreateStubFromTypeInfo NdrStubInitialize NdrProxyErrorHandler
    }
    // `IsIIDSupported` gives another object: a null.
    0 => { CStdStubBuffer_IsIIDSupported }
    // The references left.
    0 => {
        CStdStubBuffer_AddRef CStdStubBuffer_CountRefs NdrCStdStubBuffer_Release
        NdrCStdStubBuffer2_Release IUnknown_AddRef_Proxy IUnknown_Release_Proxy
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CStdStubBuffer_Disconnect(_this: u64) {}

#[unsafe(no_mangle)]
pub extern "system" fn CStdStubBuffer_DebugServerRelease(_this: u64, _object: u64) {}
