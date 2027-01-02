//! What programs ask of `csrss.exe`, through the port of their session, and the same for
//! `wininit.exe`. The message starts like `CSR_API_MSG`, which is what `CsrClientCallServer` is given.
//! Microsoft does not say what each number asks for: these are those of windrost.
//!
//! What the message points to goes after it, in the same message: the buffer of
//! `CsrAllocateCaptureBuffer`, where each pointer has become how far it is from its start. So nobody
//! can change it while it is being read.

/// The port of each session.
pub const PORT_OF_SERVICES: &str = r"\Windows\ApiPort";
pub const PORT_OF_USER: &str = r"\Sessions\1\Windows\ApiPort";
/// The one of `wininit.exe`, for the shutdowns that have a time.
pub const SHUTDOWN_PORT: &str = r"\Windows\InitShutdown";

/// The largest message, with everything. Those of a port cannot be larger.
pub const LARGEST: usize = 0xFFE0;

/// What comes after the header of the port.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Call {
    /// `CaptureBuffer`. On the way, how many bytes of it come after the arguments.
    pub captured: u64,
    /// `ApiNumber`: a library and a function of it.
    pub number: u32,
    /// `ReturnValue`
    pub status: u32,
    /// On the way, how many bytes of arguments there are.
    pub arguments: u32,
    pub fill: u32,
}

const _: () = assert!(size_of::<crate::lpc::Header>() + size_of::<Call>() == 64);

pub const fn number(library: u32, function: u32) -> u32 {
    library << 16 | function
}

/// `basesrv`: what `kernel32` and `ntdll` need.
pub mod base {
    use super::number;

    const BASE: u32 = 1;

    /// It answers, and nothing else.
    pub const PING: u32 = number(BASE, 0);
    /// `Order`: when the program that asks is told that the computer is being turned off.
    pub const SET_SHUTDOWN: u32 = number(BASE, 1);
    /// `Order`, which is given back.
    pub const GET_SHUTDOWN: u32 = number(BASE, 2);
    /// `Device`
    pub const DEFINE_DEVICE: u32 = number(BASE, 3);
    /// `Notice`: the answer does not come until somebody closes it.
    pub const SHOW_NOTICE: u32 = number(BASE, 4);
    /// The thread that asks is there. It gives back nothing.
    pub const NEW_THREAD: u32 = number(BASE, 5);

    /// Whoever uses the computer leaves. It gives back nothing.
    pub const SIGN_OUT: u32 = number(BASE, 6);

    /// `Timed`. Only `wininit.exe` answers these two.
    pub const START_SHUTDOWN: u32 = number(BASE, 0x100);
    pub const ABORT_SHUTDOWN: u32 = number(BASE, 0x101);
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Order {
    pub level: u32,
    pub options: u32,
}

/// The highest level that a program can have: those of the system go above.
pub const HIGHEST_LEVEL: u32 = 0x4FF;

/// A text inside what comes after the arguments, as `UNICODE_STRING`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Text {
    pub length: u16,
    pub room: u16,
    pub fill: u32,
    pub place: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Device {
    /// Those of `DefineDosDevice`.
    pub flags: u32,
    pub fill: u32,
    pub name: Text,
    /// As the system calls it.
    pub target: Text,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Notice {
    /// The options of `MessageBox`. It gives back the button.
    pub style: u32,
    /// Zero, if it stays until somebody closes it.
    pub limit_ms: u32,
    pub text: Text,
    pub title: Text,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Timed {
    pub seconds: u32,
    /// One of `nt::power`.
    pub action: u32,
    /// Programs cannot refuse.
    pub is_forced: u32,
    pub reason: u32,
    pub message: Text,
}

/// The first `T` of some bytes, wherever they are.
pub fn read<T: Copy>(bytes: &[u8]) -> Option<T> {
    // SAFETY: there are enough bytes, and those types are only numbers: any bytes are valid.
    (bytes.len() >= size_of::<T>()).then(|| unsafe { bytes.as_ptr().cast::<T>().read_unaligned() })
}

/// The units of a text that came with the message, or nothing if it is not inside.
pub fn units<'a>(text: &Text, captured: &'a [u8]) -> Option<impl Iterator<Item = u16> + 'a> {
    let start = usize::try_from(text.place).ok()?;
    let end = start.checked_add(text.length as usize)?;
    let pairs = captured.get(start..end)?.as_chunks::<2>();
    pairs
        .1
        .is_empty()
        .then(|| pairs.0.iter().map(|pair| u16::from_le_bytes(*pair)))
}
