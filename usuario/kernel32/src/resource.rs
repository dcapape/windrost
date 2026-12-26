//! Recursos: datos que los programas llevan dentro (iconos, menús, textos...).

use crate::module::GetModuleHandleW;
use crate::text::wide;
use crate::{Bool, FALSE, error, fail};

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

/// Devuelve la dirección de la descripción: dónde está y cuánto mide.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindResourceExW(
    module: u64,
    kind: u64,
    name: u64,
    _language: u16,
) -> u64 {
    const RESOURCE_DATA_NOT_FOUND: u32 = 1812;
    const RESOURCE_NAME_NOT_FOUND: u32 = 1814;
    const IS_DIRECTORY: u32 = 0x8000_0000;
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
