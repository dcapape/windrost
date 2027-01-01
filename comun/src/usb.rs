//! What `hid.dll` and `winusb.dll` ask of the devices that the kernel offers to programs.

/// Those of HID, which are those of Windows (`hidclass.h`): some programs use them on their own.
pub mod hid {
    const fn code(function: u32, method: u32) -> u32 {
        const KEYBOARD: u32 = 0x0B;
        KEYBOARD << 16 | function << 2 | method
    }
    const BUFFERED: u32 = 0;
    const IN: u32 = 1;
    const OUT: u32 = 2;
    const NEITHER: u32 = 3;

    pub const DESCRIPTOR: u32 = code(100, NEITHER);
    pub const FLUSH: u32 = code(101, NEITHER);
    pub const INPUT_BUFFERS: u32 = code(104, BUFFERED);
    pub const SET_INPUT_BUFFERS: u32 = code(105, BUFFERED);
    pub const INFORMATION: u32 = code(106, BUFFERED);
    pub const SET_FEATURE: u32 = code(100, IN);
    pub const SET_OUTPUT: u32 = code(101, IN);
    pub const FEATURE: u32 = code(100, OUT);
    pub const INPUT: u32 = code(104, OUT);
    pub const MAKER: u32 = code(110, OUT);
    pub const PRODUCT: u32 = code(111, OUT);
    pub const SERIAL: u32 = code(112, OUT);
    pub const TEXT: u32 = code(120, OUT);

    /// What `DESCRIPTOR` answers: this, the number of the collection and how much the descriptor that
    /// the device gave takes up, in four bytes each, and the descriptor.
    pub const MARK: [u8; 8] = *b"MiosHID1";
}

/// Those of WinUSB, which Windows does not document.
pub mod raw {
    const fn code(function: u32, method: u32) -> u32 {
        const UNKNOWN: u32 = 0x22;
        UNKNOWN << 16 | (0x900 + function) << 2 | method
    }

    /// How fast it goes and the number of the interface, in a byte each, and the configuration.
    pub const ABOUT: u32 = code(0, 0);
    /// These bring the eight bytes of the request, or the endpoint in the first one, and then how many
    /// milliseconds it can take: zero, as long as it takes.
    pub const CONTROL_OUT: u32 = code(1, 1);
    pub const CONTROL_IN: u32 = code(2, 2);
    pub const WRITE: u32 = code(3, 1);
    pub const READ: u32 = code(4, 2);
    /// These only bring the endpoint.
    pub const ABORT: u32 = code(5, 0);
    pub const RESET: u32 = code(6, 0);
    pub const FLUSH: u32 = code(7, 0);
    pub const HEAD: usize = 12;
}
