//! The objects that carry the calls to a COM object from one program to another: in the one that calls,
//! a proxy, whose functions send their arguments through a channel; in the other, a stub, which calls
//! the real object. The DLL that MIDL makes for some interfaces has their tables, and
//! `NdrDllGetClassObject` gives its factory. The channel is of `combase.dll`.

use crate::calls::RpcRaiseException;
use crate::error;
use crate::interpret::{self, ProxyInfo, ServerHooks};
use crate::server::{self, Message};
use crate::system::Result;
use crate::uuid::Uuid;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::arch::global_asm;
use core::sync::atomic::{AtomicU32, Ordering::*};
use rpc::ndr::{self, Procedure, Stub};

const S_OK: i32 = 0;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const E_UNEXPECTED: i32 = 0x8000_FFFF_u32 as i32;
const CLASS_NOT_AVAILABLE: i32 = 0x8004_0111_u32 as i32;
const DISCONNECTED: i32 = 0x8001_0108_u32 as i32;

const UNKNOWN: Uuid = ole(0);
/// `IRpcProxyBuffer`, `IRpcStubBuffer` and `IPSFactoryBuffer`.
const PROXY_BUFFER: Uuid = Uuid::new(
    0xD5F5_6A34,
    0x593B,
    0x101A,
    *b"\xB5\x69\x08\x00\x2B\x2D\xBF\x7A",
);
const STUB_BUFFER: Uuid = Uuid::new(
    0xD5F5_6AFC,
    0x593B,
    0x101A,
    *b"\xB5\x69\x08\x00\x2B\x2D\xBF\x7A",
);
const PS_FACTORY: Uuid = Uuid::new(
    0xD5F5_69D0,
    0x593B,
    0x101A,
    *b"\xB5\x69\x08\x00\x2B\x2D\xBF\x7A",
);

const fn ole(number: u32) -> Uuid {
    Uuid::new(number, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46])
}

/// An error of a call, as COM says it.
pub fn result_of(error: i32) -> i32 {
    match error {
        0x1..=0xFFFF => (0x8007_0000 | error as u32) as i32,
        error => error,
    }
}

type Query = unsafe extern "system" fn(u64, *const Uuid, *mut u64) -> i32;
type Count = unsafe extern "system" fn(u64) -> u32;

/// A function of an object.
unsafe fn method<T: Copy>(object: u64, at: usize) -> T {
    // SAFETY: the caller guarantees that the object has that function, with that form.
    unsafe { (*(object as *const *const u64)).add(at).cast::<T>().read() }
}

unsafe fn add_reference(object: u64) {
    if object != 0 {
        // SAFETY: the caller guarantees the object.
        unsafe { method::<Count>(object, 1)(object) };
    }
}

unsafe fn release(object: u64) {
    if object != 0 {
        // SAFETY: the caller guarantees the object.
        unsafe { method::<Count>(object, 2)(object) };
    }
}

// --- The tables of MIDL ---

/// `ProxyFileInfo`
#[repr(C)]
pub struct File {
    /// Each one points to the functions of the proxy, which have a header before them.
    proxies: *const *const ProxyTable,
    stubs: *const *const StubTable,
    names: *const *const u8,
    /// Of the interfaces that derive from one that another DLL knows, which one that is.
    delegated: *const *const Uuid,
    look: u64,
    count: u16,
    version: u16,
}

/// `CInterfaceProxyVtbl`, in its second version, which is that of any MIDL of 64 bits.
#[repr(C)]
struct ProxyTable {
    info: *const ProxyInfo,
    id: *const Uuid,
    functions: [u64; 3],
}

/// `CInterfaceStubVtbl`
#[repr(C)]
struct StubTable {
    id: *const Uuid,
    info: *const interpret::ServerInfo,
    count: u32,
    dispatch: *const u64,
    functions: [u64; 10],
}

const STUB_HEADER: usize = 0x20;
const _: () = assert!(core::mem::offset_of!(StubTable, functions) == STUB_HEADER);

/// Where an interface is among those of the DLL.
unsafe fn find(files: *const *const File, id: &Uuid) -> Option<(&'static File, usize)> {
    // SAFETY: the lists end in a null.
    unsafe {
        for at in 0.. {
            let file = (*files.add(at)).as_ref()?;
            for place in 0..usize::from(file.count) {
                let stub = *file.stubs.add(place);
                if !stub.is_null() && *(*stub).id == *id {
                    return Some((file, place));
                }
            }
        }
    }
    None
}

// --- The factory ---

/// `CStdPSFactoryBuffer`, which the DLL has as a variable: nobody releases it.
#[repr(C)]
pub struct Factory {
    table: *const [u64; 5],
    references: u32,
    files: *const *const File,
}

static FACTORY_TABLE: Pointers<5> = Pointers([
    factory_query as *const (),
    always as *const (),
    always as *const (),
    create_proxy as *const (),
    create_stub as *const (),
]);

/// Functions, which do not change.
#[repr(C)]
struct Pointers<const N: usize>([*const (); N]);

// SAFETY: they are only addresses of code.
unsafe impl<const N: usize> Sync for Pointers<N> {}

extern "system" fn always(_: u64) -> u32 {
    1
}

unsafe extern "system" fn factory_query(this: u64, id: *const Uuid, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let is_it = [UNKNOWN, PS_FACTORY].contains(&*id);
        *target = if is_it { this } else { 0 };
        if is_it { S_OK } else { E_NOINTERFACE }
    }
}

/// The factory that carries the interfaces of a DLL. If what is asked for is another class, the DLL
/// goes on looking.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrDllGetClassObject(
    class: *const Uuid,
    id: *const Uuid,
    target: *mut u64,
    files: *const *const File,
    own: *const Uuid,
    factory: *mut Factory,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        if (*factory).files.is_null() {
            (*factory).table = (&raw const FACTORY_TABLE).cast();
            (*factory).references = 1;
            (*factory).files = files;
        }
        // Without a class of its own, it is the one of its first interface; and any of them is good.
        let is_own = (!own.is_null() && *own == *class) || find(files, &*class).is_some();
        if !is_own {
            return CLASS_NOT_AVAILABLE;
        }
        factory_query(factory as u64, id, target)
    }
}

/// A factory of another DLL, for an interface that this one only derives from.
unsafe fn other_factory(id: &Uuid) -> core::result::Result<u64, i32> {
    const IN_PROCESS: u32 = 1;
    let (mut class, mut factory) = (UNKNOWN, 0);
    // SAFETY: the pointers are valid.
    unsafe {
        let mut status = CoGetPSClsid(id, &mut class);
        if status >= 0 {
            status = CoGetClassObject(&class, IN_PROCESS, 0, &PS_FACTORY, &mut factory);
        }
        if status < 0 { Err(status) } else { Ok(factory) }
    }
}

#[link(name = "combase")]
unsafe extern "system" {
    fn CoGetPSClsid(id: *const Uuid, class: *mut Uuid) -> i32;
    fn CoGetClassObject(
        class: *const Uuid,
        context: u32,
        server: u64,
        id: *const Uuid,
        target: *mut u64,
    ) -> i32;
}

// --- The proxy ---

/// Its first two fields are those of `CStdProxyBuffer`.
#[repr(C)]
struct Proxy {
    table: *const Pointers<5>,
    /// The interface that the program has is the address of this field.
    functions: *const u64,
    references: AtomicU32,
    /// Who it is part of, with all the interfaces of that object. It has no reference.
    outer: u64,
    channel: u64,
    /// The proxy of the interface from which this one derives, if it is of another DLL, and its interface.
    base: [u64; 2],
    id: Uuid,
    info: *const ProxyInfo,
    /// The functions, as the program calls them.
    own: Vec<u64>,
}

const FUNCTIONS: usize = 8;
const BASE_INTERFACE: usize = 0x30;
const _: () = assert!(core::mem::offset_of!(Proxy, functions) == FUNCTIONS);
const _: () = assert!(core::mem::offset_of!(Proxy, base) + 8 == BASE_INTERFACE);

static PROXY_TABLE: Pointers<5> = Pointers([
    proxy_query as *const (),
    proxy_add as *const (),
    proxy_release as *const (),
    proxy_connect as *const (),
    proxy_disconnect as *const (),
]);

/// How many functions an interface can have here.
const MOST: usize = 1024;

unsafe extern "C" {
    /// Code of `SIZE` bytes for each function: those that are sent, and those of the base.
    static rpc_proxy_calls: u8;
    static rpc_proxy_forwards: u8;
}

const SIZE: usize = 16;

// Each one of the first table leaves its number in r10, and goes to the common part with the
// arguments of the registers in their places in the stack. Those of the second one change the
// object for the one of the base, and go on in its function with the same number.
global_asm!(
    ".globl rpc_proxy_calls",
    ".globl rpc_proxy_forwards",
    ".p2align 4",
    "rpc_proxy_calls:",
    ".set n, 0",
    ".rept {most}",
    ".p2align 4",
    "mov r10d, n",
    "jmp rpc_proxy_common",
    ".set n, n + 1",
    ".endr",
    ".p2align 4",
    "rpc_proxy_forwards:",
    ".set n, 0",
    ".rept {most}",
    ".p2align 4",
    "mov rcx, [rcx + {base} - {functions}]",
    "mov rax, [rcx]",
    ".byte 0xFF, 0xA0",
    ".long n * 8",
    ".set n, n + 1",
    ".endr",
    ".seh_proc rpc_proxy_common",
    "rpc_proxy_common:",
    "mov [rsp + 8], rcx",
    "mov [rsp + 16], rdx",
    "mov [rsp + 24], r8",
    "mov [rsp + 32], r9",
    "sub rsp, 40",
    ".seh_stackalloc 40",
    ".seh_endprologue",
    "lea rcx, [rsp + 48]",
    "mov edx, r10d",
    "call {call}",
    "nop",
    "add rsp, 40",
    "ret",
    ".seh_endproc",
    most = const MOST,
    base = const BASE_INTERFACE,
    functions = const FUNCTIONS,
    call = sym proxy_call,
);

unsafe extern "system" fn create_proxy(
    this: u64,
    outer: u64,
    id: *const Uuid,
    target: *mut u64,
    interface: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it, and the tables are those of MIDL.
    unsafe {
        (*target, *interface) = (0, 0);
        let factory = &*(this as *const Factory);
        let Some((file, at)) = find(factory.files, &*id) else {
            return E_NOINTERFACE;
        };
        let (table, stub) = (*file.proxies.add(at), *file.stubs.add(at));
        let count = (*stub).count as usize;
        if count > MOST {
            return E_UNEXPECTED;
        }
        let mut base = [0; 2];
        if let Some(wanted) = file
            .delegated
            .as_ref()
            .and_then(|_| (*file.delegated.add(at)).as_ref())
        {
            let status = create_base(wanted, outer, &mut base);
            if status < 0 {
                return status;
            }
        }
        let given = (&raw const (*table).functions).cast::<u64>();
        let (calls, forwards) = (
            &raw const rpc_proxy_calls as u64,
            &raw const rpc_proxy_forwards as u64,
        );
        let own = (0..count).map(|number| match *given.add(number) {
            // The first ones are always those of the object.
            _ if number == 0 => IUnknown_QueryInterface_Proxy as *const () as u64,
            _ if number == 1 => IUnknown_AddRef_Proxy as *const () as u64,
            _ if number == 2 => IUnknown_Release_Proxy as *const () as u64,
            0 => forwards + (number * SIZE) as u64,
            u64::MAX => calls + (number * SIZE) as u64,
            function => function,
        });
        let own: Vec<u64> = own.collect();
        let proxy = Box::new(Proxy {
            table: &PROXY_TABLE,
            functions: own.as_ptr(),
            references: AtomicU32::new(1),
            outer,
            channel: 0,
            base,
            id: *id,
            info: (*table).info,
            own,
        });
        let proxy = Box::into_raw(proxy) as u64;
        // The one of the interface counts in whoever it is part of.
        *interface = proxy + FUNCTIONS as u64;
        add_reference(if outer != 0 { outer } else { proxy });
        *target = proxy;
    }
    S_OK
}

unsafe fn create_base(id: &Uuid, outer: u64, base: &mut [u64; 2]) -> i32 {
    type Create = unsafe extern "system" fn(u64, u64, *const Uuid, *mut u64, *mut u64) -> i32;
    // SAFETY: the caller guarantees it.
    unsafe {
        let factory = match other_factory(id) {
            Ok(factory) => factory,
            Err(status) => return status,
        };
        let [proxy, interface] = base;
        let status = method::<Create>(factory, 3)(factory, outer, id, proxy, interface);
        release(factory);
        if status >= 0 {
            // It would keep alive whoever it is part of.
            release(*interface);
        }
        status
    }
}

unsafe fn proxy_at<'a>(this: u64) -> &'a mut Proxy {
    // SAFETY: the caller guarantees it.
    unsafe { &mut *(this as *mut Proxy) }
}

unsafe extern "system" fn proxy_query(this: u64, id: *const Uuid, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let wanted = &*id;
        *target = 0;
        if [UNKNOWN, PROXY_BUFFER].contains(wanted) {
            *target = this;
            proxy_add(this);
            return S_OK;
        }
        if *wanted == proxy_at(this).id {
            *target = this + FUNCTIONS as u64;
            add_reference(*target);
            return S_OK;
        }
        E_NOINTERFACE
    }
}

unsafe extern "system" fn proxy_add(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { proxy_at(this) }.references.fetch_add(1, Relaxed) + 1
}

unsafe extern "system" fn proxy_release(this: u64) -> u32 {
    // SAFETY: the caller guarantees it, and with the last reference it is nobody's.
    unsafe {
        let left = proxy_at(this).references.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            proxy_disconnect(this);
            release(proxy_at(this).base[0]);
            drop(Box::from_raw(this as *mut Proxy));
        }
        left
    }
}

unsafe extern "system" fn proxy_connect(this: u64, channel: u64) -> i32 {
    type Connect = unsafe extern "system" fn(u64, u64) -> i32;
    // SAFETY: the caller guarantees it.
    unsafe {
        let proxy = proxy_at(this);
        add_reference(channel);
        release(core::mem::replace(&mut proxy.channel, channel));
        match proxy.base[0] {
            0 => S_OK,
            base => method::<Connect>(base, 3)(base, channel),
        }
    }
}

unsafe extern "system" fn proxy_disconnect(this: u64) {
    // SAFETY: the caller guarantees it.
    unsafe {
        let proxy = proxy_at(this);
        release(core::mem::take(&mut proxy.channel));
        if proxy.base[0] != 0 {
            method::<unsafe extern "system" fn(u64)>(proxy.base[0], 4)(proxy.base[0]);
        }
    }
}

/// Who counts for an interface of a proxy.
unsafe fn whole(interface: u64) -> u64 {
    let proxy = interface - FUNCTIONS as u64;
    // SAFETY: the caller guarantees that it is one.
    match unsafe { proxy_at(proxy) }.outer {
        0 => proxy,
        outer => outer,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IUnknown_QueryInterface_Proxy(
    this: u64,
    id: *const Uuid,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let whole = whole(this);
        method::<Query>(whole, 0)(whole, id, target)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IUnknown_AddRef_Proxy(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let whole = whole(this);
        method::<Count>(whole, 1)(whole)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IUnknown_Release_Proxy(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let whole = whole(this);
        method::<Count>(whole, 2)(whole)
    }
}

/// What the functions of a proxy do: the first argument is the interface.
unsafe extern "system" fn proxy_call(stack: *mut u8, number: u32) -> u64 {
    // SAFETY: the code above gives the arguments of the function.
    unsafe {
        let proxy = proxy_at(stack.cast::<u64>().read() - FUNCTIONS as u64);
        match send(proxy, number, stack) {
            Ok(returned) => returned,
            // All the functions of these interfaces give a result.
            Err(error) => result_of(error) as u32 as u64,
        }
    }
}

/// `RPC_MESSAGE` and `RPCOLEMESSAGE` are the same.
type GetBuffer = unsafe extern "system" fn(u64, *mut Message, *const Uuid) -> i32;
type SendReceive = unsafe extern "system" fn(u64, *mut Message, *mut u32) -> i32;
type FreeBuffer = unsafe extern "system" fn(u64, *mut Message) -> i32;
type GetContext = unsafe extern "system" fn(u64, *mut u32, *mut u64) -> i32;

/// The functions of `IRpcChannelBuffer`.
mod channel {
    pub const GET_BUFFER: usize = 3;
    pub const SEND_RECEIVE: usize = 4;
    pub const FREE_BUFFER: usize = 5;
    pub const GET_CONTEXT: usize = 6;
}

/// `MSHCTX` of the other side.
unsafe fn destination(channel: u64) -> u32 {
    let (mut context, mut more) = (0, 0);
    // SAFETY: the caller guarantees the channel.
    unsafe {
        method::<GetContext>(channel, channel::GET_CONTEXT)(channel, &mut context, &mut more)
    };
    context
}

unsafe fn send(proxy: &Proxy, number: u32, stack: *mut u8) -> Result<u64> {
    // SAFETY: the caller guarantees the arguments, and the tables are those of MIDL.
    unsafe {
        let (description, format) = interpret::tables_of(proxy.info, number)?;
        let procedure = Procedure::read(format)?;
        let channel = proxy.channel;
        if channel == 0 {
            return Err(DISCONNECTED);
        }
        // Somebody may release the proxy while it calls.
        add_reference(channel);
        let _kept = Kept(channel);
        let hooks = ServerHooks::new(None, destination(channel));
        let mut stub = Stub::new(&description, &hooks, stack, procedure.extensions, true);
        stub.message.destination = destination(channel);
        stub.message.channel = channel;
        ndr::client_write(&mut stub, &procedure, false)?;
        let request = core::mem::take(&mut stub.data);
        let mut message = Message::empty(number, request.len() as u32);
        let status =
            method::<GetBuffer>(channel, channel::GET_BUFFER)(channel, &mut message, &proxy.id);
        if status < 0 {
            return Err(status);
        }
        message
            .buffer
            .copy_from_nonoverlapping(request.as_ptr(), request.len());
        let mut fault = 0;
        let status = method::<SendReceive>(channel, channel::SEND_RECEIVE)(
            channel,
            &mut message,
            &mut fault,
        );
        if status != S_OK {
            return Err(if status < 0 {
                status
            } else {
                result_of(fault as i32)
            });
        }
        let answer = core::slice::from_raw_parts(message.buffer, message.size as usize).to_vec();
        method::<FreeBuffer>(channel, channel::FREE_BUFFER)(channel, &mut message);
        let mut returned = 0;
        ndr::client_read(&mut stub, &procedure, answer, &mut returned)?;
        Ok(returned)
    }
}

/// A reference that is released when it is no longer needed.
struct Kept(u64);

impl Drop for Kept {
    fn drop(&mut self) {
        // SAFETY: the reference is its own.
        unsafe { release(self.0) };
    }
}

// --- The stub ---

/// Its first fields are those of `CStdStubBuffer`.
#[repr(C)]
struct StubBuffer {
    functions: *const u64,
    references: AtomicU32,
    /// The real object.
    object: u64,
    table: *const StubTable,
    own: [u64; 10],
}

unsafe extern "system" fn create_stub(
    this: u64,
    id: *const Uuid,
    object: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it, and the tables are those of MIDL.
    unsafe {
        *target = 0;
        let factory = &*(this as *const Factory);
        let Some((file, at)) = find(factory.files, &*id) else {
            return E_NOINTERFACE;
        };
        let table = *file.stubs.add(at);
        let usual: [u64; 10] = [
            CStdStubBuffer_QueryInterface as *const () as u64,
            CStdStubBuffer_AddRef as *const () as u64,
            NdrCStdStubBuffer_Release as *const () as u64,
            CStdStubBuffer_Connect as *const () as u64,
            CStdStubBuffer_Disconnect as *const () as u64,
            CStdStubBuffer_Invoke as *const () as u64,
            CStdStubBuffer_IsIIDSupported as *const () as u64,
            CStdStubBuffer_CountRefs as *const () as u64,
            CStdStubBuffer_DebugServerQueryInterface as *const () as u64,
            CStdStubBuffer_DebugServerRelease as *const () as u64,
        ];
        let mut stub = Box::new(StubBuffer {
            functions: core::ptr::null(),
            references: AtomicU32::new(1),
            object: 0,
            table,
            own: usual,
        });
        stub.functions = stub.own.as_ptr();
        let stub = Box::into_raw(stub) as u64;
        let status = match object {
            0 => S_OK,
            object => CStdStubBuffer_Connect(stub, object),
        };
        if status < 0 {
            NdrCStdStubBuffer_Release(stub);
            return status;
        }
        *target = stub;
    }
    S_OK
}

unsafe fn stub_at<'a>(this: u64) -> &'a mut StubBuffer {
    // SAFETY: the caller guarantees it.
    unsafe { &mut *(this as *mut StubBuffer) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CStdStubBuffer_QueryInterface(
    this: u64,
    id: *const Uuid,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        if ![UNKNOWN, STUB_BUFFER].contains(&*id) {
            return E_NOINTERFACE;
        }
        *target = this;
        CStdStubBuffer_AddRef(this);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CStdStubBuffer_AddRef(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { stub_at(this) }.references.fetch_add(1, Relaxed) + 1
}

/// The DLLs give their factory here, which is never released.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrCStdStubBuffer_Release(this: u64) -> u32 {
    // SAFETY: the caller guarantees it, and with the last reference it is nobody's.
    unsafe {
        let left = stub_at(this).references.fetch_sub(1, AcqRel) - 1;
        if left == 0 {
            CStdStubBuffer_Disconnect(this);
            drop(Box::from_raw(this as *mut StubBuffer));
        }
        left
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrCStdStubBuffer2_Release(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe { NdrCStdStubBuffer_Release(this) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CStdStubBuffer_Connect(this: u64, object: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if object == 0 {
            return E_INVALIDARG;
        }
        let stub = stub_at(this);
        let mut own = 0;
        let status = method::<Query>(object, 0)(object, (*stub.table).id, &mut own);
        if status >= 0 {
            release(core::mem::replace(&mut stub.object, own));
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CStdStubBuffer_Disconnect(this: u64) {
    // SAFETY: the caller guarantees it.
    unsafe { release(core::mem::take(&mut stub_at(this).object)) };
}

/// The errors, as COM says them: the exceptions of the object also stay here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CStdStubBuffer_Invoke(
    this: u64,
    message: *mut Message,
    channel: u64,
) -> i32 {
    // SAFETY: the caller guarantees it, and the tables are those of MIDL.
    unsafe {
        let stub = stub_at(this);
        let (table, number) = (&*stub.table, (*message).number & 0x7FFF);
        if stub.object == 0 {
            return DISCONNECTED;
        }
        if !(3..table.count).contains(&number) {
            return E_UNEXPECTED;
        }
        let own = match table.dispatch.is_null() {
            true => 0,
            false => *table.dispatch.add(number as usize),
        };
        let mut phase = 0u32;
        let result = match own {
            0 => serve(stub, channel, &mut *message, number),
            function => {
                let phase = &raw mut phase as u64;
                server::invoke(function, &[this, channel, message as u64, phase]).map(|_| ())
            }
        };
        result.err().map_or(S_OK, result_of)
    }
}

/// Calls the object with the arguments of a message, and leaves there what it gives.
unsafe fn serve(stub: &StubBuffer, channel: u64, message: &mut Message, number: u32) -> Result {
    // SAFETY: the caller guarantees all of it.
    unsafe {
        let info = (*stub.table).info;
        let (description, format) = interpret::tables_of(info.cast(), number)?;
        let procedure = Procedure::read(format)?;
        let data = core::slice::from_raw_parts(message.buffer, message.size as usize).to_vec();
        let hooks = ServerHooks::new(None, destination(channel));
        let null = core::ptr::null_mut();
        let mut all = Stub::new(&description, &hooks, null, procedure.extensions, false);
        all.message.destination = destination(channel);
        all.message.channel = channel;
        add_reference(stub.object);
        let object = Kept(stub.object);
        let function = method::<u64>(object.0, number as usize);
        ndr::server(&mut all, &procedure, data, &mut |arguments| {
            arguments[0] = object.0;
            server::invoke(function, arguments)
        })?;
        message.size = all.data.len() as u32;
        let status =
            method::<GetBuffer>(channel, channel::GET_BUFFER)(channel, message, (*stub.table).id);
        if status < 0 {
            return Err(status);
        }
        message
            .buffer
            .copy_from_nonoverlapping(all.data.as_ptr(), all.data.len());
    }
    Ok(())
}

/// What the tables of the stubs have for the functions that the interpreter attends.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrStubCall2(
    this: u64,
    channel: u64,
    message: *mut Message,
    _phase: *mut u32,
) -> i32 {
    // SAFETY: the code of MIDL guarantees it.
    let result = unsafe {
        let number = (*message).number & 0x7FFF;
        serve(stub_at(this), channel, &mut *message, number)
    };
    if let Err(error) = result {
        RpcRaiseException(error);
    }
    S_OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NdrStubCall3(
    this: u64,
    channel: u64,
    message: *mut Message,
    phase: *mut u32,
) -> i32 {
    // SAFETY: the code of MIDL guarantees it.
    unsafe { NdrStubCall2(this, channel, message, phase) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CStdStubBuffer_IsIIDSupported(this: u64, id: *const Uuid) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe {
        match *(*stub_at(this).table).id == *id {
            true => {
                CStdStubBuffer_AddRef(this);
                this
            }
            false => 0,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CStdStubBuffer_CountRefs(this: u64) -> u32 {
    // SAFETY: the caller guarantees it.
    (unsafe { stub_at(this) }.object != 0).into()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CStdStubBuffer_DebugServerQueryInterface(
    this: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = stub_at(this).object };
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CStdStubBuffer_DebugServerRelease(_this: u64, _object: u64) {}
