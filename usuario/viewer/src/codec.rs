//! Opening pictures with GDI+, which has the codecs of the system.

use std::ptr::{null, null_mut};

/// `BitmapData`.
#[repr(C)]
struct Data {
    width: u32,
    height: u32,
    stride: i32,
    format: i32,
    start: *const u8,
    reserved: usize,
}

/// `PropertyItem`.
#[repr(C)]
struct Property {
    id: u32,
    length: u32,
    kind: u16,
    value: *const u16,
}

type Image = *mut u8;

#[link(name = "gdiplus", kind = "raw-dylib")]
unsafe extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const [u64; 3], output: *mut u8) -> i32;
    fn GdipCreateBitmapFromStream(stream: *mut Stream, target: *mut Image) -> i32;
    fn GdipDisposeImage(image: Image) -> i32;
    fn GdipGetImageWidth(image: Image, target: *mut u32) -> i32;
    fn GdipGetImageHeight(image: Image, target: *mut u32) -> i32;
    fn GdipGetImagePixelFormat(image: Image, target: *mut i32) -> i32;
    fn GdipGetPropertyItemSize(image: Image, id: u32, target: *mut u32) -> i32;
    fn GdipGetPropertyItem(image: Image, id: u32, size: u32, target: *mut Property) -> i32;
    fn GdipImageRotateFlip(image: Image, how: i32) -> i32;
    fn GdipBitmapLockBits(
        image: Image,
        area: *const [i32; 4],
        flags: u32,
        format: i32,
        target: *mut Data,
    ) -> i32;
    fn GdipBitmapUnlockBits(image: Image, data: *mut Data) -> i32;
}

/// An `IStream`, of which only its `Release` is used.
#[repr(C)]
struct Stream {
    table: *const [unsafe extern "system" fn(*mut Stream) -> u32; 3],
}

#[link(name = "shlwapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SHCreateMemStream(data: *const u8, size: u32) -> *mut Stream;
}

/// Before the first picture.
pub fn start() {
    let mut token = 0;
    // SAFETY: they are its version and nothing else, and it lasts until the program ends.
    unsafe { GdiplusStartup(&mut token, &[1, 0, 0], null_mut()) };
}

/// The pixels are `AARRGGBB`, with the colors multiplied by their opacity.
pub struct Pixels {
    pub width: usize,
    pub height: usize,
    pub colors: Vec<u32>,
}

/// Releases them in order: the picture reads the stream while it exists.
struct Open {
    image: Image,
    stream: *mut Stream,
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: they are from here, and nobody uses them any more.
        unsafe {
            if !self.image.is_null() {
                GdipDisposeImage(self.image);
            }
            ((*(*self.stream).table)[2])(self.stream);
        }
    }
}

/// How a camera was held when it took the picture, as what has to be done to see it straight.
fn turn(image: Image) -> i32 {
    const ORIENTATION: u32 = 0x112;
    const SHORT: u16 = 3;
    let mut size = 0;
    // SAFETY: the block has the size that it asks for, and the value is in it.
    let orientation = unsafe {
        if GdipGetPropertyItemSize(image, ORIENTATION, &mut size) != 0 {
            return 0;
        }
        let words = (size as usize).max(size_of::<Property>()).div_ceil(8);
        let mut block = vec![0u64; words];
        let property = block.as_mut_ptr().cast::<Property>();
        if GdipGetPropertyItem(image, ORIENTATION, size, property) != 0 {
            return 0;
        }
        match &*property {
            one if one.kind == SHORT && one.length >= 2 => one.value.read_unaligned(),
            _ => 1,
        }
    };
    match orientation {
        2 => 4,
        3 => 2,
        4 => 6,
        5 => 5,
        6 => 1,
        7 => 7,
        8 => 3,
        _ => 0,
    }
}

pub fn decode(file: &[u8]) -> Option<Pixels> {
    const READ: u32 = 1;
    const RGB_24: i32 = 0x2_1808;
    const PREMULTIPLIED: i32 = 0xE_200B;
    const MOST: usize = 1 << 28;
    let size = u32::try_from(file.len()).ok()?;
    // SAFETY: everything that is given is valid during the calls, and what is read of the pixels is
    // between the limits that they say.
    unsafe {
        let stream = SHCreateMemStream(file.as_ptr(), size);
        if stream.is_null() {
            return None;
        }
        let mut open = Open {
            image: null_mut(),
            stream,
        };
        if GdipCreateBitmapFromStream(stream, &mut open.image) != 0 || open.image.is_null() {
            return None;
        }
        let image = open.image;
        let turn = turn(image);
        if turn != 0 {
            GdipImageRotateFlip(image, turn);
        }
        let (mut width, mut height, mut format) = (0, 0, 0);
        GdipGetImageWidth(image, &mut width);
        GdipGetImageHeight(image, &mut height);
        GdipGetImagePixelFormat(image, &mut format);
        let (width, height) = (width as usize, height as usize);
        if !(1..=MOST).contains(&width.checked_mul(height)?) {
            return None;
        }
        // That of photos, which is read as it is, is much faster.
        let format = if format == RGB_24 {
            RGB_24
        } else {
            PREMULTIPLIED
        };
        let mut data = Data {
            width: 0,
            height: 0,
            stride: 0,
            format: 0,
            start: null(),
            reserved: 0,
        };
        let area = [0, 0, width as i32, height as i32];
        if GdipBitmapLockBits(image, &area, READ, format, &mut data) != 0 {
            return None;
        }
        let mut colors = Vec::with_capacity(width * height);
        for y in 0..height {
            let row = data.start.offset(y as isize * data.stride as isize);
            if format == RGB_24 {
                let row = std::slice::from_raw_parts(row, width * 3);
                let color = |c: &[u8]| u32::from_le_bytes([c[0], c[1], c[2], 255]);
                colors.extend(row.chunks_exact(3).map(color));
            } else {
                colors.extend_from_slice(std::slice::from_raw_parts(row.cast(), width));
            }
        }
        GdipBitmapUnlockBits(image, &mut data);
        Some(Pixels {
            width,
            height,
            colors,
        })
    }
}
