//! Ports: LPC and ALPC.

use super::*;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateThread(s: u64, stack: usize, f: u64, a: u64, flags: u32, id: *mut u32) -> u64;
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
    fn GetExitCodeThread(thread: u64, code: *mut u32) -> i32;
}

const NAME: &str = r"\BaseNamedObjects\nativas.puerto";
const HEADER: usize = 40;
const REQUEST: u16 = 1;
const REPLY: u16 = 2;
const DATAGRAM: u16 = 3;
const PORT_CLOSED: u16 = 5;
const CLIENT_DIED: u16 = 6;
const CONNECTION: u16 = 10;
const DISCONNECTED: u32 = 0xC000_0037;
const REFUSED: u32 = 0xC000_0041;
const TOO_LONG: u32 = 0xC000_002F;
const SENTENCE: &[u8] = b"lo que hay en el cliente";

#[repr(C, align(8))]
struct Message {
    data: u16,
    total: u16,
    kind: u16,
    pieces: u16,
    who: [u64; 2],
    id: u32,
    fill: u32,
    view: u64,
    bytes: [u8; 600],
}

impl Message {
    fn new(text: &[u8]) -> Self {
        let mut bytes = [0; 600];
        bytes[..text.len()].copy_from_slice(text);
        Self {
            data: text.len() as u16,
            total: (text.len() + HEADER) as u16,
            kind: 0,
            pieces: 0,
            who: [0; 2],
            id: 0,
            fill: 0,
            view: 0,
            bytes,
        }
    }

    fn say(&mut self, text: &[u8]) {
        self.bytes[..text.len()].copy_from_slice(text);
        self.data = text.len() as u16;
        self.total = (text.len() + HEADER) as u16;
    }

    fn text(&self) -> &[u8] {
        &self.bytes[..self.data as usize]
    }
}

fn section() -> u64 {
    const EVERYTHING: u32 = 0xF_001F;
    let (mut handle, mut size) = (0_u64, 0x2_0000_u64);
    let (to, bytes) = (at(&mut handle), at(&mut size));
    check!(
        number!(NtCreateSection, to, EVERYTHING, 0, bytes, 4, 0x800_0000, 0),
        0
    );
    handle
}

fn close(handle: u64) {
    check!(number!(NtClose, handle), 0);
}

fn view(section: u64) -> [u64; 6] {
    [48, section, 0, 0, 0, 0]
}

/// Returns the port or the failure, and how much the server has said.
fn connect(text: &mut [u8; 64], length: usize, own: u64, other: u64) -> (Result<u64, u32>, usize) {
    let mut units = [0; 60];
    let mut name = wide(&mut units, NAME);
    let (mut port, mut largest, mut size) = (0_u64, 0_u32, length as u32);
    let mut quality = [12_u32, 2, 0];
    let (to, quality, bytes) = (at(&mut port), at(&mut quality), at(text));
    let (most, size_at) = (at(&mut largest), at(&mut size));
    let status = number!(
        NtConnectPort,
        to,
        at(&mut name),
        quality,
        own,
        other,
        most,
        bytes,
        size_at
    );
    if status != 0 {
        return (Err(status), size as usize);
    }
    check!(largest, 512);
    (Ok(port), size as usize)
}

/// What a client does, whose server is `serve`. Another program also does it.
pub unsafe extern "system" fn client(_: u64) -> u32 {
    let own_section = section();
    let (mut own, mut other) = (view(own_section), [24_u64, 0, 0]);
    let mut text = [0; 64];
    text[..8].copy_from_slice(b"hola, yo");
    let (port, size) = connect(&mut text, 8, at(&mut own), at(&mut other));
    check!(port.is_ok(), true);
    let Ok(port) = port else { return 1 };
    check!(&text[..size.min(64)], b"adelante");
    check!(own[3] >= 0x2_0000 && own[4] != 0 && own[5] != 0, true);
    check!(other[1] >= 0x2_0000 && other[2] != 0, true);

    // What it writes in its view, the server reads, and the other way round.
    // SAFETY: they are the two views, of at least 128 KB.
    unsafe {
        (own[4] as *mut u64).write_volatile(0x1234);
        let mut question = Message::new(b"vistas");
        let mut answer = Message::new(b"");
        let (asked, answered) = (at(&mut question), at(&mut answer));
        check!(number!(NtRequestWaitReplyPort, port, asked, answered), 0);
        check!(answer.text(), b"vistas: bien");
        check!(answer.kind & 0xFF, REPLY);
        check!((other[2] as *const u64).read_volatile(), 0x5678);
    }

    // The memory that the message says, and no other.
    let mut memory = [0_u8; 32];
    memory[..SENTENCE.len()].copy_from_slice(SENTENCE);
    let mut question = Message::new(b"trozo   ");
    question.bytes[8..12].copy_from_slice(&1_u32.to_le_bytes());
    question.bytes[16..24].copy_from_slice(&at(&mut memory).to_le_bytes());
    question.bytes[24..28].copy_from_slice(&(SENTENCE.len() as u32).to_le_bytes());
    (question.data, question.total) = (32, 32 + HEADER as u16);
    question.pieces = HEADER as u16 + 8;
    let mut answer = Message::new(b"");
    let (asked, answered) = (at(&mut question), at(&mut answer));
    check!(number!(NtRequestWaitReplyPort, port, asked, answered), 0);
    check!(answer.text(), SENTENCE);
    check!(&memory[..2], b"LO");

    let mut long = Message::new(&[1; 500]);
    check!(number!(NtRequestPort, port, at(&mut long)), TOO_LONG);
    let mut notice = Message::new(b"aviso");
    check!(number!(NtRequestPort, port, at(&mut notice)), 0);
    check!(number!(NtRegisterThreadTerminatePort, port), 0);
    close(own_section);
    0
}

struct Server {
    listener: u64,
    port: u64,
    own: [u64; 6],
    other: [u64; 3],
    client: u64,
}

fn listen() -> u64 {
    let mut units = [0; 60];
    let mut name = wide(&mut units, NAME);
    let mut attributes = attributes(&mut name);
    let mut port = 0_u64;
    let (to, place) = (at(&mut port), at(&mut attributes));
    check!(number!(NtCreatePort, to, place, 64, 512, 0), 0);
    let mut again = 0_u64;
    let to = at(&mut again);
    check!(number!(NtCreatePort, to, place, 64, 512, 0), 0xC000_0035);
    port
}

fn accept(listener: u64, own_section: u64, message: &mut Message) -> Server {
    let mut server = Server {
        listener,
        port: 0,
        own: view(own_section),
        other: [24, 0, 0],
        client: 0,
    };
    let place = at(message);
    check!(number!(NtListenPort, listener, place), 0);
    check!(message.kind & 0xFF, CONNECTION);
    check!(message.text(), b"hola, yo");
    server.client = message.who[1];
    message.say(b"adelante");
    let to = at(&mut server.port);
    let (own, other) = (at(&mut server.own), at(&mut server.other));
    check!(
        number!(NtAcceptConnectPort, to, 0x77, place, 1, own, other),
        0
    );
    check!(
        server.own[4] != 0 && server.own[5] != 0 && server.other[2] != 0,
        true
    );
    check!(number!(NtCompleteConnectPort, server.port), 0);
    check!(number!(NtCompleteConnectPort, server.port), 0xC000_000D);
    server
}

fn receive(server: &Server, message: &mut Message) {
    let mut context = 0_u64;
    let (context_at, place) = (at(&mut context), at(message));
    check!(
        number!(
            NtReplyWaitReceivePort,
            server.listener,
            context_at,
            0,
            place
        ),
        0
    );
    check!(context, 0x77);
}

fn serve(server: &Server) {
    let mut message = Message::new(b"");
    receive(server, &mut message);
    check!(
        (message.kind & 0xFF, message.text()),
        (REQUEST, &b"vistas"[..])
    );
    check!(message.who[1], server.client);
    // SAFETY: they are the two views.
    unsafe {
        check!((server.other[2] as *const u64).read_volatile(), 0x1234);
        (server.own[4] as *mut u64).write_volatile(0x5678);
    }
    check!(
        number!(NtImpersonateClientOfPort, server.port, at(&mut message)),
        0
    );
    let mut nothing = 0_u64;
    // ThreadImpersonationToken
    check!(
        number!(NtSetInformationThread, u64::MAX - 1, 5, at(&mut nothing), 8),
        0
    );
    message.say(b"vistas: bien");
    check!(number!(NtReplyPort, server.port, at(&mut message)), 0);
    // It has already been answered.
    check!(
        number!(NtReplyPort, server.port, at(&mut message)),
        0xC000_021F
    );

    receive(server, &mut message);
    let (mut piece, mut done) = ([0_u8; 32], 0_u64);
    let size = SENTENCE.len();
    let (place, to, count) = (at(&mut message), at(&mut piece), at(&mut done));
    let port = server.port;
    check!(
        number!(NtReadRequestData, port, place, 0, to, size, count),
        0
    );
    check!((&piece[..size], done), (SENTENCE, size as u64));
    check!(
        number!(NtReadRequestData, port, place, 0, to, size + 1, count),
        0xC000_000D
    );
    check!(
        number!(NtReadRequestData, port, place, 1, to, size, count),
        0xC000_000D
    );
    let mut capitals = *b"LO";
    let from = at(&mut capitals);
    check!(
        number!(NtWriteRequestData, port, place, 0, from, 2, count),
        0
    );
    message.say(SENTENCE);
    message.pieces = 0;
    check!(number!(NtReplyPort, port, place), 0);

    receive(server, &mut message);
    check!(
        (message.kind & 0xFF, message.text()),
        (DATAGRAM, &b"aviso"[..])
    );
    receive(server, &mut message);
    check!(
        (message.kind & 0xFF, message.who[1]),
        (CLIENT_DIED, server.client)
    );
}

fn run(function: unsafe extern "system" fn(u64) -> u32, argument: u64) -> u64 {
    // SAFETY: the function is one of ours.
    unsafe {
        CreateThread(
            0,
            0,
            function as *const () as u64,
            argument,
            0,
            ptr::null_mut(),
        )
    }
}

fn finish(thread: u64) -> u32 {
    let mut code = 0;
    // SAFETY: the handle is that of a thread of ours.
    unsafe {
        check!(WaitForSingleObject(thread, 10_000), 0);
        GetExitCodeThread(thread, &mut code);
    }
    close(thread);
    code
}

pub fn lpc() {
    let mut message = Message::new(b"");
    let listener = listen();
    let own_section = section();

    let thread = run(client, 0);
    let server = accept(listener, own_section, &mut message);
    serve(&server);
    check!(finish(thread), 0);
    close(server.port);

    // Another program.
    let started = debugger::start("cliente", 0);
    let server = accept(listener, own_section, &mut message);
    check!(message.who[0], started.process_id as u64);
    serve(&server);
    check!(debugger::end_of(&started), 0);
    receive(&server, &mut message);
    check!(message.kind & 0xFF, PORT_CLOSED);
    close(server.port);

    // It is not accepted.
    let thread = run(refused, 0);
    let place = at(&mut message);
    check!(number!(NtListenPort, listener, place), 0);
    message.say(b"no");
    let mut port = 0_u64;
    let to = at(&mut port);
    check!(number!(NtAcceptConnectPort, to, 0, place, 0, 0, 0), 0);
    check!((finish(thread), port), (REFUSED, 0));

    // It is closed while someone waits.
    let thread = run(refused, 0);
    check!(number!(NtListenPort, listener, place), 0);
    close(listener);
    check!(finish(thread), REFUSED);
    check!(connect(&mut [0; 64], 0, 0, 0).0, Err(0xC000_0034));
    close(own_section);
}

unsafe extern "system" fn refused(_: u64) -> u32 {
    let (port, _) = connect(&mut [0; 64], 4, 0, 0);
    port.err().unwrap_or(0)
}

// --- ALPC ---

const REPLIES: u32 = 1;
const SYNC: u32 = 0x2_0000;
const CONTEXT: u32 = 0x2000_0000;

fn connect_alpc() -> u64 {
    let mut units = [0; 60];
    let mut name = wide(&mut units, NAME);
    let (mut port, mut size) = (0_u64, size_of::<Message>() as u64);
    let mut message = Message::new(b"hola, yo");
    let (to, name, place, size) = (
        at(&mut port),
        at(&mut name),
        at(&mut message),
        at(&mut size),
    );
    let status = number!(
        NtAlpcConnectPort,
        to,
        name,
        0,
        0,
        SYNC,
        0,
        place,
        size,
        0,
        0,
        0
    );
    check!(status, 0);
    check!(message.text(), b"adelante");
    port
}

unsafe extern "system" fn alpc_client(_: u64) -> u32 {
    let port = connect_alpc();
    let mut size = size_of::<Message>() as u64;
    let mut question = Message::new(b"uno");
    let mut answer = Message::new(b"");
    let (asked, answered, room) = (at(&mut question), at(&mut answer), at(&mut size));
    let send = |flags, received, room| {
        number!(
            NtAlpcSendWaitReceivePort,
            port,
            flags,
            asked,
            0,
            received,
            room,
            0,
            0
        )
    };
    check!(send(SYNC, answered, room), 0);
    check!(
        (answer.text(), size),
        (&b"uno, bien"[..], HEADER as u64 + 9)
    );
    // Without waiting: the answer comes later.
    check!(send(0, 0, 0), 0);
    size = size_of::<Message>() as u64;
    let status = number!(
        NtAlpcSendWaitReceivePort,
        port,
        0,
        0,
        0,
        answered,
        room,
        0,
        0
    );
    check!((status, answer.text()), (0, &b"uno, bien"[..]));
    check!(answer.kind & 0xFF, REPLY);
    // The server says something without being asked.
    size = size_of::<Message>() as u64;
    let status = number!(
        NtAlpcSendWaitReceivePort,
        port,
        0,
        0,
        0,
        answered,
        room,
        0,
        0
    );
    check!((status, answer.text()), (0, &b"aviso"[..]));
    // And now it leaves without answering.
    let status = send(SYNC, answered, room);
    check!(send(0, 0, 0), DISCONNECTED);
    close(port);
    status
}

pub fn alpc() {
    let mut units = [0; 60];
    let mut name = wide(&mut units, NAME);
    let mut attributes = attributes(&mut name);
    let mut options = [0_u64; 9];
    options[2] = 512;
    let (mut listener, mut port) = (0_u64, 0_u64);
    let (to, place, options) = (at(&mut listener), at(&mut attributes), at(&mut options));
    check!(number!(NtAlpcCreatePort, to, place, options), 0);

    let mut message = Message::new(b"");
    let mut size = 0_u64;
    let (place, room) = (at(&mut message), at(&mut size));
    let mut soon = -200_000_i64;
    let soon = at(&mut soon);
    let mut list = [0_u64; 16];
    let (list_at, mut needed) = (at(&mut list), 0_u64);
    let count = at(&mut needed);
    check!(
        number!(AlpcInitializeMessageAttribute, CONTEXT, list_at, 128, count),
        0
    );
    let receive = |timeout| {
        number!(
            NtAlpcSendWaitReceivePort,
            listener,
            0,
            0,
            0,
            place,
            room,
            list_at,
            timeout
        )
    };
    size = size_of::<Message>() as u64;
    check!(receive(soon), 0x102);

    let thread = run(alpc_client, 0);
    // SAFETY: the handle is that of the port.
    check!(unsafe { WaitForSingleObject(listener, 10_000) }, 0);
    size = 8;
    check!((receive(0), size), (0xC000_0023, HEADER as u64 + 8));
    check!(receive(0), 0);
    check!(message.kind & 0xFF, CONNECTION);
    message.say(b"adelante");
    let to = at(&mut port);
    let status = number!(
        NtAlpcAcceptConnectPort,
        to,
        listener,
        0,
        0,
        0,
        0x99,
        place,
        0,
        1
    );
    check!(status, 0);
    for _ in 0..2 {
        size = size_of::<Message>() as u64;
        check!((receive(0), message.text()), (0, &b"uno"[..]));
        check!(list[0] >> 32, CONTEXT as u64);
        let context = call!(AlpcGetMessageAttribute, list_at, CONTEXT);
        // SAFETY: it is inside of the list.
        check!(unsafe { *(context as *const u64) }, 0x99);
        message.say(b"uno, bien");
        let status = number!(
            NtAlpcSendWaitReceivePort,
            port,
            REPLIES,
            place,
            0,
            0,
            0,
            0,
            0
        );
        check!(status, 0);
    }
    let mut notice = Message::new(b"aviso");
    let notice = at(&mut notice);
    check!(
        number!(
            NtAlpcSendWaitReceivePort,
            port,
            0x1_0000,
            notice,
            0,
            0,
            0,
            0,
            0
        ),
        0
    );
    let mut known = [0_u64; 2];
    check!(
        number!(NtAlpcQueryInformation, port, 0, at(&mut known), 16, 0),
        0
    );
    check!((known[0] >> 32, known[1]), (1, 0x99));
    size = size_of::<Message>() as u64;
    check!(receive(0), 0);
    check!(number!(NtAlpcDisconnectPort, port, 0), 0);
    check!(finish(thread), DISCONNECTED);
    close(port);
    close(listener);
}

/// What is prepared for a message.
pub fn captures() {
    let buffer = call!(CsrAllocateCaptureBuffer, 2, 32);
    check!(buffer != 0, true);
    let (mut bytes, mut pointer, mut text) = (*b"abcde", 0_u64, [0_u64; 2]);
    let (from, to) = (at(&mut bytes), at(&mut pointer));
    call!(CsrCaptureMessageBuffer, buffer, from, 5, to);
    call!(CsrCaptureMessageString, buffer, from, 3, 8, at(&mut text));
    // SAFETY: they are inside of the buffer.
    unsafe {
        check!(&(pointer as *const [u8; 5]).read(), b"abcde");
        check!(text[0] as u32, 0x8_0003);
        check!(&(text[1] as *const [u8; 4]).read(), b"abc\0");
    }
    check!(text[1] - pointer, 8);
    call!(CsrFreeCaptureBuffer, buffer);
    let mut interval = 0_i64;
    let place = at(&mut interval);
    check!(call!(CsrCaptureTimeout, 5, place), place);
    check!(interval, -50_000);
    check!(call!(CsrCaptureTimeout, u32::MAX, place), 0);
}
