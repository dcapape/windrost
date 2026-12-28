//! Mide, coloca y dibuja letras con `dwrite.dll`, como lo hacen los programas con GPUI.
//!
//! `directwrite.exe medir <carpeta> [dll]` usa las fuentes de mi-os que haya en esa carpeta,
//! así que en Windows y en mi-os debe dar lo mismo. `directwrite.exe colocar <carpeta> [dll]`
//! hace otro tanto con textos en cajas, y `directwrite.exe analizar <carpeta> [dll]` con el
//! analizador de texto, los archivos y los conjuntos. `vertical` escribe de arriba abajo y
//! `colores` y `woff2` prueban las letras de colores y las comprimidas, igual. Sin nada, prueba las del sistema.

mod analyze;
mod builder;
mod colors;
mod layout;
mod made;
mod remote;
mod vertical;
mod woff2;

use std::ffi::c_void;
use std::process::ExitCode;
use std::{fs, mem, ptr};

type Object = *mut c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> Object;
    fn GetProcAddress(module: Object, name: *const u8) -> *const c_void;
}

/// Llama a la función número `$index` de un objeto.
macro_rules! call {
    ($object:expr, $index:expr, $($kind:ty: $value:expr),* => $result:ty) => {{
        type Function = unsafe extern "system" fn(Object, $($kind),*) -> $result;
        let object: Object = $object;
        let table = *object.cast::<*const *const c_void>();
        let function: Function = mem::transmute(*table.add($index));
        function(object, $($value),*)
    }};
}

/// Lo mismo, con las que dan un objeto en el último puntero.
macro_rules! make {
    ($object:expr, $index:expr $(, $kind:ty: $value:expr)*) => {{
        let mut made: Object = ptr::null_mut();
        let status = call!($object, $index, $($kind: $value,)* *mut Object: &mut made => i32);
        assert!(status >= 0 && !made.is_null(), "función {}: {status:#x}", $index);
        made
    }};
}

pub(crate) use {call, make};

#[repr(C)]
struct GlyphRun {
    face: Object,
    size: f32,
    count: u32,
    glyphs: *const u16,
    advances: *const f32,
    offsets: *const [f32; 2],
    is_sideways: i32,
    level: u32,
}

#[repr(C)]
struct Description {
    locale: *const u16,
    text: *const u16,
    length: u32,
    map: *const u16,
    start: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Range {
    start: u32,
    length: u32,
}

static GUID_FACTORY_5: (u32, u16, u16, [u8; 8]) = (
    0x958db99a,
    0xbe2a,
    0x4f09,
    [0xaf, 0x7d, 0x65, 0x18, 0x98, 0x03, 0xd1, 0xd3],
);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe fn factory(library: &str) -> Object {
    type Create = unsafe extern "system" fn(u32, *const c_void, *mut Object) -> i32;
    unsafe {
        let module = LoadLibraryW(wide(library).as_ptr());
        let create = GetProcAddress(module, c"DWriteCreateFactory".as_ptr().cast());
        assert!(!create.is_null(), "no está DWriteCreateFactory");
        let create: Create = mem::transmute(create);
        let mut factory = ptr::null_mut();
        let status = create(0, (&raw const GUID_FACTORY_5).cast(), &mut factory);
        assert!(status >= 0, "DWriteCreateFactory: {status:#x}");
        factory
    }
}

/// Una colección con los archivos de esa carpeta.
unsafe fn collection(factory: Object, folder: &str) -> Object {
    const FILES: [&str; 4] = [
        "selawk.ttf",
        "selawkb.ttf",
        "Cousine-Regular.ttf",
        "Cousine-Bold.ttf",
    ];
    unsafe {
        let loader = make!(factory, 44);
        call!(factory, 13, Object: loader => i32);
        let builder = make!(factory, 43);
        for file in FILES {
            let data = fs::read(format!("{folder}\\{file}")).expect("falta la fuente");
            let size = data.len() as u32;
            let file = make!(loader, 4, Object: factory, *const u8: data.as_ptr(), u32: size,
                Object: ptr::null_mut());
            let status = call!(builder, 7, Object: file => i32);
            assert!(status >= 0, "AddFontFile: {status:#x}");
        }
        let set = make!(builder, 6);
        make!(factory, 37, Object: set)
    }
}

unsafe fn face(collection: Object, family: &str, weight: u32, style: u32) -> Object {
    unsafe {
        let set = make!(collection, 7);
        let name = wide(family);
        let found = make!(set, 11, *const u16: name.as_ptr(), u32: weight, u32: 5, u32: style);
        let count = call!(found, 3, => u32);
        assert!(count > 0, "no hay {family}");
        let reference = make!(found, 4, u32: 0);
        make!(reference, 3)
    }
}

unsafe fn text_of(strings: Object) -> String {
    unsafe {
        let mut length = 0u32;
        call!(strings, 7, u32: 0, *mut u32: &mut length => i32);
        let mut name = vec![0u16; length as usize + 1];
        let room = length + 1;
        let status = call!(strings, 8, u32: 0, *mut u16: name.as_mut_ptr(), u32: room => i32);
        assert!(status >= 0);
        String::from_utf16_lossy(&name[..length as usize])
    }
}

unsafe fn measure(face: Object) {
    unsafe {
        let mut metrics = [0i16; 28];
        call!(face, 18, *mut i16: metrics.as_mut_ptr() => ());
        // Tras las 18 medidas hay un sí o no de 4 bytes.
        println!("medidas {:?} {}", &metrics[..22], metrics[22]);
        let weight = call!(face, 37, => u32);
        let style = call!(face, 39, => u32);
        let names = text_of(make!(face, 40));
        let count = call!(face, 9, => u16);
        let characters: Vec<u32> = "AgÑ€ .Wj".chars().map(u32::from).collect();
        let mut glyphs = [0u16; 8];
        call!(face, 11, *const u32: characters.as_ptr(), u32: 8, *mut u16: glyphs.as_mut_ptr()
            => i32);
        let mut sizes = [[0i32; 7]; 8];
        let status = call!(face, 10, *const u16: glyphs.as_ptr(), u32: 8,
            *mut [i32; 7]: sizes.as_mut_ptr(), i32: 0 => i32);
        println!("{names} {weight} {style} {count} {glyphs:?} {status:#x}");
        for (size, glyph) in sizes.iter().zip(glyphs) {
            println!("  letra {glyph}: {size:?}");
        }
        let mut count = 0u32;
        call!(face, 21, u32: 0, *mut [u32; 2]: ptr::null_mut(), *mut u32: &mut count => i32);
        let mut ranges = vec![[0u32; 2]; count as usize];
        let status = call!(face, 21, u32: count, *mut [u32; 2]: ranges.as_mut_ptr(),
            *mut u32: &mut count => i32);
        println!(
            "tramos {count} {status:#x} {:?}",
            &ranges[..4.min(ranges.len())]
        );
    }
}

/// Un `IDWriteTextRenderer` que escribe lo que le dan.
struct Renderer {
    table: *const [*const (); 10],
}

unsafe extern "system" fn same(_: Object, _: *const c_void, target: *mut Object) -> i32 {
    unsafe { *target = ptr::null_mut() };
    0x8000_4002_u32 as i32
}

extern "system" fn counted(_: Object) -> u32 {
    1
}

unsafe extern "system" fn is_not_snapped(_: Object, _: Object, answer: *mut i32) -> i32 {
    unsafe { *answer = 0 };
    0
}

unsafe extern "system" fn transform(_: Object, _: Object, matrix: *mut [f32; 6]) -> i32 {
    unsafe { *matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
    0
}

unsafe extern "system" fn density(_: Object, _: Object, answer: *mut f32) -> i32 {
    unsafe { *answer = 1.0 };
    0
}

unsafe extern "system" fn draw_run(
    _: Object,
    layout: Object,
    x: f32,
    y: f32,
    _measuring: u32,
    run: *const GlyphRun,
    description: *const Description,
    effect: Object,
) -> i32 {
    unsafe {
        let (run, description) = (&*run, &*description);
        let count = run.count as usize;
        let list = |data: *const u16, length: usize| match length {
            0 => Vec::new(),
            _ => std::slice::from_raw_parts(data, length).to_vec(),
        };
        let advances: Vec<String> = (0..count)
            .map(|at| format!("{:.3}", *run.advances.add(at)))
            .collect();
        let map = match count {
            0 => Vec::new(),
            _ => list(description.map, description.length as usize),
        };
        println!(
            "  tramo {} {} en {x:.3} {y:.3}, tamaño {}: {:?} {} {map:?}{}{}{}",
            description.start,
            description.length,
            run.size,
            list(run.glyphs, count),
            advances.join(" "),
            match run.level {
                0 => String::new(),
                level => format!(" nivel {level}"),
            },
            if effect.is_null() { "" } else { " con efecto" },
            match !run.offsets.is_null() && (0..count).any(|at| *run.offsets.add(at) != [0.0; 2]) {
                true => {
                    let offsets = std::slice::from_raw_parts(run.offsets, count);
                    format!(" movidas {offsets:.2?}")
                }
                false => String::new(),
            }
        );
        // Como GPUI con las tabulaciones: pregunta mientras se le está dando el texto.
        if count == 0 && !layout.is_null() {
            hit(layout, description.start);
        }
    }
    0
}

/// `DWRITE_UNDERLINE` o, sin lo alto del trozo, `DWRITE_STRIKETHROUGH`.
unsafe extern "system" fn draw_line<const IS_BELOW: bool>(
    _: Object,
    _: Object,
    x: f32,
    y: f32,
    line: *const [f32; 6],
    effect: Object,
) -> i32 {
    unsafe {
        let [width, thickness, offset, height, ..] = *line;
        let (name, height) = match IS_BELOW {
            true => ("subrayado", height),
            false => ("tachado", 0.0),
        };
        let has_effect = !effect.is_null();
        println!(
            "  {name} en {x:.2} {y:.2}: {width:.2} {thickness:.2} {offset:.2} {height:.2} {has_effect}"
        );
    }
    0
}

unsafe extern "system" fn draw_object(
    _: Object,
    context: Object,
    x: f32,
    y: f32,
    object: Object,
    is_sideways: i32,
    is_backwards: i32,
    effect: Object,
) -> i32 {
    let renderer = Renderer { table: &RENDERER.0 };
    let target: Object = (&raw const renderer).cast_mut().cast();
    println!("  un objeto en {x:.2} {y:.2}");
    unsafe {
        call!(object, 3, Object: context, Object: target, f32: x, f32: y, i32: is_sideways,
            i32: is_backwards, Object: effect => i32)
    }
}

static RENDERER: Table = Table([
    same as *const (),
    counted as *const (),
    counted as *const (),
    is_not_snapped as *const (),
    transform as *const (),
    density as *const (),
    draw_run as *const (),
    draw_line::<true> as *const (),
    draw_line::<false> as *const (),
    draw_object as *const (),
]);

struct Table([*const (); 10]);

// SAFETY: son direcciones de funciones.
unsafe impl Sync for Table {}

#[repr(C)]
#[derive(Default, Debug)]
struct Hit {
    start: u32,
    length: u32,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    level: u32,
    is_text: i32,
    is_trimmed: i32,
}

unsafe fn hit(layout: Object, at: u32) {
    let (mut x, mut y, mut found) = (0.0f32, 0.0f32, Hit::default());
    unsafe {
        let status = call!(layout, 65, u32: at, i32: 0, *mut f32: &mut x, *mut f32: &mut y,
            *mut Hit: &mut found => i32);
        let Hit {
            start,
            length,
            left,
            top,
            width,
            height,
            ..
        } = found;
        println!(
            "  sitio {at}: {status:#x} {x:.3} {y:.3}, {start} {length} {left:.3} {top:.3} \
             {width:.3} {height:.3}"
        );
    }
}

unsafe fn lay_out(factory: Object, collection: Object, family: &str, size: f32, text: &str) {
    unsafe {
        let (name, locale) = (wide(family), wide("es-ES"));
        let format = make!(factory, 15, *const u16: name.as_ptr(), Object: collection, u32: 400,
            u32: 0, u32: 5, f32: size, *const u16: locale.as_ptr());
        let tab = call!(format, 16, => f32);
        println!(
            "«{}» en {family} {size}, tabulación {tab:.3}",
            text.escape_debug()
        );
        let units: Vec<u16> = text.encode_utf16().collect();
        let layout = make!(factory, 18, *const u16: units.as_ptr(), u32: units.len() as u32,
            Object: format, f32: f32::INFINITY, f32: f32::INFINITY);
        let plain = make!(factory, 16);
        let whole = Range {
            start: 0,
            length: units.len() as u32,
        };
        call!(layout, 40, Object: plain, Range: whole => i32);
        // La cuarta y la quinta, en negrita y algo mayores.
        if units.len() > 5 {
            let part = Range {
                start: 3,
                length: 2,
            };
            call!(layout, 32, u32: 700, Range: part => i32);
            call!(layout, 35, f32: size + 2.0, Range: part => i32);
        }
        let (mut lines, mut count) = ([[0u32; 6]; 6], 0u32);
        call!(layout, 59, *mut [u32; 6]: lines.as_mut_ptr(), u32: 6, *mut u32: &mut count => i32);
        for [length, trailing, newline, height, baseline, _] in &lines[..count as usize] {
            println!(
                "  línea {length} {trailing} {newline}: {:.3} {:.3}",
                f32::from_bits(*height),
                f32::from_bits(*baseline)
            );
        }
        let mut metrics = [0f32; 9];
        call!(layout, 60, *mut f32: metrics.as_mut_ptr() => i32);
        println!(
            "  ocupa {:.3} {:.3} {:.3}",
            metrics[2], metrics[3], metrics[4]
        );
        let renderer = Renderer { table: &RENDERER.0 };
        assert!(!renderer.table.is_null());
        let target = (&raw const renderer).cast_mut().cast();
        let status = call!(layout, 58, Object: layout, Object: target, f32: 0.0, f32: 0.0 => i32);
        assert!(status >= 0, "Draw: {status:#x}");
        for at in [0, 2, units.len() as u32] {
            hit(layout, at);
        }
    }
}

/// Dibuja una letra, con su sitio dentro del píxel. `kind` 1 es con los tres colores.
unsafe fn draw(factory: Object, face: Object, c: char, size: f32, x: f32, kind: u32) {
    const SMOOTH: u32 = 5;
    const NOT_FITTED: u32 = 1;
    unsafe {
        let mut glyph = 0u16;
        let character = c as u32;
        call!(face, 11, *const u32: &character, u32: 1, *mut u16: &mut glyph => i32);
        let (advance, offset) = (0.0f32, [0.0f32; 2]);
        let run = GlyphRun {
            face,
            size,
            count: 1,
            glyphs: &glyph,
            advances: &advance,
            offsets: &offset,
            is_sideways: 0,
            level: 0,
        };
        let gray = 1 - kind;
        let analysis = make!(factory, 31, *const GlyphRun: &run, Object: ptr::null_mut(),
            u32: SMOOTH, u32: 0, u32: NOT_FITTED, u32: gray, f32: x, f32: 0.0);
        let mut area = [0i32; 4];
        let status = call!(analysis, 3, u32: kind, *mut [i32; 4]: &mut area => i32);
        println!("dibujo {c} {size} {x} {kind}: {status:#x} {area:?}");
        let width = (area[2] - area[0]) as usize * if kind == 1 { 3 } else { 1 };
        let length = width * (area[3] - area[1]) as usize;
        if length == 0 {
            return;
        }
        let mut pixels = vec![0u8; length];
        let status = call!(analysis, 4, u32: kind, *const [i32; 4]: &area,
            *mut u8: pixels.as_mut_ptr(), u32: length as u32 => i32);
        assert!(status >= 0, "CreateAlphaTexture: {status:#x}");
        for row in pixels.chunks(width) {
            let row: Vec<String> = row.iter().map(|value| format!("{value:02x}")).collect();
            println!("  |{}", row.join(" "));
        }
    }
}

unsafe fn compare(factory: Object, folder: &str) {
    const TEXTS: [&str; 9] = [
        "AVATAR To Ty.",
        "Descargas (12)",
        "a\tb\t\tc",
        "una\ndos \r\ntres",
        "año   ",
        "\t",
        "",
        "\n",
        "e\u{301}l\u{200B}la",
    ];
    unsafe {
        let collection = collection(factory, folder);
        for (family, weight, style) in [
            ("Selawik", 400, 0),
            ("Selawik", 700, 0),
            ("Cousine", 400, 0),
        ] {
            measure(face(collection, family, weight, style));
        }
        for family in ["Selawik", "Cousine"] {
            for text in TEXTS {
                lay_out(factory, collection, family, 14.0, text);
            }
            let regular = face(collection, family, 400, 0);
            for (c, size, x) in [('g', 14.0, 0.0), ('A', 14.0, 0.25), ('ñ', 21.0, 0.75)] {
                draw(factory, regular, c, size, x, 0);
                draw(factory, regular, c, size, x, 1);
            }
            draw(factory, face(collection, family, 400, 2), 'l', 24.0, 0.0, 0);
        }
    }
}

/// Las letras del sistema y las de reserva, como las busca un programa al arrancar.
unsafe fn system(factory: Object) {
    unsafe {
        let parameters = make!(factory, 10);
        println!("gamma {:.1}", call!(parameters, 3, => f32));
        let mut collection: Object = ptr::null_mut();
        let status = call!(factory, 38, i32: 0, *mut Object: &mut collection, i32: 1 => i32);
        assert!(status >= 0);
        for at in 0..call!(collection, 3, => u32) {
            let family = make!(collection, 4, u32: at);
            println!("familia {}", text_of(make!(family, 6)));
        }
        let name = wide("segoe ui");
        let (mut at, mut exists) = (0u32, 0i32);
        call!(collection, 5, *const u16: name.as_ptr(), *mut u32: &mut at, *mut i32: &mut exists
            => i32);
        println!("Segoe UI: {at} {exists}");
        let family = make!(collection, 4, u32: at);
        let fonts = call!(family, 4, => u32);
        for font in 0..fonts {
            let font = make!(family, 5, u32: font);
            let (weight, style) = (call!(font, 4, => u32), call!(font, 6, => u32));
            let name = text_of(make!(font, 8));
            println!("  {name} {weight} {style} {}", call!(font, 10, => u32));
        }
        // «中» no está en ninguna; «☃» y «⚙», cada uno en una de las de signos.
        lay_out(factory, ptr::null_mut(), "Segoe UI", 14.0, "x中y┌z☃⚙");
        lay_out(factory, ptr::null_mut(), "No hay tal letra", 14.0, "hola");
        // El dibujo de una letra tapa entero su palo.
        let face = face(collection, "Segoe UI", 400, 0);
        draw(factory, face, 'l', 32.0, 0.0, 0);
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    // SAFETY: cada función se llama con el número y los tipos de su interfaz.
    unsafe {
        match arguments[..] {
            ["medir", folder] => compare(factory("dwrite.dll"), folder),
            ["medir", folder, library] => compare(factory(library), folder),
            ["colocar", folder, ..] => {
                let factory = factory(arguments.get(2).unwrap_or(&"dwrite.dll"));
                layout::run(factory, collection(factory, folder));
            }
            ["analizar", folder, ..] => {
                analyze::run(factory(arguments.get(2).unwrap_or(&"dwrite.dll")), folder);
            }
            ["colores", folder, ..] => {
                colors::run(factory(arguments.get(2).unwrap_or(&"dwrite.dll")), folder);
            }
            ["woff2", folder, ..] => {
                woff2::run(factory(arguments.get(2).unwrap_or(&"dwrite.dll")), folder);
            }
            ["woff2-crudo", folder, target] => woff2::raw(folder, target),
            ["remotas", folder, ..] => {
                remote::run(factory(arguments.get(2).unwrap_or(&"dwrite.dll")), folder);
            }
            ["conjuntos", folder, ..] => {
                builder::run(factory(arguments.get(2).unwrap_or(&"dwrite.dll")), folder);
            }
            ["vertical", folder, ..] => {
                vertical::run(factory(arguments.get(2).unwrap_or(&"dwrite.dll")), folder);
            }
            _ => system(factory("dwrite.dll")),
        }
    }
    println!("directwrite: hecho");
    ExitCode::SUCCESS
}
