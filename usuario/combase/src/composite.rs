//! Nombres hechos de otros (`CreateGenericComposite`), y encontrar un objeto por su nombre
//! escrito (`MkParseDisplayName`).

use crate::moniker::{
    self, CreateBindCtx, CreateFileMoniker, GetRunningObjectTable, Kind, Name, not_done, text,
};
use crate::object::{Object, Table, add_reference, interface, method, query, release};
use crate::{CoTaskMemAlloc, CoTaskMemFree, E_INVALIDARG, Guid, S_FALSE, S_OK, class};
use alloc::string::String;
use alloc::vec::Vec;

const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const SYNTAX: i32 = 0x8004_01E4_u32 as i32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileAttributesW(path: *const u16) -> u32;
}

/// Del primero al último, cada uno con su referencia. Siempre hay al menos dos, y ninguno
/// es a su vez uno de estos.
type Composite = Object<moniker::List>;

static COMPOSITE: Table<23> = Table([
    composite_query as *const (),
    Composite::add_reference as *const (),
    Composite::release as *const (),
    composite_class as *const (),
    composite_is_dirty as *const (),
    not_done as *const (), // leerlo
    not_done as *const (), // guardarlo
    not_done as *const (), // lo que ocuparía
    composite_bind as *const (),
    composite_storage as *const (),
    composite_reduce as *const (),
    compose as *const (),
    composite_parts as *const (),
    composite_is_equal as *const (),
    composite_hash as *const (),
    composite_is_running as *const (),
    composite_changed as *const (),
    not_done as *const (), // su inverso
    not_done as *const (), // lo que comparte con otro
    not_done as *const (), // cómo se llega a otro
    composite_show as *const (),
    not_done as *const (), // leerlo de un texto
    composite_is_system as *const (),
]);

/// Los nombres de los que está hecho uno, sin contar referencias.
unsafe fn parts(name: &u64) -> &[u64] {
    // SAFETY: lo garantiza quien llama: es un objeto.
    unsafe {
        match *(*name as *const *const ()) == (&raw const COMPOSITE).cast() {
            true => &Composite::at(*name).data.0,
            false => core::slice::from_ref(name),
        }
    }
}

/// `MKSYS`: de qué clase es de las de Windows.
unsafe fn system_kind(name: u64) -> u32 {
    type IsSystem = unsafe extern "system" fn(u64, *mut u32) -> i32;
    let mut kind = 0;
    // SAFETY: lo garantiza quien llama.
    unsafe { method::<IsSystem>(name, 22)(name, &mut kind) };
    kind
}

/// Los junta. Uno que anula se lleva al que tenga delante.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateGenericComposite(
    first: u64,
    rest: u64,
    target: *mut u64,
) -> i32 {
    const ANTI: u32 = 3;
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut all: Vec<u64> = Vec::new();
        let given = [first, rest];
        let names = given.iter().filter(|name| **name != 0);
        for &name in names.flat_map(|name| parts(name)) {
            let is_anti = system_kind(name) == ANTI;
            match all.last() {
                Some(&last) if is_anti && system_kind(last) != ANTI => drop(all.pop()),
                _ => all.push(name),
            }
        }
        *target = match all[..] {
            [] => 0,
            [one] => {
                add_reference(one);
                one
            }
            _ => Composite::create(&COMPOSITE, moniker::List::copy(&all)),
        };
    }
    S_OK
}

/// El de poner otro detrás, para todas las clases de aquí.
pub unsafe extern "system" fn compose(
    this: u64,
    right: u64,
    only_if_simple: i32,
    target: *mut u64,
) -> i32 {
    const NEEDS_GENERIC: i32 = 0x8004_01E2_u32 as i32;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        if only_if_simple != 0 && right != 0 {
            return NEEDS_GENERIC;
        }
        CreateGenericComposite(this, right, target)
    }
}

unsafe extern "system" fn composite_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { query(this, id, target, &moniker::INTERFACES) }
}

unsafe extern "system" fn composite_class(_: u64, target: *mut Guid) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = interface(0x309).into() };
    S_OK
}

extern "system" fn composite_is_dirty(_: u64) -> i32 {
    S_FALSE
}

/// Todos menos el último, y él, con una referencia más cada uno.
unsafe fn split(this: u64) -> (u64, u64) {
    // SAFETY: lo garantiza quien llama: hay al menos dos.
    unsafe {
        let all = &Composite::at(this).data.0;
        let (last, left) = all.split_last().unwrap_unchecked();
        add_reference(*last);
        let left = match left {
            [one] => {
                add_reference(*one);
                *one
            }
            left => Composite::create(&COMPOSITE, moniker::List::copy(left)),
        };
        (left, *last)
    }
}

type Bind = unsafe extern "system" fn(u64, u64, u64, *const u8, *mut u64) -> i32;

/// Lo encuentra el último, sabiendo lo que tiene a la izquierda.
unsafe fn bind_last(
    this: u64,
    context: u64,
    before: u64,
    id: *const u8,
    target: *mut u64,
    which: usize,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        let (left, last) = split(this);
        let mut whole = 0;
        let mut status = CreateGenericComposite(before, left, &mut whole);
        if status == S_OK {
            status = method::<Bind>(last, which)(last, context, whole, id, target);
        }
        release(whole);
        release(left);
        release(last);
        status
    }
}

unsafe extern "system" fn composite_bind(
    this: u64,
    context: u64,
    before: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    type Find = unsafe extern "system" fn(u64, u64, *mut u64) -> i32;
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        // Puede estar en marcha con el nombre entero.
        let (mut table, mut object) = (0, 0);
        GetRunningObjectTable(0, &mut table);
        if before == 0 && method::<Find>(table, 6)(table, this, &mut object) == S_OK {
            let status = method::<Query>(object, 0)(object, id, target);
            release(object);
            return status;
        }
        bind_last(this, context, before, id, target, 8)
    }
}

unsafe extern "system" fn composite_storage(
    this: u64,
    context: u64,
    before: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { bind_last(this, context, before, id, target, 9) }
}

/// Ya está lo más corto que se puede.
unsafe extern "system" fn composite_reduce(
    this: u64,
    _context: u64,
    _how: u32,
    _left: *mut u64,
    target: *mut u64,
) -> i32 {
    const REDUCED_TO_SELF: i32 = 0x0004_01E2;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        add_reference(this);
        *target = this;
    }
    REDUCED_TO_SELF
}

unsafe extern "system" fn composite_parts(this: u64, forward: i32, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut all = Composite::at(this).data.0.clone();
        if forward == 0 {
            all.reverse();
        }
        *target = moniker::walk(moniker::List::copy(&all));
    }
    S_OK
}

unsafe extern "system" fn composite_is_equal(this: u64, other: u64) -> i32 {
    type IsEqual = unsafe extern "system" fn(u64, u64) -> i32;
    if other == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let (own, others) = (&Composite::at(this).data.0, parts(&other));
        let mut pairs = own.iter().zip(others);
        let same = own.len() == others.len()
            && pairs.all(|(&one, &other)| method::<IsEqual>(one, 13)(one, other) == S_OK);
        if same { S_OK } else { S_FALSE }
    }
}

unsafe extern "system" fn composite_hash(this: u64, target: *mut u32) -> i32 {
    type Hash = unsafe extern "system" fn(u64, *mut u32) -> i32;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut all = 0;
        for &part in &Composite::at(this).data.0 {
            let mut hash = 0;
            method::<Hash>(part, 14)(part, &mut hash);
            all ^= hash;
        }
        *target = all;
    }
    S_OK
}

unsafe extern "system" fn composite_is_running(this: u64, _: u64, _: u64, _: u64) -> i32 {
    type Is = unsafe extern "system" fn(u64, u64) -> i32;
    let mut table = 0;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        GetRunningObjectTable(0, &mut table);
        method::<Is>(table, 5)(table, this)
    }
}

unsafe extern "system" fn composite_changed(this: u64, _: u64, _: u64, target: *mut u64) -> i32 {
    type Changed = unsafe extern "system" fn(u64, u64, *mut u64) -> i32;
    let mut table = 0;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        GetRunningObjectTable(0, &mut table);
        method::<Changed>(table, 8)(table, this, target)
    }
}

/// Los de todos, uno detrás de otro.
unsafe extern "system" fn composite_show(
    this: u64,
    context: u64,
    _left: u64,
    target: *mut *mut u16,
) -> i32 {
    type Show = unsafe extern "system" fn(u64, u64, u64, *mut *mut u16) -> i32;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = core::ptr::null_mut();
        let mut all = Vec::new();
        for &part in &Composite::at(this).data.0 {
            let mut shown = core::ptr::null_mut();
            let status = method::<Show>(part, 20)(part, context, 0, &mut shown);
            if status != S_OK {
                return status;
            }
            all.extend(text(shown));
            CoTaskMemFree(shown.cast());
        }
        all.push(0);
        let copy = CoTaskMemAlloc(all.len() * 2).cast::<u16>();
        if copy.is_null() {
            return E_OUTOFMEMORY;
        }
        copy.copy_from_nonoverlapping(all.as_ptr(), all.len());
        *target = copy;
    }
    S_OK
}

unsafe extern "system" fn composite_is_system(_: u64, target: *mut u32) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 1 };
    S_OK
}

// --- Los demás ---

/// El de una clase, con el que se consigue su fábrica.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateClassMoniker(id: *const Guid, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        // `clsid:` y el identificador sin sus llaves.
        let written = crate::guid_text(&*id);
        let mut shown: Vec<u16> = "clsid:".encode_utf16().collect();
        shown.extend(&written[1..written.len() - 2]);
        shown.push(b':' as u16);
        *target = Name::create(Kind::Class(*id), shown);
    }
    S_OK
}

/// El que anula al que tenga delante.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateAntiMoniker(target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = Name::create(Kind::Anti, "\\..".encode_utf16().collect()) };
    S_OK
}

/// Uno que es el propio objeto. Los programas los usan para pasarlo por donde se pide un
/// nombre, y aquí no hay ningún sitio así.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePointerMoniker(_object: u64, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// Se entienden una clase, `clsid:…`, y un archivo que exista.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MkParseDisplayName(
    _context: u64,
    shown: *const u16,
    eaten: *mut u32,
    target: *mut u64,
) -> i32 {
    const MISSING: u32 = u32::MAX;
    const PREFIX: usize = 6;
    if shown.is_null() || eaten.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        (*eaten, *target) = (0, 0);
        let units = text(shown);
        let start = String::from_utf16_lossy(&units[..units.len().min(PREFIX)]);
        if start.eq_ignore_ascii_case("clsid:") {
            let rest = units[PREFIX..].split(|&unit| unit == b':' as u16).next();
            let rest = rest.unwrap_or_default();
            let with_braces = [&[b'{' as u16], rest, &[b'}' as u16]].concat();
            let Some(id) = class::parse(rest).or_else(|| class::parse(&with_braces)) else {
                return SYNTAX;
            };
            *eaten = units.len().min(PREFIX + rest.len() + 1) as u32;
            return CreateClassMoniker(&id, target);
        }
        if GetFileAttributesW(shown) == MISSING {
            return SYNTAX;
        }
        *eaten = units.len() as u32;
        CreateFileMoniker(shown, target)
    }
}

/// El objeto de un nombre.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BindMoniker(
    name: u64,
    _options: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if name == 0 || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        let mut context = 0;
        let status = CreateBindCtx(0, &mut context);
        if status != S_OK {
            return status;
        }
        let status = method::<Bind>(name, 8)(name, context, 0, id, target);
        release(context);
        status
    }
}

/// Un objeto por su nombre escrito. Los de pedir permisos, como `Elevation:…`, no se
/// entienden.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetObject(
    shown: *const u16,
    _options: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if shown.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = 0;
        let (mut eaten, mut name) = (0, 0);
        let status = MkParseDisplayName(0, shown, &mut eaten, &mut name);
        if status != S_OK {
            return status;
        }
        let status = BindMoniker(name, 0, id, target);
        release(name);
        status
    }
}
