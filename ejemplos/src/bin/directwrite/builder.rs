//! Sets with what the program says about each font, instead of what its file says.

use super::*;
use crate::made::glyphs;

/// `DWRITE_FONT_PROPERTY`.
#[repr(C)]
struct Property {
    id: u32,
    value: *const u16,
    locale: *const u16,
}

/// Those of an `IDWriteStringList`, or those of an `IDWriteLocalizedStrings`.
pub unsafe fn list(strings: Object, is_list: bool) -> Vec<String> {
    if strings.is_null() {
        return Vec::new();
    }
    // The second one has the function that looks up a language before them.
    let first = if is_list { 3 } else { 4 };
    unsafe {
        let count = call!(strings, 3, => u32);
        let text = |slot: usize, at: u32| {
            let mut length = 0u32;
            call!(strings, slot, u32: at, *mut u32: &mut length => i32);
            let mut name = vec![0u16; length as usize + 1];
            call!(strings, slot + 1, u32: at, *mut u16: name.as_mut_ptr(), u32: length + 1 => i32);
            String::from_utf16_lossy(&name[..length as usize])
        };
        let all = (0..count).map(|at| {
            let locale = text(if is_list { 4 } else { first + 1 }, at);
            format!("{locale}={}", text(if is_list { 6 } else { first + 3 }, at))
        });
        all.collect()
    }
}

unsafe fn told(set: Object) {
    unsafe {
        let count = call!(set, 3, => u32);
        println!("  conjunto de {count}");
        for at in 0..count {
            for id in 1..=17u32 {
                let (mut names, mut exists) = (ptr::null_mut(), 9i32);
                let status = call!(set, 9, u32: at, u32: id, *mut i32: &mut exists,
                    *mut Object: &mut names => i32);
                if exists != 0 || status < 0 {
                    println!(
                        "    {at} dato {id}: {status:#x} {exists} {:?}",
                        list(names, false)
                    );
                }
            }
        }
        for id in 1..=14u32 {
            let mut all: Object = ptr::null_mut();
            let status = call!(set, 7, u32: id, *mut Object: &mut all => i32);
            let all = list(all, true);
            if !all.is_empty() || status < 0 {
                println!("    todos los {id}: {status:#x} {all:?}");
            }
        }
    }
}

unsafe fn families(factory: Object, set: Object) {
    unsafe {
        let collection = make!(factory, 37, Object: set);
        for at in 0..call!(collection, 3, => u32) {
            let family = make!(collection, 4, u32: at);
            println!("  familia {:?}", list(make!(family, 6), false));
            for at in 0..call!(family, 4, => u32) {
                let font = make!(family, 5, u32: at);
                let face = make!(font, 13);
                println!(
                    "    {:?} {} {} {}, letra {} {} {} {:?}, {:?}",
                    list(make!(font, 8), false),
                    call!(font, 4, => u32),
                    call!(font, 5, => u32),
                    call!(font, 6, => u32),
                    call!(face, 37, => u32),
                    call!(face, 38, => u32),
                    call!(face, 39, => u32),
                    list(make!(face, 40), false),
                    glyphs(face, "Ag"),
                );
                let mut back: Object = ptr::null_mut();
                let status = call!(collection, 6, Object: face, *mut Object: &mut back => i32);
                println!("      de vuelta {status:#x}");
            }
        }
        for (name, weight, stretch, style) in [
            ("Otra", 400u32, 5u32, 0u32),
            ("Otra", 700, 5, 2),
            ("Selawik", 400, 5, 0),
            ("Rara", 1, 1, 1),
        ] {
            let name_wide = wide(name);
            let found = make!(set, 11, *const u16: name_wide.as_ptr(), u32: weight, u32: stretch,
                u32: style);
            println!(
                "  buscar {name} {weight} {stretch} {style}: {}",
                call!(found, 3, => u32)
            );
        }
        for (id, value) in [
            (1u32, "otra"),
            (4, "Entera"),
            (9, "mía"),
            (9, "MÍA"),
            (10, "650"),
            (12, "2"),
            (2, "Selawik"),
        ] {
            let value_wide = wide(value);
            let locale = wide("en-us");
            for locale in [ptr::null(), locale.as_ptr()] {
                let property = Property {
                    id,
                    value: value_wide.as_ptr(),
                    locale,
                };
                let mut count = 9u32;
                let status =
                    call!(set, 10, *const Property: &property, *mut u32: &mut count => i32);
                let found = make!(set, 12, *const Property: &property, u32: 1);
                println!(
                    "  con {id} {value} {}: {status:#x} {count} {}",
                    locale.is_null(),
                    call!(found, 3, => u32)
                );
            }
        }
    }
}

/// What is simulated in a family with a single font, depending on what the program says about it.
unsafe fn simulated(factory: Object, reference: Object) {
    let look = |weight: u32, stretch: u32, style: u32| {
        [
            (1, "Otra".into()),
            (10, weight.to_string()),
            (11, stretch.to_string()),
            (12, style.to_string()),
        ]
    };
    let mut looks = Vec::new();
    looks.extend(
        [
            1, 300, 349, 350, 399, 450, 500, 549, 550, 599, 600, 950, 999, 1000,
        ]
        .map(|weight| look(weight, 5, 0)),
    );
    looks.extend(
        [
            (400, 5, 1),
            (400, 5, 2),
            (400, 1, 0),
            (400, 9, 0),
            (400, 0, 0),
            (0, 5, 0),
            (400, 5, 3),
            (700, 5, 1),
        ]
        .map(|(a, b, c)| look(a, b, c)),
    );
    unsafe {
        for look in looks {
            let texts = look.clone().map(|(_, value): (u32, String)| wide(&value));
            let builder = make!(factory, 36);
            let properties: Vec<_> = look
                .iter()
                .zip(&texts)
                .map(|((id, _), value)| Property {
                    id: *id,
                    value: value.as_ptr(),
                    locale: ptr::null(),
                })
                .collect();
            call!(builder, 3, Object: reference, *const Property: properties.as_ptr(), u32: 4 => i32);
            let family = make!(make!(factory, 37, Object: make!(builder, 6)), 4, u32: 0);
            let all = (0..call!(family, 4, => u32))
                .map(|at| list(make!(make!(family, 5, u32: at), 8), false).concat());
            println!(
                "fingidas {} {} {}: {:?}",
                look[1].1,
                look[2].1,
                look[3].1,
                all.collect::<Vec<_>>()
            );
            let first = [(400u32, 5u32, 0u32), (700, 5, 0), (400, 5, 2), (300, 1, 1)].map(
                |(weight, stretch, style)| {
                    let font = make!(family, 7, u32: weight, u32: stretch, u32: style);
                    list(make!(font, 8), false).concat()
                },
            );
            println!("  parecidas {first:?}");
        }
    }
}

pub unsafe fn run(factory: Object, folder: &str) {
    unsafe {
        let reference = |name: &str| {
            let path = wide(&format!("{folder}\\{name}.ttf"));
            make!(factory, 34, *const u16: path.as_ptr(), *const u64: ptr::null(), u32: 0, u32: 0)
        };
        type Given = &'static [(u32, &'static str, &'static str)];
        let cases: [(&str, &[(&str, Given)]); 10] = [
            (
                "en desorden",
                &[
                    ("selawk", &[(1, "Zeta", "es-es"), (1, "Beta", "en-us")]),
                    ("Cousine-Regular", &[]),
                    ("selawkb", &[(1, "alfa", "fr-fr")]),
                ],
            ),
            ("sin datos", &[("selawk", &[])]),
            ("familia", &[("selawk", &[(1, "Otra", "")])]),
            ("otra familia", &[("selawk", &[(2, "Otra", "en-us")])]),
            ("tercera familia", &[("selawk", &[(5, "Otra", "en-us")])]),
            (
                "todo",
                &[(
                    "selawk",
                    &[
                        (1, "Otra", "en-us"),
                        (1, "Otro", "es-es"),
                        (2, "Otra 2", "en-us"),
                        (3, "Inclinada", "en-us"),
                        (4, "Entera", "en-us"),
                        (6, "Otra-Inclinada", ""),
                        (7, "en", ""),
                        (8, "es", ""),
                        (9, "mía", ""),
                        (10, "650", ""),
                        (11, "3", ""),
                        (12, "2", ""),
                    ],
                )],
            ),
            (
                "raras",
                &[(
                    "selawk",
                    &[
                        (1, "Rara", ""),
                        (10, "mucho", ""),
                        (11, "20", ""),
                        (12, "-1", ""),
                    ],
                )],
            ),
            (
                "dos iguales",
                &[
                    ("selawk", &[(1, "Otra", ""), (10, "400", "")]),
                    ("selawkb", &[(1, "Otra", ""), (10, "700", "")]),
                    ("Cousine-Regular", &[]),
                ],
            ),
            ("sin familia", &[("selawk", &[(9, "mía", "")])]),
            (
                "solo cara",
                &[(
                    "selawk",
                    &[
                        (3, "Cara", "en-us"),
                        (4, "Entera", "en-us"),
                        (10, "300", ""),
                    ],
                )],
            ),
        ];
        simulated(factory, reference("selawk"));
        let builder = make!(factory, 36);
        let status = call!(builder, 3, Object: reference("selawk"), *const Property: ptr::null(),
            u32: 0 => i32);
        println!("sin propiedades: {status:#x}");
        told(make!(builder, 6));
        for (name, fonts) in cases {
            println!("{name}");
            let builder = make!(factory, 36);
            for (font, given) in fonts {
                let texts: Vec<_> = given
                    .iter()
                    .map(|(_, value, locale)| (wide(value), wide(locale)))
                    .collect();
                let properties: Vec<_> = given
                    .iter()
                    .zip(&texts)
                    .map(|((id, _, locale), (value, wide))| Property {
                        id: *id,
                        value: value.as_ptr(),
                        locale: if locale.is_empty() {
                            ptr::null()
                        } else {
                            wide.as_ptr()
                        },
                    })
                    .collect();
                let status = match given.is_empty() {
                    true => call!(builder, 4, Object: reference(font) => i32),
                    false => {
                        call!(builder, 3, Object: reference(font), *const Property: properties.as_ptr(),
                        u32: properties.len() as u32 => i32)
                    }
                };
                println!("  añadir {font}: {status:#x}");
            }
            let set = make!(builder, 6);
            told(set);
            families(factory, set);
        }
    }
}
