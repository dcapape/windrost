//! Keeps an image as a JPEG, with GDI+.

use crate::view::Picture;
use ordenes::registry::wide;
use std::path::PathBuf;
use std::ptr::null;

/// `GdiplusStartupInput`.
#[repr(C)]
struct Startup {
    version: u32,
    callback: usize,
    no_thread: i32,
    no_codecs: i32,
}

/// `SYSTEMTIME`.
#[repr(C)]
#[derive(Default)]
struct Time {
    year: u16,
    month: u16,
    week_day: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut Time);
}

#[link(name = "gdiplus", kind = "raw-dylib")]
unsafe extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const Startup, output: usize) -> i32;
    fn GdipCreateBitmapFromScan0(
        width: i32,
        height: i32,
        stride: i32,
        format: i32,
        points: *const u32,
        target: *mut usize,
    ) -> i32;
    fn GdipSaveImageToFile(
        image: usize,
        path: *const u16,
        encoder: *const [u8; 16],
        parameters: *const u8,
    ) -> i32;
    fn GdipDisposeImage(image: usize) -> i32;
}

/// `{557CF401-1A04-11D3-9A73-0000F81EF32E}`, the one of JPEG.
const JPEG: [u8; 16] = [
    0x01, 0xF4, 0x7C, 0x55, 0x04, 0x1A, 0xD3, 0x11, 0x9A, 0x73, 0x00, 0x00, 0xF8, 0x1E, 0xF3, 0x2E,
];

/// The one where Windows keeps them too.
pub fn folder() -> PathBuf {
    let user = std::env::var_os("USERPROFILE").unwrap_or_else(|| r"C:\".into());
    PathBuf::from(user).join(r"Pictures\Camera Roll")
}

/// A name that says when it was made, and that nobody has.
fn free_name() -> PathBuf {
    let mut time = Time::default();
    // SAFETY: it is the structure it asks for.
    unsafe { GetLocalTime(&mut time) };
    let start = format!(
        "{:04}-{:02}-{:02} {:02}.{:02}.{:02}",
        time.year, time.month, time.day, time.hour, time.minute, time.second
    );
    let names = (1..).map(|number| match number {
        1 => format!("{start}.jpg"),
        _ => format!("{start} ({number}).jpg"),
    });
    let mut paths = names.map(|name| folder().join(name));
    paths.find(|path| !path.exists()).unwrap_or_default()
}

pub fn save(picture: &Picture) -> Option<PathBuf> {
    /// `PixelFormat32bppRGB`.
    const FORMAT: i32 = 0x0002_2009;
    std::fs::create_dir_all(folder()).ok()?;
    let path = free_name();
    let input = Startup {
        version: 1,
        callback: 0,
        no_thread: 0,
        no_codecs: 0,
    };
    let (width, height) = (picture.width as i32, picture.height as i32);
    let points = picture.points.as_ptr();
    let name = wide(path.to_str()?);
    let (mut token, mut image) = (0, 0);
    // SAFETY: the points are there until the image is disposed of, and the text ends in a null.
    unsafe {
        // It stays ready until the program ends.
        if GdiplusStartup(&mut token, &input, 0) != 0
            || GdipCreateBitmapFromScan0(width, height, width * 4, FORMAT, points, &mut image) != 0
        {
            return None;
        }
        let status = GdipSaveImageToFile(image, name.as_ptr(), &JPEG, null());
        GdipDisposeImage(image);
        (status == 0).then_some(path)
    }
}
