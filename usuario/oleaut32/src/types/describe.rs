//! The structures that describe types (`TYPEATTR`, `FUNCDESC`, `VARDESC`, `TLIBATTR`). Each one
//! goes in a block with everything it refers to inside, so it is freed at once.

use super::library::free_text;
use super::model::*;
use alloc::boxed::Box;
use alloc::vec::Vec;

/// What is behind one of those structures.
#[derive(Default)]
pub struct Parts {
    blocks: Vec<Box<[u64]>>,
    texts: Vec<*mut u16>,
}

impl Drop for Parts {
    fn drop(&mut self) {
        for &text in &self.texts {
            // SAFETY: they are from here, and nobody uses them any more.
            unsafe { free_text(text) };
        }
    }
}

/// `TYPEDESC`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct KindPart {
    pub inner: u64,
    pub kind: u16,
}

/// `ELEMDESC`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Element {
    pub kind: KindPart,
    /// `PARAMDESCEX`, if it has a value.
    pub more: u64,
    pub flags: u16,
}

/// `FUNCDESC`.
#[repr(C)]
pub struct FunctionPart {
    pub id: i32,
    pub codes: u64,
    pub parameters: u64,
    pub kind: u32,
    pub how: u32,
    pub convention: u32,
    pub count: i16,
    pub optional: i16,
    pub place: i16,
    pub code_count: i16,
    pub returns: Element,
    pub flags: u16,
}

/// `VARDESC`.
#[repr(C)]
pub struct VariablePart {
    pub id: i32,
    pub schema: u64,
    pub place: u64,
    pub element: Element,
    pub flags: u16,
    pub storage: u32,
}

/// `TYPEATTR`.
#[repr(C)]
pub struct TypePart {
    pub id: Id,
    pub language: u32,
    pub reserved: u32,
    pub constructor: i32,
    pub destructor: i32,
    pub schema: u64,
    pub size: u32,
    pub which: u32,
    pub functions: u16,
    pub variables: u16,
    pub bases: u16,
    pub table_size: u16,
    pub align: u16,
    pub flags: u16,
    pub version: (u16, u16),
    pub alias: KindPart,
    /// `IDLDESC`, which no longer says anything.
    pub old: [u64; 2],
}

/// `TLIBATTR`.
#[repr(C)]
struct LibraryPart {
    id: Id,
    language: u32,
    system: u32,
    version: (u16, u16),
    flags: u16,
}

const _: () = assert!(size_of::<Element>() == 32 && size_of::<FunctionPart>() == 88);
const _: () = assert!(size_of::<VariablePart>() == 64 && size_of::<TypePart>() == 96);

/// A block: before the structure that is given goes the function that frees it.
#[repr(C)]
struct Held<T> {
    free: unsafe fn(u64),
    part: T,
    parts: Parts,
}

const BEFORE: u64 = size_of::<u64>() as u64;

fn hold<T>(part: T, parts: Parts) -> u64 {
    const { assert!(align_of::<T>() <= 8) };
    unsafe fn free<T>(start: u64) {
        // SAFETY: it is what was made further down.
        drop(unsafe { Box::from_raw(start as *mut Held<T>) });
    }
    let held = Held {
        free: free::<T>,
        part,
        parts,
    };
    Box::into_raw(Box::new(held)) as u64 + BEFORE
}

pub unsafe fn release_block(block: u64) {
    if block != 0 {
        let start = block - BEFORE;
        // SAFETY: the caller gives one of those from `hold`.
        unsafe { (*(start as *const unsafe fn(u64)))(start) };
    }
}

impl Parts {
    pub fn keep_text(&mut self, text: *mut u16) {
        self.texts.push(text);
    }

    fn keep(&mut self, block: Vec<u64>) -> u64 {
        let block = block.into_boxed_slice();
        let start = block.as_ptr() as u64;
        self.blocks.push(block);
        start
    }

    /// `name` says by which number whoever asks knows each type.
    fn kind(&mut self, kind: &Kind, name: &dyn Fn(u32) -> u32) -> KindPart {
        let simple = |kind| KindPart { inner: 0, kind };
        match kind {
            Kind::Simple(kind) => simple(*kind),
            Kind::Named(number) => KindPart {
                inner: name(*number) as u64,
                kind: only::NAMED,
            },
            Kind::Pointer(inner) | Kind::List(inner) => {
                let inner = self.kind(inner, name);
                let is_pointer = matches!(kind, Kind::Pointer(_));
                KindPart {
                    inner: self.keep(alloc::vec![inner.inner, inner.kind as u64]),
                    kind: if is_pointer {
                        only::POINTER
                    } else {
                        only::LIST
                    },
                }
            }
            Kind::Table(inner, limits) => {
                let inner = self.kind(inner, name);
                // `ARRAYDESC`: the type, how many dimensions and, from byte 20, each one.
                let mut block = alloc::vec![inner.inner, inner.kind as u64];
                let mut halves = alloc::vec![limits.len() as u32];
                for &(count, low) in limits {
                    halves.extend([count, low as u32]);
                }
                halves.push(0);
                let pair = |pair: &[u32; 2]| pair[0] as u64 | (pair[1] as u64) << 32;
                block.extend(halves.as_chunks().0.iter().map(pair));
                KindPart {
                    inner: self.keep(block),
                    kind: only::TABLE,
                }
            }
        }
    }

    fn element(&mut self, kind: &Kind, name: &dyn Fn(u32) -> u32) -> Element {
        Element {
            kind: self.kind(kind, name),
            more: 0,
            flags: 0,
        }
    }
}

pub fn function(one: &Function, place: u16, name: &dyn Fn(u32) -> u32) -> u64 {
    let mut parts = Parts::default();
    let returns = parts.element(&one.returns, name);
    let mut list = Vec::with_capacity(one.parameters.len() * 4);
    for parameter in &one.parameters {
        let element = parts.element(&parameter.kind, name);
        let more = parameter.default.as_ref().map_or(0, |default| {
            // `PARAMDESCEX`: its size and the `VARIANT`.
            const SIZE: u64 = 32;
            let [first, second, third] = default.kept(&mut parts);
            parts.keep(alloc::vec![SIZE, first, second, third])
        });
        list.extend([
            element.kind.inner,
            element.kind.kind as u64,
            more,
            parameter.flags as u64,
        ]);
    }
    let parameters = match list.is_empty() {
        true => 0,
        false => parts.keep(list),
    };
    let part = FunctionPart {
        id: one.id,
        codes: 0,
        parameters,
        kind: one.kind,
        how: one.how,
        convention: one.convention,
        count: one.parameters.len() as i16,
        optional: one.optional,
        place: place as i16,
        code_count: 0,
        returns,
        flags: one.flags as u16,
    };
    hold(part, parts)
}

pub fn variable(one: &Variable, offset: u32, name: &dyn Fn(u32) -> u32) -> u64 {
    let mut parts = Parts::default();
    let element = parts.element(&one.kind, name);
    let place = match &one.place {
        Place::Offset(_) => offset as u64,
        Place::Constant(value) => {
            let value = value.kept(&mut parts);
            parts.keep(value.to_vec())
        }
    };
    let part = VariablePart {
        id: one.id,
        schema: 0,
        place,
        element,
        flags: one.flags as u16,
        storage: one.storage,
    };
    hold(part, parts)
}

/// `part` comes with everything except the type it is equivalent to.
pub fn attributes(mut part: TypePart, alias: Option<&Kind>, name: &dyn Fn(u32) -> u32) -> u64 {
    let mut parts = Parts::default();
    if let Some(alias) = alias {
        part.alias = parts.kind(alias, name);
    }
    hold(part, parts)
}

pub fn library_attributes(library: &Library) -> u64 {
    let part = LibraryPart {
        id: library.id,
        language: library.language,
        system: library.system,
        version: library.version,
        flags: library.flags,
    };
    hold(part, Parts::default())
}
