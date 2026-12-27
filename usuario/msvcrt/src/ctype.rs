//! Clases de caracteres. En el local «C» solo las tiene el ASCII.

use crate::Global;

const UPPER: u16 = 0x1;
const LOWER: u16 = 0x2;
const DIGIT: u16 = 0x4;
const SPACE: u16 = 0x8;
const PUNCT: u16 = 0x10;
const CONTROL: u16 = 0x20;
const BLANK: u16 = 0x40;
const HEX: u16 = 0x80;
const ALPHABETIC: u16 = 0x100;
const ALPHA: u16 = ALPHABETIC | UPPER | LOWER;

const fn class(c: u8) -> u16 {
    match c {
        b'\t' => CONTROL | SPACE,
        0x0A..=0x0D => CONTROL | SPACE,
        0..=0x1F | 0x7F => CONTROL,
        b' ' => SPACE | BLANK,
        b'0'..=b'9' => DIGIT | HEX,
        b'A'..=b'F' => UPPER | HEX,
        b'G'..=b'Z' => UPPER,
        b'a'..=b'f' => LOWER | HEX,
        b'g'..=b'z' => LOWER,
        0x21..=0x7E => PUNCT,
        _ => 0,
    }
}

/// La primera entrada es la de EOF.
static TABLE: [u16; 257] = {
    let mut table = [0; 257];
    let mut c = 0;
    while c < 256 {
        table[c + 1] = class(c as u8);
        c += 1;
    }
    table
};

#[repr(transparent)]
pub struct Table(*const u16);

// SAFETY: apunta a una tabla constante.
unsafe impl Sync for Table {}

#[unsafe(no_mangle)]
pub static _pctype: Table = Table((&raw const TABLE).cast::<u16>().wrapping_add(1));
#[unsafe(no_mangle)]
pub static _pwctype: Table = Table((&raw const TABLE).cast::<u16>().wrapping_add(1));
#[unsafe(no_mangle)]
pub static __mb_cur_max: Global<i32> = Global::new(1);

#[unsafe(no_mangle)]
pub extern "C" fn __pctype_func() -> *const u16 {
    _pctype.0
}

#[unsafe(no_mangle)]
pub extern "C" fn __pwctype_func() -> *const u16 {
    _pctype.0
}

fn has(c: i32, mask: u16) -> i32 {
    match c {
        -1..=255 => (TABLE[(c + 1) as usize] & mask) as i32,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _isctype(c: i32, mask: i32) -> i32 {
    has(c, mask as u16)
}

fn wide_class(c: u16) -> u16 {
    if c < 0x80 {
        return class(c as u8);
    }
    let Some(c) = char::from_u32(c as u32) else {
        return 0;
    };
    if c.is_uppercase() {
        ALPHABETIC | UPPER
    } else if c.is_lowercase() {
        ALPHABETIC | LOWER
    } else if c.is_alphabetic() {
        ALPHABETIC
    } else if c.is_whitespace() {
        SPACE
    } else if c.is_control() {
        CONTROL
    } else if c.is_numeric() {
        0
    } else {
        PUNCT
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn iswctype(c: u16, mask: u16) -> i32 {
    if c == u16::MAX {
        return 0;
    }
    (wide_class(c) & mask) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _iswctype_l(c: u16, mask: u16, _locale: u64) -> i32 {
    iswctype(c, mask)
}

/// La máscara de una clase por su nombre, para `iswctype`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wctype(name: *const core::ffi::c_char) -> u16 {
    match unsafe { core::ffi::CStr::from_ptr(name) }.to_bytes() {
        b"alpha" => ALPHA,
        b"upper" => UPPER,
        b"lower" => LOWER,
        b"digit" => DIGIT,
        b"xdigit" => HEX,
        b"space" => SPACE,
        b"punct" => PUNCT,
        b"alnum" => ALPHA | DIGIT,
        b"print" => BLANK | PUNCT | ALPHA | DIGIT,
        b"graph" => PUNCT | ALPHA | DIGIT,
        b"cntrl" => CONTROL,
        _ => 0,
    }
}

macro_rules! classes {
    ($($narrow:ident $wide:ident $narrow_l:ident $wide_l:ident = $mask:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $narrow(c: i32) -> i32 {
            has(c, $mask)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $narrow_l(c: i32, _locale: u64) -> i32 {
            has(c, $mask)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $wide(c: u16) -> i32 {
            iswctype(c, $mask)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $wide_l(c: u16, _locale: u64) -> i32 {
            iswctype(c, $mask)
        }
    )* };
}

classes! {
    isalpha iswalpha _isalpha_l _iswalpha_l = ALPHA;
    isupper iswupper _isupper_l _iswupper_l = UPPER;
    islower iswlower _islower_l _iswlower_l = LOWER;
    isdigit iswdigit _isdigit_l _iswdigit_l = DIGIT;
    isxdigit iswxdigit _isxdigit_l _iswxdigit_l = HEX;
    isspace iswspace _isspace_l _iswspace_l = SPACE;
    ispunct iswpunct _ispunct_l _iswpunct_l = PUNCT;
    isalnum iswalnum _isalnum_l _iswalnum_l = ALPHA | DIGIT;
    isprint iswprint _isprint_l _iswprint_l = BLANK | PUNCT | ALPHA | DIGIT;
    isgraph iswgraph _isgraph_l _iswgraph_l = PUNCT | ALPHA | DIGIT;
    iscntrl iswcntrl _iscntrl_l _iswcntrl_l = CONTROL;
}

#[unsafe(no_mangle)]
pub extern "C" fn isblank(c: i32) -> i32 {
    (c == 9 || c == 32) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn iswblank(c: u16) -> i32 {
    (c == 9 || c == 32) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn __isascii(c: i32) -> i32 {
    (c as u32 <= 0x7F) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn __toascii(c: i32) -> i32 {
    c & 0x7F
}

#[unsafe(no_mangle)]
pub extern "C" fn __iscsym(c: i32) -> i32 {
    (isalnum(c) != 0 || c == b'_' as i32) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn __iscsymf(c: i32) -> i32 {
    (isalpha(c) != 0 || c == b'_' as i32) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn tolower(c: i32) -> i32 {
    if (0x41..=0x5A).contains(&c) {
        c + 32
    } else {
        c
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn toupper(c: i32) -> i32 {
    if (0x61..=0x7A).contains(&c) {
        c - 32
    } else {
        c
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _tolower(c: i32) -> i32 {
    c + 32
}

#[unsafe(no_mangle)]
pub extern "C" fn _toupper(c: i32) -> i32 {
    c - 32
}

#[unsafe(no_mangle)]
pub extern "C" fn _tolower_l(c: i32, _locale: u64) -> i32 {
    tolower(c)
}

#[unsafe(no_mangle)]
pub extern "C" fn _toupper_l(c: i32, _locale: u64) -> i32 {
    toupper(c)
}

/// Un carácter que al cambiar se convierte en varios, se queda como está.
fn single(c: u16, mut changed: impl Iterator<Item = char>) -> u16 {
    match (changed.next(), changed.next()) {
        (Some(new), None) => u16::try_from(new as u32).unwrap_or(c),
        _ => c,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn towlower(c: u16) -> u16 {
    char::from_u32(c as u32).map_or(c, |found| single(c, found.to_lowercase()))
}

#[unsafe(no_mangle)]
pub extern "C" fn towupper(c: u16) -> u16 {
    char::from_u32(c as u32).map_or(c, |found| single(c, found.to_uppercase()))
}

#[unsafe(no_mangle)]
pub extern "C" fn _towlower_l(c: u16, _locale: u64) -> u16 {
    towlower(c)
}

#[unsafe(no_mangle)]
pub extern "C" fn _towupper_l(c: u16, _locale: u64) -> u16 {
    towupper(c)
}

/// Primer byte de un carácter de dos: solo en las páginas de códigos asiáticas.
#[unsafe(no_mangle)]
pub extern "C" fn _ismbblead(_c: u32) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn isleadbyte(_c: i32) -> i32 {
    0
}
