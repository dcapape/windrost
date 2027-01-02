//! Offering an interface whose arguments are read and written here, without the tables of MIDL.

use rpc::Syntax;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

/// `RPC_MESSAGE`
#[repr(C)]
pub struct Message {
    pub handle: *mut c_void,
    representation: u32,
    buffer: *mut u8,
    size: u32,
    number: u32,
    syntax: *const c_void,
    interface: *const c_void,
    reserved: *const c_void,
    entries: *const c_void,
    context: *const c_void,
    flags: u32,
}

pub type Function = unsafe extern "system" fn(*mut Message);

/// `RPC_DISPATCH_TABLE`
#[repr(C)]
struct Table {
    count: u32,
    functions: *const Function,
    reserved: u64,
}

/// `RPC_SERVER_INTERFACE`
#[repr(C)]
struct Interface {
    size: u32,
    id: Syntax,
    format: Syntax,
    table: *const Table,
    endpoint_count: u32,
    endpoints: *const c_void,
    entries: *const c_void,
    interpreter: *const c_void,
    flags: u32,
}

const OUT_OF_MEMORY: i32 = 14;

#[link(name = "rpcrt4")]
unsafe extern "system" {
    fn RpcServerRegisterIf2(
        interface: *const Interface,
        kind: *const c_void,
        entries: *const c_void,
        flags: u32,
        most_calls: u32,
        most: u32,
        security: *const c_void,
    ) -> i32;
    fn RpcServerUseProtseqEpW(
        protocol: *const u16,
        most: u32,
        endpoint: *const u16,
        security: *const c_void,
    ) -> i32;
    fn I_RpcGetBuffer(message: *mut Message) -> i32;
    fn I_RpcBindingInqLocalClientPID(handle: *mut c_void, id: *mut u32) -> i32;
    fn RpcRaiseException(error: i32);
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// It lasts as long as the program.
pub fn offer(id: Syntax, functions: Vec<Function>) -> i32 {
    /// It attends from now on, and also those that do not prove who they are.
    const FLAGS: u32 = 1 | 0x10;
    const MANY: u32 = 1234;
    /// More than any request of these.
    const LARGEST: u32 = 1 << 20;
    let functions = Vec::leak(functions);
    let table = Box::leak(Box::new(Table {
        count: functions.len() as u32,
        functions: functions.as_ptr(),
        reserved: 0,
    }));
    let interface = Box::leak(Box::new(Interface {
        size: size_of::<Interface>() as u32,
        id,
        format: Syntax::NDR,
        table,
        endpoint_count: 0,
        endpoints: null(),
        entries: null(),
        interpreter: null(),
        flags: 0,
    }));
    // SAFETY: the interface is never released.
    unsafe { RpcServerRegisterIf2(interface, null(), null(), FLAGS, MANY, LARGEST, null()) }
}

pub fn listen(protocol: &str, endpoint: &str) -> i32 {
    const MANY: u32 = 1234;
    let (protocol, endpoint) = (wide(protocol), wide(endpoint));
    // SAFETY: both texts end in a null.
    unsafe { RpcServerUseProtseqEpW(protocol.as_ptr(), MANY, endpoint.as_ptr(), null()) }
}

impl Message {
    pub fn data(&self) -> &[u8] {
        match self.buffer.is_null() {
            true => &[],
            // SAFETY: the runtime gives both.
            false => unsafe { std::slice::from_raw_parts(self.buffer, self.size as usize) },
        }
    }

    /// The program that asks, if it is of this computer.
    pub fn client(&self) -> Option<u32> {
        let mut id = 0;
        // SAFETY: the handle is the one of the call.
        (unsafe { I_RpcBindingInqLocalClientPID(self.handle, &mut id) } == 0).then_some(id)
    }

    /// Answers, or gives the error to whoever has asked.
    pub fn answer(&mut self, answer: Result<Vec<u8>, i32>) {
        let error = match answer {
            Ok(data) => {
                self.size = data.len() as u32;
                self.buffer = null_mut();
                // SAFETY: the buffer has the size that is asked for.
                unsafe {
                    if I_RpcGetBuffer(self) == 0 {
                        self.buffer
                            .copy_from_nonoverlapping(data.as_ptr(), data.len());
                        return;
                    }
                }
                OUT_OF_MEMORY
            }
            Err(error) => error,
        };
        // SAFETY: nothing is left to be released here.
        unsafe { RpcRaiseException(error) };
    }
}
