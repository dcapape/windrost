//! Palettes and color adjustments. The screen has 32 bits per pixel, so no palette changes what is
//! seen: they only store the colors they are given.

use crate::objects::{Object, table};
use crate::{
    Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, NtUserWindowControl, TRUE, fail, swap,
};
use alloc::vec::Vec;
use comun::window::operation;

const INVALID_COLOR: u32 = u32::MAX;

/// The twenty of `DEFAULT_PALETTE`, as `PALETTEENTRY` (red in the low byte).
pub const STOCK: [u32; 20] = [
    0x00_0000, 0x00_0080, 0x00_8000, 0x00_8080, 0x80_0000, 0x80_0080, 0x80_8000, 0xC0_C0C0,
    0xC0_DCC0, 0xF0_CAA6, 0xF0_FBFF, 0xA4_A0A0, 0x80_8080, 0x00_00FF, 0x00_FF00, 0x00_FFFF,
    0xFF_0000, 0xFF_00FF, 0xFF_FF00, 0xFF_FFFF,
];

/// `LOGPALETTE`: version, how many and the colors.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePalette(palette: *const u16) -> u64 {
    const VERSION: u16 = 0x300;
    const MOST: u16 = 1024;
    if palette.is_null() {
        return fail(INVALID_PARAMETER) as u64;
    }
    // SAFETY: the caller guarantees that they are all there.
    unsafe {
        let count = palette.add(1).read_unaligned();
        if palette.read_unaligned() != VERSION || count == 0 || count > MOST {
            return fail(INVALID_PARAMETER) as u64;
        }
        let entries = palette.add(2).cast::<u32>();
        let entries = (0..count as usize).map(|at| entries.add(at).read_unaligned());
        table().add(Object::Palette(entries.collect()))
    }
}

/// A cube of six levels of each color, and grays.
#[unsafe(no_mangle)]
pub extern "system" fn CreateHalftonePalette(_: u64) -> u64 {
    let mut entries = STOCK[..10].to_vec();
    for index in 0..216 {
        let level = |part: u32| part % 6 * 51;
        entries.push(level(index) | level(index / 6) << 8 | level(index / 36) << 16);
    }
    entries.extend((1..=20).map(|step| step * 12 * 0x01_0101));
    entries.extend(&STOCK[10..]);
    table().add(Object::Palette(entries))
}

/// Does something with the colors of a palette, or gives zero if it is not one.
fn with(palette: u64, action: impl FnOnce(&mut Vec<u32>) -> u32) -> u32 {
    match table().get_mut(palette) {
        Some(Object::Palette(entries)) => action(entries),
        _ => fail(INVALID_HANDLE) as u32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPaletteEntries(
    palette: u64,
    start: u32,
    count: u32,
    target: *mut u32,
) -> u32 {
    with(palette, |entries| {
        if target.is_null() {
            return entries.len() as u32;
        }
        let wanted = entries.iter().skip(start as usize).take(count as usize);
        let mut given = 0;
        for &entry in wanted {
            // SAFETY: caben `count`.
            unsafe { target.add(given as usize).write_unaligned(entry) };
            given += 1;
        }
        given
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetPaletteEntries(
    palette: u64,
    start: u32,
    count: u32,
    source: *const u32,
) -> u32 {
    if source.is_null() {
        return fail(INVALID_PARAMETER) as u32;
    }
    with(palette, |entries| {
        let changed = entries.iter_mut().skip(start as usize).take(count as usize);
        let mut taken = 0;
        for entry in changed {
            // SAFETY: hay `count`.
            *entry = unsafe { source.add(taken as usize).read_unaligned() };
            taken += 1;
        }
        taken
    })
}

/// Changing them on the spot is only noticeable on a screen with a palette.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AnimatePalette(
    palette: u64,
    start: u32,
    count: u32,
    source: *const u32,
) -> Bool {
    (unsafe { SetPaletteEntries(palette, start, count, source) } != 0) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn ResizePalette(palette: u64, count: u32) -> Bool {
    if !(1..=1024).contains(&count) {
        return fail(INVALID_PARAMETER);
    }
    with(palette, |entries| {
        entries.resize(count as usize, 0);
        TRUE as u32
    }) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNearestPaletteIndex(palette: u64, color: u32) -> u32 {
    let entries = match table().get(palette) {
        Some(Object::Palette(entries)) => entries.clone(),
        _ => {
            fail(INVALID_HANDLE);
            return INVALID_COLOR;
        }
    };
    // With `PALETTEINDEX`, the color itself already says so.
    if color >> 24 == 1 {
        return (color & 0xFFFF).min(entries.len() as u32 - 1);
    }
    let away = |other: &u32| -> u32 {
        let part = |shift: u32| {
            (color >> shift & 0xFF)
                .abs_diff(other >> shift & 0xFF)
                .pow(2)
        };
        part(0) + part(8) + part(16)
    };
    let nearest = entries
        .iter()
        .enumerate()
        .min_by_key(|(_, entry)| away(entry));
    nearest.map_or(0, |(index, _)| index as u32)
}

#[unsafe(no_mangle)]
pub extern "system" fn SelectPalette(context: u64, palette: u64, _background: Bool) -> u64 {
    let mut table = table();
    if !matches!(table.get(palette), Some(Object::Palette(_))) {
        return fail(INVALID_HANDLE) as u64;
    }
    match table.context(context) {
        Some(context) => core::mem::replace(&mut context.state.palette, palette),
        None => fail(INVALID_HANDLE) as u64,
    }
}

/// There are no system palettes: with 32 bits per pixel they are not needed.
#[unsafe(no_mangle)]
pub extern "system" fn RealizePalette(_: u64) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemPaletteEntries(_: u64, _: u32, _: u32, _: u64) -> u32 {
    0
}

/// `SYSPAL_ERROR`: the screen has no palette.
#[unsafe(no_mangle)]
pub extern "system" fn GetSystemPaletteUse(_: u64) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SetSystemPaletteUse(_: u64, _: u32) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn UpdateColors(context: u64) -> Bool {
    match table().context(context) {
        Some(_) => TRUE,
        None => fail(INVALID_HANDLE),
    }
}

/// The color that would be seen when asking for that one.
#[unsafe(no_mangle)]
pub extern "system" fn GetNearestColor(context: u64, color: u32) -> u32 {
    let mut table = table();
    let Some(context) = table.context(context) else {
        fail(INVALID_HANDLE);
        return INVALID_COLOR;
    };
    if color >> 24 != 1 {
        return color & 0xFF_FFFF;
    }
    let palette = context.state.palette;
    match table.get(palette) {
        Some(Object::Palette(entries)) => {
            let index = (color & 0xFFFF) as usize;
            entries
                .get(index)
                .or(entries.first())
                .map_or(0, |entry| entry & 0xFF_FFFF)
        }
        _ => 0,
    }
}

/// A `COLORREF` as a pixel. Those that give a palette number are looked up in the usual one.
pub fn pixel(color: u32) -> u32 {
    match color >> 24 {
        1 => swap(STOCK.get((color & 0xFFFF) as usize).copied().unwrap_or(0)),
        _ => swap(color),
    }
}

// Color adjustments.

/// `COLORADJUSTMENT` without changing anything: size, options, light, gammas, black, white,
/// contrast, brightness, color and tint.
pub const ADJUSTMENT: [u16; 12] = [24, 0, 0, 10000, 10000, 10000, 0, 10000, 0, 0, 0, 0];

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetColorAdjustment(context: u64, source: *const [u16; 12]) -> Bool {
    if source.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    let wanted = unsafe { source.read_unaligned() };
    match table().context(context) {
        Some(context) if wanted[0] == ADJUSTMENT[0] => {
            context.state.adjustment = wanted;
            TRUE
        }
        Some(_) => fail(INVALID_PARAMETER),
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetColorAdjustment(context: u64, target: *mut [u16; 12]) -> Bool {
    match table().context(context) {
        Some(context) if !target.is_null() => {
            // SAFETY: the caller guarantees it.
            unsafe { target.write_unaligned(context.state.adjustment) };
            TRUE
        }
        _ => fail(INVALID_HANDLE),
    }
}

type Ramp = [u16; 768];

/// What each level of each color of the screen becomes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDeviceGammaRamp(context: u64, target: *mut Ramp) -> Bool {
    if table().context(context).is_none() || target.is_null() {
        return fail(INVALID_HANDLE);
    }
    let mut ramp: Ramp = core::array::from_fn(|at| (at % 256) as u16 * 0x101);
    // SAFETY: the kernel fills in the variable if some program has set one, and the caller
    // guarantees the rest.
    unsafe {
        let own = &raw mut ramp as u64;
        _ = NtUserWindowControl(operation::DISPLAY_RAMP, 0, own, 0, 0, 0);
        target.write_unaligned(ramp);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDeviceGammaRamp(context: u64, ramp: *const Ramp) -> Bool {
    if table().context(context).is_none() || ramp.is_null() {
        return fail(INVALID_HANDLE);
    }
    // SAFETY: the caller guarantees it, and the kernel copies it.
    let status = unsafe {
        let own = ramp.read_unaligned();
        NtUserWindowControl(
            operation::SET_DISPLAY_RAMP,
            0,
            &raw const own as u64,
            0,
            0,
            0,
        )
    };
    status.is_success() as Bool
}

// Color profiles: the screen has none.

/// `ERROR_PROFILE_NOT_FOUND`.
const PROFILE_NOT_FOUND: u32 = 2016;

#[unsafe(no_mangle)]
pub extern "system" fn GetICMProfileW(_: u64, _: u64, _: u64) -> Bool {
    fail(PROFILE_NOT_FOUND)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetICMProfileA(_: u64, _: u64, _: u64) -> Bool {
    fail(PROFILE_NOT_FOUND)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetICMProfileW(_: u64, _: u64) -> Bool {
    fail(PROFILE_NOT_FOUND)
}

/// `-1`: there are none to enumerate.
#[unsafe(no_mangle)]
pub extern "system" fn EnumICMProfilesW(_: u64, _: u64, _: u64) -> i32 {
    -1
}

/// It can only be left off or queried.
#[unsafe(no_mangle)]
pub extern "system" fn SetICMMode(_: u64, mode: i32) -> i32 {
    const OFF: i32 = 1;
    const QUERY: i32 = 3;
    match mode {
        OFF => TRUE,
        QUERY => OFF,
        _ => FALSE,
    }
}

/// Without comparing against any profile, all of them can be seen.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckColorsInGamut(
    _: u64,
    _colors: *const u8,
    target: *mut u8,
    count: u32,
) -> Bool {
    if target.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: there is one byte per color.
    unsafe { target.write_bytes(0, count as usize) };
    TRUE
}

/// The ones that need a profile to do anything.
macro_rules! without_profile {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            fail(PROFILE_NOT_FOUND) as u64
        }
    )* };
}

without_profile! {
    ColorCorrectPalette ColorMatchToTarget CreateColorSpaceW DeleteColorSpace SetColorSpace
    GetLogColorSpaceW GetColorSpace
}
