//! Transactions: changes of several participants that are all made or none.
//!
//! The kernel keeps who takes part and at which point it is. The changes in the registry travel with
//! the transaction, and are written by the program that commits it (see
//! `usuario/kernel32/src/registry/transacted.rs`).

use crate::nt::Status;

pub type Guid = [u8; 16];

/// `STATUS_TRANSACTION_*` and the like.
pub mod status {
    use super::Status;

    pub const CONFLICT: Status = Status(0xC019_0001);
    pub const INVALID: Status = Status(0xC019_0002);
    pub const NOT_ACTIVE: Status = Status(0xC019_0003);
    pub const PROTOCOL_EXISTS: Status = Status(0xC019_000F);
    pub const SUPERIOR_EXISTS: Status = Status(0xC019_0012);
    pub const REQUEST_NOT_VALID: Status = Status(0xC019_0013);
    pub const NOT_REQUESTED: Status = Status(0xC019_0014);
    pub const ALREADY_ABORTED: Status = Status(0xC019_0015);
    pub const ALREADY_COMMITTED: Status = Status(0xC019_0016);
    pub const NOT_SUPERIOR: Status = Status(0xC019_0033);
    /// Without a file where it notes what it does, there is nothing to recover.
    pub const VOLATILE: Status = Status(0xC019_003B);
    pub const TRANSACTION_NOT_FOUND: Status = Status(0xC019_004E);
    pub const RESOURCE_MANAGER_NOT_FOUND: Status = Status(0xC019_004F);
    pub const ENLISTMENT_NOT_FOUND: Status = Status(0xC019_0050);
    pub const MANAGER_NOT_FOUND: Status = Status(0xC019_0051);
}

/// Operations of `TRANSACTION_CONTROL`: (operation, object, …)
pub mod operation {
    /// Instead of the object, where its handle goes: (*`New`)
    pub const CREATE: u32 = 0;
    /// The same, for one that exists, by its name or by its identifier.
    pub const OPEN: u32 = 1;
    /// (*`Facts`)
    pub const QUERY: u32 = 2;
    /// (which one of `text`, *bytes, bytes, *needed)
    pub const READ: u32 = 3;
    /// (which one of `text`, *bytes, bytes)
    pub const WRITE: u32 = 4;
    /// (one of `action`, value)
    pub const ACT: u32 = 5;
    /// (*timeout, *point): waits until it ends, or until its changes have to be written.
    pub const WAIT: u32 = 6;
    /// (*`Notice`, *timeout)
    pub const NEXT_NOTICE: u32 = 7;
    /// (*port or zero, key)
    pub const SET_PORT: u32 = 8;
    /// (type, *identifiers, how many fit, *how many there are): the ones of an object, or all.
    pub const LIST: u32 = 9;
    /// (*changes, bytes, how many there must be already and how many claims in the high half,
    /// *`Claim`)
    pub const ADD_CHANGES: u32 = 10;
    /// (which, *bytes, bytes, *needed)
    pub const READ_CHANGES: u32 = 11;
    /// (*handle): another one that does not keep it from ending when the rest are closed.
    pub const OBSERVE: u32 = 12;
    /// Without an object: (*`Claim`, how many): what is going to be written without a transaction.
    /// It fails if a transaction has reserved it, and rolls back those that had touched the same.
    pub const CLAIM: u32 = 13;
}

/// A key of the registry that a transaction has touched, or that someone is going to touch.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Claim {
    pub key: u64,
    /// One of `claim`.
    pub kind: u64,
    /// That of the new one, in a number.
    pub name: u64,
}

pub mod claim {
    /// Another one is created inside.
    pub const NEW: u64 = 0;
    /// Its values, or who can use it.
    pub const CONTENT: u64 = 1;
    /// It is deleted.
    pub const WHOLE: u64 = 2;
}

impl Claim {
    /// All those of a key, when they are in order.
    pub fn of_key(key: u64) -> core::ops::RangeInclusive<Self> {
        let [first, last] = [0, u64::MAX].map(|end| Self {
            key,
            kind: end,
            name: end,
        });
        first..=last
    }

    /// Whether both create the same key: only the first one can.
    pub fn is_same_new(&self, other: &Self) -> bool {
        self.kind == claim::NEW && self == other
    }

    /// Whether what one does changes what the other had found.
    pub fn disturbs(&self, other: &Self) -> bool {
        let is_any = |kind: u64| self.kind == kind || other.kind == kind;
        let are_contents = self.kind == claim::CONTENT && other.kind == claim::CONTENT;
        self.key == other.key && (is_any(claim::WHOLE) || are_contents)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims() {
        let one = |kind, key, name| Claim { kind, key, name };
        let (new, content, whole) = (claim::NEW, claim::CONTENT, claim::WHOLE);
        assert!(one(new, 1, 5).is_same_new(&one(new, 1, 5)));
        assert!(!one(new, 1, 5).is_same_new(&one(new, 1, 6)));
        assert!(!one(content, 1, 0).is_same_new(&one(content, 1, 0)));
        assert!(one(content, 1, 0).disturbs(&one(content, 1, 0)));
        assert!(!one(content, 1, 0).disturbs(&one(content, 2, 0)));
        // A new key inside does not change the values of the one that has it.
        assert!(!one(new, 1, 5).disturbs(&one(content, 1, 0)));
        assert!(!one(new, 1, 5).disturbs(&one(new, 1, 6)));
        for other in [one(new, 1, 5), one(content, 1, 0), one(whole, 1, 0)] {
            assert!(one(whole, 1, 0).disturbs(&other) && other.disturbs(&one(whole, 1, 0)));
        }
    }
}

/// What can be read and changed whole.
pub mod text {
    pub const DESCRIPTION: u32 = 0;
    /// What a participant wants to remember.
    pub const RECOVERY: u32 = 1;
    /// The identifiers of the participants of a transaction, each one with that of its manager.
    pub const ENLISTMENTS: u32 = 2;
    /// The one that leads the others, likewise.
    pub const SUPERIOR: u32 = 3;
    /// The identifier of a protocol and what is known of it.
    pub const PROTOCOL: u32 = 4;
}

pub mod action {
    pub const COMMIT: u32 = 0;
    pub const ROLLBACK: u32 = 1;
    /// The changes in the registry are already written. The value is zero if they could not be.
    pub const WRITTEN: u32 = 2;
    pub const SET_ISOLATION: u32 = 3;
    /// In milliseconds, or zero for never.
    pub const SET_TIMEOUT: u32 = 4;

    /// From here on, what participants answer.
    pub const PRE_PREPARED: u32 = 16;
    pub const PREPARED: u32 = 17;
    pub const COMMITTED: u32 = 18;
    pub const ROLLED_BACK: u32 = 19;
    pub const READ_ONLY: u32 = 20;
    pub const NO_SINGLE_PHASE: u32 = 21;
    pub const REFUSE: u32 = 22;
    /// Its key is another one, and it wants to hear again what it has not answered.
    pub const RECOVER: u32 = 23;

    /// And what the one that leads asks for.
    pub const PRE_PREPARE: u32 = 32;
    pub const PREPARE: u32 = 33;
    pub const COMMIT_ALL: u32 = 34;
}

/// `TRANSACTION_NOTIFY_*`
pub mod notice {
    pub const PRE_PREPARE: u32 = 0x1;
    pub const PREPARE: u32 = 0x2;
    pub const COMMIT: u32 = 0x4;
    pub const ROLLBACK: u32 = 0x8;
    pub const PRE_PREPARE_COMPLETE: u32 = 0x10;
    pub const PREPARE_COMPLETE: u32 = 0x20;
    pub const COMMIT_COMPLETE: u32 = 0x40;
    pub const ROLLBACK_COMPLETE: u32 = 0x80;
    pub const SINGLE_PHASE_COMMIT: u32 = 0x200;
    pub const COMMIT_REQUEST: u32 = 0x400_0000;
}

/// At which point a transaction is.
pub mod point {
    pub const ACTIVE: u32 = 0;
    pub const PRE_PREPARING: u32 = 1;
    pub const PRE_PREPARED: u32 = 2;
    pub const PREPARING: u32 = 3;
    pub const PREPARED: u32 = 4;
    /// The program that commits it has to write its changes.
    pub const WRITING: u32 = 5;
    pub const SINGLE_PHASE: u32 = 6;
    pub const COMMITTING: u32 = 7;
    pub const COMMITTED: u32 = 8;
    pub const ROLLING_BACK: u32 = 9;
    pub const ROLLED_BACK: u32 = 10;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct New {
    /// One of the types of `nt::object`.
    pub kind: u32,
    pub access: u32,
    /// `OBJECT_ATTRIBUTES`, or zero.
    pub attributes: u64,
    /// If it is all zeros, a new one is given to it. When opening, the name is used.
    pub id: Guid,
    /// The manager that it belongs to, or zero.
    pub parent: u64,
    /// The transaction that an enlistment takes part in.
    pub transaction: u64,
    /// What a participant wants to know, and what it is told with it.
    pub mask: u32,
    pub is_superior: u32,
    pub key: u64,
    pub isolation: [u32; 2],
    pub timeout: u64,
}

/// What each type does not have is zero.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Facts {
    pub id: Guid,
    /// Of an enlistment.
    pub transaction: Guid,
    pub manager: Guid,
    pub point: u32,
    /// How many changes of the registry it carries, and the lowest level of who made them.
    pub changes: u32,
    pub level: u32,
    /// The last part of the identifier of the account that has made them, which is only one. Zero if
    /// it is not of this computer.
    pub account: u32,
    pub isolation: [u32; 2],
    pub timeout: u64,
    pub clock: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Notice {
    pub key: u64,
    pub what: u32,
    pub fill: u32,
    pub clock: u64,
}

/// Those of `0x…019…` and the Win32 errors that they are: the first of each one and how many follow.
const ERRORS: [(u16, u32, u16); 23] = [
    (0x01, 6800, 1),
    (0x02, 6700, 2),
    (0x04, 6706, 1),
    (0x05, 6801, 2),
    (0x07, 6708, 1),
    (0x08, 6803, 1),
    (0x0A, 6805, 2),
    (0x0C, 6814, 1),
    (0x0F, 6710, 3),
    (0x12, 6709, 1),
    (0x13, 6702, 4),
    (0x17, 6713, 2),
    (0x19, 6833, 1),
    (0x21, 6807, 6),
    (0x28, 6815, 2),
    (0x30, 6817, 16),
    (0x40, 6834, 9),
    (0x49, 6844, 5),
    (0x4E, 6715, 8),
    (0x56, 6850, 1),
    (0x57, 6723, 2),
    (0x59, 6852, 2),
    (0x5B, 6726, 5),
];

pub fn error_of(status: Status) -> Option<u32> {
    if status.0 >> 16 & 0xFFF != 0x19 {
        return None;
    }
    let low = status.0 as u16;
    let found = ERRORS
        .iter()
        .find(|(first, _, count)| (*first..first + count).contains(&low))?;
    Some(found.1 + (low - found.0) as u32)
}

pub fn status_of(error: u32) -> Option<Status> {
    let is_in = |one: &&(u16, u32, u16)| (one.1..one.1 + one.2 as u32).contains(&error);
    let found = ERRORS.iter().find(is_in)?;
    Some(Status(0xC019_0000 | (found.0 as u32 + error - found.1)))
}
