//! Notices of changes (WNF): what `ntdll` and the kernel say to each other. Microsoft does not
//! describe them. What is here comes from the headers of System Informer and from the public work
//! of Alex Ionescu and Gabrielle Viala.

pub type Guid = [u8; 16];

pub mod operation {
    /// The name that it gets, and `New`.
    pub const CREATE: u32 = 0;
    /// The name.
    pub const DELETE: u32 = 1;
    /// The name, `Data`, and the stamp that it has to have or `ANY_STAMP`.
    pub const UPDATE: u32 = 2;
    /// The name.
    pub const DELETE_DATA: u32 = 3;
    /// The name, `Data`, where its stamp goes and where its size goes.
    pub const QUERY: u32 = 4;
    /// The name, a `question` and where the answer goes.
    pub const ASK: u32 = 5;
    /// The name, the last stamp that has been seen, and where the number of the subscription goes.
    pub const SUBSCRIBE: u32 = 6;
    /// The name.
    pub const UNSUBSCRIBE: u32 = 7;
    /// The subscription that has been dealt with or 0, how it went, where the `Delivery` and its
    /// data go, and how much fits.
    pub const NEXT: u32 = 8;
    /// The event that is set when there is something to deliver.
    pub const SET_EVENT: u32 = 9;
}

/// `WNF_STATE_NAME_INFORMATION`.
pub mod question {
    pub const EXISTS: u32 = 0;
    pub const HAS_SUBSCRIBERS: u32 = 1;
    pub const IS_QUIET: u32 = 2;
}

/// `WNF_STATE_NAME_LIFETIME`.
pub mod lifetime {
    pub const WELL_KNOWN: u32 = 0;
    pub const PERMANENT: u32 = 1;
    pub const PERSISTENT: u32 = 2;
    pub const TEMPORARY: u32 = 3;
}

/// `WNF_DATA_SCOPE`.
pub mod scope {
    pub const SYSTEM: u32 = 0;
    pub const SESSION: u32 = 1;
    pub const USER: u32 = 2;
    pub const PROCESS: u32 = 3;
    pub const PHYSICAL_MACHINE: u32 = 5;
}

pub const ANY_STAMP: u64 = u64::MAX;
/// Of the data of a name.
pub const LARGEST: u32 = 0x1000;
/// `EventMask`: that there is new data.
pub const DATA_CHANGED: u32 = 1;

/// Names of Windows that mean something here.
pub mod known {
    /// `WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED`: 0 without «Do not disturb», 1 with only what
    /// has priority and 2 with only alarms.
    pub const QUIET_HOURS: u64 = 0x0D83_063E_A3BF_1C75;
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct New {
    pub lifetime: u32,
    pub scope: u32,
    pub largest: u32,
    pub is_kept: u32,
    /// A `Guid`, or 0.
    pub type_id: u64,
    pub descriptor: u64,
}

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Data {
    pub at: u64,
    pub size: u32,
    pub unused: u32,
    pub type_id: u64,
}

/// `WNF_DELIVERY_DESCRIPTOR`. The data goes after it.
#[derive(Clone, Copy, Default, Debug)]
#[repr(C)]
pub struct Delivery {
    pub subscription: u64,
    pub name: u64,
    pub stamp: u32,
    pub size: u32,
    pub mask: u32,
    pub type_id: Guid,
    pub data_at: u32,
}

/// What a name says about itself once the key is taken off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Name {
    pub lifetime: u32,
    pub scope: u32,
    pub is_kept: bool,
    pub number: u32,
}

const KEY: u64 = 0x41C6_4E6D_A3BC_0074;
const VERSION: u64 = 1;
/// How many different numbers there are.
pub const NUMBERS: u32 = 1 << 21;

impl Name {
    pub fn read(name: u64) -> Option<Self> {
        let bits = name ^ KEY;
        let scope = (bits >> 6 & 0xF) as u32;
        (bits & 0xF == VERSION && scope <= scope::PHYSICAL_MACHINE).then_some(Self {
            lifetime: (bits >> 4 & 3) as u32,
            scope,
            is_kept: bits >> 10 & 1 != 0,
            number: (bits >> 11) as u32 & (NUMBERS - 1),
        })
    }

    pub fn write(&self) -> u64 {
        let bits = VERSION
            | u64::from(self.lifetime) << 4
            | u64::from(self.scope) << 6
            | u64::from(self.is_kept) << 10
            | u64::from(self.number) << 11;
        bits ^ KEY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let name = Name {
            lifetime: lifetime::TEMPORARY,
            scope: 4,
            is_kept: false,
            number: 1234,
        };
        assert_eq!(Name::read(name.write()), Some(name));
        let quiet = Name::read(known::QUIET_HOURS).unwrap();
        assert_eq!(quiet.lifetime, lifetime::WELL_KNOWN);
        assert_eq!(Name::read(0), None);
        assert_eq!(size_of::<Delivery>(), 48);
    }
}
