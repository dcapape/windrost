//! Memoria y listas que usan muchos programas, casi siempre por su número: `DPA` guarda
//! punteros y `DSA`, elementos de un tamaño fijo.

use crate::base::{read_text, sorted};
use crate::native::*;
use crate::{Bool, FALSE, TRUE};
use alloc::boxed::Box;
use alloc::vec::Vec;

const ZERO: u32 = 0x40;
const MOVEABLE: u32 = 2;

// Memoria.

extern "system" fn Alloc(size: u32) -> *mut u8 {
    // SAFETY: solo pide memoria.
    unsafe { LocalAlloc(ZERO, size as usize) }
}

unsafe extern "system" fn ReAlloc(block: *mut u8, size: u32) -> *mut u8 {
    match block.is_null() {
        true => Alloc(size),
        false => unsafe { LocalReAlloc(block, size as usize, ZERO | MOVEABLE) },
    }
}

unsafe extern "system" fn Free(block: *mut u8) -> Bool {
    (block.is_null() || unsafe { LocalFree(block) } == 0) as Bool
}

unsafe extern "system" fn GetSize(block: *mut u8) -> usize {
    unsafe { LocalSize(block) }
}

// Textos.

/// Copia un texto en lo que quepa. Sin sitio, dice cuánto hace falta.
unsafe extern "system" fn Str_GetPtrW(text: u64, target: *mut u16, room: i32) -> i32 {
    unsafe {
        let mut text = read_text(text, false);
        text.push(0);
        if target.is_null() || room <= 0 {
            return text.len() as i32;
        }
        let count = text.len().min(room as usize);
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        *target.add(count - 1) = 0;
        count as i32
    }
}

unsafe extern "system" fn Str_GetPtrA(text: *const u8, target: *mut u8, room: i32) -> i32 {
    unsafe {
        let text = match text.is_null() {
            true => c"",
            false => core::ffi::CStr::from_ptr(text.cast()),
        };
        let text = text.to_bytes_with_nul();
        if target.is_null() || room <= 0 {
            return text.len() as i32;
        }
        let count = text.len().min(room as usize);
        target.copy_from_nonoverlapping(text.as_ptr(), count);
        *target.add(count - 1) = 0;
        count as i32
    }
}

/// Cambia un texto guardado por una copia de otro.
unsafe fn set_text<T: Copy>(place: *mut *mut T, text: Option<&[T]>) -> Bool {
    unsafe {
        let copy = match text {
            None => core::ptr::null_mut(),
            Some(text) => {
                let copy = Alloc(size_of_val(text) as u32).cast::<T>();
                if copy.is_null() {
                    return FALSE;
                }
                copy.copy_from_nonoverlapping(text.as_ptr(), text.len());
                copy
            }
        };
        Free((*place).cast());
        *place = copy;
        TRUE
    }
}

unsafe extern "system" fn Str_SetPtrW(place: *mut *mut u16, text: u64) -> Bool {
    unsafe {
        let mut copy = read_text(text, false);
        copy.push(0);
        set_text(place, (text != 0).then_some(copy.as_slice()))
    }
}

unsafe extern "system" fn Str_SetPtrA(place: *mut *mut u8, text: *const u8) -> Bool {
    unsafe {
        if text.is_null() {
            return set_text(place, None);
        }
        let text = core::ffi::CStr::from_ptr(text.cast()).to_bytes_with_nul();
        set_text(place, Some(text))
    }
}

// Listas de punteros.

/// Los programas leen los dos primeros campos sin preguntar.
#[repr(C)]
pub struct Pointers {
    count: i32,
    items: *mut u64,
    list: Vec<u64>,
}

type Order = unsafe extern "system" fn(u64, u64, u64) -> i32;
type Visit = unsafe extern "system" fn(u64, u64) -> i32;

impl Pointers {
    /// Deja los campos que se leen desde fuera como la lista.
    fn sync(&mut self) {
        self.count = self.list.len() as i32;
        self.items = self.list.as_mut_ptr();
    }

    /// Los que hay, para recorrerlos aunque quien los recibe cambie la lista.
    ///
    /// # Safety
    ///
    /// Tiene que ser una lista.
    pub unsafe fn items(list: *const Self) -> Vec<u64> {
        // SAFETY: lo garantiza quien llama.
        unsafe { Self::open(list) }.map_or(Vec::new(), |list| list.list.clone())
    }

    /// La lista para usarla. Los programas quitan los últimos bajando ellos mismos la cuenta.
    unsafe fn open<'a>(list: *const Self) -> Option<&'a mut Self> {
        let list = unsafe { list.cast_mut().as_mut() }?;
        list.list.truncate(list.count.max(0) as usize);
        Some(list)
    }
}

pub extern "system" fn DPA_Create(_: i32) -> *mut Pointers {
    let mut new = Box::new(Pointers {
        count: 0,
        items: core::ptr::null_mut(),
        list: Vec::new(),
    });
    new.sync();
    Box::into_raw(new)
}

extern "system" fn DPA_CreateEx(grow: i32, _: u64) -> *mut Pointers {
    DPA_Create(grow)
}

unsafe extern "system" fn DPA_Destroy(list: *mut Pointers) -> Bool {
    if !list.is_null() {
        drop(unsafe { Box::from_raw(list) });
    }
    TRUE
}

unsafe extern "system" fn DPA_Grow(list: *mut Pointers, count: i32) -> Bool {
    let Some(list) = (unsafe { Pointers::open(list) }) else {
        return FALSE;
    };
    list.list
        .reserve((count.max(0) as usize).saturating_sub(list.list.len()));
    list.sync();
    TRUE
}

unsafe extern "system" fn DPA_Clone(list: *const Pointers, target: *mut Pointers) -> *mut Pointers {
    unsafe {
        if list.is_null() {
            return core::ptr::null_mut();
        }
        let target = match target.is_null() {
            true => DPA_Create(0),
            false => target,
        };
        Pointers::open(list);
        (*target).list = (*list).list.clone();
        (*target).sync();
        target
    }
}

unsafe extern "system" fn DPA_GetPtr(list: *const Pointers, at: i64) -> u64 {
    let Some(list) = (unsafe { Pointers::open(list) }) else {
        return 0;
    };
    let item = usize::try_from(at).ok().and_then(|at| list.list.get(at));
    item.copied().unwrap_or(0)
}

unsafe extern "system" fn DPA_GetPtrIndex(list: *const Pointers, item: u64) -> i32 {
    let Some(list) = (unsafe { Pointers::open(list) }) else {
        return -1;
    };
    let found = list.list.iter().position(|&other| other == item);
    found.map_or(-1, |at| at as i32)
}

pub unsafe extern "system" fn DPA_InsertPtr(list: *mut Pointers, at: i32, item: u64) -> i32 {
    let Some(list) = (unsafe { Pointers::open(list) }) else {
        return -1;
    };
    if at < 0 {
        return -1;
    }
    let at = (at as usize).min(list.list.len());
    list.list.insert(at, item);
    list.sync();
    at as i32
}

unsafe extern "system" fn DPA_SetPtr(list: *mut Pointers, at: i32, item: u64) -> Bool {
    let Some(list) = (unsafe { Pointers::open(list) }) else {
        return FALSE;
    };
    let Ok(at) = usize::try_from(at) else {
        return FALSE;
    };
    if at >= list.list.len() {
        list.list.resize(at + 1, 0);
    }
    list.list[at] = item;
    list.sync();
    TRUE
}

unsafe extern "system" fn DPA_DeletePtr(list: *mut Pointers, at: i32) -> u64 {
    let Some(list) = (unsafe { Pointers::open(list) }) else {
        return 0;
    };
    match usize::try_from(at) {
        Ok(at) if at < list.list.len() => {
            let item = list.list.remove(at);
            list.sync();
            item
        }
        _ => 0,
    }
}

unsafe extern "system" fn DPA_DeleteAllPtrs(list: *mut Pointers) -> Bool {
    let Some(list) = (unsafe { Pointers::open(list) }) else {
        return FALSE;
    };
    list.list.clear();
    list.sync();
    TRUE
}

unsafe extern "system" fn DPA_Sort(list: *mut Pointers, order: Order, data: u64) -> Bool {
    let Some(list) = (unsafe { Pointers::open(list) }) else {
        return FALSE;
    };
    let old = list.list.clone();
    let compare = |one: usize, two: usize| unsafe { order(old[one], old[two], data) };
    let places = sorted(old.len(), compare);
    list.list = places.into_iter().map(|at| old[at]).collect();
    list.sync();
    TRUE
}

unsafe extern "system" fn DPA_Search(
    list: *const Pointers,
    wanted: u64,
    start: i32,
    order: Order,
    data: u64,
    options: u32,
) -> i32 {
    const SORTED: u32 = 1;
    const INSERT_BEFORE: u32 = 2;
    const INSERT_AFTER: u32 = 4;
    let Some(list) = (unsafe { Pointers::open(list) }) else {
        return -1;
    };
    let compare = |item: u64| unsafe { order(wanted, item, data) };
    if options & SORTED == 0 {
        let start = start.max(0) as usize;
        let found = (start..list.list.len()).find(|&at| compare(list.list[at]) == 0);
        return found.map_or(-1, |at| at as i32);
    }
    // La primera que no va delante de la que se busca.
    let at = list.list.partition_point(|&item| compare(item) > 0);
    let is_same = list.list.get(at).is_some_and(|&item| compare(item) == 0);
    match is_same || options & (INSERT_BEFORE | INSERT_AFTER) != 0 {
        true => at as i32,
        false => -1,
    }
}

unsafe extern "system" fn DPA_EnumCallback(list: *const Pointers, visit: Visit, data: u64) {
    let mut at = 0;
    unsafe {
        while !list.is_null() && at < (*list).list.len() {
            if visit((&(*list).list)[at], data) == 0 {
                return;
            }
            at += 1;
        }
    }
}

unsafe extern "system" fn DPA_DestroyCallback(list: *mut Pointers, visit: Visit, data: u64) {
    unsafe {
        DPA_EnumCallback(list, visit, data);
        DPA_Destroy(list);
    }
}

unsafe extern "system" fn DPA_GetSize(list: *const Pointers) -> u64 {
    match unsafe { Pointers::open(list) } {
        Some(list) => (size_of::<Pointers>() + list.list.capacity() * 8) as u64,
        None => 0,
    }
}

/// Junta dos listas en la primera.
unsafe extern "system" fn DPA_Merge(
    target: *mut Pointers,
    source: *mut Pointers,
    options: u32,
    order: Order,
    merge: unsafe extern "system" fn(u32, u64, u64, u64) -> u64,
    data: u64,
) -> Bool {
    const SORTED: u32 = 1;
    /// Se quedan todos los de las dos, o solo los que están en las dos.
    const UNION: u32 = 4;
    const INTERSECT: u32 = 8;
    const MERGE: u32 = 1;
    const DELETE: u32 = 2;
    const INSERT: u32 = 3;
    unsafe {
        if target.is_null() || source.is_null() {
            return FALSE;
        }
        Pointers::open(target);
        Pointers::open(source);
        if options & SORTED == 0 {
            DPA_Sort(target, order, data);
            DPA_Sort(source, order, data);
        }
        let (old, new) = (core::mem::take(&mut (*target).list), (*source).list.clone());
        // Desde el final, como Windows: se nota en los avisos y, al quedarse con los comunes,
        // en que no se quitan los que van antes que todos los de la segunda.
        let (mut one, mut two) = (
            old.into_iter().rev().peekable(),
            new.into_iter().rev().peekable(),
        );
        let mut merged = Vec::new();
        loop {
            let which = match (one.peek(), two.peek()) {
                (None, None) => break,
                (Some(_), None) => {
                    merged.extend(one);
                    break;
                }
                (None, Some(_)) => -1,
                (Some(&one), Some(&two)) => order(one, two, data),
            };
            if which == 0 {
                if let (Some(one), Some(two)) = (one.next(), two.next()) {
                    merged.push(merge(MERGE, one, two, data));
                }
            } else if which > 0 {
                match one.next() {
                    Some(item) if options & INTERSECT != 0 => {
                        merge(DELETE, item, 0, data);
                    }
                    item => merged.extend(item),
                }
            } else if let Some(item) = two.next()
                && options & UNION != 0
            {
                merged.push(merge(INSERT, item, 0, data));
            }
        }
        merged.reverse();
        (*target).list = merged;
        (*target).sync();
        TRUE
    }
}

// Listas de elementos.

/// También aquí los programas leen la cuenta sin preguntar.
#[repr(C)]
pub struct Items {
    count: i32,
    size: usize,
    /// En palabras de 8 bytes, para que cualquier elemento quede alineado.
    data: Vec<u64>,
}

impl Items {
    /// Dónde está un elemento, que puede ser el que va detrás del último.
    fn address(&self, at: usize) -> *mut u8 {
        // SAFETY: `make_room` se ocupa de que quepan todos.
        unsafe {
            self.data
                .as_ptr()
                .cast::<u8>()
                .cast_mut()
                .add(at * self.size)
        }
    }

    fn make_room(&mut self, count: usize) {
        let words = (count * self.size).div_ceil(8);
        if self.data.len() < words {
            self.data.resize(words.max(self.data.len() * 2), 0);
        }
    }

    fn has(&self, at: i32) -> bool {
        at >= 0 && at < self.count
    }
}

extern "system" fn DSA_Create(size: i32, _: i32) -> *mut Items {
    if size <= 0 {
        return core::ptr::null_mut();
    }
    Box::into_raw(Box::new(Items {
        count: 0,
        size: size as usize,
        data: Vec::new(),
    }))
}

unsafe extern "system" fn DSA_Destroy(list: *mut Items) -> Bool {
    if !list.is_null() {
        drop(unsafe { Box::from_raw(list) });
    }
    TRUE
}

unsafe extern "system" fn DSA_GetItemPtr(list: *const Items, at: i32) -> *mut u8 {
    match unsafe { list.as_ref() } {
        Some(list) if list.has(at) => list.address(at as usize),
        _ => core::ptr::null_mut(),
    }
}

unsafe extern "system" fn DSA_GetItem(list: *const Items, at: i32, target: *mut u8) -> Bool {
    unsafe {
        let item = DSA_GetItemPtr(list, at);
        if item.is_null() {
            return FALSE;
        }
        target.copy_from(item, (*list).size);
    }
    TRUE
}

unsafe extern "system" fn DSA_InsertItem(list: *mut Items, at: i32, item: *const u8) -> i32 {
    let Some(list) = (unsafe { list.as_mut() }) else {
        return -1;
    };
    if at < 0 {
        return -1;
    }
    let (count, at) = (list.count as usize, at.min(list.count) as usize);
    list.make_room(count + 1);
    unsafe {
        let place = list.address(at);
        place.copy_to(list.address(at + 1), (count - at) * list.size);
        place.copy_from(item, list.size);
    }
    list.count += 1;
    at as i32
}

unsafe extern "system" fn DSA_SetItem(list: *mut Items, at: i32, item: *const u8) -> Bool {
    let Some(list) = (unsafe { list.as_mut() }) else {
        return FALSE;
    };
    if at < 0 {
        return FALSE;
    }
    list.make_room(at as usize + 1);
    list.count = list.count.max(at + 1);
    unsafe { list.address(at as usize).copy_from(item, list.size) };
    TRUE
}

unsafe extern "system" fn DSA_DeleteItem(list: *mut Items, at: i32) -> Bool {
    let Some(list) = (unsafe { list.as_mut() }) else {
        return FALSE;
    };
    if !list.has(at) {
        return FALSE;
    }
    let (count, at) = (list.count as usize, at as usize);
    unsafe {
        let next = list.address(at + 1);
        next.copy_to(list.address(at), (count - at - 1) * list.size);
    }
    list.count -= 1;
    TRUE
}

unsafe extern "system" fn DSA_DeleteAllItems(list: *mut Items) -> Bool {
    let Some(list) = (unsafe { list.as_mut() }) else {
        return FALSE;
    };
    list.count = 0;
    TRUE
}

unsafe extern "system" fn DSA_EnumCallback(list: *const Items, visit: Visit, data: u64) {
    let mut at = 0;
    loop {
        let item = unsafe { DSA_GetItemPtr(list, at) };
        if item.is_null() || unsafe { visit(item as u64, data) } == 0 {
            return;
        }
        at += 1;
    }
}

unsafe extern "system" fn DSA_DestroyCallback(list: *mut Items, visit: Visit, data: u64) {
    unsafe {
        DSA_EnumCallback(list, visit, data);
        DSA_Destroy(list);
    }
}

unsafe extern "system" fn DSA_Clone(list: *const Items) -> *mut Items {
    match unsafe { list.as_ref() } {
        Some(list) => Box::into_raw(Box::new(Items {
            count: list.count,
            size: list.size,
            data: list.data.clone(),
        })),
        None => core::ptr::null_mut(),
    }
}

unsafe extern "system" fn DSA_GetSize(list: *const Items) -> u64 {
    match unsafe { list.as_ref() } {
        Some(list) => (size_of::<Items>() + list.data.len() * 8) as u64,
        None => 0,
    }
}

unsafe extern "system" fn DSA_Sort(list: *mut Items, order: Order, data: u64) -> Bool {
    let Some(list) = (unsafe { list.as_mut() }) else {
        return FALSE;
    };
    let address = |at: usize| list.address(at) as u64;
    let compare = |one: usize, two: usize| unsafe { order(address(one), address(two), data) };
    let places = sorted(list.count as usize, compare);
    let old = Items {
        count: list.count,
        size: list.size,
        data: list.data.clone(),
    };
    for (to, &from) in places.iter().enumerate() {
        unsafe { list.address(to).copy_from(old.address(from), old.size) };
    }
    TRUE
}

/// Vigila cuándo sale el ratón. Ya lo hace `user32`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn _TrackMouseEvent(track: *mut Track) -> Bool {
    unsafe { TrackMouseEvent(track) }
}

/// Avisa a otra ventana como lo haría un control.
unsafe extern "system" fn SendNotify(target: u64, from: u64, code: i32, data: u64) -> u64 {
    use crate::base::{Header, notify_to};
    unsafe {
        let mut empty = Header::default();
        let data = match data {
            0 => &mut empty,
            data => &mut *(data as *mut Header),
        };
        let target = match target {
            0 => GetParent(from),
            target => target,
        };
        notify_to(target, from, code, data)
    }
}

/// Las listas de lo último usado, que aquí están siempre vacías.
extern "system" fn CreateMRUListW(_: u64) -> u64 {
    0
}

extern "system" fn AddMRUStringW(_: u64, _: u64) -> i32 {
    -1
}

extern "system" fn EnumMRUListW(_: u64, _: i32, _: u64, _: u32) -> i32 {
    -1
}

extern "system" fn FreeMRUList(_: u64) -> Bool {
    TRUE
}

comun::numbered! {
    DPA_Merge: DPA_Merge = 11;
    Alloc: Alloc = 71;
    ReAlloc: ReAlloc = 72;
    Free: Free = 73;
    GetSize: GetSize = 74;
    FreeMRUList: FreeMRUList = 152;
    Str_GetPtrA: Str_GetPtrA = 233;
    Str_SetPtrA: Str_SetPtrA = 234;
    Str_GetPtrW: Str_GetPtrW = 235;
    Str_SetPtrW: Str_SetPtrW = 236;
    DSA_Create: DSA_Create = 320;
    DSA_Destroy: DSA_Destroy = 321;
    DSA_GetItem: DSA_GetItem = 322;
    DSA_GetItemPtr: DSA_GetItemPtr = 323;
    DSA_InsertItem: DSA_InsertItem = 324;
    DSA_SetItem: DSA_SetItem = 325;
    DSA_DeleteItem: DSA_DeleteItem = 326;
    DSA_DeleteAllItems: DSA_DeleteAllItems = 327;
    DPA_Create: DPA_Create = 328;
    DPA_Destroy: DPA_Destroy = 329;
    DPA_Grow: DPA_Grow = 330;
    DPA_Clone: DPA_Clone = 331;
    DPA_GetPtr: DPA_GetPtr = 332;
    DPA_GetPtrIndex: DPA_GetPtrIndex = 333;
    DPA_InsertPtr: DPA_InsertPtr = 334;
    DPA_SetPtr: DPA_SetPtr = 335;
    DPA_DeletePtr: DPA_DeletePtr = 336;
    DPA_DeleteAllPtrs: DPA_DeleteAllPtrs = 337;
    DPA_Sort: DPA_Sort = 338;
    DPA_Search: DPA_Search = 339;
    DPA_CreateEx: DPA_CreateEx = 340;
    SendNotify: SendNotify = 341;
    DSA_Clone: DSA_Clone = 343;
    DSA_Sort: DSA_Sort = 346;
    DPA_GetSize: DPA_GetSize = 347;
    DSA_GetSize: DSA_GetSize = 348;
    DPA_EnumCallback: DPA_EnumCallback = 385;
    DPA_DestroyCallback: DPA_DestroyCallback = 386;
    DSA_EnumCallback: DSA_EnumCallback = 387;
    DSA_DestroyCallback: DSA_DestroyCallback = 388;
    CreateMRUListW: CreateMRUListW = 400;
    AddMRUStringW: AddMRUStringW = 401;
    EnumMRUListW: EnumMRUListW = 403;
}
