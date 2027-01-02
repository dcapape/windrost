//! The pace of the composition. No card says when the screen is renewed: it goes by the clock, which
//! is the same one that `DwmFlush` waits for and the one of `QueryPerformanceCounter`.

use crate::{E_INVALIDARG, S_OK, request};
use comun::window::{Composition, REFRESH_RATE, operation};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryPerformanceCounter(count: *mut i64) -> i32;
    fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
}

/// `DWM_TIMING_INFO`. Each screen renewal is numbered, and so is each time that something is
/// composed.
#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
pub struct Timing {
    size: u32,
    refresh_rate: [u32; 2],
    refresh_period: u64,
    compose_rate: [u32; 2],
    renewal: u64,
    refresh: u64,
    dx_refresh: u32,
    compose: u64,
    frame: u64,
    dx_present: u32,
    refresh_of_frame: u64,
    submitted: u64,
    dx_submitted: u32,
    confirmed: u64,
    dx_confirmed: u32,
    refresh_confirmed: u64,
    dx_refresh_confirmed: u32,
    late: u64,
    outstanding: u32,
    displayed: u64,
    displayed_at: u64,
    refresh_displayed: u64,
    complete: u64,
    complete_at: u64,
    pending: u64,
    pending_at: u64,
    /// Those of a window, which since Windows 8.1 cannot be asked for: displayed, complete,
    /// pending, available, dropped, missed, and the renewals and pixels.
    of_window: [u64; 14],
}

const _: () = assert!(size_of::<Timing>() == 292);

fn timing(now: i64, frequency: i64, state: &Composition) -> Timing {
    let (now, frequency) = (now as u64, frequency as u64);
    let rate = REFRESH_RATE as u64;
    // The same sum as in the kernel: whole periods since it was turned on.
    let period = frequency / rate;
    let refresh = now / period;
    let last = state.last as u64;
    Timing {
        size: size_of::<Timing>() as u32,
        refresh_rate: [REFRESH_RATE, 1],
        refresh_period: period,
        compose_rate: [REFRESH_RATE, 1],
        renewal: refresh * period,
        refresh,
        dx_refresh: refresh as u32,
        compose: last,
        frame: state.frames,
        refresh_of_frame: last / period,
        submitted: state.frames + state.is_pending as u64,
        confirmed: state.frames,
        refresh_confirmed: last / period,
        outstanding: state.is_pending,
        displayed: state.frames,
        displayed_at: last,
        refresh_displayed: last / period,
        complete: state.frames,
        complete_at: last,
        pending: state.is_pending as u64,
        ..Timing::default()
    }
}

/// Waits until what the program has drawn is on the screen and it is renewed.
#[unsafe(no_mangle)]
pub extern "system" fn DwmFlush() -> i32 {
    request(operation::WAIT_COMPOSITION, 0, [0; 4], S_OK)
}

/// Only that of the whole desktop: since Windows 8.1, asking for that of a window fails.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmGetCompositionTimingInfo(window: u64, target: *mut Timing) -> i32 {
    // SAFETY: the caller guarantees at least the size that it gives.
    let size = match target.is_null() {
        true => return E_INVALIDARG,
        false => unsafe { target.cast::<u32>().read_unaligned() },
    };
    if window != 0 || size as usize != size_of::<Timing>() {
        return E_INVALIDARG;
    }
    let (mut now, mut frequency) = (0, 0);
    let mut state = Composition::default();
    let asked = [&raw mut state as u64, 0, 0, 0];
    let done = request(operation::COMPOSITION, 0, asked, E_INVALIDARG);
    if done == S_OK {
        // SAFETY: the same, and the pointers are valid during the calls.
        unsafe {
            QueryPerformanceCounter(&mut now);
            QueryPerformanceFrequency(&mut frequency);
            target.write_unaligned(timing(now, frequency, &state));
        }
    }
    done
}
