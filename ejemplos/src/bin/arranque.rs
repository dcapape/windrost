//! Hace de intérprete de comandos en la prueba de arranque: cuenta en un archivo las
//! veces que se ha abierto. Las dos primeras espera a que se teclee, y la tercera se
//! cierra sin leer ninguna tecla, como uno que falla al empezar.

use std::io::{self, Read, Write};
use std::{fs, process};

const VIRTUAL_INPUT: u32 = 0x200;
/// Con las órdenes de terminal activadas.
const VIRTUAL_OUTPUT: u32 = 7;
const COUNT: &str = r"C:\veces.txt";

#[repr(C)]
#[derive(Default)]
struct KeyRecord {
    kind: u16,
    down: i32,
    repeat: u16,
    key: u16,
    scan: u16,
    character: u16,
    state: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> u64;
    fn SetConsoleMode(console: u64, mode: u32) -> i32;
    fn ReadConsoleInputW(console: u64, target: *mut KeyRecord, count: u32, read: *mut u32) -> i32;
}

fn main() -> io::Result<()> {
    let before = fs::read_to_string(COUNT).map_or(0, |text| text.parse().unwrap_or(0));
    let count = before + 1;
    fs::write(COUNT, count.to_string())?;
    println!("abierto: {count}");
    // SAFETY: siempre se pueden pedir.
    let (input, output) = unsafe { (GetStdHandle(-10_i32 as u32), GetStdHandle(-11_i32 as u32)) };
    match count {
        1 => {
            let mut line = String::new();
            io::stdin().read_line(&mut line)?;
            println!("línea: {line:?}");
        }
        2 => loop {
            let (mut record, mut read) = (KeyRecord::default(), 0);
            // SAFETY: los punteros son válidos durante la llamada.
            unsafe { ReadConsoleInputW(input, &mut record, 1, &mut read) };
            if record.kind == 1 && record.down != 0 {
                println!("tecla: {:#x}", record.key);
                // Un código de error no es un fallo al empezar.
                process::exit(3);
            }
        },
        _ => {
            // La respuesta del terminal llega por la entrada, pero no es una tecla.
            // SAFETY: solo cambia los modos de la consola.
            unsafe {
                SetConsoleMode(input, VIRTUAL_INPUT);
                SetConsoleMode(output, VIRTUAL_OUTPUT);
            }
            print!("\x1b[6n");
            io::stdout().flush()?;
            let mut answer = Vec::new();
            for byte in io::stdin().lock().bytes() {
                answer.push(byte?);
                if answer.last() == Some(&b'R') {
                    break;
                }
            }
            println!("respuesta: {}", answer.starts_with(b"\x1b["));
        }
    }
    Ok(())
}
