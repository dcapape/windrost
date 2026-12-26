//! Rutas, direcciones, orden y colores: no miran el disco.

use crate::api::*;

const PATHS: [&str; 22] = [
    "",
    "archivo",
    "archivo.txt",
    r"C:\",
    "C:",
    "C:archivo.txt",
    r"C:\carpeta",
    r"C:\carpeta\",
    r"C:\carpeta\archivo.tar.gz",
    r"C:\una.carpeta\archivo",
    r"C:\carpeta\nombre con. espacio",
    r"C:\carpeta\\doble.txt",
    r"carpeta\archivo.txt",
    "carpeta/archivo.txt",
    r"\desde\la.raíz",
    r"\\equipo\compartida",
    r"\\equipo\compartida\archivo.txt",
    r"\\?\C:\carpeta\larga.txt",
    r"C:\archivo.txt:secuencia:$DATA",
    r"..\arriba.txt",
    ".oculto",
    "z:/minúscula.TXT",
];

unsafe fn one_path() {
    for path in PATHS {
        unsafe {
            let own = w(path);
            let after = |found: *const u16| found.offset_from(own.as_ptr());
            println!(
                "«{path}»: nombre en {}, extensión en {}, relativa {}, unidad {}",
                after(PathFindFileNameW(own.as_ptr())),
                after(PathFindExtensionW(own.as_ptr())),
                PathIsRelativeW(own.as_ptr()),
                PathGetDriveNumberW(own.as_ptr()),
            );
            let mut folder = room(path);
            let changed = PathRemoveFileSpecW(folder.as_mut_ptr());
            let mut name = room(path);
            PathStripPathW(name.as_mut_ptr());
            let mut bare = room(path);
            PathRemoveExtensionW(bare.as_mut_ptr());
            println!(
                "  {changed} «{}» «{}» «{}»",
                text(&folder),
                text(&name),
                text(&bare)
            );
            for extension in [Some(".new"), None] {
                let mut longer = room(path);
                let extension = extension.map(w);
                let extension = extension.as_ref().map_or(std::ptr::null(), |e| e.as_ptr());
                let added = PathAddExtensionW(longer.as_mut_ptr(), extension);
                print!("  {added} «{}»", text(&longer));
            }
            println!();
        }
    }
}

unsafe fn two_paths() {
    let folders = [r"C:\uno\dos", "C:", "", r"uno\dos", r"\\equipo\cosas\uno"];
    let files = [
        "",
        "tres",
        r"\tres",
        r"..\tres",
        r"..\..\..\tres",
        r"tres\.\cuatro\..\cinco.",
        ".",
        "..",
        r"D:\otro",
        r"\\otro\equipo",
        "..tres",
    ];
    for folder in folders {
        for file in files {
            unsafe {
                let mut target = room("sin tocar");
                let done = PathCombineW(target.as_mut_ptr(), w(folder).as_ptr(), w(file).as_ptr());
                let mut longer = room(folder);
                let added = PathAppendW(longer.as_mut_ptr(), w(file).as_ptr());
                println!(
                    "«{folder}» y «{file}»: {} «{}», {added} «{}»",
                    !done.is_null(),
                    text(&target),
                    text(&longer),
                );
            }
        }
    }
    unsafe {
        let long = "x".repeat(200);
        let mut target = room("");
        let done = PathCombineW(target.as_mut_ptr(), w(&long).as_ptr(), w(&long).as_ptr());
        println!("demasiado larga: {} «{}»", !done.is_null(), text(&target));
        let none = PathCombineW(target.as_mut_ptr(), std::ptr::null(), std::ptr::null());
        println!("sin rutas: {}", !none.is_null());
    }
}

unsafe fn patterns() {
    let names = ["archivo.txt", "archivo", "a.b.c", "Ñu.TXT", ""];
    let patterns = [
        "*",
        "*.*",
        "*.txt",
        "*.c;*.TXT",
        "*.c; *.txt",
        "archivo?",
        "ñ*",
        "a?b?c",
        "*.?",
        "",
        "arch*vo*",
    ];
    for name in names {
        let found = patterns.map(|p| unsafe { PathMatchSpecW(w(name).as_ptr(), w(p).as_ptr()) });
        println!("«{name}» encaja: {found:?}");
    }
}

unsafe fn short_paths() {
    let paths = [
        r"C:\carpeta\otra carpeta\archivo.txt",
        "un-nombre-muy-largo.txt",
        r"\\equipo\cosas\archivo.txt",
    ];
    for path in paths {
        for size in [0, 1, 4, 9, 15, 20, 24, 27, 40] {
            let mut target = room("sin tocar");
            let done =
                unsafe { PathCompactPathExW(target.as_mut_ptr(), w(path).as_ptr(), size, 0) };
            println!("a {size}: {done} «{}»", text(&target));
        }
    }
}

/// Solo con caracteres ASCII: los demás van en la página de códigos de cada sistema.
unsafe fn addresses() {
    for path in [
        r"C:\con espacio\100%#1?.txt",
        r"\\equipo\cosas\a",
        r"relativa\a",
        r"\raíz".trim_end_matches("íz"),
        "http://ya.es/una",
        "",
        r"C:\a\..",
    ] {
        for size in [500, 6] {
            let mut target = room("sin tocar");
            let mut size = size;
            let status =
                unsafe { UrlCreateFromPathW(w(path).as_ptr(), target.as_mut_ptr(), &mut size, 0) };
            println!("«{path}»: {status:#x}, {size} «{}»", text(&target));
        }
    }
    for url in [
        "file:///C:/con%20espacio/a%23b.txt",
        "file://equipo/cosas/a",
        "file://localhost/C:/a",
        "file:///C|/a",
        "file:C:/a",
        "file:///C:/a.txt?consulta",
        "file:///C:/a.html#parte",
        "file:///C:/a#b.txt",
        "file:///C:/a%2",
        "FILE:/sin/unidad",
        "file:",
        "http://no.es/file",
        r"C:\ruta",
    ] {
        unsafe {
            let mut path = std::ptr::null_mut();
            let status = PathCreateFromUrlAlloc(w(url).as_ptr(), &mut path, 0);
            println!("«{url}»: {status:#x} {:?}", taken(path));
        }
    }
}

fn order() {
    let mut names = [
        "z",
        "a10",
        "a2",
        "A1",
        "a 3",
        "a_3",
        "a-3",
        "a.3",
        "a",
        "á1",
        "b",
        "a02",
        "a002",
        "10",
        "9",
        "09",
        "",
        "Zorro (10).txt",
        "zorro (9).txt",
        "zorro.txt",
        "ab",
        "aB2",
        "~",
        "+",
        "#",
    ];
    let compare = |a: &str, b: &str| unsafe { StrCmpLogicalW(w(a).as_ptr(), w(b).as_ptr()) };
    names.sort_by(|a, b| compare(a, b).cmp(&0));
    println!("orden: {names:?}");
    println!("iguales: {}", compare("Carpeta 1", "cARPETA 1"));
}

unsafe fn colors() {
    let mut sum = 0u64;
    let mut add = |value: u32| sum = (sum ^ value as u64).wrapping_mul(0x100_0000_01B3);
    for color in (0..0x100_0000).step_by(99_991) {
        let (mut hue, mut luminance, mut saturation) = (0, 0, 0);
        unsafe {
            ColorRGBToHLS(color, &mut hue, &mut luminance, &mut saturation);
            add((hue as u32) << 16 | (luminance as u32) << 8 | saturation as u32);
            add(ColorHLSToRGB(hue, luminance, saturation));
            for amount in [-999, -500, -30, 0, 250, 700] {
                add(ColorAdjustLuma(color, amount, 1));
                add(ColorAdjustLuma(color, amount, 0));
            }
        }
    }
    println!("colores: {sum:#x}");
    let (mut hue, mut luminance, mut saturation) = (0, 0, 0);
    unsafe {
        ColorRGBToHLS(0x00D7_7800, &mut hue, &mut luminance, &mut saturation);
        println!("azul: {hue} {luminance} {saturation}");
        println!(
            "de vuelta: {:06x}",
            ColorHLSToRGB(hue, luminance, saturation)
        );
        println!("más claro: {:06x}", ColorAdjustLuma(0x00D7_7800, 500, 1));
    }
}

pub fn run() {
    // SAFETY: cada prueba pasa punteros válidos y sitio de sobra.
    unsafe {
        one_path();
        two_paths();
        patterns();
        short_paths();
        addresses();
        order();
        colors();
    }
}
