//! The address of a service, as a text and as a handle:
//! `uuid@protocol:machine[endpoint,options]`.

use crate::uuid::is_valid;
use crate::{Letter, error, give, read};
use alloc::boxed::Box;
use alloc::string::String;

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
        _ => Err(error::INVALID_BINDING),
    }
}

fn hand_over(parts: Parts) -> u64 {
    Box::into_raw(Box::new(Binding { mark: MARK, parts })) as u64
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
        *target = hand_over(parts);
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
                *target = hand_over(binding.parts.clone());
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
            error::OK
        }
        Err(error) => error,
    }
}

/// How the caller identifies itself, and how long to wait: they are for when the call is made.
macro_rules! settings {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(handle: u64) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { find(handle) }.err().unwrap_or(error::OK)
        }
    )* };
}

settings! { RpcBindingSetAuthInfoA RpcBindingSetAuthInfoW RpcBindingSetAuthInfoExA
RpcBindingSetAuthInfoExW RpcBindingSetOption RpcBindingSetObject RpcMgmtSetComTimeout }

/// Asking the machine which port the service is on.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcEpResolveBinding(handle: u64, _interface: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    match unsafe { find(handle) } {
        // It already says it.
        Ok(binding) if !binding.parts.endpoint.is_empty() => error::OK,
        Ok(_) => error::NOT_REGISTERED,
        Err(error) => error,
    }
}

/// `RPC_BINDING_VECTOR`: nobody gives any.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcBindingVectorFree(list: *mut u64) -> i32 {
    if list.is_null() {
        return error::INVALID_ARGUMENT;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *list = 0 };
    error::OK
}
