//! One triangle with Direct3D 11 and another with Direct3D 9. With `compare`, it draws them in
//! memory and describes the result, which must be the same on Windows and on windrost. With nothing,
//! it spins the Direct3D 11 one in a window. With `surface`, Direct2D draws on top. With `parts`,
//! the window only receives what changes. With `compile`, the shaders are compiled when starting,
//! with `d3dcompiler_47.dll`.
//!
//! The Direct3D DLLs of windrost are those of DXVK, which turns it into Vulkan, and lavapipe draws
//! that with the CPU.

mod com;
mod compile;
mod nueve;
mod once;
mod parts;
mod store;
mod superficie;

use std::error::Error;
use std::ffi::{CStr, c_char, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;
type Handle = isize;

/// `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(Handle, u32, usize, isize) -> isize,
    extra: [i32; 2],
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    name: *const u16,
}

/// `MSG`.
#[repr(C)]
#[derive(Default)]
struct Message {
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    point: [i32; 2],
    private: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const c_char) -> *const c_void;
    fn LoadLibraryW(name: *const u16) -> Handle;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn AdjustWindowRectEx(area: *mut [i32; 4], style: u32, menu: i32, ex_style: u32) -> i32;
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
        instance: Handle,
        parameter: *const c_void,
    ) -> Handle;
    fn DefWindowProcW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn GetClientRect(window: Handle, area: *mut [i32; 4]) -> i32;
    fn LoadCursorW(instance: Handle, name: usize) -> Handle;
    fn PeekMessageW(m: *mut Message, window: Handle, first: u32, last: u32, how: u32) -> i32;
    fn PostQuitMessage(code: i32);
    fn RegisterClassW(class: *const Class) -> u16;
    fn TranslateMessage(message: *const Message) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A function of a DLL, which is loaded if needed.
fn library(name: &str, function: &CStr) -> Result<*const c_void> {
    // SAFETY: the texts end in a null.
    unsafe {
        let module = LoadLibraryW(wide(name).as_ptr());
        if module == 0 {
            return Err(format!("no hay Direct3D: falta {name}").into());
        }
        let address = GetProcAddress(module, function.as_ptr());
        match address.is_null() {
            true => Err(format!("{name} no tiene {function:?}").into()),
            false => Ok(address),
        }
    }
}

/// Shows a square image with letters, and some rounded colors: the last bit changes between
/// versions.
fn describe(side: usize, pixel: impl Fn(usize, usize) -> [u8; 3]) {
    for y in (1..side).step_by(4) {
        let letter = |x| match pixel(x, y) {
            [0, 0, 51] => '·',
            [r, g, b] if r >= g && r >= b => 'R',
            [_, g, b] if g >= b => 'V',
            _ => 'A',
        };
        println!("{}", (0..side).step_by(2).map(letter).collect::<String>());
    }
    for (x, y) in [(0, 0), (32, 14), (32, 36), (15, 46), (48, 46)] {
        let color = pixel(x, y).map(|part| (part as u16 + 4) / 8 * 8);
        println!("({x}, {y}): {color:?}");
    }
}

static CLOSED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn procedure(window: Handle, message: u32, w: usize, l: isize) -> isize {
    const DESTROY: u32 = 2;
    if message == DESTROY {
        CLOSED.store(true, Relaxed);
        unsafe { PostQuitMessage(0) };
        return 0;
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

unsafe fn create_window([width, height]: [i32; 2], visible: bool) -> Result<Handle> {
    const OVERLAPPED_WINDOW: u32 = 0x00CF_0000;
    const VISIBLE: u32 = 0x1000_0000;
    const ARROW: usize = 32512;
    unsafe {
        let own = GetModuleHandleW(ptr::null());
        let name = wide("triangulo");
        let class = Class {
            style: 0,
            procedure,
            extra: [0; 2],
            instance: own,
            icon: 0,
            cursor: LoadCursorW(0, ARROW),
            background: 0,
            menu: ptr::null(),
            name: name.as_ptr(),
        };
        RegisterClassW(&class);
        let mut area = [0, 0, width, height];
        AdjustWindowRectEx(&mut area, OVERLAPPED_WINDOW, 0, 0);
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            wide("Triángulo con Direct3D 11").as_ptr(),
            OVERLAPPED_WINDOW | if visible { VISIBLE } else { 0 },
            50,
            50,
            area[2] - area[0],
            area[3] - area[1],
            0,
            0,
            own,
            ptr::null(),
        );
        match window {
            0 => Err("no se ha podido crear la ventana".into()),
            _ => Ok(window),
        }
    }
}

/// Handles the messages and gives the size of the window, or nothing if it has been closed.
unsafe fn next_size(window: Handle) -> Option<[u32; 2]> {
    const REMOVE: u32 = 1;
    loop {
        let mut message = Message::default();
        // SAFETY: the pointers are valid during each call.
        unsafe {
            while PeekMessageW(&mut message, 0, 0, 0, REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if CLOSED.load(Relaxed) {
            return None;
        }
        let mut area = [0; 4];
        unsafe { GetClientRect(window, &mut area) };
        // Minimized, it has no room to draw.
        if !area[2..].contains(&0) {
            return Some([area[2] as u32, area[3] as u32]);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn main() -> Result {
    // SAFETY: each call to Direct3D receives valid pointers, to objects that are still alive.
    unsafe {
        if std::env::args().nth(1).as_deref() == Some("surface") {
            return superficie::run();
        }
        if std::env::args().nth(1).as_deref() == Some("compile") {
            return compile::run();
        }
        if std::env::args().nth(1).as_deref() == Some("parts") {
            return parts::run();
        }
        if std::env::args().nth(1).as_deref() == Some("store") {
            return store::run();
        }
        if std::env::args().nth(1).as_deref() != Some("compare") {
            return once::show(create_window([400, 300], true)?);
        }
        println!("Direct3D 11");
        once::compare()?;
        println!("Direct3D 9");
        nueve::compare(None)?;
    }
    println!("triángulos dibujados");
    Ok(())
}
