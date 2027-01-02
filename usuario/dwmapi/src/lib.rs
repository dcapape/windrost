//! windrost `dwmapi.dll`. In Windows it talks to the desktop compositor, `dwm.exe`. Here the kernel
//! composes the windows (`kernel/src/window/composition.rs`), always, as since Windows 8: the frame
//! goes into the client area, the opacity of each pixel counts where the program says, windows are
//! cloaked and seen reduced inside others, and programs can follow its pace (`timing.rs`). There is
//! neither blur nor the materials of Windows 11: asking for them fails.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

use comun::nt::Status;
use comun::window::operation;

#[allow(dead_code)] // also has what only `combase` uses
#[path = "../../combase/src/object.rs"]
mod object;
mod store;
mod thumbnail;
mod timing;

comun::runtime!();
comun::numbers_above!(1000);

const S_OK: i32 = 0;
const E_HANDLE: i32 = 0x8007_0006_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
/// `ERROR_INSUFFICIENT_BUFFER`.
const TOO_SMALL: i32 = 0x8007_007A_u32 as i32;
const COMPOSITION_DISABLED: i32 = 0x8026_3001_u32 as i32;

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowLongW(window: u64, index: i32) -> i32;
    fn GetWindowThreadProcessId(window: u64, process: *mut u32) -> u32;
    fn IsWindow(window: u64) -> i32;
    fn MiosButtonArea(window: u64, area: *mut [i32; 4]) -> i32;
    fn MiosExtendFrame(window: u64, margins: *const [i32; 4]) -> i32;
    fn MiosHitGlass(window: u64, x: i32, y: i32) -> i32;
    fn MiosPalette() -> u64;
    fn MiosSeenFrame(window: u64, area: *mut [i32; 4]) -> i32;
    fn MiosSetClear(window: u64, is_clear: i32) -> i32;
    fn MiosSetFrameLook(window: u64, attribute: u32, value: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcessId() -> u32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtUserWindowControl(what: u32, window: u64, a: u64, b: u64, c: u64, d: u64) -> Status;
}

/// What the kernel does. `wrong` is the answer if it refuses.
fn request(what: u32, window: u64, [a, b, c, d]: [u64; 4], wrong: i32) -> i32 {
    // SAFETY: the kernel checks the pointers.
    match unsafe { NtUserWindowControl(what, window, a, b, c, d) }.is_success() {
        true => S_OK,
        false => wrong,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_dwmapi(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// It always is, and cannot be turned off.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmIsCompositionEnabled(enabled: *mut i32) -> i32 {
    if enabled.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *enabled = 1 };
    S_OK
}

/// The compositor only knows the top-level windows.
fn is_main(window: u64) -> bool {
    const STYLE: i32 = -16;
    const CHILD: i32 = 0x4000_0000;
    // SAFETY: one that is not there only fails.
    unsafe { IsWindow(window) != 0 && GetWindowLongW(window, STYLE) & CHILD == 0 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmGetWindowAttribute(
    window: u64,
    attribute: u32,
    value: *mut u8,
    size: u32,
) -> i32 {
    const FRAME_RENDERED: u32 = 1;
    const BUTTONS: u32 = 5;
    const FRAME: u32 = 9;
    const CLOAKED: u32 = 14;
    /// `WS_CAPTION`, which is the border and the title.
    const HAS_FRAME: i32 = 0x00C0_0000;
    const STYLE: i32 = -16;
    let needed = match attribute {
        FRAME_RENDERED | CLOAKED => size_of::<u32>(),
        BUTTONS | FRAME => size_of::<[i32; 4]>(),
        _ => return E_INVALIDARG,
    };
    if value.is_null() || size < 4 {
        return E_INVALIDARG;
    }
    if (size as usize) < needed {
        return TOO_SMALL;
    }
    // SAFETY: the caller guarantees `size` bytes.
    unsafe {
        if IsWindow(window) == 0 || attribute != CLOAKED && !is_main(window) {
            return E_HANDLE;
        }
        match attribute {
            BUTTONS | FRAME => {
                let mut area = [0; 4];
                let found = match attribute {
                    FRAME => MiosSeenFrame(window, &mut area),
                    _ => MiosButtonArea(window, &mut area),
                };
                if found == 0 {
                    return E_HANDLE;
                }
                value.cast::<[i32; 4]>().write_unaligned(area);
            }
            CLOAKED => {
                let mut is_cloaked = 0u32;
                let target = &raw mut is_cloaked as u64;
                let done = request(operation::IS_CLOAKED, window, [target, 0, 0, 0], E_HANDLE);
                if done != S_OK {
                    return done;
                }
                // `DWM_CLOAKED_APP`: only its own program can.
                value.cast::<u32>().write_unaligned(is_cloaked);
            }
            _ => {
                let has_frame = GetWindowLongW(window, STYLE) & HAS_FRAME == HAS_FRAME;
                value.cast::<u32>().write_unaligned(has_frame as u32);
            }
        }
    }
    S_OK
}

/// The dark title bar, the colors of the frame and whether the window is cloaked. A window that
/// belongs to another program cannot be changed from this one. What does not exist here and a program
/// wants to be without, like the animations, is as it wants.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmSetWindowAttribute(
    window: u64,
    attribute: u32,
    value: *const u32,
    size: u32,
) -> i32 {
    const FRAME_POLICY: u32 = 2;
    const WITHOUT_TRANSITIONS: u32 = 3;
    const WITHOUT_PEEK: u32 = 11;
    const NOT_IN_PEEK: u32 = 12;
    const CLOAK: u32 = 13;
    const OLD_DARK: u32 = 19;
    const DARK: u32 = 20;
    /// How round the corners are. It is only a preference, and here they never are.
    const CORNERS: u32 = 33;
    const BORDER: u32 = 34;
    const TITLE: u32 = 35;
    const TEXT: u32 = 36;
    const BACKDROP: u32 = 38;
    /// `DWMNCRP_DISABLED`: the frame of before Windows Vista.
    const OLD_FRAME: u32 = 1;
    /// `DWMSBT_NONE`. Above it there are only materials.
    const NO_BACKDROP: u32 = 1;
    /// `DWMWA_COLOR_NONE`: without a border. The windows of windrost always have one.
    const NONE: u32 = 0xFFFF_FFFE;
    let is_known = matches!(
        attribute,
        FRAME_POLICY..=WITHOUT_TRANSITIONS
            | WITHOUT_PEEK..=CLOAK
            | OLD_DARK..=DARK
            | CORNERS..=TEXT
            | BACKDROP
    );
    if !is_known || value.is_null() || size < 4 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees `size` bytes.
    unsafe {
        let value = value.read_unaligned();
        if IsWindow(window) == 0 {
            return E_HANDLE;
        }
        match attribute {
            FRAME_POLICY if value == OLD_FRAME => E_INVALIDARG,
            BACKDROP if value > NO_BACKDROP => E_INVALIDARG,
            BORDER | TITLE | TEXT if value == NONE => E_INVALIDARG,
            FRAME_POLICY | WITHOUT_TRANSITIONS | WITHOUT_PEEK | NOT_IN_PEEK | CORNERS
            | BACKDROP => S_OK,
            CLOAK => {
                let asked = [(value != 0) as u64, 0, 0, 0];
                request(operation::SET_CLOAK, window, asked, E_HANDLE)
            }
            _ if MiosSetFrameLook(window, attribute, value) == 0 => E_HANDLE,
            _ => S_OK,
        }
    }
}

/// Whether it is a top-level window of this program, which are those that it can change.
fn is_own(window: u64) -> bool {
    let mut process = 0;
    // SAFETY: the pointer is valid during the call.
    is_main(window)
        && unsafe {
            GetWindowThreadProcessId(window, &mut process);
            process == GetCurrentProcessId()
        }
}

/// The frame goes as much into the client area as it says. With a negative margin, everywhere.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmExtendFrameIntoClientArea(
    window: u64,
    margins: *const [i32; 4],
) -> i32 {
    if margins.is_null() {
        return E_INVALIDARG;
    }
    if !is_own(window) {
        return E_HANDLE;
    }
    // SAFETY: the caller guarantees the margins.
    match unsafe { MiosExtendFrame(window, margins) } {
        0 => E_HANDLE,
        _ => S_OK,
    }
}

/// `DWM_BLURBEHIND`.
#[repr(C, packed)]
pub struct BlurBehind {
    flags: u32,
    is_enabled: i32,
    region: u64,
    is_maximized: i32,
}

const _: () = assert!(size_of::<BlurBehind>() == 20);

/// As since Windows 8, nothing is blurred: it makes the opacity of each pixel count, in the whole
/// client area whatever the region.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmEnableBlurBehindWindow(
    window: u64,
    blur: *const BlurBehind,
) -> i32 {
    const HAS_ENABLED: u32 = 1;
    const ALL: u32 = 7;
    if blur.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    let BlurBehind {
        flags, is_enabled, ..
    } = unsafe { blur.read_unaligned() };
    if flags & !ALL != 0 {
        return E_INVALIDARG;
    }
    if !is_own(window) {
        return E_HANDLE;
    }
    // SAFETY: the window has just been checked.
    if flags & HAS_ENABLED != 0 && unsafe { MiosSetClear(window, is_enabled) } == 0 {
        return E_HANDLE;
    }
    S_OK
}

/// The accent, as `0xAARRGGBB`. Nothing lets see what is behind.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmGetColorizationColor(color: *mut u32, opaque: *mut i32) -> i32 {
    /// The one that Windows keeps with the usual accent.
    const OPACITY: u8 = 0xC4;
    if color.is_null() || opaque.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees both.
    unsafe {
        let [red, green, blue, _] = (MiosPalette() as u32).to_le_bytes();
        color.write(u32::from_be_bytes([OPACITY, red, green, blue]));
        opaque.write(1);
    }
    S_OK
}

/// The thumbnails that a program draws itself are only for the windows with `DWMWA_HAS_ICONIC_BITMAP`,
/// and here none can have it: nobody would ask for them.
macro_rules! answers {
    ($($answer:ident { $($name:ident($($kind:ty),*);)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $kind),*) -> i32 {
            $answer
        }
    )*)* };
}

answers! {
    E_INVALIDARG {
        DwmSetIconicThumbnail(u64, u64, u32);
        DwmSetIconicLivePreviewBitmap(u64, u64, u64, u32);
        DwmInvalidateIconicBitmaps(u64);
    }
    // The thread that composes already goes before the programs.
    S_OK {
        DwmEnableMMCSS(i32);
    }
    // Those that Windows no longer has either, and the touch screen.
    E_NOTIMPL {
        DwmShowContact(u32, u32);
        DwmGetTransportAttributes(u64, u64, u64);
        DwmGetGraphicsStreamClient(u32, u64);
        DwmGetGraphicsStreamTransformHint(u32, u64);
        DwmModifyPreviousDxFrameDuration(u64, i32, i32);
        DwmSetDxFrameDuration(u64, i32);
        DwmSetPresentParameters(u64, u64);
        DwmAttachMilContent(u64);
        DwmDetachMilContent(u64);
        DwmRenderGesture(u32, u32, u64, u64);
        DwmTetherContact(u32, i32, u64);
        DwmTransitionOwnedWindow(u64, u32);
    }
}

/// As since Windows 8, it says yes and does nothing.
pub extern "system" fn enable_composition(_enable: u32) -> i32 {
    S_OK
}

comun::numbered! {
    DwmEnableComposition: enable_composition = 102;
}

/// The title buttons that are seen behind the client area, when the program has taken over the place
/// of the title. The rest is up to it or to `DefWindowProc`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmDefWindowProc(
    window: u64,
    message: u32,
    _wparam: u64,
    lparam: u64,
    result: *mut u64,
) -> i32 {
    const HIT_TEST: u32 = 0x84;
    if message != HIT_TEST || result.is_null() {
        return 0;
    }
    let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
    // SAFETY: the caller guarantees the result.
    unsafe {
        match MiosHitGlass(window, x, y) {
            0 => 0,
            zone => {
                result.write(zone as u64);
                1
            }
        }
    }
}

/// Windows are not grouped into tabs: there is nothing to do before moving them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmGetUnmetTabRequirements(_window: u64, unmet: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        match unmet.is_null() {
            true => E_INVALIDARG,
            false => {
                *unmet = 0;
                S_OK
            }
        }
    }
}

// --- `dcomp`: layers that the compositor joins ---

macro_rules! no_layers {
    ($($name:ident($($argument:ident)*))*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($argument: u64,)* target: *mut u64) -> i32 {
            if target.is_null() {
                return E_INVALIDARG;
            }
            // SAFETY: the caller guarantees it.
            unsafe { *target = 0 };
            COMPOSITION_DISABLED
        }
    )* };
}

no_layers! {
    DCompositionCreateDevice(_dxgi _interface)
    DCompositionCreateDevice2(_device _interface)
    DCompositionCreateDevice3(_device _interface)
    DCompositionCreateSurfaceHandle(_access _security)
}
