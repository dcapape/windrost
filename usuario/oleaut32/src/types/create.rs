//! `ICreateTypeLib2` and `ICreateTypeInfo2`: making a type library and saving it.

use super::describe::{Element, FunctionPart, KindPart, VariablePart};
use super::information::{Information, arrange, chain};
use super::library::{self, change, loaded, model, open};
use super::model::*;
use super::write::write;
use super::{CANNOT_LOAD, DISPATCH, E_NOTIMPL, NOT_FOUND, Result, SAME_NAME, WRONG_KIND, status};
use crate::object::{Object, Table, add_reference, interface, query, release};
use crate::{E_INVALIDARG, S_OK};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

const CREATE_LIBRARY: u128 = interface(0x2_0406);
const CREATE_LIBRARY_2: u128 = interface(0x2_040F);
const CREATE_TYPE: u128 = interface(0x2_0405);
const CREATE_TYPE_2: u128 = interface(0x2_040E);

/// `TYPE_E_IOERROR`.
const CANNOT_WRITE: i32 = 0x8002_8CA2_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        sharing: u32,
        security: *const u8,
        how: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn WriteFile(file: u64, data: *const u8, size: u32, written: *mut u32, overlapped: u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
}

/// The library, or one of its types, while it is being made.
struct Making {
    library: u64,
    index: usize,
}

impl Drop for Making {
    fn drop(&mut self) {
        // SAFETY: it is the reference taken when creating it.
        unsafe { release(self.library) };
    }
}

unsafe fn making<'a>(this: u64) -> &'a Making {
    // SAFETY: the caller guarantees it: it is one of these objects.
    unsafe { &Object::<Making>::at(this).data }
}

pub unsafe extern "system" fn CreateTypeLib2(
    system: u32,
    file: *const u16,
    target: *mut u64,
) -> i32 {
    if file.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    let path = unsafe { crate::text(file) }.to_vec();
    let library = open(Library::new(system), path);
    unsafe { *target = Object::create(&LIBRARY, Making { library, index: 0 }) };
    S_OK
}

pub unsafe extern "system" fn CreateTypeLib(
    system: u32,
    file: *const u16,
    target: *mut u64,
) -> i32 {
    unsafe { CreateTypeLib2(system, file, target) }
}

unsafe fn text(from: *const u16) -> Option<Text> {
    (!from.is_null()).then(|| unsafe { crate::text(from) }.to_vec())
}

// --- The library ---

static LIBRARY: Table<17> = Table([
    query_library as *const (),
    Object::<Making>::add_reference as *const (),
    Object::<Making>::release as *const (),
    create_type as *const (),
    set_name as *const (),
    set_version as *const (),
    set_id as *const (),
    set_text as *const (),
    set_help_file as *const (),
    set_topic as *const (),
    set_language as *const (),
    set_flags as *const (),
    save as *const (),
    delete_type as *const (),
    set_custom as *const (),
    set_text_number as *const (),
    set_text_file as *const (),
]);

unsafe extern "system" fn query_library(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        match query(this, id, target, &[CREATE_LIBRARY, CREATE_LIBRARY_2]) {
            S_OK => S_OK,
            // What has been made so far can already be read.
            _ if !target.is_null() => {
                type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
                let library = making(this).library;
                crate::object::method::<Query>(library, 0)(library, id, target)
            }
            error => error,
        }
    }
}

unsafe fn edit(this: u64, how: impl FnOnce(&mut Library)) -> i32 {
    unsafe { change(making(this).library, how) };
    S_OK
}

unsafe extern "system" fn create_type(
    this: u64,
    name: *const u16,
    which: u32,
    target: *mut u64,
) -> i32 {
    if name.is_null() || target.is_null() || which > which::UNION {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let own = making(this).library;
        let name = crate::text(name).to_vec();
        let made = change(own, |library| {
            if library.types.iter().any(|one| is_same(&one.name, &name)) {
                return Err(SAME_NAME);
            }
            let mut one = Type::new(name, which);
            let address = address_size(library);
            (one.size, one.align) = match which {
                which::ENUM => (4, 4),
                which::MODULE => (2, 1),
                which::RECORD | which::UNION => (0, 4),
                _ => (address, 4),
            };
            library.types.push(Arc::new(one));
            Ok(library.types.len() - 1)
        });
        match made {
            Ok(index) => {
                add_reference(own);
                let library = own;
                *target = Object::create(&TYPE, Making { library, index });
            }
            Err(error) => return error,
        }
    }
    S_OK
}

fn address_size(library: &Library) -> u32 {
    if library.system == SYSTEM_64 { 8 } else { 4 }
}

unsafe extern "system" fn set_name(this: u64, name: *const u16) -> i32 {
    if name.is_null() {
        return E_INVALIDARG;
    }
    unsafe { edit(this, |library| library.name = text(name)) }
}

unsafe extern "system" fn set_version(this: u64, major: u16, minor: u16) -> i32 {
    unsafe { edit(this, |library| library.version = (major, minor)) }
}

unsafe extern "system" fn set_id(this: u64, id: *const Id) -> i32 {
    if id.is_null() {
        return E_INVALIDARG;
    }
    unsafe { edit(this, |library| library.id = *id) }
}

unsafe extern "system" fn set_text(this: u64, new: *const u16) -> i32 {
    unsafe { edit(this, |library| library.help.text = text(new)) }
}

unsafe extern "system" fn set_help_file(this: u64, new: *const u16) -> i32 {
    unsafe { edit(this, |library| library.help_file = text(new)) }
}

unsafe extern "system" fn set_topic(this: u64, topic: u32) -> i32 {
    unsafe { edit(this, |library| library.help.topic = topic) }
}

unsafe extern "system" fn set_language(this: u64, language: u32) -> i32 {
    unsafe { edit(this, |library| library.language = language) }
}

unsafe extern "system" fn set_flags(this: u64, flags: u32) -> i32 {
    unsafe { edit(this, |library| library.flags = flags as u16) }
}

/// The numbers of the others depend on this one: only the last could be removed.
unsafe extern "system" fn delete_type(_this: u64, _name: *const u16) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn set_custom(this: u64, id: *const Id, value: *const u8) -> i32 {
    unsafe {
        match read_custom(id, value) {
            Ok(new) => edit(this, |library| put_custom(&mut library.custom, new)),
            Err(error) => error,
        }
    }
}

unsafe extern "system" fn set_text_number(this: u64, number: u32) -> i32 {
    unsafe { edit(this, |library| library.help.text_number = number) }
}

unsafe extern "system" fn set_text_file(this: u64, new: *const u16) -> i32 {
    unsafe { edit(this, |library| library.text_file = text(new)) }
}

/// Makes a new file, even if there already was one. Answers whether it succeeded.
pub fn write_file(path: &[u16], data: &[u8]) -> bool {
    const WRITE: u32 = 0x4000_0000;
    const CREATE_ALWAYS: u32 = 2;
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let none = core::ptr::null();
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let file = CreateFileW(path.as_ptr(), WRITE, 0, none, CREATE_ALWAYS, 0, 0);
        if file == u64::MAX {
            return false;
        }
        let mut written = 0;
        let done = WriteFile(file, data.as_ptr(), data.len() as u32, &mut written, 0);
        CloseHandle(file);
        done != 0 && written as usize == data.len()
    }
}

unsafe extern "system" fn save(this: u64) -> i32 {
    unsafe {
        let own = making(this).library;
        let count = model(own).types.len();
        for index in 0..count {
            if let Err(error) = lay_out_type(own, index) {
                return error;
            }
        }
        change(own, super::write::count_names);
        let data = write(own);
        match write_file(&loaded(own).path, &data) {
            true => S_OK,
            false => CANNOT_WRITE,
        }
    }
}

// --- A type ---

static TYPE: Table<41> = Table([
    query_type as *const (),
    Object::<Making>::add_reference as *const (),
    Object::<Making>::release as *const (),
    set_type_id as *const (),
    set_type_flags as *const (),
    set_type_text as *const (),
    set_type_topic as *const (),
    set_type_version as *const (),
    refer as *const (),
    add_function as *const (),
    add_base as *const (),
    set_base_flags as *const (),
    set_align as *const (),
    unused as *const (),
    add_variable as *const (),
    set_names as *const (),
    set_variable_name as *const (),
    set_alias as *const (),
    set_entry as *const (),
    set_function_text as *const (),
    set_variable_text as *const (),
    set_function_topic as *const (),
    set_variable_topic as *const (),
    unused as *const (),
    unused as *const (),
    lay_out as *const (),
    delete_function as *const (),
    delete_function_of as *const (),
    delete_variable as *const (),
    delete_variable_of as *const (),
    delete_base as *const (),
    set_type_custom as *const (),
    set_function_custom as *const (),
    set_parameter_custom as *const (),
    set_variable_custom as *const (),
    set_base_custom as *const (),
    set_type_text_number as *const (),
    set_function_text_number as *const (),
    set_variable_text_number as *const (),
    unused as *const (),
    set_type_name as *const (),
]);

unsafe extern "system" fn query_type(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        match query(this, id, target, &[CREATE_TYPE, CREATE_TYPE_2]) {
            S_OK => S_OK,
            _ if !target.is_null() => {
                type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
                let own = making(this);
                let place = library::Place {
                    owner: own.library,
                    index: own.index,
                };
                let reading = Information::create(place, false);
                let done = crate::object::method::<Query>(reading, 0)(reading, id, target);
                release(reading);
                done
            }
            error => error,
        }
    }
}

/// Changes the type.
unsafe fn with<T>(this: u64, how: impl FnOnce(&mut Type) -> T) -> T {
    unsafe {
        let own = making(this);
        change(own.library, |library| {
            how(Arc::make_mut(&mut library.types[own.index]))
        })
    }
}

unsafe fn edit_type(this: u64, how: impl FnOnce(&mut Type)) -> i32 {
    unsafe { with(this, how) };
    S_OK
}

unsafe fn edit_function(this: u64, index: u32, how: impl FnOnce(&mut Function)) -> i32 {
    let edit = |one: &mut Type| {
        let found = one.functions.get_mut(index as usize).ok_or(NOT_FOUND)?;
        how(found);
        Ok(())
    };
    status(unsafe { with(this, edit) })
}

unsafe fn edit_variable(this: u64, index: u32, how: impl FnOnce(&mut Variable)) -> i32 {
    let edit = |one: &mut Type| {
        let found = one.variables.get_mut(index as usize).ok_or(NOT_FOUND)?;
        how(found);
        Ok(())
    };
    status(unsafe { with(this, edit) })
}

unsafe fn edit_base(this: u64, index: u32, how: impl FnOnce(&mut Base)) -> i32 {
    let edit = |one: &mut Type| {
        how(one.bases.get_mut(index as usize).ok_or(NOT_FOUND)?);
        Ok(())
    };
    status(unsafe { with(this, edit) })
}

unsafe extern "system" fn unused(_this: u64) -> i32 {
    S_OK
}

unsafe extern "system" fn set_type_id(this: u64, id: *const Id) -> i32 {
    if id.is_null() {
        return E_INVALIDARG;
    }
    unsafe { edit_type(this, |one| one.id = *id) }
}

unsafe extern "system" fn set_type_flags(this: u64, flags: u32) -> i32 {
    let edit = |one: &mut Type| {
        one.flags = flags;
        // A dual one is saved as a list of names, even if it is created as an interface.
        if flags & flag::DUAL != 0 {
            one.which = which::DISPATCH;
            one.flags |= flag::DISPATCHABLE;
        }
    };
    unsafe { edit_type(this, edit) }
}

unsafe extern "system" fn set_type_text(this: u64, new: *const u16) -> i32 {
    unsafe { edit_type(this, |one| one.help.text = text(new)) }
}

unsafe extern "system" fn set_type_topic(this: u64, topic: u32) -> i32 {
    unsafe { edit_type(this, |one| one.help.topic = topic) }
}

unsafe extern "system" fn set_type_version(this: u64, major: u16, minor: u16) -> i32 {
    unsafe { edit_type(this, |one| one.version = (major, minor)) }
}

unsafe extern "system" fn set_type_text_number(this: u64, number: u32) -> i32 {
    unsafe { edit_type(this, |one| one.help.text_number = number) }
}

unsafe extern "system" fn set_type_name(this: u64, name: *const u16) -> i32 {
    if name.is_null() {
        return E_INVALIDARG;
    }
    unsafe { edit_type(this, |one| one.name = crate::text(name).to_vec()) }
}

unsafe extern "system" fn set_align(this: u64, align: u16) -> i32 {
    unsafe { edit_type(this, |one| one.align = align) }
}

/// The number with which to refer to another type in this one.
unsafe extern "system" fn refer(this: u64, other: u64, target: *mut u32) -> i32 {
    if other == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        if !Information::is_own(other) {
            return E_INVALIDARG;
        }
        let place = Information::at(other).place;
        let own = making(this).library;
        if place.owner == own {
            *target = place.index as u32 * TYPE_SIZE;
            return S_OK;
        }
        let from = model(place.owner);
        let Some(one) = from.types.get(place.index) else {
            return NOT_FOUND;
        };
        let path = &loaded(place.owner).path;
        let name = path.rsplit(|&unit| unit == b'\\' as u16).next();
        let source = Source {
            id: from.id,
            language: from.language,
            version: from.version,
            file: name.unwrap_or_default().to_vec(),
        };
        let sought = match one.id {
            NO_ID => Sought::Index(place.index as u32),
            id => Sought::Id(id),
        };
        let add = |library: &mut Library| {
            let known = library.sources.iter().position(|one| *one == source);
            let source = known.unwrap_or_else(|| {
                library.sources.push(source);
                library.sources.len() - 1
            });
            let which = one.which;
            let import = Import {
                source,
                which,
                sought,
            };
            let known = library.imports.iter().position(|one| *one == import);
            let at = known.unwrap_or_else(|| {
                library.imports.push(import);
                library.imports.len() - 1
            });
            let number = (at as u32 * IMPORT_SIZE) | 1;
            if library::number_of(&one.id) == DISPATCH {
                library.dispatch = Some(number);
            }
            (source, number)
        };
        let (source, number) = change(own, add);
        // It is already open: there is no need to look for its file.
        library::keep_link(own, source, place.owner);
        *target = number;
    }
    S_OK
}

/// `TYPEDESC` of whoever makes it.
unsafe fn read_kind(part: &KindPart, depth: usize) -> Result<Kind> {
    const DEEPEST: usize = 32;
    if depth > DEEPEST {
        return Err(E_INVALIDARG);
    }
    let inner = |address: u64| -> Result<Box<Kind>> {
        let inner = unsafe { (address as *const KindPart).as_ref() }.ok_or(E_INVALIDARG)?;
        Ok(Box::new(unsafe { read_kind(inner, depth + 1) }?))
    };
    Ok(match part.kind {
        only::POINTER => Kind::Pointer(inner(part.inner)?),
        only::LIST => Kind::List(inner(part.inner)?),
        only::NAMED => Kind::Named(part.inner as u32),
        only::TABLE => {
            let of = inner(part.inner)?;
            // SAFETY: it is an `ARRAYDESC`: after the type, how many dimensions and each one.
            let limits = unsafe {
                let start = part.inner as *const u8;
                let count = start.add(16).cast::<u16>().read() as usize;
                let first = start.add(20).cast::<(u32, i32)>();
                (0..count).map(|at| first.add(at).read()).collect()
            };
            Kind::Table(of, limits)
        }
        simple => Kind::Simple(simple),
    })
}

unsafe fn read_function(part: &FunctionPart) -> Result<Function> {
    let count = part.count.max(0) as usize;
    let first = part.parameters as *const Element;
    if count > 0 && first.is_null() {
        return Err(E_INVALIDARG);
    }
    let parameters = (0..count).map(|at| {
        // SAFETY: there are as many as stated.
        let one = unsafe { &*first.add(at) };
        let has_default = one.flags & how::HAS_DEFAULT != 0 && one.more != 0;
        Ok(Parameter {
            name: None,
            kind: unsafe { read_kind(&one.kind, 0) }?,
            flags: one.flags,
            // The `VARIANT` goes after the size.
            default: match has_default {
                true => Some(unsafe { Constant::read((one.more as *const u8).add(8)) }?),
                false => None,
            },
            custom: Custom::new(),
        })
    });
    Ok(Function {
        id: part.id,
        name: None,
        kind: part.kind,
        how: part.how,
        convention: part.convention,
        returns: unsafe { read_kind(&part.returns.kind, 0) }?,
        parameters: parameters.collect::<Result<_>>()?,
        optional: part.optional,
        place: part.place as u16,
        flags: part.flags as u32,
        help: Help::default(),
        library: None,
        entry: None,
        custom: Custom::new(),
    })
}

unsafe extern "system" fn add_function(this: u64, index: u32, part: *const FunctionPart) -> i32 {
    /// The number of those that do not bring one: which inheritance level they are from and which
    /// one.
    const AUTOMATIC: i32 = 0x6000_0000;
    if part.is_null() {
        return E_INVALIDARG;
    }
    let run = || unsafe {
        let mut new = read_function(&*part)?;
        let own = making(this);
        let place = library::Place {
            owner: own.library,
            index: own.index,
        };
        let level = chain(place).map_or(0, |types| types.len() - 1) as i32;
        with(this, |one| {
            let at = index as usize;
            if at > one.functions.len() {
                return Err(NOT_FOUND);
            }
            if new.id == NIL {
                new.id = AUTOMATIC | level << 16 | index as i32;
            }
            one.functions.insert(at, new);
            Ok(())
        })
    };
    status(run())
}

unsafe extern "system" fn add_base(this: u64, index: u32, number: u32) -> i32 {
    let edit = |one: &mut Type| {
        let is_one = matches!(one.which, which::INTERFACE | which::DISPATCH);
        if !is_one && one.which != which::CLASS {
            return Err(WRONG_KIND);
        }
        let at = index as usize;
        // Interfaces derive from only one.
        if at > one.bases.len() || is_one && at > 0 {
            return Err(NOT_FOUND);
        }
        one.bases.insert(
            at,
            Base {
                number: number & !library::AS_INTERFACE,
                flags: 0,
                custom: Custom::new(),
            },
        );
        Ok(())
    };
    status(unsafe { with(this, edit) })
}

unsafe extern "system" fn set_base_flags(this: u64, index: u32, flags: u32) -> i32 {
    unsafe { edit_base(this, index, |one| one.flags = flags) }
}

unsafe extern "system" fn add_variable(this: u64, index: u32, part: *const VariablePart) -> i32 {
    const AUTOMATIC: i32 = 0x4000_0000;
    if part.is_null() {
        return E_INVALIDARG;
    }
    let run = || unsafe {
        let part = &*part;
        let new = Variable {
            id: if part.id == NIL {
                AUTOMATIC | index as i32
            } else {
                part.id
            },
            name: None,
            kind: read_kind(&part.element.kind, 0)?,
            storage: part.storage,
            place: match part.storage {
                how::CONSTANT => {
                    let value = part.place as *const u8;
                    let value = value.as_ref().ok_or(E_INVALIDARG)?;
                    Place::Constant(Constant::read(value)?)
                }
                _ => Place::Offset(part.place as u32),
            },
            flags: part.flags as u32,
            help: Help::default(),
            custom: Custom::new(),
        };
        with(this, |one| {
            let at = index as usize;
            if at > one.variables.len() {
                return Err(NOT_FOUND);
            }
            one.variables.insert(at, new);
            Ok(())
        })
    };
    status(run())
}

unsafe extern "system" fn set_names(
    this: u64,
    index: u32,
    names: *const *const u16,
    count: u32,
) -> i32 {
    if names.is_null() || count == 0 {
        return E_INVALIDARG;
    }
    let names: Vec<Option<Text>> = (0..count as usize)
        .map(|at| unsafe { text(*names.add(at)) })
        .collect();
    let edit = |one: &mut Type| {
        let found = one.functions.get_mut(index as usize).ok_or(NOT_FOUND)?;
        // The argument set as the value of a property does not need to be given a name.
        if names.len() > found.parameters.len() + 1 {
            return Err(NOT_FOUND);
        }
        let mut names = names.into_iter();
        found.name = names.next().flatten();
        for (parameter, name) in found.parameters.iter_mut().zip(names) {
            parameter.name = name;
        }
        Ok(())
    };
    status(unsafe { with(this, edit) })
}

unsafe extern "system" fn set_variable_name(this: u64, index: u32, name: *const u16) -> i32 {
    unsafe { edit_variable(this, index, |one| one.name = text(name)) }
}

unsafe extern "system" fn set_alias(this: u64, part: *const KindPart) -> i32 {
    if part.is_null() {
        return E_INVALIDARG;
    }
    let run = || unsafe {
        let kind = read_kind(&*part, 0)?;
        with(this, |one| {
            if one.which != which::ALIAS {
                return Err(WRONG_KIND);
            }
            one.alias = Some(kind);
            Ok(())
        })
    };
    status(run())
}

/// Which function of which DLL this is. The name can be a number.
unsafe extern "system" fn set_entry(
    this: u64,
    index: u32,
    library: *const u16,
    name: *const u16,
) -> i32 {
    let library = unsafe { text(library) };
    let entry = match name.addr() >> 16 {
        0 => Entry::Number(name.addr() as u16),
        _ => Entry::Name(unsafe { crate::text(name) }.to_vec()),
    };
    let edit = |one: &mut Type| {
        if one.which != which::MODULE {
            return Err(super::NOT_A_MODULE);
        }
        let found = one.functions.get_mut(index as usize).ok_or(NOT_FOUND)?;
        found.entry = Some(entry);
        match &one.library {
            None => one.library = library,
            // That of the module is that of the first one.
            same if *same == library => {}
            _ => found.library = library,
        }
        Ok(())
    };
    status(unsafe { with(this, edit) })
}

unsafe extern "system" fn set_function_text(this: u64, index: u32, new: *const u16) -> i32 {
    unsafe { edit_function(this, index, |one| one.help.text = text(new)) }
}

unsafe extern "system" fn set_function_topic(this: u64, index: u32, topic: u32) -> i32 {
    unsafe { edit_function(this, index, |one| one.help.topic = topic) }
}

unsafe extern "system" fn set_function_text_number(this: u64, index: u32, number: u32) -> i32 {
    unsafe { edit_function(this, index, |one| one.help.text_number = number) }
}

unsafe extern "system" fn set_variable_text(this: u64, index: u32, new: *const u16) -> i32 {
    unsafe { edit_variable(this, index, |one| one.help.text = text(new)) }
}

unsafe extern "system" fn set_variable_topic(this: u64, index: u32, topic: u32) -> i32 {
    unsafe { edit_variable(this, index, |one| one.help.topic = topic) }
}

unsafe extern "system" fn set_variable_text_number(this: u64, index: u32, number: u32) -> i32 {
    unsafe { edit_variable(this, index, |one| one.help.text_number = number) }
}

/// Removes from a list the one at a place, or all those that meet a condition.
fn take_out<T>(list: &mut Vec<T>, which: impl Fn(usize, &T) -> bool) -> Result<()> {
    let before = list.len();
    let mut at = 0;
    list.retain(|one| {
        at += 1;
        !which(at - 1, one)
    });
    if list.len() == before {
        Err(NOT_FOUND)
    } else {
        Ok(())
    }
}

unsafe extern "system" fn delete_function(this: u64, index: u32) -> i32 {
    let edit = |one: &mut Type| take_out(&mut one.functions, |at, _| at == index as usize);
    status(unsafe { with(this, edit) })
}

unsafe extern "system" fn delete_function_of(this: u64, id: i32, how: u32) -> i32 {
    let edit = |one: &mut Type| {
        take_out(&mut one.functions, |_, one| {
            one.id == id && one.how & how != 0
        })
    };
    status(unsafe { with(this, edit) })
}

unsafe extern "system" fn delete_variable(this: u64, index: u32) -> i32 {
    let edit = |one: &mut Type| take_out(&mut one.variables, |at, _| at == index as usize);
    status(unsafe { with(this, edit) })
}

unsafe extern "system" fn delete_variable_of(this: u64, id: i32) -> i32 {
    let edit = |one: &mut Type| take_out(&mut one.variables, |_, one| one.id == id);
    status(unsafe { with(this, edit) })
}

unsafe extern "system" fn delete_base(this: u64, index: u32) -> i32 {
    let edit = |one: &mut Type| take_out(&mut one.bases, |at, _| at == index as usize);
    status(unsafe { with(this, edit) })
}

// --- Datos propios ---

unsafe fn read_custom(id: *const Id, value: *const u8) -> Result<(Id, Constant)> {
    if id.is_null() || value.is_null() {
        return Err(E_INVALIDARG);
    }
    Ok(unsafe { (*id, Constant::read(value)?) })
}

fn put_custom(data: &mut Custom, new: (Id, Constant)) {
    match data.iter_mut().find(|one| one.0 == new.0) {
        Some(old) => *old = new,
        None => data.push(new),
    }
}

unsafe extern "system" fn set_type_custom(this: u64, id: *const Id, value: *const u8) -> i32 {
    unsafe {
        match read_custom(id, value) {
            Ok(new) => edit_type(this, |one| put_custom(&mut one.custom, new)),
            Err(error) => error,
        }
    }
}

unsafe extern "system" fn set_function_custom(
    this: u64,
    index: u32,
    id: *const Id,
    value: *const u8,
) -> i32 {
    unsafe {
        match read_custom(id, value) {
            Ok(new) => edit_function(this, index, |one| put_custom(&mut one.custom, new)),
            Err(error) => error,
        }
    }
}

unsafe extern "system" fn set_parameter_custom(
    this: u64,
    index: u32,
    parameter: u32,
    id: *const Id,
    value: *const u8,
) -> i32 {
    let run = || unsafe {
        let new = read_custom(id, value)?;
        with(this, |one| {
            let found = one.functions.get_mut(index as usize).ok_or(NOT_FOUND)?;
            let found = found.parameters.get_mut(parameter as usize);
            put_custom(&mut found.ok_or(NOT_FOUND)?.custom, new);
            Ok(())
        })
    };
    status(run())
}

unsafe extern "system" fn set_variable_custom(
    this: u64,
    index: u32,
    id: *const Id,
    value: *const u8,
) -> i32 {
    unsafe {
        match read_custom(id, value) {
            Ok(new) => edit_variable(this, index, |one| put_custom(&mut one.custom, new)),
            Err(error) => error,
        }
    }
}

unsafe extern "system" fn set_base_custom(
    this: u64,
    index: u32,
    id: *const Id,
    value: *const u8,
) -> i32 {
    unsafe {
        match read_custom(id, value) {
            Ok(new) => edit_base(this, index, |one| put_custom(&mut one.custom, new)),
            Err(error) => error,
        }
    }
}

// --- Where each thing ends up ---

unsafe extern "system" fn lay_out(this: u64) -> i32 {
    unsafe {
        let own = making(this);
        status(lay_out_type(own.library, own.index))
    }
}

/// Sets the place of each function in the table and of each field in the structure, and its size.
unsafe fn lay_out_type(owner: u64, index: usize) -> Result<()> {
    unsafe {
        let place = library::Place { owner, index };
        let one = place.get()?;
        let address = address_size(&model(owner));
        let mut new = (*one).clone();
        match one.which {
            which::INTERFACE | which::DISPATCH if one.which != which::DISPATCH || one.is_dual() => {
                let mut table = 0;
                if !one.bases.is_empty() {
                    let types = chain(place)?;
                    let bases = &types[..types.len() - 1];
                    let functions = bases.iter().map(|(_, one)| one.functions.len());
                    table = functions.sum::<usize>() as u32 * address;
                }
                for function in &mut new.functions {
                    function.place = table as u16;
                    table += address;
                }
                new.table_size = table as u16;
            }
            which::RECORD | which::UNION => {
                let whole = arrange(place, &one, one.align.max(1) as u32, address, 0)?;
                new.size = whole.size;
                for (variable, offset) in new.variables.iter_mut().zip(whole.offsets) {
                    if let Place::Offset(own) = &mut variable.place {
                        *own = offset;
                    }
                }
            }
            which::ALIAS => {
                let of = one.alias.as_ref().ok_or(CANNOT_LOAD)?;
                new.size = super::information::measure(owner, of, 0, address)?.0;
            }
            _ => {}
        }
        change(owner, |library| library.types[index] = Arc::new(new));
        Ok(())
    }
}
