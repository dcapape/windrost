//! What messages carry in ALPC besides text. The client connects without waiting, so that one
//! thread is enough for both ends.

use super::*;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn GetProcessId(process: u64) -> u32;
}

const NAME: &str = r"\BaseNamedObjects\nativas.alpc";
const HEADER: usize = 40;
const REQUEST: u16 = 1;
const REPLY: u16 = 2;
const DATAGRAM: u16 = 3;
const PORT_CLOSED: u16 = 5;
const CONNECTION: u16 = 10;
const CONNECTION_REPLY: u16 = 11;
const CANCELED: u16 = 12;
/// The message stays until something is said to it.
const HELD: u16 = 0x2000;

const DISCONNECTED: u32 = 0xC000_0037;
const REFUSED: u32 = 0xC000_0041;
const DENIED: u32 = 0xC000_0022;
const TIMEOUT: u32 = 0x102;
const NOT_FOUND: u32 = 0xC000_0109;
const BAD_LEVEL: u32 = 0xC000_00A5;
const INVALID_HANDLE: u32 = 0xC000_0008;
const NOT_MAPPED: u32 = 0xC000_0019;

const SECURITY: u32 = 0x8000_0000;
const VIEW: u32 = 0x4000_0000;
const CONTEXT: u32 = 0x2000_0000;
const HANDLE: u32 = 0x1000_0000;
const TOKEN: u32 = 0x800_0000;
const ALL: u32 = SECURITY | VIEW | CONTEXT | HANDLE | TOKEN;

const REPLIES: u32 = 1;
const RELEASES: u32 = 0x1_0000;
const SAME_ACCESS: u64 = 0x1_0000;
const IS_LIST: u64 = 0x4_0000;
const REMOVES_OLD: u64 = 0x1_0000;
const LEAVES: u64 = 0x2_0000;
const IS_SECURE: u64 = 0x4_0000;
const EVENT: u64 = 0x10;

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
    bytes: [u8; 64],
}

impl Message {
    fn new(text: &[u8]) -> Self {
        let mut bytes = [0; 64];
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

    fn answer(&self, text: &[u8]) -> Self {
        Self {
            id: self.id,
            view: self.view,
            ..Self::new(text)
        }
    }

    fn text(&self) -> &[u8] {
        &self.bytes[..self.data as usize]
    }
}

/// `ALPC_MESSAGE_ATTRIBUTES`, with room for all.
#[repr(C)]
struct Attributes {
    room: u32,
    valid: u32,
    security: [u64; 3],
    view: [u64; 4],
    context: [u64; 4],
    handle: [u64; 3],
    token: [u64; 3],
}

impl Attributes {
    fn new(valid: u32) -> Self {
        Self {
            room: ALL,
            valid,
            security: [0; 3],
            view: [0; 4],
            context: [0; 4],
            handle: [0; 3],
            token: [0; 3],
        }
    }

    fn of_handle(handle: u64, access: u32) -> Self {
        let flags = if access == 0 { SAME_ACCESS } else { 0 };
        Self {
            handle: [flags, handle, (access as u64) << 32],
            ..Self::new(HANDLE)
        }
    }

    /// The last ones of the context are the number of the message and the one after it.
    fn number(&self) -> u32 {
        (self.context[2] >> 32) as u32
    }
}

/// `ALPC_PORT_ATTRIBUTES`
#[derive(Clone, Copy)]
#[repr(C)]
struct Options {
    flags: u32,
    quality: [u32; 3],
    sizes: [u64; 6],
    types: u32,
    fill: u32,
}

const ALLOWS_IMPERSONATION: u32 = 0x1_0000;
const ALLOWS_HANDLES: u32 = 0x8_0000;
const ALLOWS_SEVERAL: u32 = 0x200_0000;

const NOTHING: Options = Options {
    flags: 0,
    quality: [12, 0, 0],
    sizes: [0; 6],
    types: 0,
    fill: 0,
};
const HANDLES: Options = Options {
    flags: ALLOWS_HANDLES,
    types: 0xFFD,
    ..NOTHING
};

fn listen(options: Options) -> u64 {
    let mut units = [0; 60];
    let mut name = wide(&mut units, NAME);
    let mut attributes = attributes(&mut name);
    let (mut port, mut options) = (0_u64, options);
    let (to, place, options) = (at(&mut port), at(&mut attributes), at(&mut options));
    check!(number!(NtAlpcCreatePort, to, place, options), 0);
    port
}

fn ask_to_connect(options: Options, text: &[u8]) -> u64 {
    let mut units = [0; 60];
    let mut name = wide(&mut units, NAME);
    let (mut port, mut options, mut message) = (0_u64, options, Message::new(text));
    let (to, name, options) = (at(&mut port), at(&mut name), at(&mut options));
    let message = at(&mut message);
    let status = number!(
        NtAlpcConnectPort,
        to,
        name,
        0,
        options,
        0,
        0,
        message,
        0,
        0,
        0,
        0
    );
    check!(status, 0);
    port
}

fn accept(listener: u64, options: Options, request: &mut Message, accepts: u64) -> u64 {
    let (mut port, mut options) = (0_u64, options);
    let (to, options) = (at(&mut port), at(&mut options));
    let request = at(request);
    let status = number!(
        NtAlpcAcceptConnectPort,
        to,
        listener,
        0,
        0,
        options,
        0x77,
        request,
        0,
        accepts
    );
    check!(status, 0);
    port
}

/// The one that listens, the one of the server and that of the client.
fn connected(of_server: Options, of_client: Options) -> [u64; 3] {
    let listener = listen(of_server);
    let client = ask_to_connect(of_client, b"hola");
    let (status, request, _) = receive(listener);
    check!((status, request.kind), (0, CONNECTION | HELD));
    let mut answer = request.answer(b"pasa");
    let server = accept(listener, of_server, &mut answer, 1);
    let (status, answer, _) = receive(client);
    check!(status, 0);
    check!(
        (answer.kind, answer.text()),
        (CONNECTION_REPLY, &b"pasa"[..])
    );
    [listener, server, client]
}

fn send_with(port: u64, flags: u32, message: &mut Message, carried: &mut Attributes) -> u32 {
    let (message, carried) = (at(message), at(carried));
    number!(
        NtAlpcSendWaitReceivePort,
        port,
        flags,
        message,
        carried,
        0,
        0,
        0,
        0
    )
}

fn send(port: u64, flags: u32, message: &mut Message) -> u32 {
    send_with(port, flags, message, &mut Attributes::new(0))
}

/// It does not wait.
fn receive(port: u64) -> (u32, Message, Attributes) {
    let (mut message, mut carried) = (Message::new(b""), Attributes::new(0));
    let (mut size, mut now) = (size_of::<Message>() as u64, 0_i64);
    let (place, size) = (at(&mut message), at(&mut size));
    let (list, now) = (at(&mut carried), at(&mut now));
    let status = number!(
        NtAlpcSendWaitReceivePort,
        port,
        0,
        0,
        0,
        place,
        size,
        list,
        now
    );
    (status, message, carried)
}

fn close(handle: u64) {
    check!(number!(NtClose, handle), 0);
}

fn close_all(ports: [u64; 3]) {
    ports.into_iter().for_each(close);
}

fn event() -> u64 {
    let mut handle = 0_u64;
    let to = at(&mut handle);
    check!(number!(NtCreateEvent, to, 0x1F_0003, 0, 0, 0), 0);
    handle
}

fn is_same(one: u64, other: u64) -> bool {
    number!(NtCompareObjects, one, other) == 0
}

pub fn extras() {
    connection();
    leaving();
    handles();
    views();
    credentials();
    completion();
}

fn connection() {
    let listener = listen(NOTHING);
    let client = ask_to_connect(NOTHING, b"hola");
    // Nobody has answered yet.
    check!(send(client, 0, &mut Message::new(b"pronto")), DISCONNECTED);
    check!(receive(client).0, TIMEOUT);
    let (status, mut request, _) = receive(listener);
    check!((status, request.text()), (0, &b"hola"[..]));
    accept(listener, NOTHING, &mut request, 0);
    check!(receive(client).0, REFUSED);
    close(client);

    // Whoever leaves before the answer takes the request away.
    close(ask_to_connect(NOTHING, b"adios"));
    check!(receive(listener).0, TIMEOUT);
    close(listener);

    let ports = connected(NOTHING, NOTHING);
    let [listener, server, client] = ports;
    check!(send(client, 0, &mut Message::new(b"uno")), 0);
    let (status, question, carried) = receive(listener);
    check!((status, question.kind), (0, REQUEST | HELD));
    check!((carried.valid, carried.context[0]), (CONTEXT | TOKEN, 0x77));
    check!(carried.number(), question.id);
    check!(carried.token[0] != 0 && carried.token[2] != 0, true);
    let status = send(server, REPLIES | RELEASES, &mut question.answer(b"dos"));
    check!(status, 0);
    let (status, answer, _) = receive(client);
    check!(
        (status, answer.kind, answer.text()),
        (0, REPLY, &b"dos"[..])
    );
    // The other way round.
    check!(send(server, 0, &mut Message::new(b"tres")), 0);
    let (status, question, _) = receive(client);
    check!((status, question.kind), (0, REQUEST | HELD));
    let mut answer = question.answer(b"cuatro");
    check!(send(client, REPLIES | RELEASES, &mut answer), 0);
    let (status, answer, _) = receive(listener);
    check!(
        (status, answer.kind, answer.text()),
        (0, REPLY, &b"cuatro"[..])
    );

    let mut known = [0_u32; 2];
    let place = at(&mut known);
    check!(number!(NtAlpcQueryInformation, client, 12, place, 8, 0), 0);
    // SAFETY: it needs nothing.
    let own = unsafe { GetCurrentProcessId() };
    check!(known[1], own);
    let mut user = [0_u8; 68];
    let place = at(&mut user);
    check!(number!(NtAlpcQueryInformation, server, 3, place, 68, 0), 0);
    check!(user[0], 1);
    check!(
        number!(NtAlpcQueryInformation, server, 5, place, 68, 0),
        0xC000_0003
    );

    check!(number!(NtAlpcDisconnectPort, server, 0), 0);
    check!(number!(NtAlpcDisconnectPort, server, 0), DISCONNECTED);
    close_all(ports);
}

/// What had been sent when somebody changes their mind or leaves.
fn leaving() {
    let ports = connected(HANDLES, NOTHING);
    let [listener, _, client] = ports;
    let mut carried = Attributes::new(0);
    check!(
        send_with(client, 0, &mut Message::new(b"no"), &mut carried),
        0
    );
    let context = at(&mut carried.context);
    check!(number!(NtAlpcCancelMessage, client, 0, context), 0);
    let (status, canceled, _) = receive(listener);
    check!((status, canceled.kind, canceled.data), (0, CANCELED, 0));
    check!(number!(NtAlpcCancelMessage, client, 0, context), NOT_FOUND);

    let own = event();
    let mut carried = Attributes::of_handle(own, 0);
    let mut message = Message::new(b"nunca");
    check!(send_with(client, RELEASES, &mut message, &mut carried), 0);
    close(client);
    let (status, canceled, carried) = receive(listener);
    check!((status, canceled.kind, canceled.data), (0, CANCELED, 0));
    check!(carried.valid & HANDLE, 0);
    check!(receive(listener).1.kind, PORT_CLOSED);
    close(own);
    close(ports[0]);
    close(ports[1]);
}

fn handles() {
    const MODIFY: u32 = 2;
    let own = event();
    let mut message = Message::new(b"toma");
    // Nothing is allowed unless it is said.
    let ports = connected(NOTHING, NOTHING);
    let mut carried = Attributes::of_handle(own, 0);
    check!(
        send_with(ports[2], RELEASES, &mut message, &mut carried),
        DENIED
    );
    close_all(ports);

    // One at a time, it is in the attribute.
    let ports = connected(HANDLES, NOTHING);
    let [listener, _, client] = ports;
    check!(send_with(client, RELEASES, &mut message, &mut carried), 0);
    let (status, taken, carried) = receive(listener);
    check!((status, taken.kind), (0, DATAGRAM));
    check!(
        (carried.valid & HANDLE, carried.handle[2] as u32),
        (HANDLE, EVENT as u32)
    );
    check!(is_same(own, carried.handle[1]), true);
    close(carried.handle[1]);
    // With less access, and without giving more than there is.
    let mut carried = Attributes::of_handle(own, MODIFY);
    check!(send_with(client, RELEASES, &mut message, &mut carried), 0);
    let less = receive(listener).2.handle;
    check!(less[2], EVENT | (MODIFY as u64) << 32);
    check!(number!(NtWaitForSingleObject, less[1], 0, 0), DENIED);
    let mut carried = Attributes::of_handle(less[1], 0x1F_0003);
    check!(
        send_with(client, RELEASES, &mut message, &mut carried),
        DENIED
    );
    close(less[1]);
    let mut carried = Attributes::of_handle(0x7770, 0);
    let status = send_with(client, RELEASES, &mut message, &mut carried);
    check!(status, INVALID_HANDLE);
    close_all(ports);

    // Several: they are asked for.
    let several = Options {
        flags: ALLOWS_HANDLES | ALLOWS_SEVERAL,
        ..HANDLES
    };
    let ports = connected(several, NOTHING);
    let [listener, server, client] = ports;
    let other = event();
    let mut list = [[SAME_ACCESS as u32, 0, 0, 0]; 2];
    (list[0][1], list[1][1]) = (own as u32, other as u32);
    let mut carried = Attributes::of_handle(at(&mut list), 0);
    carried.handle = [IS_LIST, carried.handle[1], 2];
    check!(send_with(client, RELEASES, &mut message, &mut carried), 0);
    let (status, taken, carried) = receive(listener);
    check!((status, taken.kind), (0, DATAGRAM | HELD));
    check!(carried.handle[2] as u32, 2);
    let mut taken = taken.answer(b"");
    let claim = |taken: &mut Message, index| {
        let mut claim = [index, 0, 0, 0, 0_u32];
        let (message, place) = (at(taken), at(&mut claim));
        let status = number!(
            NtAlpcQueryInformationMessage,
            server,
            message,
            3,
            place,
            20,
            0
        );
        (status, claim[2] as u64)
    };
    for (index, wanted) in [(0, own), (1, other), (1, other)] {
        let (status, handle) = claim(&mut taken, index);
        check!((status, is_same(handle, wanted)), (0, true));
        close(handle);
    }
    check!(claim(&mut taken, 2).0, 0xC000_000D);
    check!(send(server, RELEASES, &mut taken), 0);
    check!(claim(&mut taken, 0).0 != 0, true);
    close(own);
    close(other);
    close_all(ports);
}

fn new_section(port: u64, flags: u32) -> (u64, u64) {
    let (mut section, mut size) = (0_u64, 0_u64);
    let (to, room) = (at(&mut section), at(&mut size));
    let status = number!(NtAlpcCreatePortSection, port, flags, 0, 0x3_0000, to, room);
    check!(status, 0);
    (section, size)
}

fn new_view(port: u64, section: u64, size: u64) -> (u32, [u64; 4]) {
    let mut view = [0, section, 0, size];
    let place = at(&mut view);
    (number!(NtAlpcCreateSectionView, port, 0, place), view)
}

/// Whether it can be written to, without trying.
fn is_writable(address: u64) -> bool {
    const READ_WRITE: u32 = 4;
    let mut known = [0_u32; 12];
    let place = at(&mut known);
    check!(
        number!(NtQueryVirtualMemory, u64::MAX, address, 0, place, 48, 0),
        0
    );
    known[9] == READ_WRITE
}

fn is_mapped(address: u64) -> bool {
    const FREE: u32 = 0x1_0000;
    let mut known = [0_u32; 12];
    let place = at(&mut known);
    number!(NtQueryVirtualMemory, u64::MAX, address, 0, place, 48, 0) == 0 && known[8] != FREE
}

fn views() {
    let ports = connected(NOTHING, NOTHING);
    let [listener, server, client] = ports;
    let (section, size) = new_section(client, IS_SECURE as u32);
    check!(size, 0x3_0000);
    let (status, mut view) = new_view(client, section, 0x2000);
    check!((status, view[3]), (0, 0x2000));
    let base = view[2];
    // SAFETY: the view has just been made.
    unsafe { (base as *mut u64).write(0x1234) };
    view[0] = LEAVES | IS_SECURE;
    let mut carried = Attributes {
        view,
        ..Attributes::new(VIEW)
    };
    let mut message = Message::new(b"mira");
    check!(send_with(client, 0, &mut message, &mut carried), 0);
    check!(is_mapped(base), false);
    check!(send_with(client, 0, &mut message, &mut carried), NOT_MAPPED);
    // The section can go: what is shown stays.
    check!(number!(NtAlpcDeletePortSection, client, 0, section), 0);
    check!(new_view(client, section, 0x1000).0, INVALID_HANDLE);

    let (status, taken, carried) = receive(listener);
    check!((status, carried.valid & VIEW), (0, VIEW));
    let [flags, _, seen, size] = carried.view;
    check!((flags as u32, size), (IS_SECURE as u32, 0x2000));
    // SAFETY: the kernel has just put it there.
    check!(unsafe { *(seen as *const u64) }, 0x1234);
    check!(is_writable(seen), false);
    let mut carried = Attributes::new(VIEW);
    carried.view[0] = REMOVES_OLD;
    let status = send_with(
        server,
        REPLIES | RELEASES,
        &mut taken.answer(b"ya"),
        &mut carried,
    );
    check!((status, is_mapped(seen)), (0, false));
    let (_, answer, _) = receive(client);
    check!(answer.text(), &b"ya"[..]);

    // Without protection both see the same, and it stays after the answer.
    let (section, _) = new_section(client, 0);
    let (_, view) = new_view(client, section, 0x1000);
    let mut carried = Attributes {
        view,
        ..Attributes::new(VIEW)
    };
    check!(send_with(client, 0, &mut message, &mut carried), 0);
    let (_, taken, carried) = receive(listener);
    let seen = carried.view[2];
    // SAFETY: both are of the same memory.
    unsafe {
        (view[2] as *mut u64).write(7);
        check!(*(seen as *const u64), 7);
        (seen as *mut u64).write(8);
        check!(*(view[2] as *const u64), 8);
    }
    check!(send(listener, REPLIES, &mut taken.answer(b"")), 0);
    check!((is_mapped(seen), receive(client).0), (true, 0));
    check!(number!(NtAlpcDeleteSectionView, listener, 0, seen), 0);
    check!(
        number!(NtAlpcDeleteSectionView, listener, 0, seen),
        NOT_MAPPED
    );
    check!((is_mapped(seen), is_mapped(view[2])), (false, true));

    // One that nobody answers goes with the ports.
    check!(send_with(client, 0, &mut message, &mut carried_of(view)), 0);
    let seen = receive(listener).2.view[2];
    check!(is_mapped(seen), true);
    close_all(ports);
    check!((is_mapped(seen), is_mapped(view[2])), (false, false));
}

fn carried_of(view: [u64; 4]) -> Attributes {
    Attributes {
        view,
        ..Attributes::new(VIEW)
    }
}

fn credentials() {
    const LEVEL: u32 = 2;
    let ask = |port: u64, listener: u64, carried: &mut Attributes| {
        let status = send_with(port, 0, &mut Message::new(b"soy yo"), carried);
        check!(status, 0);
        receive(listener).1
    };
    let impersonate = |port: u64, message: &mut Message| {
        let place = at(message);
        let status = number!(NtAlpcImpersonateClientOfPort, port, place, 0);
        let mut nothing = 0_u64;
        let nothing = at(&mut nothing);
        // `ThreadImpersonationToken`: back to its own.
        check!(
            number!(NtSetInformationThread, u64::MAX - 1, 5, nothing, 8),
            0
        );
        status
    };
    let ports = connected(NOTHING, NOTHING);
    let [listener, server, client] = ports;
    let mut question = ask(client, listener, &mut Attributes::new(0));
    check!(impersonate(server, &mut question), BAD_LEVEL);

    // The process and the thread come from the kernel, not from what the message says.
    let mut process = 0_u64;
    let (to, place) = (at(&mut process), at(&mut question));
    let status = number!(NtAlpcOpenSenderProcess, to, server, place, 0, 0x1000, 0);
    check!(status, 0);
    // SAFETY: it needs nothing.
    let own = unsafe { GetCurrentProcessId() };
    // SAFETY: the handle has just been opened.
    check!(unsafe { GetProcessId(process) }, own);
    close(process);
    let mut thread = 0_u64;
    let to = at(&mut thread);
    check!(
        number!(NtAlpcOpenSenderThread, to, server, place, 0, 0x800, 0),
        0
    );
    close(thread);
    let mut user = [0_u8; 68];
    let user_at = at(&mut user);
    let status = number!(
        NtAlpcQueryInformationMessage,
        server,
        place,
        0,
        user_at,
        68,
        0
    );
    check!((status, user[0]), (0, 1));
    let mut modified = 0_u64;
    let to = at(&mut modified);
    let status = number!(NtAlpcQueryInformationMessage, server, place, 1, to, 8, 0);
    check!((status, modified != 0), (0, true));

    // It can be said in each message, once or with something that can be taken back.
    let mut quality = [12, LEVEL, 0];
    let mut carried = Attributes::new(SECURITY);
    carried.security[1] = at(&mut quality);
    let mut question = ask(client, listener, &mut carried);
    check!(impersonate(server, &mut question), 0);
    let place = at(&mut carried.security);
    check!(number!(NtAlpcCreateSecurityContext, client, 0, place), 0);
    let id = carried.security[2];
    carried.security[1] = 0;
    let mut question = ask(client, listener, &mut carried);
    check!(impersonate(server, &mut question), 0);
    check!(number!(NtAlpcRevokeSecurityContext, client, 0, id), 0);
    check!(impersonate(server, &mut question), DENIED);
    check!(number!(NtAlpcDeleteSecurityContext, client, 0, id), 0);
    let status = send_with(client, 0, &mut Message::new(b""), &mut carried);
    check!(status, INVALID_HANDLE);
    close_all(ports);

    // Or in the port.
    let lets = Options {
        flags: ALLOWS_IMPERSONATION,
        quality: [12, LEVEL, 0],
        ..NOTHING
    };
    let ports = connected(NOTHING, lets);
    let mut question = ask(ports[2], ports[0], &mut Attributes::new(0));
    check!(impersonate(ports[1], &mut question), 0);
    close_all(ports);
}

/// Being told of messages through a completion port, and the lists.
fn completion() {
    let ports = connected(NOTHING, NOTHING);
    let [listener, server, client] = ports;
    let mut queue = 0_u64;
    let to = at(&mut queue);
    check!(number!(NtCreateIoCompletion, to, 0x1F_0003, 0, 1), 0);
    let mut wanted = [0x55, queue];
    let place = at(&mut wanted);
    check!(number!(NtAlpcSetInformation, listener, 2, place, 16), 0);
    let told = || {
        let (mut key, mut context, mut status, mut now) = (0_u64, 0_u64, [0_u64; 2], 0_i64);
        let (key_at, context_at) = (at(&mut key), at(&mut context));
        let (status_at, now) = (at(&mut status), at(&mut now));
        let result = number!(
            NtRemoveIoCompletion,
            queue,
            key_at,
            context_at,
            status_at,
            now
        );
        (result, key)
    };
    check!(told().0, TIMEOUT);
    check!(send(client, 0, &mut Message::new(b"uno")), 0);
    check!(send(client, 0, &mut Message::new(b"dos")), 0);
    check!((told(), told(), told().0), ((0, 0x55), (0, 0x55), TIMEOUT));

    let mut buffer = [0_u64; 64];
    let list = at(&mut buffer);
    let status = number!(AlpcRegisterCompletionList, listener, list, 512, 1, CONTEXT);
    check!(status, 0);
    let mut carried = 0_u64;
    let carried_at = at(&mut carried);
    for text in [b"uno", b"dos"] {
        let taken = call!(AlpcGetMessageFromCompletionList, list, carried_at);
        check!(taken != 0, true);
        // SAFETY: it is a whole message, whose text is shorter than what is looked at.
        let header = unsafe { &*(taken as *const Message) };
        check!(header.text(), &text[..]);
        // SAFETY: the attributes that have been asked for.
        check!(unsafe { *(carried as *const [u32; 2]) }[1], CONTEXT);
        let status = send(server, REPLIES | RELEASES, &mut header.answer(b""));
        check!(status, 0);
        let count = number!(AlpcGetOutstandingCompletionListMessageCount, list);
        check!(count, 1);
        call!(AlpcFreeCompletionListMessage, list, taken);
    }
    check!(call!(AlpcGetMessageFromCompletionList, list, carried_at), 0);
    check!(number!(AlpcUnregisterCompletionList, listener), 0);
    check!(number!(AlpcMaxAllowedMessageLength) >= 0x7FFF, true);
    close_all(ports);
    close(queue);
}
