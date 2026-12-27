//! Recursos: datos que los programas llevan dentro (iconos, menús, textos...).

use crate::module::GetModuleHandleW;
use crate::text::wide;
use crate::{Bool, FALSE, error, fail};
use alloc::vec::Vec;

/// Lee del módulo, que está entero en memoria.
unsafe fn read<T: Copy>(at: u64) -> T {
    unsafe { (at as *const T).read_unaligned() }
}

/// Inicio y tamaño del directorio de recursos.
unsafe fn directory(module: u64) -> Option<u64> {
    const NEW_HEADER: u64 = 0x3C;
    /// Entrada del directorio de recursos en la cabecera de un PE de 64 bits.
    const RESOURCES: u64 = 24 + 112 + 2 * 8;
    unsafe {
        let header = module + read::<u32>(module + NEW_HEADER) as u64;
        match read::<u32>(header + RESOURCES) {
            0 => None,
            at => Some(module + at as u64),
        }
    }
}

/// Busca un nombre o un número en un nivel del árbol. Cero vale por el primero.
unsafe fn entry(root: u64, level: u64, name: u64) -> Option<u32> {
    const HEADER: u64 = 16;
    const IS_NAME: u32 = 0x8000_0000;
    unsafe {
        let count = read::<u16>(level + 12) as u64 + read::<u16>(level + 14) as u64;
        // «#12» es otra forma de decir el número 12.
        let mut text: &[u16] = &[];
        let mut number = name;
        if name >> 16 != 0 {
            text = wide(name as *const u16);
            if let [first, digits @ ..] = text
                && *first == b'#' as u16
            {
                number = digits
                    .iter()
                    .fold(0, |n, &d| n * 10 + (d as u64).wrapping_sub(48));
                text = &[];
            }
        }
        for index in 0..count {
            let at = level + HEADER + index * 8;
            let (id, target) = (read::<u32>(at), read::<u32>(at + 4));
            let found = if name == 0 {
                true
            } else if id & IS_NAME == 0 {
                text.is_empty() && id as u64 == number
            } else {
                let string = root + (id & !IS_NAME) as u64;
                let length = read::<u16>(string) as usize;
                let same = |at: usize, unit: u16| {
                    let upper = |unit: u16| match unit {
                        0x61..=0x7A => unit - 0x20,
                        _ => unit,
                    };
                    upper(read::<u16>(string + 2 + at as u64 * 2)) == upper(unit)
                };
                length == text.len()
                    && !text.is_empty()
                    && text.iter().enumerate().all(|(at, &unit)| same(at, unit))
            };
            if found {
                return Some(target);
            }
        }
    }
    None
}

/// Los nombres o los números de un nivel del árbol.
unsafe fn each(root: u64, level: u64) -> Vec<(Label, u32)> {
    const HEADER: u64 = 16;
    const IS_NAME: u32 = 0x8000_0000;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let count = read::<u16>(level + 12) as u64 + read::<u16>(level + 14) as u64;
        let entry = |index| {
            let at = level + HEADER + index * 8;
            let (id, target) = (read::<u32>(at), read::<u32>(at + 4));
            if id & IS_NAME == 0 {
                return (Label::Number(id as u16), target);
            }
            let string = root + (id & !IS_NAME) as u64;
            let length = read::<u16>(string) as u64;
            let units = (0..length).map(|index| read::<u16>(string + 2 + index * 2));
            (Label::Name(units.chain([0]).collect()), target)
        };
        (0..count).map(entry).collect()
    }
}

/// Cómo se llama un recurso o un tipo. El nombre lleva su nulo.
enum Label {
    Number(u16),
    Name(Vec<u16>),
}

impl Label {
    /// Como se le da a una función: el número o la dirección del texto.
    fn wide(&self) -> u64 {
        match self {
            Self::Number(number) => *number as u64,
            Self::Name(name) => name.as_ptr() as u64,
        }
    }
}

/// Un argumento de una función acabada en `A`, que si es un texto hay que convertir.
unsafe fn widened(name: u64) -> Label {
    match name >> 16 {
        0 => Label::Number(name as u16),
        _ => Label::Name(unsafe { crate::text::to_wide(name as *const u8) }),
    }
}

/// Un nombre para una función acabada en `A`. El texto hay que conservarlo mientras se use.
fn narrowed(label: &Label) -> (Vec<u8>, u64) {
    match label {
        Label::Number(number) => (Vec::new(), *number as u64),
        Label::Name(name) => {
            let text = alloc::string::String::from_utf16_lossy(name).into_bytes();
            let address = text.as_ptr() as u64;
            (text, address)
        }
    }
}

const RESOURCE_DATA_NOT_FOUND: u32 = 1812;
const RESOURCE_TYPE_NOT_FOUND: u32 = 1813;
const RESOURCE_NAME_NOT_FOUND: u32 = 1814;
const IS_DIRECTORY: u32 = 0x8000_0000;

/// Baja por el árbol: el tipo y, si se da, el nombre. Da lo que cuelga de ahí.
unsafe fn children(module: u64, path: &[u64]) -> Result<Vec<(Label, u32)>, u32> {
    const MISSING: [u32; 2] = [RESOURCE_TYPE_NOT_FOUND, RESOURCE_NAME_NOT_FOUND];
    unsafe {
        let module = match module & !3 {
            0 => GetModuleHandleW(core::ptr::null()),
            module => module,
        };
        let root = directory(module).ok_or(RESOURCE_DATA_NOT_FOUND)?;
        let mut level = root;
        for (&wanted, missing) in path.iter().zip(MISSING) {
            let target = entry(root, level, wanted.max(1)).ok_or(missing)?;
            level = root + (target & !IS_DIRECTORY) as u64;
        }
        Ok(each(root, level))
    }
}

/// Llama a la función con cada uno, hasta que diga que basta.
unsafe fn enumerate(module: u64, path: &[u64], mut callback: impl FnMut(&Label) -> Bool) -> Bool {
    match unsafe { children(module, path) } {
        Ok(found) => {
            // Lo que se contesta si es el programa el que no quiere más.
            let go_on = found.iter().all(|(label, _)| callback(label) != FALSE);
            go_on as Bool
        }
        Err(code) => fail(code),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceTypesW(
    module: u64,
    callback: extern "system" fn(u64, u64, u64) -> Bool,
    context: u64,
) -> Bool {
    unsafe { enumerate(module, &[], |kind| callback(module, kind.wide(), context)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceTypesA(
    module: u64,
    callback: extern "system" fn(u64, u64, u64) -> Bool,
    context: u64,
) -> Bool {
    let call = |kind: &Label| {
        let (_text, kind) = narrowed(kind);
        callback(module, kind, context)
    };
    unsafe { enumerate(module, &[], call) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceNamesW(
    module: u64,
    kind: u64,
    callback: extern "system" fn(u64, u64, u64, u64) -> Bool,
    context: u64,
) -> Bool {
    let call = |name: &Label| callback(module, kind, name.wide(), context);
    unsafe { enumerate(module, &[kind], call) }
}

/// Los idiomas y las opciones solo eligen dónde buscar, y aquí solo hay un sitio.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceNamesExW(
    module: u64,
    kind: u64,
    callback: extern "system" fn(u64, u64, u64, u64) -> Bool,
    context: u64,
    _flags: u32,
    _language: u16,
) -> Bool {
    unsafe { EnumResourceNamesW(module, kind, callback, context) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceNamesA(
    module: u64,
    kind: u64,
    callback: extern "system" fn(u64, u64, u64, u64) -> Bool,
    context: u64,
) -> Bool {
    let call = |name: &Label| {
        let (_text, name) = narrowed(name);
        callback(module, kind, name, context)
    };
    unsafe {
        let wanted = widened(kind);
        enumerate(module, &[wanted.wide()], call)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceLanguagesW(
    module: u64,
    kind: u64,
    name: u64,
    callback: extern "system" fn(u64, u64, u64, u16, u64) -> Bool,
    context: u64,
) -> Bool {
    let call = |language: &Label| callback(module, kind, name, language.wide() as u16, context);
    unsafe { enumerate(module, &[kind, name], call) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumResourceLanguagesA(
    module: u64,
    kind: u64,
    name: u64,
    callback: extern "system" fn(u64, u64, u64, u16, u64) -> Bool,
    context: u64,
) -> Bool {
    let call = |language: &Label| callback(module, kind, name, language.wide() as u16, context);
    unsafe {
        let (wanted_kind, wanted_name) = (widened(kind), widened(name));
        enumerate(module, &[wanted_kind.wide(), wanted_name.wide()], call)
    }
}

/// Un texto de los recursos. Con tamaño cero deja en `target` la dirección del original, que
/// no acaba en nulo. Van en grupos de dieciséis.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadStringW(
    module: u64,
    id: u32,
    target: *mut u16,
    size: i32,
) -> i32 {
    const STRINGS: u64 = 6;
    let id = id as u16;
    unsafe {
        let group = FindResourceW(module, (id / 16 + 1) as u64, STRINGS);
        if group == 0 {
            return 0;
        }
        let mut at = LoadResource(module, group);
        for _ in 0..id % 16 {
            at += 2 + read::<u16>(at) as u64 * 2;
        }
        let length = read::<u16>(at) as usize;
        let text = (at + 2) as *const u16;
        if size == 0 {
            *target.cast::<*const u16>() = text;
            return length as i32;
        }
        let count = length.min(size.max(1) as usize - 1);
        target.copy_from_nonoverlapping(text, count);
        *target.add(count) = 0;
        count as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadStringA(module: u64, id: u32, target: *mut u8, size: i32) -> i32 {
    if size <= 0 {
        return 0;
    }
    let mut start: *const u16 = core::ptr::null();
    unsafe {
        let length = LoadStringW(module, id, (&raw mut start).cast(), 0);
        if length == 0 {
            return 0;
        }
        let text = core::slice::from_raw_parts(start, length as usize);
        let text = alloc::string::String::from_utf16_lossy(text);
        // Sin partir un carácter por la mitad.
        let end = text.floor_char_boundary(size as usize - 1);
        crate::text::copy_text(&text.as_bytes()[..end], target, size as u32) as i32
    }
}

macro_rules! no_updates {
    ($($name:ident -> $result:ty;)*) => { $(
        /// Cambiar los recursos de un programa que está en el disco aún no se puede.
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            fail(error::NOT_SUPPORTED) as $result
        }
    )* };
}

no_updates! {
    BeginUpdateResourceW -> u64;
    BeginUpdateResourceA -> u64;
    UpdateResourceW -> Bool;
    UpdateResourceA -> Bool;
    EndUpdateResourceW -> Bool;
    EndUpdateResourceA -> Bool;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindResourceExA(
    module: u64,
    kind: u64,
    name: u64,
    language: u16,
) -> u64 {
    unsafe {
        let (kind, name) = (widened(kind), widened(name));
        FindResourceExW(module, kind.wide(), name.wide(), language)
    }
}

/// Devuelve la dirección de la descripción: dónde está y cuánto mide.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindResourceExW(
    module: u64,
    kind: u64,
    name: u64,
    _language: u16,
) -> u64 {
    let module = match module & !3 {
        0 => unsafe { GetModuleHandleW(core::ptr::null()) },
        module => module,
    };
    let Some(root) = (unsafe { directory(module) }) else {
        fail(RESOURCE_DATA_NOT_FOUND);
        return 0;
    };
    let mut level = root;
    // Tipo, nombre e idioma. Del idioma vale cualquiera.
    for wanted in [kind.max(1), name.max(1), 0] {
        match unsafe { entry(root, level, wanted) } {
            Some(target) => level = root + (target & !IS_DIRECTORY) as u64,
            None => {
                fail(RESOURCE_NAME_NOT_FOUND);
                return 0;
            }
        }
    }
    level
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindResourceW(module: u64, name: u64, kind: u64) -> u64 {
    unsafe { FindResourceExW(module, kind, name, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindResourceA(module: u64, name: u64, kind: u64) -> u64 {
    let convert = |text: u64| match text >> 16 {
        0 => None,
        _ => Some(unsafe { crate::text::to_wide(text as *const u8) }),
    };
    let (name_text, kind_text) = (convert(name), convert(kind));
    let choose = |text: &Option<alloc::vec::Vec<u16>>, number: u64| match text {
        Some(text) => crate::text::pointer(text) as u64,
        None => number,
    };
    unsafe {
        let (name, kind) = (choose(&name_text, name), choose(&kind_text, kind));
        FindResourceW(module, name, kind)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadResource(module: u64, resource: u64) -> u64 {
    if resource == 0 {
        fail(error::INVALID_HANDLE);
        return 0;
    }
    let module = match module & !3 {
        0 => unsafe { GetModuleHandleW(core::ptr::null()) },
        module => module,
    };
    module + unsafe { read::<u32>(resource) } as u64
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SizeofResource(_: u64, resource: u64) -> u32 {
    if resource == 0 {
        fail(error::INVALID_HANDLE);
        return 0;
    }
    unsafe { read(resource + 4) }
}

#[unsafe(no_mangle)]
pub extern "system" fn LockResource(data: u64) -> u64 {
    data
}

#[unsafe(no_mangle)]
pub extern "system" fn FreeResource(_: u64) -> Bool {
    FALSE
}
