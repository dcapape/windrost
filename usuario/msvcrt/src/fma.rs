//! `fma`: multiplicar y sumar redondeando una sola vez. Se hace con enteros de 128
//! bits, donde el producto de dos `f64` cabe exacto.

/// Exponente del bit más bajo de un `f64`, el menor que se puede guardar.
const LOWEST: i32 = -1074;

/// El valor absoluto, como entero por una potencia de dos.
fn split(x: f64) -> (u128, i32) {
    let bits = x.to_bits();
    let fraction = bits & ((1 << 52) - 1);
    match (bits >> 52 & 0x7FF) as i32 {
        0 => (fraction as u128, LOWEST),
        exponent => ((fraction | 1 << 52) as u128, exponent - 1 + LOWEST),
    }
}

/// Pone el bit más alto en el 125: queda sitio para el acarreo de una suma, y por
/// debajo siempre sobran bits a cero.
fn align((value, exponent): (u128, i32)) -> (u128, i32) {
    let shift = value.leading_zeros() as i32 - 2;
    (value << shift, exponent - shift)
}

/// Desplaza a la derecha; si se pierde algo, queda anotado en el bit más bajo.
fn shift_right(value: u128, count: u32) -> u128 {
    match count {
        0 => value,
        1..128 => value >> count | (value << (128 - count) != 0) as u128,
        _ => (value != 0) as u128,
    }
}

/// `value · 2^exponent`, redondeado al más cercano y, en el medio, al par.
fn round(value: u128, exponent: i32, negative: bool) -> f64 {
    let top = 127 - value.leading_zeros() as i32;
    let drop = (top - 52).max(LOWEST - exponent);
    let biased = exponent + drop - LOWEST + 1;
    let bits = if biased > 0x7FE {
        f64::INFINITY.to_bits()
    } else {
        // Dos bits de más: el del medio y el que dice si había algo debajo.
        let kept = match drop - 2 {
            left @ ..0 => value << -left,
            right => shift_right(value, right as u32),
        } as u64;
        let up = kept & 0b10 != 0 && kept & 0b101 != 0;
        // El bit 52 suma uno al exponente, igual que un acarreo.
        ((biased as u64 - 1) << 52) + (kept >> 2) + up as u64
    };
    f64::from_bits(bits | (negative as u64) << 63)
}

#[unsafe(no_mangle)]
pub extern "C" fn fma(x: f64, y: f64, z: f64) -> f64 {
    if !x.is_finite() || !y.is_finite() || x == 0.0 || y == 0.0 {
        return x * y + z;
    }
    if !z.is_finite() {
        return z;
    }
    let product_negative = x.is_sign_negative() != y.is_sign_negative();
    let ((a, a_exponent), (b, b_exponent)) = (split(x), split(y));
    let product = align((a * b, a_exponent + b_exponent));
    if z == 0.0 {
        return round(product.0, product.1, product_negative);
    }
    let other = align(split(z));
    let product_first = (product.1, product.0) >= (other.1, other.0);
    let (large, small, negative) = match product_first {
        true => (product, other, product_negative),
        false => (other, product, z.is_sign_negative()),
    };
    let small = shift_right(small.0, (large.1 - small.1) as u32);
    let sum = match product_negative == z.is_sign_negative() {
        true => large.0 + small,
        false => large.0 - small,
    };
    match sum {
        0 => 0.0,
        sum => round(sum, large.1, negative),
    }
}

/// El producto cabe exacto en un `f64`. Para no redondear dos veces, si la suma no es
/// exacta se deja impar, y así el segundo redondeo sabe hacia dónde ir.
#[unsafe(no_mangle)]
pub extern "C" fn fmaf(x: f32, y: f32, z: f32) -> f32 {
    let (product, z) = (x as f64 * y as f64, z as f64);
    let sum = product + z;
    if !sum.is_finite() {
        return sum as f32;
    }
    let part = sum - product;
    let error = (product - (sum - part)) + (z - part);
    let mut bits = sum.to_bits();
    if error != 0.0 && bits & 1 == 0 {
        match (error > 0.0) == (sum > 0.0) {
            true => bits += 1,
            false => bits -= 1,
        }
    }
    f64::from_bits(bits) as f32
}
