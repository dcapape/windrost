//! `oleaut32.dll` of windrost: COM texts (`BSTR`), typed values (`VARIANT`) and their conversions,
//! arrays (`SAFEARRAY`), dates, the thread's error and type libraries. Programs usually ask for its
//! functions by number.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

mod absent;
mod arithmetic;
mod array;
mod bags;
mod call;
mod conversions;
mod dates;
mod errors;
mod font;
mod format;
mod image;
mod keys;
mod language;
#[path = "../../combase/src/lazy.rs"]
mod lazy;
#[allow(dead_code)] // also has what only `combase` uses
#[path = "../../combase/src/object.rs"]
mod object;
mod picture;
mod properties;
mod simple;
mod types;
mod value;
mod values;
mod variant;
mod wic;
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
/// `DISP_E_TYPEMISMATCH` and `DISP_E_OVERFLOW`.
const TYPE_MISMATCH: i32 = 0x8002_0005_u32 as i32;
const OVERFLOW: i32 = 0x8002_000A_u32 as i32;
/// The text is preceded by its size in bytes. With eight, the text is aligned.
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
    CreateDispTypeInfo: types::CreateDispTypeInfo = 31;
    CreateStdDispatch: types::CreateStdDispatch = 32;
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
    CreateTypeLib: types::CreateTypeLib = 160;
    LoadTypeLib: types::LoadTypeLib = 161;
    LoadRegTypeLib: types::LoadRegTypeLib = 162;
    RegisterTypeLib: types::RegisterTypeLib = 163;
    QueryPathOfRegTypeLib: types::QueryPathOfRegTypeLib = 164;
    VarParseNumFromStr: arithmetic::VarParseNumFromStr = 46;
    VarNumFromParseNum: arithmetic::VarNumFromParseNum = 47;
    VarFormatFromTokens: format::VarFormatFromTokens = 139;
    VarTokenizeFormatString: format::VarTokenizeFormatString = 140;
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
    CreateTypeLib2: types::CreateTypeLib2 = 180;
    VarDecSub: simple::VarDecSub = 181;
    VarDecAbs: simple::VarDecAbs = 182;
    LoadTypeLibEx: types::LoadTypeLibEx = 183;
    SystemTimeToVariantTime: dates::SystemTimeToVariantTime = 184;
    VariantTimeToSystemTime: dates::VariantTimeToSystemTime = 185;
    UnRegisterTypeLib: types::UnRegisterTypeLib = 186;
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
    GetRecordInfoFromGuids: types::GetRecordInfoFromGuids = 322;
    ClearCustData: types::ClearCustData = 171;
    GetRecordInfoFromTypeInfo: types::GetRecordInfoFromTypeInfo = 323;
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
    OleLoadPicture: picture::OleLoadPicture = 418;
    OleCreatePictureIndirect: picture::OleCreatePictureIndirect = 419;
    OleCreateFontIndirect: font::OleCreateFontIndirect = 420;
    OleTranslateColor: absent::OleTranslateColor = 421;
    VarUI8FromStr: simple::VarUI8FromStr = 435;
    VarUI8FromDec: simple::VarUI8FromDec = 441;
    RegisterTypeLibForUser: types::RegisterTypeLibForUser = 442;
    UnRegisterTypeLibForUser: types::UnRegisterTypeLibForUser = 443;
    VarI2FromUI1: simple::VarI2FromUI1 = 48;
    VarI2FromDisp: simple::VarI2FromDisp = 55;
    VarI2FromBool: simple::VarI2FromBool = 56;
    VarI4FromUI1: simple::VarI4FromUI1 = 58;
    VarI4FromI2: simple::VarI4FromI2 = 59;
    VarI4FromDisp: simple::VarI4FromDisp = 65;
    VarI4FromBool: simple::VarI4FromBool = 66;
    VarR4FromUI1: simple::VarR4FromUI1 = 68;
    VarR4FromI2: simple::VarR4FromI2 = 69;
    VarR4FromDisp: simple::VarR4FromDisp = 75;
    VarR4FromBool: simple::VarR4FromBool = 76;
    VarR8FromUI1: simple::VarR8FromUI1 = 78;
    VarR8FromI2: simple::VarR8FromI2 = 79;
    VarR8FromDisp: simple::VarR8FromDisp = 85;
    VarDateFromUI1: simple::VarDateFromUI1 = 88;
    VarDateFromDisp: simple::VarDateFromDisp = 95;
    VarCyFromUI1: simple::VarCyFromUI1 = 98;
    VarCyFromDisp: simple::VarCyFromDisp = 105;
    VarBstrFromDisp: simple::VarBstrFromDisp = 115;
    VarBoolFromUI1: simple::VarBoolFromUI1 = 118;
    VarBoolFromDisp: simple::VarBoolFromDisp = 126;
    VarUI1FromI2: simple::VarUI1FromI2 = 130;
    VarUI1FromI4: simple::VarUI1FromI4 = 131;
    VarUI1FromR4: simple::VarUI1FromR4 = 132;
    VarUI1FromR8: simple::VarUI1FromR8 = 133;
    VarUI1FromCy: simple::VarUI1FromCy = 134;
    VarUI1FromDate: simple::VarUI1FromDate = 135;
    VarUI1FromDisp: simple::VarUI1FromDisp = 137;
    VarUI1FromBool: simple::VarUI1FromBool = 138;
    VarDecFromDate: simple::VarDecFromDate = 195;
    VarDecFromCy: simple::VarDecFromCy = 196;
    VarDecFromDisp: simple::VarDecFromDisp = 198;
    VarDecFromBool: simple::VarDecFromBool = 199;
    VarI2FromI1: simple::VarI2FromI1 = 205;
    VarI2FromUI2: simple::VarI2FromUI2 = 206;
    VarI2FromUI4: simple::VarI2FromUI4 = 207;
    VarI4FromI1: simple::VarI4FromI1 = 209;
    VarI4FromUI2: simple::VarI4FromUI2 = 210;
    VarI4FromUI4: simple::VarI4FromUI4 = 211;
    VarR4FromI1: simple::VarR4FromI1 = 213;
    VarR4FromUI2: simple::VarR4FromUI2 = 214;
    VarR4FromUI4: simple::VarR4FromUI4 = 215;
    VarR8FromI1: simple::VarR8FromI1 = 217;
    VarR8FromUI2: simple::VarR8FromUI2 = 218;
    VarR8FromUI4: simple::VarR8FromUI4 = 219;
    VarDateFromI1: simple::VarDateFromI1 = 221;
    VarDateFromUI2: simple::VarDateFromUI2 = 222;
    VarDateFromUI4: simple::VarDateFromUI4 = 223;
    VarDateFromDec: simple::VarDateFromDec = 224;
    VarCyFromI1: simple::VarCyFromI1 = 225;
    VarCyFromUI2: simple::VarCyFromUI2 = 226;
    VarCyFromUI4: simple::VarCyFromUI4 = 227;
    VarBoolFromI1: simple::VarBoolFromI1 = 233;
    VarBoolFromUI2: simple::VarBoolFromUI2 = 234;
    VarBoolFromUI4: simple::VarBoolFromUI4 = 235;
    VarBoolFromDec: simple::VarBoolFromDec = 236;
    VarUI1FromI1: simple::VarUI1FromI1 = 237;
    VarUI1FromUI2: simple::VarUI1FromUI2 = 238;
    VarUI1FromUI4: simple::VarUI1FromUI4 = 239;
    VarDecFromI1: simple::VarDecFromI1 = 241;
    VarI1FromUI1: simple::VarI1FromUI1 = 244;
    VarI1FromI2: simple::VarI1FromI2 = 245;
    VarI1FromI4: simple::VarI1FromI4 = 246;
    VarI1FromR4: simple::VarI1FromR4 = 247;
    VarI1FromR8: simple::VarI1FromR8 = 248;
    VarI1FromDate: simple::VarI1FromDate = 249;
    VarI1FromCy: simple::VarI1FromCy = 250;
    VarI1FromDisp: simple::VarI1FromDisp = 252;
    VarI1FromBool: simple::VarI1FromBool = 253;
    VarI1FromUI2: simple::VarI1FromUI2 = 254;
    VarI1FromUI4: simple::VarI1FromUI4 = 255;
    VarI1FromDec: simple::VarI1FromDec = 256;
    VarUI2FromUI1: simple::VarUI2FromUI1 = 257;
    VarUI2FromI2: simple::VarUI2FromI2 = 258;
    VarUI2FromI4: simple::VarUI2FromI4 = 259;
    VarUI2FromR4: simple::VarUI2FromR4 = 260;
    VarUI2FromR8: simple::VarUI2FromR8 = 261;
    VarUI2FromDate: simple::VarUI2FromDate = 262;
    VarUI2FromCy: simple::VarUI2FromCy = 263;
    VarUI2FromDisp: simple::VarUI2FromDisp = 265;
    VarUI2FromBool: simple::VarUI2FromBool = 266;
    VarUI2FromI1: simple::VarUI2FromI1 = 267;
    VarUI2FromUI4: simple::VarUI2FromUI4 = 268;
    VarUI4FromUI1: simple::VarUI4FromUI1 = 270;
    VarUI4FromI2: simple::VarUI4FromI2 = 271;
    VarUI4FromI4: simple::VarUI4FromI4 = 272;
    VarUI4FromR4: simple::VarUI4FromR4 = 273;
    VarUI4FromR8: simple::VarUI4FromR8 = 274;
    VarUI4FromDate: simple::VarUI4FromDate = 275;
    VarUI4FromCy: simple::VarUI4FromCy = 276;
    VarUI4FromDisp: simple::VarUI4FromDisp = 278;
    VarUI4FromBool: simple::VarUI4FromBool = 279;
    VarUI4FromI1: simple::VarUI4FromI1 = 280;
    VarUI4FromUI2: simple::VarUI4FromUI2 = 281;
    VarI8FromUI1: simple::VarI8FromUI1 = 333;
    VarI8FromI2: simple::VarI8FromI2 = 334;
    VarI8FromR4: simple::VarI8FromR4 = 335;
    VarI8FromR8: simple::VarI8FromR8 = 336;
    VarI8FromCy: simple::VarI8FromCy = 337;
    VarI8FromDate: simple::VarI8FromDate = 338;
    VarI8FromDisp: simple::VarI8FromDisp = 340;
    VarI8FromBool: simple::VarI8FromBool = 341;
    VarI8FromI1: simple::VarI8FromI1 = 342;
    VarI8FromUI2: simple::VarI8FromUI2 = 343;
    VarI8FromUI4: simple::VarI8FromUI4 = 344;
    VarI2FromI8: simple::VarI2FromI8 = 346;
    VarI2FromUI8: simple::VarI2FromUI8 = 347;
    VarI4FromI8: simple::VarI4FromI8 = 348;
    VarI4FromUI8: simple::VarI4FromUI8 = 349;
    VarR4FromI8: simple::VarR4FromI8 = 360;
    VarR4FromUI8: simple::VarR4FromUI8 = 361;
    VarR8FromI8: simple::VarR8FromI8 = 362;
    VarR8FromUI8: simple::VarR8FromUI8 = 363;
    VarDateFromI8: simple::VarDateFromI8 = 364;
    VarDateFromUI8: simple::VarDateFromUI8 = 365;
    VarCyFromI8: simple::VarCyFromI8 = 366;
    VarCyFromUI8: simple::VarCyFromUI8 = 367;
    VarBoolFromI8: simple::VarBoolFromI8 = 370;
    VarBoolFromUI8: simple::VarBoolFromUI8 = 371;
    VarUI1FromI8: simple::VarUI1FromI8 = 372;
    VarUI1FromUI8: simple::VarUI1FromUI8 = 373;
    VarI1FromI8: simple::VarI1FromI8 = 376;
    VarI1FromUI8: simple::VarI1FromUI8 = 377;
    VarUI2FromI8: simple::VarUI2FromI8 = 378;
    VarUI2FromUI8: simple::VarUI2FromUI8 = 379;
    VarUI4FromI8: simple::VarUI4FromI8 = 425;
    VarUI4FromUI8: simple::VarUI4FromUI8 = 426;
    VarI8FromUI8: simple::VarI8FromUI8 = 427;
    VarUI8FromI8: simple::VarUI8FromI8 = 428;
    VarUI8FromUI1: simple::VarUI8FromUI1 = 429;
    VarUI8FromI2: simple::VarUI8FromI2 = 430;
    VarUI8FromR4: simple::VarUI8FromR4 = 431;
    VarUI8FromR8: simple::VarUI8FromR8 = 432;
    VarUI8FromCy: simple::VarUI8FromCy = 433;
    VarUI8FromDate: simple::VarUI8FromDate = 434;
    VarUI8FromDisp: simple::VarUI8FromDisp = 436;
    VarUI8FromBool: simple::VarUI8FromBool = 437;
    VarUI8FromI1: simple::VarUI8FromI1 = 438;
    VarUI8FromUI2: simple::VarUI8FromUI2 = 439;
    VarUI8FromUI4: simple::VarUI8FromUI4 = 440;
    VarCyAbs: simple::VarCyAbs = 306;
    VarCyNeg: simple::VarCyNeg = 309;
    VarCyFix: simple::VarCyFix = 307;
    VarCyInt: simple::VarCyInt = 308;
    VarCyMulI4: simple::VarCyMulI4 = 304;
    VarCyMulI8: simple::VarCyMulI8 = 329;
    VarCyRound: simple::VarCyRound = 310;
    VarCyCmp: simple::VarCyCmp = 311;
    VarCyCmpR8: simple::VarCyCmpR8 = 312;
    VarDecCmpR8: simple::VarDecCmpR8 = 298;
    VarR4CmpR8: simple::VarR4CmpR8 = 316;
    VarR8Pow: simple::VarR8Pow = 315;
    VarR8Round: simple::VarR8Round = 317;
    VarFormat: format::VarFormat = 87;
    VarFormatDateTime: format::VarFormatDateTime = 97;
    VarFormatNumber: format::VarFormatNumber = 107;
    VarFormatPercent: format::VarFormatPercent = 117;
    VarFormatCurrency: format::VarFormatCurrency = 127;
    VarMonthName: format::VarMonthName = 129;
    VarWeekdayName: format::VarWeekdayName = 128;
    BstrFromVector: array::BstrFromVector = 414;
    VectorFromBstr: array::VectorFromBstr = 413;
    SafeArrayAddRef: array::SafeArrayAddRef = 353;
    SafeArrayReleaseData: array::SafeArrayReleaseData = 354;
    SafeArrayReleaseDescriptor: array::SafeArrayReleaseDescriptor = 355;
    SafeArraySetIID: array::SafeArraySetIID = 57;
    DllCanUnloadNow: absent::DllCanUnloadNow = 301;
    DllGetClassObject: absent::DllGetClassObject = 302;
    DllRegisterServer: absent::DllRegisterServer = 320;
    GetVarConversionLocaleSetting: absent::GetVarConversionLocaleSetting = 326;
    SetVarConversionLocaleSetting: absent::SetVarConversionLocaleSetting = 325;
    OACleanup: absent::OACleanup = 500;
    OaEnablePerUserTLibRegistration: absent::OaEnablePerUserTLibRegistration = 444;
    SetOaNoCache: absent::SetOaNoCache = 327;
    OleIconToCursor: picture::OleIconToCursor = 415;
    OleLoadPictureEx: picture::OleLoadPictureEx = 401;
    OleLoadPictureFile: picture::OleLoadPictureFile = 422;
    OleLoadPictureFileEx: picture::OleLoadPictureFileEx = 402;
    OleLoadPicturePath: picture::OleLoadPicturePath = 424;
    OleSavePictureFile: picture::OleSavePictureFile = 423;
    VarDateFromUdateEx: dates::VarDateFromUdateEx = 319;
    DllUnregisterServer: absent::DllRegisterServer = 321;
    OACreateTypeLib2: types::CreateTypeLib2 = 352;
    SysAddRefString: SysAddRefString = 356;
    SysReleaseString: SysReleaseString = 357;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_oleaut32(_module: u64, reason: u32, _reserved: u64) -> i32 {
    const PROCESS_ATTACH: u32 = 1;
    const THREAD_DETACH: u32 = 3;
    match reason {
        PROCESS_ATTACH => {
            errors::start();
            language::start();
        }
        THREAD_DETACH => errors::finish_thread(),
        _ => {}
    }
    1
}

/// A COM text with those letters.
fn new_text(text: &[u16]) -> Result<*mut u16, i32> {
    // SAFETY: exactly what there is gets copied.
    let new = unsafe { SysAllocStringLen(text.as_ptr(), text.len() as u32) };
    match new.is_null() {
        true => Err(E_OUTOFMEMORY),
        false => Ok(new),
    }
}

/// The letters of an ordinary text, up to its null.
unsafe fn text<'a>(text: *const u16) -> &'a [u16] {
    match text.is_null() {
        true => &[],
        // SAFETY: the caller guarantees it.
        false => unsafe { core::slice::from_raw_parts(text, lstrlenW(text) as usize) },
    }
}

/// The year of a date written without one.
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
    // SAFETY: the pointer is valid during the call.
    unsafe { GetLocalTime(&mut now) };
    now.year as i64
}

/// Allocates a text of `size` bytes, followed by a null. If no source to copy from is given, it is
/// left unfilled.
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
    if !text.is_null() && !array::is_held(text.cast()) {
        unsafe { HeapFree(process_heap(), 0, text.cast::<u8>().sub(HEADER)) };
    }
}

/// A held text is not deleted until it stops being held.
extern "system" fn SysAddRefString(text: *const u16) -> i32 {
    if !text.is_null() {
        array::hold(text as u64);
    }
    S_OK
}

unsafe extern "system" fn SysReleaseString(text: *mut u16) {
    if array::let_go(text as u64) {
        // SAFETY: its deletion had already been requested, and nobody else holds it.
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
