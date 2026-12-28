//! `IDispatch`: llamar a las funciones por su nombre. Cada tipo de objeto tiene la lista de
//! las suyas en `names.rs`, y de llamarlas se encarga `oleaut32`.

use super::names;
use super::*;
use crate::lazy::lazy;
use crate::object::*;

pub const INTERFACE: u128 = interface(0x0002_0400);

const DISP_E_MEMBERNOTFOUND: i32 = 0x8002_0003_u32 as i32;
const DISP_E_TYPEMISMATCH: i32 = 0x8002_0005_u32 as i32;
const DISP_E_UNKNOWNNAME: i32 = 0x8002_0006_u32 as i32;
const DISP_E_NONAMEDARGS: i32 = 0x8002_0007_u32 as i32;
const DISP_E_EXCEPTION: i32 = 0x8002_0009_u32 as i32;
const DISP_E_BADINDEX: i32 = 0x8002_000B_u32 as i32;
const DISP_E_BADPARAMCOUNT: i32 = 0x8002_000E_u32 as i32;

// El control funciona sin `oleaut32`: solo se carga si el programa usa estos objetos.
lazy! { c"oleaut32.dll":
    fn SysAllocStringLen(text: *const u16, length: u32) -> u64;
    fn SysStringLen(text: u64) -> u32;
    fn VariantClear(value: *mut Value) -> i32;
    fn VariantChangeType(target: *mut Value, source: *const Value, flags: u16, kind: u16) -> i32;
    fn DispCallFunc(object: u64, place: usize, convention: u32, result: u16, count: u32, kinds: *const u16, values: *const *mut Value, target: *mut Value) -> i32;
}

/// Los tipos de `VARIANT` que se usan.
mod vt {
    pub const I2: u16 = 2;
    pub const I4: u16 = 3;
    pub const R4: u16 = 4;
    pub const TEXT: u16 = 8;
    pub const DISPATCH: u16 = 9;
    pub const VARIANT: u16 = 12;
    pub const UNKNOWN: u16 = 13;
    pub const BY_REFERENCE: u16 = 0x4000;
}

/// `VARIANT`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Value {
    kind: u16,
    gap: [u16; 3],
    data: u64,
    more: u64,
}

impl Value {
    const fn new(kind: u16, data: u64) -> Self {
        Self {
            kind,
            gap: [0; 3],
            data,
            more: 0,
        }
    }

    pub fn kind(&self) -> u16 {
        self.kind
    }

    pub fn object(object: u64) -> Self {
        Self::new(vt::DISPATCH, object)
    }
}

/// Lo que hay en una `VARIANT` del programa.
pub enum Read {
    Text(Vec<u16>),
    Number(i32),
    Object(u64),
    None,
}

pub unsafe fn read(value: &Value) -> Read {
    unsafe {
        match value.kind {
            vt::TEXT => Read::Text(units(value.data)),
            vt::I2 => Read::Number(value.data as i16 as i32),
            vt::I4 => Read::Number(value.data as i32),
            vt::UNKNOWN | vt::DISPATCH => Read::Object(value.data),
            kind if kind & vt::BY_REFERENCE == 0 => Read::None,
            kind => {
                let place = value.data as *const u64;
                match kind & !vt::BY_REFERENCE {
                    vt::VARIANT => read(&*place.cast::<Value>()),
                    vt::TEXT | vt::UNKNOWN | vt::DISPATCH => read(&Value::new(
                        kind & !vt::BY_REFERENCE,
                        place.read_unaligned(),
                    )),
                    vt::I4 => Read::Number(*place.cast::<i32>()),
                    vt::I2 => Read::Number(*place.cast::<i16>() as i32),
                    _ => Read::None,
                }
            }
        }
    }
}

/// Un texto para el programa. Uno vacío es nulo.
pub fn text(units: &[u16]) -> u64 {
    if units.is_empty() {
        return 0;
    }
    // SAFETY: las unidades son válidas durante la llamada.
    unsafe { SysAllocStringLen(units.as_ptr(), units.len() as u32) }
}

/// Las letras de un texto del programa.
pub unsafe fn units(text: u64) -> Vec<u16> {
    if text == 0 {
        return Vec::new();
    }
    unsafe {
        let length = SysStringLen(text) as usize;
        core::slice::from_raw_parts(text as *const u16, length).to_vec()
    }
}

// Los nombres.

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Nothing,
    Long,
    Real,
    Text,
    Object,
    Variant,
    /// Donde se deja un número, además del resultado.
    LongPlace,
    RealPlace,
}

impl Kind {
    fn number(self) -> u16 {
        match self {
            Self::Nothing => 0,
            Self::Long => vt::I4,
            Self::Real => vt::R4,
            Self::Text => vt::TEXT,
            Self::Object => vt::DISPATCH,
            Self::Variant => vt::VARIANT | vt::BY_REFERENCE,
            Self::LongPlace => vt::I4 | vt::BY_REFERENCE,
            Self::RealPlace => vt::R4 | vt::BY_REFERENCE,
        }
    }
}

/// `DISPATCH_…`.
mod how {
    pub const CALL: u16 = 1;
    pub const GET: u16 = 2;
    pub const PUT: u16 = 4;
    pub const PUT_REFERENCE: u16 = 8;
}

pub struct Member {
    name: &'static str,
    id: i32,
    index: usize,
    how: u16,
    takes: &'static [Kind],
    gives: Kind,
}

pub const fn get(name: &'static str, id: i32, index: usize, gives: Kind) -> Member {
    Member {
        name,
        id,
        index,
        how: how::GET,
        takes: &[],
        gives,
    }
}

pub const fn put(name: &'static str, id: i32, index: usize, takes: &'static [Kind]) -> Member {
    Member {
        name,
        id,
        index,
        how: how::PUT | how::PUT_REFERENCE,
        takes,
        gives: Kind::Nothing,
    }
}

pub const fn call(
    name: &'static str,
    id: i32,
    index: usize,
    takes: &'static [Kind],
    gives: Kind,
) -> Member {
    Member {
        name,
        id,
        index,
        how: how::CALL,
        takes,
        gives,
    }
}

/// Lo que se puede llamar en un tipo de objeto.
pub trait Named {
    const MEMBERS: &'static [&'static [Member]];
    /// Las que no tiene, pero de las que sabe el número.
    const OTHERS: &'static [Member] = &[];
}

macro_rules! named {
    ($($name:ident: $($list:ident),*;)*) => { $(
        pub struct $name;
        impl Named for $name {
            const MEMBERS: &'static [&'static [Member]] = &[$(names::$list),*];
        }
    )* };
}
named! {
    DocumentNames: DOCUMENT;
    SelectionNames: RANGE, SELECTION;
    FontNames: FONT;
    ParagraphNames: PARAGRAPH;
    StoriesNames: STORIES;
}

/// Un trozo da los números de todas las de la selección, aunque no las tenga.
pub struct RangeNames;
impl Named for RangeNames {
    const MEMBERS: &'static [&'static [Member]] = &[names::RANGE];
    const OTHERS: &'static [Member] = names::SELECTION;
}

/// `GetTypeInfoCount`: no hay una biblioteca con la que describirse.
pub unsafe extern "system" fn count(_: u64, target: *mut u32) -> i32 {
    unsafe { *target = 0 };
    S_OK
}

pub unsafe extern "system" fn information(_: u64, _: u32, _: u32, target: *mut u64) -> i32 {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    DISP_E_BADINDEX
}

fn members<N: Named>() -> impl Iterator<Item = &'static Member> {
    N::MEMBERS.iter().flat_map(|list| list.iter())
}

/// `GetIDsOfNames`.
pub unsafe extern "system" fn ids<N: Named>(
    _: u64,
    _: *const u8,
    wanted: *const *const u16,
    count: u32,
    _: u32,
    target: *mut i32,
) -> i32 {
    const UNKNOWN: i32 = -1;
    let mut result = S_OK;
    for at in 0..count as usize {
        // Lo que va detrás del primero son nombres de argumentos, que no se conocen.
        let found = unsafe {
            let name = *wanted.add(at);
            let is_it = |member: &&Member| {
                let mut units = member.name.bytes().chain([0]).enumerate();
                units.all(|(at, byte)| {
                    let unit = *name.add(at);
                    unit < 0x80 && (unit as u8).eq_ignore_ascii_case(&byte)
                })
            };
            let mut known = members::<N>().chain(N::OTHERS);
            known.find(is_it).filter(|_| at == 0)
        };
        if found.is_none() {
            result = DISP_E_UNKNOWNNAME;
        }
        unsafe { *target.add(at) = found.map_or(UNKNOWN, |member| member.id) };
    }
    result
}

/// `DISPPARAMS`.
#[repr(C)]
pub struct Parameters {
    /// Del último al primero.
    values: *mut Value,
    names: *const i32,
    count: u32,
    named: u32,
}

/// `Invoke`.
pub unsafe extern "system" fn invoke<N: Named>(
    this: u64,
    id: i32,
    _: *const u8,
    _: u32,
    way: u16,
    given: *const Parameters,
    result: *mut Value,
    exception: *mut u8,
    wrong: *mut u32,
) -> i32 {
    const VALUE: i32 = -3;
    const STANDARD_CALL: u32 = 4;
    /// Dónde va el error en `EXCEPINFO`, y lo que ocupa.
    const CODE: usize = 56;
    const EXCEPTION: usize = 64;
    unsafe {
        let given = &*given;
        let mut own = members::<N>().filter(|member| member.id == id).peekable();
        if own.peek().is_none() {
            return DISP_E_MEMBERNOTFOUND;
        }
        let Some(member) = own.find(|member| member.how & way != 0) else {
            return DISP_E_MEMBERNOTFOUND;
        };
        let is_put = member.how & how::PUT != 0;
        let has_names = match given.named {
            0 => false,
            1 => !is_put || *given.names != VALUE,
            _ => true,
        };
        if has_names {
            return DISP_E_NONAMEDARGS;
        }
        let count = member.takes.len();
        if given.count as usize != count {
            return DISP_E_BADPARAMCOUNT;
        }
        // Cada argumento, con el tipo que pide la función.
        let mut values: Vec<Value> = Vec::with_capacity(count + 1);
        let mut kinds: Vec<u16> = Vec::with_capacity(count + 1);
        let mut error = S_OK;
        for (at, &kind) in member.takes.iter().enumerate() {
            let source = given.values.add(count - 1 - at);
            let mut value = Value::new(0, 0);
            match kind {
                Kind::Variant => value = Value::new(kind.number(), source as u64),
                Kind::LongPlace | Kind::RealPlace if (*source).kind == kind.number() => {
                    value = *source;
                }
                Kind::LongPlace | Kind::RealPlace => error = DISP_E_TYPEMISMATCH,
                _ => error = VariantChangeType(&mut value, source, 0, kind.number()),
            }
            if error != S_OK {
                if !wrong.is_null() {
                    *wrong = (count - 1 - at) as u32;
                }
                break;
            }
            values.push(value);
            kinds.push(kind.number());
        }
        let mut gives = Value::new(member.gives.number(), 0);
        if error == S_OK {
            if member.gives != Kind::Nothing {
                let kind = member.gives.number() | vt::BY_REFERENCE;
                values.push(Value::new(kind, &raw mut gives.data as u64));
                kinds.push(kind);
            }
            let places: Vec<*mut Value> = values.iter_mut().map(|value| &raw mut *value).collect();
            let mut answer = Value::new(0, 0);
            error = DispCallFunc(
                this,
                member.index * size_of::<u64>(),
                STANDARD_CALL,
                vt::I4,
                places.len() as u32,
                kinds.as_ptr(),
                places.as_ptr(),
                &mut answer,
            );
            if error == S_OK && (answer.data as i32) < 0 {
                error = DISP_E_EXCEPTION;
                if !exception.is_null() {
                    exception.write_bytes(0, EXCEPTION);
                    *exception.add(CODE).cast::<i32>() = answer.data as i32;
                }
            }
        }
        for value in &mut values {
            if value.kind & vt::BY_REFERENCE == 0 {
                VariantClear(value);
            }
        }
        if error != S_OK || result.is_null() {
            VariantClear(&mut gives);
        } else {
            result.write(gives);
        }
        error
    }
}
