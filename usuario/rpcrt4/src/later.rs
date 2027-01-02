//! Calls that end later (`RpcAsync*`). In the client, a thread waits for the answer and tells the
//! program as it has asked; in the server, the function ends before its answer is ready.

use crate::error;
use crate::interpret::{self, Prepared, ProxyInfo};
use crate::server::{self, Message};
use crate::system::{CloseHandle, Event, Result, function, spawn};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::mem::transmute;
use rpc::ndr::{Description, Procedure};

/// `RPC_ASYNC_STATE`
#[repr(C)]
pub struct State {
    size: u32,
    signature: u32,
    lock: i32,
    flags: u32,
    stub: u64,
    pub user: u64,
    /// What this has of the call: an `Arc<Pending>`.
    runtime: u64,
    event: u32,
    how: u32,
    /// As the notification needs: a handle, or a port and what is left in it.
    told: [u64; 4],
    reserved: [u64; 4],
}

const _: () = assert!(size_of::<State>() == 0x70);

const SIGNATURE: u32 = 0x4359_5341;

/// How the program wants to be told.
mod how {
    pub const NONE: u32 = 0;
    pub const EVENT: u32 = 1;
    pub const APC: u32 = 2;
    pub const PORT: u32 = 3;
    pub const WINDOW: u32 = 4;
    pub const CALLBACK: u32 = 5;
}

type Routine = unsafe extern "system" fn(*mut State, u64, u32);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetEvent(event: u64) -> i32;
    fn QueueUserAPC(routine: unsafe extern "system" fn(u64), thread: u64, data: u64) -> u32;
    fn PostQueuedCompletionStatus(port: u64, size: u32, key: u64, overlapped: u64) -> i32;
    fn GetCurrentThread() -> u64;
    fn GetCurrentProcess() -> u64;
    fn DuplicateHandle(
        from: u64,
        handle: u64,
        to: u64,
        copy: *mut u64,
        access: u32,
        inherits: i32,
        options: u32,
    ) -> i32;
}

enum Side {
    Client {
        prepared: Box<Prepared>,
        /// The arguments: those of the stack of whoever called are no longer there.
        _arguments: Box<[u64]>,
        /// Who is told, if it is with an APC.
        thread: u64,
        result: Lock<Option<Result<Vec<u8>>>>,
    },
    Server {
        ended: Event,
        result: Lock<Result<u64>>,
    },
}

struct Pending(Side);

// SAFETY: the pointers that it has are of the program, which leaves them until the call ends.
unsafe impl Send for Pending {}
unsafe impl Sync for Pending {}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Side::Client { thread, .. } = self.0
            && thread != 0
        {
            // SAFETY: it is its own copy.
            unsafe { CloseHandle(thread) };
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcAsyncInitializeHandle(state: *mut State, size: u32) -> i32 {
    if state.is_null() || (size as usize) < size_of::<State>() {
        return error::INVALID_ARGUMENT;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        state.write_bytes(0, 1);
        ((*state).size, (*state).signature) = (size, SIGNATURE);
    }
    error::OK
}

unsafe fn valid<'a>(state: *mut State) -> Result<&'a mut State> {
    // SAFETY: the caller guarantees it, or it is null.
    match unsafe { state.as_mut() } {
        Some(state) if state.signature == SIGNATURE => Ok(state),
        _ => Err(error::INVALID_ASYNC_HANDLE),
    }
}

/// The call is still of the state.
unsafe fn pending(state: &State) -> Result<Arc<Pending>> {
    if state.runtime == 0 {
        return Err(error::INVALID_ASYNC_CALL);
    }
    let pointer = state.runtime as *const Pending;
    // SAFETY: the state has one of the references, and another one is taken.
    unsafe {
        Arc::increment_strong_count(pointer);
        Ok(Arc::from_raw(pointer))
    }
}

unsafe fn forget(state: &mut State) {
    let pointer = core::mem::take(&mut state.runtime) as *const Pending;
    if !pointer.is_null() {
        // SAFETY: it is the reference of the state.
        drop(unsafe { Arc::from_raw(pointer) });
    }
}

unsafe extern "system" fn in_thread(state: u64) {
    // SAFETY: the program leaves the state until the call ends, and the function is its own.
    unsafe {
        let state = state as *mut State;
        transmute::<u64, Routine>((*state).told[0])(state, 0, 0);
    }
}

/// The answer is here. The state may stop existing as soon as the program knows.
unsafe fn tell(state: *mut State, thread: u64) {
    type Post = unsafe extern "system" fn(u64, u32, u64, u64) -> i32;
    // SAFETY: the program guarantees the state, and what it says in it.
    unsafe {
        let told = (*state).told;
        match (*state).how {
            how::EVENT => _ = SetEvent(told[0]),
            how::APC => _ = QueueUserAPC(in_thread, thread, state as u64),
            how::PORT => {
                _ = PostQueuedCompletionStatus(told[0], told[1] as u32, told[2], told[3]);
            }
            how::WINDOW => {
                if let Some(post) = function("user32.dll\0", "PostMessageW\0") {
                    transmute::<u64, Post>(post)(told[0], told[1] as u32, 0, state as u64);
                }
            }
            how::CALLBACK => transmute::<u64, Routine>(told[0])(state, 0, 0),
            _ => {}
        }
    }
}

unsafe fn start(
    state: *mut State,
    stack: *const u64,
    size: usize,
    prepare: impl FnOnce(*mut u8) -> Result<Prepared>,
) -> Result {
    const SAME_ACCESS: u32 = 2;
    // SAFETY: the code of MIDL guarantees the arguments, and the program, the state.
    unsafe {
        let known = valid(state)?;
        if known.runtime != 0 {
            return Err(error::INVALID_ASYNC_CALL);
        }
        if !(how::NONE..=how::CALLBACK).contains(&known.how) {
            return Err(error::INVALID_ARGUMENT);
        }
        let mut arguments: Box<[u64]> =
            core::slice::from_raw_parts(stack, size.div_ceil(8)).into();
        let prepared = Box::new(prepare(arguments.as_mut_ptr().cast())?);
        let mut thread = 0;
        if known.how == how::APC {
            let own = GetCurrentProcess();
            let wanted = match known.told[1] {
                0 => GetCurrentThread(),
                thread => thread,
            };
            DuplicateHandle(own, wanted, own, &mut thread, 0, 0, SAME_ACCESS);
        }
        let call = Arc::new(Pending(Side::Client {
            prepared,
            _arguments: arguments,
            thread,
            result: Lock::new(None),
        }));
        known.runtime = Arc::into_raw(call.clone()) as u64;
        let place = state as u64;
        let started = spawn(move || {
            let Side::Client {
                prepared,
                thread,
                result,
                ..
            } = &call.0
            else {
                return;
            };
            let answer = prepared.send();
            {
                let mut result = result.lock();
                if result.is_some() {
                    // It was cancelled, and it has been told already.
                    return;
                }
                *result = Some(answer);
            }
            tell(place as *mut State, *thread);
        });
        if started.is_err() {
            forget(known);
        }
        started
    }
}

/// The first argument is the state.
pub unsafe extern "system" fn client_call(
    description: *const Description,
    format: *const u8,
    stack: *mut u8,
) -> u64 {
    // SAFETY: the code of MIDL guarantees it.
    let result = unsafe {
        Procedure::read(format).and_then(|procedure| {
            let state = stack.cast::<*mut State>().read();
            start(state, stack.cast(), procedure.stack, |stack| {
                Prepared::new(description.read(), format, stack)
            })
        })
    };
    if let Err(error) = result {
        crate::calls::RpcRaiseException(error);
    }
    0
}

pub unsafe extern "system" fn client_call_of(
    info: *const ProxyInfo,
    number: u32,
    _returned: *mut u64,
    stack: *mut u8,
) -> u64 {
    // SAFETY: the code of MIDL guarantees it.
    let result = unsafe {
        interpret::stack_of(info, number).and_then(|size| {
            let state = stack.cast::<*mut State>().read();
            start(state, stack.cast(), size, |stack| {
                interpret::prepare_of(info, number, stack)
            })
        })
    };
    if let Err(error) = result {
        crate::calls::RpcRaiseException(error);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcAsyncGetCallStatus(state: *mut State) -> i32 {
    // SAFETY: the caller guarantees it.
    let call = unsafe { valid(state).and_then(|state| pending(state)) };
    match call {
        Err(error) => error,
        Ok(call) => match &call.0 {
            Side::Client { result, .. } => match &*result.lock() {
                None => error::ASYNC_PENDING,
                Some(Ok(_)) => error::OK,
                Some(Err(error)) => *error,
            },
            Side::Server { .. } => error::OK,
        },
    }
}

/// In the client, the answer is put in its place; in the server, it is sent.
unsafe fn complete(state: *mut State, answer: *mut u8) -> Result {
    // SAFETY: the caller guarantees the state and the answer.
    unsafe {
        let state = valid(state)?;
        let call = pending(state)?;
        match &call.0 {
            Side::Client {
                prepared, result, ..
            } => {
                let found = result.lock().take().ok_or(error::ASYNC_PENDING)?;
                forget(state);
                let returned = prepared.finish(found?)?;
                let size = prepared.returned();
                if !answer.is_null() && size != 0 {
                    answer.copy_from_nonoverlapping((&raw const returned).cast(), size);
                }
            }
            Side::Server { ended, result } => {
                if !answer.is_null() {
                    // Only what the function returns will be looked at.
                    let returned = state.flags as usize;
                    let mut value = 0u64;
                    (&raw mut value)
                        .cast::<u8>()
                        .copy_from_nonoverlapping(answer, returned.min(8));
                    *result.lock() = Ok(value);
                }
                forget(state);
                ended.set();
            }
        }
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcAsyncCompleteCall(state: *mut State, answer: *mut u8) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { complete(state, answer) }
        .err()
        .unwrap_or(error::OK)
}

/// The server answers with an error.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcAsyncAbortCall(state: *mut State, code: u32) -> i32 {
    // SAFETY: the caller guarantees it.
    let result = unsafe {
        valid(state).and_then(|state| {
            let call = pending(state)?;
            let Side::Server { ended, result } = &call.0 else {
                return Err(error::INVALID_ASYNC_CALL);
            };
            *result.lock() = Err(code as i32);
            forget(state);
            ended.set();
            Ok(())
        })
    };
    result.err().unwrap_or(error::OK)
}

/// The client does not want to wait any more. If it is not in a hurry, the answer of the server is
/// waited for anyway: there is no way of telling it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcAsyncCancelCall(state: *mut State, is_abrupt: i32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let call = match valid(state).and_then(|state| pending(state)) {
            Ok(call) => call,
            Err(error) => return error,
        };
        let Side::Client { result, thread, .. } = &call.0 else {
            return error::INVALID_ASYNC_CALL;
        };
        if is_abrupt == 0 {
            return error::OK;
        }
        {
            let mut result = result.lock();
            if result.is_some() {
                return error::OK;
            }
            *result = Some(Err(error::CALL_CANCELLED));
        }
        tell(state, *thread);
    }
    error::OK
}

/// Old, and it does nothing in Windows either.
#[unsafe(no_mangle)]
pub extern "system" fn RpcAsyncRegisterInfo(_state: *mut State) -> i32 {
    error::OK
}

// --- The server ---

unsafe fn serve(message: *mut Message) {
    // SAFETY: the runtime gives the message, and the functions are those of the program.
    let result = unsafe {
        interpret::serve(&mut *message, &mut |function, arguments| {
            let call = Arc::new(Pending(Side::Server {
                ended: Event::new(),
                result: Lock::new(Ok(0)),
            }));
            let mut state: State = core::mem::zeroed();
            (state.size, state.signature) = (size_of::<State>() as u32, SIGNATURE);
            // How much of what it returns can be read.
            state.flags = interpret::returned_by(&*message) as u32;
            state.runtime = Arc::into_raw(call.clone()) as u64;
            arguments[0] = &raw mut state as u64;
            if let Err(error) = server::invoke(function, arguments) {
                forget(&mut state);
                return Err(error);
            }
            let Side::Server { ended, result } = &call.0 else {
                return Err(error::CANNOT_SUPPORT);
            };
            ended.wait();
            let result = *result.lock();
            result.map(|value| [value, value])
        })
    };
    if let Err(error) = result {
        crate::calls::RpcRaiseException(error);
    }
}

macro_rules! servers {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(message: *mut Message) {
            // SAFETY: the runtime gives the message.
            unsafe { serve(message) };
        }
    )* };
}

servers! { NdrAsyncServerCall Ndr64AsyncServerCall64 Ndr64AsyncServerCallAll }
