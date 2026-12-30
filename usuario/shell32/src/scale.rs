//! What `shcore.dll` knows about how much each screen enlarges things. `user32.dll` has the same
//! functions under other names of DLL; here there is a single scale, which it decides.

/// `PROCESS_PER_MONITOR_DPI_AWARE`: each screen with its scale.
const PER_MONITOR: i32 = 2;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetDpiForSystem() -> u32;
}

fn dpi() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { GetDpiForSystem() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDpiForMonitor(
    _monitor: u64,
    _kind: i32,
    across: *mut u32,
    down: *mut u32,
) -> i32 {
    if across.is_null() || down.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { (*across, *down) = (dpi(), dpi()) };
    0
}

/// With a single scale it does not matter what is requested.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessDpiAwareness(wanted: i32) -> i32 {
    match wanted {
        0..=PER_MONITOR => 0,
        _ => E_INVALIDARG,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessDpiAwareness(_process: u64, target: *mut i32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = PER_MONITOR };
    0
}

/// As a percentage.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetScaleFactorForMonitor(_monitor: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = dpi() * 100 / 96 };
    0
}
