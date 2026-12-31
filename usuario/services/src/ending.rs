//! Finding out that the machine is going to be turned off, which the kernel only tells the windows:
//! this has one, which is never seen. And whether somebody is using it, and what it runs on.

use crate::{events, manager, tasks};
use ordenes::line::wide;

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        owner: usize,
        menu: usize,
        instance: usize,
        parameter: usize,
    ) -> usize;
    fn DefWindowProcW(window: usize, message: u32, first: usize, second: usize) -> isize;
    fn DispatchMessageW(message: *const [u64; 6]) -> isize;
    fn GetLastInputInfo(input: *mut [u32; 2]) -> i32;
    fn GetMessageW(message: *mut [u64; 6], window: usize, first: u32, last: u32) -> i32;
    fn RegisterClassW(class: *const Class) -> u16;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemPowerStatus(status: *mut [u8; 12]) -> i32;
    fn GetTickCount() -> u32;
}

/// How long nobody has touched the keyboard or the mouse for.
pub fn idle_seconds() -> i64 {
    let mut input = [8, 0];
    // SAFETY: the first number is the size.
    unsafe {
        match GetLastInputInfo(&mut input) {
            0 => 0,
            _ => (GetTickCount().wrapping_sub(input[1]) / 1000) as i64,
        }
    }
}

pub fn is_on_battery() -> bool {
    let mut status = [0xFF; 12];
    // SAFETY: that is the size of the structure. The first byte is whether it is plugged in.
    unsafe { GetSystemPowerStatus(&mut status) != 0 && status[0] == 0 }
}

/// `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(usize, u32, usize, usize) -> isize,
    extra: [i32; 2],
    rest: [usize; 5],
    name: *const u16,
}

unsafe extern "system" fn procedure(
    window: usize,
    message: u32,
    first: usize,
    second: usize,
) -> isize {
    const END_SESSION: u32 = 0x16;
    if message == END_SESSION && first != 0 {
        tasks::close();
        manager::close();
        events::close();
        return 0;
    }
    // SAFETY: they are those that it has received.
    unsafe { DefWindowProcW(window, message, first, second) }
}

pub fn watch() {
    /// Neither on the taskbar nor among those that can be switched to.
    const TOOL: u32 = 0x80;
    const POPUP: u32 = 0x8000_0000;
    let name = wide("mi-os services");
    let class = Class {
        style: 0,
        procedure,
        extra: [0; 2],
        rest: [0; 5],
        name: name.as_ptr(),
    };
    let mut message = [0; 6];
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        RegisterClassW(&class);
        let name = name.as_ptr();
        CreateWindowExW(TOOL, name, name, POPUP, 0, 0, 0, 0, 0, 0, 0, 0);
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}
