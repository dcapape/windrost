//! `IMFAttributes`: a list of values with a GUID each. Almost everything in Media Foundation is one,
//! so the list is apart and each object passes its functions on to it.

use crate::common::*;
use windows::Win32::System::Com::IStream;

#[derive(Clone)]
pub enum Value {
    U32(u32),
    U64(u64),
    F64(f64),
    Guid(GUID),
    Text(Vec<u16>),
    Blob(Vec<u8>),
    Unknown(Option<IUnknown>),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::U32(a), Self::U32(b)) => a == b,
            (Self::U64(a), Self::U64(b)) => a == b,
            (Self::F64(a), Self::F64(b)) => a == b,
            (Self::Guid(a), Self::Guid(b)) => a == b,
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::Blob(a), Self::Blob(b)) => a == b,
            (Self::Unknown(a), Self::Unknown(b)) => a == b,
            _ => false,
        }
    }
}

impl Value {
    fn kind(&self) -> MF_ATTRIBUTE_TYPE {
        match self {
            Self::U32(_) => MF_ATTRIBUTE_UINT32,
            Self::U64(_) => MF_ATTRIBUTE_UINT64,
            Self::F64(_) => MF_ATTRIBUTE_DOUBLE,
            Self::Guid(_) => MF_ATTRIBUTE_GUID,
            Self::Text(_) => MF_ATTRIBUTE_STRING,
            Self::Blob(_) => MF_ATTRIBUTE_BLOB,
            Self::Unknown(_) => MF_ATTRIBUTE_IUNKNOWN,
        }
    }

    pub fn to_variant(&self) -> Result<Variant> {
        Ok(match self {
            Self::U32(value) => Variant::new(Variant::UI4, *value as u64),
            Self::U64(value) => Variant::new(Variant::UI8, *value),
            Self::F64(value) => Variant::new(Variant::R8, value.to_bits()),
            Self::Guid(value) => Variant::new(Variant::CLSID, allocate(&[*value])? as u64),
            Self::Text(value) => {
                let text: Vec<u16> = value.iter().copied().chain([0]).collect();
                Variant::new(Variant::LPWSTR, allocate(&text)? as u64)
            }
            Self::Blob(value) => Variant {
                data: [value.len() as u64, allocate(value)? as u64],
                ..Variant::new(Variant::VECTOR_UI1, 0)
            },
            Self::Unknown(value) => {
                let object = value.clone().map_or(0, |object| object.into_raw() as u64);
                Variant::new(Variant::UNKNOWN, object)
            }
        })
    }

    unsafe fn from_variant(variant: Variant) -> Result<Self> {
        let data = variant.data[0];
        // SAFETY: the caller guarantees that what it says is there is there.
        unsafe {
            Ok(match variant.kind {
                Variant::UI4 => Self::U32(data as u32),
                Variant::UI8 => Self::U64(data),
                Variant::R8 => Self::F64(f64::from_bits(data)),
                Variant::CLSID => Self::Guid(*(data as *const GUID)),
                Variant::LPWSTR => Self::Text(PCWSTR(data as *const u16).as_wide().to_vec()),
                Variant::VECTOR_UI1 => {
                    let bytes = variant.data[1] as *const u8;
                    Self::Blob(slice(bytes, data as u32 as usize).to_vec())
                }
                Variant::UNKNOWN => {
                    let object = data as *mut c_void;
                    Self::Unknown(IUnknown::from_raw_borrowed(&object).cloned())
                }
                _ => return fail(MF_E_INVALIDTYPE),
            })
        }
    }
}

#[derive(Default)]
pub struct Store(Mutex<Vec<(GUID, Value)>>);

/// Each kind has a function for reading it.
macro_rules! readers {
    ($($name:ident $kind:ident $type:ty;)*) => { $(
        pub fn $name(&self, key: &GUID) -> Result<$type> {
            match self.get(key)? {
                Value::$kind(value) => Ok(value),
                _ => fail(MF_E_INVALIDTYPE),
            }
        }
    )* };
}

impl Store {
    pub fn get(&self, key: &GUID) -> Result<Value> {
        let items = lock(&self.0);
        let found = items.iter().find(|item| item.0 == *key);
        found.map_or(fail(MF_E_ATTRIBUTENOTFOUND), |item| Ok(item.1.clone()))
    }

    readers! {
        u32 U32 u32;
        u64 U64 u64;
        f64 F64 f64;
        guid Guid GUID;
        text Text Vec<u16>;
        blob Blob Vec<u8>;
    }

    pub fn set(&self, key: GUID, value: Value) {
        let mut items = lock(&self.0);
        let old = match items.iter_mut().find(|item| item.0 == key) {
            Some(item) => Some(std::mem::replace(&mut item.1, value)),
            None => {
                items.push((key, value));
                None
            }
        };
        // Releasing an object may call the program.
        drop(items);
        drop(old);
    }

    pub fn remove(&self, key: &GUID) {
        let mut items = lock(&self.0);
        let old = items.iter().position(|item| item.0 == *key);
        let old = old.map(|index| items.remove(index));
        drop(items);
        drop(old);
    }

    pub fn clear(&self) {
        let old = std::mem::take(&mut *lock(&self.0));
        drop(old);
    }

    pub fn list(&self) -> Vec<(GUID, Value)> {
        lock(&self.0).clone()
    }

    pub fn count(&self) -> u32 {
        lock(&self.0).len() as u32
    }

    pub fn copy(&self) -> Self {
        Self(Mutex::new(self.list()))
    }

    pub fn copy_to(&self, target: &IMFAttributes) -> Result<()> {
        // SAFETY: calls to an object of the program.
        unsafe {
            target.DeleteAllItems()?;
            for (key, value) in self.list() {
                set_in(target, &key, &value)?;
            }
        }
        Ok(())
    }

    pub fn compare(&self, other: &IMFAttributes, how: MF_ATTRIBUTES_MATCH_TYPE) -> Result<bool> {
        let (own, theirs) = (self.list(), all(other)?);
        let within = |a: &[(GUID, Value)], b: &[(GUID, Value)]| a.iter().all(|x| b.contains(x));
        Ok(match how {
            MF_ATTRIBUTES_MATCH_OUR_ITEMS => within(&own, &theirs),
            MF_ATTRIBUTES_MATCH_THEIR_ITEMS => within(&theirs, &own),
            MF_ATTRIBUTES_MATCH_ALL_ITEMS => own.len() == theirs.len() && within(&own, &theirs),
            MF_ATTRIBUTES_MATCH_INTERSECTION => own.iter().all(|(key, value)| {
                let same = theirs.iter().find(|item| item.0 == *key);
                same.is_none_or(|item| item.1 == *value)
            }),
            _ if own.len() <= theirs.len() => within(&own, &theirs),
            _ => within(&theirs, &own),
        })
    }
}

/// Everything there is in a list that may not be ours.
pub fn all(from: &IMFAttributes) -> Result<Vec<(GUID, Value)>> {
    // SAFETY: calls to an object of the program.
    unsafe {
        (0..from.GetCount()?)
            .map(|index| {
                let (mut key, mut value) = (GUID::zeroed(), PROPVARIANT::default());
                from.GetItemByIndex(index, &mut key, Some(&mut value))?;
                Ok((key, Value::from_variant(Variant::read(&value))?))
            })
            .collect()
    }
}

pub fn set_in(target: &IMFAttributes, key: &GUID, value: &Value) -> Result<()> {
    // SAFETY: the same.
    unsafe {
        match value {
            Value::U32(value) => target.SetUINT32(key, *value),
            Value::U64(value) => target.SetUINT64(key, *value),
            Value::F64(value) => target.SetDouble(key, *value),
            Value::Guid(value) => target.SetGUID(key, value),
            Value::Blob(value) => target.SetBlob(key, value),
            Value::Unknown(value) => target.SetUnknown(key, value.as_ref()),
            Value::Text(value) => {
                let text: Vec<u16> = value.iter().copied().chain([0]).collect();
                target.SetString(key, PCWSTR(text.as_ptr()))
            }
        }
    }
}

/// The functions as the interface has them, with their pointers.
impl Store {
    pub unsafe fn raw_item(&self, key: *const GUID, target: *mut PROPVARIANT) -> Result<()> {
        // SAFETY: the caller guarantees the pointers, here and in the others.
        unsafe {
            let value = self.get(&*key)?;
            if !target.is_null() {
                value.to_variant()?.write(target);
            }
        }
        Ok(())
    }

    pub unsafe fn raw_kind(&self, key: *const GUID) -> Result<MF_ATTRIBUTE_TYPE> {
        Ok(unsafe { self.get(&*key)?.kind() })
    }

    pub unsafe fn raw_same(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<BOOL> {
        unsafe {
            let other = Value::from_variant(Variant::read(value));
            Ok(matches!((self.get(&*key), other), (Ok(a), Ok(b)) if a == b).into())
        }
    }

    pub unsafe fn raw_text(
        &self,
        key: *const GUID,
        target: PWSTR,
        room: u32,
        length: *mut u32,
    ) -> Result<()> {
        unsafe {
            let text = self.text(&*key)?;
            put(length, text.len() as u32);
            if text.len() >= room as usize {
                return fail(HRESULT::from_win32(122));
            }
            target.0.copy_from_nonoverlapping(text.as_ptr(), text.len());
            target.0.add(text.len()).write(0);
        }
        Ok(())
    }

    pub unsafe fn raw_new_text(
        &self,
        key: *const GUID,
        target: *mut PWSTR,
        length: *mut u32,
    ) -> Result<()> {
        unsafe {
            let mut text = self.text(&*key)?;
            put(length, text.len() as u32);
            text.push(0);
            put(target, PWSTR(allocate(&text)?));
        }
        Ok(())
    }

    pub unsafe fn raw_blob(
        &self,
        key: *const GUID,
        target: *mut u8,
        room: u32,
        length: *mut u32,
    ) -> Result<()> {
        unsafe {
            let blob = self.blob(&*key)?;
            put(length, blob.len() as u32);
            if blob.len() > room as usize {
                return fail(HRESULT::from_win32(122));
            }
            target.copy_from_nonoverlapping(blob.as_ptr(), blob.len());
        }
        Ok(())
    }

    pub unsafe fn raw_new_blob(
        &self,
        key: *const GUID,
        target: *mut *mut u8,
        length: *mut u32,
    ) -> Result<()> {
        unsafe {
            let blob = self.blob(&*key)?;
            put(length, blob.len() as u32);
            put(target, allocate(&blob)?);
        }
        Ok(())
    }

    pub unsafe fn raw_object(
        &self,
        key: *const GUID,
        id: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        unsafe {
            put(target, std::ptr::null_mut());
            match self.get(&*key)? {
                Value::Unknown(Some(object)) => give_as(target, &object, id),
                Value::Unknown(None) => fail(E_POINTER),
                _ => fail(MF_E_INVALIDTYPE),
            }
        }
    }

    pub unsafe fn raw_set(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<()> {
        unsafe { self.set(*key, Value::from_variant(Variant::read(value))?) };
        Ok(())
    }

    pub unsafe fn raw_by_index(
        &self,
        index: u32,
        key: *mut GUID,
        target: *mut PROPVARIANT,
    ) -> Result<()> {
        let items = self.list();
        let Some((own, value)) = items.get(index as usize) else {
            return fail(E_INVALIDARG);
        };
        unsafe {
            put(key, *own);
            if !target.is_null() {
                value.to_variant()?.write(target);
            }
        }
        Ok(())
    }
}

/// Makes an object that has a `store` be an `IMFAttributes`.
#[macro_export]
macro_rules! has_attributes {
    ($($object:ident)*) => { $(
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        // SAFETY of all of them: the caller guarantees the pointers, as COM says.
        impl IMFAttributes_Impl for $object {
            fn GetItem(&self, key: *const GUID, value: *mut PROPVARIANT) -> Result<()> {
                unsafe { self.store.raw_item(key, value) }
            }
            fn GetItemType(&self, key: *const GUID) -> Result<MF_ATTRIBUTE_TYPE> {
                unsafe { self.store.raw_kind(key) }
            }
            fn CompareItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<BOOL> {
                unsafe { self.store.raw_same(key, value) }
            }
            fn Compare(
                &self,
                other: Ref<IMFAttributes>,
                how: MF_ATTRIBUTES_MATCH_TYPE,
            ) -> Result<BOOL> {
                self.store.compare(other.ok()?, how).map(BOOL::from)
            }
            fn GetUINT32(&self, key: *const GUID) -> Result<u32> {
                self.store.u32(unsafe { &*key })
            }
            fn GetUINT64(&self, key: *const GUID) -> Result<u64> {
                self.store.u64(unsafe { &*key })
            }
            fn GetDouble(&self, key: *const GUID) -> Result<f64> {
                self.store.f64(unsafe { &*key })
            }
            fn GetGUID(&self, key: *const GUID) -> Result<GUID> {
                self.store.guid(unsafe { &*key })
            }
            fn GetStringLength(&self, key: *const GUID) -> Result<u32> {
                Ok(self.store.text(unsafe { &*key })?.len() as u32)
            }
            fn GetString(
                &self,
                key: *const GUID,
                target: PWSTR,
                room: u32,
                length: *mut u32,
            ) -> Result<()> {
                unsafe { self.store.raw_text(key, target, room, length) }
            }
            fn GetAllocatedString(
                &self,
                key: *const GUID,
                target: *mut PWSTR,
                length: *mut u32,
            ) -> Result<()> {
                unsafe { self.store.raw_new_text(key, target, length) }
            }
            fn GetBlobSize(&self, key: *const GUID) -> Result<u32> {
                Ok(self.store.blob(unsafe { &*key })?.len() as u32)
            }
            fn GetBlob(
                &self,
                key: *const GUID,
                target: *mut u8,
                room: u32,
                length: *mut u32,
            ) -> Result<()> {
                unsafe { self.store.raw_blob(key, target, room, length) }
            }
            fn GetAllocatedBlob(
                &self,
                key: *const GUID,
                target: *mut *mut u8,
                length: *mut u32,
            ) -> Result<()> {
                unsafe { self.store.raw_new_blob(key, target, length) }
            }
            fn GetUnknown(
                &self,
                key: *const GUID,
                id: *const GUID,
                target: *mut *mut c_void,
            ) -> Result<()> {
                unsafe { self.store.raw_object(key, id, target) }
            }
            fn SetItem(&self, key: *const GUID, value: *const PROPVARIANT) -> Result<()> {
                unsafe { self.store.raw_set(key, value) }
            }
            fn DeleteItem(&self, key: *const GUID) -> Result<()> {
                self.store.remove(unsafe { &*key });
                Ok(())
            }
            fn DeleteAllItems(&self) -> Result<()> {
                self.store.clear();
                Ok(())
            }
            fn SetUINT32(&self, key: *const GUID, value: u32) -> Result<()> {
                self.store.set(unsafe { *key }, $crate::attributes::Value::U32(value));
                Ok(())
            }
            fn SetUINT64(&self, key: *const GUID, value: u64) -> Result<()> {
                self.store.set(unsafe { *key }, $crate::attributes::Value::U64(value));
                Ok(())
            }
            fn SetDouble(&self, key: *const GUID, value: f64) -> Result<()> {
                self.store.set(unsafe { *key }, $crate::attributes::Value::F64(value));
                Ok(())
            }
            fn SetGUID(&self, key: *const GUID, value: *const GUID) -> Result<()> {
                let (key, value) = unsafe { (*key, *value) };
                self.store.set(key, $crate::attributes::Value::Guid(value));
                Ok(())
            }
            fn SetString(&self, key: *const GUID, value: &PCWSTR) -> Result<()> {
                let (key, value) = unsafe { (*key, value.as_wide().to_vec()) };
                self.store.set(key, $crate::attributes::Value::Text(value));
                Ok(())
            }
            fn SetBlob(&self, key: *const GUID, data: *const u8, length: u32) -> Result<()> {
                let (key, value) = unsafe { (*key, slice(data, length as usize).to_vec()) };
                self.store.set(key, $crate::attributes::Value::Blob(value));
                Ok(())
            }
            fn SetUnknown(&self, key: *const GUID, value: Ref<IUnknown>) -> Result<()> {
                let value = $crate::attributes::Value::Unknown(value.cloned());
                self.store.set(unsafe { *key }, value);
                Ok(())
            }
            fn LockStore(&self) -> Result<()> {
                Ok(())
            }
            fn UnlockStore(&self) -> Result<()> {
                Ok(())
            }
            fn GetCount(&self) -> Result<u32> {
                Ok(self.store.count())
            }
            fn GetItemByIndex(
                &self,
                index: u32,
                key: *mut GUID,
                value: *mut PROPVARIANT,
            ) -> Result<()> {
                unsafe { self.store.raw_by_index(index, key, value) }
            }
            fn CopyAllItems(&self, target: Ref<IMFAttributes>) -> Result<()> {
                self.store.copy_to(target.ok()?)
            }
        }
    )* };
}

#[implement(IMFAttributes)]
pub struct Attributes {
    pub store: Store,
}

has_attributes! { Attributes_Impl }

pub fn new() -> IMFAttributes {
    let store = Store::default();
    Attributes { store }.into()
}

// How they are read from any list, with what to use if it is not there.

pub fn number(from: &impl Interface, key: &GUID) -> Option<u32> {
    // SAFETY: a call to an object of the program.
    unsafe { from.cast::<IMFAttributes>().ok()?.GetUINT32(key).ok() }
}

pub fn pair(from: &impl Interface, key: &GUID) -> Option<[u32; 2]> {
    // SAFETY: the same.
    let value = unsafe { from.cast::<IMFAttributes>().ok()?.GetUINT64(key).ok()? };
    Some([(value >> 32) as u32, value as u32])
}

pub fn id(from: &impl Interface, key: &GUID) -> Option<GUID> {
    // SAFETY: the same.
    unsafe { from.cast::<IMFAttributes>().ok()?.GetGUID(key).ok() }
}

pub fn blob(from: &impl Interface, key: &GUID) -> Vec<u8> {
    let Ok(from) = from.cast::<IMFAttributes>() else {
        return Vec::new();
    };
    // SAFETY: the same.
    unsafe {
        let mut data = vec![0; from.GetBlobSize(key).unwrap_or(0) as usize];
        match from.GetBlob(key, &mut data, None) {
            Ok(()) => data,
            Err(_) => Vec::new(),
        }
    }
}

pub fn object<T: Interface>(from: &impl Interface, key: &GUID) -> Option<T> {
    // SAFETY: the same.
    unsafe { from.cast::<IMFAttributes>().ok()?.GetUnknown(key).ok() }
}

/// The two numbers of a size or of a fraction, in one.
pub fn join([high, low]: [u32; 2]) -> Value {
    Value::U64((high as u64) << 32 | low as u64)
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateAttributes(target: *mut *mut c_void, _count: u32) -> HRESULT {
    guard(|| unsafe { give(target, new()) })
}

/// Each one with its GUID, its kind and its data.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFGetAttributesAsBlobSize(
    from: Ref<IMFAttributes>,
    target: *mut u32,
) -> HRESULT {
    guard(|| {
        unsafe { put(target, to_bytes(from.ok()?)?.len() as u32) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFGetAttributesAsBlob(
    from: Ref<IMFAttributes>,
    target: *mut u8,
    room: u32,
) -> HRESULT {
    guard(|| {
        let bytes = to_bytes(from.ok()?)?;
        if bytes.len() > room as usize {
            return fail(HRESULT::from_win32(122));
        }
        unsafe { target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFInitAttributesFromBlob(
    target: Ref<IMFAttributes>,
    data: *const u8,
    length: u32,
) -> HRESULT {
    guard(|| {
        let target = target.ok()?;
        let items = from_bytes(unsafe { slice(data, length as usize) });
        let items = items.ok_or(Error::from_hresult(E_INVALIDARG))?;
        unsafe { target.DeleteAllItems()? };
        items
            .iter()
            .try_for_each(|(key, value)| set_in(target, key, value))
    })
}

/// With its length first, so that something else can go afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFSerializeAttributesToStream(
    from: Ref<IMFAttributes>,
    _options: u32,
    stream: Ref<IStream>,
) -> HRESULT {
    guard(|| {
        let bytes = to_bytes(from.ok()?)?;
        let mut whole = (bytes.len() as u32).to_le_bytes().to_vec();
        whole.extend(bytes);
        let mut done = 0;
        let length = whole.len() as u32;
        unsafe {
            stream
                .ok()?
                .Write(whole.as_ptr().cast(), length, Some(&mut done))
                .ok()?
        };
        if done == length { Ok(()) } else { fail(E_FAIL) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFDeserializeAttributesFromStream(
    target: Ref<IMFAttributes>,
    _options: u32,
    stream: Ref<IStream>,
) -> HRESULT {
    /// More than this is not a list of attributes.
    const MOST: u32 = 1 << 26;
    guard(|| {
        let (target, stream) = (target.ok()?, stream.ok()?);
        let read = |bytes: &mut [u8]| {
            let (mut done, length) = (0, bytes.len() as u32);
            unsafe {
                stream
                    .Read(bytes.as_mut_ptr().cast(), length, Some(&mut done))
                    .ok()?
            };
            if done == length { Ok(()) } else { fail(E_FAIL) }
        };
        let mut length = [0; 4];
        read(&mut length)?;
        let length = u32::from_le_bytes(length);
        if length > MOST {
            return fail(E_FAIL);
        }
        let mut bytes = vec![0; length as usize];
        read(&mut bytes)?;
        let items = from_bytes(&bytes).ok_or(Error::from_hresult(E_FAIL))?;
        unsafe { target.DeleteAllItems()? };
        items
            .iter()
            .try_for_each(|(key, value)| set_in(target, key, value))
    })
}

/// Our own format: nobody else reads it.
fn to_bytes(from: &IMFAttributes) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for (key, value) in all(from)? {
        let data = match &value {
            Value::U32(value) => value.to_le_bytes().to_vec(),
            Value::U64(value) => value.to_le_bytes().to_vec(),
            Value::F64(value) => value.to_le_bytes().to_vec(),
            Value::Guid(value) => value.to_u128().to_le_bytes().to_vec(),
            Value::Text(value) => value.iter().flat_map(|unit| unit.to_le_bytes()).collect(),
            Value::Blob(value) => value.clone(),
            Value::Unknown(_) => continue,
        };
        out.extend(key.to_u128().to_le_bytes());
        out.extend((value.kind().0 as u32).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
    }
    Ok(out)
}

fn from_bytes(data: &[u8]) -> Option<Vec<(GUID, Value)>> {
    let mut out = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        let key = GUID::from_u128(u128::from_le_bytes(rest.get(..16)?.try_into().ok()?));
        let kind = u32::from_le_bytes(rest.get(16..20)?.try_into().ok()?);
        let length = u32::from_le_bytes(rest.get(20..24)?.try_into().ok()?) as usize;
        let body = rest.get(24..24 + length)?;
        rest = &rest[24 + length..];
        let value = match MF_ATTRIBUTE_TYPE(kind as i32) {
            MF_ATTRIBUTE_UINT32 => Value::U32(u32::from_le_bytes(body.try_into().ok()?)),
            MF_ATTRIBUTE_UINT64 => Value::U64(u64::from_le_bytes(body.try_into().ok()?)),
            MF_ATTRIBUTE_DOUBLE => Value::F64(f64::from_le_bytes(body.try_into().ok()?)),
            MF_ATTRIBUTE_GUID => {
                let value = u128::from_le_bytes(body.try_into().ok()?);
                Value::Guid(GUID::from_u128(value))
            }
            MF_ATTRIBUTE_STRING => {
                let units = body.chunks_exact(2);
                Value::Text(
                    units
                        .map(|unit| u16::from_le_bytes([unit[0], unit[1]]))
                        .collect(),
                )
            }
            MF_ATTRIBUTE_BLOB => Value::Blob(body.to_vec()),
            _ => return None,
        };
        out.push((key, value));
    }
    Some(out)
}
