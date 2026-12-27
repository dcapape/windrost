//! `d2d1.dll`: Direct2D no está, y crearlo contesta que no. Las cuentas con matrices y
//! colores, que no lo necesitan, sí. Los programas piden todas por su número.

use crate::{Bool, FALSE, TRUE};

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;

comun::numbers_above!(3000);

comun::numbered! {
    D2D1CreateFactory: create_factory = 1;
    D2D1MakeRotateMatrix: rotation = 2;
    D2D1MakeSkewMatrix: skew = 3;
    D2D1IsMatrixInvertible: is_invertible = 4;
    D2D1InvertMatrix: invert = 5;
    D2D1ConvertColorSpace: convert_color = 6;
    D2D1CreateDevice: create_device = 7;
    D2D1CreateDeviceContext: create_device = 8;
    D2D1SinCos: sine_cosine = 9;
    D2D1Tan: tangent = 10;
    D2D1Vec3Length: length = 11;
    D2D1ComputeMaximumScaleFactor: maximum_scale = 12;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point {
    x: f32,
    y: f32,
}

/// Los puntos son filas: `x' = x·m[0] + y·m[2] + m[4]`.
type Matrix = [f32; 6];

unsafe extern "system" fn create_factory(
    _kind: u32,
    _interface: u64,
    _options: u64,
    target: *mut u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

unsafe extern "system" fn create_device(_source: u64, _options: u64, target: *mut u64) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// En grados y en el sentido del reloj.
unsafe extern "system" fn rotation(angle: f32, center: Point, target: *mut Matrix) {
    let (sine, cosine) = libm::sincosf(angle.to_radians());
    let Point { x, y } = center;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        *target = [
            cosine,
            sine,
            -sine,
            cosine,
            x - x * cosine + y * sine,
            y - x * sine - y * cosine,
        ];
    }
}

unsafe extern "system" fn skew(across: f32, down: f32, center: Point, target: *mut Matrix) {
    let [across, down] = [across, down].map(|angle| libm::tanf(angle.to_radians()));
    // SAFETY: lo garantiza quien llama.
    unsafe { *target = [1.0, down, across, 1.0, -center.y * across, -center.x * down] };
}

fn determinant(matrix: &Matrix) -> f32 {
    matrix[0] * matrix[3] - matrix[1] * matrix[2]
}

unsafe extern "system" fn is_invertible(matrix: *const Matrix) -> Bool {
    // SAFETY: lo garantiza quien llama.
    let value = determinant(unsafe { &*matrix });
    (value != 0.0 && value.is_finite()) as Bool
}

unsafe extern "system" fn invert(matrix: *mut Matrix) -> Bool {
    // SAFETY: lo garantiza quien llama.
    let matrix = unsafe { &mut *matrix };
    let value = determinant(matrix);
    if value == 0.0 || !value.is_finite() {
        return FALSE;
    }
    let [a, b, c, d, x, y] = *matrix;
    *matrix = [d, -b, -c, a, c * y - d * x, b * x - a * y].map(|part| part / value);
    TRUE
}

/// De los colores corrientes (sRGB) a los proporcionales a la luz (scRGB), o al revés.
unsafe extern "system" fn convert_color(
    target: *mut [f32; 4],
    from: u32,
    to: u32,
    color: *const [f32; 4],
) -> *mut [f32; 4] {
    const PLAIN: u32 = 1;
    const LINEAR: u32 = 2;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let [red, green, blue, alpha] = *color;
        let convert = |value: f32| match (from, to) {
            (PLAIN, LINEAR) if value <= 0.04045 => value / 12.92,
            (PLAIN, LINEAR) => libm::powf((value + 0.055) / 1.055, 2.4),
            (LINEAR, PLAIN) if value <= 0.003_130_8 => value * 12.92,
            (LINEAR, PLAIN) => 1.055 * libm::powf(value, 1.0 / 2.4) - 0.055,
            _ => value,
        };
        *target = [convert(red), convert(green), convert(blue), alpha];
    }
    target
}

unsafe extern "system" fn sine_cosine(angle: f32, sine: *mut f32, cosine: *mut f32) {
    // SAFETY: lo garantiza quien llama.
    unsafe { (*sine, *cosine) = libm::sincosf(angle) };
}

extern "system" fn tangent(angle: f32) -> f32 {
    libm::tanf(angle)
}

extern "system" fn length(x: f32, y: f32, z: f32) -> f32 {
    libm::sqrtf(x * x + y * y + z * z)
}

/// Lo que más agranda la matriz, en la dirección en que más lo haga.
unsafe extern "system" fn maximum_scale(matrix: *const Matrix) -> f32 {
    // SAFETY: lo garantiza quien llama.
    let [a, b, c, d, ..] = unsafe { *matrix };
    let half = (a * a + b * b + c * c + d * d) / 2.0;
    let area = a * d - b * c;
    libm::sqrtf(half + libm::sqrtf((half * half - area * area).max(0.0)))
}
