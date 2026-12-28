//! The settings glyphs are painted with (`IDWriteRenderingParams3`).

use crate::object::{Object, Table, query};
use crate::{E_INVALIDARG, S_OK};

const PARAMETERS: [u128; 4] = [
    0x2F0DA53A_2ADD_47CD_82EE_D9EC34688E75,
    0x94413CF4_A6FC_4248_8B50_6674348FCAD3,
    0xF9D711C3_9777_40AE_87E8_3E5AF9BF0948,
    0xB7924BAA_391B_412A_8C5C_E44CC2D867DC,
];

/// The values Windows comes with if they are not touched.
pub const GAMMA: f32 = 1.8;
pub const CONTRAST: f32 = 0.5;

pub struct Values {
    pub gamma: f32,
    pub contrast: f32,
    pub gray_contrast: f32,
    /// How noticeable the color of the edges is: 1 is normal.
    pub color: f32,
    /// `DWRITE_PIXEL_GEOMETRY`.
    geometry: u32,
    /// `DWRITE_RENDERING_MODE1`.
    mode: u32,
    /// `DWRITE_GRID_FIT_MODE`.
    fit: u32,
}

type Parameters = Object<Values>;

static TABLE: Table<11> = Table([
    query_parameters as *const (),
    Parameters::add_reference as *const (),
    Parameters::release as *const (),
    gamma as *const (),
    contrast as *const (),
    color as *const (),
    geometry as *const (),
    mode as *const (),
    gray_contrast as *const (),
    fit as *const (),
    mode_1 as *const (),
]);

unsafe extern "system" fn query_parameters(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &PARAMETERS) }
}

/// The Windows ones.
pub unsafe extern "system" fn normal(_: u64, target: *mut u64) -> i32 {
    const RED_FIRST: u32 = 1;
    let values = Values {
        gamma: GAMMA,
        contrast: CONTRAST,
        gray_contrast: 1.0,
        color: 1.0,
        geometry: RED_FIRST,
        mode: 0,
        fit: 0,
    };
    unsafe { *target = Parameters::create(&TABLE, values) };
    S_OK
}

pub unsafe extern "system" fn of_monitor(this: u64, _monitor: u64, target: *mut u64) -> i32 {
    unsafe { normal(this, target) }
}

pub unsafe extern "system" fn custom(
    this: u64,
    gamma: f32,
    contrast: f32,
    color: f32,
    geometry: u32,
    mode: u32,
    target: *mut u64,
) -> i32 {
    unsafe { custom_1(this, gamma, contrast, 1.0, color, geometry, mode, target) }
}

pub unsafe extern "system" fn custom_1(
    this: u64,
    gamma: f32,
    contrast: f32,
    gray_contrast: f32,
    color: f32,
    geometry: u32,
    mode: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        custom_2(
            this,
            gamma,
            contrast,
            gray_contrast,
            color,
            geometry,
            mode,
            0,
            target,
        )
    }
}

/// It is also the `IDWriteFactory3` one: its modes are the same plus one more.
pub unsafe extern "system" fn custom_2(
    _: u64,
    gamma: f32,
    contrast: f32,
    gray_contrast: f32,
    color: f32,
    geometry: u32,
    mode: u32,
    fit: u32,
    target: *mut u64,
) -> i32 {
    unsafe { *target = 0 };
    let is_right = gamma > 0.0
        && gamma <= 256.0
        && contrast >= 0.0
        && gray_contrast >= 0.0
        && color >= 0.0
        && geometry <= 2
        && mode <= 7
        && fit <= 2;
    if !is_right {
        return E_INVALIDARG;
    }
    let values = Values {
        gamma,
        contrast,
        gray_contrast,
        color,
        geometry,
        mode,
        fit,
    };
    unsafe { *target = Parameters::create(&TABLE, values) };
    S_OK
}

/// Those of an object given by the program. It can only be one of the ones from here.
pub unsafe fn values<'a>(this: u64) -> &'a Values {
    unsafe { &Parameters::at(this).data }
}

unsafe extern "system" fn gamma(this: u64) -> f32 {
    unsafe { values(this) }.gamma
}

unsafe extern "system" fn contrast(this: u64) -> f32 {
    unsafe { values(this) }.contrast
}

unsafe extern "system" fn gray_contrast(this: u64) -> f32 {
    unsafe { values(this) }.gray_contrast
}

unsafe extern "system" fn color(this: u64) -> f32 {
    unsafe { values(this) }.color
}

unsafe extern "system" fn geometry(this: u64) -> u32 {
    unsafe { values(this) }.geometry
}

/// The mode that did not exist before is reported as the most similar of the old ones.
unsafe extern "system" fn mode(this: u64) -> u32 {
    const OUTLINE: u32 = 6;
    const REDUCED: u32 = 7;
    const SMOOTH: u32 = 5;
    match unsafe { values(this) }.mode {
        REDUCED => SMOOTH,
        OUTLINE => OUTLINE,
        mode => mode,
    }
}

unsafe extern "system" fn mode_1(this: u64) -> u32 {
    unsafe { values(this) }.mode
}

unsafe extern "system" fn fit(this: u64) -> u32 {
    unsafe { values(this) }.fit
}
