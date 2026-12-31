//! A service that is a whole program, for the service manager. Windrost Update uses it too.

use ordenes::line::wide;
use ordenes::manager::Answer;
use std::ffi::c_void;
use std::io::Error;
use std::ptr::null;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

const STOPPED: u32 = 1;
const RUNNING: u32 = 4;

type Main = unsafe extern "system" fn(count: u32, arguments: *const *const u16);

/// `SERVICE_TABLE_ENTRYW`.
#[repr(C)]
struct Entry {
    name: *const u16,
    main: Option<Main>,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn StartServiceCtrlDispatcherW(table: *const Entry) -> i32;
    fn RegisterServiceCtrlHandlerExW(
        name: *const u16,
        handler: unsafe extern "system" fn(u32, u32, *const c_void, usize) -> u32,
        context: usize,
    ) -> *mut c_void;
    fn SetServiceStatus(service: *mut c_void, status: *const [u32; 7]) -> i32;
}

struct Service {
    name: &'static str,
    start: fn() -> Answer,
    stop: fn(),
}

static SERVICE: OnceLock<Service> = OnceLock::new();
static HANDLE: AtomicUsize = AtomicUsize::new(0);

fn tell(state: u32, error: u32) {
    const OWN: u32 = 0x10;
    /// Stopping it, and turning off the computer.
    const ACCEPTED: u32 = 5;
    let accepted = if state == RUNNING { ACCEPTED } else { 0 };
    let handle = HANDLE.load(SeqCst) as *mut c_void;
    // SAFETY: the pointer is valid during the call.
    unsafe { SetServiceStatus(handle, &[OWN, state, accepted, error, 0, 0, 0]) };
}

unsafe extern "system" fn control(code: u32, _: u32, _: *const c_void, _: usize) -> u32 {
    const STOP: u32 = 1;
    const INTERROGATE: u32 = 4;
    const SHUTDOWN: u32 = 5;
    const NOT_IMPLEMENTED: u32 = 120;
    match code {
        STOP | SHUTDOWN => {
            if let Some(service) = SERVICE.get() {
                (service.stop)();
            }
            tell(STOPPED, 0);
            0
        }
        INTERROGATE => 0,
        _ => NOT_IMPLEMENTED,
    }
}

unsafe extern "system" fn main(_count: u32, _arguments: *const *const u16) {
    let Some(service) = SERVICE.get() else { return };
    let name = wide(service.name);
    // SAFETY: the name ends in a null.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), control, 0) };
    HANDLE.store(handle as usize, SeqCst);
    match (service.start)() {
        Ok(()) => tell(RUNNING, 0),
        Err(error) => tell(STOPPED, error),
    }
}

/// It returns once the service has stopped. Only the service manager can open it.
pub fn run(name: &'static str, start: fn() -> Answer, stop: fn()) -> Answer {
    SERVICE.get_or_init(|| Service { name, start, stop });
    let name = wide(name);
    let table = [
        Entry {
            name: name.as_ptr(),
            main: Some(main),
        },
        Entry {
            name: null(),
            main: None,
        },
    ];
    // SAFETY: the table and the name live until it returns.
    match unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } {
        0 => Err(Error::last_os_error().raw_os_error().unwrap_or(0) as u32),
        _ => Ok(()),
    }
}
