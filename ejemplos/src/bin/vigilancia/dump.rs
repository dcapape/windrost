//! Volcado de la memoria de otro programa, y lo que se lee después en él.

use crate::{Handle, check, child, finish, sleep};
use std::os::windows::io::AsRawHandle;
use std::{env, fs};

#[link(name = "dbghelp", kind = "raw-dylib")]
unsafe extern "system" {
    fn MiniDumpWriteDump(
        process: Handle,
        id: u32,
        file: Handle,
        kind: u32,
        exception: usize,
        user: usize,
        callback: usize,
    ) -> i32;
}

/// Lo que guarda en su memoria el programa que se vuelca, al revés.
pub const SECRET: &str = "otercese nu omoc elbiv on otxet nu se etse";

const FULL_MEMORY: u32 = 0x2;
const MEMORY_MAP: u32 = 0x800;

struct Dump(Vec<u8>);

impl Dump {
    fn word(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.0[at..at + 4].try_into().unwrap())
    }

    fn long(&self, at: usize) -> u64 {
        u64::from_le_bytes(self.0[at..at + 8].try_into().unwrap())
    }

    /// Las partes que tiene: tipo, tamaño y sitio.
    fn parts(&self) -> Vec<(u32, usize, usize)> {
        let start = self.word(12) as usize;
        let part = |index: usize| {
            let at = start + index * 12;
            (
                self.word(at),
                self.word(at + 4) as usize,
                self.word(at + 8) as usize,
            )
        };
        (0..self.word(8) as usize).map(part).collect()
    }

    fn part(&self, kind: u32) -> usize {
        self.parts().iter().find(|part| part.0 == kind).unwrap().2
    }

    fn text(&self, at: usize) -> String {
        let length = self.word(at) as usize;
        let units = self.0[at + 4..at + 4 + length].chunks(2);
        let units: Vec<u16> = units
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    }

    fn modules(&self) -> Vec<(u64, u64, String)> {
        let at = self.part(4);
        let module = |index: usize| {
            let at = at + 4 + index * 108;
            let name = self.text(self.word(at + 20) as usize).to_lowercase();
            let name = name.rsplit('\\').next().unwrap().to_string();
            (self.long(at), self.word(at + 8) as u64, name)
        };
        (0..self.word(at) as usize).map(module).collect()
    }

    /// Lo que había en una dirección, sacado de la memoria entera.
    fn memory(&self, address: u64, size: usize) -> Option<&[u8]> {
        let part = self.part(9);
        let mut at = self.long(part + 8);
        for index in 0..self.long(part) as usize {
            let range = part + 16 + index * 16;
            let (start, length) = (self.long(range), self.long(range + 8));
            if (start..start + length).contains(&address) {
                let at = (at + address - start) as usize;
                return self.0.get(at..at + size);
            }
            at += length;
        }
        None
    }

    fn end(&self) -> u64 {
        let part = self.part(9);
        let sizes = (0..self.long(part) as usize).map(|index| self.long(part + 24 + index * 16));
        self.long(part + 8) + sizes.sum::<u64>()
    }
}

pub fn run() {
    let mut other = child("espera").spawn().unwrap();
    sleep(500);
    let path = env::temp_dir().join("vigilancia.dmp");
    let write = |kind: u32| {
        let file = fs::File::create(&path).unwrap();
        let process = other.as_raw_handle() as Handle;
        let target = file.as_raw_handle() as Handle;
        // SAFETY: los identificadores son válidos durante la llamada.
        let written = unsafe { MiniDumpWriteDump(process, other.id(), target, kind, 0, 0, 0) };
        drop(file);
        (written, Dump(fs::read(&path).unwrap()))
    };

    let (written, small) = write(0);
    let parts: Vec<u32> = small.parts().iter().map(|part| part.0).collect();
    println!(
        "volcado corto: {written} {:?} {parts:?}",
        String::from_utf8_lossy(&small.0[..4])
    );
    println!(
        "procesador: {} {}",
        small.0[small.part(7)],
        small.word(small.part(7) + 8)
    );

    let (written, full) = write(FULL_MEMORY | MEMORY_MAP);
    let parts: Vec<u32> = full.parts().iter().map(|part| part.0).collect();
    println!("volcado entero: {written} {parts:?}");
    check("tamaño", full.end() == full.0.len() as u64);
    let modules = full.modules();
    let names: Vec<&str> = modules.iter().map(|module| module.2.as_str()).collect();
    println!("primer módulo: {}", names[0]);
    check(
        "sus DLL",
        names.contains(&"ntdll.dll") && names.contains(&"kernel32.dll"),
    );
    check("código", full.memory(modules[0].0, 2) == Some(b"MZ"));

    let threads = full.part(3);
    println!("hilos: {}", full.word(threads));
    let first = threads + 4;
    let (stack, size) = (full.long(first + 24), full.word(first + 32) as usize);
    let place = full.word(first + 36) as usize;
    let same = full.memory(stack, size) == Some(&full.0[place..place + size]);
    check("pila", size > 0 && same);
    let context = full.word(first + 44) as usize;
    let (code, top) = (full.long(context + 0xF8), full.long(context + 0x98));
    let inside = modules
        .iter()
        .any(|&(base, size, _)| (base..base + size).contains(&code));
    check("por dónde va", inside && top == stack);

    let secret: String = SECRET.chars().rev().collect();
    let found = full
        .0
        .windows(secret.len())
        .any(|part| part == secret.as_bytes());
    check("lo que tenía en la memoria", found);
    check("sigue en marcha", other.try_wait().unwrap().is_none());
    let _ = fs::remove_file(path);
    finish(other);
}
