//! `wsprintf`, que no es la de C: no tiene decimales ni `*`, y rellena a su manera.

use crate::text::{give, give_narrow};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{CStr, VaList};

/// Lo que cabe como mucho en el destino, con el nulo.
const MAXIMUM: usize = 1024;

/// Argumentos variables: en x64 cada uno ocupa ocho bytes.
struct Arguments(*const u64);

impl Arguments {
    unsafe fn next(&mut self) -> u64 {
        // SAFETY: quien llama garantiza que hay uno por cada orden del formato.
        unsafe {
            let value = self.0.read();
            self.0 = self.0.add(1);
            value
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Options {
    left: bool,
    alternate: bool,
    zero: bool,
    width: usize,
    precision: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
enum Size {
    Normal,
    Short,
    Long,
    Whole,
}

struct Reader<'a> {
    pattern: &'a [u16],
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        let unit = *self.pattern.get(self.at)?;
        Some(char::from_u32(unit as u32).unwrap_or(char::REPLACEMENT_CHARACTER))
    }

    fn accept(&mut self, text: &str) -> bool {
        let rest = &self.pattern[self.at..];
        let found = text.len() <= rest.len() && text.encode_utf16().zip(rest).all(|(a, &b)| a == b);
        self.at += if found { text.len() } else { 0 };
        found
    }

    fn number(&mut self) -> usize {
        let mut value = 0;
        while let Some(digit) = self.peek().and_then(|c| c.to_digit(10)) {
            value = (value * 10 + digit as usize).min(MAXIMUM);
            self.at += 1;
        }
        value
    }

    fn options(&mut self) -> Options {
        let mut options = Options::default();
        loop {
            match self.peek() {
                Some('-') => options.left = true,
                Some('#') => options.alternate = true,
                Some('0') => options.zero = true,
                _ => break,
            }
            self.at += 1;
        }
        options.width = self.number();
        if self.accept(".") {
            options.precision = Some(self.number());
        }
        options
    }

    fn size(&mut self) -> Size {
        for (text, size) in [
            ("I64", Size::Whole),
            ("I32", Size::Normal),
            ("I", Size::Whole),
            ("h", Size::Short),
            ("l", Size::Long),
            ("w", Size::Long),
        ] {
            if self.accept(text) {
                return size;
            }
        }
        Size::Normal
    }
}

/// Añade un texto, con blancos o ceros hasta el ancho pedido.
fn pad(output: &mut Vec<u16>, text: &[u16], options: Options) {
    let fill = if options.zero { '0' } else { ' ' } as u16;
    let missing = options.width.saturating_sub(text.len());
    let missing = core::iter::repeat_n(fill, missing);
    match options.left {
        true => output.extend(text.iter().copied().chain(missing)),
        false => output.extend(missing.chain(text.iter().copied())),
    }
}

/// El prefijo de los hexadecimales no cuenta en el ancho.
fn number(output: &mut Vec<u16>, digits: &str, sign: &str, prefix: &str, options: Options) {
    let least = options.precision.unwrap_or(1);
    let digits = format!("{digits:0>least$}");
    let missing = options.width.saturating_sub(digits.len() + sign.len());
    let zeros = options.zero && !options.left && options.precision.is_none();
    let text = match (options.left, zeros) {
        (true, _) => format!("{prefix}{sign}{digits}{:missing$}", ""),
        (_, true) => format!("{prefix}{sign}{:0>missing$}{digits}", ""),
        _ => format!("{:missing$}{prefix}{sign}{digits}", ""),
    };
    output.extend(text.encode_utf16());
}

/// Texto UTF-16 o UTF-8, hasta el nulo o hasta la precisión.
unsafe fn string(address: u64, narrow: bool, precision: Option<usize>) -> Vec<u16> {
    let limit = precision.unwrap_or(MAXIMUM);
    if address == 0 {
        return Vec::new();
    }
    if narrow {
        // SAFETY: lo garantiza quien llama a `wsprintf`.
        let text = unsafe { CStr::from_ptr(address as *const _) };
        let text = String::from_utf8_lossy(text.to_bytes());
        return text.encode_utf16().take(limit).collect();
    }
    let text = address as *const u16;
    // SAFETY: igual que arriba; no se lee más allá de la precisión.
    let units = (0..limit).map(|index| unsafe { text.add(index).read_unaligned() });
    units.take_while(|&unit| unit != 0).collect()
}

/// `narrow` dice si los textos sin tipo son de un byte por letra.
unsafe fn print(pattern: &[u16], arguments: *const u64, narrow: bool) -> Vec<u16> {
    let mut arguments = Arguments(arguments);
    let mut reader = Reader { pattern, at: 0 };
    let mut output = Vec::new();
    while let Some(&unit) = pattern.get(reader.at) {
        reader.at += 1;
        if unit != b'%' as u16 {
            output.push(unit);
            continue;
        }
        let options = reader.options();
        let size = reader.size();
        let Some(kind) = reader.peek() else {
            break;
        };
        reader.at += 1;
        let hexadecimal = |value: u64, capital: bool| match capital {
            true => format!("{value:X}"),
            false => format!("{value:x}"),
        };
        let prefix = |text| if options.alternate { text } else { "" };
        // SAFETY: lo que hay en los argumentos lo garantiza quien llama.
        unsafe {
            match kind {
                'd' | 'i' => {
                    let value = arguments.next();
                    let value = match size {
                        Size::Whole => value as i64,
                        Size::Short => value as i16 as i64,
                        _ => value as i32 as i64,
                    };
                    let sign = if value < 0 { "-" } else { "" };
                    let digits = format!("{}", value.unsigned_abs());
                    number(&mut output, &digits, sign, "", options);
                }
                'u' | 'x' | 'X' => {
                    let value = arguments.next();
                    let value = match size {
                        Size::Whole => value,
                        _ => value as u32 as u64,
                    };
                    let (digits, prefix) = match kind {
                        'u' => (format!("{value}"), ""),
                        'x' => (hexadecimal(value, false), prefix("0x")),
                        _ => (hexadecimal(value, true), prefix("0X")),
                    };
                    number(&mut output, &digits, "", prefix, options);
                }
                'p' => {
                    let digits = hexadecimal(arguments.next(), true);
                    let precision = Some(16);
                    let options = Options {
                        precision,
                        ..options
                    };
                    number(&mut output, &digits, "", prefix("0X"), options);
                }
                // Lo que no dice de qué tipo es va como el propio formato, y las
                // mayúsculas, al revés.
                'c' | 'C' | 's' | 'S' => {
                    let narrow = match size {
                        Size::Short => true,
                        Size::Long => false,
                        _ => kind.is_ascii_uppercase() != narrow,
                    };
                    let value = arguments.next();
                    let text = match kind {
                        'c' | 'C' => [if narrow {
                            value as u8 as u16
                        } else {
                            value as u16
                        }]
                        .into(),
                        _ => string(value, narrow, options.precision),
                    };
                    pad(&mut output, &text, options);
                }
                // También `%%`.
                _ => output.push(pattern[reader.at - 1]),
            }
        }
    }
    output
}

/// Devuelve cuántos caracteres ha escrito, sin el nulo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn wvsprintfW(
    target: *mut u16,
    pattern: *const u16,
    arguments: *const u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let text = print(crate::text::units(pattern), arguments, false);
        give(&text, target, MAXIMUM as i32)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn wvsprintfA(
    target: *mut u8,
    pattern: *const u8,
    arguments: *const u64,
) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut pattern = crate::text::wide(pattern);
        pattern.pop();
        let text = print(&pattern, arguments, true);
        give_narrow(&text, target, MAXIMUM as i32)
    }
}

/// En Windows, una lista de argumentos es solo un puntero.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wsprintfW(target: *mut u16, pattern: *const u16, arguments: ...) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let arguments = core::mem::transmute::<VaList, *const u64>(arguments);
        wvsprintfW(target, pattern, arguments)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn wsprintfA(target: *mut u8, pattern: *const u8, arguments: ...) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let arguments = core::mem::transmute::<VaList, *const u64>(arguments);
        wvsprintfA(target, pattern, arguments)
    }
}
