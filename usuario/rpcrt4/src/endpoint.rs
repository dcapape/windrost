//! Where each interface is attended: what servers tell the endpoint mapper, the service
//! `RpcEptMapper`, and what clients ask it.

use crate::binding::{self, Vector};
use crate::client::Association;
use crate::server::Specification;
use crate::system::Result;
use crate::uuid::Uuid;
use crate::{Letter, error, read};
use alloc::string::String;
use alloc::vec::Vec;
use rpc::Syntax;
use rpc::mapper::{self, Answer, Entry, Request, status};
use rpc::tower::{Protocol, Tower};

fn ask(protocol: Protocol, machine: &str, request: &Request) -> Result<Answer> {
    let endpoint = match protocol {
        Protocol::Local => mapper::LOCAL,
        Protocol::Pipe => mapper::PIPE,
        Protocol::Tcp => mapper::PORT,
    };
    let (number, data) = request.write();
    let association = Association::with(protocol, machine, endpoint);
    let answer = association.call(&mapper::INTERFACE, None, number as u16, &data, false)?;
    Answer::read(number, &answer)
}

pub fn resolve(
    protocol: Protocol,
    machine: &str,
    interface: &Syntax,
    object: Option<[u8; 16]>,
) -> Result<String> {
    let request = Request::Map {
        object: object.unwrap_or_default(),
        tower: Tower {
            interface: *interface,
            format: Syntax::NDR,
            protocol,
            endpoint: String::new(),
            address: [0; 4],
        },
        handle: [0; 20],
        most: 1,
    };
    let Answer::Towers { towers, .. } = ask(protocol, machine, &request)? else {
        return Err(error::PROTOCOL);
    };
    let found = towers.into_iter().find(|one| one.protocol == protocol);
    found
        .map(|one| one.endpoint)
        .ok_or(error::NOT_REGISTERED)
}

/// `UUID_VECTOR`
#[repr(C)]
pub struct Uuids {
    count: u32,
    first: *const Uuid,
}

unsafe fn entries(
    specification: *const Specification,
    bindings: *const Vector,
    objects: *const Uuids,
    annotation: &str,
) -> Result<Vec<Entry>> {
    // SAFETY: the caller guarantees the three of them.
    unsafe {
        let interface = specification.as_ref().ok_or(error::INVALID_ARGUMENT)?.id;
        let objects = match objects.as_ref() {
            Some(all) if all.count != 0 => {
                let all = core::slice::from_raw_parts(&raw const all.first, all.count as usize);
                all.iter().map(|one| (**one).bytes()).collect()
            }
            _ => alloc::vec![[0; 16]],
        };
        let mut entries = Vec::new();
        for handle in Vector::handles(bindings)? {
            let (protocol, _, endpoint) = binding::place(handle)?;
            for object in &objects {
                entries.push(Entry {
                    object: *object,
                    tower: Tower {
                        interface,
                        format: Syntax::NDR,
                        protocol,
                        endpoint: endpoint.clone(),
                        address: [0; 4],
                    },
                    annotation: annotation.into(),
                });
            }
        }
        match entries.is_empty() {
            true => Err(error::NO_BINDINGS),
            false => Ok(entries),
        }
    }
}

fn tell(request: &Request) -> Result {
    match ask(Protocol::Local, "", request)? {
        Answer::Done(status::OK) => Ok(()),
        Answer::Done(status::NOT_REGISTERED) => Err(error::NOT_REGISTERED),
        Answer::Done(status) => Err(status as i32),
        _ => Err(error::PROTOCOL),
    }
}

unsafe fn register<T: Letter>(
    specification: *const Specification,
    bindings: *const Vector,
    objects: *const Uuids,
    annotation: *const T,
    replaces: bool,
) -> i32 {
    // SAFETY: the caller guarantees it.
    let entries = unsafe { entries(specification, bindings, objects, &read(annotation)) };
    let result = entries.and_then(|entries| tell(&Request::Insert { entries, replaces }));
    result.err().unwrap_or(error::OK)
}

macro_rules! registers {
    ($($name:ident: $letter:ty, $replaces:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            specification: *const Specification,
            bindings: *const Vector,
            objects: *const Uuids,
            annotation: *const $letter,
        ) -> i32 {
            // SAFETY: the caller guarantees it.
            unsafe { register(specification, bindings, objects, annotation, $replaces) }
        }
    )* };
}

registers! {
    RpcEpRegisterW: u16, true;
    RpcEpRegisterA: u8, true;
    RpcEpRegisterNoReplaceW: u16, false;
    RpcEpRegisterNoReplaceA: u8, false;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcEpUnregister(
    specification: *const Specification,
    bindings: *const Vector,
    objects: *const Uuids,
) -> i32 {
    // SAFETY: the caller guarantees it.
    let entries = unsafe { entries(specification, bindings, objects, "") };
    let result = entries.and_then(|entries| tell(&Request::Delete { entries }));
    result.err().unwrap_or(error::OK)
}
