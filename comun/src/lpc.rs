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
#[derive(Clone, Copy)]
pub struct Connect {
    /// `UNICODE_STRING`
    pub name: u64,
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
#[derive(Clone, Copy)]
pub struct Accept {
    pub id: u32,
    pub is_accepted: u8,
    /// The client goes on without waiting for `COMPLETE`.
    pub is_complete: u8,
    pub fill: u16,
    pub context: u64,
    pub data: u64,
    pub size: u32,
    /// The largest message, or zero for the one of the port.
    pub largest: u32,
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
}
