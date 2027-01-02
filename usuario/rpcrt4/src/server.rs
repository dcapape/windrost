//! Attending calls: the interfaces that the program offers, where it waits for its clients and what
//! it keeps for each one.

use crate::access::Descriptor;
use crate::calls::I_RpcExceptionFilter;
use crate::error;
use crate::system::{Event, Local, Result, random, spawn};
use crate::transport::{Listener, Stream};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::{Lock, process_heap};
use core::arch::global_asm;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use rpc::Syntax;
use rpc::pdu::{self, Accepted, Bind, LARGEST, Request, Response, Verdict, fault, kind, reason};
use rpc::tower::Protocol;

/// `RPC_MESSAGE`
#[repr(C)]
pub struct Message {
    pub handle: u64,
    pub representation: u32,
    pub buffer: *mut u8,
    pub size: u32,
    pub number: u32,
    pub syntax: u64,
    pub interface: *const Specification,
    pub reserved: u64,
    pub entries: *const u64,
    pub context: u64,
    pub flags: u32,
}

const _: () = assert!(size_of::<Message>() == 0x50);

type Dispatch = unsafe extern "system" fn(*mut Message);

/// `RPC_DISPATCH_TABLE`
#[repr(C)]
pub struct Table {
    count: u32,
    functions: *const Option<Dispatch>,
    reserved: u64,
}

/// `RPC_PROTSEQ_ENDPOINT`: two texts of one byte for each letter.
#[repr(C)]
pub struct Endpoint {
    pub protocol: *const u8,
    pub endpoint: *const u8,
}

/// `RPC_SERVER_INTERFACE`. That of a client only differs in having one thing less.
#[repr(C)]
pub struct Specification {
    pub size: u32,
    pub id: Syntax,
    pub format: Syntax,
    pub table: *const Table,
    pub endpoint_count: u32,
    pub endpoints: *const Endpoint,
    pub entries: *const u64,
    pub interpreter: *const u8,
    pub flags: u32,
}

const _: () = assert!(size_of::<Specification>() == 0x60);

pub type Security = unsafe extern "system" fn(*const Specification, u64) -> i32;

pub mod interface_flag {
    pub const AUTOLISTEN: u32 = 1;
    pub const SECURE_ONLY: u32 = 8;
    pub const NO_AUTHENTICATION: u32 = 0x10;
    pub const LOCAL_ONLY: u32 = 0x20;
}

pub struct Interface {
    pub specification: *const Specification,
    pub id: Syntax,
    /// For which kind of objects it is.
    pub kind: [u8; 16],
    pub entries: *const u64,
    pub flags: u32,
    pub most: u32,
    pub security: Option<Security>,
    descriptor: Option<Descriptor>,
    active: AtomicU32,
}

// SAFETY: the pointers are of tables of the program, which nobody changes.
unsafe impl Send for Interface {}
unsafe impl Sync for Interface {}

/// Something that the server keeps for a client.
pub struct ServerContext {
    pub id: [u8; 16],
    /// Its place does not change: the function of the server has its address.
    pub value: Box<u64>,
    /// What is called if the client leaves without saying anything.
    pub rundown: u64,
}

/// The connections of the same client.
pub struct Group {
    id: u32,
    connections: AtomicUsize,
    pub contexts: Lock<Vec<Arc<ServerContext>>>,
}

pub struct Open {
    pub protocol: Protocol,
    pub endpoint: String,
}

#[derive(Default)]
pub struct State {
    pub interfaces: Vec<Arc<Interface>>,
    pub endpoints: Vec<Open>,
    groups: Vec<Arc<Group>>,
    /// Of which kind each object is.
    pub objects: Vec<([u8; 16], [u8; 16])>,
    is_listening: bool,
    calls: usize,
    /// It is set while the server has to go on.
    ended: Option<Arc<Event>>,
}

pub static STATE: Lock<State> = Lock::new(State {
    interfaces: Vec::new(),
    endpoints: Vec::new(),
    groups: Vec::new(),
    objects: Vec::new(),
    is_listening: false,
    calls: 0,
    ended: None,
});

pub const MARK: u64 = u64::from_le_bytes(*b"mios-srv");

/// What is behind the handle that the functions of a server get.
pub struct Call {
    pub mark: u64,
    pub protocol: Protocol,
    pub stream: Arc<Stream>,
    pub group: Arc<Group>,
    pub interface: Arc<Interface>,
    pub object: [u8; 16],
    pub number: u32,
    /// Whoever is attended, if it is of this computer.
    pub process: Option<u32>,
}

/// The call that each thread is attending.
pub static CURRENT: Local = Local::new();

// Calls a function with the arguments of a list, as if it were from C, and stops its exceptions if
// they are errors. It gives zero, or the code of the exception.
global_asm!(
    ".globl rpc_invoke",
    ".seh_proc rpc_invoke",
    "rpc_invoke:",
    "push rbp",
    ".seh_pushreg rbp",
    "push rbx",
    ".seh_pushreg rbx",
    "sub rsp, 8",
    ".seh_stackalloc 8",
    "mov rbp, rsp",
    ".seh_setframe rbp, 0",
    ".seh_endprologue",
    "mov rbx, r9",
    "mov rax, rcx",
    "lea rcx, [r8 * 8 + 15]",
    "and rcx, -16",
    "mov r10, rsp",
    "sub r10, rcx",
    "mov r11, rsp",
    // The stack grows a page at a time.
    "2:",
    "sub r11, 4096",
    "cmp r11, r10",
    "jbe 3f",
    "test [r11], r11",
    "jmp 2b",
    "3:",
    "mov rsp, r10",
    "4:",
    "dec r8",
    "js 5f",
    "mov r11, [rdx + r8 * 8]",
    "mov [rsp + r8 * 8], r11",
    "jmp 4b",
    "5:",
    "mov rcx, [rsp]",
    "mov rdx, [rsp + 8]",
    "mov r8, [rsp + 16]",
    "mov r9, [rsp + 24]",
    "movq xmm0, rcx",
    "movq xmm1, rdx",
    "movq xmm2, r8",
    "movq xmm3, r9",
    "rpc_invoke_start:",
    "call rax",
    // Inside the range: the address that the call returns to is the one that is looked for.
    "nop",
    "rpc_invoke_end:",
    "mov [rbx], rax",
    "movsd [rbx + 8], xmm0",
    "xor eax, eax",
    "rpc_invoke_out:",
    "lea rsp, [rbp + 8]",
    "pop rbx",
    "pop rbp",
    "ret",
    // The system gets here with the code.
    "rpc_invoke_failed:",
    "test eax, eax",
    "jnz rpc_invoke_out",
    "mov eax, 1726",
    "jmp rpc_invoke_out",
    ".seh_handler {handler}, @except",
    ".seh_handlerdata",
    ".long 1",
    ".long rpc_invoke_start@IMGREL",
    ".long rpc_invoke_end@IMGREL",
    ".long {filter}@IMGREL",
    ".long rpc_invoke_failed@IMGREL",
    ".text",
    ".seh_endproc",
    handler = sym __C_specific_handler,
    filter = sym filter,
);

#[link(name = "ntdll")]
unsafe extern "system" {
    fn __C_specific_handler(record: u64, frame: u64, context: u64, dispatcher: u64) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn HeapFree(heap: u64, flags: u32, block: *mut u8) -> i32;
    fn OpenProcess(access: u32, inherits: i32, id: u32) -> u64;
}

unsafe extern "system" {
    fn rpc_invoke(function: u64, arguments: *const u64, count: usize, result: *mut [u64; 2])
    -> u32;
}

/// `EXCEPTION_POINTERS`, of which only the code is looked at.
unsafe extern "system" fn filter(pointers: *const *const u32, _frame: u64) -> i32 {
    // SAFETY: the system gives it.
    I_RpcExceptionFilter(unsafe { **pointers })
}

/// Calls a function of the program. There are at least four arguments. The error is that of an
/// exception.
pub unsafe fn invoke(function: u64, arguments: &[u64]) -> Result<[u64; 2]> {
    debug_assert!(arguments.len() >= 4);
    let mut result = [0; 2];
    // SAFETY: the caller guarantees that it is a function with those arguments.
    match unsafe { rpc_invoke(function, arguments.as_ptr(), arguments.len(), &mut result) } {
        0 => Ok(result),
        code => Err(code as i32),
    }
}

// --- What the program offers ---

pub fn register(new: Interface) -> Result {
    let mut state = STATE.lock();
    let is_it = |one: &Arc<Interface>| one.id == new.id && one.kind == new.kind;
    if let Some(at) = state.interfaces.iter().position(is_it) {
        // Registering it again changes its functions.
        if state.interfaces[at].specification == new.specification
            && state.interfaces[at].entries != new.entries
        {
            return Err(error::TYPE_ALREADY_REGISTERED);
        }
        state.interfaces[at] = Arc::new(new);
        return Ok(());
    }
    state.interfaces.push(Arc::new(new));
    Ok(())
}

impl Interface {
    /// # Safety
    /// The specification has to last until it is unregistered.
    pub unsafe fn new(
        specification: *const Specification,
        kind: [u8; 16],
        entries: *const u64,
        flags: u32,
        most: u32,
        security: Option<Security>,
    ) -> Self {
        // SAFETY: the caller guarantees it.
        let (id, own) = unsafe { ((*specification).id, (*specification).entries) };
        Self {
            specification,
            id,
            kind,
            entries: if entries.is_null() { own } else { entries },
            flags,
            most,
            security,
            descriptor: None,
            active: AtomicU32::new(0),
        }
    }

    /// Who can use it.
    pub fn with(self, descriptor: Option<Descriptor>) -> Self {
        Self { descriptor, ..self }
    }
}

/// `None` is all of them. `waits` says whether the calls that there are have to end first.
pub fn unregister(wanted: Option<(&Syntax, Option<[u8; 16]>)>, waits: bool) -> Result {
    let mut removed = Vec::new();
    STATE.lock().interfaces.retain(|one| {
        let is_it = wanted
            .is_none_or(|(id, kind)| one.id == *id && kind.is_none_or(|kind| one.kind == kind));
        if is_it {
            removed.push(one.clone());
        }
        !is_it
    });
    if removed.is_empty() && wanted.is_some() {
        return Err(error::UNKNOWN_INTERFACE);
    }
    while waits && removed.iter().any(|one| one.active.load(Acquire) != 0) {
        pause();
    }
    Ok(())
}

fn pause() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn Sleep(ms: u32);
    }
    // SAFETY: it has no requirements.
    unsafe { Sleep(10) };
}

/// Waits for clients in an endpoint, or in one chosen here.
pub fn open(protocol: Protocol, endpoint: Option<&str>, descriptor: Option<Descriptor>) -> Result {
    let descriptor = Arc::new(descriptor);
    let chosen = match (endpoint, protocol) {
        (Some(endpoint), _) => String::from(endpoint),
        (None, Protocol::Tcp) => String::new(),
        (None, _) => {
            // If it is called several times, one is enough.
            let is_own = |one: &Open| one.protocol == protocol && one.endpoint.contains("LRPC-");
            if STATE.lock().endpoints.iter().any(is_own) {
                return Ok(());
            }
            let number = u64::from_le_bytes(random()) >> 4;
            match protocol {
                Protocol::Pipe => alloc::format!(r"\pipe\LRPC-{number:015x}"),
                _ => alloc::format!("LRPC-{number:015x}"),
            }
        }
    };
    let is_known = |one: &Open| one.protocol == protocol && one.endpoint == chosen;
    if STATE.lock().endpoints.iter().any(is_known) {
        return Err(error::DUPLICATE_ENDPOINT);
    }
    let (listener, endpoint) = Listener::open(protocol, &chosen)?;
    STATE.lock().endpoints.push(Open { protocol, endpoint });
    spawn(move || {
        loop {
            match listener.accept() {
                Some(stream) => {
                    let descriptor = descriptor.clone();
                    _ = spawn(move || {
                        // Whoever cannot come in finds the door closed.
                        if descriptor
                            .as_ref()
                            .as_ref()
                            .is_none_or(|one| one.allows(&stream))
                        {
                            attend(protocol, stream);
                        }
                    });
                }
                None => pause(),
            }
        }
    })
}

// --- Listening ---

pub fn listen(does_not_wait: bool) -> Result {
    {
        let mut state = STATE.lock();
        if state.is_listening {
            return Err(error::ALREADY_LISTENING);
        }
        if state.endpoints.is_empty() {
            return Err(error::NO_PROTSEQS_REGISTERED);
        }
        state.is_listening = true;
        let ended = state.ended.get_or_insert_with(|| Arc::new(Event::new()));
        ended.reset();
    }
    match does_not_wait {
        true => Ok(()),
        false => wait(),
    }
}

/// Until it stops, and the calls that there are end.
pub fn wait() -> Result {
    let ended = match &STATE.lock().ended {
        Some(ended) => ended.clone(),
        None => return Err(error::NOT_LISTENING),
    };
    ended.wait();
    Ok(())
}

pub fn stop() -> Result {
    let mut state = STATE.lock();
    if !state.is_listening {
        return Err(error::NOT_LISTENING);
    }
    state.is_listening = false;
    if state.calls == 0
        && let Some(ended) = &state.ended
    {
        ended.set();
    }
    Ok(())
}

pub fn is_listening() -> bool {
    STATE.lock().is_listening
}

/// A call that counts while it lasts.
struct Counted(Arc<Interface>);

impl Counted {
    fn new(interface: &Arc<Interface>) -> Option<Self> {
        let mut state = STATE.lock();
        if !state.is_listening && interface.flags & interface_flag::AUTOLISTEN == 0 {
            return None;
        }
        state.calls += 1;
        interface.active.fetch_add(1, AcqRel);
        Some(Self(interface.clone()))
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, AcqRel);
        let mut state = STATE.lock();
        state.calls -= 1;
        if state.calls == 0
            && !state.is_listening
            && let Some(ended) = &state.ended
        {
            ended.set();
        }
    }
}

// --- Each client ---

impl Group {
    /// The one of a client that already has connections, or a new one.
    fn join(id: u32) -> Option<Arc<Self>> {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let mut state = STATE.lock();
        if id != 0 {
            let found = state.groups.iter().find(|one| one.id == id)?;
            found.connections.fetch_add(1, AcqRel);
            return Some(found.clone());
        }
        // That of another client cannot be guessed.
        let number = u32::from_le_bytes(random()) & 0xFFFF_0000;
        let new = Arc::new(Self {
            id: number | NEXT.fetch_add(1, Relaxed) & 0xFFFF,
            connections: AtomicUsize::new(1),
            contexts: Lock::default(),
        });
        state.groups.push(new.clone());
        Some(new)
    }

    /// With its last connection, the client has gone.
    fn leave(self: Arc<Self>) {
        {
            let mut state = STATE.lock();
            if self.connections.fetch_sub(1, AcqRel) != 1 {
                return;
            }
            state.groups.retain(|one| one.id != self.id);
        }
        for context in core::mem::take(&mut *self.contexts.lock()) {
            if *context.value != 0 && context.rundown != 0 {
                // SAFETY: it is the function that the server has for this.
                _ = unsafe { invoke(context.rundown, &[*context.value, 0, 0, 0]) };
            }
        }
    }
}

/// The interface that attends those calls, for the kind of object that they ask for.
fn find(id: &Syntax, object: &[u8; 16]) -> Option<Arc<Interface>> {
    let state = STATE.lock();
    let kind = state.objects.iter().find(|one| one.0 == *object);
    let kind = kind.map_or([0; 16], |one| one.1);
    let all = || state.interfaces.iter().filter(|one| one.id.attends(id));
    all().find(|one| one.kind == kind).cloned()
}

fn is_offered(id: &Syntax) -> bool {
    *id == crate::management::INTERFACE
        || STATE.lock().interfaces.iter().any(|one| one.id.attends(id))
}

/// Everything that comes through a connection, until it is closed.
fn attend(protocol: Protocol, stream: Stream) {
    let stream = Arc::new(stream);
    let process = stream.client_process();
    let mut group: Option<Arc<Group>> = None;
    let mut interfaces: Vec<(u16, Syntax)> = Vec::new();
    let mut most = pdu::SMALLEST;
    // What there is of a call that comes in pieces.
    let mut pending: Option<(u32, u16, u16, [u8; 16], Vec<u8>)> = None;
    while let Some((header, body)) = stream.receive() {
        let answer = match header.kind {
            kind::BIND | kind::ALTER => {
                let Ok(bind) = Bind::read(&body) else { break };
                // Nobody can prove who they are in this connection.
                if header.security != 0 {
                    const UNKNOWN_SECURITY: u16 = 8;
                    stream.write(&pdu::refuse(header.call, UNKNOWN_SECURITY));
                    break;
                }
                let own = match group.take() {
                    Some(own) => own,
                    None => match Group::join(bind.group) {
                        Some(own) => own,
                        None => {
                            stream.write(&pdu::refuse(header.call, 0));
                            break;
                        }
                    },
                };
                most = bind.most_received.clamp(pdu::SMALLEST, LARGEST);
                let verdicts = bind.contexts.iter().map(|one| {
                    if !is_offered(&one.interface) {
                        return Verdict::Rejected(reason::UNKNOWN_INTERFACE);
                    }
                    if !one.formats.contains(&Syntax::NDR) {
                        return Verdict::Rejected(reason::UNKNOWN_FORMAT);
                    }
                    interfaces.retain(|known| known.0 != one.id);
                    interfaces.push((one.id, one.interface));
                    Verdict::Accepted(Syntax::NDR)
                });
                let accepted = Accepted {
                    most_sent: LARGEST,
                    most_received: LARGEST,
                    group: own.id,
                    address: Vec::new(),
                    verdicts: verdicts.collect(),
                };
                group = Some(own);
                let answer = match header.kind {
                    kind::BIND => kind::BIND_ACK,
                    _ => kind::ALTER_ACK,
                };
                alloc::vec![accepted.write(answer, header.call)]
            }
            kind::REQUEST => {
                let Ok(piece) = Request::read(&header, &body) else {
                    break;
                };
                if header.is_first() {
                    let object = piece.object.unwrap_or_default();
                    let data = Vec::with_capacity(piece.data.len());
                    let new = (header.call, piece.context, piece.operation, object, data);
                    pending = Some(new);
                }
                let Some(known) = pending.as_mut().filter(|one| one.0 == header.call) else {
                    break;
                };
                if known.4.len() + piece.data.len() > i32::MAX as usize {
                    break;
                }
                known.4.extend(piece.data);
                if !header.is_last() {
                    continue;
                }
                let (Some((call, context, operation, object, data)), Some(group)) =
                    (pending.take(), &group)
                else {
                    break;
                };
                let interface = interfaces.iter().find(|one| one.0 == context);
                let result = match interface {
                    Some((_, id)) => {
                        let client = Client {
                            protocol,
                            stream: &stream,
                            group,
                            process,
                        };
                        client.dispatch(id, object, operation, data)
                    }
                    None => Err((fault::UNKNOWN_INTERFACE, false)),
                };
                if header.flags & pdu::flag::MAYBE != 0 {
                    continue;
                }
                match result {
                    Ok(data) => Response::write(&data, context, call, most),
                    Err((status, ran)) => {
                        alloc::vec![pdu::write_fault(status, context, call, ran)]
                    }
                }
            }
            kind::CANCEL | kind::ORPHANED => continue,
            _ => break,
        };
        if answer.iter().any(|one| stream.write(one).is_none()) {
            break;
        }
    }
    drop(stream);
    if let Some(group) = group {
        group.leave();
    }
}

struct Client<'a> {
    protocol: Protocol,
    stream: &'a Arc<Stream>,
    group: &'a Arc<Group>,
    process: Option<u32>,
}

impl Client<'_> {
    /// Whether it can use that interface. Whoever is in this computer is known; nobody else is.
    fn can_use(&self, interface: &Interface, handle: u64) -> bool {
        use interface_flag::*;
        let is_local = self.protocol != Protocol::Tcp;
        if !is_local && interface.flags & (LOCAL_ONLY | SECURE_ONLY) != 0 {
            return false;
        }
        if !is_local && interface.flags & NO_AUTHENTICATION == 0 {
            return false;
        }
        if let Some(descriptor) = &interface.descriptor
            && !descriptor.allows(self.stream)
        {
            return false;
        }
        let Some(security) = interface.security else {
            return true;
        };
        let arguments = [interface.specification as u64, handle, 0, 0];
        // SAFETY: it is the function that the server has for this.
        unsafe { invoke(security as usize as u64, &arguments) }
            .is_ok_and(|[status, _]| status as i32 == 0)
    }

    /// The error says whether the function got to be called.
    fn dispatch(
        &self,
        id: &Syntax,
        object: [u8; 16],
        operation: u16,
        mut data: Vec<u8>,
    ) -> core::result::Result<Vec<u8>, (u32, bool)> {
        if *id == crate::management::INTERFACE {
            return crate::management::attend(operation).map_err(|status| (status, false));
        }
        let interface = find(id, &object).ok_or((fault::UNKNOWN_INTERFACE, false))?;
        let _counted = Counted::new(&interface).ok_or((error::SERVER_UNAVAILABLE as u32, false))?;
        if data.len() > interface.most as usize {
            return Err((error::ACCESS_DENIED as u32, false));
        }
        let mut call = Call {
            mark: MARK,
            protocol: self.protocol,
            stream: self.stream.clone(),
            group: self.group.clone(),
            interface: interface.clone(),
            object,
            number: operation.into(),
            process: self.process,
        };
        let handle = &raw mut call as u64;
        let before = CURRENT.replace(handle);
        let result = if self.can_use(&interface, handle) {
            // SAFETY: the specification lasts while it is registered, or while it has calls.
            unsafe { run(&interface, handle, operation, &mut data) }
        } else {
            Err((error::ACCESS_DENIED as u32, false))
        };
        // What the function may have forgotten.
        crate::identity::revert(handle);
        CURRENT.replace(before);
        call.mark = 0;
        result
    }
}

unsafe fn run(
    interface: &Interface,
    handle: u64,
    operation: u16,
    data: &mut Vec<u8>,
) -> core::result::Result<Vec<u8>, (u32, bool)> {
    const OUT_OF_RANGE: (u32, bool) = (fault::OPERATION_OUT_OF_RANGE, false);
    // SAFETY: the caller guarantees the specification; the message lasts as long as the call.
    unsafe {
        let table = (*interface.specification).table;
        let table = table.as_ref().ok_or(OUT_OF_RANGE)?;
        if u32::from(operation) >= table.count {
            return Err(OUT_OF_RANGE);
        }
        let function = *table.functions.add(operation.into());
        let function = function.ok_or(OUT_OF_RANGE)?;
        // So that its address is not the one of something else.
        data.reserve(1);
        let own = data.as_mut_ptr();
        let mut syntax = Syntax::NDR;
        let mut message = Message {
            handle,
            representation: 0x10,
            buffer: own,
            size: data.len() as u32,
            number: operation.into(),
            syntax: &raw mut syntax as u64,
            interface: interface.specification,
            reserved: 0,
            entries: interface.entries,
            context: 0,
            flags: 0,
        };
        let arguments = [&raw mut message as u64, 0, 0, 0];
        let result = invoke(function as usize as u64, &arguments);
        let is_new = message.buffer != own && !message.buffer.is_null();
        let answer = match (&result, is_new) {
            (Ok(_), true) => {
                core::slice::from_raw_parts(message.buffer, message.size as usize).to_vec()
            }
            _ => Vec::new(),
        };
        if is_new {
            HeapFree(process_heap(), 0, message.buffer);
        }
        result
            .map(|_| answer)
            .map_err(|status| (status as u32, true))
    }
}

/// The process that is being attended, for whoever wants to look at it.
pub fn open_client(call: &Call, access: u32) -> Option<u64> {
    // SAFETY: it has no requirements.
    let process = unsafe { OpenProcess(access, 0, call.process?) };
    (process != 0).then_some(process)
}

/// The call of a handle, or that of this thread if there is none.
pub unsafe fn current<'a>(handle: u64) -> Result<&'a mut Call> {
    let handle = if handle == 0 { CURRENT.get() } else { handle };
    if handle == 0 {
        return Err(error::NO_CALL_ACTIVE);
    }
    // SAFETY: the caller guarantees that it is a handle.
    let call = unsafe { &mut *(handle as *mut Call) };
    match call.mark {
        MARK => Ok(call),
        _ => Err(error::INVALID_BINDING),
    }
}
