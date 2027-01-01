//! Images that the screen shows without copying them, those of a window that covers it whole, and what
//! happens when something else has to be seen. Only in windrost, with a Radeon that has the screen
//! (`cargo xtask test radeon-picture`). Vulkan does the same by itself.

use std::ffi::c_void;
use std::process::ExitCode;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

/// Of the pretend card.
const CREATE: u32 = 0x90;
const POPUP: u32 = 0x8000_0000;
const VISIBLE: u32 = 0x1000_0000;
const TOPMOST: u32 = 8;
const RED: u32 = 0x00E0_4040;
const BLUE: u32 = 0x0040_60E0;
const GREEN: u32 = 0x0040_A050;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtControlDrm(drm: isize, number: u32, data: *mut c_void, size: u32, error: *mut u32) -> u32;
    fn NtMapDrm(drm: isize, offset: u64, size: u64, address: *mut *mut u32) -> u32;
    fn NtOpenDrm(drm: *mut isize) -> u32;
    fn NtShowPicture(
        window: isize,
        address: *const u32,
        pitch: u32,
        width: u32,
        height: u32,
    ) -> u32;
}

#[link(name = "user32", kind = "raw-dylib")]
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
        parent: isize,
        menu: isize,
        instance: isize,
        parameter: *const c_void,
    ) -> isize;
    fn DestroyWindow(window: isize) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn FillRect(context: isize, area: *const [i32; 4], brush: isize) -> i32;
    fn GetDC(window: isize) -> isize;
    fn GetSystemMetrics(which: i32) -> i32;
    fn PeekMessageW(m: *mut Message, window: isize, first: u32, last: u32, how: u32) -> i32;
    fn ReleaseDC(window: isize, context: isize) -> i32;
    fn ShowCursor(shown: i32) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> isize;
}

#[repr(C)]
#[derive(Default)]
struct Message([u64; 6]);

#[repr(C)]
#[derive(Default)]
struct Create {
    size: u64,
    offset: u64,
    handle: u32,
    reserved: u32,
}

/// An image in the memory of the card.
struct Picture {
    pixels: &'static mut [u32],
    pitch: usize,
    size: (usize, usize),
}

impl Picture {
    fn new(card: isize, size: (usize, usize)) -> Result<Self, String> {
        // In steps of 256 bytes, as the screens of AMD want.
        let pitch = (size.0 * 4).next_multiple_of(256);
        let mut request = Create {
            size: (pitch * size.1).next_multiple_of(4096) as u64,
            ..Create::default()
        };
        let (mut error, mut address) = (0, null_mut());
        let length = size_of::<Create>() as u32;
        let data = (&raw mut request).cast();
        // SAFETY: the data is that of the call.
        let status = unsafe { NtControlDrm(card, CREATE, data, length, &mut error) };
        if status != 0 || error != 0 {
            return Err(format!("creating memory: {status:#x}, {error}"));
        }
        // SAFETY: the parameters are valid.
        let status = unsafe { NtMapDrm(card, request.offset, request.size, &mut address) };
        if status != 0 {
            return Err(format!("showing memory: {status:#x}"));
        }
        // SAFETY: nobody else uses it, and it stays until the program ends.
        let pixels = unsafe { std::slice::from_raw_parts_mut(address, request.size as usize / 4) };
        Ok(Self {
            pixels,
            pitch,
            size,
        })
    }

    fn paint(&mut self, color: impl Fn(usize, usize) -> u32) {
        for (y, line) in self.pixels.chunks_mut(self.pitch / 4).enumerate() {
            for (x, pixel) in line.iter_mut().enumerate() {
                *pixel = color(x, y);
            }
        }
    }

    fn show(&self, window: isize) -> bool {
        show(window, self.pixels.as_ptr(), self.pitch, self.size)
    }
}

fn show(window: isize, pixels: *const u32, pitch: usize, (width, height): (usize, usize)) -> bool {
    // SAFETY: the kernel checks the address.
    unsafe { NtShowPicture(window, pixels, pitch as u32, width as u32, height as u32) == 0 }
}

fn window(ex_style: u32, [x, y, width, height]: [i32; 4]) -> isize {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let style = POPUP | VISIBLE;
    // SAFETY: the texts end in zero.
    unsafe {
        CreateWindowExW(
            ex_style,
            class.as_ptr(),
            null(),
            style,
            x,
            y,
            width,
            height,
            0,
            0,
            0,
            null(),
        )
    }
}

fn fill(window: isize, area: [i32; 4], color: u32) {
    // SAFETY: the objects are valid.
    unsafe {
        let context = GetDC(window);
        FillRect(context, &area, CreateSolidBrush(color));
        ReleaseDC(window, context);
    }
}

/// Attends to the windows for a while.
fn wait(milliseconds: u64) {
    const REMOVE: u32 = 1;
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(milliseconds) {
        let mut message = Message::default();
        // SAFETY: the message is valid.
        unsafe {
            while PeekMessageW(&mut message, 0, 0, 0, REMOVE) != 0 {
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn photo(name: &str) {
    println!("photo: {name}.");
    wait(3000);
}

fn run() -> Result<(), String> {
    let mut card = 0;
    // SAFETY: the parameter is valid.
    if unsafe { NtOpenDrm(&mut card) } != 0 {
        return Err("there is no card".into());
    }
    // SAFETY: it has no conditions.
    let (width, height) = unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) };
    let size = (width as usize, height as usize);
    let (mut first, mut second) = (Picture::new(card, size)?, Picture::new(card, size)?);
    // What is seen tells whether the lines are in their place.
    let middle = size.0 / 2;
    first.paint(|x, y| match (x < middle, x.abs_diff(y) < 4) {
        (_, true) => 0x00FF_FFFF,
        (true, _) => RED,
        _ => BLUE,
    });
    second.paint(|_, _| GREEN);

    println!("possible: {}", show(0, null(), 0, size));
    println!("another size: {}", show(0, null(), 0, (100, 100)));
    // SAFETY: it has no conditions.
    unsafe { ShowCursor(0) };
    let all = window(0, [0, 0, width, height]);
    wait(300);
    println!("shown: {}", first.show(all));
    photo("first");
    println!("another: {}", second.show(all));
    photo("second");

    // Something on top: everything is composed again.
    let above = window(TOPMOST, [100, 100, 300, 200]);
    wait(300);
    fill(above, [0, 0, 300, 200], 0x0020_20E0);
    println!("covered: {}", first.show(all));
    photo("covered");
    // SAFETY: the window is ours.
    unsafe { DestroyWindow(above) };
    wait(300);
    println!("uncovered: {}", first.show(all));
    photo("uncovered");

    // The window is drawn as always.
    fill(all, [0, 0, width, height], 0x0000_C0F0);
    photo("drawn");

    let own = vec![0_u32; size.0 * size.1];
    let pitch = size.0 * 4;
    println!("not of the card: {}", show(all, own.as_ptr(), pitch, size));
    let outside = first.pixels.as_ptr().wrapping_add(size.0 * size.1 / 2);
    println!("half of it: {}", show(all, outside, first.pitch, size));
    let small = window(0, [0, 0, width - 1, height]);
    println!("a smaller window: {}", first.show(small));
    // SAFETY: the window is ours.
    unsafe { DestroyWindow(small) };
    wait(300);

    // As a game: one after the other.
    let start = Instant::now();
    let right = (0..200).all(|at| [&first, &second][at % 2].show(all));
    println!("many: {right}");
    println!("time: {} ms", start.elapsed().as_millis());
    // The image is still on the screen: what was behind has to come back.
    // SAFETY: the window is ours.
    unsafe { DestroyWindow(all) };
    photo("end");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => {
            println!("[ok] show_picture");
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("[fail] show_picture: {error}");
            ExitCode::FAILURE
        }
    }
}
