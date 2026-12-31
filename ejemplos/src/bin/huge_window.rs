//! Windows so large that they do not fit in memory: whoever asks for them gets an error, and
//! everything else goes on.

use std::ffi::c_void;
use std::ptr::null;

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        more_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: u64,
        menu: u64,
        instance: u64,
        data: *const c_void,
    ) -> u64;
    fn DestroyWindow(window: u64) -> i32;
    fn GetWindowRect(window: u64, area: *mut [i32; 4]) -> i32;
    fn SetWindowPos(window: u64, after: u64, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
}

/// The largest side that windrost allows.
const LARGEST: i32 = 8192;
const SMALL: (i32, i32) = (300, 200);

/// A hidden window without a frame, or the error.
fn create((width, height): (i32, i32)) -> Result<u64, u32> {
    const POPUP: u32 = 0x8000_0000;
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    // SAFETY: the name of the class ends in zero.
    unsafe {
        let class = class.as_ptr();
        match CreateWindowExW(
            0,
            class,
            null(),
            POPUP,
            0,
            0,
            width,
            height,
            0,
            0,
            0,
            null(),
        ) {
            0 => Err(GetLastError()),
            window => Ok(window),
        }
    }
}

fn destroy(window: u64) {
    // SAFETY: it is ours.
    assert_ne!(unsafe { DestroyWindow(window) }, 0);
}

fn size(window: u64) -> (i32, i32) {
    let mut area = [0; 4];
    // SAFETY: it is written there.
    assert_ne!(unsafe { GetWindowRect(window, &mut area) }, 0);
    (area[2] - area[0], area[3] - area[1])
}

/// Changes the size, or gives the error.
fn resize(window: u64, (width, height): (i32, i32)) -> Result<(), u32> {
    const NO_MOVE_ORDER_OR_ACTIVATE: u32 = 0x2 | 0x4 | 0x10;
    // SAFETY: they are all numbers.
    unsafe {
        match SetWindowPos(window, 0, 0, 0, width, height, NO_MOVE_ORDER_OR_ACTIVATE) {
            0 => Err(GetLastError()),
            _ => Ok(()),
        }
    }
}

/// There is still memory for a normal window and for the program.
fn is_usable() -> bool {
    let memory = std::hint::black_box(vec![1u8; 8 << 20]);
    let window = create((1024, 768));
    window.is_ok_and(|window| {
        destroy(window);
        memory.iter().all(|&byte| byte == 1)
    })
}

fn main() {
    // With a lot of memory some do fit, but not this many.
    const MANY: usize = 16;
    let mut windows = Vec::new();
    let error = (0..MANY).find_map(|_| match create((LARGEST, LARGEST)) {
        Ok(window) => {
            windows.push(window);
            None
        }
        Err(error) => Some(error),
    });
    println!(
        "huge windows end: {}, error {}",
        error.is_some(),
        error.unwrap_or(0)
    );
    println!("still usable: {}", is_usable());

    let window = create(SMALL).expect("a small one fits");
    let mut last = SMALL;
    // Some of these fit in the program but not in the kernel as well.
    let is_right = (1..=8).all(|step| {
        let new = (step * 1000, step * 1000);
        if resize(window, new).is_ok() {
            last = new;
        }
        size(window) == last
    });
    println!("resized or untouched: {is_right}");
    // Those that are open take up what the machine has, whatever it is.
    let error = (0..MANY).find_map(|_| {
        let other = create(SMALL).ok()?;
        windows.push(other);
        resize(other, (LARGEST, LARGEST)).err()
    });
    println!(
        "too large to resize: {}, error {}",
        error.is_some(),
        error.unwrap_or(0)
    );
    destroy(window);
    windows.into_iter().for_each(destroy);
    println!("still usable: {}", is_usable());
    let program = std::process::Command::new(r"C:\Pruebas\hola.exe").output();
    println!(
        "a program after it: {}",
        program.is_ok_and(|output| output.status.success())
    );
}
