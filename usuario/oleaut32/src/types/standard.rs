//! `CreateStdDispatch`: the `IDispatch` of an object that does not have one, from what its library
//! says about it; and `CreateDispTypeInfo`, to describe an interface without having it.

use super::information::Information;
use super::library::{Place, open};
use super::model::*;
use super::{DISPATCH, E_POINTER, Result, invoke, status};
use crate::object::{Object, Table, UNKNOWN, add_reference, guid, method, release};
use crate::{E_INVALIDARG, S_OK};
use alloc::sync::Arc;

/// An object with two faces: the one kept by the object that carries it inside, which is
/// responsible for its lifetime, and the `IDispatch`, which is one more of that other object's.
struct Standard {
    face: Face,
    /// Whose interfaces they are: the outer one's, if there is one.
    owner: u64,
    object: u64,
    information: u64,
}

#[repr(C)]
struct Face {
    table: *const Table<7>,
    standard: u64,
}

impl Drop for Standard {
    fn drop(&mut self) {
        // SAFETY: it is the reference taken when creating it.
        unsafe { release(self.information) };
    }
}

static INSIDE: Table<3> = Table([
    query_inside as *const (),
    Object::<Standard>::add_reference as *const (),
    Object::<Standard>::release as *const (),
]);

static FACE: Table<7> = Table([
    query_face as *const (),
    add_face as *const (),
    release_face as *const (),
    count as *const (),
    information as *const (),
    ids_of_names as *const (),
    invoke_face as *const (),
]);

pub unsafe extern "system" fn CreateStdDispatch(
    outer: u64,
    object: u64,
    information: u64,
    target: *mut u64,
) -> i32 {
    if object == 0 || information == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        add_reference(information);
        let data = Standard {
            face: Face {
                table: &FACE,
                standard: 0,
            },
            owner: outer,
            object,
            information,
        };
        let new = Object::create(&INSIDE, data);
        let data = &raw mut (*(new as *mut Object<Standard>)).data;
        (*data).face.standard = new;
        if outer == 0 {
            (*data).owner = new;
        }
        *target = new;
    }
    S_OK
}

unsafe extern "system" fn query_inside(this: u64, id: *const u8, target: *mut u64) -> i32 {
    const NO_INTERFACE: i32 = 0x8000_4002_u32 as i32;
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        let data = &Object::<Standard>::at(this).data;
        *target = match guid(id) {
            UNKNOWN => this,
            DISPATCH => &raw const data.face as u64,
            _ => 0,
        };
        if *target == 0 {
            return NO_INTERFACE;
        }
        add_reference(*target);
    }
    S_OK
}

unsafe fn standard<'a>(this: u64) -> &'a Standard {
    // SAFETY: the caller guarantees it: it is the face of one of these objects.
    unsafe { &Object::<Standard>::at((*(this as *const Face)).standard).data }
}

unsafe extern "system" fn query_face(this: u64, id: *const u8, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    unsafe {
        let owner = standard(this).owner;
        method::<Query>(owner, 0)(owner, id, target)
    }
}

unsafe extern "system" fn add_face(this: u64) -> u32 {
    unsafe {
        let owner = standard(this).owner;
        method::<unsafe extern "system" fn(u64) -> u32>(owner, 1)(owner)
    }
}

unsafe extern "system" fn release_face(this: u64) -> u32 {
    unsafe {
        let owner = standard(this).owner;
        method::<unsafe extern "system" fn(u64) -> u32>(owner, 2)(owner)
    }
}

unsafe extern "system" fn count(_this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = 1 };
    S_OK
}

unsafe extern "system" fn information(
    this: u64,
    index: u32,
    _language: u32,
    target: *mut u64,
) -> i32 {
    const BAD_INDEX: i32 = 0x8002_000B_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        if index != 0 {
            return BAD_INDEX;
        }
        *target = standard(this).information;
        add_reference(*target);
    }
    S_OK
}

unsafe extern "system" fn ids_of_names(
    this: u64,
    _id: *const Id,
    names: *const *const u16,
    count: u32,
    _language: u32,
    ids: *mut i32,
) -> i32 {
    unsafe { crate::call::DispGetIDsOfNames(standard(this).information, names, count, ids) }
}

unsafe extern "system" fn invoke_face(
    this: u64,
    member: i32,
    _id: *const Id,
    _language: u32,
    how: u16,
    arguments: *mut invoke::Arguments,
    result: *mut [u64; 3],
    exception: *mut invoke::Exception,
    wrong: *mut u32,
) -> i32 {
    unsafe {
        let own = standard(this);
        crate::call::DispInvoke(
            own.object,
            own.information,
            member,
            how,
            arguments as u64,
            result as u64,
            exception as u64,
            wrong as u64,
        )
    }
}

// --- Interfaces descritas a mano ---

/// `PARAMDATA`.
#[repr(C)]
struct ParameterData {
    name: *const u16,
    kind: u16,
}

/// `METHODDATA`.
#[repr(C)]
struct MethodData {
    name: *const u16,
    parameters: *const ParameterData,
    id: i32,
    /// Its place in the table.
    index: u32,
    convention: u32,
    count: u32,
    how: u16,
    returns: u16,
}

/// `INTERFACEDATA`.
#[repr(C)]
pub struct InterfaceData {
    methods: *const MethodData,
    count: u32,
}

/// The type of a piece of data given only by its number.
fn plain(kind: u16) -> Kind {
    use crate::variant::kind::{ARRAY, BY_REFERENCE};
    if kind & BY_REFERENCE != 0 {
        return Kind::Pointer(alloc::boxed::Box::new(plain(kind & !BY_REFERENCE)));
    }
    match kind & ARRAY {
        0 if kind == 0 => Kind::Simple(only::VOID),
        0 => Kind::Simple(kind),
        _ => Kind::List(alloc::boxed::Box::new(Kind::Simple(kind & !ARRAY))),
    }
}

pub unsafe extern "system" fn CreateDispTypeInfo(
    data: *const InterfaceData,
    language: u32,
    target: *mut u64,
) -> i32 {
    const IN: u16 = 1;
    const VIRTUAL: u32 = 0;
    if data.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    let run = || -> Result<()> {
        // SAFETY: the caller guarantees it: the lists have the length they say.
        unsafe {
            *target = 0;
            let mut one = Type::new(Text::new(), which::DISPATCH);
            one.size = 8;
            one.id = NO_ID;
            for at in 0..(*data).count as usize {
                let method = &*(*data).methods.add(at);
                let parameters = (0..method.count as usize).map(|at| {
                    let parameter = &*method.parameters.add(at);
                    Parameter {
                        name: Some(crate::text(parameter.name).to_vec()),
                        kind: plain(parameter.kind),
                        flags: IN,
                        default: None,
                        custom: Custom::new(),
                    }
                });
                one.functions.push(Function {
                    id: method.id,
                    name: Some(crate::text(method.name).to_vec()),
                    kind: VIRTUAL,
                    how: method.how as u32,
                    convention: method.convention,
                    returns: plain(method.returns),
                    parameters: parameters.collect(),
                    optional: 0,
                    place: (method.index * 8) as u16,
                    flags: 0,
                    help: Help::default(),
                    library: None,
                    entry: None,
                    custom: Custom::new(),
                });
            }
            let mut library = Library::new(SYSTEM_64);
            library.language = language;
            library.types.push(Arc::new(one));
            let owner = open(library, Text::new());
            *target = Information::create(Place { owner, index: 0 }, false);
            release(owner);
        }
        Ok(())
    };
    status(run())
}
