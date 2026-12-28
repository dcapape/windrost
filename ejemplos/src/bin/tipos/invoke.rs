//! Llamar por el nombre: un objeto cuyo `IDispatch` se lo deja todo a la biblioteca de tipos,
//! uno de `CreateStdDispatch` y otro descrito con `CreateDispTypeInfo`; y las estructuras, con
//! `IRecordInfo`.

use crate::create::{Guid, guid};
use crate::{call, field, method, null, release, take, wide};
use std::ffi::c_void;

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadTypeLibEx(file: *const u16, how: u32, target: *mut u64) -> i32;
    fn CreateStdDispatch(outer: u64, object: *mut c_void, information: u64, new: *mut u64) -> i32;
    fn CreateDispTypeInfo(data: *const InterfaceData, language: u32, target: *mut u64) -> i32;
    fn GetRecordInfoFromTypeInfo(information: u64, target: *mut u64) -> i32;
    fn SysAllocString(text: *const u16) -> *const u16;
    fn VariantClear(value: *mut u8) -> i32;
    fn VariantCopy(target: *mut Value, source: *const Value) -> i32;
    fn SafeArrayCreateVectorEx(kind: u16, first: i32, count: u32, extra: u64) -> *mut u8;
    fn SafeArrayPutElement(array: *mut u8, index: *const i32, value: *const u8) -> i32;
    fn SafeArrayGetElement(array: *mut u8, index: *const i32, value: *mut u8) -> i32;
    fn SafeArrayGetVartype(array: *mut u8, kind: *mut u16) -> i32;
    fn SafeArrayGetUBound(array: *mut u8, dimension: u32, last: *mut i32) -> i32;
    fn SafeArrayDestroy(array: *mut u8) -> i32;
    fn SetErrorInfo(reserved: u32, error: u64) -> i32;
    fn CreateErrorInfo(target: *mut u64) -> i32;
}

/// `VARIANT`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Value {
    kind: u64,
    data: u64,
    more: u64,
}

const EMPTY: Value = value(0, 0);
const I2: u16 = 2;
const I4: u16 = 3;
const R8: u16 = 5;
const TEXT: u16 = 8;
const ERROR: u16 = 10;
const BOOL: u16 = 11;
const VARIANT: u16 = 12;
const RECORD: u16 = 36;
const ARRAY: u16 = 0x2000;
const BY_REFERENCE: u16 = 0x4000;
/// `DISP_E_PARAMNOTFOUND`: el argumento que no se da.
const MISSING: Value = value(ERROR, 0x8002_0004);

const fn value(kind: u16, data: u64) -> Value {
    Value {
        kind: kind as u64,
        data,
        more: 0,
    }
}

unsafe fn clear(value: &mut Value) -> i32 {
    unsafe { VariantClear((&raw mut *value).cast()) }
}

fn number(number: i32) -> Value {
    value(I4, number as u32 as u64)
}

fn text(content: &str) -> Value {
    value(TEXT, unsafe { SysAllocString(wide(content).as_ptr()) }
        as u64)
}

unsafe fn shown(value: &Value) -> String {
    unsafe {
        let data = value.data;
        match value.kind as u16 {
            0 => "vacío".into(),
            I2 => format!("i2 {}", data as i16),
            I4 => format!("i4 {}", data as i32),
            R8 => format!("r8 {}", f64::from_bits(data)),
            TEXT => format!("texto «{}»", peek(data)),
            ERROR => format!("error {:#x}", data as u32),
            BOOL => format!("lógico {}", data as i16),
            kind if kind & BY_REFERENCE != 0 => format!("dirección de {:#x}", kind & 0xFFF),
            kind => format!("de tipo {kind:#x}"),
        }
    }
}

unsafe fn peek(text: u64) -> String {
    unsafe {
        let mut end = text as *const u16;
        while !end.is_null() && *end != 0 {
            end = end.add(1);
        }
        let length = (end as u64 - text) / 2;
        let units = (0..length as usize).map(|at| *(text as *const u16).add(at));
        String::from_utf16_lossy(&units.collect::<Vec<_>>())
    }
}

static DISPATCH: Guid = guid(0x2_0400, 0xC000_0000_0000_0046);

// --- El objeto ---

#[repr(C)]
struct Object {
    table: *const [*const (); 14],
    information: u64,
    name: String,
}

static TABLE: Shared = Shared([
    query as *const (),
    count as *const (),
    count as *const (),
    has_information as *const (),
    get_information as *const (),
    ids_of_names as *const (),
    invoke as *const (),
    add as *const (),
    name as *const (),
    set_name as *const (),
    paint as *const (),
    maybe as *const (),
    travel as *const (),
    many as *const (),
]);

struct Shared([*const (); 14]);

// SAFETY: solo hay direcciones de funciones, que no cambian.
unsafe impl Sync for Shared {}

unsafe extern "system" fn query(this: *mut Object, _: u64, target: *mut *mut Object) -> i32 {
    unsafe { *target = this };
    0
}

extern "system" fn count(_: *mut Object) -> u32 {
    1
}

unsafe extern "system" fn has_information(_: *mut Object, target: *mut u32) -> i32 {
    unsafe { *target = 1 };
    0
}

unsafe extern "system" fn get_information(
    this: *mut Object,
    _: u32,
    _: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        call!((*this).information, 1);
        *target = (*this).information;
    }
    0
}

unsafe extern "system" fn ids_of_names(
    this: *mut Object,
    _: u64,
    names: u64,
    count: u32,
    _: u32,
    ids: u64,
) -> i32 {
    unsafe { call!((*this).information, 10, names, count, ids) }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn invoke(
    this: *mut Object,
    id: i32,
    _: u64,
    _: u32,
    flags: u16,
    arguments: u64,
    result: u64,
    exception: u64,
    wrong: u64,
) -> i32 {
    unsafe {
        let information = (*this).information;
        call!(
            information,
            11,
            this as u64,
            id,
            flags,
            arguments,
            result,
            exception,
            wrong
        )
    }
}

unsafe extern "system" fn add(_: *mut Object, a: i32, b: i32, total: *mut i32) -> i32 {
    println!("    Sumar({a}, {b})");
    if a == 13 {
        unsafe { fail() };
        return 0x8004_1234_u32 as i32;
    }
    unsafe { *total = a.wrapping_add(b) };
    0
}

/// Deja dicho en qué ha fallado, para que llegue como excepción.
unsafe fn fail() {
    unsafe {
        let mut error = 0;
        CreateErrorInfo(&mut error);
        call!(error, 4, wide("prueba").as_ptr());
        call!(error, 5, wide("No me gusta el trece").as_ptr());
        call!(error, 6, wide("ayuda.chm").as_ptr());
        call!(error, 7, 13_u32);
        // `IErrorInfo` está detrás de `QueryInterface`.
        static ERROR_INFO: Guid = guid(0x1CF2_B120, 0x547D_101B_8E65_0800_2B2B_D119);
        let mut given = 0;
        call!(error, 0, &raw const ERROR_INFO, &mut given);
        SetErrorInfo(0, given);
        release(given);
        release(error);
    }
}

unsafe extern "system" fn name(this: *mut Object, target: *mut *const u16) -> i32 {
    unsafe { *target = SysAllocString(wide(&(*this).name).as_ptr()) };
    0
}

unsafe extern "system" fn set_name(this: *mut Object, new: *const u16) -> i32 {
    unsafe { (*this).name = peek(new as u64) };
    0
}

extern "system" fn paint(_: *mut Object, color: i32, _: u64, _: u64) -> i32 {
    println!("    Pintar({color})");
    0
}

unsafe extern "system" fn many(_: *mut Object, greeting: *const u16, rest: *mut u8) -> i32 {
    unsafe {
        let mut last = -1;
        SafeArrayGetUBound(rest, 1, &mut last);
        println!("    Muchos(«{}», {} más)", peek(greeting as u64), last + 1);
        for at in 0..=last {
            let mut one = EMPTY;
            SafeArrayGetElement(rest, &at, (&raw mut one).cast());
            println!("      {}", shown(&one));
            clear(&mut one);
        }
    }
    0
}

unsafe extern "system" fn maybe(_: *mut Object, given: *const Value, target: *mut Value) -> i32 {
    unsafe {
        println!("    Quizas({})", shown(&*given));
        VariantCopy(target, given)
    }
}

extern "system" fn travel(_: *mut Object, place: i16, language: u32, done: *mut i16) -> i32 {
    println!("    Mover({place}, {language:#x})");
    // SAFETY: lo da la función que llama.
    unsafe { *done = place + 1 };
    0
}

// --- Las llamadas ---

const CALL: u16 = 1;
const GET: u16 = 2;
const PUT: u16 = 4;

/// Los argumentos van aquí en el orden en que se escriben; los que tienen nombre, al final.
unsafe fn ask(object: u64, what: &str, id: i32, flags: u16, given: &[Value], names: &[i32]) {
    #[repr(C)]
    struct Arguments {
        values: *mut Value,
        names: *const i32,
        count: u32,
        named: u32,
    }
    unsafe {
        // Los de nombre, delante; después, los demás, del último al primero.
        let (plain, named) = given.split_at(given.len() - names.len());
        let mut values: Vec<Value> = named.iter().chain(plain.iter().rev()).copied().collect();
        let arguments = Arguments {
            values: values.as_mut_ptr(),
            names: names.as_ptr(),
            count: values.len() as u32,
            named: names.len() as u32,
        };
        let mut result = EMPTY;
        let mut exception = [0_u64; 8];
        let mut wrong = 99_u32;
        println!("  {what}");
        let none = [0_u64; 2];
        let done = call!(
            object,
            6,
            id,
            none.as_ptr(),
            0x409_u32,
            flags,
            &raw const arguments,
            &mut result,
            &mut exception,
            &mut wrong
        );
        println!("    = {done:#x} {}, argumento {wrong}", shown(&result));
        if done == 0x8002_0009_u32 as i32 {
            let [code, source, text, file, topic, ..] = exception;
            let parts = [source, text, file].map(|part| take(part as *const u16));
            println!(
                "    excepción {code:#x} {parts:?} {topic} {:#x}",
                exception[7] as u32
            );
        }
        clear(&mut result);
        values.iter_mut().for_each(|one| {
            clear(one);
        });
    }
}

unsafe fn calls(object: u64) {
    /// `DISPID_PROPERTYPUT`.
    const NEW: i32 = -3;
    unsafe {
        let ids = |names: &[&str]| {
            let wides: Vec<Vec<u16>> = names.iter().map(|name| wide(name)).collect();
            let list: Vec<*const u16> = wides.iter().map(|name| name.as_ptr()).collect();
            let mut ids = vec![0_i32; names.len()];
            let none = [0_u64; 2];
            let count = names.len();
            let done = call!(
                object,
                5,
                none.as_ptr(),
                list.as_ptr(),
                count,
                0_u32,
                ids.as_mut_ptr() as u64
            );
            println!("  números de {names:?}: {done:#x} {ids:?}");
        };
        ids(&["Sumar"]);
        ids(&["sumar", "B", "a"]);
        ids(&["Sumar", "c", "b"]);
        ids(&["NOMBRE"]);
        ids(&["Nada", "a"]);
        ids(&["AddRef"]);

        ask(object, "sumar", 1, CALL, &[number(2), number(3)], &[]);
        ask(object, "con textos", 1, CALL, &[text("20"), text("1")], &[]);
        ask(object, "sin el segundo", 1, CALL, &[number(2)], &[]);
        ask(
            object,
            "dejando el segundo",
            1,
            CALL,
            &[number(2), MISSING],
            &[],
        );
        ask(
            object,
            "dejando el primero",
            1,
            CALL,
            &[MISSING, number(2)],
            &[],
        );
        ask(object, "sin ninguno", 1, CALL, &[], &[]);
        let three = [number(1), number(2), number(3)];
        ask(object, "con uno de más", 1, CALL, &three, &[]);
        ask(
            object,
            "con otro tipo",
            1,
            CALL,
            &[number(1), text("uno")],
            &[],
        );
        let large = value(R8, 1e30_f64.to_bits());
        ask(object, "sin que quepa", 1, CALL, &[large, number(1)], &[]);
        ask(
            object,
            "por nombre",
            1,
            CALL,
            &[number(7), number(8)],
            &[1, 0],
        );
        ask(
            object,
            "uno por nombre",
            1,
            CALL,
            &[number(7), number(8)],
            &[1],
        );
        ask(
            object,
            "un nombre que no está",
            1,
            CALL,
            &[number(7), number(8)],
            &[9],
        );
        let mut own = 40_i32;
        let by_address = value(I4 | BY_REFERENCE, &raw mut own as u64);
        ask(
            object,
            "por dirección",
            1,
            CALL,
            &[by_address, number(2)],
            &[],
        );
        let mut inner = text("41");
        let by_variant = value(VARIANT | BY_REFERENCE, &raw mut inner as u64);
        ask(
            object,
            "por otro valor",
            1,
            CALL,
            &[by_variant, number(1)],
            &[],
        );
        clear(&mut inner);
        ask(object, "falla", 1, CALL, &[number(13), number(3)], &[]);
        ask(
            object,
            "sumar o leer",
            1,
            CALL | GET,
            &[number(2), number(3)],
            &[],
        );
        ask(
            object,
            "leer lo que no se lee",
            1,
            GET,
            &[number(2), number(3)],
            &[],
        );

        ask(object, "nombre", 0, GET, &[], &[]);
        ask(object, "poner nombre", 0, PUT, &[text("nuevo")], &[NEW]);
        ask(object, "nombre", 0, CALL | GET, &[], &[]);
        ask(object, "poner un número", 0, PUT, &[number(12)], &[NEW]);
        ask(object, "nombre", 0, GET, &[], &[]);
        ask(object, "poner sin decirlo", 0, PUT, &[text("otro")], &[]);
        ask(object, "nombre con argumento", 0, GET, &[number(1)], &[]);

        ask(object, "pintar", 3, CALL, &[number(2)], &[]);
        ask(object, "quizás", 4, CALL, &[], &[]);
        ask(object, "quizás con algo", 4, CALL, &[text("algo")], &[]);
        let truth = value(BOOL, 0xFFFF);
        ask(object, "quizás lógico", 4, CALL, &[truth], &[]);
        ask(object, "no está", 99, CALL, &[], &[]);
        ask(object, "mover", 20, CALL, &[number(6)], &[]);
        let some = [text("a"), number(5), text("z"), truth];
        ask(object, "muchos", 21, CALL, &some, &[]);
        ask(object, "muchos, sin más", 21, CALL, &[number(2)], &[]);
        ask(object, "muchos, sin ninguno", 21, CALL, &[], &[]);
    }
}

// --- Descrito por el programa ---

#[repr(C)]
struct InterfaceData {
    methods: *const MethodData,
    count: u32,
}

#[repr(C)]
struct MethodData {
    name: *const u16,
    parameters: *const ParameterData,
    id: i32,
    index: u32,
    convention: u32,
    count: u32,
    flags: u16,
    returned: u16,
}

#[repr(C)]
struct ParameterData {
    name: *const u16,
    kind: u16,
}

unsafe extern "system" fn twice(_: u64, given: i32, part: f64) -> f64 {
    println!("    Doble({given}, {part})");
    given as f64 * 2.0 + part
}

extern "system" fn greet(_: u64, text: *const u16) {
    // SAFETY: es un texto de los de COM.
    println!("    Saludar({})", unsafe { peek(text as u64) });
}

unsafe fn described() {
    unsafe {
        let names = ["Doble", "cuanto", "parte", "Saludar", "aQuien"].map(wide);
        let name = |at: usize| names[at].as_ptr();
        let numbers = [(1, I4), (2, R8)].map(|(at, kind)| ParameterData {
            name: name(at),
            kind,
        });
        let texts = [ParameterData {
            name: name(4),
            kind: TEXT,
        }];
        const STANDARD: u32 = 4;
        let method = |at, parameters: &[ParameterData], id, index, returned| MethodData {
            name: name(at),
            parameters: parameters.as_ptr(),
            id,
            index,
            convention: STANDARD,
            count: parameters.len() as u32,
            flags: CALL,
            returned,
        };
        let methods = [method(0, &numbers, 50, 0, R8), method(3, &texts, 51, 1, 0)];
        let data = InterfaceData {
            methods: methods.as_ptr(),
            count: methods.len() as u32,
        };
        let mut information = 0;
        let done = CreateDispTypeInfo(&data, 0, &mut information);
        println!("CreateDispTypeInfo: {done:#x}");
        let table = [twice as *const (), greet as *const ()];
        let mut own = Object {
            table: table.as_ptr().cast(),
            information,
            name: String::new(),
        };
        let mut standard = 0;
        let done = CreateStdDispatch(0, (&raw mut own).cast(), information, &mut standard);
        println!("CreateStdDispatch: {done:#x}");
        let half = value(R8, 0.5_f64.to_bits());
        // El `IDispatch` sale de `QueryInterface`.
        let mut object = 0;
        let done = call!(standard, 0, &raw const DISPATCH, &mut object);
        println!("IDispatch: {done:#x}");
        ask(object, "doble", 50, CALL, &[number(4), half], &[]);
        ask(
            object,
            "doble al revés",
            50,
            CALL,
            &[half, number(4)],
            &[1, 0],
        );
        ask(object, "saludar", 51, CALL, &[text("mundo")], &[]);
        release(object);
        release(standard);
        release(information);
    }
}

// --- Las estructuras ---

/// `Punto`, en un programa de 64 bits.
#[repr(C)]
struct Point {
    bytes: [u64; 16],
}

unsafe fn records(library: u64) {
    unsafe {
        let mut information = 0;
        call!(library, 4, 1_u32, &mut information);
        let mut record = 0;
        let done = GetRecordInfoFromTypeInfo(information, &mut record);
        println!("GetRecordInfoFromTypeInfo: {done:#x}");
        if done != 0 {
            return;
        }
        let (mut size, mut name, mut count) = (0_u32, null::<u16>(), 0_u32);
        call!(record, 7, &mut name);
        call!(record, 8, &mut size);
        call!(record, 14, &mut count, 0_u64);
        let mut names = vec![null::<u16>(); count as usize];
        call!(record, 14, &mut count, names.as_mut_ptr() as u64);
        let names: Vec<_> = names.into_iter().map(|name| take(name)).collect();
        println!("  {:?}: {size} bytes, {names:?}", take(name));

        let mut point = Point { bytes: [0; 16] };
        let place = &raw mut point as u64;
        println!("  empieza: {:#x}", call!(record, 3, place));
        let put = |name: &str, mut value: Value| {
            let done = call!(record, 12, 4_u32, place, wide(name).as_ptr(), &mut value);
            println!("  poner {name}: {done:#x}");
            clear(&mut value);
        };
        let get = |place: u64, name: &str| {
            let mut value = EMPTY;
            let done = call!(record, 10, place, wide(name).as_ptr(), &mut value);
            println!("  {name}: {done:#x} {}", shown(&value));
            clear(&mut value);
        };
        put("x", text("7"));
        put("Y", value(R8, 2.5_f64.to_bits()));
        put("nombre", text("el primero"));
        put("nombre", text("el segundo"));
        put("color", number(2));
        put("nada", number(2));
        put("x", text("siete"));
        let show = |place| ["x", "y", "nombre", "color", "nada"].map(|name| get(place, name));
        show(place);
        // Va todo lo junto que permite un ajuste de cuatro.
        const NAME: usize = 12;
        let (x, y) = (field::<i16>(place, 0), field::<f64>(place, 4));
        println!("  en su sitio: {x} {y} «{}»", peek(field(place, NAME)));

        type Create = unsafe extern "system" fn(u64) -> u64;
        let other = method::<Create>(record, 16)(record);
        println!("  copiar: {:#x}", call!(record, 5, place, other));
        let is_other = field::<u64>(other, NAME) != field(place, NAME);
        println!("  otro texto: {is_other}");
        println!("  vaciar: {:#x}", call!(record, 4, place));
        show(place);
        show(other);

        // En un `VARIANT` y en una lista.
        call!(record, 1);
        let mut whole = value(RECORD, other);
        whole.more = record;
        let mut copy = EMPTY;
        println!("  copiar el valor: {:#x}", VariantCopy(&mut copy, &whole));
        println!(
            "  es otro: {}",
            copy.data != whole.data && copy.more == record
        );
        println!("  soltarlo: {:#x}", clear(&mut whole));
        get(copy.data, "nombre");
        let list = SafeArrayCreateVectorEx(RECORD, 0, 3, record);
        let mut kind = 0;
        let done = SafeArrayGetVartype(list, &mut kind);
        println!("  lista: {} {done:#x} {kind}", !list.is_null());
        let done = SafeArrayPutElement(list, &1, copy.data as *const u8);
        println!("  poner en la lista: {done:#x}");
        let mut out = Point { bytes: [0; 16] };
        let out = &raw mut out;
        println!("  leer: {:#x}", SafeArrayGetElement(list, &1, out.cast()));
        get(out as u64, "nombre");
        let mut lists = value(RECORD | ARRAY, list as u64);
        let mut again = EMPTY;
        println!("  copiar la lista: {:#x}", VariantCopy(&mut again, &lists));
        println!("  soltarla: {:#x}", clear(&mut lists));
        println!(
            "  leer: {:#x}",
            SafeArrayGetElement(again.data as *mut u8, &1, out.cast())
        );
        get(out as u64, "nombre");
        call!(record, 4, out as u64);
        println!("  soltarla: {:#x}", SafeArrayDestroy(again.data as *mut u8));
        println!("  soltarlo: {:#x}", clear(&mut copy));
        let same = method::<unsafe extern "system" fn(u64, u64) -> i32>(record, 15);
        println!("  es la misma: {}", same(record, record));
        release(record);
        release(information);
    }
}

pub unsafe fn run(file: &str) {
    unsafe {
        let mut library = 0;
        let done = LoadTypeLibEx(wide(file).as_ptr(), 2, &mut library);
        println!("LoadTypeLibEx: {done:#x}");
        if done != 0 {
            return;
        }
        for (name, index) in [("IPrueba2", 7_u32), ("IPrueba", 6)] {
            let mut information = 0;
            call!(library, 4, index, &mut information);
            println!("{name}, con ITypeInfo::Invoke");
            let object = Box::into_raw(Box::new(Object {
                table: &raw const TABLE.0,
                information,
                name: "el de antes".into(),
            }));
            calls(object as u64);
            println!("{name}, con CreateStdDispatch");
            let mut standard = 0;
            let done = CreateStdDispatch(0, object.cast(), information, &mut standard);
            println!("  {done:#x}");
            let mut inner = 0;
            call!(standard, 0, &raw const DISPATCH, &mut inner);
            ask(inner, "sumar", 1, CALL, &[number(2), number(3)], &[]);
            ask(inner, "nombre", 0, GET, &[], &[]);
            release(inner);
            release(standard);
            release(information);
            drop(Box::from_raw(object));
        }
        described();
        records(library);
        release(library);
    }
}
