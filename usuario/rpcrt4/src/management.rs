//! What every server answers without having written it: which interfaces it has and whether it is
//! attending. It is the interface `mgmt` of C706 (appendix Q).

use crate::server::{STATE, is_listening};
use alloc::vec::Vec;
use rpc::Syntax;
use rpc::pdu::fault;

/// afa8bd80-7d8a-11c9-bef4-08002b102989, version 1.
pub const INTERFACE: Syntax = Syntax {
    id: [
        0x80, 0xBD, 0xA8, 0xAF, 0x8A, 0x7D, 0xC9, 0x11, 0xBE, 0xF4, 0x08, 0x00, 0x2B, 0x10, 0x29,
        0x89,
    ],
    major: 1,
    minor: 0,
};

pub const INTERFACES: u16 = 0;
pub const IS_LISTENING: u16 = 2;
const STOP: u16 = 3;

pub fn attend(operation: u16) -> Result<Vec<u8>, u32> {
    const ACCESS_DENIED: u32 = 5;
    let mut answer = Vec::new();
    let mut put = |value: u32| answer.extend(value.to_le_bytes());
    match operation {
        INTERFACES => {
            let ids: Vec<Syntax> = STATE.lock().interfaces.iter().map(|one| one.id).collect();
            let count = ids.len() as u32;
            // A pointer to a structure that ends in an array of pointers.
            [1, count, count].into_iter().for_each(&mut put);
            (0..count).for_each(|at| put(at + 2));
            for id in ids {
                answer.extend(id.bytes());
            }
            answer.extend([0; 4]);
        }
        // First whether it is, and then that there has been no error.
        IS_LISTENING => {
            put(0);
            put(is_listening().into());
        }
        // Nobody can stop a server from outside.
        STOP => return Err(ACCESS_DENIED),
        _ => return Err(fault::OPERATION_OUT_OF_RANGE),
    }
    Ok(answer)
}
