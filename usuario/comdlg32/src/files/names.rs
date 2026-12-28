//! Los nombres que se escriben: qué rutas son y qué extensión les falta.

use crate::dialog::{ended, lower, until_end};
use crate::native::*;
use alloc::vec::Vec;

pub const BAR: u16 = b'\\' as u16;
pub const DOT: u16 = b'.' as u16;
const QUOTE: u16 = b'"' as u16;
const DIRECTORY: u32 = 0x10;

fn has(text: &[u16], what: &[u8]) -> bool {
    text.iter()
        .any(|&unit| u8::try_from(unit).is_ok_and(|byte| what.contains(&byte)))
}

pub fn has_wildcard(text: &[u16]) -> bool {
    has(text, b"*?")
}

/// Letras que ningún nombre lleva. Los dos puntos solo valen tras la letra de una unidad.
pub fn is_forbidden(text: &[u16]) -> bool {
    let colon = |(at, &unit): (usize, &u16)| unit == b':' as u16 && at != 1;
    has(text, b"<>|\"") || text.iter().any(|&u| u < 32) || text.iter().enumerate().any(colon)
}

/// Lo escrito, repartido en nombres. Van entre comillas cuando hay más de uno.
pub fn split(text: &[u16]) -> Vec<Vec<u16>> {
    if !text.contains(&QUOTE) {
        return [text.to_vec()].into();
    }
    let pieces = text.split(|&unit| unit == QUOTE).map(trimmed);
    pieces
        .filter(|piece| !piece.is_empty())
        .map(<[u16]>::to_vec)
        .collect()
}

pub fn trimmed(text: &[u16]) -> &[u16] {
    let is_blank = |unit: &&u16| matches!(**unit, 0x20 | 0x9);
    let start = text.iter().take_while(is_blank).count();
    let text = &text[start..];
    &text[..text.len() - text.iter().rev().take_while(is_blank).count()]
}

/// Dónde empieza el nombre en una ruta.
pub fn name_start(path: &[u16]) -> usize {
    let is_bar = |&unit: &u16| matches!(unit, BAR | 0x2F | 0x3A);
    path.iter().rposition(is_bar).map_or(0, |at| at + 1)
}

/// Dónde empieza la extensión, tras el punto.
pub fn extension_start(path: &[u16]) -> Option<usize> {
    let start = name_start(path);
    let dot = path[start..].iter().rposition(|&unit| unit == DOT)?;
    Some(start + dot + 1)
}

pub fn extension(path: &[u16]) -> &[u16] {
    extension_start(path).map_or(&[], |at| &path[at..])
}

/// La carpeta en la que está. La de una unidad conserva su barra.
pub fn parent(path: &[u16]) -> Option<Vec<u16>> {
    let path = path.strip_suffix(&[BAR]).unwrap_or(path);
    let start = name_start(path);
    match start {
        0 => None,
        1..=3 => Some(path[..start].to_vec()),
        _ => Some(path[..start - 1].to_vec()),
    }
}

pub fn join(folder: &[u16], name: &[u16]) -> Vec<u16> {
    let mut path = folder.to_vec();
    if path.last().is_some_and(|&unit| unit != BAR) {
        path.push(BAR);
    }
    path.extend(name);
    path
}

pub fn is_whole(path: &[u16]) -> bool {
    matches!(path, [_, 0x3A, ..] | [BAR, BAR, ..])
}

/// La ruta entera de lo que se escribe, sin `..` ni puntos al final.
pub fn resolve(folder: &[u16], name: &[u16]) -> Vec<u16> {
    let path = match name {
        [BAR, BAR, ..] | [_, 0x3A, ..] => name.to_vec(),
        // Desde la raíz de la unidad.
        [BAR, ..] => [&folder[..folder.len().min(2)], name].concat(),
        _ => join(folder, name),
    };
    let path = ended(&path);
    // SAFETY: se pregunta cuánto hace falta antes de reservarlo.
    let mut whole = unsafe {
        let size = GetFullPathNameW(path.as_ptr(), 0, core::ptr::null_mut(), 0);
        let mut whole = alloc::vec![0; size as usize + 1];
        GetFullPathNameW(path.as_ptr(), whole.len() as u32, whole.as_mut_ptr(), 0);
        whole
    };
    whole.truncate(until_end(&whole).len());
    // La de una unidad lleva barra al final, y las demás no.
    while whole.len() > 3 && matches!(whole.last(), Some(&(BAR | DOT))) {
        whole.pop();
    }
    if let [_, 0x3A] = whole[..] {
        whole.push(BAR);
    }
    whole
}

fn attributes(path: &[u16]) -> Option<u32> {
    let path = ended(path);
    // SAFETY: el texto acaba en nulo.
    let found = unsafe { GetFileAttributesW(path.as_ptr()) };
    (found != u32::MAX).then_some(found)
}

pub fn exists(path: &[u16]) -> bool {
    attributes(path).is_some()
}

pub fn is_folder(path: &[u16]) -> bool {
    attributes(path).is_some_and(|found| found & DIRECTORY != 0)
}

/// Si una ruta es una carpeta o está dentro de ella.
pub fn is_within(path: &[u16], folder: &[u16]) -> bool {
    let folder = folder.strip_suffix(&[BAR]).unwrap_or(folder);
    // El equipo lo contiene todo.
    if folder.is_empty() {
        return true;
    }
    let is_whole_name = path.get(folder.len()).is_none_or(|&unit| unit == BAR);
    path.len() >= folder.len() && is_whole_name && same(&path[..folder.len()], folder)
}

pub fn is_read_only(path: &[u16]) -> bool {
    attributes(path).is_some_and(|found| found & 1 != 0)
}

pub fn same(first: &[u16], second: &[u16]) -> bool {
    lower(first) == lower(second)
}

/// La extensión de un modelo como `*.txt`. No la dan `*.*` ni `*.t?`.
pub fn extension_of_pattern(patterns: &[u16]) -> Option<Vec<u16>> {
    let first = trimmed(patterns.split(|&unit| unit == b';' as u16).next()?);
    let extension = extension(first);
    (!extension.is_empty() && !has_wildcard(extension)).then(|| extension.to_vec())
}
