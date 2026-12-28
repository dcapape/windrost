//! Reading and setting properties one at a time (`PSPropertyBag_*`, `PSGetPropertyValue`), and
//! several stores seen as one.

use crate::conversions::{VariantToPropVariant, class, read_class};
use crate::keys::{key_of, key_text, read_key};
use crate::object::{Object, Table, add_reference, guid, method, query, release};
use crate::properties::*;
use crate::variant::{VariantChangeType, VariantClear, VariantCopy, kind, kind_of};
use crate::{E_INVALIDARG, S_FALSE, S_OK, TYPE_MISMATCH, new_text, text};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const ACCESS_DENIED: i32 = 0x8003_0005_u32 as i32;

macro_rules! answers {
    ($($answer:expr => { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            $answer
        }
    )*)* };
}

answers! {
    // Files have nobody to read their properties, and there are no Windows Runtime values.
    E_NOTIMPL => {
        PSCreateAdapterFromPropertyStore PSCreateDelayedMultiplexPropertyStore
        PSCreatePropertyChangeArray PSCreatePropertyStoreFromPropertySetStorage
        PSCreateSimplePropertyChange PSGetPropertySystem PropVariantToWinRTPropertyValue
        WinRTPropertyValueToPropVariant PSGetItemPropertyHandler
        PSGetItemPropertyHandlerWithCreateObject PSGetNamedPropertyFromPropertyStorage
        PSGetPropertyFromPropertyStorage
    }
    ELEMENT_NOT_FOUND => {
        PSEnumeratePropertyDescriptions PSGetPropertyDescriptionByName PSGetImageReferenceForValue
        PSLookupPropertyHandlerCLSID
    }
    // Property descriptions from other programs are not stored.
    ACCESS_DENIED => { PSRegisterPropertySchema PSUnregisterPropertySchema }
    S_OK => { PSRefreshPropertySchema }
}

// --- `IPropertyBag` ---

const READ: usize = 3;
const WRITE: usize = 4;

/// An own value, which is released by itself.
struct Own(Whole);

impl Drop for Own {
    fn drop(&mut self) {
        // SAFETY: it is from here.
        unsafe { VariantClear((&raw mut self.0).cast()) };
    }
}

impl Own {
    fn pointer(&self) -> *const u8 {
        (&raw const self.0).cast()
    }
}

/// Asks for it in a type, and if the program gives it in another, converts it.
unsafe fn read(bag: u64, name: *const u16, wanted: u16) -> Result<Own> {
    type Read = unsafe extern "system" fn(u64, *const u16, *mut u8, u64) -> i32;
    let mut value = Own(whole(wanted, 0, 0));
    // SAFETY: the caller guarantees it.
    unsafe {
        let place = (&raw mut value.0).cast();
        match method::<Read>(bag, READ)(bag, name, place, 0) {
            0.. if value.0[0] as u16 == wanted || wanted == kind::EMPTY => Ok(value),
            0.. => change(value.pointer(), wanted, 0).map(Own),
            error => Err(error),
        }
    }
}

unsafe fn write(bag: u64, name: *const u16, value: Result<Own>) -> i32 {
    type Write = unsafe extern "system" fn(u64, *const u16, *const u8) -> i32;
    match value {
        // SAFETY: the caller guarantees it.
        Ok(value) => unsafe { method::<Write>(bag, WRITE)(bag, name, value.pointer()) },
        Err(error) => error,
    }
}

fn own_text_value(text: &[u16]) -> Result<Own> {
    new_text(text).map(|text| Own(whole(kind::BSTR, text as u64, 0)))
}

macro_rules! simple {
    ($($read:ident $write:ident: $type:ty = $kind:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $read(bag: u64, name: *const u16, target: *mut $type) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let value = read(bag, name, $kind);
                if let Ok(value) = &value {
                    *target = value.0[1] as $type;
                }
                status(value.map(drop))
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $write(bag: u64, name: *const u16, value: $type) -> i32 {
            // SAFETY: igual.
            unsafe { write(bag, name, Ok(Own(whole($kind, value as u64, 0)))) }
        }
    )* };
}

simple! {
    PSPropertyBag_ReadInt PSPropertyBag_WriteInt: i32 = kind::I4;
    PSPropertyBag_ReadLONG PSPropertyBag_WriteLONG: i32 = kind::I4;
    PSPropertyBag_ReadDWORD PSPropertyBag_WriteDWORD: u32 = kind::UI4;
    PSPropertyBag_ReadSHORT PSPropertyBag_WriteSHORT: i16 = kind::I2;
    PSPropertyBag_ReadULONGLONG PSPropertyBag_WriteULONGLONG: u64 = kind::UI8;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_ReadBOOL(
    bag: u64,
    name: *const u16,
    target: *mut i32,
) -> i32 {
    // SAFETY: the same, here and in the others.
    unsafe {
        let value = read(bag, name, kind::BOOL);
        if let Ok(value) = &value {
            *target = (value.0[1] as u16 != 0) as i32;
        }
        status(value.map(drop))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_WriteBOOL(
    bag: u64,
    name: *const u16,
    value: i32,
) -> i32 {
    let flag = if value != 0 { 0xFFFF } else { 0 };
    unsafe { write(bag, name, Ok(Own(whole(kind::BOOL, flag, 0)))) }
}

// The texts.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_ReadBSTR(
    bag: u64,
    name: *const u16,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        match read(bag, name, kind::BSTR) {
            Ok(value) => {
                *target = value.0[1];
                // It now belongs to whoever asked for it.
                core::mem::forget(value);
                S_OK
            }
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_WriteBSTR(
    bag: u64,
    name: *const u16,
    value: *const u16,
) -> i32 {
    unsafe { write(bag, name, own_text_value(crate::variant::text(value))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_WriteStr(
    bag: u64,
    name: *const u16,
    value: *const u16,
) -> i32 {
    unsafe { write(bag, name, own_text_value(text(value))) }
}

unsafe fn read_text(bag: u64, name: *const u16) -> Result<Vec<u16>> {
    unsafe {
        let value = read(bag, name, kind::BSTR)?;
        Ok(crate::variant::text(value.0[1] as *const u16).to_vec())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_ReadStr(
    bag: u64,
    name: *const u16,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe {
        match read_text(bag, name) {
            Ok(text) if text.len() >= size.max(0) as usize => TOO_SHORT,
            Ok(text) => {
                target.copy_from_nonoverlapping(text.as_ptr(), text.len());
                target.add(text.len()).write(0);
                S_OK
            }
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_ReadStrAlloc(
    bag: u64,
    name: *const u16,
    target: *mut *mut u8,
) -> i32 {
    unsafe {
        let text = read_text(bag, name).and_then(|text| wide_block(&text));
        *target = text.unwrap_or(ptr::null_mut());
        status(text.map(drop))
    }
}

/// Keys and identifiers go in written form.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_ReadGUID(
    bag: u64,
    name: *const u16,
    target: *mut [u8; 16],
) -> i32 {
    unsafe {
        let found = read(bag, name, kind::EMPTY).and_then(|value| class(value.pointer()));
        if let Ok(found) = found {
            *target = found;
        }
        status(found.map(drop))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_WriteGUID(
    bag: u64,
    name: *const u16,
    value: *const [u8; 16],
) -> i32 {
    unsafe { write(bag, name, own_text_value(&class_text(&*value))) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_ReadPropertyKey(
    bag: u64,
    name: *const u16,
    target: *mut Key,
) -> i32 {
    unsafe {
        let found = read_text(bag, name).and_then(|text| read_key(&text).ok_or(E_INVALIDARG));
        if let Ok(found) = found {
            target.write_unaligned(found);
        }
        status(found.map(drop))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_WritePropertyKey(
    bag: u64,
    name: *const u16,
    value: *const Key,
) -> i32 {
    unsafe { write(bag, name, own_text_value(&key_text(value.read_unaligned()))) }
}

/// Points and rectangles go in several, with the letter after the name.
macro_rules! several {
    ($($read:ident $write:ident: [$type:ty; $count:expr] = $ends:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $read(
            bag: u64,
            name: *const u16,
            target: *mut [$type; $count],
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe {
                let mut found = [0; $count];
                for (end, place) in $ends.iter().zip(&mut found) {
                    let name = ended(name, end);
                    match read(bag, name.as_ptr(), kind::I4) {
                        Ok(value) => *place = value.0[1] as $type,
                        Err(error) => return error,
                    }
                }
                *target = found;
            }
            S_OK
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $write(
            bag: u64,
            name: *const u16,
            value: *const [$type; $count],
        ) -> i32 {
            // SAFETY: igual.
            unsafe {
                for (end, &part) in $ends.iter().zip(&*value) {
                    let name = ended(name, end);
                    let part = whole(kind::I4, part as u32 as u64, 0);
                    let status = write(bag, name.as_ptr(), Ok(Own(part)));
                    if status < 0 {
                        return status;
                    }
                }
            }
            S_OK
        }
    )* };
}

unsafe fn ended(name: *const u16, end: &str) -> Vec<u16> {
    // SAFETY: the caller guarantees it.
    let name = unsafe { text(name) }.iter().copied();
    name.chain(end.encode_utf16()).chain([0]).collect()
}

several! {
    PSPropertyBag_ReadPOINTL PSPropertyBag_WritePOINTL: [i32; 2] = [".x", ".y"];
    PSPropertyBag_ReadPOINTS PSPropertyBag_WritePOINTS: [i16; 2] = [".x", ".y"];
    PSPropertyBag_ReadRECTL PSPropertyBag_WriteRECTL: [i32; 4] =
        [".left", ".top", ".right", ".bottom"];
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_ReadType(
    bag: u64,
    name: *const u16,
    target: *mut u8,
    wanted: u16,
) -> i32 {
    unsafe {
        let value = read(bag, name, wanted).map(|value| {
            let inside = value.0;
            core::mem::forget(value);
            inside
        });
        put(target, value)
    }
}

/// An object, by one of its interfaces.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_ReadUnknown(
    bag: u64,
    name: *const u16,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    unsafe {
        *target = 0;
        match read(bag, name, kind::UNKNOWN) {
            Ok(value) if value.0[1] == 0 => TYPE_MISMATCH,
            Ok(value) => {
                let object = value.0[1];
                method::<Query>(object, 0)(object, id, target)
            }
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_WriteUnknown(
    bag: u64,
    name: *const u16,
    object: u64,
) -> i32 {
    unsafe {
        if object != 0 {
            add_reference(object);
        }
        write(bag, name, Ok(Own(whole(kind::UNKNOWN, object, 0))))
    }
}

const STREAM: [u8; 16] = [0x0C, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_ReadStream(
    bag: u64,
    name: *const u16,
    target: *mut u64,
) -> i32 {
    unsafe { PSPropertyBag_ReadUnknown(bag, name, STREAM.as_ptr(), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_WriteStream(
    bag: u64,
    name: *const u16,
    stream: u64,
) -> i32 {
    unsafe { PSPropertyBag_WriteUnknown(bag, name, stream) }
}

/// It is removed by leaving it with nothing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSPropertyBag_Delete(bag: u64, name: *const u16) -> i32 {
    unsafe { write(bag, name, Ok(Own([0; 3]))) }
}

// --- Escritos ---

crate::lazy::lazy! { c"ole32.dll":
    fn PropVariantClear(value: *mut u8) -> i32;
    fn StgConvertPropertyToVariant(from: *const u8, page: u16, target: *mut u8, memory: u64) -> u8;
    fn StgPropertyLengthAsVariant(from: *const u8, size: u32, page: u16, reserved: u8) -> u32;
    fn StgConvertVariantToProperty(value: *const u8, page: u16, target: *mut u8, size: *mut u32, number: u32, reserved: u8, indirect: u64) -> *mut u8;
}

const UNICODE: u16 = 1200;

/// A block with the value written out, to send it or save it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgSerializePropVariant(
    value: *const u8,
    target: *mut *mut u8,
    size: *mut u32,
) -> i32 {
    unsafe {
        let mut needed = 0;
        (*target, *size) = (ptr::null_mut(), 0);
        StgConvertVariantToProperty(value, UNICODE, ptr::null_mut(), &mut needed, 0, 0, 0);
        if needed == 0 {
            return E_INVALIDARG;
        }
        match block(&alloc::vec![0; needed as usize]) {
            Ok(place) => {
                StgConvertVariantToProperty(value, UNICODE, place, &mut needed, 0, 0, 0);
                (*target, *size) = (place, needed);
                S_OK
            }
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn StgDeserializePropVariant(
    from: *const u8,
    size: u32,
    target: *mut u8,
) -> i32 {
    if from.is_null() || size < 4 {
        return E_INVALIDARG;
    }
    unsafe {
        // First, that it does not claim to be longer than what there is.
        if StgPropertyLengthAsVariant(from, size, UNICODE, 0) == 0 {
            target.cast::<Whole>().write([0; 3]);
            return E_INVALIDARG;
        }
        StgConvertPropertyToVariant(from, UNICODE, target, 0);
    }
    S_OK
}

// --- The bag of a `PSCreateMemoryPropertyStore` store ---

pub const BAG: u128 = 0x55272A00_42CB_11CE_8135_00AA004BB851;

/// A value that does not belong to any property, by its name.
pub struct Named {
    name: Vec<u16>,
    value: Own,
}

/// Another face of the same store, which it holds.
struct Side(u64);

impl Drop for Side {
    fn drop(&mut self) {
        // SAFETY: its reference was counted when making it.
        unsafe { release(self.0) };
    }
}

type Bag = Object<Side>;

static BAG_TABLE: Table<5> = Table([
    bag_query as *const (),
    Bag::add_reference as *const (),
    Bag::release as *const (),
    bag_read as *const (),
    bag_write as *const (),
]);

/// The bag of a store, which becomes property of whoever asks for it.
pub unsafe fn bag_of(store: u64) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe { add_reference(store) };
    Bag::create(&BAG_TABLE, Side(store))
}

/// What is not the bag is answered by the store, which is the one that says which object it is.
unsafe extern "system" fn bag_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it, here and in the others.
    unsafe {
        match guid(id) {
            BAG => query(this, id, target, &[BAG]),
            _ => store_query(Bag::at(this).data.0, id, target),
        }
    }
}

/// Gives it in the type `target` says, or in whatever type it has if it says none.
unsafe extern "system" fn bag_read(this: u64, name: *const u16, target: *mut u8, _: u64) -> i32 {
    if name.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let (store, name) = (Bag::at(this).data.0, text(name));
        let wanted = kind_of(target);
        let mut found = Own([0; 3]);
        let place = (&raw mut found.0).cast();
        let status = match key_of(&String::from_utf16_lossy(name)) {
            Some(key) => {
                let mut value = [0; 3];
                let status = store_get(store, &key, (&raw mut value).cast());
                if status < 0 {
                    return status;
                }
                let status = PropVariantToVariant((&raw const value).cast(), place);
                PropVariantClear((&raw mut value).cast());
                status
            }
            None => {
                let named = Store::at(store).data.named.lock();
                match named.iter().find(|one| one.name == name) {
                    Some(one) => VariantCopy(place, one.value.pointer()),
                    None => S_OK,
                }
            }
        };
        if status < 0 {
            return status;
        }
        match found.0[0] as u16 {
            // It is not there.
            kind::EMPTY => E_INVALIDARG,
            own if own == wanted || wanted == kind::EMPTY => {
                target.cast::<Whole>().write(found.0);
                // It now belongs to whoever asked for it.
                core::mem::forget(found);
                S_OK
            }
            _ => VariantChangeType(target, found.pointer(), 0, wanted),
        }
    }
}

unsafe extern "system" fn bag_write(this: u64, name: *const u16, value: *const u8) -> i32 {
    if name.is_null() || value.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let (store, name) = (Bag::at(this).data.0, text(name));
        if let Some(key) = key_of(&String::from_utf16_lossy(name)) {
            let mut new = [0; 3];
            let place = (&raw mut new).cast();
            return match VariantToPropVariant(value, place) {
                0.. => {
                    let status = store_set(store, &key, place);
                    PropVariantClear(place);
                    status
                }
                error => error,
            };
        }
        let mut copy = Own([0; 3]);
        let status = VariantCopy((&raw mut copy.0).cast(), value);
        if status < 0 {
            return status;
        }
        let new = Named {
            name: name.to_vec(),
            value: copy,
        };
        // Releasing the previous one can call the program: it is done without the lock.
        let mut named = Store::at(store).data.named.lock();
        let old = match named.iter_mut().find(|one| one.name == new.name) {
            Some(old) => Some(core::mem::replace(old, new)),
            None => {
                named.push(new);
                None
            }
        };
        drop(named);
        drop(old);
    }
    S_OK
}

// --- `IPropertyStore` ---

type Count = unsafe extern "system" fn(u64, *mut u32) -> i32;
type GetAt = unsafe extern "system" fn(u64, u32, *mut Key) -> i32;
type Get = unsafe extern "system" fn(u64, *const Key, *mut u8) -> i32;
const COUNT: usize = 3;
const AT: usize = 4;
const GET: usize = 5;
const SET: usize = 6;

/// The key of an `IPropertyDescription`.
unsafe fn described(description: u64) -> Result<Key> {
    type GetKey = unsafe extern "system" fn(u64, *mut Key) -> i32;
    const KEY: usize = 3;
    let mut key = Key::new([0; 16], 0);
    // SAFETY: the caller guarantees it.
    match unsafe { method::<GetKey>(description, KEY)(description, &mut key) } {
        0.. => Ok(key),
        error => Err(error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSGetPropertyValue(
    store: u64,
    description: u64,
    target: *mut u8,
) -> i32 {
    unsafe {
        match described(description) {
            Ok(key) => method::<Get>(store, GET)(store, &key, target),
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSSetPropertyValue(
    store: u64,
    description: u64,
    value: *const u8,
) -> i32 {
    type Set = unsafe extern "system" fn(u64, *const Key, *const u8) -> i32;
    unsafe {
        match described(description) {
            Ok(key) => method::<Set>(store, SET)(store, &key, value),
            Err(error) => error,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSFormatPropertyValue(
    store: u64,
    description: u64,
    _flags: u32,
    target: *mut *mut u8,
) -> i32 {
    let mut value = Own([0; 3]);
    unsafe {
        *target = ptr::null_mut();
        let status = PSGetPropertyValue(store, description, (&raw mut value.0).cast());
        match status {
            0.. => PropVariantToStringAlloc(value.pointer(), target),
            error => error,
        }
    }
}

/// Several stores. For each property the first one that has it counts; there is no writing.
struct Several(Vec<u64>);

impl Drop for Several {
    fn drop(&mut self) {
        for &store in &self.0 {
            // SAFETY: their references were counted when making it.
            unsafe { release(store) };
        }
    }
}

type Joined = Object<Several>;

static JOINED_TABLE: Table<8> = Table([
    joined_query as *const (),
    Joined::add_reference as *const (),
    Joined::release as *const (),
    joined_count as *const (),
    joined_at as *const (),
    joined_get as *const (),
    joined_set as *const (),
    joined_commit as *const (),
]);

impl Several {
    /// The keys of all of them, without repeats.
    unsafe fn keys(&self) -> Vec<Key> {
        let mut all: Vec<Key> = Vec::new();
        for &store in &self.0 {
            let mut count = 0;
            // SAFETY: they are stores: it was checked when making it.
            unsafe { method::<Count>(store, COUNT)(store, &mut count) };
            for at in 0..count {
                let mut key = Key::new([0; 16], 0);
                // SAFETY: igual.
                let status = unsafe { method::<GetAt>(store, AT)(store, at, &mut key) };
                if status >= 0 && !all.contains(&key) {
                    all.push(key);
                }
            }
        }
        all
    }
}

unsafe extern "system" fn joined_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[STORE]) }
}

unsafe extern "system" fn joined_count(this: u64, target: *mut u32) -> i32 {
    unsafe { *target = Joined::at(this).data.keys().len() as u32 };
    S_OK
}

unsafe extern "system" fn joined_at(this: u64, at: u32, target: *mut Key) -> i32 {
    unsafe {
        match Joined::at(this).data.keys().get(at as usize) {
            Some(&key) => {
                target.write_unaligned(key);
                S_OK
            }
            None => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn joined_get(this: u64, key: *const Key, target: *mut u8) -> i32 {
    unsafe {
        target.cast::<Whole>().write([0; 3]);
        for &store in &Joined::at(this).data.0 {
            let status = method::<Get>(store, GET)(store, key, target);
            if status >= 0 && crate::variant::kind_of(target) != kind::EMPTY {
                return status;
            }
        }
    }
    S_FALSE
}

extern "system" fn joined_set(_: u64, _: *const Key, _: *const u8) -> i32 {
    ACCESS_DENIED
}

extern "system" fn joined_commit(_: u64) -> i32 {
    ACCESS_DENIED
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PSCreateMultiplexPropertyStore(
    stores: *const u64,
    count: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    let wanted: Vec<u16> = "{886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99}"
        .encode_utf16()
        .collect();
    let store_id = read_class(&wanted).unwrap_or_default();
    unsafe {
        *target = 0;
        let mut all = Several(Vec::new());
        for at in 0..count as usize {
            let (object, mut store) = (stores.add(at).read(), 0);
            if object == 0 {
                continue;
            }
            let status = method::<Query>(object, 0)(object, store_id.as_ptr(), &mut store);
            if status < 0 {
                return status;
            }
            all.0.push(store);
        }
        let new = Joined::create(&JOINED_TABLE, all);
        let status = joined_query(new, id, target);
        release(new);
        status
    }
}
