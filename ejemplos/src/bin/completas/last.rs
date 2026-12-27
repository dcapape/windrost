//! Las últimas funciones que se han completado. Lo que se espera sale de la documentación de
//! Microsoft.

use crate::own::check;
use crate::{done, read, wide};
use std::ptr::{null, null_mut};

type Variant = [u64; 3];

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SysAllocString(text: *const u16) -> *mut u16;
    fn VarAdd(a: *const Variant, b: *const Variant, target: *mut Variant) -> i32;
    fn VarSub(a: *const Variant, b: *const Variant, target: *mut Variant) -> i32;
    fn VarMul(a: *const Variant, b: *const Variant, target: *mut Variant) -> i32;
    fn VarDiv(a: *const Variant, b: *const Variant, target: *mut Variant) -> i32;
    fn VarMod(a: *const Variant, b: *const Variant, target: *mut Variant) -> i32;
    fn VarIdiv(a: *const Variant, b: *const Variant, target: *mut Variant) -> i32;
    fn VarPow(a: *const Variant, b: *const Variant, target: *mut Variant) -> i32;
    fn VarCat(a: *const Variant, b: *const Variant, target: *mut Variant) -> i32;
    fn VarAnd(a: *const Variant, b: *const Variant, target: *mut Variant) -> i32;
    fn VarOr(a: *const Variant, b: *const Variant, target: *mut Variant) -> i32;
    fn VarNot(a: *const Variant, target: *mut Variant) -> i32;
    fn VarNeg(a: *const Variant, target: *mut Variant) -> i32;
    fn VarInt(a: *const Variant, target: *mut Variant) -> i32;
    fn VarFix(a: *const Variant, target: *mut Variant) -> i32;
    fn VarRound(a: *const Variant, decimals: i32, target: *mut Variant) -> i32;
    fn VarParseNumFromStr(
        text: *const u16,
        language: u32,
        flags: u32,
        parts: *mut [i32; 6],
        digits: *mut u8,
    ) -> i32;
    fn VarNumFromParseNum(
        parts: *const [i32; 6],
        digits: *const u8,
        wanted: u32,
        target: *mut Variant,
    ) -> i32;
}

const NULL: Variant = [1, 0, 0];
const OVERFLOW: i32 = 0x8002_000A_u32 as i32;
const BY_ZERO: i32 = 0x8002_0012_u32 as i32;

fn short(value: i16) -> Variant {
    [2, value as u16 as u64, 0]
}

fn long(value: i32) -> Variant {
    [3, value as u32 as u64, 0]
}

fn real(value: f64) -> Variant {
    [5, value.to_bits(), 0]
}

fn money(value: i64) -> Variant {
    [6, value as u64, 0]
}

fn date(value: f64) -> Variant {
    [7, value.to_bits(), 0]
}

fn text(value: &str) -> Variant {
    [8, unsafe { SysAllocString(wide(value).as_ptr()) } as u64, 0]
}

fn flag(value: bool) -> Variant {
    [11, if value { 0xFFFF } else { 0 }, 0]
}

/// El tipo y el valor, para compararlos.
unsafe fn shown(value: &Variant) -> (u16, String) {
    let bits = value[1];
    let text = match value[0] as u16 {
        0 | 1 => String::new(),
        2 | 11 => (bits as i16).to_string(),
        3 => (bits as i32).to_string(),
        5 | 7 => f64::from_bits(bits).to_string(),
        6 | 20 => (bits as i64).to_string(),
        8 => unsafe { read(bits as *const u16) },
        17 => (bits as u8).to_string(),
        _ => format!("{bits:#x}"),
    };
    (value[0] as u16, text)
}

type Two = unsafe extern "system" fn(*const Variant, *const Variant, *mut Variant) -> i32;
type One = unsafe extern "system" fn(*const Variant, *mut Variant) -> i32;

unsafe fn two(function: Two, a: Variant, b: Variant) -> Result<(u16, String), i32> {
    let mut result = [0; 3];
    match unsafe { function(&a, &b, &mut result) } {
        0 => Ok(unsafe { shown(&result) }),
        status => Err(status),
    }
}

unsafe fn one(function: One, a: Variant) -> Result<(u16, String), i32> {
    let mut result = [0; 3];
    match unsafe { function(&a, &mut result) } {
        0 => Ok(unsafe { shown(&result) }),
        status => Err(status),
    }
}

unsafe fn arithmetic() {
    let give = |kind: u16, value: &str| Ok((kind, value.to_string()));
    unsafe {
        check("2 + 3", two(VarAdd, short(2), short(3)), give(2, "5"));
        check(
            "se pasa",
            two(VarAdd, short(32_000), short(1000)),
            give(3, "33000"),
        );
        check(
            "se pasa más",
            two(VarAdd, long(i32::MAX), long(1)),
            give(5, "2147483648"),
        );
        check("textos", two(VarAdd, text("1"), text("2")), give(8, "12"));
        check(
            "texto y número",
            two(VarAdd, text("1.5"), short(2)),
            give(5, "3.5"),
        );
        check("con nada", two(VarAdd, NULL, short(2)), give(1, ""));
        check(
            "dinero",
            two(VarAdd, money(15_000), short(1)),
            give(6, "25000"),
        );
        check(
            "fecha y días",
            two(VarAdd, date(100.5), short(2)),
            give(7, "102.5"),
        );
        check(
            "entre fechas",
            two(VarSub, date(100.0), date(98.0)),
            give(5, "2"),
        );
        check(
            "sí menos uno",
            two(VarSub, flag(true), short(1)),
            give(2, "-2"),
        );
        check(
            "producto",
            two(VarMul, short(300), short(300)),
            give(3, "90000"),
        );
        check("división", two(VarDiv, short(7), short(2)), give(5, "3.5"));
        check("entre cero", two(VarDiv, short(7), short(0)), Err(BY_ZERO));
        check("resto", two(VarMod, long(-7), long(3)), give(3, "-1"));
        check("cociente", two(VarIdiv, real(7.6), short(3)), give(3, "2"));
        check(
            "potencia",
            two(VarPow, short(2), short(10)),
            give(5, "1024"),
        );
        check(
            "demasiado",
            two(VarPow, real(10.0), real(400.0)),
            Err(OVERFLOW),
        );
        check("unir", two(VarCat, short(1), flag(true)), give(8, "1True"));
        check("y", two(VarAnd, short(12), long(10)), give(3, "8"));
        check("no y nada", two(VarAnd, flag(false), NULL), give(11, "0"));
        check("sí y nada", two(VarAnd, flag(true), NULL), give(1, ""));
        check("sí o nada", two(VarOr, flag(true), NULL), give(11, "-1"));
        check("no", one(VarNot, flag(true)), give(11, "0"));
        check("bits al revés", one(VarNot, short(5)), give(2, "-6"));
        check(
            "cambiar de signo",
            one(VarNeg, short(i16::MIN)),
            give(3, "32768"),
        );
        check("hacia abajo", one(VarInt, real(-2.5)), give(5, "-3"));
        check("hacia el cero", one(VarFix, real(-2.5)), give(5, "-2"));
        let mut result = [0; 3];
        VarRound(&real(2.345), 1, &mut result);
        check("redondear", shown(&result), (5, "2.3".into()));

        let (mut parts, mut digits) = ([30, 0xFFFF, 0, 0, 0, 0], [0; 30]);
        let status = VarParseNumFromStr(
            wide("-1,200.50").as_ptr(),
            0x409,
            0,
            &mut parts,
            digits.as_mut_ptr(),
        );
        check(
            "cifras",
            (status, parts[0], parts[5], &digits[..5]),
            (0, 5, -1, &[1, 2, 0, 0, 5][..]),
        );
        const DOUBLE_OR_LONG: u32 = 1 << 5 | 1 << 3;
        let status = VarNumFromParseNum(&parts, digits.as_ptr(), DOUBLE_OR_LONG, &mut result);
        check(
            "número",
            (status, shown(&result)),
            (0, (5, "-1200.5".into())),
        );
    }
}

// --- `kernel32` ---

#[repr(C, packed(4))]
struct PackageId {
    reserved: u32,
    processor: u32,
    version: u64,
    texts: [*const u16; 4],
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GlobalAddAtomA(name: *const u8) -> u16;
    fn GlobalDeleteAtom(atom: u16) -> u16;
    fn GlobalFindAtomW(name: *const u16) -> u16;
    fn GlobalGetAtomNameA(atom: u16, target: *mut u8, size: i32) -> u32;
    fn GetDurationFormatEx(
        locale: *const u16,
        flags: u32,
        time: u64,
        duration: u64,
        pattern: *const u16,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn GetStringScripts(
        flags: u32,
        text: *const u16,
        length: i32,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn VerifyScripts(flags: u32, a: *const u16, al: i32, b: *const u16, bl: i32) -> i32;
    fn PackageFamilyNameFromId(id: *const PackageId, size: *mut u32, target: *mut u16) -> u32;
    fn WritePrivateProfileStringA(
        section: *const u8,
        key: *const u8,
        value: *const u8,
        file: *const u8,
    ) -> i32;
    fn WritePrivateProfileSectionW(section: *const u16, lines: *const u16, file: *const u16)
    -> i32;
    fn WritePrivateProfileStructW(
        section: *const u16,
        key: *const u16,
        data: *const u8,
        size: u32,
        file: *const u16,
    ) -> i32;
    fn GetPrivateProfileStructW(
        section: *const u16,
        key: *const u16,
        data: *mut u8,
        size: u32,
        file: *const u16,
    ) -> i32;
    fn LoadLibraryA(name: *const u8) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
    fn VirtualAlloc(at: u64, size: usize, kind: u32, protection: u32) -> u64;
}

unsafe fn system() {
    unsafe {
        let atom = GlobalAddAtomA(c"mi-os último".as_ptr().cast());
        check(
            "átomo global",
            GlobalFindAtomW(wide("MI-OS ÚLTIMO").as_ptr()),
            atom,
        );
        let mut name = [0; 32];
        let length = GlobalGetAtomNameA(atom, name.as_mut_ptr(), 32);
        check(
            "con su nombre",
            &name[..length as usize],
            "mi-os último".as_bytes(),
        );
        GlobalDeleteAtom(atom);

        let duration = |pattern: Option<&str>, value| {
            let pattern = pattern.map(wide);
            let at = pattern.as_ref().map_or(null(), |text| text.as_ptr());
            let mut text = [0; 64];
            GetDurationFormatEx(null(), 0, 0, value, at, text.as_mut_ptr(), 64);
            read(text.as_ptr())
        };
        const SECOND: u64 = 10_000_000;
        check("duración", duration(None, 3725 * SECOND), "1:02:05".into());
        let long = 90_061 * SECOND + SECOND / 2;
        check(
            "con formato",
            duration(Some("d 'días' hh:mm:ss.ff"), long),
            "1 días 01:01:01.50".into(),
        );
        check(
            "sin horas",
            duration(Some("mm:ss"), 3725 * SECOND),
            "62:05".into(),
        );

        let mut scripts = [0; 64];
        let count = GetStringScripts(0, wide("año, мир").as_ptr(), -1, scripts.as_mut_ptr(), 64);
        check(
            "escrituras",
            (count, read(scripts.as_ptr())),
            (11, "Cyrl;Latn;".into()),
        );
        let (greek, both) = (wide("Grek;"), wide("Grek;Latn;"));
        let verify = |flags| VerifyScripts(flags, greek.as_ptr(), -1, both.as_ptr(), -1);
        check("solo griego", (verify(0), verify(1)), (0, 1));

        let name = wide("Microsoft.WindowsTerminal");
        let publisher = wide(
            "CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US",
        );
        let id = PackageId {
            reserved: 0,
            processor: 9,
            version: 0,
            texts: [name.as_ptr(), publisher.as_ptr(), null(), null()],
        };
        let (mut family, mut size) = ([0; 128], 128);
        let status = PackageFamilyNameFromId(&id, &mut size, family.as_mut_ptr());
        let expected = "Microsoft.WindowsTerminal_8wekyb3d8bbwe";
        check(
            "familia de un paquete",
            (status, read(family.as_ptr())),
            (0, expected.into()),
        );

        let path = r"C:\Temp\ultimo.ini";
        let _ = std::fs::remove_file(path);
        let narrow = std::ffi::CString::new(path).unwrap();
        let [section, key, value] = [c"uno", c"a", c"1"].map(|text| text.as_ptr().cast());
        let status = WritePrivateProfileStringA(section, key, value, narrow.as_ptr().cast());
        check("escribir un .ini", done(status), Ok(()));
        let (path_wide, section) = (wide(path), wide("dos"));
        let lines = wide("x=1\0y=2\0");
        WritePrivateProfileSectionW(section.as_ptr(), lines.as_ptr(), path_wide.as_ptr());
        let lines = wide("z=3\0");
        let first = wide("uno");
        WritePrivateProfileSectionW(first.as_ptr(), lines.as_ptr(), path_wide.as_ptr());
        let content = std::fs::read_to_string(path).unwrap_or_default();
        check(
            "grupos",
            content,
            "[uno]\r\nz=3\r\n[dos]\r\nx=1\r\ny=2\r\n".into(),
        );
        let key = wide("datos");
        let (section, path_at) = (section.as_ptr(), path_wide.as_ptr());
        WritePrivateProfileStructW(section, key.as_ptr(), [1, 2, 0xFF].as_ptr(), 3, path_at);
        let mut data = [0; 3];
        let status = GetPrivateProfileStructW(section, key.as_ptr(), data.as_mut_ptr(), 3, path_at);
        check("datos", (done(status), data), (Ok(()), [1, 2, 0xFF]));
        let content = std::fs::read_to_string(path).unwrap_or_default();
        check("como se guardan", content.contains("datos=0102FF02"), true);
        let status = GetPrivateProfileStructW(section, key.as_ptr(), data.as_mut_ptr(), 2, path_at);
        check("de otro tamaño", done(status), Err(13));
        let _ = std::fs::remove_file(path);

        // Estas se buscan como las pediría un programa: por el conjunto en el que están.
        let library = LoadLibraryA(c"api-ms-win-core-memory-l1-1-4.dll".as_ptr().cast());
        let address = GetProcAddress(library, c"QueryVirtualMemoryInformation".as_ptr().cast());
        check("zona de memoria", address != 0, true);
        if address != 0 {
            type Query = extern "system" fn(u64, u64, u32, *mut [u64; 4], usize, *mut usize) -> i32;
            let query: Query = std::mem::transmute(address);
            let base = VirtualAlloc(0, 0x5000, 0x2000, 4);
            VirtualAlloc(base + 0x1000, 0x1000, 0x1000, 4);
            let mut region = [0; 4];
            let status = query(u64::MAX, base + 0x1800, 0, &mut region, 32, null_mut());
            check(
                "su tamaño",
                (
                    done(status),
                    region[0] == base,
                    region[2] >= 0x5000,
                    region[3],
                ),
                (Ok(()), true, true, 0x1000),
            );
        }
    }
}

#[link(name = "combase", kind = "raw-dylib")]
unsafe extern "system" {
    fn WindowsCreateString(text: *const u16, length: u32, target: *mut u64) -> i32;
    fn WindowsGetStringRawBuffer(text: u64, length: *mut u32) -> *const u16;
}

#[link(name = "wtsapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WTSEnumerateProcessesW(
        server: u64,
        reserved: u32,
        version: u32,
        target: *mut *mut [u64; 3],
        count: *mut u32,
    ) -> i32;
    fn WTSFreeMemory(block: *mut u8);
}

#[link(name = "msvcrt", kind = "raw-dylib")]
unsafe extern "C" {
    fn _ecvt_s(
        target: *mut u8,
        size: usize,
        value: f64,
        count: i32,
        point: *mut i32,
        sign: *mut i32,
    ) -> i32;
}

unsafe fn others() {
    unsafe {
        // En Windows no está en `combase.dll`, y el programa no arrancaría allí.
        type Parse = extern "system" fn(u64, *mut u32, *mut *mut u64) -> i32;
        let library = LoadLibraryA(c"api-ms-win-ro-typeresolution-l1-1-0.dll".as_ptr().cast());
        let parse = GetProcAddress(library, c"RoParseTypeName".as_ptr().cast());
        check("hay quien las reparta", parse != 0, true);
        if parse == 0 {
            return;
        }
        let parse: Parse = std::mem::transmute(parse);
        let text = "A.Uno`2<B.Dos, C.Tres`1<Int32>>";
        let (mut name, mut count, mut parts) = (0, 0, null_mut());
        WindowsCreateString(wide(text).as_ptr(), text.len() as u32, &mut name);
        let status = parse(name, &mut count, &mut parts);
        let names: Vec<_> = (0..count as usize)
            .map(|at| read(WindowsGetStringRawBuffer(*parts.add(at), null_mut())))
            .collect();
        check(
            "partes de una clase",
            (status, names.join(" ")),
            (0, "A.Uno`2 B.Dos C.Tres`1 Int32".into()),
        );
        let (mut list, mut count) = (null_mut(), 0);
        let status = WTSEnumerateProcessesW(0, 0, 1, &mut list, &mut count);
        let all = std::slice::from_raw_parts(list, count as usize);
        let own = std::process::id();
        let found = all.iter().find(|one| (one[0] >> 32) as u32 == own);
        let name = found.map(|one| read(one[1] as *const u16));
        check(
            "programas en marcha",
            (done(status), name),
            (Ok(()), Some("completas.exe".into())),
        );
        WTSFreeMemory(list.cast());
        let (mut digits, mut point, mut sign) = ([0; 8], 0, 0);
        _ecvt_s(digits.as_mut_ptr(), 8, -0.012345, 4, &mut point, &mut sign);
        check(
            "cifras de C",
            (&digits[..5], point, sign),
            (&b"1235\0"[..], -1, 1),
        );
    }
}

/// Direct2D no está, pero sus cuentas sí. Se piden por su número. A `d2d1.dll` solo la
/// encuentran los programas que dicen en su archivo que la usan; aquí se va a la que la
/// sustituye.
unsafe fn numbered() {
    type Matrix = [f32; 6];
    type Factory = extern "system" fn(u32, *const [u64; 2], u64, *mut u64) -> i32;
    type Rotate = extern "system" fn(f32, [f32; 2], *mut Matrix);
    type Invert = extern "system" fn(*mut Matrix) -> i32;
    type Color = extern "system" fn(*mut [f32; 4], u32, u32, *const [f32; 4]) -> u64;
    unsafe {
        let library = LoadLibraryA(c"gdi32.dll".as_ptr().cast());
        let find = |number: u64| GetProcAddress(library, number as *const u8);
        let all = (1..=12).all(|number| find(number) != 0);
        check("d2d1 por número", (all, find(13)), (true, 0));
        if !all {
            return;
        }
        let create: Factory = std::mem::transmute(find(1));
        let mut factory = 1;
        let status = create(0, &[0; 2], 0, &mut factory);
        check(
            "sin Direct2D",
            (status, factory),
            (0x8000_4001_u32 as i32, 0),
        );
        let round = |matrix: Matrix| matrix.map(|part| (part * 1000.0).round() as i32);
        let rotate: Rotate = std::mem::transmute(find(2));
        let mut matrix = [0.0; 6];
        rotate(90.0, [10.0, 20.0], &mut matrix);
        check("girar", round(matrix), [0, 1000, -1000, 0, 30_000, 10_000]);
        let invert: Invert = std::mem::transmute(find(5));
        check("tiene inversa", invert(&mut matrix), 1);
        check(
            "al revés",
            round(matrix),
            [0, -1000, 1000, 0, -10_000, 30_000],
        );
        check(
            "no la tiene",
            invert(&mut [1.0, 2.0, 2.0, 4.0, 0.0, 0.0]),
            0,
        );
        let convert: Color = std::mem::transmute(find(6));
        let mut color = [0.0; 4];
        convert(&mut color, 1, 2, &[0.5, 0.0, 1.0, 0.25]);
        let color = color.map(|part| (part * 1000.0).round() as i32);
        check("color lineal", color, [214, 0, 1000, 250]);

        let library = LoadLibraryA(c"ntdll.dll".as_ptr().cast());
        let touch = GetProcAddress(library, c"__chkstk".as_ptr().cast());
        check("páginas de la pila", touch != 0, true);
        if touch != 0 {
            let mut size = 0x5010u64;
            std::arch::asm!("call {}", in(reg) touch, inout("rax") size, out("r10") _, out("r11") _);
            check("y no cambia el tamaño", size, 0x5010);
        }
        let library = LoadLibraryA(c"ucrtbase.dll".as_ptr().cast());
        let compare = GetProcAddress(library, c"_dpcomp".as_ptr().cast());
        check("está _dpcomp", compare != 0, true);
        if compare != 0 {
            let compare: extern "C" fn(f64, f64) -> i32 = std::mem::transmute(compare);
            let results = [(1.0, 2.0), (2.0, 2.0), (3.0, 2.0), (f64::NAN, 2.0)];
            check(
                "comparar",
                results.map(|(x, y)| compare(x, y)),
                [1, 2, 4, 0],
            );
        }
    }
}

pub fn run() {
    unsafe {
        numbered();
        arithmetic();
        system();
        others();
    }
}
