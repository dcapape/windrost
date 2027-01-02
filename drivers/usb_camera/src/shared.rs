//! What `usb_camera.sys` and those who read from it (`mfplat.dll`) say to each other. Both have it.

pub const YUY2: u32 = u32::from_le_bytes(*b"YUY2");
pub const NV12: u32 = u32::from_le_bytes(*b"NV12");
pub const MJPG: u32 = u32::from_le_bytes(*b"MJPG");

const fn order(number: u32) -> u32 {
    const KIND: u32 = 0x22;
    const READS: u32 = 1;
    KIND << 16 | READS << 14 | number << 2
}

/// Gives all its formats.
pub const LIST: u32 = order(0x900);
/// Brings the number of a format. Only one program can have it started.
pub const START: u32 = order(0x901);
pub const STOP: u32 = order(0x902);
/// Waits for the next image, up to a second: `Image`, and its data.
pub const NEXT: u32 = order(0x903);

pub const FORMATS: usize = 256;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Format {
    /// As FOURCC.
    pub kind: u32,
    pub width: u32,
    pub height: u32,
    /// Between images, in tenths of a microsecond.
    pub interval: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Image {
    /// When it started to arrive, as `QueryInterruptTime` tells it.
    pub time: u64,
    pub size: u32,
    /// Since it was started, also those that were lost.
    pub number: u32,
}
