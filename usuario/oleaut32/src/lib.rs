//! `oleaut32.dll` de mi-os: los textos de COM (`BSTR`), los valores con tipo (`VARIANT`) y
//! sus conversiones, las listas (`SAFEARRAY`), las fechas y el error del hilo. No hay
//! bibliotecas de tipos. Los programas suelen pedir sus funciones por número.

#![no_std]
#![allow(non_snake_case)]
// Quien llama responde de los punteros, como en cualquier función de Windows.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod absent;
mod arithmetic;
mod array;
mod call;
mod dates;
mod errors;
mod font;
#[path = "../../combase/src/lazy.rs"]
mod lazy;
#[allow(dead_code)] // tiene también lo que solo usa `combase`
#[path = "../../combase/src/object.rs"]
mod object;
mod properties;
mod simple;
mod value;
mod values;
mod variant;
mod wire;

use comun::user::process_heap;
use comun::zone::SystemTime;
use core::ptr;
use variant::VariantClear;

comun::runtime!();
comun::numbers_above!(1000);

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
/// `DISP_E_TYPEMISMATCH` y `DISP_E_OVERFLOW`.
const TYPE_MISMATCH: i32 = 0x8002_0005_u32 as i32;
const OVERFLOW: i32 = 0x8002_000A_u32 as i32;
/// Delante del texto va su tamaño en bytes. Con ocho, el texto queda alineado.
const HEADER: usize = 8;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn HeapAlloc(heap: u64, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: u64, flags: u32, block: *mut u8) -> i32;
    fn CompareStringW(
        language: u32,
        flags: u32,
        a: *const u16,
        a_length: i32,
        b: *const u16,
        b_length: i32,
    ) -> i32;
    fn GetLocalTime(time: *mut SystemTime);
    fn TlsAlloc() -> u32;
    fn TlsGetValue(index: u32) -> u64;
    fn TlsSetValue(index: u32, value: u64) -> i32;
    fn lstrlenW(text: *const u16) -> i32;
}

comun::numbered! {
    SysAllocString: SysAllocString = 2;
    SysReAllocString: SysReAllocString = 3;
    SysAllocStringLen: SysAllocStringLen = 4;
    SysReAllocStringLen: SysReAllocStringLen = 5;
    SysFreeString: SysFreeString = 6;
    SysStringLen: SysStringLen = 7;
    VariantInit: variant::VariantInit = 8;
    VariantClear: variant::VariantClear = 9;
    VariantCopy: variant::VariantCopy = 10;
    VariantCopyInd: variant::VariantCopyInd = 11;
    VariantChangeType: variant::VariantChangeType = 12;
    VariantTimeToDosDateTime: dates::VariantTimeToDosDateTime = 13;
    DosDateTimeToVariantTime: dates::DosDateTimeToVariantTime = 14;
    SafeArrayCreate: array::SafeArrayCreate = 15;
    SafeArrayDestroy: array::SafeArrayDestroy = 16;
    SafeArrayGetDim: array::SafeArrayGetDim = 17;
    SafeArrayGetElemsize: array::SafeArrayGetElemsize = 18;
    SafeArrayGetUBound: array::SafeArrayGetUBound = 19;
    SafeArrayGetLBound: array::SafeArrayGetLBound = 20;
    SafeArrayLock: array::SafeArrayLock = 21;
    SafeArrayUnlock: array::SafeArrayUnlock = 22;
    SafeArrayAccessData: array::SafeArrayAccessData = 23;
    SafeArrayUnaccessData: array::SafeArrayUnaccessData = 24;
    SafeArrayGetElement: array::SafeArrayGetElement = 25;
    SafeArrayPutElement: array::SafeArrayPutElement = 26;
    SafeArrayCopy: array::SafeArrayCopy = 27;
    DispGetParam: absent::DispGetParam = 28;
    DispGetIDsOfNames: call::DispGetIDsOfNames = 29;
    DispInvoke: call::DispInvoke = 30;
    CreateDispTypeInfo: absent::CreateDispTypeInfo = 31;
    CreateStdDispatch: absent::CreateStdDispatch = 32;
    RegisterActiveObject: absent::RegisterActiveObject = 33;
    RevokeActiveObject: absent::RevokeActiveObject = 34;
    GetActiveObject: absent::GetActiveObject = 35;
    SafeArrayAllocDescriptor: array::SafeArrayAllocDescriptor = 36;
    SafeArrayAllocData: array::SafeArrayAllocData = 37;
    SafeArrayDestroyDescriptor: array::SafeArrayDestroyDescriptor = 38;
    SafeArrayDestroyData: array::SafeArrayDestroyData = 39;
    SafeArrayRedim: array::SafeArrayRedim = 40;
    SafeArrayAllocDescriptorEx: array::SafeArrayAllocDescriptorEx = 41;
    SafeArrayCreateEx: array::SafeArrayCreateEx = 42;
    SafeArrayCreateVectorEx: array::SafeArrayCreateVectorEx = 43;
    SafeArraySetRecordInfo: array::SafeArraySetRecordInfo = 44;
    SafeArrayGetRecordInfo: array::SafeArrayGetRecordInfo = 45;
    VarI2FromI4: simple::VarI2FromI4 = 49;
    VarI2FromR4: simple::VarI2FromR4 = 50;
    VarI2FromR8: simple::VarI2FromR8 = 51;
    VarI2FromCy: simple::VarI2FromCy = 52;
    VarI2FromDate: simple::VarI2FromDate = 53;
    VarI2FromStr: simple::VarI2FromStr = 54;
    VarI4FromR4: simple::VarI4FromR4 = 60;
    VarI4FromR8: simple::VarI4FromR8 = 61;
    VarI4FromCy: simple::VarI4FromCy = 62;
    VarI4FromDate: simple::VarI4FromDate = 63;
    VarI4FromStr: simple::VarI4FromStr = 64;
    SafeArrayGetIID: array::SafeArrayGetIID = 67;
    VarR4FromI4: simple::VarR4FromI4 = 70;
    VarR4FromR8: simple::VarR4FromR8 = 71;
    VarR4FromCy: simple::VarR4FromCy = 72;
    VarR4FromDate: simple::VarR4FromDate = 73;
    VarR4FromStr: simple::VarR4FromStr = 74;
    SafeArrayGetVartype: array::SafeArrayGetVartype = 77;
    VarR8FromI4: simple::VarR8FromI4 = 80;
    VarR8FromR4: simple::VarR8FromR4 = 81;
    VarR8FromCy: simple::VarR8FromCy = 82;
    VarR8FromDate: simple::VarR8FromDate = 83;
    VarR8FromStr: simple::VarR8FromStr = 84;
    VarR8FromBool: simple::VarR8FromBool = 86;
    VarDateFromI2: simple::VarDateFromI2 = 89;
    VarDateFromI4: simple::VarDateFromI4 = 90;
    VarDateFromR4: simple::VarDateFromR4 = 91;
    VarDateFromR8: simple::VarDateFromR8 = 92;
    VarDateFromCy: simple::VarDateFromCy = 93;
    VarDateFromStr: simple::VarDateFromStr = 94;
    VarDateFromBool: simple::VarDateFromBool = 96;
    VarCyFromI2: simple::VarCyFromI2 = 99;
    VarCyFromI4: simple::VarCyFromI4 = 100;
    VarCyFromR4: simple::VarCyFromR4 = 101;
    VarCyFromR8: simple::VarCyFromR8 = 102;
    VarCyFromDate: simple::VarCyFromDate = 103;
    VarCyFromStr: simple::VarCyFromStr = 104;
    VarCyFromBool: simple::VarCyFromBool = 106;
    VarBstrFromUI1: simple::VarBstrFromUI1 = 108;
    VarBstrFromI2: simple::VarBstrFromI2 = 109;
    VarBstrFromI4: simple::VarBstrFromI4 = 110;
    VarBstrFromR4: simple::VarBstrFromR4 = 111;
    VarBstrFromR8: simple::VarBstrFromR8 = 112;
    VarBstrFromCy: simple::VarBstrFromCy = 113;
    VarBstrFromDate: simple::VarBstrFromDate = 114;
    VarBstrFromBool: simple::VarBstrFromBool = 116;
    VarBoolFromI2: simple::VarBoolFromI2 = 119;
    VarBoolFromI4: simple::VarBoolFromI4 = 120;
    VarBoolFromR4: simple::VarBoolFromR4 = 121;
    VarBoolFromR8: simple::VarBoolFromR8 = 122;
    VarBoolFromDate: simple::VarBoolFromDate = 123;
    VarBoolFromCy: simple::VarBoolFromCy = 124;
    VarBoolFromStr: simple::VarBoolFromStr = 125;
    VarUI1FromStr: simple::VarUI1FromStr = 136;
    DispCallFunc: call::DispCallFunc = 146;
    VariantChangeTypeEx: variant::VariantChangeTypeEx = 147;
    SafeArrayPtrOfIndex: array::SafeArrayPtrOfIndex = 148;
    SysStringByteLen: SysStringByteLen = 149;
    SysAllocStringByteLen: SysAllocStringByteLen = 150;
    LoadTypeLib: LoadTypeLib = 161;
    LoadRegTypeLib: LoadRegTypeLib = 162;
    RegisterTypeLib: RegisterTypeLib = 163;
    QueryPathOfRegTypeLib: absent::QueryPathOfRegTypeLib = 164;
    VarParseNumFromStr: arithmetic::VarParseNumFromStr = 46;
    VarNumFromParseNum: arithmetic::VarNumFromParseNum = 47;
    VarFormatFromTokens: absent::VarFormatFromTokens = 139;
    VarTokenizeFormatString: absent::VarTokenizeFormatString = 140;
    VarAdd: arithmetic::VarAdd = 141;
    VarAnd: arithmetic::VarAnd = 142;
    VarDiv: arithmetic::VarDiv = 143;
    VarEqv: arithmetic::VarEqv = 152;
    VarIdiv: arithmetic::VarIdiv = 153;
    VarImp: arithmetic::VarImp = 154;
    VarMod: arithmetic::VarMod = 155;
    VarMul: arithmetic::VarMul = 156;
    VarOr: arithmetic::VarOr = 157;
    VarPow: arithmetic::VarPow = 158;
    VarSub: arithmetic::VarSub = 159;
    LHashValOfNameSys: arithmetic::LHashValOfNameSys = 165;
    LHashValOfNameSysA: arithmetic::LHashValOfNameSysA = 166;
    VarXor: arithmetic::VarXor = 167;
    VarAbs: arithmetic::VarAbs = 168;
    VarFix: arithmetic::VarFix = 169;
    OaBuildVersion: arithmetic::OaBuildVersion = 170;
    VarInt: arithmetic::VarInt = 172;
    VarNeg: arithmetic::VarNeg = 173;
    VarNot: arithmetic::VarNot = 174;
    VarRound: arithmetic::VarRound = 175;
    VarCat: arithmetic::VarCat = 318;
    VarCmp: variant::VarCmp = 176;
    VarDecAdd: simple::VarDecAdd = 177;
    VarDecDiv: simple::VarDecDiv = 178;
    VarDecMul: simple::VarDecMul = 179;
    CreateTypeLib2: absent::CreateTypeLib2 = 180;
    VarDecSub: simple::VarDecSub = 181;
    VarDecAbs: simple::VarDecAbs = 182;
    LoadTypeLibEx: LoadTypeLibEx = 183;
    SystemTimeToVariantTime: dates::SystemTimeToVariantTime = 184;
    VariantTimeToSystemTime: dates::VariantTimeToSystemTime = 185;
    UnRegisterTypeLib: UnRegisterTypeLib = 186;
    VarDecFix: simple::VarDecFix = 187;
    VarDecInt: simple::VarDecInt = 188;
    VarDecNeg: simple::VarDecNeg = 189;
    VarDecFromUI1: simple::VarDecFromUI1 = 190;
    VarDecFromI2: simple::VarDecFromI2 = 191;
    VarDecFromI4: simple::VarDecFromI4 = 192;
    VarDecFromR4: simple::VarDecFromR4 = 193;
    VarDecFromR8: simple::VarDecFromR8 = 194;
    VarDecFromStr: simple::VarDecFromStr = 197;
    GetErrorInfo: errors::GetErrorInfo = 200;
    SetErrorInfo: errors::SetErrorInfo = 201;
    CreateErrorInfo: errors::CreateErrorInfo = 202;
    VarDecRound: simple::VarDecRound = 203;
    VarDecCmp: simple::VarDecCmp = 204;
    VarI2FromDec: simple::VarI2FromDec = 208;
    VarI4FromDec: simple::VarI4FromDec = 212;
    VarR4FromDec: simple::VarR4FromDec = 216;
    VarR8FromDec: simple::VarR8FromDec = 220;
    VarCyFromDec: simple::VarCyFromDec = 228;
    VarBstrFromI1: simple::VarBstrFromI1 = 229;
    VarBstrFromUI2: simple::VarBstrFromUI2 = 230;
    VarBstrFromUI4: simple::VarBstrFromUI4 = 231;
    VarBstrFromDec: simple::VarBstrFromDec = 232;
    VarUI1FromDec: simple::VarUI1FromDec = 240;
    VarDecFromUI2: simple::VarDecFromUI2 = 242;
    VarDecFromUI4: simple::VarDecFromUI4 = 243;
    VarI1FromStr: simple::VarI1FromStr = 251;
    VarUI2FromStr: simple::VarUI2FromStr = 264;
    VarUI2FromDec: simple::VarUI2FromDec = 269;
    VarUI4FromStr: simple::VarUI4FromStr = 277;
    VarUI4FromDec: simple::VarUI4FromDec = 282;
    VarCyAdd: simple::VarCyAdd = 299;
    VarCyMul: simple::VarCyMul = 303;
    VarCySub: simple::VarCySub = 305;
    VarBstrCat: errors::VarBstrCat = 313;
    VarBstrCmp: errors::VarBstrCmp = 314;
    GetRecordInfoFromTypeInfo: absent::GetRecordInfoFromTypeInfo = 323;
    VarDateFromUdate: dates::VarDateFromUdate = 330;
    VarUdateFromDate: dates::VarUdateFromDate = 331;
    GetAltMonthNames: absent::GetAltMonthNames = 332;
    VarI8FromStr: simple::VarI8FromStr = 339;
    VarI8FromDec: simple::VarI8FromDec = 345;
    VarBstrFromI8: simple::VarBstrFromI8 = 368;
    VarBstrFromUI8: simple::VarBstrFromUI8 = 369;
    VarDecFromI8: simple::VarDecFromI8 = 374;
    VarDecFromUI8: simple::VarDecFromUI8 = 375;
    SafeArrayCreateVector: array::SafeArrayCreateVector = 411;
    SafeArrayCopyData: array::SafeArrayCopyData = 412;
    OleCreatePropertyFrameIndirect: absent::OleCreatePropertyFrame = 416;
    OleCreatePropertyFrame: absent::OleCreatePropertyFrame = 417;
    OleLoadPicture: absent::OleLoadPicture = 418;
    OleCreatePictureIndirect: absent::OleCreatePictureIndirect = 419;
    OleCreateFontIndirect: font::OleCreateFontIndirect = 420;
    OleTranslateColor: absent::OleTranslateColor = 421;
    VarUI8FromStr: simple::VarUI8FromStr = 435;
    VarUI8FromDec: simple::VarUI8FromDec = 441;
    RegisterTypeLibForUser: RegisterTypeLib = 442;
    UnRegisterTypeLibForUser: UnRegisterTypeLib = 443;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_oleaut32(_module: u64, reason: u32, _reserved: u64) -> i32 {
    const PROCESS_ATTACH: u32 = 1;
    const THREAD_DETACH: u32 = 3;
    match reason {
        PROCESS_ATTACH => errors::start(),
        THREAD_DETACH => errors::finish_thread(),
        _ => {}
    }
    1
}

/// Un texto de COM con esas letras.
fn new_text(text: &[u16]) -> Result<*mut u16, i32> {
    // SAFETY: se copia justo lo que hay.
    let new = unsafe { SysAllocStringLen(text.as_ptr(), text.len() as u32) };
    match new.is_null() {
        true => Err(E_OUTOFMEMORY),
        false => Ok(new),
    }
}

/// Las letras de un texto corriente, hasta su nulo.
unsafe fn text<'a>(text: *const u16) -> &'a [u16] {
    match text.is_null() {
        true => &[],
        // SAFETY: lo garantiza quien llama.
        false => unsafe { core::slice::from_raw_parts(text, lstrlenW(text) as usize) },
    }
}

/// El año de una fecha escrita sin él.
fn this_year() -> i64 {
    let mut now = SystemTime {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    // SAFETY: el puntero es válido durante la llamada.
    unsafe { GetLocalTime(&mut now) };
    now.year as i64
}

/// Reserva un texto de `size` bytes, con un nulo detrás. Si no se da de dónde
/// copiarlo, queda sin rellenar.
unsafe extern "system" fn SysAllocStringByteLen(text: *const u8, size: u32) -> *mut u16 {
    unsafe {
        let block = HeapAlloc(process_heap(), 0, HEADER + size as usize + 2);
        if block.is_null() {
            return ptr::null_mut();
        }
        let start = block.add(HEADER);
        start.sub(4).cast::<u32>().write(size);
        if !text.is_null() {
            start.copy_from_nonoverlapping(text, size as usize);
        }
        start.add(size as usize).cast::<u16>().write_unaligned(0);
        start.cast()
    }
}

unsafe extern "system" fn SysAllocStringLen(text: *const u16, length: u32) -> *mut u16 {
    match length.checked_mul(2) {
        Some(size) => unsafe { SysAllocStringByteLen(text.cast(), size) },
        None => ptr::null_mut(),
    }
}

unsafe extern "system" fn SysAllocString(text: *const u16) -> *mut u16 {
    if text.is_null() {
        return ptr::null_mut();
    }
    unsafe { SysAllocStringLen(text, lstrlenW(text) as u32) }
}

unsafe extern "system" fn SysReAllocStringLen(
    old: *mut *mut u16,
    text: *const u16,
    length: u32,
) -> i32 {
    unsafe {
        let new = SysAllocStringLen(text, length);
        if new.is_null() {
            return 0;
        }
        SysFreeString(old.replace(new));
    }
    1
}

unsafe extern "system" fn SysReAllocString(old: *mut *mut u16, text: *const u16) -> i32 {
    unsafe { SysReAllocStringLen(old, text, lstrlenW(text) as u32) }
}

unsafe extern "system" fn SysFreeString(text: *mut u16) {
    if !text.is_null() {
        unsafe { HeapFree(process_heap(), 0, text.cast::<u8>().sub(HEADER)) };
    }
}

unsafe extern "system" fn SysStringByteLen(text: *const u16) -> u32 {
    if text.is_null() {
        return 0;
    }
    unsafe { *text.cast::<u32>().sub(1) }
}

unsafe extern "system" fn SysStringLen(text: *const u16) -> u32 {
    unsafe { SysStringByteLen(text) / 2 }
}

// --- Bibliotecas de tipos (`.tlb`) ---
//
// No se entiende ese formato: es como si no estuvieran.

const CANNOT_LOAD_LIBRARY: i32 = 0x8002_9C4A_u32 as i32;
const REGISTRY_ACCESS: i32 = 0x8002_801C_u32 as i32;

unsafe extern "system" fn LoadTypeLib(file: *const u16, target: *mut u64) -> i32 {
    unsafe { LoadTypeLibEx(file, 0, target) }
}

unsafe extern "system" fn LoadTypeLibEx(file: *const u16, _how: u32, target: *mut u64) -> i32 {
    if file.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    CANNOT_LOAD_LIBRARY
}

extern "system" fn RegisterTypeLib(library: u64, _file: *const u16, _help: *const u16) -> i32 {
    match library {
        0 => E_INVALIDARG,
        _ => REGISTRY_ACCESS,
    }
}

extern "system" fn UnRegisterTypeLib(
    _id: u64,
    _major: u16,
    _minor: u16,
    _language: u32,
    _kind: u32,
) -> i32 {
    REGISTRY_ACCESS
}

/// No hay ninguna registrada.
unsafe extern "system" fn LoadRegTypeLib(
    _id: u64,
    _major: u16,
    _minor: u16,
    _language: u32,
    target: *mut u64,
) -> i32 {
    const NOT_REGISTERED: i32 = 0x8002_801D_u32 as i32;
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    NOT_REGISTERED
}
