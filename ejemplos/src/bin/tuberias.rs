//! Named pipes: bytes and messages, several instances, limits, errors and half-done closes, always
//! with calls that wait. The overlapped ones are in `tuberias_asincronas.rs`. It must give the same
//! on Windows and on windrost.

use std::process::{Command, Stdio};
use std::time::Duration;
use std::{ptr, thread};

type Handle = isize;
const INVALID: Handle = -1;

const INBOUND: u32 = 1;
const OUTBOUND: u32 = 2;
const DUPLEX: u32 = 3;
const FIRST: u32 = 0x8_0000;

const BYTES: u32 = 0;
const NOWAIT: u32 = 1;
const READ_MESSAGES: u32 = 2;
const MESSAGES: u32 = 4;

const READ: u32 = 0x8000_0000;
const WRITE: u32 = 0x4000_0000;
const OPEN_EXISTING: u32 = 3;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CallNamedPipeW(
        name: *const u16,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
        read: *mut u32,
        ms: u32,
    ) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn ConnectNamedPipe(pipe: Handle, overlapped: *mut u8) -> i32;
    fn CreateFileA(
        path: *const u8,
        access: u32,
        share: u32,
        security: *const u8,
        creation: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const u8,
        creation: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn CreateNamedPipeA(
        name: *const u8,
        open: u32,
        mode: u32,
        instances: u32,
        output: u32,
        input: u32,
        ms: u32,
        security: *const u8,
    ) -> Handle;
    fn CreateNamedPipeW(
        name: *const u16,
        open: u32,
        mode: u32,
        instances: u32,
        output: u32,
        input: u32,
        ms: u32,
        security: *const u8,
    ) -> Handle;
    fn DisconnectNamedPipe(pipe: Handle) -> i32;
    fn FlushFileBuffers(file: Handle) -> i32;
    fn GetFileType(file: Handle) -> u32;
    fn GetLastError() -> u32;
    fn GetNamedPipeClientProcessId(pipe: Handle, id: *mut u32) -> i32;
    fn GetNamedPipeHandleStateW(
        pipe: Handle,
        state: *mut u32,
        instances: *mut u32,
        collected: *mut u32,
        ms: *mut u32,
        user: *mut u16,
        user_size: u32,
    ) -> i32;
    fn GetNamedPipeInfo(
        pipe: Handle,
        flags: *mut u32,
        output: *mut u32,
        input: *mut u32,
        instances: *mut u32,
    ) -> i32;
    fn GetNamedPipeServerProcessId(pipe: Handle, id: *mut u32) -> i32;
    fn PeekNamedPipe(
        pipe: Handle,
        buffer: *mut u8,
        size: u32,
        read: *mut u32,
        available: *mut u32,
        left: *mut u32,
    ) -> i32;
    fn ReadFile(
        file: Handle,
        buffer: *mut u8,
        size: u32,
        read: *mut u32,
        overlapped: *mut u8,
    ) -> i32;
    fn SetNamedPipeHandleState(
        pipe: Handle,
        mode: *const u32,
        maximum: *const u32,
        ms: *const u32,
    ) -> i32;
    fn TransactNamedPipe(
        pipe: Handle,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
        read: *mut u32,
        overlapped: *mut u8,
    ) -> i32;
    fn WaitNamedPipeW(name: *const u16, ms: u32) -> i32;
    fn WriteFile(
        file: Handle,
        data: *const u8,
        size: u32,
        written: *mut u32,
        overlapped: *mut u8,
    ) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The result of a function that returns whether it went well.
fn said(result: i32) -> String {
    match result {
        0 => format!("error {}", unsafe { GetLastError() }),
        _ => "bien".into(),
    }
}

/// One end, which is closed when dropped.
struct End(Handle);

impl Drop for End {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

type Outcome<T> = Result<T, u32>;

fn end(handle: Handle) -> Outcome<End> {
    match handle {
        INVALID => Err(unsafe { GetLastError() }),
        handle => Ok(End(handle)),
    }
}

fn opened(result: &Outcome<End>) -> String {
    match result {
        Ok(_) => "abierta".into(),
        Err(error) => format!("error {error}"),
    }
}

/// Creates an instance with room for `size` bytes in each direction.
fn create(name: &str, open: u32, mode: u32, instances: u32, size: u32) -> Outcome<End> {
    let name = wide(name);
    end(unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            open,
            mode,
            instances,
            size,
            size,
            0,
            ptr::null(),
        )
    })
}

fn open_with(name: &str, access: u32, creation: u32) -> Outcome<End> {
    let name = wide(name);
    end(unsafe { CreateFileW(name.as_ptr(), access, 0, ptr::null(), creation, 0, 0) })
}

fn open(name: &str) -> Outcome<End> {
    open_with(name, READ | WRITE, OPEN_EXISTING)
}

/// The two ends of a freshly created pipe.
fn pair(name: &str, mode: u32, size: u32) -> (End, End) {
    let server = create(name, DUPLEX, mode, 1, size).unwrap();
    let client = open(name).unwrap();
    (server, client)
}

impl End {
    fn write(&self, data: &[u8]) -> String {
        let mut count = 9999;
        let size = data.len() as u32;
        let result = unsafe { WriteFile(self.0, data.as_ptr(), size, &mut count, ptr::null_mut()) };
        match result {
            0 => format!("error {}, {count}", unsafe { GetLastError() }),
            _ => format!("{count}"),
        }
    }

    fn read(&self, size: usize) -> String {
        let (mut buffer, mut count) = (vec![0; size], 9999);
        let at = buffer.as_mut_ptr();
        let result = unsafe { ReadFile(self.0, at, size as u32, &mut count, ptr::null_mut()) };
        let error = unsafe { GetLastError() };
        let text = String::from_utf8_lossy(&buffer[..size.min(count as usize)]).into_owned();
        match result {
            0 => format!("error {error}, {count} {text:?}"),
            _ => format!("{count} {text:?}"),
        }
    }

    /// What there is without taking it out: what was read, what remains and what is left of the
    /// message.
    fn peek(&self, size: usize) -> String {
        let mut buffer = vec![0; size];
        let (mut count, mut available, mut left) = (99, 99, 99);
        let at = match size {
            0 => ptr::null_mut(),
            _ => buffer.as_mut_ptr(),
        };
        let result = unsafe {
            PeekNamedPipe(
                self.0,
                at,
                size as u32,
                &mut count,
                &mut available,
                &mut left,
            )
        };
        if result == 0 {
            return said(result);
        }
        let text = String::from_utf8_lossy(&buffer[..count as usize]).into_owned();
        format!("{text:?}, hay {available}, faltan {left}")
    }

    fn client(&self) -> Result<u32, String> {
        let mut id = 0;
        match unsafe { GetNamedPipeClientProcessId(self.0, &mut id) } {
            0 => Err(said(0)),
            _ => Ok(id),
        }
    }

    fn connect(&self) -> String {
        said(unsafe { ConnectNamedPipe(self.0, ptr::null_mut()) })
    }

    fn disconnect(&self) -> String {
        said(unsafe { DisconnectNamedPipe(self.0) })
    }

    fn flush(&self) -> String {
        said(unsafe { FlushFileBuffers(self.0) })
    }

    fn mode(&self, mode: u32) -> String {
        said(unsafe { SetNamedPipeHandleState(self.0, &mode, ptr::null(), ptr::null()) })
    }

    /// The mode and how many instances there are.
    fn state(&self) -> String {
        let (mut state, mut instances) = (99, 99);
        let none = ptr::null_mut();
        let result = unsafe {
            GetNamedPipeHandleStateW(
                self.0,
                &mut state,
                &mut instances,
                none,
                none,
                ptr::null_mut(),
                0,
            )
        };
        match result {
            0 => said(result),
            _ => format!("modo {state}, {instances} instancias"),
        }
    }

    fn info(&self) -> String {
        let (mut flags, mut output, mut input, mut instances) = (99, 99, 99, 99);
        let result = unsafe {
            GetNamedPipeInfo(self.0, &mut flags, &mut output, &mut input, &mut instances)
        };
        match result {
            0 => said(result),
            _ => format!("tipo {flags}, {output} y {input} bytes, máximo {instances}"),
        }
    }

    fn transact(&self, data: &[u8], size: usize) -> String {
        let (mut buffer, mut count) = (vec![0; size], 9999);
        let result = unsafe {
            TransactNamedPipe(
                self.0,
                data.as_ptr(),
                data.len() as u32,
                buffer.as_mut_ptr(),
                size as u32,
                &mut count,
                ptr::null_mut(),
            )
        };
        answer(result, &buffer, count)
    }
}

fn answer(result: i32, buffer: &[u8], count: u32) -> String {
    let error = unsafe { GetLastError() };
    let text = String::from_utf8_lossy(&buffer[..buffer.len().min(count as usize)]);
    match result {
        0 => format!("error {error}, {text:?}"),
        _ => format!("{text:?}"),
    }
}

fn wait(name: &str, ms: u32) -> String {
    let name = wide(name);
    said(unsafe { WaitNamedPipeW(name.as_ptr(), ms) })
}

fn call(name: &str, data: &[u8], size: usize, ms: u32) -> String {
    let (name, mut buffer, mut count) = (wide(name), vec![0; size], 0);
    let result = unsafe {
        CallNamedPipeW(
            name.as_ptr(),
            data.as_ptr(),
            data.len() as u32,
            buffer.as_mut_ptr(),
            size as u32,
            &mut count,
            ms,
        )
    };
    answer(result, &buffer, count)
}

fn soon() {
    thread::sleep(Duration::from_millis(60));
}

/// Nombres, permisos e instancias.
fn creation() {
    const NAME: &str = r"\\.\pipe\mi-os\Creación";
    println!("no existe: {}", opened(&open(NAME)));
    println!("esperarla: {}", wait(NAME, 10));
    for name in [
        "pipe",
        r"\\.\pipe\",
        r"\\.\pipe",
        r"C:\pipe\algo",
        r"\\.\otra\algo",
    ] {
        println!("{name}: {}", opened(&create(name, DUPLEX, BYTES, 1, 0)));
    }
    let bad = [
        ("cero instancias", DUPLEX, BYTES, 0),
        ("demasiadas", DUPLEX, BYTES, 256),
        ("sin sentido", 0, BYTES, 1),
        ("mensajes de bytes", DUPLEX, READ_MESSAGES, 1),
        ("modo desconocido", DUPLEX, 0x100, 1),
        ("opción desconocida", DUPLEX | 0x100, BYTES, 1),
    ];
    for (what, access, mode, instances) in bad {
        let result = create(NAME, access, mode, instances, 0);
        println!("{what}: {}", opened(&result));
    }

    let mode = MESSAGES | READ_MESSAGES;
    let first = create(NAME, DUPLEX | FIRST, mode, 2, 100).unwrap();
    println!("servidor: {}; {}", first.info(), first.state());
    println!("es del tipo {}", unsafe { GetFileType(first.0) });
    let again = create(NAME, DUPLEX | FIRST, mode, 2, 100);
    println!("no es la primera: {}", opened(&again));
    let again = create(NAME, INBOUND, mode, 2, 100);
    println!("otro sentido: {}", opened(&again));
    let again = create(NAME, DUPLEX, BYTES, 2, 100);
    println!(
        "otro tipo: {}, {}",
        opened(&again),
        again.map_or(String::new(), |end| end.info())
    );
    let second = create(&NAME.to_uppercase(), DUPLEX, MESSAGES, 9, 50).unwrap();
    println!("segunda: {}; {}", second.info(), second.state());
    let third = create(NAME, DUPLEX, mode, 2, 100);
    println!("tercera: {}", opened(&third));
    println!("sin cliente: {}", first.client().unwrap_err());

    println!("libre: {}", wait(NAME, 10));
    let clients = [open(NAME).unwrap(), open(NAME).unwrap()];
    println!("cliente: {}; {}", clients[0].info(), clients[0].state());
    println!("tercer cliente: {}", opened(&open(NAME)));
    println!("ninguna libre: {}", wait(NAME, 30));
    println!(
        "cada uno con el suyo: {}, {}",
        clients[0].write(b"uno"),
        clients[1].write(b"dos")
    );
    println!("{}, {}", first.read(10), second.read(10));
    drop(second);
    println!("quedan: {}", first.state());
    drop(first);
    println!(
        "sin servidor: {}; {}",
        clients[0].state(),
        opened(&open(NAME))
    );
    println!("esperarla: {}", wait(NAME, 10));
    println!(
        "crearla otra vez: {}",
        opened(&create(NAME, DUPLEX | FIRST, mode, 1, 0))
    );
    drop(clients);

    // Messages have no place in a byte pipe.
    let server = create(NAME, DUPLEX, BYTES, 3, 0).unwrap();
    let again = create(NAME, DUPLEX, MESSAGES, 3, 0);
    println!("de mensajes: {}", opened(&again));
    let again = create(NAME, DUPLEX, mode, 3, 0);
    println!("que se leen: {}", opened(&again));
    drop((server, again));

    // With the single-byte text functions.
    let name = c"\\\\.\\pipe\\mi-os-a".as_ptr().cast();
    let server =
        end(unsafe { CreateNamedPipeA(name, DUPLEX, BYTES, 255, 100, 200, 0, ptr::null()) });
    let client =
        end(unsafe { CreateFileA(name, READ | WRITE, 0, ptr::null(), OPEN_EXISTING, 0, 0) });
    println!("en ANSI: {} {}", opened(&server), opened(&client));
    println!(
        "{}; {}",
        server.as_ref().unwrap().info(),
        client.as_ref().unwrap().info()
    );
    println!(
        "conectar el cliente: {}",
        client.as_ref().unwrap().connect()
    );
    println!("desconectarlo: {}", client.as_ref().unwrap().disconnect());
    let mut ids = [0; 4];
    unsafe {
        let (server, client) = (server.unwrap(), client.unwrap());
        GetNamedPipeClientProcessId(server.0, &mut ids[0]);
        GetNamedPipeServerProcessId(server.0, &mut ids[1]);
        GetNamedPipeClientProcessId(client.0, &mut ids[2]);
        GetNamedPipeServerProcessId(client.0, &mut ids[3]);
    }
    println!(
        "de este proceso: {:?}",
        ids.map(|id| id == std::process::id())
    );
}

/// A single direction, and how it can be opened.
fn directions() {
    const NAME: &str = r"\\.\pipe\mi-os-sentidos";
    let server = create(NAME, INBOUND, BYTES, 1, 100).unwrap();
    println!(
        "de entrada, para leer: {}",
        opened(&open_with(NAME, READ, 3))
    );
    println!("para las dos: {}", opened(&open(NAME)));
    println!("servidor: {}; {}", server.info(), server.mode(BYTES));
    let client = open_with(NAME, WRITE, 3).unwrap();
    println!("cliente: {}; {}", client.info(), client.state());
    println!("{} {}", client.write(b"hola"), server.read(10));
    println!("leer donde se escribe: {}", client.read(10));
    println!("escribir donde se lee: {}", server.write(b"x"));
    println!("mirar donde se escribe: {}", client.peek(1));
    println!("cambiar el modo: {}", client.mode(BYTES));
    drop((client, server));

    let server = create(NAME, OUTBOUND, BYTES, 1, 100).unwrap();
    println!(
        "de salida, para escribir: {}",
        opened(&open_with(NAME, WRITE, 3))
    );
    println!("servidor: {}; {}", server.info(), server.mode(BYTES));
    let client = open_with(NAME, READ, 3).unwrap();
    println!("cliente: {}; {}", client.info(), client.state());
    println!("{} {}", server.write(b"adios"), client.read(10));
    println!("cambiar el modo: {}", client.mode(BYTES));
    drop((client, server));

    for creation in 1..=5 {
        let server = create(NAME, DUPLEX, BYTES, 1, 0).unwrap();
        let client = open_with(NAME, READ | WRITE, creation);
        println!("forma de abrir {creation}: {}", opened(&client));
        drop((client, server));
        let client = open_with(NAME, READ | WRITE, creation);
        println!("si no existe: {}", opened(&client));
    }
    let server = create(NAME, DUPLEX, BYTES, 1, 0).unwrap();
    println!("sin permisos: {}", opened(&open_with(NAME, 0, 3)));
    drop(server);
}

fn bytes() {
    let (server, client) = pair(r"\\.\pipe\mi-os-bytes", BYTES, 100);
    println!("vacía: {}", server.peek(4));
    println!("{} {}", client.write(b"uno"), client.write(b"dos"));
    println!("mirar: {}; {}", server.peek(4), server.peek(0));
    println!("leer: {}, {}", server.read(4), server.read(4));
    println!("nada: {}", client.write(b""));
    println!("después: {}", client.write(b"algo"));
    println!("mirar: {}", server.peek(4));
    println!("leer: {}", server.read(10));
    println!("vuelta: {}", server.write(b"si"));
    println!("sin sitio para leer: {}", client.read(0));
    println!("leer: {}", client.read(10));
    // Whoever is already waiting does not notice an empty write.
    let reader = thread::spawn(move || (server.read(10), server));
    soon();
    client.write(b"");
    soon();
    client.write(b"por fin");
    let (result, server) = reader.join().unwrap();
    println!("esperando: {result}");
    // With room for nothing, it waits until there is something.
    let reader = thread::spawn(move || (server.read(0), server.read(5), server));
    soon();
    client.write(b"algo");
    let (nothing, result, _server) = reader.join().unwrap();
    println!("esperar sin leer: {nothing}, {result}");
    println!("modo de mensajes: {}", client.mode(READ_MESSAGES));
    println!("transacción: {}", client.transact(b"x", 10));
}

fn messages() {
    let mode = MESSAGES | READ_MESSAGES;
    let (server, client) = pair(r"\\.\pipe\mi-os-mensajes", mode, 100);
    println!("cliente: {}; {}", client.state(), client.info());
    println!("{} {}", client.write(b"uno"), client.write(b"catorce"));
    println!("mirar: {}; {}", server.peek(2), server.peek(0));
    println!("leer: {}", server.read(10));
    println!("mirar: {}", server.peek(3));
    println!(
        "a trozos: {}, {}, {}",
        server.read(3),
        server.read(2),
        server.read(9)
    );
    println!("vacío: {} {}", client.write(b""), client.write(b"y otro"));
    println!("mirar: {}", server.peek(10));
    println!("leer: {}, {}", server.read(10), server.read(10));
    // The client starts out reading bytes.
    println!("{} {}", server.write(b"abc"), server.write(b"def"));
    println!("mirar: {}", client.peek(4));
    println!("bytes: {}", client.read(4));
    println!(
        "cambiar: {}; {}",
        client.mode(READ_MESSAGES),
        client.state()
    );
    println!("el resto: {}", client.read(4));
    println!(
        "{} {} {}",
        server.write(b"a"),
        server.write(b""),
        server.write(b"b")
    );
    println!("a bytes: {}", client.mode(BYTES));
    println!("con uno vacío: {}", client.read(4));
    println!("mirar: {}", client.peek(4));
    client.mode(READ_MESSAGES);
    println!("modo malo: {}", client.mode(8));
    println!("vaciar: {}", server.disconnect());
}

fn transactions() {
    const NAME: &str = r"\\.\pipe\mi-os-transacciones";
    let mode = MESSAGES | READ_MESSAGES;
    let server = create(NAME, DUPLEX, mode, 1, 100).unwrap();
    // Answers each message with twice the text until the client leaves.
    let serve = move || {
        for _ in 0..6 {
            server.connect();
            let mut buffer = [0; 100];
            let mut count = 0;
            let none = ptr::null_mut();
            unsafe {
                while ReadFile(server.0, buffer.as_mut_ptr(), 100, &mut count, none) != 0 {
                    let text = buffer[..count as usize].repeat(2);
                    WriteFile(server.0, text.as_ptr(), count * 2, &mut count, none);
                }
            }
            server.flush();
            server.disconnect();
        }
    };
    let server = thread::spawn(serve);
    let client = open(NAME).unwrap();
    println!("leyendo bytes: {}", client.transact(b"no", 10));
    client.mode(READ_MESSAGES);
    println!("entera: {}", client.transact(b"hola", 10));
    println!("a medias: {}", client.transact(b"hola", 5));
    println!("con algo por leer: {}", client.transact(b"hola", 5));
    println!("el resto: {}", client.read(10));
    drop(client);
    println!("llamar: {}", call(NAME, b"uno", 10, 5000));
    println!("no cabe: {}", call(NAME, b"largo", 4, 5000));
    let clients: Vec<_> = (0..3)
        .map(|index| thread::spawn(move || call(NAME, format!("{index}").as_bytes(), 9, u32::MAX)))
        .collect();
    for client in clients {
        println!("a la vez: {}", client.join().unwrap());
    }
    server.join().unwrap();
    println!("no existe: {}", call(NAME, b"uno", 10, 10));
    let server = create(NAME, DUPLEX, BYTES, 1, 100).unwrap();
    println!("de bytes: {}", call(NAME, b"uno", 10, 10));
    println!("ya se ha ido: {}", server.read(10));
    println!("ocupada: {}", call(NAME, b"uno", 10, 10));
}

/// The server's cycle and what happens when one of the two leaves.
fn closing() {
    const NAME: &str = r"\\.\pipe\mi-os-cierres";
    let server = create(NAME, DUPLEX, BYTES, 1, 100).unwrap();
    println!(
        "sin cliente: {} | {} | {}",
        server.read(1),
        server.write(b"x"),
        server.peek(1)
    );
    println!("desconectar: {}", server.disconnect());
    println!("otra vez: {}", server.disconnect());
    println!(
        "usarla: {} | {} | {}",
        server.read(1),
        server.write(b"x"),
        server.peek(1)
    );
    println!(
        "abrir: {}; esperar: {}",
        opened(&open(NAME)),
        wait(NAME, 10)
    );

    // The server waits for someone to arrive.
    let client = thread::spawn(|| {
        soon();
        println!("esperar a que atienda: {}", wait(NAME, 5000));
        open(NAME).unwrap()
    });
    println!("conectar: {}", server.connect());
    let client = client.join().unwrap();
    println!("ya conectado: {}", server.connect());
    client.write(b"me voy");
    drop(client);
    println!("cliente cerrado: {}", server.connect());
    println!("escribirle: {}", server.write(b"x"));
    println!("abrir: {}", opened(&open(NAME)));
    println!("mirar: {}", server.peek(2));
    println!(
        "leer: {} | {} | {}",
        server.read(10),
        server.read(10),
        server.peek(2)
    );
    println!("vaciar: {}", server.flush());
    println!("desconectar: {}", server.disconnect());

    // The server disconnects: what has not been read is lost.
    let client = thread::spawn(|| {
        while wait(NAME, 5000) != "bien" {}
        open(NAME).unwrap()
    });
    server.connect();
    let client = client.join().unwrap();
    println!("{} {}", server.write(b"perdido"), client.write(b"tambien"));
    println!("cortar: {}", server.disconnect());
    println!(
        "cliente: {} | {} | {}",
        client.read(9),
        client.write(b"x"),
        client.peek(9)
    );
    println!(
        "{} | {} | {}",
        client.flush(),
        client.state(),
        client.mode(BYTES)
    );
    // The instance can be used by another while the first is still open.
    let next = thread::spawn(|| {
        while wait(NAME, 5000) != "bien" {}
        open(NAME).unwrap()
    });
    server.connect();
    let next = next.join().unwrap();
    println!("otro cliente: {} {}", next.write(b"nuevo"), server.read(9));
    println!("el de antes: {}", client.read(9));
    drop(client);
    println!("sigue: {} {}", server.write(b"si"), next.read(9));
    println!("{} ", server.write(b"ultimo"));
    drop(server);
    println!(
        "servidor cerrado: {} | {} | {}",
        next.write(b"x"),
        next.read(9),
        next.read(9)
    );
    println!("{} | {}", next.state(), next.info());
    drop(next);

    // Whoever is waiting finds out.
    let (server, client) = pair(NAME, BYTES, 100);
    let reader = thread::spawn(move || client.read(9));
    soon();
    drop(server);
    println!("leía y se cierra: {}", reader.join().unwrap());
    let (server, client) = pair(NAME, BYTES, 100);
    let reader = thread::spawn(move || client.read(9));
    soon();
    server.disconnect();
    println!("leía y se corta: {}", reader.join().unwrap());
    drop(server);
    let server = create(NAME, DUPLEX, BYTES, 1, 100).unwrap();
    let client = open(NAME).unwrap();
    let writer = thread::spawn(move || client.write(&[b'.'; 300]));
    let waiting = thread::spawn(|| wait(NAME, 5000));
    soon();
    drop(server);
    println!("escribía y se cierra: {}", writer.join().unwrap());
    println!("esperaba una libre: {}", waiting.join().unwrap());
}

/// With the room full it waits, or not if so requested.
fn full() {
    const NAME: &str = r"\\.\pipe\mi-os-llena";
    let (server, client) = pair(NAME, BYTES, 5000);
    println!("cabe: {}", client.write(&[b'a'; 5000]));
    let writer = thread::spawn(move || {
        let result = client.write(&[b'b'; 3000]);
        (client, result)
    });
    soon();
    println!("esperando: {}; {}", writer.is_finished(), server.peek(0));
    println!("{}", server.read(2000).len());
    soon();
    println!("aún no: {}; {}", writer.is_finished(), server.peek(0));
    println!("{}", server.read(1000).len());
    let (client, result) = writer.join().unwrap();
    println!("ya: {result}; {}", server.peek(0));

    println!("con datos sin leer: {}", client.mode(NOWAIT));
    println!("{}", server.read(5000).len());
    println!("sin esperar: {} {}", client.mode(NOWAIT), client.state());
    println!("cabe: {}", client.write(&[b'b'; 4990]));
    println!(
        "en parte: {}; {}",
        client.write(&[b'c'; 100]),
        server.peek(0)
    );
    println!("no cabe: {}", client.write(b"x"));
    println!("{}", server.read(10));
    println!(
        "en parte: {}; {}",
        client.write(&[b'c'; 100]),
        server.peek(0)
    );
    println!("nada que leer: {}", client.read(10));
    server.write(b"algo");
    println!("algo: {}", client.read(10));
    println!("{}", server.read(5000).len());
    println!("más de lo que cabe: {}", client.write(&[b'c'; 5001]));
    println!("justo: {}", client.write(&[b'c'; 5000]));
    drop((server, client));

    let mode = MESSAGES | READ_MESSAGES | NOWAIT;
    let server = create(NAME, DUPLEX, mode, 1, 5000).unwrap();
    println!("servidor sin esperar: {}", server.connect());
    let client = open(NAME).unwrap();
    println!("conectado: {} {}", server.connect(), client.state());
    println!(
        "mensajes: {} {}",
        server.write(&[b'd'; 4000]),
        server.write(&[b'e'; 4000])
    );
    println!("demasiado grande: {}", server.write(&[b'f'; 9000]));
    println!("mirar: {}", client.peek(1));
    println!("nada que leer: {}", server.read(10));
    println!("desconectar: {}", server.disconnect());
    println!("conectar: {}", server.connect());
    println!("otra vez: {}", server.connect());
    println!("de nuevo: {}", opened(&open(NAME)));
    println!("se ha ido: {}", server.connect());
    drop((server, client));

    // A message larger than the room arrives whole.
    let (server, client) = pair(NAME, MESSAGES | READ_MESSAGES, 0);
    let writer = thread::spawn(move || {
        let result = client.write(&[b'g'; 20000]);
        (client, result)
    });
    soon();
    println!("esperando: {}; {}", writer.is_finished(), server.peek(1));
    println!("trozo: {}", server.read(9000).len());
    soon();
    println!("esperando: {}", writer.is_finished());
    println!("resto: {}", server.read(20000).len());
    let (client, result) = writer.join().unwrap();
    println!("escrito: {result}");

    // Flushing waits until the other has read everything.
    println!("vaciar: {}", client.flush());
    drop((server, client));
    let (server, client) = pair(NAME, BYTES, 100);
    let reader = thread::spawn(move || {
        soon();
        let first = server.read(5);
        soon();
        let result = format!("{first}, {}", server.read(50));
        soon();
        (server, result)
    });
    println!("{}", client.write(b"hasta el final"));
    println!("vaciar: {}", client.flush());
    let (server, result) = reader.join().unwrap();
    println!("{result}");
    let closer = thread::spawn(move || {
        soon();
        drop(server);
    });
    println!("{}", client.write(b"nadie lo lee"));
    println!("si se cierra: {}", client.flush());
    closer.join().unwrap();
}

/// With another process, as they are really used, and with Rust's functions.
fn processes() {
    use std::io::{Read, Write};
    const NAME: &str = r"\\.\pipe\mi-os-procesos";
    let server = create(NAME, DUPLEX, BYTES, 2, 4096).unwrap();
    let mut children: Vec<_> = (0..3)
        .map(|index| {
            Command::new(std::env::current_exe().unwrap())
                .args(["client", NAME, &index.to_string()])
                .stdout(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    let mut total = 0;
    for _ in 0..3 {
        server.connect();
        let id = server.client().unwrap();
        let known = children.iter().any(|child| child.id() == id);
        let mut count = 0;
        loop {
            let (mut buffer, mut got) = ([0u8; 1000], 0);
            let at = buffer.as_mut_ptr();
            let none = ptr::null_mut();
            if unsafe { ReadFile(server.0, at, 1000, &mut got, none) } == 0 {
                break;
            }
            count += got;
            if buffer[got as usize - 1] == b'!' {
                server.write(b"recibido");
            }
        }
        total += count;
        println!("de un hijo: {known}, {count} bytes");
        server.disconnect();
    }
    println!("total: {total}");
    for child in &mut children {
        let mut text = String::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        println!("{} {:?}", text.trim(), child.wait().unwrap().code());
    }
    drop(server);

    let server = create(NAME, DUPLEX, BYTES, 1, 100).unwrap();
    let mut file = std::fs::File::options()
        .read(true)
        .write(true)
        .open(NAME)
        .unwrap();
    file.write_all(b"con File").unwrap();
    println!("{}", server.read(20));
    server.write(b"respuesta");
    let size = file
        .metadata()
        .map(|metadata| (metadata.is_file(), metadata.len()));
    println!("{:?}", size.map_err(|error| error.kind()));
    drop(server);
    let mut text = String::new();
    let result = file.read_to_string(&mut text);
    println!("{text:?} {:?}", result.map_err(|error| error.kind()));
}

fn client(name: &str, index: &str) {
    use std::io::{Read, Write};
    let mut file = loop {
        match std::fs::File::options().read(true).write(true).open(name) {
            Ok(file) => break file,
            Err(_) => wait(name, 5000),
        };
    };
    file.write_all(&[b'.'; 20_000]).unwrap();
    file.write_all(b"!").unwrap();
    let mut answer = [0; 8];
    file.read_exact(&mut answer).unwrap();
    println!("hijo {index}: {}", String::from_utf8_lossy(&answer));
}

fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    if let [_, name, index] = &arguments[..] {
        return client(name, index);
    }
    let parts: [(&str, fn()); 9] = [
        ("creación", creation),
        ("sentidos", directions),
        ("bytes", bytes),
        ("mensajes", messages),
        ("transacciones", transactions),
        ("cierres", closing),
        ("llena", full),
        ("procesos", processes),
        ("fin", || ()),
    ];
    for (name, part) in parts {
        println!("[{name}]");
        part();
    }
}
