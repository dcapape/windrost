//! Lee del teclado de las tres formas que tiene un programa de consola: por líneas,
//! por teclas y como un terminal.

use std::io::{self, BufRead, Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

const PROCESSED_INPUT: u32 = 1;
const LINE_INPUT: u32 = 2;
const ECHO_INPUT: u32 = 4;
const VIRTUAL_INPUT: u32 = 0x200;
const VIRTUAL_OUTPUT: u32 = 4;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct KeyRecord {
    kind: u16,
    down: i32,
    repeat: u16,
    key: u16,
    scan: u16,
    character: u16,
    state: u32,
}

#[repr(C)]
#[derive(Default)]
struct ScreenInfo {
    size: [i16; 2],
    cursor: [i16; 2],
    attributes: u16,
    window: [i16; 4],
    maximum: [i16; 2],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> u64;
    fn GetConsoleMode(console: u64, mode: *mut u32) -> i32;
    fn SetConsoleMode(console: u64, mode: u32) -> i32;
    fn ReadConsoleInputW(console: u64, target: *mut KeyRecord, count: u32, read: *mut u32) -> i32;
    fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
    fn GetConsoleScreenBufferInfo(console: u64, target: *mut ScreenInfo) -> i32;
}

#[link(name = "msvcrt")]
unsafe extern "C" {
    fn _getch() -> i32;
    fn _kbhit() -> i32;
    fn _cputs(text: *const u8) -> i32;
}

static INTERRUPTIONS: AtomicU32 = AtomicU32::new(0);

extern "system" fn interrupted(event: u32) -> i32 {
    println!("aviso de la consola: {event}");
    INTERRUPTIONS.fetch_add(1, Ordering::Relaxed);
    1
}

fn ask(question: &str) -> io::Result<()> {
    print!("{question}: ");
    io::stdout().flush()
}

fn main() -> io::Result<()> {
    // SAFETY: los punteros son válidos durante cada llamada.
    unsafe {
        let (input, output) = (GetStdHandle(-10_i32 as u32), GetStdHandle(-11_i32 as u32));
        let mut mode = 0;
        println!("entrada: {} {mode:#x}", GetConsoleMode(input, &mut mode));

        let mut line = String::new();
        ask("nombre")?;
        io::stdin().lock().read_line(&mut line)?;
        println!("leído: {line:?}");
        line.clear();
        ask("otra vez")?;
        io::stdin().lock().read_line(&mut line)?;
        println!("leído: {line:?}");

        // Tecla a tecla, hasta Intro.
        SetConsoleMode(input, PROCESSED_INPUT);
        println!("pulsa teclas");
        loop {
            let (mut record, mut count) = (KeyRecord::default(), 0);
            ReadConsoleInputW(input, &mut record, 1, &mut count);
            if record.kind == 1 && record.down != 0 {
                let c = char::from_u32(record.character as u32);
                println!("tecla {:#x} {c:?} {:#x}", record.key, record.state);
                if record.key == 13 {
                    break;
                }
            }
        }

        // Como un terminal: las flechas llegan como secuencias de escape.
        let raw = VIRTUAL_INPUT;
        SetConsoleMode(input, raw);
        println!("modo terminal");
        let mut bytes = Vec::new();
        for byte in io::stdin().lock().bytes() {
            let byte = byte?;
            if byte == b'.' {
                break;
            }
            bytes.push(byte);
        }
        println!("bytes: {:?}", String::from_utf8_lossy(&bytes));

        // Las respuestas del terminal también llegan por la entrada.
        SetConsoleMode(output, 3 | VIRTUAL_OUTPUT);
        // Los textos de `ESC _` y `ESC P` no se ven, aunque lleven un pitido.
        print!("\x1b[2J\x1b[5;9H\x1b_Goculto\x07\x1b\\\x1bP$q q\x1b\\\x1b[6n");
        io::stdout().flush()?;
        let mut answer = [0; 6];
        io::stdin().lock().read_exact(&mut answer)?;
        let mut screen = ScreenInfo::default();
        GetConsoleScreenBufferInfo(output, &mut screen);
        println!(
            "\r\nposición: {:?} {:?}",
            String::from_utf8_lossy(&answer),
            screen.cursor
        );
        print!(
            "\x1b[1;32mverde\x1b[0m \x1b[7mdel revés\x1b[0m \x1b[38;2;255;128;0mnaranja\x1b[0m "
        );
        println!("┌─┬─┐ │█▓▒░│ ╰───╯ ⣿⠿ ←↑→↓");

        // Con la biblioteca de C.
        _cputs(c"con conio\r\n".as_ptr().cast());
        println!("sin eco");
        while _kbhit() == 0 {
            thread::sleep(Duration::from_millis(5));
        }
        println!("_getch: {:?}", [_getch(), _getch(), _getch()]);

        SetConsoleMode(input, PROCESSED_INPUT | LINE_INPUT | ECHO_INPUT);
        SetConsoleCtrlHandler(interrupted, 1);
        println!("pulsa Ctrl+C");
        while INTERRUPTIONS.load(Ordering::Relaxed) == 0 {
            thread::sleep(Duration::from_millis(10));
        }
        SetConsoleCtrlHandler(interrupted, 0);
    }
    println!("ahora sin atenderlo");
    loop {
        thread::sleep(Duration::from_secs(1));
    }
}
