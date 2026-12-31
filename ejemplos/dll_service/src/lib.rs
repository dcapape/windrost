//! A service that is a DLL, for `service_control.rs`: `svchost.exe` opens it. It leaves in a file
//! its name, the program where it is and what it has been told.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::{env, fs};

const FOLDER: &str = r"C:\Users\usuario\service-control";
const STOPPED: u32 = 1;
const RUNNING: u32 = 4;

/// Whoever uses it gives a number from one: up to four services can be here at once.
static HANDLES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegisterServiceCtrlHandlerExW(
        name: *const u16,
        handler: unsafe extern "system" fn(u32, u32, *const c_void, usize) -> u32,
        context: usize,
    ) -> u64;
    fn SetServiceStatus(handle: u64, status: *const [u32; 7]) -> i32;
}

fn tell(which: usize, state: u32) {
    const STOP: u32 = 1;
    const SHARED: u32 = 0x20;
    let accepted = if state == RUNNING { STOP } else { 0 };
    // SAFETY: the pointer is valid during the call.
    unsafe {
        SetServiceStatus(
            HANDLES[which].load(Relaxed),
            &[SHARED, state, accepted, 0, 0, 0, 0],
        )
    };
}

unsafe extern "system" fn handle(code: u32, _: u32, _: *const c_void, which: usize) -> u32 {
    if code == 1 {
        tell(which, STOPPED);
    }
    0
}

/// It returns as soon as it runs, as the ones of Windows do.
fn serve(entry: &str, arguments: *const *const u16) {
    // SAFETY: the first one is always the name, which ends in a null.
    let (pointer, name) = unsafe {
        let name = *arguments;
        let length = (0..).take_while(|&at| *name.add(at) != 0).count();
        (
            name,
            String::from_utf16_lossy(std::slice::from_raw_parts(name, length)),
        )
    };
    let which = HANDLES
        .iter()
        .position(|one| one.compare_exchange(0, 1, Relaxed, Relaxed).is_ok());
    let which = which.unwrap_or(0);
    // SAFETY: the name is valid during the call.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(pointer, handle, which) };
    HANDLES[which].store(handle, Relaxed);
    let line: Vec<String> = env::args().skip(1).collect();
    let text = format!("{entry} {} {}", std::process::id(), line.join(" "));
    let _ = fs::write(format!(r"{FOLDER}\{name}.dll.txt"), text);
    tell(which, RUNNING);
}

/// # Safety
///
/// The arguments have to be those of a service.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ServiceMain(_count: u32, arguments: *const *const u16) {
    serve("ServiceMain", arguments);
}

/// # Safety
///
/// The arguments have to be those of a service.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AnotherMain(_count: u32, arguments: *const *const u16) {
    serve("AnotherMain", arguments);
}
