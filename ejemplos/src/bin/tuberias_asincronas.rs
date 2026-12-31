//! Named pipes without waiting (`OVERLAPPED`): with events, with functions that are called on
//! completion and with completion ports, which is how `mio` and `tokio` use them. It must give the
//! same on Windows and on windrost.

use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::Duration;
use std::{ptr, thread};

type Handle = isize;
const INVALID: Handle = -1;
const OVERLAPPED: u32 = 0x4000_0000;
const INFINITE: u32 = u32::MAX;

const DUPLEX: u32 = 3;
const BYTES: u32 = 0;
const MESSAGES: u32 = 6;

#[repr(C)]
#[derive(Default)]
struct Overlapped {
    internal: usize,
    transferred: usize,
    offset: u64,
    event: Handle,
}

type Routine = extern "system" fn(u32, u32, *mut Overlapped);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CancelIo(file: Handle) -> i32;
    fn CancelIoEx(file: Handle, overlapped: *const Overlapped) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn ConnectNamedPipe(pipe: Handle, overlapped: *mut Overlapped) -> i32;
    fn CreateEventW(security: *const u8, manual: i32, signaled: i32, name: *const u16) -> Handle;
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const u8,
        creation: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;
    fn CreateIoCompletionPort(file: Handle, port: Handle, key: usize, threads: u32) -> Handle;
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
    fn GetLastError() -> u32;
    fn GetOverlappedResult(
        file: Handle,
        overlapped: *const Overlapped,
        transferred: *mut u32,
        wait: i32,
    ) -> i32;
    fn GetQueuedCompletionStatus(
        port: Handle,
        transferred: *mut u32,
        key: *mut usize,
        overlapped: *mut *mut Overlapped,
        ms: u32,
    ) -> i32;
    fn ReadFile(
        file: Handle,
        buffer: *mut u8,
        size: u32,
        read: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn ReadFileEx(
        file: Handle,
        buffer: *mut u8,
        size: u32,
        overlapped: *mut Overlapped,
        routine: Routine,
    ) -> i32;
    fn SetFileCompletionNotificationModes(file: Handle, flags: u8) -> i32;
    fn SleepEx(ms: u32, alertable: i32) -> u32;
    fn TransactNamedPipe(
        pipe: Handle,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
        read: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WaitForMultipleObjects(count: u32, objects: *const Handle, all: i32, ms: u32) -> u32;
    fn WaitForSingleObject(object: Handle, ms: u32) -> u32;
    fn WaitNamedPipeW(name: *const u16, ms: u32) -> i32;
    fn WriteFile(
        file: Handle,
        data: *const u8,
        size: u32,
        written: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn WriteFileEx(
        file: Handle,
        data: *const u8,
        size: u32,
        overlapped: *mut Overlapped,
        routine: Routine,
    ) -> i32;
}

fn error() -> u32 {
    unsafe { GetLastError() }
}

fn said(result: i32) -> String {
    match result {
        0 => format!("error {}", error()),
        _ => "bien".into(),
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn soon() {
    thread::sleep(Duration::from_millis(60));
}

/// One end, which is closed when dropped.
struct End(Handle);

impl Drop for End {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn create(name: &str, mode: u32, instances: u32) -> End {
    let name = wide(name);
    let open = DUPLEX | OVERLAPPED;
    let none = ptr::null();
    let pipe = unsafe { CreateNamedPipeW(name.as_ptr(), open, mode, instances, 100, 100, 0, none) };
    assert_ne!(pipe, INVALID, "error {}", error());
    End(pipe)
}

fn open(name: &str) -> End {
    const READ_WRITE: u32 = 0xC000_0000;
    // With permission only to know who it is, as `tokio` does.
    const IDENTIFICATION: u32 = 0x11_0000;
    let name = wide(name);
    let flags = OVERLAPPED | IDENTIFICATION;
    let none = ptr::null();
    let file = unsafe { CreateFileW(name.as_ptr(), READ_WRITE, 0, none, 3, flags, 0) };
    assert_ne!(file, INVALID, "error {}", error());
    End(file)
}

fn event() -> Handle {
    unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) }
}

/// An operation in progress. It does not move while the system has it.
struct Operation {
    overlapped: Box<Overlapped>,
    buffer: Vec<u8>,
    /// How it has started.
    started: String,
}

impl Operation {
    fn new(event: Handle, buffer: Vec<u8>, start: impl FnOnce(&mut Self) -> i32) -> Self {
        let mut overlapped = Box::<Overlapped>::default();
        overlapped.event = event;
        let mut operation = Self {
            overlapped,
            buffer,
            started: String::new(),
        };
        let result = start(&mut operation);
        operation.started = said(result);
        operation
    }

    fn connect(pipe: &End, event: Handle) -> Self {
        Self::new(event, Vec::new(), |o| unsafe {
            ConnectNamedPipe(pipe.0, &mut *o.overlapped)
        })
    }

    fn read(file: &End, event: Handle, size: usize) -> Self {
        Self::new(event, vec![0; size], |o| unsafe {
            let at = o.buffer.as_mut_ptr();
            ReadFile(file.0, at, size as u32, ptr::null_mut(), &mut *o.overlapped)
        })
    }

    fn write(file: &End, event: Handle, data: &[u8]) -> Self {
        Self::new(event, data.to_vec(), |o| unsafe {
            let (at, size) = (o.buffer.as_ptr(), data.len() as u32);
            WriteFile(file.0, at, size, ptr::null_mut(), &mut *o.overlapped)
        })
    }

    fn transact(pipe: &End, event: Handle, data: &[u8], size: usize) -> Self {
        Self::new(event, vec![0; size], |o| unsafe {
            TransactNamedPipe(
                pipe.0,
                data.as_ptr(),
                data.len() as u32,
                o.buffer.as_mut_ptr(),
                size as u32,
                ptr::null_mut(),
                &mut *o.overlapped,
            )
        })
    }

    fn result(&self, file: &End, wait: bool) -> String {
        let mut count = 0;
        let result =
            unsafe { GetOverlappedResult(file.0, &*self.overlapped, &mut count, wait as i32) };
        format!("{}, {count}", said(result))
    }

    fn text(&self, count: usize) -> String {
        format!("{:?}", String::from_utf8_lossy(&self.buffer[..count]))
    }
}

fn events() {
    const NAME: &str = r"\\.\pipe\mi-os-sucesos";
    let (first, second) = (event(), event());
    let signaled = |event| unsafe { WaitForSingleObject(event, 0) } == 0;
    let server = create(NAME, BYTES, 1);
    let connect = Operation::connect(&server, first);
    println!(
        "conectar: {}; {}",
        connect.started,
        connect.result(&server, false)
    );
    println!("también: {}", Operation::connect(&server, second).started);
    let client = open(NAME);
    println!(
        "conectado: {}; {}",
        signaled(first),
        connect.result(&server, true)
    );
    println!(
        "ya lo está: {}",
        Operation::connect(&server, second).started
    );

    // Several reads at once: they are served in order.
    let reads = [
        Operation::read(&server, first, 3),
        Operation::read(&server, second, 10),
    ];
    println!("leer: {}, {}", reads[0].started, reads[1].started);
    println!(
        "mal suceso: {}",
        Operation::write(&client, 1, b"no").started
    );
    println!("{} {}", signaled(first), signaled(second));
    let write = Operation::write(&client, 0, b"cuatro");
    println!(
        "escribir: {}; {}",
        write.started,
        write.result(&client, true)
    );
    let events = [first, second];
    println!("las dos: {}", unsafe {
        WaitForMultipleObjects(2, events.as_ptr(), 1, 5000)
    });
    println!("{}: {}", reads[0].result(&server, false), reads[0].text(3));
    println!("{}: {}", reads[1].result(&server, false), reads[1].text(3));

    // Full: the write waits, and can be canceled.
    let full = Operation::write(&client, first, &[b'x'; 90]);
    println!("cabe: {}; {}", full.started, full.result(&client, false));
    let more = Operation::write(&client, second, &[b'y'; 30]);
    println!("no cabe: {}; {}", more.started, more.result(&client, false));
    let read = Operation::read(&server, first, 5);
    println!("{}; {}", read.started, more.result(&client, false));
    let read = Operation::read(&server, first, 20);
    println!("{}; {}", read.started, more.result(&client, false));
    let more = Operation::write(&client, second, &[b'z'; 50]);
    println!("otra: {}", more.started);
    println!(
        "anular: {}",
        said(unsafe { CancelIoEx(client.0, &*more.overlapped) })
    );
    println!("{}", more.result(&client, true));
    println!(
        "otra vez: {}",
        said(unsafe { CancelIoEx(client.0, &*more.overlapped) })
    );
    let read = Operation::read(&server, first, 200);
    let count = read.overlapped.transferred;
    let start = count.saturating_sub(32);
    println!(
        "quedaban {count}: {:?}",
        String::from_utf8_lossy(&read.buffer[start..count])
    );

    // With nothing to cancel, and canceling one read among several.
    println!(
        "nada: {} {}",
        said(unsafe { CancelIo(server.0) }),
        said(unsafe { CancelIoEx(server.0, ptr::null()) })
    );
    let reads = [
        Operation::read(&server, first, 9),
        Operation::read(&server, second, 9),
    ];
    println!(
        "anular: {}",
        said(unsafe { CancelIoEx(server.0, &*reads[0].overlapped) })
    );
    println!("{}", reads[0].result(&server, true));
    Operation::write(&client, 0, b"sigue");
    println!("{}: {}", reads[1].result(&server, true), reads[1].text(5));

    // Without an event, the wait is on the pipe itself.
    let read = Operation::read(&server, 0, 9);
    println!("sin suceso: {} {}", read.started, signaled(server.0));
    let writer = thread::spawn(move || {
        soon();
        Operation::write(&client, 0, b"ya");
        client
    });
    println!("{}: {}", read.result(&server, true), read.text(2));
    println!("{}", signaled(server.0));
    let client = writer.join().unwrap();
    // And without `OVERLAPPED` it waits until it finishes.
    let writer = thread::spawn(move || {
        soon();
        Operation::write(&client, 0, b"sin nada");
        client
    });
    let (mut buffer, mut count) = ([0; 20], 0);
    let result = unsafe {
        ReadFile(
            server.0,
            buffer.as_mut_ptr(),
            20,
            &mut count,
            ptr::null_mut(),
        )
    };
    println!("sin OVERLAPPED: {}, {count}", said(result));
    let client = writer.join().unwrap();

    // Closes with operations in progress.
    let read = Operation::read(&server, first, 9);
    drop(client);
    println!("se va: {}", read.result(&server, true));
    println!("leer: {}", Operation::read(&server, first, 9).started);
    println!(
        "escribir: {}",
        Operation::write(&server, first, b"x").started
    );
    println!("conectar: {}", Operation::connect(&server, first).started);
    println!(
        "desconectar: {}",
        said(unsafe { DisconnectNamedPipe(server.0) })
    );
    let connect = Operation::connect(&server, first);
    println!("otra vez: {}", connect.started);
    println!(
        "anular: {}",
        said(unsafe { CancelIoEx(server.0, ptr::null()) })
    );
    println!("{}", connect.result(&server, true));
    let client = open(NAME);
    println!(
        "sigue abierta: {}",
        Operation::connect(&server, first).started
    );
    let read = Operation::read(&client, first, 9);
    let own = Operation::read(&server, second, 9);
    println!("cortar: {}", said(unsafe { DisconnectNamedPipe(server.0) }));
    println!(
        "{}; {}",
        read.result(&client, true),
        own.result(&server, true)
    );
    let connect = Operation::connect(&server, first);
    println!(
        "cortar sin nadie: {}",
        said(unsafe { DisconnectNamedPipe(server.0) })
    );
    println!("{}", connect.result(&server, true));
    let connect = Operation::connect(&server, first);
    let ended = signaled(first);
    drop(server);
    println!("cerrar: {} {ended} {}", connect.started, unsafe {
        WaitForSingleObject(first, 5000)
    });
    println!("{:#x}", connect.overlapped.internal);

    // A transaction is a single operation.
    let server = create(NAME, MESSAGES, 1);
    let client = open(NAME);
    let mode = 2;
    unsafe { SetNamedPipeHandleState(client.0, &mode, ptr::null(), ptr::null()) };
    let transaction = Operation::transact(&client, first, b"pregunta", 5);
    let read = Operation::read(&server, second, 20);
    println!(
        "{}; {}: {}",
        transaction.started,
        read.started,
        read.text(8)
    );
    Operation::write(&server, 0, b"respuesta");
    println!(
        "{}: {}",
        transaction.result(&client, true),
        transaction.text(5)
    );
    let read = Operation::read(&client, first, 20);
    println!(
        "{}, {}: {}",
        read.started,
        read.result(&client, true),
        read.text(4)
    );
    Operation::write(&server, 0, b"adelantada");
    let read = Operation::read(&client, first, 4);
    println!(
        "no cabe: {}, {}: {}",
        read.started,
        read.result(&client, true),
        read.text(4)
    );
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetNamedPipeHandleState(
        pipe: Handle,
        mode: *const u32,
        maximum: *const u32,
        ms: *const u32,
    ) -> i32;
}

static CALLS: AtomicU32 = AtomicU32::new(0);

extern "system" fn called(error: u32, count: u32, overlapped: *mut Overlapped) {
    let number = unsafe { (*overlapped).event };
    println!("  función {number}: error {error}, {count} bytes");
    CALLS.fetch_add(1, SeqCst);
}

fn routines() {
    const NAME: &str = r"\\.\pipe\mi-os-funciones";
    let (server, client) = (create(NAME, BYTES, 1), open(NAME));
    let mut buffer = [0; 20];
    let mut operations = [
        Overlapped::default(),
        Overlapped::default(),
        Overlapped::default(),
    ];
    for (index, operation) in operations.iter_mut().enumerate() {
        operation.event = index as Handle + 1;
    }
    let [read, write, last] = &mut operations;
    unsafe {
        let at = buffer.as_mut_ptr();
        println!("leer: {}", said(ReadFileEx(server.0, at, 20, read, called)));
        println!(
            "escribir: {}",
            said(WriteFileEx(client.0, b"hola".as_ptr(), 4, write, called))
        );
        while CALLS.load(SeqCst) < 2 {
            SleepEx(1000, 1);
        }
        println!("leer: {}", said(ReadFileEx(server.0, at, 20, last, called)));
        println!("aún no: {}", SleepEx(20, 1));
        drop(client);
        println!("se va: {}", SleepEx(5000, 1));
        println!(
            "al momento: {}",
            said(ReadFileEx(server.0, at, 20, last, called))
        );
        println!("sin aviso: {}", SleepEx(20, 1));
    }
}

/// A notification from the port, and whether it is the one for that operation.
fn next(port: Handle, expected: &Operation) -> String {
    let (mut count, mut key, mut overlapped) = (0, 0, ptr::null_mut());
    let result =
        unsafe { GetQueuedCompletionStatus(port, &mut count, &mut key, &mut overlapped, 100) };
    if overlapped.is_null() {
        return "sin aviso".into();
    }
    let own = ptr::eq(overlapped, &*expected.overlapped);
    format!(
        "{}, clave {key}, {count} bytes, la suya: {own}",
        said(result)
    )
}

fn ports() {
    const NAME: &str = r"\\.\pipe\mi-os-puertos";
    for skip in [false, true] {
        println!("sin avisar de lo inmediato: {skip}");
        let port = unsafe { CreateIoCompletionPort(INVALID, 0, 0, 1) };
        let bind = |file: &End, key| unsafe {
            CreateIoCompletionPort(file.0, port, key, 0);
            if skip {
                SetFileCompletionNotificationModes(file.0, 1);
            }
        };
        let server = create(NAME, MESSAGES, 1);
        bind(&server, 1);
        let connect = Operation::connect(&server, 0);
        println!("conectar: {}, {}", connect.started, next(port, &connect));
        let client = open(NAME);
        bind(&client, 2);
        println!("llega: {}", next(port, &connect));
        let connect = Operation::connect(&server, 0);
        println!("ya está: {}, {}", connect.started, next(port, &connect));

        let read = Operation::read(&server, 0, 9);
        println!("leer: {}, {}", read.started, next(port, &read));
        let write = Operation::write(&client, 0, b"uno");
        println!("escribir: {}", write.started);
        println!("lo leído: {}", next(port, &read));
        println!("lo escrito: {}", next(port, &write));
        // Those that finish at once.
        let write = Operation::write(&client, 0, b"dos y tres");
        println!("escribir: {}, {}", write.started, next(port, &write));
        let read = Operation::read(&server, 0, 4);
        println!("a medias: {}, {}", read.started, next(port, &read));
        let read = Operation::read(&server, 0, 9);
        println!("el resto: {}, {}", read.started, next(port, &read));
        let write = Operation::write(&client, 0, b"");
        println!("vacío: {}, {}", write.started, next(port, &write));
        let read = Operation::read(&server, 0, 4);
        println!("leerlo: {}, {}", read.started, next(port, &read));
        let read = Operation::read(&server, 0, 4);
        let write = Operation::write(&client, 0, b"dos y tres");
        println!("esperada a medias: {}, {}", read.started, next(port, &read));
        println!("{}, {}", write.started, next(port, &write));
        let read = Operation::read(&server, 0, 9);
        println!("{}, {}", read.started, next(port, &read));

        // Canceling and closing also notify.
        let read = Operation::read(&client, 0, 9);
        unsafe { CancelIoEx(client.0, &*read.overlapped) };
        println!("anulada: {}", next(port, &read));
        let read = Operation::read(&client, 0, 9);
        drop(client);
        println!("cerrada: {}", next(port, &read));
        let read = Operation::read(&server, 0, 9);
        println!("sin cliente: {}, {}", read.started, next(port, &read));
        unsafe { CloseHandle(port) };
    }
}

/// What is known about a server instance.
enum Step {
    Connecting,
    Reading,
    Writing,
}

/// A single thread serves all the clients with one port.
fn echo() {
    const NAME: &str = r"\\.\pipe\mi-os-eco";
    const INSTANCES: usize = 4;
    const CLIENTS: usize = 12;
    let port = unsafe { CreateIoCompletionPort(INVALID, 0, 0, 1) };
    let mut instances: Vec<_> = (0..INSTANCES)
        .map(|index| {
            let pipe = create(NAME, BYTES, INSTANCES as u32);
            unsafe { CreateIoCompletionPort(pipe.0, port, index, 0) };
            let operation = Operation::connect(&pipe, 0);
            (pipe, operation, Step::Connecting)
        })
        .collect();
    let client = |index: usize| {
        let name = wide(NAME);
        while unsafe { WaitNamedPipeW(name.as_ptr(), INFINITE) } == 0 {}
        // Another thread may have got there first.
        let file = loop {
            let mut options = std::fs::File::options();
            match options.read(true).write(true).open(NAME) {
                Ok(file) => break file,
                Err(_) => unsafe { WaitNamedPipeW(name.as_ptr(), 5000) },
            };
        };
        use std::io::{Read, Write};
        let mut correct = 0;
        for round in 0..20 {
            let text = format!("cliente {index}, vuelta {round}");
            (&file).write_all(text.as_bytes()).unwrap();
            let mut answer = vec![0; text.len()];
            (&file).read_exact(&mut answer).unwrap();
            correct += (answer == text.as_bytes()) as u32;
        }
        correct
    };
    let clients: Vec<_> = (0..CLIENTS)
        .map(|index| thread::spawn(move || client(index)))
        .collect();
    let (mut finished, mut bytes) = (0, 0);
    while finished < CLIENTS {
        let (mut count, mut key, mut overlapped) = (0, 0, ptr::null_mut());
        let result = unsafe {
            GetQueuedCompletionStatus(port, &mut count, &mut key, &mut overlapped, 10_000)
        };
        assert!(!overlapped.is_null(), "el puerto no avisa: {}", error());
        let (pipe, operation, step) = &mut instances[key];
        (*operation, *step) = match step {
            _ if result == 0 => {
                finished += 1;
                unsafe { DisconnectNamedPipe(pipe.0) };
                (Operation::connect(pipe, 0), Step::Connecting)
            }
            Step::Connecting | Step::Writing => (Operation::read(pipe, 0, 100), Step::Reading),
            Step::Reading => {
                bytes += count;
                let data = operation.buffer[..count as usize].to_vec();
                (Operation::write(pipe, 0, &data), Step::Writing)
            }
        };
        if operation.started == "error 109" {
            // It left before the read was requested: there will be no notification.
            finished += 1;
            unsafe { DisconnectNamedPipe(pipe.0) };
            (*operation, *step) = (Operation::connect(pipe, 0), Step::Connecting);
        }
        assert!(
            ["bien", "error 997"].contains(&&*operation.started),
            "{}",
            operation.started
        );
    }
    let correct: u32 = clients
        .into_iter()
        .map(|client| client.join().unwrap())
        .sum();
    println!("{finished} clientes, {bytes} bytes, {correct} vueltas bien");
}

fn main() {
    let parts: [(&str, fn()); 5] = [
        ("sucesos", events),
        ("funciones", routines),
        ("puertos", ports),
        ("eco", echo),
        ("fin", || ()),
    ];
    for (name, part) in parts {
        println!("[{name}]");
        part();
    }
}
