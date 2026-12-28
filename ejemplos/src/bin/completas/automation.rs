//! `oleaut32`: typed values, lists, dates and errors.

use crate::{Hex, read, release, wide};
use std::ptr::{null, null_mut};

#[repr(C)]
#[derive(Clone, Copy)]
struct Variant {
    kind: u16,
    reserved: [u16; 3],
    data: [u64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Bound {
    count: u32,
    first: i32,
}

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SysAllocString(text: *const u16) -> *mut u16;
    fn SysFreeString(text: *mut u16);
    fn SysStringLen(text: *const u16) -> u32;
    fn VariantInit(variant: *mut Variant);
    fn VariantClear(variant: *mut Variant) -> i32;
    fn VariantCopy(target: *mut Variant, source: *const Variant) -> i32;
    fn VariantCopyInd(target: *mut Variant, source: *const Variant) -> i32;
    fn VariantChangeTypeEx(
        target: *mut Variant,
        source: *const Variant,
        language: u32,
        flags: u16,
        kind: u16,
    ) -> i32;
    fn VarI4FromStr(text: *const u16, language: u32, flags: u32, target: *mut i32) -> i32;
    fn VarR8FromStr(text: *const u16, language: u32, flags: u32, target: *mut f64) -> i32;
    fn VarBoolFromStr(text: *const u16, language: u32, flags: u32, target: *mut i16) -> i32;
    fn VarDateFromStr(text: *const u16, language: u32, flags: u32, target: *mut f64) -> i32;
    fn VarBstrFromR8(value: f64, language: u32, flags: u32, target: *mut *mut u16) -> i32;
    fn VarBstrFromDate(value: f64, language: u32, flags: u32, target: *mut *mut u16) -> i32;
    fn VarBstrCat(left: *const u16, right: *const u16, target: *mut *mut u16) -> i32;
    fn VarBstrCmp(left: *const u16, right: *const u16, language: u32, flags: u32) -> i32;
    fn SystemTimeToVariantTime(time: *const [u16; 8], target: *mut f64) -> i32;
    fn VariantTimeToSystemTime(value: f64, target: *mut [u16; 8]) -> i32;
    fn DosDateTimeToVariantTime(day: u16, time: u16, target: *mut f64) -> i32;
    fn VariantTimeToDosDateTime(value: f64, day: *mut u16, time: *mut u16) -> i32;
    fn SafeArrayCreate(kind: u16, dimensions: u32, bounds: *const Bound) -> u64;
    fn SafeArrayCreateVector(kind: u16, first: i32, count: u32) -> u64;
    fn SafeArrayDestroy(array: u64) -> i32;
    fn SafeArrayCopy(array: u64, target: *mut u64) -> i32;
    fn SafeArrayRedim(array: u64, bound: *const Bound) -> i32;
    fn SafeArrayGetDim(array: u64) -> u32;
    fn SafeArrayGetElemsize(array: u64) -> u32;
    fn SafeArrayGetLBound(array: u64, dimension: u32, target: *mut i32) -> i32;
    fn SafeArrayGetUBound(array: u64, dimension: u32, target: *mut i32) -> i32;
    fn SafeArrayGetVartype(array: u64, target: *mut u16) -> i32;
    fn SafeArrayAccessData(array: u64, target: *mut *mut i32) -> i32;
    fn SafeArrayUnaccessData(array: u64) -> i32;
    fn SafeArrayPutElement(array: u64, indices: *const i32, value: *const u8) -> i32;
    fn SafeArrayGetElement(array: u64, indices: *const i32, value: *mut u8) -> i32;
    fn CreateErrorInfo(target: *mut u64) -> i32;
    fn SetErrorInfo(reserved: u32, error: u64) -> i32;
    fn GetErrorInfo(reserved: u32, target: *mut u64) -> i32;
    fn DispCallFunc(
        object: u64,
        offset: usize,
        convention: u32,
        returns: u16,
        count: u32,
        kinds: *const u16,
        arguments: *const *const Variant,
        result: *mut Variant,
    ) -> i32;
}

/// English, and without whatever the user has changed in their Windows.
const ENGLISH: u32 = 0x409;
const NO_OVERRIDE: u32 = 0x8000_0000;

const I2: u16 = 2;
const I4: u16 = 3;
const R4: u16 = 4;
const R8: u16 = 5;
const CY: u16 = 6;
const DATE: u16 = 7;
const BSTR: u16 = 8;
const ERROR: u16 = 10;
const BOOL: u16 = 11;
const VARIANT: u16 = 12;
const DECIMAL: u16 = 14;
const UI1: u16 = 17;
const UI4: u16 = 19;
const I8: u16 = 20;
const BY_REF: u16 = 0x4000;

fn new(kind: u16, data: u64) -> Variant {
    Variant {
        kind,
        reserved: [0; 3],
        data: [data, 0],
    }
}

fn text(text: &str) -> Variant {
    new(BSTR, unsafe { SysAllocString(wide(text).as_ptr()) } as u64)
}

/// Reads a value. Of the data, only the bytes of that type.
fn show(variant: &Variant) -> String {
    let data = variant.data[0];
    match variant.kind {
        0 => "vacío".into(),
        1 => "nulo".into(),
        I2 => format!("i2 {}", data as i16),
        I4 => format!("i4 {}", data as i32),
        R4 => format!("r4 {:?}", f32::from_bits(data as u32)),
        R8 => format!("r8 {:?}", f64::from_bits(data)),
        CY => format!("cy {}", data as i64),
        DATE => format!("date {:?}", f64::from_bits(data)),
        BSTR => format!("bstr {:?}", unsafe { read(data as *const u16) }),
        BOOL => format!("bool {}", data as i16),
        DECIMAL => format!(
            "dec {:x} {:x} {:x}",
            variant.reserved[0],
            variant.reserved[1] as u32 | (variant.reserved[2] as u32) << 16,
            data
        ),
        UI1 => format!("ui1 {}", data as u8),
        UI4 => format!("ui4 {}", data as u32),
        I8 => format!("i8 {}", data as i64),
        kind => format!("tipo {kind}"),
    }
}

unsafe fn conversions() {
    let sources = [
        new(0, 0),
        new(1, 0),
        new(I2, -5_i16 as u16 as u64),
        new(I4, 70000),
        new(R4, 0.1_f32.to_bits() as u64),
        new(R8, 2.5_f64.to_bits()),
        new(R8, (-3.5_f64).to_bits()),
        new(R8, 1e20_f64.to_bits()),
        new(CY, 12345),
        new(DATE, 45000.75_f64.to_bits()),
        new(BOOL, 0xFFFF),
        new(UI1, 200),
        new(I8, i64::MIN as u64),
        new(ERROR, 5),
        text("12"),
        text(" -7.5 "),
        text("1,234.5"),
        text("1e3"),
        text("&HFF"),
        text("True"),
        text("hola"),
        text(""),
        text("3/14/2024 5:06:07 PM"),
    ];
    let targets = [I2, I4, R4, R8, CY, DATE, BSTR, BOOL, DECIMAL, UI1, UI4, I8];
    for mut source in sources {
        println!("de {}:", show(&source));
        for kind in targets {
            let mut target = new(0, 0);
            let status = unsafe { VariantChangeTypeEx(&mut target, &source, ENGLISH, 0, kind) };
            match status {
                0 => println!("  a {}", show(&target)),
                _ => println!("  a {kind}: {:?}", Hex(status)),
            }
            unsafe { VariantClear(&mut target) };
        }
        unsafe { VariantClear(&mut source) };
    }
}

unsafe fn texts() {
    unsafe {
        for source in [
            "42",
            "-1",
            "2.5",
            "3.5",
            "2147483648",
            "1 2",
            "$5",
            "(5)",
            "5-",
        ] {
            let source_text = wide(source);
            let (mut integer, mut real) = (0, 0.0);
            let first = VarI4FromStr(source_text.as_ptr(), ENGLISH, NO_OVERRIDE, &mut integer);
            let second = VarR8FromStr(source_text.as_ptr(), ENGLISH, NO_OVERRIDE, &mut real);
            println!(
                "{source:?}: {:?} {integer}, {:?} {real:?}",
                Hex(first),
                Hex(second)
            );
        }
        for source in ["true", "False", "#TRUE#", "0", "3", "sí"] {
            let mut value = 9;
            let status = VarBoolFromStr(wide(source).as_ptr(), ENGLISH, NO_OVERRIDE, &mut value);
            println!("{source:?}: {:?} {value}", Hex(status));
        }
        for value in [
            0.0,
            -0.0,
            0.1,
            1.0 / 3.0,
            100000.0,
            1e14,
            1e15,
            1.5e15,
            123456789012345680.0,
            1e-4,
            1.25e-5,
            1e300,
        ] {
            let mut target = null_mut();
            let status = VarBstrFromR8(value, ENGLISH, NO_OVERRIDE, &mut target);
            println!("{value:e}: {:?} {}", Hex(status), read(target));
            SysFreeString(target);
        }
        let (a, b) = (text("uno"), text("Uno"));
        let (left, right) = (a.data[0] as *mut u16, b.data[0] as *mut u16);
        let mut both = null_mut();
        let status = VarBstrCat(left, right, &mut both);
        println!(
            "juntos: {:?} {} {}",
            Hex(status),
            read(both),
            SysStringLen(both)
        );
        println!(
            "comparados: {} {} {} {}",
            VarBstrCmp(left, right, ENGLISH, 0),
            VarBstrCmp(left, right, ENGLISH, 1),
            VarBstrCmp(right, null(), ENGLISH, 0),
            VarBstrCmp(null(), null(), ENGLISH, 0)
        );
        for text in [left, right, both] {
            SysFreeString(text);
        }
    }
}

unsafe fn dates() {
    unsafe {
        for source in [
            "2024-03-14",
            "3/14/2024",
            "14 March 2024",
            "March 14, 2024 1:02 pm",
            "Mar 2024",
            "13:45:30",
            "1:02:03 AM",
            "14/3/2024",
            "2/30/2024",
            "1/1/30",
            "1/1/29",
            "ayer",
        ] {
            let mut value = 0.0;
            let status = VarDateFromStr(wide(source).as_ptr(), ENGLISH, NO_OVERRIDE, &mut value);
            println!("{source:?}: {:?} {value:.6}", Hex(status));
        }
        for value in [
            0.0, 0.5, 1.0, 45000.0, 45000.25, -1.25, 2958465.0, 2958466.0,
        ] {
            let mut target = null_mut();
            let status = VarBstrFromDate(value, ENGLISH, NO_OVERRIDE, &mut target);
            let mut time = [0; 8];
            let valid = VariantTimeToSystemTime(value, &mut time);
            println!(
                "{value}: {:?} {} {valid} {time:?}",
                Hex(status),
                read(target)
            );
            SysFreeString(target);
        }
        for time in [
            [2024, 2, 0, 29, 23, 59, 59, 0],
            [1899, 12, 0, 29, 6, 0, 0, 0],
            [2023, 2, 0, 29, 0, 0, 0, 0],
            [2024, 13, 0, 1, 0, 0, 0, 0],
        ] {
            let mut value = 0.0;
            let valid = SystemTimeToVariantTime(&time, &mut value);
            println!("{time:?}: {valid} {value:.8}");
        }
        let (mut value, mut day, mut time) = (0.0, 0, 0);
        let there = DosDateTimeToVariantTime(0x586E, 0x8A2F, &mut value);
        let back = VariantTimeToDosDateTime(value, &mut day, &mut time);
        println!("MS-DOS: {there} {value:.8} {back} {day:#x} {time:#x}");
    }
}

unsafe fn arrays() {
    unsafe {
        let bounds = [
            Bound { count: 2, first: 1 },
            Bound {
                count: 3,
                first: -1,
            },
        ];
        let array = SafeArrayCreate(I4, 2, bounds.as_ptr());
        let (mut low, mut high, mut kind) = (0, 0, 0);
        for dimension in 0..4 {
            let first = SafeArrayGetLBound(array, dimension, &mut low);
            let second = SafeArrayGetUBound(array, dimension, &mut high);
            println!(
                "dimensión {dimension}: {:?} {low} {:?} {high}",
                Hex(first),
                Hex(second)
            );
        }
        let status = SafeArrayGetVartype(array, &mut kind);
        println!(
            "{} de {} bytes, {:?} {kind}",
            SafeArrayGetDim(array),
            SafeArrayGetElemsize(array),
            Hex(status)
        );
        for (number, indices) in [[1, -1], [2, -1], [1, 0], [2, 1], [3, 0], [0, 0]]
            .iter()
            .enumerate()
        {
            let value = number as i32 + 10;
            let status = SafeArrayPutElement(array, indices.as_ptr(), (&raw const value).cast());
            println!("{indices:?} = {value}: {:?}", Hex(status));
        }
        let mut data = null_mut();
        let status = SafeArrayAccessData(array, &mut data);
        println!(
            "datos: {:?} {:?}",
            Hex(status),
            std::slice::from_raw_parts(data, 6)
        );
        println!("en uso: {:?}", Hex(SafeArrayDestroy(array)));
        SafeArrayUnaccessData(array);
        println!("borrada: {:?}", Hex(SafeArrayDestroy(array)));

        let array = SafeArrayCreateVector(BSTR, 0, 2);
        for (index, word) in ["cero", "uno"].iter().enumerate() {
            let word = text(word);
            let index = index as i32;
            SafeArrayPutElement(array, &index, word.data[0] as *const u8);
            SysFreeString(word.data[0] as *mut u16);
        }
        let mut copy = 0;
        let copied = SafeArrayCopy(array, &mut copy);
        let larger = SafeArrayRedim(array, &Bound { count: 3, first: 0 });
        println!("copia: {:?}, más grande: {:?}", Hex(copied), Hex(larger));
        // Which slots are really left without text, in the list and in a copy.
        SafeArrayPutElement(array, &1, null());
        let mut second = 0;
        SafeArrayCopy(array, &mut second);
        for array in [array, second] {
            let mut data = null_mut();
            SafeArrayAccessData(array, &mut data);
            let texts = std::slice::from_raw_parts(data.cast::<u64>(), 3);
            println!(
                "nulos: {:?}",
                texts.iter().map(|text| *text == 0).collect::<Vec<_>>()
            );
            SafeArrayUnaccessData(array);
        }
        SafeArrayDestroy(second);
        for array in [array, copy] {
            for index in 0..3 {
                let mut word: *mut u16 = null_mut();
                let status = SafeArrayGetElement(array, &index, (&raw mut word).cast());
                println!("{index}: {:?} {}", Hex(status), read(word));
                SysFreeString(word);
            }
            SafeArrayDestroy(array);
        }
    }
}

unsafe fn copies() {
    unsafe {
        let mut source = text("original");
        let mut copy = new(0, 0);
        VariantInit(&mut copy);
        let status = VariantCopy(&mut copy, &source);
        println!(
            "copiado: {:?} {} otro: {}",
            Hex(status),
            show(&copy),
            copy.data[0] != source.data[0]
        );
        let reference = new(BY_REF | BSTR, &raw mut source.data[0] as u64);
        println!(
            "referencia: {:?}",
            Hex(VariantCopyInd(&mut copy, &reference))
        );
        println!("queda: {}", show(&copy));
        let inner = new(BY_REF | VARIANT, &raw const reference as u64);
        println!(
            "doble: {:?} {}",
            Hex(VariantCopyInd(&mut copy, &inner)),
            show(&copy)
        );
        println!("borrado: {:?} {}", Hex(VariantClear(&mut copy)), copy.kind);
        println!("raro: {:?}", Hex(VariantClear(&mut new(0x99, 0))));
        VariantClear(&mut source);
    }
}

extern "system" fn mix(object: u64, a: i32, b: f64, c: *const u16, d: f32, e: i16) -> f64 {
    let own = object != 0;
    println!("llamada: {own} {a} {b} {} {d} {e}", unsafe { read(c) });
    b * 2.0
}

unsafe fn calls() {
    let table = [
        0,
        mix as extern "system" fn(_, _, _, _, _, _) -> _ as usize as u64,
    ];
    let object = table.as_ptr();
    let word = text("cadena");
    let values = [
        new(I4, -3_i32 as u32 as u64),
        new(R8, 1.25_f64.to_bits()),
        word,
        new(R4, 0.5_f32.to_bits() as u64),
        new(I2, 7),
    ];
    let kinds = [I4, R8, BSTR, R4, I2];
    let arguments: Vec<*const Variant> = values.iter().map(|v| v as *const Variant).collect();
    let mut result = new(0, 0);
    unsafe {
        let status = DispCallFunc(
            &raw const object as u64,
            8,
            4,
            R8,
            5,
            kinds.as_ptr(),
            arguments.as_ptr(),
            &mut result,
        );
        println!("resultado: {:?} {}", Hex(status), show(&result));
        SysFreeString(word.data[0] as *mut u16);
    }
}

unsafe fn errors() {
    use crate::method;
    use std::mem::transmute;
    const IERRORINFO: u128 = 0x1CF2B120_547D_101B_8E65_08002B2BD119;
    unsafe {
        let mut create = 0;
        println!("nuevo: {:?}", Hex(CreateErrorInfo(&mut create)));
        let set_description: extern "system" fn(u64, *const u16) -> i32 =
            transmute(method(create, 5));
        set_description(create, wide("algo va mal").as_ptr());
        let id = guid(IERRORINFO);
        let mut error = 0;
        let query: extern "system" fn(u64, *const [u8; 16], *mut u64) -> i32 =
            transmute(method(create, 0));
        println!("como error: {:?}", Hex(query(create, &id, &mut error)));
        println!("puesto: {:?}", Hex(SetErrorInfo(0, error)));
        release(error);
        release(create);
        let mut found = 0;
        println!("leído: {:?}", Hex(GetErrorInfo(0, &mut found)));
        let get_description: extern "system" fn(u64, *mut *mut u16) -> i32 =
            transmute(method(found, 5));
        let mut description = null_mut();
        get_description(found, &mut description);
        println!("dice: {}", read(description));
        SysFreeString(description);
        println!("quedan: {}", release(found));
        found = 9;
        let status = GetErrorInfo(0, &mut found);
        println!("ya no: {:?} {found}", Hex(status));
    }
}

/// The bytes of an identifier written as a number.
pub fn guid(id: u128) -> [u8; 16] {
    let mut bytes = id.to_be_bytes();
    bytes[..4].reverse();
    bytes[4..6].reverse();
    bytes[6..8].reverse();
    bytes
}

pub fn run() {
    unsafe {
        conversions();
        texts();
        dates();
        arrays();
        copies();
        calls();
        errors();
    }
}
