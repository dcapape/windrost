//! windrost `dwmapi.dll`. In Windows it talks to the desktop compositor, which provides the frames
//! with shadows and the transparencies. Here the windows are composed by the kernel, which has none
//! of that: it answers like a Windows 7 with composition turned off, and the program keeps the
//! ordinary frame. Its colors and its dark mode, though, are changed, because `user32` draws it.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any Windows function.
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

#[allow(dead_code)] // also has what only `combase` uses
#[path = "../../combase/src/object.rs"]
mod object;
mod store;

comun::runtime!();
comun::numbers_above!(1000);

const S_OK: i32 = 0;
const E_HANDLE: i32 = 0x8007_0006_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
/// `ERROR_INSUFFICIENT_BUFFER`.
const TOO_SMALL: i32 = 0x8007_007A_u32 as i32;
const COMPOSITION_DISABLED: i32 = 0x8026_3001_u32 as i32;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetWindowLongW(window: u64, index: i32) -> i32;
    fn GetWindowRect(window: u64, area: *mut [i32; 4]) -> i32;
    fn IsWindow(window: u64) -> i32;
    fn MiosPalette() -> u64;
    fn MiosSetFrameLook(window: u64, attribute: u32, value: u32) -> i32;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_dwmapi(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmIsCompositionEnabled(enabled: *mut i32) -> i32 {
    if enabled.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *enabled = 0 };
    S_OK
}

/// Answers what is known without a compositor: that it does not paint the frame, that the window is
/// not hidden by it and where it is, which is the same as what `GetWindowRect` says.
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
    // SAFETY: quien llama garantiza `size` bytes.
    unsafe {
        if IsWindow(window) == 0 {
            return E_HANDLE;
        }
        match attribute {
            BUTTONS => return COMPOSITION_DISABLED,
            FRAME => {
                const STYLE: i32 = -16;
                const CHILD: i32 = 0x4000_0000;
                // The compositor only knows the top-level windows.
                if GetWindowLongW(window, STYLE) & CHILD != 0 {
                    return E_HANDLE;
                }
                let mut area = [0; 4];
                if GetWindowRect(window, &mut area) == 0 {
                    return E_HANDLE;
                }
                value.cast::<[i32; 4]>().write_unaligned(area);
            }
            _ => value.cast::<u32>().write_unaligned(0),
        }
    }
    S_OK
}

/// The dark title bar and the colors of the frame. A window that belongs to another program cannot be
/// changed from this one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmSetWindowAttribute(
    window: u64,
    attribute: u32,
    value: *const u32,
    size: u32,
) -> i32 {
    const OLD_DARK: u32 = 19;
    const DARK: u32 = 20;
    const BORDER: u32 = 34;
    const TITLE: u32 = 35;
    const TEXT: u32 = 36;
    /// `DWMWA_COLOR_NONE`: without a border. The windows of windrost always have one.
    const NONE: u32 = 0xFFFF_FFFE;
    if !matches!(attribute, OLD_DARK | DARK | BORDER | TITLE | TEXT) {
        return COMPOSITION_DISABLED;
    }
    if value.is_null() || size < 4 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees `size` bytes.
    unsafe {
        let value = value.read_unaligned();
        if IsWindow(window) == 0 {
            return E_HANDLE;
        }
        match attribute {
            BORDER | TITLE | TEXT if value == NONE => COMPOSITION_DISABLED,
            _ if MiosSetFrameLook(window, attribute, value) == 0 => E_HANDLE,
            _ => S_OK,
        }
    }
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

/// The compositor would do the rest.
macro_rules! no_composition {
    ($($name:ident($($kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $kind),*) -> i32 {
            COMPOSITION_DISABLED
        }
    )* };
}

no_composition! {
    DwmExtendFrameIntoClientArea(u64, u64);
    DwmEnableBlurBehindWindow(u64, u64);
    DwmFlush();
    DwmGetCompositionTimingInfo(u64, u64);
    DwmSetIconicThumbnail(u64, u64, u32);
    DwmSetIconicLivePreviewBitmap(u64, u64, u64, u32);
    DwmInvalidateIconicBitmaps(u64);
    DwmEnableMMCSS(i32);
    DwmShowContact(u32, u32);
}

/// As for turning it off, it already is.
pub extern "system" fn enable_composition(enable: u32) -> i32 {
    match enable {
        0 => S_OK,
        _ => COMPOSITION_DISABLED,
    }
}

comun::numbered! {
    DwmEnableComposition: enable_composition = 102;
}

/// Thumbnails of other windows: the compositor draws those too.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DwmRegisterThumbnail(
    _target: u64,
    _source: u64,
    thumbnail: *mut u64,
) -> i32 {
    if thumbnail.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *thumbnail = 0 };
    COMPOSITION_DISABLED
}

macro_rules! no_thumbnail {
    ($($name:ident($($kind:ty),*);)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(_thumbnail: u64 $(, _: $kind)*) -> i32 {
            E_INVALIDARG
        }
    )* };
}

no_thumbnail! {
    DwmUnregisterThumbnail();
    DwmQueryThumbnailSourceSize(u64);
    DwmUpdateThumbnailProperties(u64);
}

/// It handles no messages: that is up to the program or `DefWindowProc`.
#[unsafe(no_mangle)]
pub extern "system" fn DwmDefWindowProc(
    _window: u64,
    _message: u32,
    _wparam: u64,
    _lparam: u64,
    _result: u64,
) -> i32 {
    0
}

no_composition! {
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
