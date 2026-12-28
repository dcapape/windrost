//! Escribe todo lo que hay en una biblioteca de tipos.

use crate::{call, field, null, release, take, wide};

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadTypeLibEx(file: *const u16, how: u32, target: *mut u64) -> i32;
    fn VariantChangeTypeEx(
        target: *mut u8,
        source: *const u8,
        language: u32,
        flags: u16,
        kind: u16,
    ) -> i32;
    fn VariantClear(value: *mut u8) -> i32;
    fn ClearCustData(data: *mut u64);
    fn LHashValOfNameSys(system: u32, language: u32, name: *const u16) -> u32;
}

type Texts = [*const u16; 3];

unsafe fn guid(address: u64) -> String {
    let (a, b, c): (u32, u16, u16) =
        unsafe { (field(address, 0), field(address, 4), field(address, 6)) };
    let rest: [u8; 8] = unsafe { field(address, 8) };
    let rest: String = rest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{a:08x}-{b:04x}-{c:04x}-{rest}")
}

unsafe fn value(variant: u64) -> String {
    const TEXT: u16 = 8;
    unsafe {
        let kind: u16 = field(variant, 0);
        let mut text = [0_u64; 3];
        let done = VariantChangeTypeEx(
            text.as_mut_ptr().cast(),
            variant as *const u8,
            crate::ENGLISH,
            0,
            TEXT,
        );
        let shown = match done {
            0 => take(text[1] as *const u16).unwrap_or("nulo".into()),
            _ => format!("{:#x}", field::<u64>(variant, 8)),
        };
        format!("{kind}:«{shown}»")
    }
}

/// Todos los datos propios que da una función, en orden: no siempre es el mismo.
unsafe fn custom(ask: impl FnOnce(&mut [u64; 2]) -> i32) -> String {
    let mut data = [0_u64; 2];
    let done = ask(&mut data);
    if done != 0 {
        return format!(" datos {done:#x}");
    }
    let count = data[0] as u32 as usize;
    let mut found: Vec<String> = (0..count)
        .map(|at| unsafe {
            let one = data[1] + at as u64 * 40;
            format!(" [{}={}]", guid(one), value(one + 16))
        })
        .collect();
    found.sort();
    unsafe { ClearCustData(data.as_mut_ptr()) };
    found.concat()
}

unsafe fn documentation(object: u64, index: usize, member: i32) -> String {
    let mut texts: Texts = [null(); 3];
    let mut context = 0_u32;
    unsafe {
        let [name, text, help] = &mut texts;
        let done = call!(object, index, member, name, text, &mut context, help);
        let [name, text, help] = texts.map(|text| take(text));
        match done {
            0 => format!("{name:?} {text:?} {context} {help:?}"),
            _ => format!("{done:#x}"),
        }
    }
}

/// El segundo tipo de documentación, con la biblioteca de sus textos.
unsafe fn more_documentation(object: u64, index: usize, member: i32) -> String {
    let (mut text, mut library, mut context) = (null::<u16>(), null::<u16>(), 0_u32);
    unsafe {
        let done = call!(
            object,
            index,
            member,
            0x409_u32,
            &mut text,
            &mut context,
            &mut library
        );
        format!("{done:#x} {:?} {context} {:?}", take(text), take(library))
    }
}

unsafe fn name_of(information: u64) -> String {
    let mut name = null::<u16>();
    unsafe {
        call!(information, 12, -1_i32, &mut name, 0_u64, 0_u64, 0_u64);
        take(name).unwrap_or_default()
    }
}

unsafe fn reference(information: u64, number: u32) -> String {
    let mut other = 0_u64;
    unsafe {
        let done = call!(information, 14, number, &mut other);
        if done != 0 {
            return format!("<{done:#x}>");
        }
        let name = name_of(other);
        release(other);
        name
    }
}

/// Un `TYPEDESC`.
unsafe fn kind(information: u64, address: u64) -> String {
    unsafe {
        let (inner, kind): (u64, u16) = (field(address, 0), field(address, 8));
        match kind {
            26 => format!("{}*", self::kind(information, inner)),
            27 => format!("SAFEARRAY({})", self::kind(information, inner)),
            28 => {
                let count: u16 = field(inner, 16);
                let bounds: String = (0..count as usize)
                    .map(|at| {
                        let (count, low): (u32, i32) =
                            (field(inner, 20 + at * 8), field(inner, 24 + at * 8));
                        format!("[{low}+{count}]")
                    })
                    .collect();
                format!("{}{bounds}", self::kind(information, inner))
            }
            29 => reference(information, inner as u32),
            _ => format!("vt{kind}"),
        }
    }
}

/// Un `ELEMDESC` de un parámetro.
unsafe fn parameter(information: u64, address: u64) -> String {
    unsafe {
        let (more, flags): (u64, u16) = (field(address, 16), field(address, 24));
        let default = match flags & 0x20 {
            0 => String::new(),
            _ => format!("={}", value(more + 8)),
        };
        format!("{}/{flags:#x}{default}", kind(information, address))
    }
}

unsafe fn names(information: u64, member: i32) -> Vec<String> {
    let mut names = [null::<u16>(); 40];
    let mut count = 0_u32;
    unsafe {
        call!(information, 7, member, &mut names, 40_u32, &mut count);
        let found = names.iter().take(count as usize);
        found
            .map(|&name| take(name).unwrap_or("nulo".into()))
            .collect()
    }
}

unsafe fn function(information: u64, at: u32) {
    let mut address = 0_u64;
    unsafe {
        let done = call!(information, 5, at, &mut address);
        if done != 0 {
            println!("  función {at}: {done:#x}");
            return;
        }
        let member: i32 = field(address, 0);
        let how: [u32; 3] = field(address, 24);
        let [count, optional, place, codes]: [u16; 4] = field(address, 36);
        let flags: u16 = field(address, 80);
        let list: u64 = field(address, 16);
        let parameters: Vec<String> = (0..count as u64)
            .map(|at| parameter(information, list + at * 32))
            .collect();
        println!(
            "  función {at}: {member:#x} {how:?} {count}/{optional} {place} {codes} {flags:#x} {} ({}) {:?}",
            kind(information, address + 48),
            parameters.join(", "),
            names(information, member),
        );
        println!("    {}", documentation(information, 12, member));
        println!("    {}", more_documentation(information, 31, member));
        let (mut index, mut mops) = (0_u32, null::<u16>());
        let found = call!(information, 24, member, how[1], &mut index);
        let extra = call!(information, 17, member, &mut mops);
        println!(
            "    índice {found:#x} {index}, mops {extra:#x} {:?},{}{}",
            take(mops),
            custom(|data| call!(information, 33, at, data)),
            (0..count as u32)
                .map(|one| custom(|data| call!(information, 34, at, one, data)))
                .collect::<String>()
        );
        // Solo las de los módulos están en una biblioteca.
        let (mut library, mut name, mut number) = (null::<u16>(), null::<u16>(), 0_u16);
        let entry = call!(
            information,
            13,
            member,
            how[1],
            &mut library,
            &mut name,
            &mut number
        );
        println!(
            "    entrada {entry:#x} {:?} {:?} {number}",
            take(library),
            take(name)
        );
        call!(information, 20, address);
    }
}

unsafe fn variable(information: u64, at: u32) {
    let mut address = 0_u64;
    unsafe {
        let done = call!(information, 6, at, &mut address);
        if done != 0 {
            println!("  variable {at}: {done:#x}");
            return;
        }
        let (member, flags, which): (i32, u16, u32) =
            (field(address, 0), field(address, 56), field(address, 60));
        const CONSTANT: u32 = 2;
        let place = match which {
            CONSTANT => value(field(address, 16)),
            _ => format!("{}", field::<u32>(address, 16)),
        };
        let mut index = 0_u32;
        let found = call!(information, 25, member, &mut index);
        println!(
            "  variable {at}: {member:#x} {which} {flags:#x} {} {place} {:?} índice {found:#x} {index}",
            parameter(information, address + 24),
            names(information, member),
        );
        println!(
            "    {},{}",
            documentation(information, 12, member),
            custom(|data| call!(information, 35, at, data))
        );
        call!(information, 21, address);
    }
}

unsafe fn information(library: u64, at: u32) {
    let (mut information, mut which) = (0_u64, 0_u32);
    unsafe {
        call!(library, 4, at, &mut information);
        call!(library, 5, at, &mut which);
        content(library, information, at, which, true);
        release(information);
    }
}

/// Lo que dice un tipo de sí mismo, y su otra cara si la tiene.
unsafe fn content(library: u64, information: u64, at: u32, which: u32, is_first: bool) {
    let mut address = 0_u64;
    unsafe {
        let done = call!(information, 3, &mut address);
        println!(
            "tipo {at}: {which} {}",
            documentation(library, 9, at as i32)
        );
        if done != 0 {
            println!("  {done:#x}");
            return;
        }
        let (size, own): (u32, u32) = (field(address, 40), field(address, 44));
        let counts: [u16; 8] = field(address, 48);
        println!(
            "  {} {:#x} {:#x} {:#x} {size} {own} {counts:?}",
            guid(address),
            field::<u32>(address, 16),
            field::<i32>(address, 24),
            field::<i32>(address, 28),
        );
        const ALIAS: u32 = 6;
        if own == ALIAS {
            println!("  es {}", kind(information, address + 64));
        }
        println!("  {}", more_documentation(information, 31, -1));
        let (mut flags, mut again, mut container, mut index) = (0_u32, 0_u32, 0_u64, 0_u32);
        call!(information, 22, &mut again);
        call!(information, 23, &mut flags);
        let holder = call!(information, 18, &mut container, &mut index);
        println!(
            "  {again} {flags:#x} {holder:#x} {} {index}{}",
            container == library,
            custom(|data| call!(information, 32, data))
        );
        release(container);
        call!(information, 19, address);
        for at in 0..counts[2] as u32 {
            let (mut number, mut flags) = (0_u32, 0_i32);
            let done = call!(information, 8, at, &mut number);
            let how = call!(information, 9, at, &mut flags);
            println!(
                "  base {at}: {done:#x} {} {how:#x} {flags:#x}{}",
                reference(information, number),
                custom(|data| call!(information, 36, at, data))
            );
        }
        // La otra cara de una interfaz doble.
        let mut other = 0_u32;
        let done = call!(information, 8, u32::MAX, &mut other);
        println!("  otra cara: {done:#x} {}", {
            if done == 0 && other != 0 {
                reference(information, other)
            } else {
                String::new()
            }
        });
        for at in 0..counts[0] as u32 {
            function(information, at);
        }
        for at in 0..counts[1] as u32 {
            variable(information, at);
        }
        println!(
            "  tras la última: {:#x} {:#x}",
            { call!(information, 5, counts[0] as u32, &mut 0_u64) },
            call!(information, 6, counts[1] as u32, &mut 0_u64)
        );
        if done == 0 && is_first {
            let mut face = 0_u64;
            let done = call!(information, 14, other, &mut face);
            println!(" la otra cara: {done:#x}");
            content(library, face, at, which, false);
            release(face);
        }
    }
}

/// Busca un nombre de las formas que hay.
unsafe fn search(library: u64, name: &str) {
    let mut text = wide(name);
    unsafe {
        let mut is_there = 0_i32;
        let hash = LHashValOfNameSys(1, 0, text.as_ptr());
        let done = call!(
            library,
            10,
            text.as_mut_ptr().cast_const(),
            0_u32,
            &mut is_there
        );
        let spelled = String::from_utf16_lossy(&text[..text.len() - 1]);
        let (mut found, mut members, mut count) = ([0_u64; 8], [0_i32; 8], 8_u16);
        let list = call!(
            library,
            11,
            text.as_ptr(),
            hash,
            &mut found,
            &mut members,
            &mut count
        );
        let owners: Vec<String> = found
            .iter()
            .take(count as usize)
            .map(|&one| {
                let name = name_of(one);
                release(one);
                name
            })
            .collect();
        println!(
            "nombre {name}: {done:#x} {is_there} {spelled}, {list:#x} {owners:?} {:x?}",
            &members[..count as usize]
        );
        let mut compiler = 0_u64;
        call!(library, 8, &mut compiler);
        let (mut information, mut which, mut bound) = (0_u64, 0_u32, 0_u64);
        let done = call!(
            compiler,
            3,
            text.as_ptr(),
            hash,
            0_u16,
            &mut information,
            &mut which,
            &mut bound
        );
        println!("  enlazado: {done:#x} {which} {}", information != 0);
        if information != 0 {
            match which {
                1 => _ = call!(information, 20, bound),
                2 => _ = call!(information, 21, bound),
                _ => {}
            }
            if which == 4 {
                release(bound);
            }
            release(information);
        }
        let (mut information, mut other) = (0_u64, 0_u64);
        let done = call!(
            compiler,
            4,
            text.as_ptr(),
            hash,
            &mut information,
            &mut other
        );
        println!("  como tipo: {done:#x} {}", information != 0);
        if information != 0 {
            release(information);
        }
        release(compiler);
    }
}

pub unsafe fn run(file: &str) {
    const NO_REGISTER: u32 = 2;
    let mut library = 0_u64;
    unsafe {
        let done = LoadTypeLibEx(wide(file).as_ptr(), NO_REGISTER, &mut library);
        println!("biblioteca: {done:#x}");
        if done != 0 {
            return;
        }
        let (mut attributes, mut unique, mut all) = (0_u64, 0_u32, 0_u32);
        call!(library, 7, &mut attributes);
        println!(
            "  {} {:#x} {} {:?}",
            guid(attributes),
            field::<u32>(attributes, 16),
            field::<u32>(attributes, 20),
            field::<[u16; 3]>(attributes, 24)
        );
        call!(library, 12, attributes);
        // Dónde está la ayuda depende de dónde esté la biblioteca.
        let mut texts = [null::<u16>(); 2];
        let mut context = 0_u32;
        let [name, text] = &mut texts;
        call!(library, 9, -1_i32, name, text, &mut context, 0_u64);
        println!("  {:?} {context}", texts.map(|text| take(text)));
        println!("  {}", more_documentation(library, 15, -1));
        call!(library, 14, &mut unique, &mut all);
        println!(
            "  nombres {unique} {all}{}",
            custom(|data| call!(library, 16, data))
        );
        let count = call!(library, 3) as u32;
        println!("  tipos {count}");
        (0..count).for_each(|at| information(library, at));
        println!("de más: {:#x}", call!(library, 4, count, &mut 0_u64));
        for name in [
            "iprueba",
            "medir",
            "pitar",
            "mitad",
            "prueba",
            "ancho",
            "alpulsar",
            "mover",
            "Name",
            "Font",
            "volume",
            "Bold",
            "SUMAR",
            "rojo",
            "Punto",
            "noexiste",
            "IDispatch",
            "a",
        ] {
            search(library, name);
        }
        let mut value_of = [0_u64; 3];
        VariantClear(value_of.as_mut_ptr().cast());
        release(library);
    }
}
