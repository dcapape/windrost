//! Copies what is seen on the screen, as the programs that take screenshots do, and takes one with
//! those of RustShell: with the keys and with its panel. It looks at what they leave in the clipboard
//! and in the folder of the user. Who presses the keys and the mouse is `cargo xtask test
//! screen-capture`. Only for windrost.
//!
//! With `large` it waits for a 4K screen, and with `recording` it copies it all the time, in the same
//! way as `ffmpeg`, with which RustShell records videos.

use std::ffi::c_void;
use std::io::{Write, stdout};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::thread::sleep;
use std::time::{Duration, Instant};

type Handle = *mut c_void;

const DESKTOP: &str = r"C:\Windows\RustShell\rust-shell.exe";
const SRCCOPY: u32 = 0x00CC_0020;
const CAPTURE: u32 = 0x4000_0000;
const INVALID_COLOR: u32 = u32::MAX;
/// As `COLORREF`: red in the lowest byte.
const LEFT: u32 = 0x0020_40C0;
const RIGHT: u32 = 0x0090_E010;
/// Where the window is and its size. The left half has a color and the right one, the other.
const PLACE: (i32, i32) = (300, 300);
const SIZE: (i32, i32) = (200, 100);
/// What the script chooses with the mouse: the corner and the size.
const CHOSEN: (i32, i32) = (250, 250);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        module: Handle,
        data: *const c_void,
    ) -> Handle;
    fn DestroyWindow(window: Handle) -> i32;
    fn GetDC(window: Handle) -> Handle;
    fn ReleaseDC(window: Handle, context: Handle) -> i32;
    fn FillRect(context: Handle, area: *const Rect, brush: Handle) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn OpenClipboard(window: Handle) -> i32;
    fn CloseClipboard() -> i32;
    fn GetClipboardData(format: u32) -> Handle;
    fn GetClipboardSequenceNumber() -> u32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, data: Handle) -> Handle;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: Handle) -> Handle;
    fn CreateCompatibleBitmap(context: Handle, width: i32, height: i32) -> Handle;
    fn SelectObject(context: Handle, object: Handle) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    fn DeleteDC(context: Handle) -> i32;
    fn CreateSolidBrush(color: u32) -> Handle;
    fn GetPixel(context: Handle, x: i32, y: i32) -> u32;
    fn CreateDIBSection(
        context: Handle,
        header: *const [u32; 10],
        usage: u32,
        pixels: *mut *mut u32,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn BitBlt(
        context: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: Handle,
        source_x: i32,
        source_y: i32,
        operation: u32,
    ) -> i32;
    fn StretchBlt(
        context: Handle,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: Handle,
        source_x: i32,
        source_y: i32,
        source_width: i32,
        source_height: i32,
        operation: u32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> Handle;
    fn GlobalLock(block: Handle) -> *mut u8;
    fn GlobalUnlock(block: Handle) -> i32;
    fn GlobalSize(block: Handle) -> usize;
}

/// A bitmap in memory with what is copied to it.
struct Copy {
    context: Handle,
    bitmap: Handle,
}

impl Copy {
    fn new(screen: Handle, (width, height): (i32, i32)) -> Self {
        unsafe {
            let context = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            SelectObject(context, bitmap);
            Self { context, bitmap }
        }
    }

    fn at(&self, x: i32, y: i32) -> u32 {
        unsafe { GetPixel(self.context, x, y) }
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.context);
            DeleteObject(self.bitmap);
        }
    }
}

/// `BITMAPINFOHEADER`, from bottom to top if the height is positive.
fn header((width, height): (i32, i32)) -> [u32; 10] {
    let mut header = [0; 10];
    header[..4].copy_from_slice(&[40, width as u32, height as u32, 1 | 32 << 16]);
    header
}

fn paint(window: Handle, (left, right): (i32, i32), color: u32) {
    unsafe {
        let context = GetDC(window);
        let brush = CreateSolidBrush(color);
        let area = Rect {
            left,
            top: 0,
            right,
            bottom: SIZE.1,
        };
        FillRect(context, &area, brush);
        DeleteObject(brush);
        ReleaseDC(window, context);
    }
}

fn show() -> Handle {
    const POPUP: u32 = 0x8000_0000;
    const VISIBLE: u32 = 0x1000_0000;
    const TOPMOST: u32 = 8;
    const NO_ACTIVATE: u32 = 0x0800_0000;
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    unsafe {
        let window = CreateWindowExW(
            TOPMOST | NO_ACTIVATE,
            class.as_ptr(),
            null(),
            POPUP | VISIBLE,
            PLACE.0,
            PLACE.1,
            SIZE.0,
            SIZE.1,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        for (left, color) in [(0, LEFT), (SIZE.0 / 2, RIGHT)] {
            paint(window, (left, left + SIZE.0 / 2), color);
        }
        window
    }
}

/// Copies the screen in several ways, with the window on it and without it.
fn copy_screen() {
    let (x, y) = PLACE;
    let (width, height) = unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) };
    let window = show();
    unsafe {
        // The pointer, in the middle of the left half, does not come out.
        let under = (x + SIZE.0 / 4, y + SIZE.1 / 2);
        SetCursorPos(under.0, under.1);
        let screen = GetDC(null_mut());

        let whole = Copy::new(screen, (width, height));
        let done = BitBlt(
            whole.context,
            0,
            0,
            width,
            height,
            screen,
            0,
            0,
            SRCCOPY | CAPTURE,
        );
        let right = whole.at(x + SIZE.0 - 1, y + SIZE.1 - 1) == RIGHT;
        let corner = whole.at(x, y) == LEFT;
        println!("entera: {} {corner} {right}", done != 0);
        println!("sin el puntero: {}", whole.at(under.0, under.1) == LEFT);

        // Half of what is asked for falls to the left of the screen, and is left as it was.
        let part = Copy::new(screen, (2 * (x + 10), 10));
        let done = BitBlt(
            part.context,
            0,
            0,
            2 * (x + 10),
            10,
            screen,
            -(x + 10),
            y,
            SRCCOPY,
        );
        let inside = part.at(2 * (x + 10) - 1, 0) == LEFT;
        println!(
            "con un trozo fuera: {} {inside} {}",
            done != 0,
            part.at(0, 0)
        );

        let small = Copy::new(screen, (SIZE.0 / 2, SIZE.1 / 2));
        let done = StretchBlt(
            small.context,
            0,
            0,
            SIZE.0 / 2,
            SIZE.1 / 2,
            screen,
            x,
            y,
            SIZE.0,
            SIZE.1,
            SRCCOPY,
        );
        let halves = (small.at(5, 5), small.at(SIZE.0 / 2 - 5, 5)) == (LEFT, RIGHT);
        println!("reducida: {} {halves}", done != 0);

        let outside = GetPixel(screen, width, 0) == INVALID_COLOR;
        println!("un punto: {} {outside}", GetPixel(screen, x, y) == LEFT);

        // What has just gone away is not there, without waiting.
        DestroyWindow(window);
        println!("quitada: {}", GetPixel(screen, x, y) != LEFT);
        ReleaseDC(null_mut(), screen);
    }
}

fn wait<T>(mut look: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(40) {
        if let Some(found) = look() {
            return Some(found);
        }
        sleep(Duration::from_millis(200));
    }
    None
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.map(|file| file.path()).collect()
}

fn number(data: &[u8], at: usize) -> Option<[u8; 4]> {
    data.get(at..at + 4)?.try_into().ok()
}

/// The image of the clipboard: its size, and the color of a pixel.
fn pasted() -> Option<Vec<u8>> {
    const IMAGE: u32 = 8;
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return None;
        }
        let block = GetClipboardData(IMAGE);
        let data = (!block.is_null()).then(|| {
            let data = std::slice::from_raw_parts(GlobalLock(block), GlobalSize(block)).to_vec();
            GlobalUnlock(block);
            data
        });
        CloseClipboard();
        data
    }
}

/// Waits for the screenshot that the script takes, and looks at it.
fn watch(name: &str, folder: &Path) -> Option<()> {
    let before = files(folder);
    let changes = unsafe { GetClipboardSequenceNumber() };
    println!("{name}: ahora.");
    let _ = stdout().flush();

    wait(|| (unsafe { GetClipboardSequenceNumber() } != changes).then_some(()))?;
    let image = wait(pasted)?;
    let width = i32::from_le_bytes(number(&image, 4)?);
    let height = i32::from_le_bytes(number(&image, 8)?);
    let at = |x: i32, y: i32| {
        // From bottom to top, unless the height is negative.
        let row = if height < 0 { y } else { height - 1 - y };
        let [blue, green, red, _] = number(&image, 40 + ((row * width + x) * 4) as usize)?;
        Some(u32::from_le_bytes([red, green, blue, 0]))
    };
    let (x, y) = (PLACE.0 - CHOSEN.0, PLACE.1 - CHOSEN.1);
    let halves = (at(x + 20, y + 20), at(x + SIZE.0 - 20, y + 20));
    println!("{name}, portapapeles: {width} x {}", height.abs());
    println!("{name}, colores: {}", halves == (Some(LEFT), Some(RIGHT)));

    let new = wait(|| {
        files(folder)
            .into_iter()
            .find(|file| !before.contains(file))
    })?;
    // Until it is whole.
    let png = wait(|| {
        let data = std::fs::read(&new).ok()?;
        data.ends_with(b"IEND\xAE\x42\x60\x82").then_some(data)
    })?;
    let size = [16, 20].map(|at| number(&png, at).map_or(0, u32::from_be_bytes));
    let is_same = size == [width as u32, height.unsigned_abs()];
    println!("{name}, archivo: {} {is_same}", png.starts_with(b"\x89PNG"));
    // The script takes a picture of the notice.
    println!("{name}: hecho.");
    let _ = stdout().flush();
    sleep(Duration::from_secs(4));
    Some(())
}

fn screen_size() -> (i32, i32) {
    unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) }
}

/// The image of a whole 4K screen also fits in the clipboard.
fn large() {
    const SIZE_4K: (i32, i32) = (3840, 2160);
    println!("grande: ahora.");
    let _ = stdout().flush();
    let is_large = wait(|| (screen_size() == SIZE_4K).then_some(())).is_some();
    println!("4K: {is_large} {:?}", screen_size());
    if !is_large {
        return;
    }
    copy_screen();
    const IMAGE: u32 = 8;
    const MOVEABLE: u32 = 2;
    let (width, height) = SIZE_4K;
    let pixels = (width * height) as usize;
    let color = |at: usize| (at as u32).wrapping_mul(0x9E37_79B9) >> 8;
    unsafe {
        let block = GlobalAlloc(MOVEABLE, 40 + 4 * pixels);
        let data = GlobalLock(block).cast::<u32>();
        data.cast::<[u32; 10]>().write(header(SIZE_4K));
        (0..pixels).for_each(|at| data.add(10 + at).write(color(at)));
        GlobalUnlock(block);
        let is_open = OpenClipboard(null_mut()) != 0;
        EmptyClipboard();
        let is_left = !SetClipboardData(IMAGE, block).is_null();
        CloseClipboard();
        println!("dejada en el portapapeles: {is_open} {is_left}");
    }
    let got = pasted().unwrap_or_default();
    let is_same = got.len() >= 40 + 4 * pixels
        && (0..pixels).all(|at| number(&got, 40 + 4 * at) == Some(color(at).to_le_bytes()));
    println!("la misma: {is_same}");
}

/// What `gdigrab` of `ffmpeg` does for each picture, with something that changes each time.
fn recording() {
    const PICTURES: u32 = 90;
    const PAUSE: Duration = Duration::from_millis(1000 / 30);
    let size = screen_size();
    let window = show();
    let (mut old, start) = (0, Instant::now());
    unsafe {
        let screen = GetDC(null_mut());
        let context = CreateCompatibleDC(screen);
        let mut pixels = null_mut();
        let bitmap = CreateDIBSection(screen, &header(size), 0, &mut pixels, null_mut(), 0);
        SelectObject(context, bitmap);
        for number in 0..PICTURES {
            let color = 0x10 + number;
            paint(window, (0, SIZE.0), color);
            let done = BitBlt(
                context,
                0,
                0,
                size.0,
                size.1,
                screen,
                0,
                0,
                SRCCOPY | CAPTURE,
            );
            let row = size.1 - 1 - (PLACE.1 + SIZE.1 / 2);
            let seen = *pixels.add((row * size.0 + PLACE.0 + SIZE.0 / 2) as usize);
            // In memory, the red is the other way round.
            if done == 0 || seen & 0xFF_FFFF != color << 16 {
                old += 1;
            }
            sleep((start + PAUSE * (number + 1)).saturating_duration_since(Instant::now()));
        }
        DeleteDC(context);
        DeleteObject(bitmap);
        ReleaseDC(null_mut(), screen);
        DestroyWindow(window);
    }
    let speed = f64::from(PICTURES) / start.elapsed().as_secs_f64();
    println!("grabando: {speed:.1} imágenes por segundo");
    println!("grabando, atrasadas: {old}");
    println!("grabando, seguido: {}", speed > 15.0);
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("large") => return large(),
        Some("recording") => return recording(),
        _ => {}
    }
    copy_screen();

    let Ok(mut desktop) = Command::new(DESKTOP).spawn() else {
        println!("no se abre el escritorio");
        return;
    };
    sleep(Duration::from_secs(10));
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default());
    let folder = home.join("Pictures").join("Screenshots");
    let window = show();
    for name in ["teclas", "panel"] {
        if watch(name, &folder).is_none() {
            println!("{name}: no ha llegado");
        }
    }
    unsafe { DestroyWindow(window) };
    let _ = desktop.kill();
}
