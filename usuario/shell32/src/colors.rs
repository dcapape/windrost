//! Colores como tono, luminosidad y saturación, de 0 a 240 cada uno. Sigue el ejemplo
//! que publicó Microsoft en su artículo 29240, todo con números enteros.

const HLS: i32 = 240;
const RGB: i32 = 255;
/// El tono de los grises, que no tienen.
const UNDEFINED: i32 = HLS * 2 / 3;

/// Divide redondeando.
fn divide(value: i32, by: i32) -> i32 {
    (value + by / 2) / by
}

fn to_hls(color: u32) -> (i32, i32, i32) {
    let [red, green, blue, _] = color.to_le_bytes().map(i32::from);
    let (high, low) = (red.max(green).max(blue), red.min(green).min(blue));
    let (sum, range) = (high + low, high - low);
    let luminance = (sum * HLS + RGB) / (2 * RGB);
    if range == 0 {
        return (UNDEFINED, luminance, 0);
    }
    let by = if luminance <= HLS / 2 {
        sum
    } else {
        2 * RGB - sum
    };
    let saturation = divide(range * HLS, by);
    let distance = |part: i32| divide((high - part) * (HLS / 6), range);
    let (red_part, green_part, blue_part) = (distance(red), distance(green), distance(blue));
    let hue = if red == high {
        blue_part - green_part
    } else if green == high {
        HLS / 3 + red_part - blue_part
    } else {
        2 * HLS / 3 + green_part - red_part
    };
    (hue.rem_euclid(HLS), luminance, saturation)
}

fn to_rgb(hue: i32, luminance: i32, saturation: i32) -> u32 {
    if saturation == 0 {
        if hue != UNDEFINED {
            return 0; // los grises no tienen otro
        }
        let gray = (luminance * RGB / HLS) as u8;
        return u32::from_le_bytes([gray, gray, gray, 0]);
    }
    let high = if luminance <= HLS / 2 {
        divide(luminance * (HLS + saturation), HLS)
    } else {
        luminance + saturation - divide(luminance * saturation, HLS)
    };
    let low = 2 * luminance - high;
    let part = |hue: i32| {
        let hue = match hue {
            ..0 => hue + HLS,
            _ if hue > HLS => hue - HLS,
            _ => hue,
        };
        let value = if hue < HLS / 6 {
            low + divide((high - low) * hue, HLS / 6)
        } else if hue < HLS / 2 {
            high
        } else if hue < HLS * 2 / 3 {
            low + divide((high - low) * (HLS * 2 / 3 - hue), HLS / 6)
        } else {
            low
        };
        divide(value * RGB, HLS) as u8
    };
    u32::from_le_bytes([part(hue + HLS / 3), part(hue), part(hue - HLS / 3), 0])
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ColorRGBToHLS(
    color: u32,
    hue: *mut u16,
    luminance: *mut u16,
    saturation: *mut u16,
) {
    let (h, l, s) = to_hls(color);
    for (target, value) in [(hue, h), (luminance, l), (saturation, s)] {
        if !target.is_null() {
            unsafe { *target = value as u16 };
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn ColorHLSToRGB(hue: u16, luminance: u16, saturation: u16) -> u32 {
    to_rgb(hue as i32, luminance as i32, saturation as i32)
}

/// Aclara u oscurece. `amount` va en milésimas: de lo que falta hasta el blanco o el
/// negro si `scale`, o de toda la escala.
#[unsafe(no_mangle)]
pub extern "system" fn ColorAdjustLuma(color: u32, amount: i32, scale: i32) -> u32 {
    if amount == 0 {
        return color;
    }
    let (hue, luminance, saturation) = to_hls(color);
    let amount = amount.clamp(-1000, 1000);
    let luminance = if scale == 0 {
        luminance + amount * HLS / 1000
    } else if amount > 0 {
        (luminance * (1000 - amount) + (HLS + 1) * amount) / 1000
    } else {
        luminance * (1000 + amount) / 1000
    };
    to_rgb(hue, luminance.clamp(0, HLS), saturation)
}
