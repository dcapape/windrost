//! What the kernel and `lanman.exe` say to each other about the folders of other computers. The
//! kernel does not speak SMB: each thing that a program does with one of those files waits in a
//! queue, and the program takes it, does it and answers.
//!
//! And what the other programs ask `lanman.exe` for: which folders of others are used, and which
//! ones of this computer are shared.

/// What `REDIRECTOR_CONTROL` does. Only for administrators, and all but the first, only for
/// whoever is answering.
pub mod control {
    /// (*request, size, *needed). Waits for the next request. Whoever asks for the first one is
    /// the one that answers from then on, until it ends.
    pub const NEXT: u32 = 0;
    /// (number, status, *answer, size). `NOT_FOUND` if nobody is waiting for it any more.
    pub const REPLY: u32 = 1;
    /// (letter or 0, root, *`\server\share`). Without a letter, for the paths with both names.
    pub const ATTACH: u32 = 2;
    /// (letter or 0, root, whether it matters that it is in use).
    pub const DETACH: u32 = 3;
}

/// What is asked for. Texts are in UTF-8.
pub mod operation {
    /// The text is `server\share`; the answer, its root.
    pub const CONNECT: u32 = 1;
    /// (flags, attributes), and the path. `Opened` comes back.
    pub const CREATE: u32 = 2;
    /// Nobody waits for the answer.
    pub const CLOSE: u32 = 3;
    pub const FLUSH: u32 = 4;
    /// (where, how much).
    pub const READ: u32 = 5;
    /// (where), and what. How much has been written comes back.
    pub const WRITE: u32 = 6;
    /// The names of the folder: an `Info`, the size of the name and the name, one after another.
    pub const LIST: u32 = 7;
    /// `Info` comes back.
    pub const INFO: u32 = 8;
    /// (attributes, created, modified). A zero keeps what there is. `Info` comes back.
    pub const SET_INFO: u32 = 9;
    /// (size).
    pub const SET_SIZE: u32 = 10;
    /// `Space` comes back, and then the name of the volume.
    pub const SPACE: u32 = 11;
    /// (whether it is a folder), and the path.
    pub const REMOVE: u32 = 12;
    /// (whether it is a folder, whether it replaces what there is), and both paths with a null
    /// between them.
    pub const RENAME: u32 = 13;
}

/// How something is opened, with the bits that VirtualBox uses for the same thing.
pub mod flag {
    pub const LOOK_UP: u32 = 1;
    pub const DIRECTORY: u32 = 4;
    pub const FAIL_IF_EXISTS: u32 = 0x10;
    pub const OVERWRITE_IF_EXISTS: u32 = 0x30;
    pub const FAIL_IF_NEW: u32 = 0x100;
    pub const READ: u32 = 0x1000;
    pub const WRITE: u32 = 0x2000;
    pub const READ_ATTRIBUTES: u32 = 0x1_0000;
    pub const WRITE_ATTRIBUTES: u32 = 0x2_0000;
    pub const DENY_READ: u32 = 0x4000;
    pub const DENY_WRITE: u32 = 0x8000;
}

/// What has happened when opening something.
pub mod outcome {
    pub const NO_PATH: u32 = 1;
    pub const NO_FILE: u32 = 2;
    pub const EXISTS: u32 = 3;
    pub const CREATED: u32 = 4;
    pub const REPLACED: u32 = 5;
}

/// The most that is read or written at a time.
pub const MOST_DATA: usize = 1 << 20;

/// What a request starts with. Its data goes next.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Request {
    /// Zero if nobody waits for the answer.
    pub number: u64,
    pub operation: u32,
    pub root: u32,
    pub handle: u64,
    pub values: [u64; 3],
    pub size: u64,
}

/// What is known about a file. The dates count from 1601.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Info {
    pub attributes: u64,
    pub size: u64,
    pub created: i64,
    pub modified: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Opened {
    /// Only if it exists in the end and it was not only looked at.
    pub handle: u64,
    pub outcome: u64,
    pub info: Info,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Space {
    pub total: u64,
    pub free: u64,
    pub unit: u32,
    pub sector: u32,
    pub serial: u32,
    pub reserved: u32,
}

/// Structures that are sent as they are.
///
/// # Safety
///
/// Only integers, and without gaps between them.
pub unsafe trait Plain: Copy + Default {
    fn bytes(&self) -> &[u8] {
        // SAFETY: whoever implements it guarantees that it has no gaps.
        unsafe { core::slice::from_raw_parts((&raw const *self).cast(), size_of::<Self>()) }
    }

    /// The structure, and what comes after it.
    fn split(data: &[u8]) -> Option<(Self, &[u8])> {
        let (own, rest) = data.split_at_checked(size_of::<Self>())?;
        // SAFETY: that much has been checked, and any integer is valid.
        Some((
            unsafe { own.as_ptr().cast::<Self>().read_unaligned() },
            rest,
        ))
    }
}

// SAFETY: they are made of integers, each one in its place.
unsafe impl Plain for Request {}
// SAFETY: as above.
unsafe impl Plain for Info {}
// SAFETY: as above.
unsafe impl Plain for Opened {}
// SAFETY: as above.
unsafe impl Plain for Space {}
// SAFETY: as above.
unsafe impl Plain for u64 {}

/// What the libraries say to each other with, for the folders of others.
pub const WORKSTATION_PIPE: &str = r"protectedprefix\mi-os\workstation";
/// And for those that this computer shares.
pub const SERVER_PIPE: &str = r"protectedprefix\mi-os\server";

/// What the first pipe is asked for. Each request starts with one of these. The errors are those of
/// Win32.
pub mod workstation {
    /// (letter or nothing, `\\server\share`, whether it says who it is, user, password, options).
    /// The letter comes back.
    pub const ADD: u64 = 1;
    /// (letter or `\\server\share`, whether what is in use matters, whether it is forgotten).
    pub const CANCEL: u64 = 2;
    /// For each one: letter, `\\server\share`, user, state, whether it is remembered, and how many
    /// times it has been asked for.
    pub const LIST: u64 = 3;
    /// (server). For each folder: name, kind and comment.
    pub const SHARES: u64 = 4;

    // Options.
    /// It is there again the next time.
    pub const REMEMBER: u32 = 1;
    /// And so is the password.
    pub const SAVE_PASSWORD: u32 = 2;
    /// Any letter that is free.
    pub const ANY_LETTER: u32 = 4;

    // States: `USE_OK`, `USE_DISCONN` and `USE_NETERR`.
    pub const OK: u64 = 0;
    pub const DISCONNECTED: u64 = 2;
}

/// What the second one is asked for. Only administrators change anything.
pub mod server {
    /// For each one: name, folder, comment and who can use it, which is a descriptor.
    pub const LIST: u64 = 1;
    /// (name, folder, comment, who can use it). Nothing is that everybody can read it.
    pub const ADD: u64 = 2;
    /// (name).
    pub const REMOVE: u64 = 3;
    /// (name, whether there is a comment, comment, who can use it, which with nothing stays).
    pub const CHANGE: u64 = 4;
    /// (user, password). Without a password, nobody can come in with that name.
    pub const SET_PASSWORD: u64 = 5;
    /// (user). Whether it has one.
    pub const HAS_PASSWORD: u64 = 6;
}
