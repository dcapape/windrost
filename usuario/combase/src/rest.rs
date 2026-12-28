//! What was left of `ole32`: security of calls, which here always come from the same user;
//! notifications to cancel; and long forms of others.

use crate::lazy::lazy;
use crate::object::{add_reference, method, release};
use crate::{E_INVALIDARG, S_OK};
use alloc::vec::Vec;
use core::ptr;

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
/// `RPC_E_CALL_COMPLETE`.
const NO_CALL: i32 = 0x8001_0117_u32 as i32;

macro_rules! answers {
    ($($answer:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            $answer
        }
    )*)* };
}

answers! {
    // There are no other machines, nor controls that install themselves, nor storages that fill up
    // while they are downloaded.
    E_NOTIMPL => {
        CoDecodeProxy CoGetInterceptorFromTypeInfo CoGetStandardMarshal CoGetStdMarshalEx
        CoGetSystemSecurityPermissions CoInstall CoQueryAuthenticationServices
        CoRegisterChannelHook CoRegisterDeviceCatalog CoRegisterMallocSpy CoRevokeDeviceCatalog
        CoRevokeMallocSpy CreateObjrefMoniker CreateStdProgressIndicator DcomChannelSetHResult
        OleConvertOLESTREAMToIStorage2 OleConvertOLESTREAMToIStorageEx
        OleConvertOLESTREAMToIStorageEx2 OleCreateEx OleCreateFromDataEx OleCreateFromFileEx
        OleCreateLinkFromDataEx OleCreateLinkToFileEx OleGetClipboardWithEnterpriseInfo
        StgGetIFillLockBytesOnFile StgGetIFillLockBytesOnILockBytes
        StgOpenAsyncDocfileOnIFillLockBytes
    }
    S_OK => {
        CoAllowUnmarshalerCLSID CoDisconnectContext CoFreeAllLibraries
        CoInvalidateRemoteMachineBindings
    }
    // No call waits for another program: there is nothing to cancel.
    NO_CALL => { CoGetCancelObject CoSetCancelObject CoTestCancel }
}

// --- Fechas ---

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DosDateTimeToFileTime(date: u16, time: u16, target: *mut u64) -> i32;
    fn FileTimeToDosDateTime(from: *const u64, date: *mut u16, time: *mut u16) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn GetCurrentThreadId() -> u32;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoDosDateTimeToFileTime(
    date: u16,
    time: u16,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it, here and in the others.
    unsafe { DosDateTimeToFileTime(date, time, target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoFileTimeToDosDateTime(
    from: *const u64,
    date: *mut u16,
    time: *mut u16,
) -> i32 {
    unsafe { FileTimeToDosDateTime(from, date, time) }
}

/// One for each thread, which does not change.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetCurrentLogicalThreadId(target: *mut [u32; 4]) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let own = [GetCurrentProcessId(), GetCurrentThreadId()];
        *target = [own[1], own[0], !own[1], !own[0]];
    }
    S_OK
}

// --- The security of calls ---

/// Within the same program, an object is used as is: its copy is itself.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCopyProxy(object: u64, target: *mut u64) -> i32 {
    if object == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        add_reference(object);
        *target = object;
    }
    S_OK
}

/// What is answered about an object that does not go over the network: it is not a proxy.
#[unsafe(no_mangle)]
pub extern "system" fn CoQueryProxyBlanket(_object: u64) -> i32 {
    E_NOINTERFACE
}

/// Who is calling is only known while another program is being served.
#[unsafe(no_mangle)]
pub extern "system" fn CoQueryClientBlanket() -> i32 {
    NO_CALL
}

/// The object that explains the call in progress. There is none to change.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoSwitchCallContext(_new: u64, old: *mut u64) -> i32 {
    if old.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *old = 0 };
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetPSClsid(_interface: *const u8, target: *mut [u8; 16]) -> i32 {
    const NOT_THERE: i32 = 0x8004_0155_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = [0; 16] };
    NOT_THERE
}

// --- An object that already opens its file ---

/// `MULTI_QI`.
#[repr(C)]
pub struct Asked {
    id: *const [u8; 16],
    object: u64,
    status: i32,
}

type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;

/// Creates one of that class, lets it load through the interface `loader` and gives the ones
/// requested.
unsafe fn loaded(
    class: *const [u8; 16],
    context: u32,
    loader: u32,
    load: impl FnOnce(u64) -> i32,
    asked: &mut [Asked],
) -> i32 {
    const PARTIAL: i32 = 0x0008_0012;
    let loader = {
        let mut id = [0u8; 16];
        id[..4].copy_from_slice(&loader.to_le_bytes());
        (id[8], id[15]) = (0xC0, 0x46);
        id
    };
    let mut object = 0;
    unsafe {
        let made = crate::create::CoCreateInstance(
            class.cast(),
            0,
            context,
            loader.as_ptr().cast(),
            &mut object,
        );
        if made < 0 {
            return made;
        }
        let status = load(object);
        if status < 0 {
            release(object);
            return status;
        }
        let mut done = 0;
        for one in &mut *asked {
            one.object = 0;
            let query = method::<Query>(object, 0);
            one.status = query(object, one.id.cast(), &mut one.object);
            done += (one.status >= 0) as usize;
        }
        release(object);
        match done {
            0 => E_NOINTERFACE,
            done if done < asked.len() => PARTIAL,
            _ => S_OK,
        }
    }
}

unsafe fn several<'a>(asked: *mut Asked, count: u32) -> &'a mut [Asked] {
    match count {
        0 => &mut [],
        count => unsafe { core::slice::from_raw_parts_mut(asked, count as usize) },
    }
}

/// Without a class, it is looked up by the file.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetInstanceFromFile(
    _server: u64,
    class: *const [u8; 16],
    _outer: u64,
    context: u32,
    mode: u32,
    path: *const u16,
    count: u32,
    asked: *mut Asked,
) -> i32 {
    type Load = unsafe extern "system" fn(u64, *const u16, u32) -> i32;
    /// `IPersistFile` and its `Load`.
    const PERSIST_FILE: u32 = 0x10B;
    const LOAD: usize = 5;
    if path.is_null() || asked.is_null() {
        return E_INVALIDARG;
    }
    let mut own = [0u8; 16];
    unsafe {
        let class = match class.is_null() {
            true => match crate::others::GetClassFile(path, (&raw mut own).cast()) {
                0.. => &raw const own,
                error => return error,
            },
            false => class,
        };
        let load = |object| method::<Load>(object, LOAD)(object, path, mode);
        loaded(class, context, PERSIST_FILE, load, several(asked, count))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetInstanceFromIStorage(
    _server: u64,
    class: *const [u8; 16],
    _outer: u64,
    context: u32,
    storage: u64,
    count: u32,
    asked: *mut Asked,
) -> i32 {
    type Load = unsafe extern "system" fn(u64, u64) -> i32;
    /// `IPersistStorage` and its `Load`.
    const PERSIST_STORAGE: u32 = 0x10A;
    const LOAD: usize = 6;
    if storage == 0 || asked.is_null() {
        return E_INVALIDARG;
    }
    let mut own = [0u8; 16];
    unsafe {
        let class = match class.is_null() {
            true => match crate::embed::ReadClassStg(storage, (&raw mut own).cast()) {
                0.. => &raw const own,
                error => return error,
            },
            false => class,
        };
        let load = |object| method::<Load>(object, LOAD)(object, storage);
        loaded(class, context, PERSIST_STORAGE, load, several(asked, count))
    }
}

// --- Classes that replace others ---

/// `CLSID\{…}\AutoConvertTo` in the registry.
fn convert_key(class: &[u8; 16]) -> Vec<u16> {
    let number = unsafe { crate::object::guid(class.as_ptr()) };
    let part = |shift: u32, digits: u32| number >> shift & ((1 << (digits * 4)) - 1);
    let text = alloc::format!(
        "CLSID\\{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}\\AutoConvertTo\0",
        part(96, 8),
        part(80, 4),
        part(64, 4),
        part(48, 4),
        part(0, 12)
    );
    text.encode_utf16().collect()
}

lazy! { c"advapi32.dll":
    fn RegDeleteTreeW(root: u64, path: *const u16) -> i32;
    fn RegGetValueW(root: u64, path: *const u16, name: *const u16, flags: u32, kind: u64, target: *mut u16, size: *mut u32) -> i32;
    fn RegSetKeyValueW(root: u64, path: *const u16, name: *const u16, kind: u32, data: *const u16, size: u32) -> i32;
}

const CLASSES: u64 = 0xFFFF_FFFF_8000_0000;
/// `REGDB_E_KEYMISSING`.
const KEY_MISSING: i32 = 0x8004_0152_u32 as i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleGetAutoConvert(
    old: *const [u8; 16],
    target: *mut [u8; 16],
) -> i32 {
    const TEXTS: u32 = 2;
    if old.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    let mut text = [0u16; 40];
    let mut size = size_of_val(&text) as u32;
    unsafe {
        *target = [0; 16];
        let path = convert_key(&*old);
        let (path, none) = (path.as_ptr(), ptr::null());
        let place = text.as_mut_ptr();
        if RegGetValueW(CLASSES, path, none, TEXTS, 0, place, &mut size) != 0 {
            return KEY_MISSING;
        }
        crate::class::CLSIDFromString(text.as_ptr(), target.cast())
    }
}

/// With a class of zeros, it stops being converted.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OleSetAutoConvert(old: *const [u8; 16], new: *const [u8; 16]) -> i32 {
    const TEXT: u32 = 1;
    /// `REGDB_E_WRITEREGDB`.
    const NOT_WRITTEN: i32 = 0x8004_0151_u32 as i32;
    if old.is_null() || new.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let path = convert_key(&*old);
        if *new == [0; 16] {
            RegDeleteTreeW(CLASSES, path.as_ptr());
            return S_OK;
        }
        // The same key holds the necessary text inside.
        let own = convert_key(&*new);
        let mut text = own[6..44].to_vec();
        text.push(0);
        let size = size_of_val(&text[..]) as u32;
        match RegSetKeyValueW(
            CLASSES,
            path.as_ptr(),
            ptr::null(),
            TEXT,
            text.as_ptr(),
            size,
        ) {
            0 => S_OK,
            _ => NOT_WRITTEN,
        }
    }
}

// --- Names of objects ---

/// The parts of a name, and those same parts added up again.
struct Parts(Vec<u64>);

impl Drop for Parts {
    fn drop(&mut self) {
        for &part in &self.0 {
            // SAFETY: they are its own.
            unsafe { release(part) };
        }
    }
}

impl Parts {
    /// One that is not composite is its only part.
    unsafe fn of(name: u64) -> Self {
        type Walk = unsafe extern "system" fn(u64, i32, *mut u64) -> i32;
        type Next = unsafe extern "system" fn(u64, u32, *mut u64, *mut u32) -> i32;
        const WALK: usize = 12;
        const NEXT: usize = 3;
        let (mut all, mut list) = (Self(Vec::new()), 0);
        // SAFETY: the caller guarantees it.
        unsafe {
            if method::<Walk>(name, WALK)(name, 1, &mut list) < 0 || list == 0 {
                add_reference(name);
                all.0.push(name);
                return all;
            }
            loop {
                let (mut part, mut done) = (0, 0);
                method::<Next>(list, NEXT)(list, 1, &mut part, &mut done);
                if done == 0 {
                    break;
                }
                all.0.push(part);
            }
            release(list);
        }
        all
    }

    /// How many from the beginning are equal.
    unsafe fn shared(&self, other: &Self) -> usize {
        type IsEqual = unsafe extern "system" fn(u64, u64) -> i32;
        const IS_EQUAL: usize = 13;
        // SAFETY: igual.
        let same = |pair: &(&u64, &u64)| unsafe {
            method::<IsEqual>(*pair.0, IS_EQUAL)(*pair.0, *pair.1) == S_OK
        };
        self.0.iter().zip(&other.0).take_while(same).count()
    }
}

/// Adds them up one by one.
unsafe fn joined(parts: &[u64]) -> Result<u64, i32> {
    let mut whole = 0;
    for &part in parts {
        let mut new = 0;
        // SAFETY: the caller guarantees it. The first one is just copied.
        unsafe {
            if whole == 0 {
                add_reference(part);
                whole = part;
                continue;
            }
            let status = crate::composite::CreateGenericComposite(whole, part, &mut new);
            release(whole);
            if status < 0 {
                return Err(status);
            }
        }
        whole = new;
    }
    Ok(whole)
}

unsafe fn give(target: *mut u64, made: Result<u64, i32>, status: i32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = *made.as_ref().unwrap_or(&0) };
    made.err().unwrap_or(status)
}

/// What they have in common at the beginning. Says whether it is one of the two whole.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MonikerCommonPrefixWith(
    this: u64,
    other: u64,
    target: *mut u64,
) -> i32 {
    const NO_PREFIX: i32 = 0x8004_01EE_u32 as i32;
    const IS_THIS: i32 = 0x0004_01E4;
    const IS_OTHER: i32 = 0x0004_01E5;
    const IS_BOTH: i32 = 0x0004_01E6;
    if this == 0 || other == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let (this, other) = (Parts::of(this), Parts::of(other));
        let shared = this.shared(&other);
        let status = match (shared == this.0.len(), shared == other.0.len()) {
            _ if shared == 0 => return NO_PREFIX,
            (true, true) => IS_BOTH,
            (true, false) => IS_THIS,
            (false, true) => IS_OTHER,
            (false, false) => S_OK,
        };
        give(target, joined(&this.0[..shared]), status)
    }
}

/// What has to be added to the first to get to the second: undo what they do not share and go on
/// along the other.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MonikerRelativePathTo(
    from: u64,
    to: u64,
    target: *mut u64,
    _reserved: i32,
) -> i32 {
    type Invert = unsafe extern "system" fn(u64, *mut u64) -> i32;
    const INVERT: usize = 17;
    const IS_OTHER: i32 = 0x0004_01E5;
    if from == 0 || to == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let (start, end) = (Parts::of(from), Parts::of(to));
        let shared = start.shared(&end);
        if shared == 0 {
            add_reference(to);
            *target = to;
            return IS_OTHER;
        }
        let mut way = Parts(Vec::new());
        for &part in start.0[shared..].iter().rev() {
            let mut back = 0;
            let status = method::<Invert>(part, INVERT)(part, &mut back);
            if status < 0 {
                return status;
            }
            way.0.push(back);
        }
        for &part in &end.0[shared..] {
            add_reference(part);
            way.0.push(part);
        }
        give(target, joined(&way.0), S_OK)
    }
}
