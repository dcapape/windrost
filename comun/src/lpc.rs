//! Ports, which programs use to send each other messages: what `ntdll` asks of the kernel for LPC
//! and ALPC.

use crate::nt::ClientId;

/// `PORT_MESSAGE`. The data comes after it.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Header {
    /// Bytes of data, and with this header.
    pub data: u16,
    pub total: u16,
    /// One of `kind`.
    pub kind: u16,
    /// Where the list of pieces of memory of whoever sends it is, or zero.
    pub pieces: u16,
    pub who: [u64; 2],
    pub id: u32,
    pub fill: u32,
    /// Size of the view of the client in a connection request; otherwise, the number of a call.
    pub view: u64,
}

impl Header {
    pub const SIZE: usize = size_of::<Self>();

    pub fn client(&self) -> ClientId {
        ClientId {
            process: self.who[0],
            thread: self.who[1],
        }
    }
}

pub mod kind {
    pub const REQUEST: u16 = 1;
    pub const REPLY: u16 = 2;
    pub const DATAGRAM: u16 = 3;
    pub const PORT_CLOSED: u16 = 5;
    pub const CLIENT_DIED: u16 = 6;
    pub const CONNECTION: u16 = 10;
    /// The answer to whoever connects without waiting.
    pub const CONNECTION_REPLY: u16 = 11;
    /// Whoever sent it has taken it back, or has left. It has no data.
    pub const CANCELED: u16 = 12;
    /// The message stays in the kernel until it is answered.
    pub const IS_HELD: u16 = 0x2000;
    /// The bits above are options.
    pub const MASK: u16 = 0xFF;
}

/// What `PORT_CONTROL` does: (operation, port, *structure).
pub mod operation {
    /// Instead of the port, where its handle goes: `Connect`.
    pub const CONNECT: u32 = 0;
    /// Likewise: `Accept`.
    pub const ACCEPT: u32 = 1;
    /// The client can go on.
    pub const COMPLETE: u32 = 2;
    /// `Exchange`
    pub const EXCHANGE: u32 = 3;
    /// `Piece`
    pub const COPY: u32 = 4;
    /// Instead of the structure, the number of the message.
    pub const IMPERSONATE: u32 = 5;
    pub const DISCONNECT: u32 = 6;
    /// The thread that calls it tells this port when it ends.
    pub const TELL_END: u32 = 7;
    /// `Known`
    pub const QUERY: u32 = 8;
    /// `Section`
    pub const CREATE_SECTION: u32 = 9;
    /// Instead of the structure, its number.
    pub const DELETE_SECTION: u32 = 10;
    /// `attribute::View`
    pub const CREATE_VIEW: u32 = 11;
    /// Instead of the structure, where it is.
    pub const DELETE_VIEW: u32 = 12;
    /// Instead of the structure, the number of the message.
    pub const CANCEL: u32 = 13;
    /// `Claim`
    pub const CLAIM: u32 = 14;
    /// `Sender`
    pub const OPEN_SENDER: u32 = 15;
    /// `attribute::Security`
    pub const CREATE_SECURITY: u32 = 16;
    /// Instead of the structure, its number.
    pub const DELETE_SECURITY: u32 = 17;
    pub const REVOKE_SECURITY: u32 = 18;
    /// `Associate`
    pub const ASSOCIATE: u32 = 19;
    /// `Options`
    pub const SET_OPTIONS: u32 = 20;
    /// `MessageKnown`
    pub const QUERY_MESSAGE: u32 = 21;
}

/// `ALPC_PORT_ATTRIBUTES`: what a port allows. A zero in a size is no limit.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Options {
    pub flags: u32,
    /// `SECURITY_QUALITY_OF_SERVICE`
    pub quality: [u32; 3],
    /// The largest message, with its header.
    pub largest: u64,
    pub bandwidth: u64,
    pub pool: u64,
    pub section: u64,
    pub view: u64,
    pub all_sections: u64,
    /// What handles can arrive: those of `code`.
    pub types: u32,
    pub fill: u32,
}

const _: () = assert!(size_of::<Options>() == 72);

impl Options {
    /// The one of the old functions.
    pub const IS_OLD: u32 = 0x1000;
    pub const ALLOWS_IMPERSONATION: u32 = 0x1_0000;
    pub const ALLOWS_HANDLES: u32 = 0x8_0000;
    /// The handles are not given until they are asked for, and there may be several.
    pub const ALLOWS_SEVERAL: u32 = 0x200_0000;

    /// How far whoever gets the messages can act on behalf of whoever sends them: 2 or more.
    pub fn impersonation(&self) -> u32 {
        match self.flags & Self::ALLOWS_IMPERSONATION {
            0 => 0,
            _ => self.quality[1],
        }
    }
}

/// The types of the handles that messages carry.
pub mod code {
    pub const FILE: u32 = 0x1;
    pub const THREAD: u32 = 0x4;
    pub const SEMAPHORE: u32 = 0x8;
    pub const EVENT: u32 = 0x10;
    pub const PROCESS: u32 = 0x20;
    pub const MUTEX: u32 = 0x40;
    pub const SECTION: u32 = 0x80;
    pub const TOKEN: u32 = 0x200;
    pub const JOB: u32 = 0x800;
}

/// What travels with a message besides its data: `ALPC_MESSAGE_ATTRIBUTES`. First, two numbers:
/// which ones there is room for and which ones there are. Then the room for each one, from the
/// highest bit down.
pub mod attribute {
    pub const SECURITY: u32 = 0x8000_0000;
    pub const VIEW: u32 = 0x4000_0000;
    pub const CONTEXT: u32 = 0x2000_0000;
    pub const HANDLE: u32 = 0x1000_0000;
    pub const TOKEN: u32 = 0x800_0000;
    pub const DIRECT: u32 = 0x400_0000;
    pub const ON_BEHALF: u32 = 0x200_0000;

    const SIZES: [u32; 7] = [24, 32, 32, 24, 24, 8, 8];
    const HEADER: u32 = 8;

    fn chosen(flags: u32) -> impl Iterator<Item = (u32, u32)> {
        let all = SIZES.iter().enumerate();
        all.map(|(at, &size)| (1 << (31 - at), size))
            .filter(move |(bit, _)| flags & bit != 0)
    }

    pub fn size_of_all(flags: u32) -> u32 {
        HEADER + chosen(flags).map(|(_, size)| size).sum::<u32>()
    }

    /// Where one goes, if there is room for it.
    pub fn place(room: u32, flag: u32) -> Option<u32> {
        if !flag.is_power_of_two() || room & flag == 0 {
            return None;
        }
        let before = chosen(room).take_while(|&(bit, _)| bit != flag);
        Some(HEADER + before.map(|(_, size)| size).sum::<u32>())
    }

    /// `ALPC_SECURITY_ATTR`
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Security {
        pub flags: u32,
        pub fill: u32,
        /// `SECURITY_QUALITY_OF_SERVICE`
        pub quality: u64,
        pub handle: u64,
    }

    impl Security {
        pub const CREATES: u32 = 0x2_0000;
    }

    /// `ALPC_DATA_VIEW_ATTR`
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct View {
        pub flags: u32,
        pub fill: u32,
        pub section: u64,
        pub base: u64,
        pub size: u64,
    }

    impl View {
        /// That of the message that is answered goes away.
        pub const REMOVES_OLD: u32 = 0x1_0000;
        /// Whoever sends it no longer has it.
        pub const LEAVES: u32 = 0x2_0000;
        /// Nobody can change it any more.
        pub const IS_SECURE: u32 = 0x4_0000;
    }

    /// `ALPC_CONTEXT_ATTR`
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Context {
        pub port: u64,
        pub message: u64,
        pub sequence: u32,
        pub id: u32,
        pub callback: u32,
        pub fill: u32,
    }

    /// `ALPC_HANDLE_ATTR`
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Handle {
        pub flags: u32,
        pub fill: u32,
        /// Or the address of a list of `Listed`.
        pub handle: u64,
        /// Its type, or how many there are.
        pub kind: u32,
        pub access: u32,
    }

    impl Handle {
        pub const SAME_ACCESS: u32 = 0x1_0000;
        pub const SAME_ATTRIBUTES: u32 = 0x2_0000;
        pub const IS_LIST: u32 = 0x4_0000;
        pub const INHERITS: u32 = 0x8_0000;
    }

    /// `ALPC_HANDLE_ATTR32`
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Listed {
        pub flags: u32,
        pub handle: u32,
        pub kind: u32,
        pub access: u32,
    }

    /// `ALPC_TOKEN_ATTR`
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Token {
        pub id: u64,
        pub session: u64,
        pub modified: u64,
    }

    const _: () = {
        assert!(size_of::<Security>() == SIZES[0] as usize);
        assert!(size_of::<View>() == SIZES[1] as usize);
        assert!(size_of::<Context>() == SIZES[2] as usize);
        assert!(size_of::<Handle>() == SIZES[3] as usize);
        assert!(size_of::<Token>() == SIZES[4] as usize);
    };
}

/// Part of a section that both ends see.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct View {
    /// Of whoever puts it, or zero.
    pub section: u64,
    pub offset: u64,
    pub size: u64,
    /// Where it is in the program that asks, and in the other one.
    pub base: u64,
    pub other_base: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Connect {
    /// `UNICODE_STRING`, or zero if it is in `attributes`.
    pub name: u64,
    /// `OBJECT_ATTRIBUTES`
    pub attributes: u64,
    /// `Options` of the new port, or zero for those of the server.
    pub options: u64,
    /// `attribute`, with what goes and with what comes.
    pub sent: u64,
    pub received: u64,
    /// It does not wait for the answer, which will be a message.
    pub is_asynchronous: u32,
    /// The number of the request, when it has been answered.
    pub id: u32,
    pub data: u64,
    /// How much it says, and then how much the other one says.
    pub size: u32,
    pub room: u32,
    /// The address of an interval, or zero to wait forever.
    pub timeout: u64,
    pub view: View,
    /// Of the server.
    pub other_view: View,
    pub largest: u32,
    /// Who has to have the port: anyone, the system or a user.
    pub server: u32,
    pub context: u64,
}

impl Connect {
    pub const ANYONE: u32 = 0;
    pub const SYSTEM: u32 = 1;
    pub const USER: u32 = 2;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Accept {
    pub id: u32,
    pub is_accepted: u8,
    /// The client goes on without waiting for `COMPLETE`.
    pub is_complete: u8,
    pub fill: u16,
    pub context: u64,
    pub data: u64,
    pub size: u32,
    pub fill_two: u32,
    /// `Options`, or zero for those of the port.
    pub options: u64,
    /// `attribute`
    pub sent: u64,
    pub view: View,
    /// Of the client.
    pub other_view: View,
}

/// Sends, waits or both.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Exchange {
    /// `REPLY` and those that follow.
    pub flags: u32,
    /// Bytes, with the header, that fit in `received`. Then, how many there were.
    pub room: u32,
    pub sent: u64,
    pub received: u64,
    pub timeout: u64,
    /// `attribute`, or zero.
    pub sent_attributes: u64,
    pub received_attributes: u64,
    /// What the server gave to whoever it comes from.
    pub context: u64,
    pub sequence: u32,
    pub fill: u32,
}

impl Exchange {
    /// What is sent answers a message.
    pub const REPLY: u32 = 1;
    /// What is sent expects an answer, which is what is received.
    pub const REQUEST: u32 = 2;
    /// What is sent expects nothing.
    pub const DATAGRAM: u32 = 4;
    /// What is sent will be answered with another message.
    pub const ASYNC: u32 = 0x10;
    /// Then it waits for the next message.
    pub const RECEIVE: u32 = 8;
    /// With what travels in the attributes.
    pub const IS_NEW: u32 = 0x20;
    /// The wait can be interrupted.
    pub const IS_ALERTABLE: u32 = 0x40;
}

/// Memory of whoever sent a message, who has said in it which one can be touched.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Piece {
    pub id: u32,
    pub is_write: u32,
    pub index: u32,
    pub fill: u32,
    pub own: u64,
    /// Then, how much has been copied.
    pub size: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Known {
    pub context: u64,
    pub sequence: u32,
    pub is_connected: u32,
    pub flags: u32,
    /// The process at the other end, or zero.
    pub other: u32,
}

/// Memory to share views of it.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Section {
    /// One that there already is, or zero.
    pub handle: u64,
    pub is_secure: u32,
    pub fill: u32,
    /// What is wanted, and what there is.
    pub size: u64,
    pub id: u64,
}

/// `ALPC_MESSAGE_HANDLE_INFORMATION`, after the number of the message.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Claim {
    pub id: u32,
    pub index: u32,
    pub flags: u32,
    pub handle: u32,
    pub kind: u32,
    pub access: u32,
}

/// The process or the thread that has sent a message.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Sender {
    pub id: u32,
    pub is_thread: u32,
    pub access: u32,
    /// Those of `OBJECT_ATTRIBUTES`.
    pub attributes: u32,
    pub handle: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Associate {
    pub key: u64,
    pub port: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MessageKnown {
    pub id: u32,
    pub fill: u32,
    /// How many times the credentials have changed.
    pub modified: u64,
}
