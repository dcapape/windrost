//! Lo que `ITextFont2` añade al formato de las letras.

use super::*;
use crate::format::extra;

pub extern "system" fn absent(_: u64) -> i32 {
    E_NOTIMPL
}

/// Las que tiene de más, que aquí son ninguna.
pub unsafe extern "system" fn count(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = 0 };
    S_OK
}

/// Lo que solo vale en fórmulas o en otras lenguas: siempre apagado, y cambiarlo no hace
/// nada, como en Windows.
pub unsafe extern "system" fn off(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = FALSE };
    S_OK
}

pub extern "system" fn ignore(_: u64, _: i32) -> i32 {
    S_OK
}

/// Lo que ningún formato dice.
pub unsafe extern "system" fn unsaid(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = UNDEFINED };
    S_OK
}

pub extern "system" fn ignore_up_to<const MOST: i32>(_: u64, value: i32) -> i32 {
    if (0..=MOST).contains(&value) || value == UNDEFINED {
        return S_OK;
    }
    E_INVALIDARG
}

pub unsafe extern "system" fn unsaid_real(_: u64, target: *mut f32) -> i32 {
    unsafe { *target = UNDEFINED as f32 };
    S_OK
}

pub extern "system" fn ignore_real(_: u64, _: f32) -> i32 {
    S_OK
}

/// El juego de letras de cada una de las primeras `tomCharRep…`, y al revés.
const CHARSETS: [u8; 19] = [
    0, 238, 204, 161, 162, 177, 178, 186, 163, 1, 2, 222, 128, 134, 129, 136, 254, 255, 77,
];

pub struct Repertoire;
impl Number for Repertoire {
    const MASK: u32 = mask::CHARSET;
    fn is_valid(value: i32) -> bool {
        const MOST: i32 = 99;
        (0..=MOST).contains(&value)
    }
    fn get(letter: &Letter) -> i32 {
        const DEFAULT: usize = 9;
        let found = CHARSETS.iter().position(|&set| set == letter.charset);
        found.unwrap_or(DEFAULT) as i32
    }
    fn set(letter: &mut Letter, value: i32) {
        // Los demás no tienen un número propio.
        letter.charset = CHARSETS.get(value as usize).copied().unwrap_or(1);
    }
}

/// Un número del programa.
pub struct Cookie;
impl Number for Cookie {
    const MASK: u32 = mask::COOKIE;
    fn is_valid(_: i32) -> bool {
        true
    }
    fn get(letter: &Letter) -> i32 {
        letter.cookie
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.cookie = value;
    }
}

/// Lo que se levanta de la base, en veinteavos de punto. Deja la letra pequeña.
pub struct Raise;
impl Number for Raise {
    const MASK: u32 = mask::OFFSET | effect::RAISED;
    fn is_valid(value: i32) -> bool {
        i16::try_from(value).is_ok()
    }
    fn get(letter: &Letter) -> i32 {
        letter.offset
    }
    fn set(letter: &mut Letter, value: i32) {
        letter.offset = value;
        letter.set(effect::RAISED, false);
        letter.set(effect::SUPERSCRIPT, value > 0);
        letter.set(effect::SUBSCRIPT, value < 0);
    }
}

/// Un sí o un no de los que no caben en `CHARFORMAT`.
pub unsafe extern "system" fn more<const BIT: u8>(this: u64, target: *mut i32) -> i32 {
    unsafe {
        take(this, target, mask::EXTRA, UNDEFINED, |letter| {
            as_bool(letter.extra & BIT != 0)
        })
    }
}

pub extern "system" fn set_more<const BIT: u8>(this: u64, value: i32) -> i32 {
    let is_on = match value {
        UNDEFINED => return S_OK,
        TRUE => true,
        FALSE => false,
        TOGGLE => match font(this).read() {
            Ok(own) => own.asked.letter.extra & BIT == 0,
            Err(error) => return error,
        },
        _ => return E_INVALIDARG,
    };
    font(this).write(mask::EXTRA, |letter| match is_on {
        true => letter.extra |= BIT,
        false => letter.extra &= !BIT,
    })
}

pub unsafe extern "system" fn link_kind(this: u64, target: *mut i32) -> i32 {
    const PLAIN: i32 = 1;
    const NAMED: i32 = 2;
    const ADDRESS: i32 = 3;
    unsafe {
        take(this, target, 0, UNDEFINED, |letter| {
            match letter.has(effect::FIXED_LINK) {
                true if letter.has(effect::HIDDEN) => ADDRESS,
                true => NAMED,
                false if letter.has(effect::LINK) => PLAIN,
                false => 0,
            }
        })
    }
}

/// Todos los efectos a la vez, y cuáles tienen igual todas las letras.
pub unsafe extern "system" fn effects(this: u64, value: *mut i32, given: *mut i32) -> i32 {
    const KNOWN: u32 = 0x7E97_7FFF;
    match font(this).read() {
        Ok(own) => unsafe {
            *value = (own.asked.letter.effects & KNOWN) as i32;
            *given = (own.asked.mask & KNOWN) as i32;
            S_OK
        },
        Err(error) => error,
    }
}

pub extern "system" fn set_effects(this: u64, value: i32, given: i32) -> i32 {
    const KNOWN: u32 = effect::PLAIN | effect::BOLD | effect::UNDERLINE | effect::RAISED;
    let mut letter = Letter::new(0, 0);
    letter.effects = value as u32;
    let given = given as u32 & KNOWN;
    let asked = Asked {
        mask: given,
        letter,
    };
    font(this).write(given, |letter| asked.apply(letter))
}

/// Dónde van en `GetEffects2` los que no caben en `CHARFORMAT`.
const MORE: [(u8, i32); 2] = [(extra::DOUBLE_STRIKE, 0x40), (extra::OVERLAPPING, 0x80)];

pub unsafe extern "system" fn more_effects(this: u64, value: *mut i32, given: *mut i32) -> i32 {
    const KNOWN: i32 = 0x400_00FF;
    match font(this).read() {
        Ok(own) => {
            let has = |&&(bit, _): &&(u8, i32)| own.asked.letter.extra & bit != 0;
            let is_same = own.asked.mask & mask::EXTRA != 0;
            let all = MORE.iter().fold(0, |all, more| all | more.1);
            unsafe {
                *value = MORE.iter().filter(has).fold(0, |all, more| all | more.1);
                *given = KNOWN & if is_same { !0 } else { !all };
            }
            S_OK
        }
        Err(error) => error,
    }
}

pub extern "system" fn set_more_effects(this: u64, value: i32, given: i32) -> i32 {
    font(this).write(mask::EXTRA, |letter| {
        for (bit, place) in MORE {
            if given & place != 0 {
                letter.extra = letter.extra & !bit | if value & place != 0 { bit } else { 0 };
            }
        }
    })
}

/// De las propiedades, la única que hay aquí: si va inclinada.
const STYLE: i32 = 831;
const UPRIGHT: i32 = 0;
const INCLINED: i32 = 2;

pub unsafe extern "system" fn property(this: u64, kind: i32, target: *mut i32) -> i32 {
    if kind != STYLE {
        return E_INVALIDARG;
    }
    unsafe {
        take(this, target, effect::ITALIC, UNDEFINED, |letter| {
            if letter.has(effect::ITALIC) {
                INCLINED
            } else {
                UPRIGHT
            }
        })
    }
}

pub extern "system" fn set_property(this: u64, kind: i32, value: i32) -> i32 {
    if kind != STYLE || !(UPRIGHT..=INCLINED).contains(&value) {
        return E_INVALIDARG;
    }
    let value = as_bool(value != UPRIGHT);
    set_effect::<{ effect::ITALIC }>(this, value)
}

/// El formato de fábrica de un documento, en una copia.
pub fn normal(model: &Rc<Model>, rich: &Rich) -> u64 {
    let own = Own {
        asked: Asked {
            mask: u32::MAX,
            letter: rich.normal,
        },
        name: *rich.faces.name(rich.normal.face),
    };
    let font = Font {
        model: model.clone(),
        span: None,
        own: Cell::new(Some(own)),
    };
    Held::create(&TABLE, font)
}

/// Pone el formato de fábrica, también en lo que lo tenía.
pub unsafe fn set_normal(model: &Rc<Model>, source: u64) -> i32 {
    let Some(source) = (unsafe { other(source) }) else {
        return E_INVALIDARG;
    };
    let mut own = match source.read() {
        Ok(own) => own,
        Err(error) => return error,
    };
    model.with(|rich| {
        own.asked.letter.face = rich.faces.number(&own.name);
        let mut new = rich.normal;
        own.asked.apply(&mut new);
        rich.renew_letters(new);
        rich.arrange();
        S_OK
    })
}
