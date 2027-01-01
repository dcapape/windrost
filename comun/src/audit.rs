//! What the kernel tells `services.exe` to note in the security log, because the list of a file
//! asks for it (its `SACL`). Each one is a `redirector::Request`: the kind is its operation, what
//! was opened goes in `handle`, and its values are the process, the rights and the level of who did
//! it. In `root`, whether it is a folder. As data, the program and the path, with a null between
//! them.
//!
//! The registry does not go through the kernel: `kernel32` tells it (see `registry/noted.rs` there),
//! and it comes with the rest. After the program goes what it says, in parts: the key, what it was
//! (`noted`), the handle, the rights and, if a value has changed, its name, what it was and what it
//! is. Each of the two: whether there is one, its type and its text.

/// What has happened.
pub mod kind {
    /// It has been opened with those rights.
    pub const USED: u32 = 1;
    /// It could not be.
    pub const DENIED: u32 = 2;
    pub const DELETED: u32 = 3;
    /// Nobody took so many, and the first value says how many were lost.
    pub const LOST: u32 = 4;
    /// Something about a key.
    pub const KEY: u32 = 5;
}

/// What has been done with a key.
pub mod noted {
    pub const USED: u64 = 1;
    pub const DENIED: u64 = 2;
    pub const CHANGED: u64 = 3;
}

/// The most that is told about a key.
pub const LARGEST_KEY_NOTE: usize = 64 << 10;

/// Where it is said what is noted: a key with a number for each category, with these bits.
pub const POLICY_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Lsa\Audit";
pub const FILES: &str = "FileSystem";
pub const KEYS: &str = "Registry";
pub const HANDLES: &str = "HandleManipulation";
/// The values of that key, in the order in which they are asked for and said.
pub const CHOSEN: [&str; 3] = [FILES, KEYS, HANDLES];

/// What is chosen for each one of `CHOSEN`.
pub type Policy = [u32; CHOSEN.len()];

/// The place of one of them.
pub fn place(name: &str) -> usize {
    CHOSEN.iter().position(|one| *one == name).unwrap_or(0)
}
pub const SUCCESS: u32 = 1;
pub const FAILURE: u32 = 2;

/// Who decides whether something is noted.
#[derive(Clone, Copy, PartialEq)]
pub enum Noted {
    /// Windrost never writes these.
    Never,
    /// Always, with these bits.
    Always(u32),
    /// What is chosen, which is what this value of `POLICY_KEY` has.
    Chosen(&'static str),
}

pub struct Subcategory {
    pub name: &'static str,
    /// The only thing that changes from one GUID to another.
    pub number: u8,
    pub noted: Noted,
}

pub struct Category {
    pub name: &'static str,
    pub all: &'static [Subcategory],
}

const fn one(name: &'static str, number: u8, noted: Noted) -> Subcategory {
    Subcategory {
        name,
        number,
        noted,
    }
}

const fn never(name: &'static str, number: u8) -> Subcategory {
    one(name, number, Noted::Never)
}

/// `{0CCE92xx-69AE-11D9-BED3-505054503030}`, as it is in memory.
pub fn guid(number: u8) -> [u8; 16] {
    let mut guid = [
        0, 0x92, 0xCE, 0x0C, 0xAE, 0x69, 0xD9, 0x11, 0xBE, 0xD3, 0x50, 0x50, 0x54, 0x50, 0x30, 0x30,
    ];
    guid[0] = number;
    guid
}

/// That of the category in that place: `{699798xx-797A-11D9-BED3-505054503030}`.
pub fn category_guid(at: usize) -> [u8; 16] {
    let mut guid = guid(0x48 + at as u8);
    [guid[1], guid[2], guid[3], guid[4], guid[5]] = [0x98, 0x97, 0x69, 0x7A, 0x79];
    guid
}

/// The subcategory with that GUID, and the place of its category.
pub fn find(guid: &[u8; 16]) -> Option<(usize, &'static Subcategory)> {
    let mut all = CATEGORIES
        .iter()
        .enumerate()
        .flat_map(|(at, category)| category.all.iter().map(move |one| (at, one)));
    all.find(|(_, one)| self::guid(one.number) == *guid)
}

/// In the order of `POLICY_AUDIT_EVENT_TYPE`, with the names of Windows.
pub const CATEGORIES: [Category; 9] = [
    Category {
        name: "System",
        all: &[
            never("Security State Change", 0x10),
            never("Security System Extension", 0x11),
            never("System Integrity", 0x12),
            never("IPsec Driver", 0x13),
            never("Other System Events", 0x14),
        ],
    },
    Category {
        name: "Logon/Logoff",
        all: &[
            never("Logon", 0x15),
            never("Logoff", 0x16),
            never("Account Lockout", 0x17),
            never("IPsec Main Mode", 0x18),
            never("IPsec Quick Mode", 0x19),
            never("IPsec Extended Mode", 0x1A),
            never("Special Logon", 0x1B),
            one("Other Logon/Logoff Events", 0x1C, Noted::Always(SUCCESS)),
            never("Network Policy Server", 0x43),
            never("User / Device Claims", 0x47),
            never("Group Membership", 0x49),
        ],
    },
    Category {
        name: "Object Access",
        all: &[
            one("File System", 0x1D, Noted::Chosen(FILES)),
            one("Registry", 0x1E, Noted::Chosen(KEYS)),
            never("Kernel Object", 0x1F),
            never("SAM", 0x20),
            never("Certification Services", 0x21),
            never("Application Generated", 0x22),
            // Without it, Windows does not note what could not be opened, whatever the two first say.
            one("Handle Manipulation", 0x23, Noted::Chosen(HANDLES)),
            never("File Share", 0x24),
            never("Filtering Platform Packet Drop", 0x25),
            never("Filtering Platform Connection", 0x26),
            one(
                "Other Object Access Events",
                0x27,
                Noted::Always(SUCCESS | FAILURE),
            ),
            never("Detailed File Share", 0x44),
            never("Removable Storage", 0x45),
            never("Central Policy Staging", 0x46),
        ],
    },
    Category {
        name: "Privilege Use",
        all: &[
            one(
                "Sensitive Privilege Use",
                0x28,
                Noted::Always(SUCCESS | FAILURE),
            ),
            never("Non Sensitive Privilege Use", 0x29),
            never("Other Privilege Use Events", 0x2A),
        ],
    },
    Category {
        name: "Detailed Tracking",
        all: &[
            never("Process Creation", 0x2B),
            never("Process Termination", 0x2C),
            never("DPAPI Activity", 0x2D),
            never("RPC Events", 0x2E),
            never("Plug and Play Events", 0x48),
            never("Token Right Adjusted Events", 0x4A),
        ],
    },
    Category {
        name: "Policy Change",
        all: &[
            one("Audit Policy Change", 0x2F, Noted::Always(SUCCESS)),
            never("Authentication Policy Change", 0x30),
            never("Authorization Policy Change", 0x31),
            never("MPSSVC Rule-Level Policy Change", 0x32),
            never("Filtering Platform Policy Change", 0x33),
            never("Other Policy Change Events", 0x34),
        ],
    },
    Category {
        name: "Account Management",
        all: &[
            never("User Account Management", 0x35),
            never("Computer Account Management", 0x36),
            never("Security Group Management", 0x37),
            never("Distribution Group Management", 0x38),
            never("Application Group Management", 0x39),
            never("Other Account Management Events", 0x3A),
        ],
    },
    Category {
        name: "DS Access",
        all: &[
            never("Directory Service Access", 0x3B),
            never("Directory Service Changes", 0x3C),
            never("Directory Service Replication", 0x3D),
            never("Detailed Directory Service Replication", 0x3E),
        ],
    },
    Category {
        name: "Account Logon",
        all: &[
            never("Credential Validation", 0x3F),
            never("Kerberos Service Ticket Operations", 0x40),
            never("Other Account Logon Events", 0x41),
            never("Kerberos Authentication Service", 0x42),
        ],
    },
];
