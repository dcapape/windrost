//! Las listas de COM (`SAFEARRAY`): cuántas dimensiones tienen, sus límites y sus elementos,
//! que pueden ser números, textos, objetos o `VARIANT`. Las de registros (`VT_RECORD`) no
//! están, porque los describe una biblioteca de tipos.

use crate::object::{add_reference, release};
use crate::variant::{self, VariantCopy, kind};
use crate::{
    E_INVALIDARG, E_OUTOFMEMORY, HeapAlloc, HeapFree, S_OK, SysAllocStringByteLen, SysFreeString,
    SysStringByteLen, VariantClear,
};
use comun::user::process_heap;
use core::ptr;

const BAD_INDEX: i32 = 0x8002_000B_u32 as i32;
const IS_LOCKED: i32 = 0x8002_000D_u32 as i32;
const E_UNEXPECTED: i32 = 0x8000_FFFF_u32 as i32;

/// Quién ha reservado los datos: en estos casos no los suelta `SafeArrayDestroyData`.
const NOT_OWNED: u16 = 1 | 2 | 4;
const FIXED_SIZE: u16 = 0x10;
const HAS_ID: u16 = 0x40;
const HAS_KIND: u16 = 0x80;
const TEXTS: u16 = 0x100;
const UNKNOWNS: u16 = 0x200;
const DISPATCHES: u16 = 0x400;
const VARIANTS: u16 = 0x800;

/// `SAFEARRAYBOUND`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bound {
    count: u32,
    first: i32,
}

/// `SAFEARRAY`. Detrás van los límites de las demás dimensiones, de la última a la primera.
#[repr(C)]
pub struct Array {
    dimensions: u16,
    features: u16,
    element: u32,
    locks: u32,
    data: *mut u8,
    bounds: [Bound; 1],
}

/// Delante va, en los últimos cuatro bytes, el tipo de los elementos o, si son objetos, los
/// dieciséis del identificador de su interfaz.
const BEFORE: usize = 16;

/// Cuántos elementos hay y dónde empiezan.
pub unsafe fn elements(array: *const Array) -> (usize, *const u8) {
    unsafe { (total(bounds(array)).unwrap_or(0), (*array).data) }
}

/// Copia los elementos de una en otra que ya es igual de grande.
pub unsafe extern "system" fn SafeArrayCopyData(source: *mut Array, target: *mut Array) -> i32 {
    unsafe {
        if source.is_null() || target.is_null() {
            return E_INVALIDARG;
        }
        let ((count, from), (other, to)) = (elements(source), elements(target));
        let size = (*source).element as usize;
        if count != other || size != (*target).element as usize {
            return E_INVALIDARG;
        }
        let to = to.cast_mut();
        clear(target, to, count * size);
        for at in (0..count).map(|index| index * size) {
            let status = copy_element(source, from.add(at), to.add(at));
            if status != S_OK {
                return status;
            }
        }
    }
    S_OK
}

/// La interfaz de los objetos de una lista.
pub unsafe extern "system" fn SafeArrayGetIID(array: *const Array, target: *mut [u8; 16]) -> i32 {
    const HAS_INTERFACE: u16 = 0x40;
    unsafe {
        if array.is_null() || target.is_null() || (*array).features & HAS_INTERFACE == 0 {
            return E_INVALIDARG;
        }
        *target = array.cast::<[u8; 16]>().sub(1).read_unaligned();
    }
    S_OK
}

/// Las listas de estructuras descritas en una biblioteca de tipos no se pueden hacer.
pub unsafe extern "system" fn SafeArrayGetRecordInfo(_array: u64, target: *mut u64) -> i32 {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    E_INVALIDARG
}

pub extern "system" fn SafeArraySetRecordInfo(_array: u64, _information: u64) -> i32 {
    E_INVALIDARG
}

/// Lo que ocupa un elemento, si ese tipo puede estar en una lista.
fn element_size(kind: u16) -> Option<u32> {
    Some(match kind {
        kind::I1 | kind::UI1 => 1,
        kind::I2 | kind::UI2 | kind::BOOL => 2,
        kind::I4 | kind::UI4 | kind::R4 | kind::ERROR | kind::INT | kind::UINT => 4,
        kind::I8 | kind::UI8 | kind::R8 | kind::CY | kind::DATE => 8,
        kind::BSTR | kind::UNKNOWN | kind::DISPATCH => 8,
        kind::DECIMAL => 16,
        kind::VARIANT => variant::SIZE as u32,
        _ => return None,
    })
}

fn features(kind: u16) -> u16 {
    match kind {
        kind::BSTR => TEXTS | HAS_KIND,
        kind::UNKNOWN => UNKNOWNS | HAS_ID,
        kind::DISPATCH => DISPATCHES | HAS_ID,
        kind::VARIANT => VARIANTS | HAS_KIND,
        _ => HAS_KIND,
    }
}

unsafe fn allocate(size: usize) -> *mut u8 {
    const ZEROED: u32 = 8;
    unsafe { HeapAlloc(process_heap(), ZEROED, size) }
}

unsafe fn bounds<'a>(array: *const Array) -> &'a [Bound] {
    unsafe {
        let first = (&raw const (*array).bounds).cast();
        core::slice::from_raw_parts(first, (*array).dimensions as usize)
    }
}

fn total(bounds: &[Bound]) -> Option<usize> {
    let mut counts = bounds.iter().map(|bound| bound.count as usize);
    counts.try_fold(1usize, usize::checked_mul)
}

/// Cuántos bytes ocupan todos los elementos.
unsafe fn data_size(array: *const Array) -> Option<usize> {
    unsafe { total(bounds(array))?.checked_mul((*array).element as usize) }
}

/// Copia un elemento en un sitio sin nada que soltar.
unsafe fn copy_element(array: *const Array, source: *const u8, target: *mut u8) -> i32 {
    unsafe {
        let (features, size) = ((*array).features, (*array).element as usize);
        if features & TEXTS != 0 {
            let text = source.cast::<*const u16>().read_unaligned();
            let copy = match text.is_null() {
                true => ptr::null_mut(),
                false => SysAllocStringByteLen(text.cast(), SysStringByteLen(text)),
            };
            if copy.is_null() && !text.is_null() {
                return E_OUTOFMEMORY;
            }
            target.cast::<*mut u16>().write_unaligned(copy);
        } else if features & (UNKNOWNS | DISPATCHES) != 0 {
            let object = source.cast::<u64>().read_unaligned();
            if object != 0 {
                add_reference(object);
            }
            target.cast::<u64>().write_unaligned(object);
        } else if features & VARIANTS != 0 {
            target.write_bytes(0, size);
            return VariantCopy(target, source);
        } else {
            target.copy_from_nonoverlapping(source, size);
        }
    }
    S_OK
}

/// Suelta lo que tengan los elementos de un trozo de los datos y lo deja a cero.
unsafe fn clear(array: *const Array, start: *mut u8, size: usize) {
    unsafe {
        let (features, element) = ((*array).features, (*array).element as usize);
        if features & (TEXTS | UNKNOWNS | DISPATCHES | VARIANTS) != 0 && element != 0 {
            for at in (0..size).step_by(element) {
                let item = start.add(at);
                if features & TEXTS != 0 {
                    SysFreeString(item.cast::<*mut u16>().read_unaligned());
                } else if features & VARIANTS != 0 {
                    VariantClear(item);
                } else {
                    release(item.cast::<u64>().read_unaligned());
                }
            }
        }
        start.write_bytes(0, size);
    }
}

// --- Crear y soltar ---

pub unsafe extern "system" fn SafeArrayAllocDescriptor(
    dimensions: u32,
    target: *mut *mut Array,
) -> i32 {
    if dimensions == 0 || dimensions > u16::MAX as u32 || target.is_null() {
        return E_INVALIDARG;
    }
    let more = (dimensions as usize - 1) * size_of::<Bound>();
    unsafe {
        let block = allocate(BEFORE + size_of::<Array>() + more);
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        let array = block.add(BEFORE).cast::<Array>();
        (*array).dimensions = dimensions as u16;
        *target = array;
    }
    S_OK
}

pub unsafe extern "system" fn SafeArrayAllocDescriptorEx(
    kind: u16,
    dimensions: u32,
    target: *mut *mut Array,
) -> i32 {
    unsafe {
        let status = SafeArrayAllocDescriptor(dimensions, target);
        if status != S_OK {
            return status;
        }
        let array = *target;
        (*array).features = features(kind);
        (*array).element = element_size(kind).unwrap_or(0);
        let before = array.cast::<u8>().sub(BEFORE);
        match kind {
            // `IID_IUnknown` e `IID_IDispatch`, que solo cambian en el primer número.
            kind::UNKNOWN | kind::DISPATCH => {
                let first = if kind == kind::DISPATCH {
                    0x0002_0400
                } else {
                    0
                };
                before.cast::<u32>().write(first);
                before
                    .add(8)
                    .copy_from([0xC0, 0, 0, 0, 0, 0, 0, 0x46].as_ptr(), 8);
            }
            _ => before.add(12).cast::<u32>().write(kind as u32),
        }
    }
    S_OK
}

pub unsafe extern "system" fn SafeArrayAllocData(array: *mut Array) -> i32 {
    if array.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let Some(size) = data_size(array) else {
            return E_OUTOFMEMORY;
        };
        (*array).data = allocate(size);
        if (*array).data.is_null() {
            return E_OUTOFMEMORY;
        }
    }
    S_OK
}

/// Los límites van como los da el programa: de la primera dimensión a la última.
unsafe fn create(kind: u16, given: &[Bound]) -> *mut Array {
    if element_size(kind).is_none() {
        return ptr::null_mut();
    }
    unsafe {
        let mut array = ptr::null_mut();
        if SafeArrayAllocDescriptorEx(kind, given.len() as u32, &mut array) != S_OK {
            return ptr::null_mut();
        }
        let first = (&raw mut (*array).bounds).cast::<Bound>();
        for (at, bound) in given.iter().rev().enumerate() {
            first.add(at).write(*bound);
        }
        if SafeArrayAllocData(array) != S_OK {
            SafeArrayDestroyDescriptor(array);
            return ptr::null_mut();
        }
        array
    }
}

pub unsafe extern "system" fn SafeArrayCreate(
    kind: u16,
    dimensions: u32,
    given: *const Bound,
) -> *mut Array {
    if given.is_null() || dimensions == 0 || dimensions > u16::MAX as u32 {
        return ptr::null_mut();
    }
    unsafe {
        create(
            kind,
            core::slice::from_raw_parts(given, dimensions as usize),
        )
    }
}

/// Lo de más es la interfaz de los objetos, si no es la de siempre.
unsafe fn with_interface(array: *mut Array, id: *const u8) -> *mut Array {
    unsafe {
        if !array.is_null() && !id.is_null() && (*array).features & HAS_ID != 0 {
            let before = array.cast::<u8>().sub(BEFORE);
            before.copy_from_nonoverlapping(id, BEFORE);
        }
    }
    array
}

pub unsafe extern "system" fn SafeArrayCreateEx(
    kind: u16,
    dimensions: u32,
    given: *const Bound,
    extra: *const u8,
) -> *mut Array {
    unsafe { with_interface(SafeArrayCreate(kind, dimensions, given), extra) }
}

pub unsafe extern "system" fn SafeArrayCreateVector(
    kind: u16,
    first: i32,
    count: u32,
) -> *mut Array {
    unsafe { create(kind, &[Bound { count, first }]) }
}

pub unsafe extern "system" fn SafeArrayCreateVectorEx(
    kind: u16,
    first: i32,
    count: u32,
    extra: *const u8,
) -> *mut Array {
    unsafe { with_interface(SafeArrayCreateVector(kind, first, count), extra) }
}

pub unsafe extern "system" fn SafeArrayDestroyDescriptor(array: *mut Array) -> i32 {
    unsafe {
        if array.is_null() {
            return S_OK;
        }
        if (*array).locks != 0 {
            return IS_LOCKED;
        }
        HeapFree(process_heap(), 0, array.cast::<u8>().sub(BEFORE));
    }
    S_OK
}

pub unsafe extern "system" fn SafeArrayDestroyData(array: *mut Array) -> i32 {
    unsafe {
        if array.is_null() {
            return E_INVALIDARG;
        }
        if (*array).locks != 0 {
            return IS_LOCKED;
        }
        if (*array).data.is_null() {
            return S_OK;
        }
        clear(array, (*array).data, data_size(array).unwrap_or(0));
        if (*array).features & NOT_OWNED == 0 {
            HeapFree(process_heap(), 0, (*array).data);
            (*array).data = ptr::null_mut();
        }
    }
    S_OK
}

pub unsafe extern "system" fn SafeArrayDestroy(array: *mut Array) -> i32 {
    unsafe {
        if array.is_null() {
            return S_OK;
        }
        match SafeArrayDestroyData(array) {
            S_OK => SafeArrayDestroyDescriptor(array),
            status => status,
        }
    }
}

pub unsafe extern "system" fn SafeArrayCopy(array: *mut Array, target: *mut *mut Array) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = ptr::null_mut();
        if array.is_null() {
            return S_OK;
        }
        let mut copy = ptr::null_mut();
        let status = SafeArrayAllocDescriptor((*array).dimensions as u32, &mut copy);
        if status != S_OK {
            return status;
        }
        (*copy).features = (*array).features & !(NOT_OWNED | FIXED_SIZE);
        (*copy).element = (*array).element;
        // Una lista hecha por el programa puede no tener nada delante.
        if (*array).features & (HAS_KIND | HAS_ID) != 0 {
            let from = array.cast::<u8>().sub(BEFORE);
            copy.cast::<u8>().sub(BEFORE).copy_from(from, BEFORE);
        }
        let first = (&raw mut (*copy).bounds).cast::<Bound>();
        first.copy_from_nonoverlapping(bounds(array).as_ptr(), bounds(array).len());
        let mut status = SafeArrayAllocData(copy);
        let size = data_size(array).unwrap_or(0);
        if status == S_OK && !(*array).data.is_null() && (*array).element != 0 {
            for at in (0..size).step_by((*array).element as usize) {
                status = copy_element(array, (*array).data.add(at), (*copy).data.add(at));
                if status != S_OK {
                    break;
                }
            }
        }
        if status != S_OK {
            SafeArrayDestroy(copy);
            return status;
        }
        *target = copy;
    }
    S_OK
}

/// Cambia la última dimensión, conservando los elementos que sigan cabiendo.
pub unsafe extern "system" fn SafeArrayRedim(array: *mut Array, new: *const Bound) -> i32 {
    unsafe {
        if array.is_null() || new.is_null() || (*array).features & FIXED_SIZE != 0 {
            return E_INVALIDARG;
        }
        if (*array).locks != 0 {
            return IS_LOCKED;
        }
        let old_size = data_size(array).unwrap_or(0);
        let last = (&raw mut (*array).bounds).cast::<Bound>();
        let before = last.replace(*new);
        let Some(new_size) = data_size(array) else {
            last.write(before);
            return E_OUTOFMEMORY;
        };
        if new_size == old_size {
            return S_OK;
        }
        let data = allocate(new_size);
        if data.is_null() {
            last.write(before);
            return E_OUTOFMEMORY;
        }
        let old = (*array).data;
        if !old.is_null() {
            let kept = old_size.min(new_size);
            clear(array, old.add(kept), old_size - kept);
            // Los demás cambian de sitio, sin copiar lo que tengan.
            data.copy_from_nonoverlapping(old, kept);
            if (*array).features & NOT_OWNED == 0 {
                HeapFree(process_heap(), 0, old);
            }
        }
        (*array).features &= !NOT_OWNED;
        (*array).data = data;
    }
    S_OK
}

// --- Preguntar ---

pub unsafe extern "system" fn SafeArrayGetDim(array: *const Array) -> u32 {
    match array.is_null() {
        true => 0,
        false => unsafe { (*array).dimensions as u32 },
    }
}

pub unsafe extern "system" fn SafeArrayGetElemsize(array: *const Array) -> u32 {
    match array.is_null() {
        true => 0,
        false => unsafe { (*array).element },
    }
}

/// Los límites de una dimensión; la primera es la uno.
unsafe fn dimension(array: *const Array, number: u32) -> Result<Bound, i32> {
    if array.is_null() {
        return Err(E_INVALIDARG);
    }
    let bounds = unsafe { bounds(array) };
    let at = bounds.len().checked_sub(number as usize);
    let found = at.and_then(|at| bounds.get(at));
    found.copied().ok_or(BAD_INDEX)
}

unsafe fn tell(answer: Result<i32, i32>, target: *mut i32) -> i32 {
    match answer {
        _ if target.is_null() => E_INVALIDARG,
        Ok(value) => {
            unsafe { *target = value };
            S_OK
        }
        Err(status) => status,
    }
}

pub unsafe extern "system" fn SafeArrayGetLBound(
    array: *const Array,
    number: u32,
    target: *mut i32,
) -> i32 {
    unsafe { tell(dimension(array, number).map(|bound| bound.first), target) }
}

pub unsafe extern "system" fn SafeArrayGetUBound(
    array: *const Array,
    number: u32,
    target: *mut i32,
) -> i32 {
    let last = |bound: Bound| bound.first.wrapping_add(bound.count as i32).wrapping_sub(1);
    unsafe { tell(dimension(array, number).map(last), target) }
}

pub unsafe extern "system" fn SafeArrayGetVartype(array: *const Array, target: *mut u16) -> i32 {
    if array.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let features = (*array).features;
        *target = if features & HAS_KIND != 0 {
            array.cast::<u16>().sub(2).read()
        } else if features & DISPATCHES != 0 {
            kind::DISPATCH
        } else if features & UNKNOWNS != 0 {
            kind::UNKNOWN
        } else if features & TEXTS != 0 {
            kind::BSTR
        } else if features & VARIANTS != 0 {
            kind::VARIANT
        } else {
            return E_INVALIDARG;
        };
    }
    S_OK
}

// --- Los elementos ---

pub unsafe extern "system" fn SafeArrayLock(array: *mut Array) -> i32 {
    if array.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        if (*array).locks >= u16::MAX as u32 {
            return E_UNEXPECTED;
        }
        (*array).locks += 1;
    }
    S_OK
}

pub unsafe extern "system" fn SafeArrayUnlock(array: *mut Array) -> i32 {
    if array.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        if (*array).locks == 0 {
            return E_UNEXPECTED;
        }
        (*array).locks -= 1;
    }
    S_OK
}

pub unsafe extern "system" fn SafeArrayAccessData(array: *mut Array, target: *mut *mut u8) -> i32 {
    if array.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let status = SafeArrayLock(array);
        *target = match status {
            S_OK => (*array).data,
            _ => ptr::null_mut(),
        };
        status
    }
}

pub unsafe extern "system" fn SafeArrayUnaccessData(array: *mut Array) -> i32 {
    unsafe { SafeArrayUnlock(array) }
}

/// Dónde está un elemento. Los índices van de la primera dimensión, que es la que cambia
/// más deprisa, a la última.
unsafe fn place(array: *const Array, indices: *const i32) -> Result<*mut u8, i32> {
    if array.is_null() || indices.is_null() {
        return Err(E_INVALIDARG);
    }
    unsafe {
        let (mut offset, mut step) = (0, 1);
        for (at, bound) in bounds(array).iter().rev().enumerate() {
            let distance = *indices.add(at) as i64 - bound.first as i64;
            if !(0..bound.count as i64).contains(&distance) {
                return Err(BAD_INDEX);
            }
            offset += distance as usize * step;
            step *= bound.count as usize;
        }
        Ok((*array).data.add(offset * (*array).element as usize))
    }
}

pub unsafe extern "system" fn SafeArrayPtrOfIndex(
    array: *const Array,
    indices: *const i32,
    target: *mut *mut u8,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    match unsafe { place(array, indices) } {
        Ok(place) => {
            unsafe { *target = place };
            S_OK
        }
        Err(status) => status,
    }
}

pub unsafe extern "system" fn SafeArrayGetElement(
    array: *const Array,
    indices: *const i32,
    target: *mut u8,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        match place(array, indices) {
            // Un texto que no está sale vacío, y no nulo.
            Ok(place) if (*array).features & TEXTS != 0 && place.cast::<u64>().read() == 0 => {
                let empty = SysAllocStringByteLen(ptr::null(), 0);
                target.cast::<*mut u16>().write_unaligned(empty);
                if empty.is_null() { E_OUTOFMEMORY } else { S_OK }
            }
            Ok(place) => copy_element(array, place, target),
            Err(status) => status,
        }
    }
}

/// Un texto o un objeto se dan directamente; lo demás, con un puntero.
pub unsafe extern "system" fn SafeArrayPutElement(
    array: *mut Array,
    indices: *const i32,
    value: *const u8,
) -> i32 {
    unsafe {
        let place = match place(array, indices) {
            Ok(place) => place,
            Err(status) => return status,
        };
        let is_direct = (*array).features & (TEXTS | UNKNOWNS | DISPATCHES) != 0;
        if value.is_null() && !is_direct {
            return E_INVALIDARG;
        }
        let source = match is_direct {
            true => (&raw const value).cast(),
            false => value,
        };
        // Primero se copia: puede ser el mismo que se va a soltar.
        let mut new = [0u64; variant::SIZE / 8];
        let new = new.as_mut_ptr().cast::<u8>();
        let status = copy_element(array, source, new);
        if status == S_OK {
            let size = (*array).element as usize;
            clear(array, place, size);
            place.copy_from_nonoverlapping(new, size);
        }
        status
    }
}
