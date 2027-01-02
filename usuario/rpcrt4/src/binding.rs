//! The address of a service, as a text and as a handle:
//! `uuid@protocol:machine[endpoint,options]`.

use crate::client::Association;
use crate::endpoint::resolve;
use crate::server::{self, Call, Specification};
use crate::transport::is_here;
use crate::uuid::{Uuid, is_valid};
use crate::{Letter, error, give, read};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use rpc::tower::Protocol;

const PROTOCOLS: [&str; 5] = [
    "ncalrpc",
    "ncacn_ip_tcp",
    "ncacn_np",
    "ncadg_ip_udp",
    "ncacn_http",
];

#[derive(Clone, Default)]
struct Parts {
    uuid: String,
    protocol: String,
    machine: String,
    endpoint: String,
    options: String,
}

/// What has a meaning in the address is preceded by a backslash.
fn escape(text: &str, target: &mut String) {
    for letter in text.chars() {
        if matches!(letter, '@' | ':' | '\\' | '[' | ']' | ',') {
            target.push('\\');
        }
        target.push(letter);
    }
}

impl Parts {
    fn write(&self) -> String {
        let mut text = String::new();
        if !self.uuid.is_empty() {
            escape(&self.uuid, &mut text);
            text.push('@');
        }
        if !self.protocol.is_empty() {
            escape(&self.protocol, &mut text);
            text.push(':');
        }
        escape(&self.machine, &mut text);
        if !self.endpoint.is_empty() || !self.options.is_empty() {
            text.push('[');
            escape(&self.endpoint, &mut text);
            if !self.options.is_empty() {
                text.push(',');
                text.push_str(&self.options);
            }
            text.push(']');
        }
        text
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = Self::default();
        let mut current = String::new();
        let mut letters = text.chars();
        let mut is_inside = false;
        while let Some(letter) = letters.next() {
            match letter {
                '\\' => current.push(letters.next()?),
                '@' if !is_inside && parts.protocol.is_empty() && parts.uuid.is_empty() => {
                    parts.uuid = core::mem::take(&mut current);
                }
                ':' if !is_inside && parts.protocol.is_empty() => {
                    parts.protocol = core::mem::take(&mut current);
                }
                '[' if !is_inside => {
                    parts.machine = core::mem::take(&mut current);
                    is_inside = true;
                }
                ',' if is_inside && parts.endpoint.is_empty() => {
                    parts.endpoint = core::mem::take(&mut current);
                    // Until the bracket, as is.
                    let rest: String = letters.by_ref().collect();
                    parts.options = rest.strip_suffix(']')?.into();
                    return parts.checked();
                }
                ']' if is_inside => {
                    if letters.next().is_some() {
                        return None;
                    }
                    parts.endpoint = current;
                    return parts.checked();
                }
                letter => current.push(letter),
            }
        }
        if is_inside {
            return None;
        }
        parts.machine = current;
        parts.checked()
    }

    fn checked(mut self) -> Option<Self> {
        // The endpoint may also carry its name.
        if let Some(endpoint) = self.endpoint.strip_prefix("endpoint=") {
            self.endpoint = endpoint.into();
        }
        let good = !self.protocol.is_empty() && (self.uuid.is_empty() || is_valid(&self.uuid));
        good.then_some(self)
    }
}

unsafe fn compose<T: Letter>(texts: [*const T; 5], target: *mut *mut T) -> i32 {
    if target.is_null() {
        return error::OK;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let [uuid, protocol, machine, endpoint, options] = texts.map(|text| read(text));
        let parts = Parts {
            uuid,
            protocol,
            machine,
            endpoint,
            options,
        };
        if !parts.uuid.is_empty() && !is_valid(&parts.uuid) {
            return error::INVALID_STRING_UUID;
        }
        *target = give(&parts.write());
        if (*target).is_null() {
            error::OUT_OF_MEMORY
        } else {
            error::OK
        }
    }
}

/// Each part is only given to whoever wants it.
unsafe fn take_apart<T: Letter>(text: *const T, targets: [*mut *mut T; 5]) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(parts) = Parts::parse(&read(text)) else {
            return error::INVALID_STRING_BINDING;
        };
        let texts = [
            &parts.uuid,
            &parts.protocol,
            &parts.machine,
            &parts.endpoint,
            &parts.options,
        ];
        for (target, text) in targets.into_iter().zip(texts) {
            if !target.is_null() {
                *target = give(text);
            }
        }
    }
    error::OK
}

/// What is behind an `RPC_BINDING_HANDLE`.
struct Binding {
    mark: u64,
    parts: Parts,
    object: Option<[u8; 16]>,
    /// The server, once it has been found.
    association: Lock<Option<Arc<Association>>>,
}

const MARK: u64 = u64::from_le_bytes(*b"mios-rpc");

unsafe fn find<'a>(handle: u64) -> Result<&'a mut Binding, i32> {
    if handle == 0 {
        return Err(error::INVALID_BINDING);
    }
    // SAFETY: the caller guarantees that it is one of those given here.
    let binding = unsafe { &mut *(handle as *mut Binding) };
    match binding.mark {
        MARK => Ok(binding),
        server::MARK => Err(error::WRONG_KIND_OF_BINDING),
        _ => Err(error::INVALID_BINDING),
    }
}

fn hand_over(parts: Parts, object: Option<[u8; 16]>) -> u64 {
    Box::into_raw(Box::new(Binding {
        mark: MARK,
        parts,
        object,
        association: Lock::default(),
    })) as u64
}

/// The object that the address itself says.
fn object_of(parts: &Parts) -> Option<[u8; 16]> {
    Uuid::parse(&parts.uuid).map(|uuid| uuid.bytes())
}

fn protocol_of(parts: &Parts) -> Result<Protocol, i32> {
    Protocol::of(&parts.protocol).ok_or(error::PROTSEQ_NOT_SUPPORTED)
}

/// An endpoint that the interface always has.
unsafe fn known_endpoint(
    specification: *const Specification,
    protocol: Protocol,
) -> Option<String> {
    // SAFETY: the caller guarantees the specification, or it is null.
    unsafe {
        let specification = specification.as_ref()?;
        if specification.endpoints.is_null() {
            return None;
        }
        let count = specification.endpoint_count as usize;
        let all = core::slice::from_raw_parts(specification.endpoints, count);
        let found = all
            .iter()
            .find(|one| read(one.protocol) == protocol.name())?;
        Some(read(found.endpoint)).filter(|endpoint| !endpoint.is_empty())
    }
}

/// Who attends a handle, and for which object.
pub unsafe fn association(
    handle: u64,
    specification: *const Specification,
) -> Result<(Arc<Association>, Option<[u8; 16]>), i32> {
    // SAFETY: the caller guarantees both.
    unsafe {
        let binding = find(handle)?;
        let object = binding.object.filter(|object| *object != [0; 16]);
        if let Some(known) = &*binding.association.lock() {
            return Ok((known.clone(), object));
        }
        let protocol = protocol_of(&binding.parts)?;
        if protocol == Protocol::Local && !is_here(&binding.parts.machine) {
            return Err(error::SERVER_UNAVAILABLE);
        }
        let mut endpoint = binding.parts.endpoint.clone();
        if endpoint.is_empty() {
            endpoint = match known_endpoint(specification, protocol) {
                Some(endpoint) => endpoint,
                None => {
                    let interface = specification.as_ref().ok_or(error::UNKNOWN_INTERFACE)?;
                    resolve(protocol, &binding.parts.machine, &interface.id, object)?
                }
            };
        }
        let found = Association::with(protocol, &binding.parts.machine, &endpoint);
        *binding.association.lock() = Some(found.clone());
        Ok((found, object))
    }
}

/// The one of a program that says nothing: the server of that interface in this computer.
pub unsafe fn automatic(specification: *const Specification) -> Result<u64, i32> {
    let parts = Parts {
        protocol: Protocol::Local.name().into(),
        ..Parts::default()
    };
    let handle = hand_over(parts, None);
    // SAFETY: the caller guarantees the specification, and the handle is new.
    unsafe {
        if let Err(error) = association(handle, specification) {
            drop(Box::from_raw(handle as *mut Binding));
            return Err(error);
        }
    }
    Ok(handle)
}

/// One with the address of a client.
pub fn of_client(call: &Call) -> u64 {
    let parts = Parts {
        protocol: call.protocol.name().into(),
        machine: match call.protocol {
            Protocol::Tcp => String::new(),
            _ => comun::COMPUTER.into(),
        },
        ..Parts::default()
    };
    hand_over(parts, Some(call.object))
}

/// The protocol, the computer and the endpoint.
pub unsafe fn place(handle: u64) -> Result<(Protocol, String, String), i32> {
    // SAFETY: the caller guarantees it.
    let binding = unsafe { find(handle) }?;
    let parts = &binding.parts;
    let protocol = protocol_of(parts)?;
    Ok((protocol, parts.machine.clone(), parts.endpoint.clone()))
}

unsafe fn from_text<T: Letter>(text: *const T, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        let Some(parts) = Parts::parse(&read(text)) else {
            return error::INVALID_STRING_BINDING;
        };
        if !PROTOCOLS.contains(&&*parts.protocol) {
            return error::PROTSEQ_NOT_SUPPORTED;
        }
        let object = object_of(&parts);
        *target = hand_over(parts, object);
    }
    error::OK
}

unsafe fn into_text<T: Letter>(handle: u64, target: *mut *mut T) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        match find(handle) {
            Ok(binding) => {
                *target = give(&binding.parts.write());
                error::OK
            }
            Err(error) => error,
        }
    }
}

macro_rules! texts {
    ($letter:ty: $compose:ident $parse:ident $from:ident $into:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $compose(
            uuid: *const $letter,
            protocol: *const $letter,
            machine: *const $letter,
            endpoint: *const $letter,
            options: *const $letter,
            target: *mut *mut $letter,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { compose([uuid, protocol, machine, endpoint, options], target) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $parse(
            text: *const $letter,
            uuid: *mut *mut $letter,
            protocol: *mut *mut $letter,
            machine: *mut *mut $letter,
            endpoint: *mut *mut $letter,
            options: *mut *mut $letter,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { take_apart(text, [uuid, protocol, machine, endpoint, options]) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $from(text: *const $letter, target: *mut u64) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { from_text(text, target) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $into(handle: u64, target: *mut *mut $letter) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { into_text(handle, target) }
        }
    };
}

texts!(u16: RpcStringBindingComposeW RpcStringBindingParseW RpcBindingFromStringBindingW
    RpcBindingToStringBindingW);
texts!(u8: RpcStringBindingComposeA RpcStringBindingParseA RpcBindingFromStringBindingA
    RpcBindingToStringBindingA);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcBindingFree(handle: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        if handle.is_null() {
            return error::INVALID_ARGUMENT;
        }
        if let Err(error) = find(*handle) {
            return error;
        }
        let mut binding = Box::from_raw(*handle as *mut Binding);
        // So that releasing it twice is noticed, most of the time.
        binding.mark = 0;
        *handle = 0;
    }
    error::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcBindingCopy(handle: u64, target: *mut u64) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        match find(handle) {
            Ok(binding) => {
                *target = hand_over(binding.parts.clone(), binding.object);
                error::OK
            }
            Err(error) => error,
        }
    }
}

/// Forgets which port it was.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcBindingReset(handle: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    match unsafe { find(handle) } {
        Ok(binding) => {
            binding.parts.endpoint.clear();
            *binding.association.lock() = None;
            error::OK
        }
        Err(error) => error,
    }
}

/// How the caller identifies itself. In this computer the system says it, so there is nothing to do;
/// through the network there is no way yet, and it cannot be let to believe that there is.
unsafe fn set_identity(handle: u64, level: u32, service: u32) -> i32 {
    /// `RPC_C_AUTHN_LEVEL_NONE`, and the service for it.
    const NONE: u32 = 1;
    const NO_SERVICE: u32 = 0;
    // SAFETY: the caller guarantees it.
    let binding = match unsafe { find(handle) } {
        Ok(binding) => binding,
        Err(error) => return error,
    };
    match protocol_of(&binding.parts) {
        Ok(Protocol::Tcp) if level > NONE && service != NO_SERVICE => {
            error::UNKNOWN_AUTHN_SERVICE
        }
        _ => error::OK,
    }
}

macro_rules! identities {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            handle: u64,
            _principal: u64,
            level: u32,
            service: u32,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { set_identity(handle, level, service) }
        }
    )* };
}

identities! { RpcBindingSetAuthInfoA RpcBindingSetAuthInfoW RpcBindingSetAuthInfoExA
RpcBindingSetAuthInfoExW }

/// How long to wait: a server of this computer answers, or it is not there.
macro_rules! settings {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(handle: u64) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { find(handle) }.err().unwrap_or(error::OK)
        }
    )* };
}

settings! { RpcBindingSetOption RpcMgmtSetComTimeout }

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcBindingSetObject(handle: u64, object: *const Uuid) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        match find(handle) {
            Ok(binding) => {
                binding.object = object.as_ref().map(Uuid::bytes);
                error::OK
            }
            Err(error) => error,
        }
    }
}

/// Also in a server, for the call that it attends.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcBindingInqObject(handle: u64, target: *mut Uuid) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let object = match find(handle) {
            Ok(binding) => binding.object.unwrap_or_default(),
            Err(error::WRONG_KIND_OF_BINDING) => match server::current(handle) {
                Ok(call) => call.object,
                Err(error) => return error,
            },
            Err(error) => return error,
        };
        *target = Uuid::from_bytes(&object);
    }
    error::OK
}

/// Finds out now, and not in the first call, where the server is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcEpResolveBinding(
    handle: u64,
    specification: *const Specification,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        match association(handle, specification) {
            Ok((found, _)) => {
                if let Ok(binding) = find(handle) {
                    binding.parts.endpoint = found.endpoint.clone();
                }
                error::OK
            }
            Err(error) => error,
        }
    }
}

/// `RPC_BINDING_VECTOR`
#[repr(C)]
pub struct Vector {
    count: u32,
    first: u64,
}

impl Vector {
    pub unsafe fn handles(list: *const Self) -> Result<Vec<u64>, i32> {
        // SAFETY: the caller guarantees it.
        unsafe {
            let list = list.as_ref().ok_or(error::INVALID_ARGUMENT)?;
            let all = core::slice::from_raw_parts(&raw const list.first, list.count as usize);
            Ok(all.iter().copied().filter(|&handle| handle != 0).collect())
        }
    }
}

/// Where the server of this program is attending.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcServerInqBindings(target: *mut *mut Vector) -> i32 {
    let handles: Vec<u64> = {
        let state = server::STATE.lock();
        let endpoints = state.endpoints.iter();
        let parts = endpoints.map(|one| Parts {
            protocol: one.protocol.name().into(),
            machine: comun::COMPUTER.into(),
            endpoint: one.endpoint.clone(),
            ..Parts::default()
        });
        parts.map(|parts| hand_over(parts, None)).collect()
    };
    // SAFETY: the caller guarantees the target, and the block has room for all of them.
    unsafe {
        *target = core::ptr::null_mut();
        if handles.is_empty() {
            return error::NO_BINDINGS;
        }
        let list = crate::I_RpcAllocate(8 + 8 * handles.len() as u32).cast::<Vector>();
        if list.is_null() {
            return error::OUT_OF_MEMORY;
        }
        (*list).count = handles.len() as u32;
        let first = &raw mut (*list).first;
        first.copy_from_nonoverlapping(handles.as_ptr(), handles.len());
        *target = list;
    }
    error::OK
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcBindingVectorFree(list: *mut *mut Vector) -> i32 {
    if list.is_null() {
        return error::INVALID_ARGUMENT;
    }
    // SAFETY: the caller guarantees that it is from `RpcServerInqBindings`.
    unsafe {
        for mut handle in Vector::handles(*list).unwrap_or_default() {
            RpcBindingFree(&mut handle);
        }
        crate::I_RpcFree((*list).cast());
        *list = core::ptr::null_mut();
    }
    error::OK
}
