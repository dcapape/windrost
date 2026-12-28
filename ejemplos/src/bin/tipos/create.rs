//! Makes a library with a bit of everything.

use crate::{call, null, release, wide};

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateTypeLib2(system: u32, file: *const u16, target: *mut u64) -> i32;
    fn LoadTypeLibEx(file: *const u16, how: u32, target: *mut u64) -> i32;
    fn SysAllocString(text: *const u16) -> *const u16;
}

pub type Guid = [u8; 16];

pub const fn guid(first: u32, rest: u128) -> Guid {
    let first = first.to_le_bytes();
    let rest = rest.to_be_bytes();
    let mut bytes = [0; 16];
    let mut at = 0;
    while at < 16 {
        bytes[at] = match at {
            0..4 => first[at],
            4 => rest[5],
            5 => rest[4],
            6 => rest[7],
            7 => rest[6],
            _ => rest[at],
        };
        at += 1;
    }
    bytes
}

/// Those of this library only differ in the first number.
const fn own(number: u32) -> Guid {
    guid(0x7E57_0000 + number, 0x4D49_4F53_8000_0011_2233_4455)
}

const DISPATCH: Guid = guid(0x2_0400, 0xC000_0000_0000_0046);
const UNKNOWN: Guid = guid(0, 0xC000_0000_0000_0046);

// The usual types.
const I2: u16 = 2;
const I4: u16 = 3;
const R8: u16 = 5;
const TEXT: u16 = 8;
const VARIANT: u16 = 12;
const RESULT: u16 = 25;
const VOID: u16 = 24;
const POINTER: u16 = 26;
const SAFE_ARRAY: u16 = 27;
const ARRAY: u16 = 28;
const NAMED: u16 = 29;

/// `TYPEDESC`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Type {
    inner: u64,
    kind: u64,
}

fn simple(kind: u16) -> Type {
    Type {
        inner: 0,
        kind: kind as u64,
    }
}

fn named(number: u32) -> Type {
    Type {
        inner: number as u64,
        kind: NAMED as u64,
    }
}

/// It stays in memory: the program is short-lived.
fn keep<T>(value: T) -> u64 {
    Box::leak(Box::new(value)) as *const T as u64
}

fn to(kind: u16, inner: Type) -> Type {
    Type {
        inner: keep(inner),
        kind: kind as u64,
    }
}

/// `ELEMDESC`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Element {
    kind: Type,
    more: u64,
    flags: u64,
}

fn element(kind: Type, flags: u64) -> Element {
    Element {
        kind,
        more: 0,
        flags,
    }
}

/// `VARIANT`.
type Value = [u64; 3];

fn number(value: i32) -> Value {
    [I4 as u64, value as u32 as u64, 0]
}

fn text(value: &str) -> Value {
    [
        TEXT as u64,
        unsafe { SysAllocString(wide(value).as_ptr()) } as u64,
        0,
    ]
}

/// With the value it has if it is not given.
fn with_default(kind: Type, flags: u64, value: Value) -> Element {
    let more = [32, value[0], value[1], value[2]];
    Element {
        kind,
        more: keep(more),
        flags: flags | 0x20,
    }
}

/// `FUNCDESC`.
#[repr(C)]
struct Function {
    member: i32,
    codes: u64,
    parameters: u64,
    kind: u32,
    how: u32,
    convention: u32,
    count: i16,
    optional: i16,
    place: i16,
    code_count: i16,
    result: Element,
    flags: u16,
}

/// `VARDESC`.
#[repr(C)]
struct Variable {
    member: i32,
    schema: u64,
    place: u64,
    element: Element,
    flags: u16,
    kind: u32,
}

/// A type being made (`ICreateTypeInfo2`).
struct Making {
    object: u64,
    functions: u32,
    variables: u32,
    bases: u32,
}

#[track_caller]
fn good(done: i32) {
    if done < 0 {
        println!("  {}: {done:#x}", std::panic::Location::caller());
    }
}

const PURE: u32 = 1;
const STATIC: u32 = 3;
const DISPATCHED: u32 = 4;
const CALL: u32 = 1;
const GET: u32 = 2;
const PUT: u32 = 4;
const IN: u64 = 1;
const OUT: u64 = 2;
const RETURNED: u64 = 0xA;

impl Making {
    unsafe fn base(&mut self, number: u32, flags: u32) {
        unsafe {
            good(call!(self.object, 10, self.bases, number));
            if flags != 0 {
                good(call!(self.object, 11, self.bases, flags));
            }
        }
        self.bases += 1;
    }

    unsafe fn function(
        &mut self,
        (kind, how, member): (u32, u32, i32),
        names: &[&str],
        result: Type,
        parameters: &[Element],
        (optional, flags): (i16, u16),
    ) -> u32 {
        const STANDARD: u32 = 4;
        let function = Function {
            member,
            codes: 0,
            parameters: parameters.as_ptr() as u64,
            kind,
            how,
            convention: STANDARD,
            count: parameters.len() as i16,
            optional,
            place: 0,
            code_count: 0,
            result: element(result, 0),
            flags,
        };
        let names: Vec<Vec<u16>> = names.iter().map(|name| wide(name)).collect();
        let names: Vec<*const u16> = names.iter().map(|name| name.as_ptr()).collect();
        let at = self.functions;
        unsafe {
            good(call!(self.object, 9, at, &raw const function));
            good(call!(self.object, 15, at, names.as_ptr(), names.len()));
        }
        self.functions += 1;
        at
    }

    unsafe fn variable(
        &mut self,
        (kind, member): (u32, i32),
        name: &str,
        wanted: Type,
        value: Option<Value>,
        flags: u16,
    ) -> u32 {
        let variable = Variable {
            member,
            schema: 0,
            place: value.map_or(0, keep),
            element: element(wanted, 0),
            flags,
            kind,
        };
        let at = self.variables;
        unsafe {
            good(call!(self.object, 14, at, &raw const variable));
            good(call!(self.object, 16, at, wide(name).as_ptr()));
        }
        self.variables += 1;
        at
    }

    unsafe fn refer(&self, other: u64) -> u32 {
        let mut number = 0_u32;
        unsafe { good(call!(self.object, 8, other, &mut number)) };
        number
    }

    /// The finished type, so that others can refer to it.
    unsafe fn finish(self) -> u64 {
        static INFORMATION: Guid = guid(0x2_0401, 0xC000_0000_0000_0046);
        let mut read = 0_u64;
        unsafe {
            good(call!(self.object, 25));
            good(call!(self.object, 0, &raw const INFORMATION, &mut read));
            release(self.object);
        }
        read
    }
}

unsafe fn make(library: u64, name: &str, kind: u32, id: u32, flags: u32) -> Making {
    let mut object = 0_u64;
    unsafe {
        good(call!(library, 3, wide(name).as_ptr(), kind, &mut object));
        if id != 0 {
            good(call!(object, 3, &raw const *keep_guid(own(id))));
        }
        if flags != 0 {
            good(call!(object, 4, flags));
        }
    }
    Making {
        object,
        functions: 0,
        variables: 0,
        bases: 0,
    }
}

fn keep_guid(id: Guid) -> &'static Guid {
    Box::leak(Box::new(id))
}

pub unsafe fn run(file: &str) {
    const WINDOWS_64: u32 = 3;
    const NO_REGISTER: u32 = 2;
    let (mut library, mut standard) = (0_u64, 0_u64);
    unsafe {
        good(LoadTypeLibEx(
            wide("stdole2.tlb").as_ptr(),
            NO_REGISTER,
            &mut standard,
        ));
        let standard_type = |id: Guid| {
            let mut found = 0_u64;
            good(call!(standard, 6, &raw const id, &mut found));
            found
        };
        let (unknown, dispatch) = (standard_type(UNKNOWN), standard_type(DISPATCH));
        let done = CreateTypeLib2(WINDOWS_64, wide(file).as_ptr(), &mut library);
        println!("nueva: {done:#x}");
        if done != 0 {
            return;
        }
        good(call!(library, 4, wide("Prueba").as_ptr()));
        good(call!(library, 5, 3_u32, 7_u32));
        good(call!(library, 6, &raw const *keep_guid(own(1))));
        good(call!(
            library,
            7,
            wide("Biblioteca de prueba de mi-os").as_ptr()
        ));
        good(call!(library, 9, 12_u32));
        good(call!(library, 10, 0x409_u32));
        good(call!(
            library,
            14,
            &raw const *keep_guid(own(100)),
            &raw const *Box::leak(Box::new(text("dato")))
        ));
        good(call!(
            library,
            14,
            &raw const *keep_guid(own(101)),
            &raw const *Box::leak(Box::new(number(-7)))
        ));

        // An enumeration.
        let mut color = make(library, "Color", 0, 2, 0);
        const CONSTANT: u32 = 2;
        for (name, value) in [
            ("Rojo", 1),
            ("Verde", 2),
            ("Azul", -4),
            ("Grande", 0x1234_5678),
        ] {
            let member = 0x4000_0000 + color.variables as i32;
            let at = color.variable((CONSTANT, member), name, simple(I4), Some(number(value)), 0);
            if value == 2 {
                good(call!(color.object, 20, at, wide("El del campo").as_ptr()));
                good(call!(color.object, 22, at, 33_u32));
                let id = &raw const *keep_guid(own(102));
                let data = &raw const *Box::leak(Box::new(number(99)));
                good(call!(color.object, 34, at, id, data));
            }
        }
        let color = color.finish();

        // A structure, with an array inside.
        let mut point = make(library, "Punto", 1, 10, 0);
        const PLACED: u32 = 0;
        let refer = point.refer(color);
        let mut array = vec![3_u64, 0, 2 | 3 << 32, 2 << 32, 5];
        // `ARRAYDESC`: the type, how many dimensions and their bounds.
        array[0] = 0;
        array[1] = I2 as u64;
        let table = Type {
            inner: array.leak().as_ptr() as u64,
            kind: ARRAY as u64,
        };
        for (name, kind) in [
            ("x", simple(I2)),
            ("y", simple(R8)),
            ("nombre", simple(TEXT)),
            ("tabla", table),
            ("color", named(refer)),
        ] {
            let member = 0x4000_0000 + point.variables as i32;
            point.variable((PLACED, member), name, kind, None, 0);
        }
        let point = point.finish();

        let mut mixed = make(library, "Mezcla", 7, 0, 0);
        mixed.variable((PLACED, 0x4000_0000), "entero", simple(I4), None, 0);
        mixed.variable((PLACED, 0x4000_0001), "real", simple(R8), None, 0);
        release(mixed.finish());

        // Two names for other types.
        let alias = make(library, "Numero", 6, 0, 0);
        good(call!(
            alias.object,
            17,
            &raw const *Box::leak(Box::new(simple(I4)))
        ));
        release(alias.finish());
        let alias = make(library, "PuntoPuntero", 6, 3, 0);
        let refer = alias.refer(point);
        good(call!(
            alias.object,
            17,
            &raw const *Box::leak(Box::new(to(POINTER, named(refer))))
        ));
        release(alias.finish());

        // An interface without `IDispatch`.
        const EXTENSIBLE_NOT: u32 = 0x80;
        const OLE: u32 = 0x100;
        let mut basic = make(library, "IBasica", 3, 4, OLE);
        let refer = basic.refer(unknown);
        basic.base(refer, 0);
        let refer = basic.refer(point);
        basic.function(
            (PURE, CALL, 0x6001_0000),
            &["Medir", "punto", "lado"],
            simple(RESULT),
            &[
                element(to(POINTER, named(refer)), IN),
                element(to(POINTER, simple(R8)), OUT),
            ],
            (0, 0),
        );
        release(basic.finish());

        // A dual one.
        const DUAL: u32 = 0x40;
        const NAMES_FIXED: u32 = EXTENSIBLE_NOT;
        let mut main = make(library, "IPrueba", 3, 5, DUAL | OLE | NAMES_FIXED);
        good(call!(
            main.object,
            5,
            wide("La interfaz de prueba").as_ptr()
        ));
        good(call!(main.object, 6, 77_u32));
        good(call!(main.object, 7, 1_u32, 2_u32));
        let refer = main.refer(dispatch);
        main.base(refer, 0);
        let long = to(POINTER, simple(I4));
        let at = main.function(
            (PURE, CALL, 1),
            &["Sumar", "a", "b", "total"],
            simple(RESULT),
            &[
                element(simple(I4), IN),
                with_default(simple(I4), IN | 0x10, number(5)),
                element(long, RETURNED),
            ],
            (0, 0),
        );
        good(call!(
            main.object,
            19,
            at,
            wide("Suma dos números").as_ptr()
        ));
        good(call!(main.object, 21, at, 78_u32));
        let data = &raw const *Box::leak(Box::new(text("de la función")));
        good(call!(
            main.object,
            32,
            at,
            &raw const *keep_guid(own(103)),
            data
        ));
        let data = &raw const *Box::leak(Box::new(number(0x7FFF_FFFF)));
        good(call!(
            main.object,
            33,
            at,
            1_u32,
            &raw const *keep_guid(own(104)),
            data
        ));
        let string = to(POINTER, simple(TEXT));
        main.function(
            (PURE, GET, 0),
            &["Nombre", "valor"],
            simple(RESULT),
            &[element(string, RETURNED)],
            (0, 0),
        );
        main.function(
            (PURE, PUT, 0),
            &["Nombre"],
            simple(RESULT),
            &[element(simple(TEXT), IN)],
            (0, 0),
        );
        let refer = main.refer(color);
        let list = to(POINTER, to(SAFE_ARRAY, simple(VARIANT)));
        main.function(
            (PURE, CALL, 3),
            &["Pintar", "color", "resto", "saludo"],
            simple(RESULT),
            &[
                element(named(refer), IN),
                element(list, IN | OUT),
                with_default(simple(TEXT), IN | 0x10, text("hola")),
            ],
            (0, 0x40),
        );
        main.function(
            (PURE, CALL, 4),
            &["Quizas", "valor", "hecho"],
            simple(RESULT),
            &[
                element(simple(VARIANT), IN | 0x10),
                element(to(POINTER, simple(VARIANT)), RETURNED),
            ],
            (0, 0),
        );
        let main = main.finish();

        // Another dual one, which derives from the previous one and receives the language.
        let mut second = make(library, "IPrueba2", 3, 9, DUAL | OLE);
        let refer = second.refer(main);
        second.base(refer, 0);
        const LANGUAGE: u64 = 4;
        second.function(
            (PURE, CALL, 20),
            &["Mover", "lugar", "idioma", "hecho"],
            simple(RESULT),
            &[
                element(simple(I2), IN),
                element(simple(I4), IN | LANGUAGE),
                element(to(POINTER, simple(I2)), RETURNED),
            ],
            (0, 0),
        );
        // With as many arguments as wanted.
        const ANY_COUNT: i16 = -1;
        second.function(
            (PURE, CALL, 21),
            &["Muchos", "saludo", "resto"],
            simple(RESULT),
            &[
                element(simple(TEXT), IN),
                element(to(SAFE_ARRAY, simple(VARIANT)), IN),
            ],
            (ANY_COUNT, 0),
        );
        release(second.finish());

        // One that is only used by name.
        let mut events = make(library, "DSucesos", 4, 6, 0x1000);
        let refer = events.refer(dispatch);
        events.base(refer, 0);
        events.function(
            (DISPATCHED, CALL, 10),
            &["AlPulsar", "tecla"],
            simple(VOID),
            &[element(simple(I2), IN)],
            (0, 0),
        );
        const ON_OBJECT: u32 = 3;
        events.variable((ON_OBJECT, 11), "Ancho", simple(I4), None, 1);
        let events = events.finish();

        // The class that brings them together.
        const CAN_CREATE: u32 = 2;
        let mut class = make(library, "Prueba", 5, 7, CAN_CREATE);
        let refer = class.refer(main);
        class.base(refer, 1);
        let refer = class.refer(events);
        class.base(refer, 3);
        release(class.finish());

        // A module: functions of a library and constants.
        let mut module = make(library, "Funciones", 2, 8, 0);
        let at = module.function(
            (STATIC, CALL, 0x6000_0000),
            &["Pitar", "tono", "tiempo"],
            simple(I4),
            &[element(simple(I4), IN), element(simple(I4), IN)],
            (0, 0),
        );
        good(call!(
            module.object,
            18,
            at,
            wide("kernel32.dll").as_ptr(),
            wide("Beep").as_ptr()
        ));
        let at = module.function(
            (STATIC, CALL, 0x6000_0001),
            &["PorNumero"],
            simple(VOID),
            &[],
            (0, 0),
        );
        good(call!(
            module.object,
            18,
            at,
            wide("oleaut32.dll").as_ptr(),
            161_u64
        ));
        let value = [R8 as u64, 1.5_f64.to_bits(), 0];
        module.variable((CONSTANT, 0x4000_0000), "Mitad", simple(R8), Some(value), 0);
        module.variable(
            (CONSTANT, 0x4000_0001),
            "Saludo",
            simple(TEXT),
            Some(text("¿qué tal?")),
            0,
        );
        release(module.finish());

        good(call!(library, 12));
        for one in [
            color, point, main, events, unknown, dispatch, standard, library,
        ] {
            release(one);
        }
        let _ = null::<u8>();
    }
    println!("hecha");
}
