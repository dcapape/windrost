//! Las cuentas con matrices y colores, y los números de todas las funciones: los programas
//! las piden por ellos.

use crate::device::{create_context, create_device};
use crate::factory::create_factory;
use crate::types::{Matrix, Point};

comun::numbered! {
    D2D1CreateFactory: create_factory = 1;
    D2D1MakeRotateMatrix: rotation = 2;
    D2D1MakeSkewMatrix: skew = 3;
    D2D1IsMatrixInvertible: is_invertible = 4;
    D2D1InvertMatrix: invert = 5;
    D2D1ConvertColorSpace: convert_color = 6;
    D2D1CreateDevice: create_device = 7;
    D2D1CreateDeviceContext: create_context = 8;
    D2D1SinCos: sine_cosine = 9;
    D2D1Tan: tangent = 10;
    D2D1Vec3Length: length = 11;
    D2D1ComputeMaximumScaleFactor: maximum_scale = 12;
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

pub fn determinant(matrix: &Matrix) -> f32 {
    matrix[0] * matrix[3] - matrix[1] * matrix[2]
}

unsafe extern "system" fn is_invertible(matrix: *const Matrix) -> i32 {
    // SAFETY: lo garantiza quien llama.
    let value = determinant(unsafe { &*matrix });
    (value != 0.0 && value.is_finite()) as i32
}

unsafe extern "system" fn invert(matrix: *mut Matrix) -> i32 {
    // SAFETY: lo garantiza quien llama.
    let matrix = unsafe { &mut *matrix };
    let value = determinant(matrix);
    if value == 0.0 || !value.is_finite() {
        return 0;
    }
    let [a, b, c, d, x, y] = *matrix;
    *matrix = [d, -b, -c, a, c * y - d * x, b * x - a * y].map(|part| part / value);
    1
}

/// La luz que da un color corriente, y al revés.
pub fn to_light(value: f32) -> f32 {
    match value <= 0.04045 {
        true => value / 12.92,
        false => libm::powf((value + 0.055) / 1.055, 2.4),
    }
}

pub fn from_light(value: f32) -> f32 {
    match value <= 0.003_130_8 {
        true => value * 12.92,
        false => 1.055 * libm::powf(value, 1.0 / 2.4) - 0.055,
    }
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
            (PLAIN, LINEAR) => to_light(value),
            (LINEAR, PLAIN) => from_light(value),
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

/// Los cuatro puntos de dentro de un trozo de malla, que salen de los doce del borde: los que
/// hacen que quede como uno de Coons. Van por filas: `[fila][columna]`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D2D1GetGradientMeshInteriorPointsFromCoonsPatch(
    p00: *const Point,
    p01: *const Point,
    p02: *const Point,
    p03: *const Point,
    p13: *const Point,
    p23: *const Point,
    p33: *const Point,
    p32: *const Point,
    p31: *const Point,
    p30: *const Point,
    p20: *const Point,
    p10: *const Point,
    p11: *mut Point,
    p12: *mut Point,
    p21: *mut Point,
    p22: *mut Point,
) {
    // Desde cada esquina: ella, sus dos vecinos, las dos esquinas de al lado, los vecinos de la
    // de enfrente que quedan en su fila y en su columna, y la de enfrente.
    let corners = [
        (p11, [p00, p01, p10, p03, p30, p31, p13, p33]),
        (p12, [p03, p02, p13, p00, p33, p32, p10, p30]),
        (p21, [p30, p31, p20, p33, p00, p01, p23, p03]),
        (p22, [p33, p32, p23, p30, p03, p02, p20, p00]),
    ];
    const WEIGHTS: [f32; 8] = [-4.0, 6.0, 6.0, -2.0, -2.0, 3.0, 3.0, -1.0];
    for (target, points) in corners {
        let sum = |of: fn(&Point) -> f32| {
            // SAFETY: lo garantiza quien llama.
            let each = points.iter().map(|&point| of(unsafe { &*point }));
            each.zip(WEIGHTS).map(|(part, by)| part * by).sum::<f32>() / 9.0
        };
        let (x, y) = (sum(|point| point.x), sum(|point| point.y));
        // SAFETY: igual.
        unsafe { *target = Point { x, y } };
    }
}
