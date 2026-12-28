//! `IRecordInfo`: what is in a structure described in a library, to create it, copy it and use its
//! fields by name.

use super::information::{self, Information, size_and_align};
use super::library::{Place, again, index_of_id, model, resolve};
use super::model::{Place as Stored, *};
use super::{E_POINTER, NOT_FOUND, Result, WRONG_KIND, bstr, give, load, status};
use crate::array::{SafeArrayCopy, SafeArrayDestroy};
use crate::object::{Object, Table, add_reference, interface, method, query, release};
use crate::variant::{
    self, VariantChangeType, VariantClear, VariantCopy, VariantCopyInd, follow, kind, kind_of,
};
use crate::{
    E_INVALIDARG, E_OUTOFMEMORY, S_OK, SysAllocStringByteLen, SysFreeString, SysStringByteLen,
};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ptr::null_mut;

crate::lazy::lazy! { c"ole32.dll":
    fn CoTaskMemAlloc(size: usize) -> *mut u8;
    fn CoTaskMemFree(block: *mut u8);
}

const RECORD_INFORMATION: u128 = interface(0x2F);

/// What is in a field.
enum Content {
    /// A number, which only needs copying.
    Plain(u16, u32),
    Text,
    Object(u16),
    Variant,
    List(u16),
    Record(Place, Vec<Field>, u32),
    Table(Box<Content>, u32),
}

struct Field {
    name: Text,
    offset: u32,
    content: Content,
}

struct Record {
    place: Place,
    name: Text,
    id: Id,
    size: u32,
    fields: Vec<Field>,
}

impl Drop for Record {
    fn drop(&mut self) {
        // SAFETY: it is the reference taken when creating it.
        unsafe { release(self.place.owner) };
    }
}

impl Content {
    fn size(&self) -> usize {
        match self {
            Self::Plain(_, size) | Self::Record(_, _, size) => *size as usize,
            Self::Text | Self::Object(_) | Self::List(_) => 8,
            Self::Variant => variant::SIZE,
            Self::Table(inner, count) => inner.size() * *count as usize,
        }
    }

    unsafe fn clear(&self, at: *mut u8) {
        let whole = at.cast::<u64>();
        unsafe {
            match self {
                Self::Plain(..) => {}
                Self::Text => SysFreeString(whole.replace(0) as *mut u16),
                Self::Object(_) => release(whole.replace(0)),
                Self::Variant => _ = VariantClear(at),
                Self::List(_) => {
                    let list = whole.replace(0);
                    if list != 0 {
                        SafeArrayDestroy(list as *mut _);
                    }
                }
                Self::Record(_, fields, _) => {
                    let each = fields.iter();
                    each.for_each(|one| one.content.clear(at.add(one.offset as usize)))
                }
                Self::Table(inner, count) => {
                    (0..*count as usize).for_each(|one| inner.clear(at.add(one * inner.size())))
                }
            }
        }
    }

    /// Copies into a place with nothing to release, which already has the same bytes.
    unsafe fn duplicate(&self, from: *const u8, at: *mut u8) -> Result<()> {
        unsafe {
            let whole = at.cast::<u64>();
            let old = from.cast::<u64>().read_unaligned();
            match self {
                Self::Plain(..) => {}
                Self::Text if old != 0 => {
                    let size = SysStringByteLen(old as *const u16);
                    let new = SysAllocStringByteLen(old as *const u8, size);
                    whole.write(new as u64);
                    if new.is_null() {
                        return Err(E_OUTOFMEMORY);
                    }
                }
                Self::Object(_) if old != 0 => add_reference(old),
                Self::Variant => {
                    at.cast::<u16>().write(kind::EMPTY);
                    super::status_to_result(VariantCopy(at, from))?;
                }
                Self::List(_) if old != 0 => {
                    let mut new = null_mut();
                    let done = SafeArrayCopy(old as *mut _, &mut new);
                    whole.write(new as u64);
                    super::status_to_result(done)?;
                }
                Self::Text | Self::Object(_) | Self::List(_) => {}
                Self::Record(_, fields, _) => {
                    for one in fields {
                        let offset = one.offset as usize;
                        one.content.duplicate(from.add(offset), at.add(offset))?;
                    }
                }
                Self::Table(inner, count) => {
                    for one in 0..*count as usize {
                        let offset = one * inner.size();
                        inner.duplicate(from.add(offset), at.add(offset))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The type it goes with in a `VARIANT`.
    fn kind(&self) -> Option<u16> {
        Some(match self {
            Self::Plain(kind, _) => *kind,
            Self::Text => kind::BSTR,
            Self::Object(kind) => *kind,
            Self::Variant => kind::VARIANT,
            Self::List(element) => kind::ARRAY | element,
            Self::Record(..) => only::RECORD,
            Self::Table(..) => return None,
        })
    }
}

unsafe fn content(owner: u64, of: &Kind, depth: usize) -> Result<Content> {
    const DEEPEST: usize = 16;
    if depth > DEEPEST {
        return Err(super::file::INVALID);
    }
    let plain = |kind, size| Ok(Content::Plain(kind, size));
    match of {
        Kind::Simple(simple) => match *simple {
            kind::BSTR => Ok(Content::Text),
            kind @ (kind::UNKNOWN | kind::DISPATCH) => Ok(Content::Object(kind)),
            kind::VARIANT => Ok(Content::Variant),
            kind::DECIMAL => plain(kind::DECIMAL, 16),
            kind::INT => plain(kind::I4, 4),
            kind::UINT => plain(kind::UI4, 4),
            only::RESULT => plain(kind::ERROR, 4),
            simple => match variant::size_of_kind(simple) {
                Some(size) => plain(simple, size as u32),
                None => plain(kind::UI8, 8),
            },
        },
        Kind::List(inner) => match &**inner {
            Kind::Simple(element) => Ok(Content::List(*element)),
            _ => Ok(Content::List(only::RECORD)),
        },
        Kind::Table(inner, limits) => {
            let inner = unsafe { content(owner, inner, depth + 1) }?;
            let count = limits.iter().map(|one| one.0).product();
            Ok(Content::Table(Box::new(inner), count))
        }
        Kind::Pointer(inner) => match &**inner {
            Kind::Named(number) => {
                let one = unsafe { resolve(owner, *number)?.get() }?;
                Ok(match one.which {
                    which::INTERFACE => Content::Object(kind::UNKNOWN),
                    which::DISPATCH | which::CLASS => Content::Object(kind::DISPATCH),
                    _ => Content::Plain(kind::UI8, 8),
                })
            }
            _ => plain(kind::UI8, 8),
        },
        Kind::Named(number) => unsafe {
            let place = resolve(owner, *number)?;
            let one = place.get()?;
            match (one.which, &one.alias) {
                (which::ENUM, _) => plain(kind::I4, 4),
                (which::ALIAS, Some(alias)) => content(place.owner, alias, depth + 1),
                (which::RECORD, _) => {
                    let (fields, size) = fields(place, &one, depth + 1)?;
                    Ok(Content::Record(place, fields, size))
                }
                (which::UNION, _) => plain(kind::UI1, size_and_align(place, &one)?.0),
                _ => Err(WRONG_KIND),
            }
        },
    }
}

unsafe fn fields(place: Place, one: &Type, depth: usize) -> Result<(Vec<Field>, u32)> {
    let size = unsafe { size_and_align(place, one) }?.0;
    let offsets = unsafe { information::offsets(place, one) }?;
    let mut found = Vec::new();
    for (at, variable) in one.variables.iter().enumerate() {
        let Stored::Offset(offset) = variable.place else {
            continue;
        };
        let content = unsafe { content(place.owner, &variable.kind, depth) }?;
        let offset = offsets.as_ref().map_or(offset, |all| all[at]);
        // A malformed file cannot take a field out of its structure.
        let fits = |end: usize| end <= size as usize;
        if !(offset as usize)
            .checked_add(content.size())
            .is_some_and(fits)
        {
            return Err(super::file::INVALID);
        }
        found.push(Field {
            name: variable.name.clone().unwrap_or_default(),
            offset,
            content,
        });
    }
    Ok((found, size))
}

/// The `IRecordInfo` of a structure.
pub unsafe fn information(place: Place) -> Result<u64> {
    unsafe {
        let one = place.get()?;
        if let (which::ALIAS, Some(Kind::Named(number))) = (one.which, &one.alias) {
            return information(resolve(place.owner, *number)?);
        }
        if one.which != which::RECORD {
            return Err(WRONG_KIND);
        }
        let (fields, size) = fields(place, &one, 0)?;
        again(place.owner);
        let data = Record {
            place,
            name: one.name.clone(),
            id: one.id,
            size,
            fields,
        };
        Ok(Object::create(&TABLE, data))
    }
}

/// A new structure, empty.
pub unsafe fn create(place: Place) -> Result<u64> {
    unsafe {
        let own = information(place)?;
        let new = record_create(own) as u64;
        release(own);
        if new == 0 {
            Err(E_OUTOFMEMORY)
        } else {
            Ok(new)
        }
    }
}

pub unsafe extern "system" fn GetRecordInfoFromTypeInfo(source: u64, target: *mut u64) -> i32 {
    if source == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if !Information::is_own(source) {
            return E_INVALIDARG;
        }
        let found = information(Information::at(source).place);
        status(found.map(|found| *target = found))
    }
}

pub unsafe extern "system" fn GetRecordInfoFromGuids(
    library: *const Id,
    major: u32,
    minor: u32,
    language: u32,
    id: *const Id,
    target: *mut u64,
) -> i32 {
    if library.is_null() || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let mut owner = 0;
        let done = load::LoadRegTypeLib(library, major as u16, minor as u16, language, &mut owner);
        if done != S_OK {
            return done;
        }
        let index = index_of_id(&model(owner), &*id).ok_or(NOT_FOUND);
        let found = index.and_then(|index| information(Place { owner, index }));
        release(owner);
        status(found.map(|found| *target = found))
    }
}

// --- The object ---

static TABLE: Table<19> = Table([
    query_interface as *const (),
    Object::<Record>::add_reference as *const (),
    Object::<Record>::release as *const (),
    start as *const (),
    clear as *const (),
    copy as *const (),
    get_id as *const (),
    get_name as *const (),
    get_size as *const (),
    get_information as *const (),
    get_field as *const (),
    get_field_in_place as *const (),
    put_field as *const (),
    put_field_in_place as *const (),
    field_names as *const (),
    is_same_type as *const (),
    record_create as *const (),
    create_copy as *const (),
    destroy as *const (),
]);

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RECORD_INFORMATION]) }
}

unsafe fn at<'a>(this: u64) -> &'a Record {
    // SAFETY: the caller guarantees it: it is one of these objects.
    unsafe { &Object::<Record>::at(this).data }
}

unsafe extern "system" fn start(this: u64, record: *mut u8) -> i32 {
    if record.is_null() {
        return E_INVALIDARG;
    }
    unsafe { record.write_bytes(0, at(this).size as usize) };
    S_OK
}

unsafe extern "system" fn clear(this: u64, record: *mut u8) -> i32 {
    if record.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        for one in &at(this).fields {
            one.content.clear(record.add(one.offset as usize));
        }
    }
    S_OK
}

unsafe extern "system" fn copy(this: u64, from: *const u8, target: *mut u8) -> i32 {
    if from.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    if from == target {
        return S_OK;
    }
    unsafe {
        clear(this, target);
        let own = at(this);
        target.copy_from_nonoverlapping(from, own.size as usize);
        let mut result = Ok(());
        for one in &own.fields {
            let offset = one.offset as usize;
            if result.is_ok() {
                result = one.content.duplicate(from.add(offset), target.add(offset));
            } else {
                // What is no longer copied belongs to the other one: it cannot stay here.
                target.add(offset).write_bytes(0, one.content.size());
            }
        }
        status(result)
    }
}

unsafe extern "system" fn get_id(this: u64, target: *mut Id) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = at(this).id };
    S_OK
}

unsafe extern "system" fn get_name(this: u64, target: *mut *mut u16) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { status(bstr(Some(&at(this).name)).map(|name| *target = name)) }
}

unsafe extern "system" fn get_size(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = at(this).size };
    S_OK
}

unsafe extern "system" fn get_information(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = Information::create(at(this).place, false) };
    S_OK
}

unsafe fn field<'a>(this: u64, name: *const u16) -> Result<&'a Field> {
    const NO_FIELD: i32 = 0x8002_8017_u32 as i32;
    if name.is_null() {
        return Err(E_INVALIDARG);
    }
    let name = unsafe { crate::text(name) };
    let fields = unsafe { &at(this).fields };
    let found = fields.iter().find(|one| is_same(&one.name, name));
    found.ok_or(NO_FIELD)
}

/// A `VARIANT` that points to a field.
unsafe fn pointing(record: *mut u8, field: &Field) -> Result<[u64; 3]> {
    let kind = field.content.kind().ok_or(crate::TYPE_MISMATCH)?;
    let extra = match &field.content {
        Content::Record(place, ..) => unsafe { information(*place) }?,
        _ => 0,
    };
    let place = unsafe { record.add(field.offset as usize) } as u64;
    Ok([(kind | kind::BY_REFERENCE) as u64, place, extra])
}

unsafe extern "system" fn get_field(
    this: u64,
    record: *mut u8,
    name: *const u16,
    target: *mut u8,
) -> i32 {
    if record.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    let run = || unsafe {
        let mut found = pointing(record, field(this, name)?)?;
        let done = VariantCopyInd(target, (&raw const found).cast());
        release(core::mem::take(&mut found[2]));
        super::status_to_result(done)
    };
    status(run())
}

/// Gives the address of the field, without copying it.
unsafe extern "system" fn get_field_in_place(
    this: u64,
    record: *mut u8,
    name: *const u16,
    target: *mut [u64; 3],
    inside: *mut *mut u8,
) -> i32 {
    if record.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    let run = || unsafe {
        let field = field(this, name)?;
        *target = pointing(record, field)?;
        give(inside, record.add(field.offset as usize));
        Ok(())
    };
    status(run())
}

unsafe fn put(this: u64, record: *mut u8, name: *const u16, value: *const u8) -> Result<()> {
    if record.is_null() || value.is_null() {
        return Err(E_INVALIDARG);
    }
    unsafe {
        let field = field(this, name)?;
        let place = record.add(field.offset as usize);
        match &field.content {
            Content::Variant => super::status_to_result(VariantCopyInd(place, value)),
            Content::Record(inner, ..) => {
                let given = follow(value)?;
                if given[0] as u16 != only::RECORD {
                    return Err(crate::TYPE_MISMATCH);
                }
                let own = information(*inner)?;
                let done = copy(own, given[1] as *const u8, place);
                release(own);
                super::status_to_result(done)
            }
            content => {
                let wanted = content.kind().ok_or(crate::TYPE_MISMATCH)?;
                let mut new = [0_u64; 3];
                let start = (&raw mut new).cast::<u8>();
                super::status_to_result(VariantChangeType(start, value, 0, wanted))?;
                content.clear(place);
                let from = if wanted == kind::DECIMAL {
                    start
                } else {
                    start.add(8)
                };
                place.copy_from_nonoverlapping(from, content.size());
                Ok(())
            }
        }
    }
}

unsafe extern "system" fn put_field(
    this: u64,
    _how: u32,
    record: *mut u8,
    name: *const u16,
    value: *mut u8,
) -> i32 {
    status(unsafe { put(this, record, name, value) })
}

/// Takes the value, instead of copying it.
unsafe extern "system" fn put_field_in_place(
    this: u64,
    _how: u32,
    record: *mut u8,
    name: *const u16,
    value: *mut u8,
) -> i32 {
    unsafe {
        let done = put(this, record, name, value);
        if done.is_ok() && kind_of(value) & kind::BY_REFERENCE == 0 {
            VariantClear(value);
        }
        status(done)
    }
}

unsafe extern "system" fn field_names(this: u64, count: *mut u32, names: *mut *mut u16) -> i32 {
    if count.is_null() {
        return E_INVALIDARG;
    }
    let run = || unsafe {
        let fields = &at(this).fields;
        if names.is_null() {
            *count = fields.len() as u32;
            return Ok(());
        }
        let mut written = 0;
        for one in fields.iter().take(*count as usize) {
            names.add(written).write(bstr(Some(&one.name))?);
            written += 1;
        }
        *count = written as u32;
        Ok(())
    };
    status(run())
}

unsafe extern "system" fn is_same_type(this: u64, other: u64) -> i32 {
    type GetId = unsafe extern "system" fn(u64, *mut Id) -> i32;
    if other == 0 {
        return 0;
    }
    let mut id = NO_ID;
    unsafe {
        let done = method::<GetId>(other, 6)(other, &mut id);
        (this == other || done == S_OK && id != NO_ID && id == at(this).id) as i32
    }
}

unsafe extern "system" fn record_create(this: u64) -> *mut u8 {
    unsafe {
        let new = CoTaskMemAlloc(at(this).size as usize);
        if !new.is_null() {
            start(this, new);
        }
        new
    }
}

unsafe extern "system" fn create_copy(this: u64, from: *const u8, target: *mut *mut u8) -> i32 {
    if from.is_null() || target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = record_create(this);
        if (*target).is_null() {
            return E_OUTOFMEMORY;
        }
        let done = copy(this, from, *target);
        if done != S_OK {
            destroy(this, target.replace(null_mut()));
        }
        done
    }
}

unsafe extern "system" fn destroy(this: u64, record: *mut u8) -> i32 {
    if record.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        clear(this, record);
        CoTaskMemFree(record);
    }
    S_OK
}
