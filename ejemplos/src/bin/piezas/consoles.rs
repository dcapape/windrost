//! Las consolas virtuales (`CreatePseudoConsole`): este programa se abre a sí mismo en una y
//! hace de terminal.

use crate::{check, wide};
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

#[repr(C)]
#[derive(Clone, Copy)]
struct Place {
    x: i16,
    y: i16,
}

#[repr(C)]
#[derive(Default)]
struct Created {
    process: u64,
    thread: u64,
    ids: [u32; 2],
}

#[repr(C)]
#[derive(Default)]
struct Screen {
    size: [i16; 2],
    cursor: [i16; 2],
    attributes: u16,
    window: [i16; 4],
    most: [i16; 2],
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CancelSynchronousIo(thread: u64) -> i32;
    fn ClosePseudoConsole(console: u64);
    fn CreatePipe(reader: *mut u64, writer: *mut u64, security: u64, size: u32) -> i32;
    fn CreateProcessW(
        program: *const u16,
        line: *mut u16,
        process: u64,
        thread: u64,
        inherit: i32,
        flags: u32,
        variables: u64,
        folder: *const u16,
        startup: *const [u64; 14],
        created: *mut Created,
    ) -> i32;
    fn CreatePseudoConsole(
        size: Place,
        input: u64,
        output: u64,
        flags: u32,
        target: *mut u64,
    ) -> i32;
    fn DeleteProcThreadAttributeList(list: *mut u64);
    fn GetConsoleScreenBufferInfo(console: u64, screen: *mut Screen) -> i32;
    fn GetExitCodeProcess(process: u64, code: *mut u32) -> i32;
    fn GetLastError() -> u32;
    fn GetStdHandle(which: u32) -> u64;
    fn InitializeProcThreadAttributeList(
        list: *mut u64,
        count: u32,
        flags: u32,
        size: *mut usize,
    ) -> i32;
    fn ReadConsoleInputW(console: u64, records: *mut [u16; 10], most: u32, count: *mut u32) -> i32;
    fn ResizePseudoConsole(console: u64, size: Place) -> i32;
    fn SetConsoleCursorPosition(console: u64, place: Place) -> i32;
    fn SetConsoleMode(console: u64, mode: u32) -> i32;
    fn SetConsoleTextAttribute(console: u64, attributes: u16) -> i32;
    fn SetConsoleTitleW(title: *const u16) -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut u64,
        flags: u32,
        kind: usize,
        value: u64,
        size: usize,
        previous: u64,
        returned: u64,
    ) -> i32;
    fn WaitForSingleObject(object: u64, ms: u32) -> u32;
}

const PSEUDO_CONSOLE: usize = 0x2_0016;

fn output() -> u64 {
    // SAFETY: no tiene requisitos.
    unsafe { GetStdHandle(-11_i32 as u32) }
}

fn screen() -> Screen {
    let mut screen = Screen::default();
    // SAFETY: la estructura dura lo que la llamada.
    unsafe { GetConsoleScreenBufferInfo(output(), &mut screen) };
    screen
}

/// Lo que hace el programa que está dentro.
pub fn child() {
    print!("hola\nadiós\n");
    let input = std::io::stdin();
    // SAFETY: los punteros duran lo que cada llamada.
    unsafe {
        SetConsoleCursorPosition(output(), Place { x: 10, y: 5 });
        SetConsoleTextAttribute(output(), 0x1C);
        print!("rojo");
        std::io::stdout().flush().unwrap();
        SetConsoleTextAttribute(output(), 7);
        SetConsoleTitleW(wide("un título").as_ptr());
        println!();
        let size = screen().size;
        println!("mide {}x{}", size[0], size[1]);
        let mut line = String::new();
        input.read_line(&mut line).unwrap();
        println!("leído [{}]", line.trim_end());

        // Con las secuencias activadas, las preguntas las contesta la consola.
        SetConsoleMode(output(), 7);
        println!("\x1B[32mverde\x1B[m\x1B[6n");
        let console = GetStdHandle(-10_i32 as u32);
        SetConsoleMode(console, 0);
        let next = || {
            let (mut record, mut count) = ([0_u16; 10], 0);
            loop {
                ReadConsoleInputW(console, &mut record, 1, &mut count);
                // Una tecla pulsada, con su número y su letra.
                if record[0] == 1 && record[2] != 0 {
                    return (record[5], record[7], record[8] & 0x1F);
                }
            }
        };
        let answer: String = std::iter::from_fn(|| Some(next().1 as u8 as char))
            .take_while(|&c| c != 'R')
            .collect();
        println!("contesta {}", answer.trim_start_matches('\x1B'));
        println!("teclas {:?}", [next(), next(), next()]);
        while screen().size != [100, 20] {
            std::thread::sleep(Duration::from_millis(10));
        }
        println!("ahora mide {:?}", screen().size);
        SetConsoleMode(console, 7);
    }
    // Hasta que cierren la consola, o llegue Ctrl+C.
    input.read_line(&mut String::new()).unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

struct Terminal {
    console: u64,
    input: File,
    news: Receiver<Vec<u8>>,
    seen: String,
}

impl Terminal {
    fn new() -> Self {
        // SAFETY: los identificadores que se dan a `File` son suyos.
        unsafe {
            let [mut input, mut to_input, mut from_output, mut output] = [0; 4];
            CreatePipe(&mut input, &mut to_input, 0, 0);
            CreatePipe(&mut from_output, &mut output, 0, 0);
            let mut console = 0;
            let size = Place { x: 60, y: 20 };
            let done = CreatePseudoConsole(size, input, output, 0, &mut console);
            check("consola virtual", (done, console != 0), (0, true));
            // La consola se queda con sus copias.
            let own = |handle: u64| File::from(OwnedHandle::from_raw_handle(handle as _));
            drop((own(input), own(output)));
            let (sender, news) = channel();
            let mut reader = own(from_output);
            std::thread::spawn(move || {
                let mut buffer = [0; 4096];
                while let Ok(count @ 1..) = reader.read(&mut buffer) {
                    let _ = sender.send(buffer[..count].to_vec());
                }
            });
            Self {
                console,
                input: own(to_input),
                news,
                seen: String::new(),
            }
        }
    }

    /// Espera a que salga un texto, y da lo que ha salido hasta él.
    fn until(&mut self, text: &str) -> String {
        loop {
            if let Some(at) = self.seen.find(text) {
                let rest = self.seen.split_off(at + text.len());
                return std::mem::replace(&mut self.seen, rest);
            }
            match self.news.recv_timeout(Duration::from_secs(5)) {
                Ok(bytes) => self.seen.push_str(&String::from_utf8_lossy(&bytes)),
                Err(error) => {
                    check(
                        text,
                        format!("{error:?}, tras {:?}", self.seen),
                        text.into(),
                    );
                    return String::new();
                }
            }
        }
    }

    fn send(&mut self, text: &str) {
        self.input.write_all(text.as_bytes()).unwrap();
    }

    /// Se abre a sí mismo dentro.
    fn open(&self, argument: &str) -> Created {
        let mut created = Created::default();
        // SAFETY: la lista y los textos duran lo que la llamada.
        unsafe {
            let mut size = 0;
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
            let mut list = vec![0_u64; size.div_ceil(8)];
            let ready = InitializeProcThreadAttributeList(list.as_mut_ptr(), 1, 0, &mut size);
            check("lista de atributos", ready, 1);
            let kind = PSEUDO_CONSOLE;
            let list = list.as_mut_ptr();
            let added = UpdateProcThreadAttribute(list, 0, kind, self.console, 8, 0, 0);
            check("atributo", added, 1);
            UpdateProcThreadAttribute(list, 0, kind, self.console, 8, 0, 0);
            check("repetido", GetLastError(), 698);
            // `STARTUPINFOEX`.
            let mut startup = [0_u64; 14];
            (startup[0], startup[13]) = (112, list as u64);
            let program = std::env::current_exe().unwrap();
            let mut line = wide(&format!("\"{}\" {argument}", program.display()));
            let done = CreateProcessW(
                null(),
                line.as_mut_ptr(),
                0,
                0,
                0,
                0x8_0000,
                0,
                null(),
                &startup,
                &mut created,
            );
            check("programa dentro", done, 1);
            DeleteProcThreadAttributeList(list);
        }
        created
    }
}

pub fn run() {
    let mut terminal = Terminal::new();
    let created = terminal.open("consola-hija");
    let first = terminal.until("mide 60x20\r\n");
    let expected = "hola\r\nadiós\r\n\x1B[6;11H\x1B[0;91;44mrojo";
    check("lo que escribe", first.starts_with(expected), true);
    check("color normal", first.contains("\x1B[0m"), true);
    check("título", first.contains("\x1B]0;un título\x07"), true);
    if !first.starts_with(expected) {
        println!("{first:?}");
    }
    terminal.send("uñoo\x7F\r");
    terminal.until("leído [uño]\r\n");
    let green = terminal.until("contesta [10;6\r\n");
    check("color", green.contains("\x1B[32mverde\x1B[m"), true);
    check("pregunta contestada", green.contains("\x1B[6n"), false);
    terminal.send("a\x1B[1;5C\x1B[24~");
    // La flecha derecha con Ctrl, y F12.
    terminal.until("teclas [(65, 97, 0), (39, 0, 8), (123, 0, 0)]\r\n");
    // SAFETY: la consola y los identificadores siguen abiertos.
    unsafe {
        let size = Place { x: 100, y: 20 };
        check(
            "cambia de tamaño",
            ResizePseudoConsole(terminal.console, size),
            0,
        );
        terminal.until("ahora mide [100, 20]\r\n");
        terminal.send("\x03");
        check("Ctrl+C", WaitForSingleObject(created.process, 5000), 0);
        let mut code = 0;
        GetExitCodeProcess(created.process, &mut code);
        check("código", code, 0xC000_013A);

        // Al cerrarla acaban los programas que queden, y luego se acaba lo que sale.
        let created = terminal.open("consola-hija");
        terminal.until("mide 100x20\r\n");
        ClosePseudoConsole(terminal.console);
        check("cerrada", WaitForSingleObject(created.process, 5000), 0);
        let last = loop {
            match terminal.news.recv_timeout(Duration::from_secs(5)) {
                Ok(_) => {}
                Err(error) => break format!("{error:?}"),
            }
        };
        check("final", last, "Disconnected".into());
    }

    // Un hilo que espera a una tubería se puede interrumpir.
    let (mut reader, _writer) = std::io::pipe().unwrap();
    let thread = std::thread::spawn(move || reader.read(&mut [0]).unwrap_err().raw_os_error());
    use std::os::windows::io::AsRawHandle;
    let handle = thread.as_raw_handle() as u64;
    // SAFETY: el hilo sigue sin recoger.
    while unsafe { CancelSynchronousIo(handle) } == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    check("lectura interrumpida", thread.join().unwrap(), Some(995));

    // Lo mismo, con otro programa de mi-os dentro de lo normal.
    let answer = Command::new("ver").output();
    check("sin consola virtual", answer.is_ok(), true);
}
