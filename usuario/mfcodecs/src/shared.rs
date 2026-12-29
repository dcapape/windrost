//! What `mfplat.dll` and `mfcodecs.dll` tell each other. Both compile this file.

/// How each track is compressed.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Codec {
    /// The one in `Track::tag`, which there is nothing to decode with.
    Unknown,
    H264,
    Hevc,
    Vp8,
    Vp9,
    Av1,
    Jpeg,
    /// Images without compression, with the format in `Track::tag`, that of a `BITMAPINFOHEADER`.
    Raw,
    Aac,
    Mp3,
    /// MPEG audio of layers 1 and 2.
    Mpeg,
    Flac,
    Alac,
    Vorbis,
    Opus,
    /// Whole numbers from least to greatest weight, of 8 bits without sign or of 16, 24 or 32.
    Pcm,
    Float,
    ALaw,
    MuLaw,
    MsAdpcm,
    ImaAdpcm,
}

/// Times are in units of 100 ns, as in Media Foundation.
pub const SECOND: i64 = 10_000_000;

/// What is in each track. The configuration belongs to whoever gives it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Track {
    pub codec: Codec,
    pub is_video: bool,
    pub tag: u32,
    pub width: u32,
    pub height: u32,
    /// How much has to be turned to the right to see it, in degrees.
    pub rotation: u32,
    /// Images per second, as a fraction, or two zeros if it is not known.
    pub rate: [u32; 2],
    /// `matrix_coefficients` of the standards, or zero if it is not known.
    pub matrix: u32,
    /// The colors use all the values, from 0 to 255.
    pub is_full: bool,
    pub sample_rate: u32,
    pub channels: u32,
    pub bits: u32,
    /// Of the packets that all measure the same, such as those of ADPCM.
    pub block: u32,
    pub duration: i64,
    /// Three letters, or zeros.
    pub language: [u8; 4],
    /// `SPS` and `PPS` with their start codes in H.264 and H.265, and what the container says in the
    /// others.
    pub config: *const u8,
    pub config_length: usize,
}

impl Track {
    pub const EMPTY: Self = Self {
        codec: Codec::Unknown,
        is_video: false,
        tag: 0,
        width: 0,
        height: 0,
        rotation: 0,
        rate: [0; 2],
        matrix: 0,
        is_full: false,
        sample_rate: 0,
        channels: 0,
        bits: 0,
        block: 0,
        duration: 0,
        language: [0; 4],
        config: core::ptr::null(),
        config_length: 0,
    };
}

/// A piece of a track. The data lasts until the next one is read.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Packet {
    pub time: i64,
    pub duration: i64,
    pub is_key: bool,
    pub data: *const u8,
    pub length: usize,
}

/// A decoded image, in NV12 with 8 bits and in P010 with more. It lasts until something else is
/// asked of its decoder.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Image {
    pub time: i64,
    pub width: u32,
    pub height: u32,
    pub is_deep: bool,
    /// Without gaps between lines: first the brightness and then the color. The width and height of
    /// both are rounded up to even.
    pub data: *const u8,
    pub length: usize,
}

/// Decoded sound, with the channels interleaved.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sound {
    pub time: i64,
    pub sample_rate: u32,
    pub channels: u32,
    pub data: *const f32,
    pub frames: usize,
}

/// Where a file is read from.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Source {
    pub context: u64,
    pub length: u64,
    /// How much has been read, or less than zero.
    pub read: unsafe extern "system" fn(u64, u64, *mut u8, usize) -> i64,
    /// The file is no longer needed.
    pub close: unsafe extern "system" fn(u64),
}

/// What the functions answer.
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Answer {
    Done,
    /// There is nothing to give: more has to be put in, or the track has ended.
    Nothing,
    /// Data that is not understood. It is possible to go on with what follows.
    Broken,
}
