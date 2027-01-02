//! What the code that MIDL writes calls, on both sides: it only gives its tables and its arguments.

use crate::client::Association;
use crate::server::{self, Group, Message, ServerContext, Specification};
use crate::system::Result;
use crate::{binding, error, objects};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::{Lock, process_heap};
use core::arch::global_asm;
use rpc::Syntax;
use rpc::ndr::{self, Description, Hooks, Procedure, Stub, fc};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn HeapAlloc(heap: u64, flags: u32, size: usize) -> *mut u8;
}

/// `MIDL_SYNTAX_INFO`
#[repr(C)]
struct SyntaxInfo {
    format: Syntax,
    table: u64,
    procedures: *const u8,
    offsets: *const u16,
    types: *const u8,
    user: *const ndr::UserFunctions,
    reserved: [u64; 2],
}

const _: () = assert!(size_of::<SyntaxInfo>() == 0x50);

/// `MIDL_STUBLESS_PROXY_INFO`
#[repr(C)]
pub struct ProxyInfo {
    description: *const Description,
    procedures: *const u8,
    offsets: *const u16,
    format: *const Syntax,
    count: u64,
    formats: *const SyntaxInfo,
}

/// `MIDL_SERVER_INFO`
#[repr(C)]
struct ServerInfo {
    description: *const Description,
    functions: *const u64,
    procedures: *const u8,
    offsets: *const u16,
    thunks: u64,
    format: *const Syntax,
    count: u64,
    formats: *const SyntaxInfo,
}

/// The tables of a procedure in the format that is used here, if there are for several.
unsafe fn choose(
    description: *const Description,
    formats: *const SyntaxInfo,
    count: u64,
    own: (*const u8, *const u16),
    number: u32,
) -> Result<(Description, *const u8)> {
    // SAFETY: the caller guarantees the tables.
    unsafe {
        let mut description = description.read();
        let (mut procedures, mut offsets) = own;
        if !formats.is_null() && count != 0 {
            let all = core::slice::from_raw_parts(formats, count as usize);
            let found = all.iter().find(|one| one.format == Syntax::NDR);
            let found = found.ok_or(error::UNSUPPORTED_SYNTAX)?;
            (procedures, offsets) = (found.procedures, found.offsets);
            description.types = found.types;
            if !found.user.is_null() {
                description.user = found.user;
            }
        }
        if procedures.is_null() || offsets.is_null() {
            return Err(error::CANNOT_SUPPORT);
        }
        let offset = *offsets.add(number as usize);
        Ok((description, procedures.add(offset.into())))
    }
}

/// Before the second version, the tables were others: no program of 64 bits has them.
fn check(description: &Description) -> Result {
    const INTERPRETED: u32 = 0x2_0000;
    match description.version & 0xFFFF_0000 >= INTERPRETED {
        true => Ok(()),
        false => Err(error::CANNOT_SUPPORT),
    }
}

// --- Contexts ---

const CONTEXT_MARK: u64 = u64::from_le_bytes(*b"mios-ctx");

/// What a client has of something that the server keeps for it.
pub struct ClientContext {
    mark: u64,
    wire: [u8; 20],
    pub association: Arc<Association>,
}

pub unsafe fn client_context<'a>(handle: u64) -> Result<&'a ClientContext> {
    if handle == 0 {
        return Err(error::NULL_CONTEXT);
    }
    // SAFETY: the caller guarantees that it is a handle.
    let context = unsafe { &*(handle as *const ClientContext) };
    match context.mark {
        CONTEXT_MARK => Ok(context),
        _ => Err(error::CONTEXT_MISMATCH),
    }
}

unsafe fn forget(place: *mut u64) {
    // SAFETY: the caller guarantees the place.
    unsafe {
        if client_context(*place).is_ok() {
            let mut context = Box::from_raw(*place as *mut ClientContext);
            context.mark = 0;
        }
        *place = 0;
    }
}

/// Forgets what a server keeps for the client, without telling it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcSsDestroyClientContext(context: *mut u64) {
    if !context.is_null() {
        // SAFETY: the caller guarantees it.
        unsafe { forget(context) };
    }
}

struct ClientHooks(Option<Arc<Association>>, u32);

impl Hooks for ClientHooks {
    fn write_interface(&self, object: u64, id: &[u8; 16]) -> Result<Vec<u8>> {
        objects::write(object, id, self.1)
    }

    fn read_interface(&self, data: &[u8], id: &[u8; 16]) -> Result<u64> {
        objects::read(data, id)
    }

    fn release_interface(&self, object: u64) {
        objects::release(object);
    }

    fn client_context(&self, handle: u64) -> Result<[u8; 20]> {
        if handle == 0 {
            return Ok([0; 20]);
        }
        // SAFETY: the program has given it as one.
        unsafe { client_context(handle) }.map(|one| one.wire)
    }

    unsafe fn update_client_context(&self, place: *mut u64, wire: &[u8; 20]) -> Result {
        // SAFETY: the caller guarantees the place.
        unsafe {
            if *wire == [0; 20] {
                forget(place);
                return Ok(());
            }
            if client_context(*place).is_ok_and(|one| one.wire == *wire) {
                return Ok(());
            }
            let association = self.0.clone().ok_or(error::CANNOT_SUPPORT)?;
            *place = Box::into_raw(Box::new(ClientContext {
                mark: CONTEXT_MARK,
                wire: *wire,
                association,
            })) as u64;
        }
        Ok(())
    }

    fn server_context(&self, _: &[u8; 20], _: u64) -> Result<*mut u64> {
        Err(error::CANNOT_SUPPORT)
    }

    fn keep_server_context(&self, _: *mut u64) -> [u8; 20] {
        [0; 20]
    }
}

/// Those of a call that is being attended. The ones it uses last until it ends, although another
/// call closes them meanwhile.
pub struct ServerHooks {
    group: Option<Arc<Group>>,
    used: Lock<Vec<Arc<ServerContext>>>,
    destination: u32,
}

impl ServerHooks {
    pub fn new(group: Option<Arc<Group>>, destination: u32) -> Self {
        Self {
            group,
            used: Lock::default(),
            destination,
        }
    }
}

fn place_of(context: &Arc<ServerContext>) -> *mut u64 {
    (&raw const *context.value).cast_mut()
}

impl Hooks for ServerHooks {
    fn write_interface(&self, object: u64, id: &[u8; 16]) -> Result<Vec<u8>> {
        objects::write(object, id, self.destination)
    }

    fn read_interface(&self, data: &[u8], id: &[u8; 16]) -> Result<u64> {
        objects::read(data, id)
    }

    fn release_interface(&self, object: u64) {
        objects::release(object);
    }

    fn client_context(&self, _: u64) -> Result<[u8; 20]> {
        Err(error::CANNOT_SUPPORT)
    }

    unsafe fn update_client_context(&self, _: *mut u64, _: &[u8; 20]) -> Result {
        Err(error::CANNOT_SUPPORT)
    }

    fn server_context(&self, wire: &[u8; 20], rundown: u64) -> Result<*mut u64> {
        let group = self.group.as_ref().ok_or(error::CANNOT_SUPPORT)?;
        let context = if *wire == [0; 20] {
            let mut id: [u8; 16] = crate::system::random();
            id[0] |= 1;
            Arc::new(ServerContext {
                id,
                value: Box::new(0),
                rundown,
            })
        } else {
            let contexts = group.contexts.lock();
            let found = contexts.iter().find(|one| {
                // That of one kind is not good for another one.
                one.id[..] == wire[4..] && one.rundown == rundown
            });
            found.cloned().ok_or(error::CONTEXT_MISMATCH)?
        };
        let place = place_of(&context);
        self.used.lock().push(context);
        Ok(place)
    }

    fn keep_server_context(&self, place: *mut u64) -> [u8; 20] {
        let used = self.used.lock();
        let (Some(group), Some(context)) =
            (&self.group, used.iter().find(|one| place_of(one) == place))
        else {
            return [0; 20];
        };
        let mut contexts = group.contexts.lock();
        let known = contexts.iter().position(|one| one.id == context.id);
        // SAFETY: the function has already ended, and it is a number.
        if unsafe { place.read() } == 0 {
            // The server has closed it.
            if let Some(at) = known {
                contexts.swap_remove(at);
            }
            return [0; 20];
        }
        if known.is_none() {
            contexts.push(context.clone());
        }
        let mut wire = [0; 20];
        wire[4..].copy_from_slice(&context.id);
        wire
    }
}

// --- The client ---

/// Who to call, as the function says it.
enum Target {
    Binding(u64),
    /// It is released when the call ends.
    Own(u64, Option<(unsafe extern "system" fn(u64, u64), u64)>),
    Context(Arc<Association>),
}

impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: the function is the one that the program has for this.
        unsafe {
            match self {
                Self::Own(handle, Some((release, object))) => release(*object, *handle),
                Self::Own(handle, None) => _ = binding::RpcBindingFree(handle),
                _ => {}
            }
        }
    }
}

type Bind = unsafe extern "system" fn(u64) -> u64;
type Unbind = unsafe extern "system" fn(u64, u64);

/// `GENERIC_BINDING_INFO`
#[repr(C)]
struct Generic {
    object: u64,
    size: u32,
    bind: Bind,
    unbind: Unbind,
}

unsafe fn target(
    description: &Description,
    procedure: &Procedure,
    stack: *const u8,
) -> Result<Target> {
    const BY_POINTER: u8 = 0x80;
    let generic = |bind: Bind, unbind: Unbind, object: u64| {
        // SAFETY: the program has them for this.
        match unsafe { bind(object) } {
            0 => Err(error::INVALID_BINDING),
            handle => Ok(Target::Own(handle, Some((unbind, object)))),
        }
    };
    // SAFETY: the caller guarantees the tables and the arguments.
    unsafe {
        let Some(format) = procedure.handle else {
            let implicit = description.implicit;
            return match procedure.implicit_handle {
                fc::BIND_PRIMITIVE => Ok(Target::Binding(*implicit)),
                fc::BIND_GENERIC => {
                    let info = &*implicit.cast::<Generic>();
                    generic(info.bind, info.unbind, info.object)
                }
                fc::AUTO_HANDLE => {
                    if !implicit.is_null() && *implicit != 0 {
                        return Ok(Target::Binding(*implicit));
                    }
                    let handle = binding::automatic(description.interface.cast())?;
                    if implicit.is_null() {
                        return Ok(Target::Own(handle, None));
                    }
                    *implicit = handle;
                    Ok(Target::Binding(handle))
                }
                _ => Err(error::CANNOT_SUPPORT),
            };
        };
        let (flags, offset): (u8, u16) = (*format.add(1), ndr::number(format, 2));
        let mut value: u64 = ndr::number(stack, offset.into());
        let is_indirect = match *format {
            fc::BIND_PRIMITIVE => flags != 0,
            _ => flags & BY_POINTER != 0,
        };
        if is_indirect {
            if value == 0 {
                return Err(error::NULL_REFERENCE);
            }
            value = *(value as *const u64);
        }
        match *format {
            fc::BIND_PRIMITIVE => Ok(Target::Binding(value)),
            fc::BIND_CONTEXT => Ok(Target::Context(client_context(value)?.association.clone())),
            fc::BIND_GENERIC => {
                let pairs = description.generic.cast::<(Bind, Unbind)>();
                if pairs.is_null() {
                    return Err(error::CANNOT_SUPPORT);
                }
                let (bind, unbind) = *pairs.add((*format.add(4)).into());
                generic(bind, unbind, value)
            }
            _ => Err(error::CANNOT_SUPPORT),
        }
    }
}

/// Everything that a call of a client needs, also if it ends later.
pub struct Prepared {
    description: Description,
    procedure: Procedure,
    stack: *mut u8,
    request: Vec<u8>,
    association: Arc<Association>,
    object: Option<[u8; 16]>,
    interface: Syntax,
    _target: Target,
}

// SAFETY: the tables are of the program, and the arguments have to last until it ends.
unsafe impl Send for Prepared {}

impl Prepared {
    pub unsafe fn new(description: Description, format: *const u8, stack: *mut u8) -> Result<Self> {
        // SAFETY: the caller guarantees the tables and the arguments.
        unsafe {
            check(&description)?;
            let procedure = Procedure::read(format)?;
            let specification = description.interface.cast::<Specification>();
            let interface = specification.as_ref().ok_or(error::UNKNOWN_INTERFACE)?.id;
            let target = target(&description, &procedure, stack)?;
            let (association, object) = match &target {
                Target::Binding(handle) | Target::Own(handle, _) => {
                    binding::association(*handle, specification)?
                }
                Target::Context(association) => (association.clone(), None),
            };
            let hooks = ClientHooks(Some(association.clone()), destination(&association));
            let mut stub = Stub::new(&description, &hooks, stack, procedure.extensions, true);
            stub.message.destination = hooks.1;
            ndr::client_write(&mut stub, &procedure, true)?;
            let request = core::mem::take(&mut stub.data);
            drop(stub);
            Ok(Self {
                description,
                procedure,
                stack,
                request,
                association,
                object,
                interface,
                _target: target,
            })
        }
    }

    pub fn send(&self) -> Result<Vec<u8>> {
        /// `RPC_NCA_FLAGS_MAYBE`: nobody waits for an answer.
        const MAYBE: u32 = 4;
        self.association.call(
            &self.interface,
            self.object,
            self.procedure.number,
            &self.request,
            self.procedure.rpc_flags & MAYBE != 0,
        )
    }

    /// How much what the function returns takes.
    pub fn returned(&self) -> usize {
        // SAFETY: the description is still there.
        unsafe { self.procedure.returned() }
    }

    pub unsafe fn finish(&self, answer: Vec<u8>) -> Result<u64> {
        let association = self.association.clone();
        let hooks = ClientHooks(Some(association), destination(&self.association));
        let mut returned = 0;
        // SAFETY: the caller guarantees that the arguments are still there.
        unsafe {
            let extensions = self.procedure.extensions;
            let mut stub = Stub::new(&self.description, &hooks, self.stack, extensions, true);
            stub.message.destination = hooks.1;
            ndr::client_read(&mut stub, &self.procedure, answer, &mut returned)?;
        }
        Ok(returned)
    }
}

/// `MSHCTX`: another program, or another computer.
fn destination(association: &Association) -> u32 {
    const LOCAL: u32 = 0;
    const ANOTHER_COMPUTER: u32 = 2;
    match crate::transport::is_here(&association.machine) {
        true => LOCAL,
        false => ANOTHER_COMPUTER,
    }
}

/// Where the function wants the error instead of an exception. It gives what it returns, if the
/// error is there.
unsafe fn map(
    description: &Description,
    format: *const u8,
    stack: *mut u8,
    error: i32,
) -> Option<u64> {
    const RETURNED: i16 = -1;
    const NOWHERE: i16 = -2;
    // SAFETY: the caller guarantees the tables and the arguments.
    unsafe {
        let procedure = Procedure::read(format).ok()?;
        if !procedure.has(Procedure::FAULTS) || description.faults.is_null() {
            return None;
        }
        let [communication, fault] = *description.faults.add(procedure.number.into());
        let place = match error::is_of_communication(error) {
            true => communication,
            false => fault,
        };
        match place {
            NOWHERE => None,
            RETURNED => Some(error as u32 as u64),
            offset => {
                let target: *mut i32 = ndr::number(stack, offset as usize);
                if target.is_null() {
                    return None;
                }
                *target = error;
                Some(0)
            }
        }
    }
}

unsafe fn call(description: Description, format: *const u8, stack: *mut u8) -> Result<u64> {
    // SAFETY: the caller guarantees the tables and the arguments.
    unsafe {
        let prepared = Prepared::new(description, format, stack)?;
        let answer = prepared.send()?;
        prepared.finish(answer)
    }
}

/// Where the functions of variable arguments come. What they used is released before the exception.
unsafe extern "system" fn client_call(
    description: *const Description,
    format: *const u8,
    stack: *mut u8,
) -> u64 {
    // SAFETY: the code of MIDL guarantees it.
    unsafe {
        match call(description.read(), format, stack) {
            Ok(returned) => returned,
            Err(error) => match map(&*description, format, stack, error) {
                Some(returned) => returned,
                None => {
                    crate::calls::RpcRaiseException(error);
                    0
                }
            },
        }
    }
}

/// The same with the tables for several formats.
unsafe extern "system" fn client_call_of(
    info: *const ProxyInfo,
    number: u32,
    returned: *mut u64,
    stack: *mut u8,
) -> u64 {
    // SAFETY: the code of MIDL guarantees it.
    unsafe {
        let info = &*info;
        let own = (info.procedures, info.offsets);
        let result = choose(info.description, info.formats, info.count, own, number);
        let value = match result {
            Ok((description, format)) => match call((&raw const description).read(), format, stack)
            {
                Ok(value) => value,
                Err(error) => match map(&description, format, stack, error) {
                    Some(value) => value,
                    None => {
                        crate::calls::RpcRaiseException(error);
                        0
                    }
                },
            },
            Err(error) => {
                crate::calls::RpcRaiseException(error);
                0
            }
        };
        if !returned.is_null() {
            *returned = value;
        }
        value
    }
}

// The functions of variable arguments. Their arguments are left together in the stack, where C
// leaves room for the ones that come in registers, and their address is given.
macro_rules! variable {
    ($name:literal: $own:literal => $target:path) => {
        global_asm!(
            concat!(".globl ", $name),
            concat!(".seh_proc ", $name),
            concat!($name, ":"),
            "mov [rsp + 8], rcx",
            "mov [rsp + 16], rdx",
            "mov [rsp + 24], r8",
            "mov [rsp + 32], r9",
            "sub rsp, 40",
            ".seh_stackalloc 40",
            ".seh_endprologue",
            concat!("lea ", $own),
            "call {target}",
            "nop",
            "add rsp, 40",
            "ret",
            ".seh_endproc",
            ".section .drectve,\"yn\"",
            concat!(".ascii \" -export:", $name, "\""),
            ".text",
            target = sym $target,
        );
    };
}

variable!("NdrClientCall2": "r8, [rsp + 64]" => client_call);
variable!("NdrClientCall3": "r9, [rsp + 72]" => client_call_of);
variable!("NdrAsyncClientCall": "r8, [rsp + 64]" => crate::later::client_call);
variable!("Ndr64AsyncClientCall": "r9, [rsp + 72]" => crate::later::client_call_of);

pub unsafe fn prepare_of(info: *const ProxyInfo, number: u32, stack: *mut u8) -> Result<Prepared> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let info = &*info;
        let own = (info.procedures, info.offsets);
        let (description, format) =
            choose(info.description, info.formats, info.count, own, number)?;
        Prepared::new(description, format, stack)
    }
}

/// How much the arguments of a procedure take.
pub unsafe fn stack_of(info: *const ProxyInfo, number: u32) -> Result<usize> {
    // SAFETY: the caller guarantees it.
    unsafe {
        let info = &*info;
        let own = (info.procedures, info.offsets);
        let (_, format) = choose(info.description, info.formats, info.count, own, number)?;
        Procedure::read(format).map(|one| one.stack)
    }
}

/// How much what the function of a message returns takes, or zero.
pub unsafe fn returned_by(message: &Message) -> usize {
    // SAFETY: the runtime gives the message, and the code of MIDL the tables.
    unsafe {
        let info = (*message.interface).interpreter.cast::<ServerInfo>();
        let Some(info) = info.as_ref() else { return 0 };
        let own = (info.procedures, info.offsets);
        choose(
            info.description,
            info.formats,
            info.count,
            own,
            message.number,
        )
        .and_then(|(_, format)| Procedure::read(format))
        .map_or(0, |procedure| procedure.returned())
    }
}

// --- The server ---

/// How the arguments of a call in the server are given to its function, and what it leaves.
pub type Invoke<'a> = &'a mut dyn FnMut(u64, &mut [u64]) -> Result<[u64; 2]>;

/// Attends a call with the interpreter. The function that `invoke` gets is the one of the program.
pub unsafe fn serve(message: &mut Message, invoke: Invoke) -> Result {
    // SAFETY: the code of MIDL guarantees the tables, and the runtime, the message.
    unsafe {
        let specification = message.interface.as_ref().ok_or(error::UNKNOWN_INTERFACE)?;
        let info = specification.interpreter.cast::<ServerInfo>();
        let info = info.as_ref().ok_or(error::CANNOT_SUPPORT)?;
        let own = (info.procedures, info.offsets);
        let (description, format) = choose(
            info.description,
            info.formats,
            info.count,
            own,
            message.number,
        )?;
        check(&description)?;
        let functions = match message.entries.is_null() {
            true => info.functions,
            false => message.entries,
        };
        let function = *functions.add(message.number as usize);
        let procedure = Procedure::read(format)?;
        let call = server::current(message.handle)?;
        let hooks = ServerHooks::new(Some(call.group.clone()), 0);
        let data = core::slice::from_raw_parts(message.buffer, message.size as usize).to_vec();
        let null = core::ptr::null_mut();
        let mut stub = Stub::new(&description, &hooks, null, procedure.extensions, false);
        // It is the first argument, and it does not travel.
        let handle = procedure.handle.and_then(|format| {
            let offset: u16 = ndr::number(format, 2);
            (*format == fc::BIND_PRIMITIVE).then_some(usize::from(offset) / 8)
        });
        ndr::server(&mut stub, &procedure, data, &mut |arguments| {
            if let Some(at) = handle
                && let Some(slot) = arguments.get_mut(at)
            {
                *slot = message.handle;
            }
            invoke(function, arguments)
        })?;
        give(message, &stub.data)
    }
}

/// What goes back to the client.
unsafe fn give(message: &mut Message, data: &[u8]) -> Result {
    // SAFETY: the block has room for all of it.
    unsafe {
        let block = HeapAlloc(process_heap(), 0, data.len().max(1));
        if block.is_null() {
            return Err(error::OUT_OF_MEMORY);
        }
        block.copy_from_nonoverlapping(data.as_ptr(), data.len());
        (message.buffer, message.size) = (block, data.len() as u32);
    }
    Ok(())
}

unsafe fn serve_or_raise(message: *mut Message) {
    // SAFETY: the runtime gives the message.
    let result = unsafe {
        serve(&mut *message, &mut |function, arguments| {
            server::invoke(function, arguments)
        })
    };
    if let Err(error) = result {
        crate::calls::RpcRaiseException(error);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrServerCall2(message: *mut Message) {
    // SAFETY: the runtime gives the message.
    unsafe { serve_or_raise(message) };
}

/// The one of the interfaces that are in several formats.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrServerCallAll(message: *mut Message) {
    // SAFETY: the runtime gives the message.
    unsafe { serve_or_raise(message) };
}

// --- Without the interpreter ---

/// Room for what a server answers, or for what a client asks.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn I_RpcGetBuffer(message: *mut Message) -> i32 {
    // SAFETY: the caller guarantees the message.
    unsafe {
        let block = HeapAlloc(process_heap(), 0, (*message).size.max(1) as usize);
        if block.is_null() {
            return error::OUT_OF_MEMORY;
        }
        (*message).buffer = block;
    }
    error::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn I_RpcSendReceive(message: *mut Message) -> i32 {
    // SAFETY: the caller guarantees the message.
    let result = unsafe {
        let message = &mut *message;
        send(message).and_then(|answer| {
            I_RpcFreeBuffer(message);
            give(message, &answer)
        })
    };
    result.err().unwrap_or(error::OK)
}

unsafe fn send(message: &Message) -> Result<Vec<u8>> {
    // SAFETY: the caller guarantees the message.
    unsafe {
        let specification = message.interface.as_ref().ok_or(error::UNKNOWN_INTERFACE)?;
        let (association, object) = binding::association(message.handle, specification)?;
        let data = core::slice::from_raw_parts(message.buffer, message.size as usize);
        association.call(
            &specification.id,
            object,
            message.number as u16,
            data,
            false,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn I_RpcFreeBuffer(message: *mut Message) -> i32 {
    // SAFETY: the caller guarantees that it is from `I_RpcGetBuffer` or from `I_RpcSendReceive`.
    unsafe {
        crate::I_RpcFree((*message).buffer);
        (*message).buffer = core::ptr::null_mut();
    }
    error::OK
}
