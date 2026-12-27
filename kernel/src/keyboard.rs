//! De los códigos del teclado a teclas virtuales de Windows y caracteres, con la
//! distribución española.

use comun::nt::console::{
    CAPS_LOCK, ENHANCED, InputRecord, LEFT_ALT, LEFT_CONTROL, NUM_LOCK, RIGHT_ALT, RIGHT_CONTROL,
    SCROLL_LOCK, SHIFT,
};

pub mod key {
    pub const BACK: u16 = 0x08;
    pub const TAB: u16 = 0x09;
    pub const RETURN: u16 = 0x0D;
    pub const SHIFT: u16 = 0x10;
    pub const CONTROL: u16 = 0x11;
    pub const MENU: u16 = 0x12;
    pub const PAUSE: u16 = 0x13;
    pub const CAPITAL: u16 = 0x14;
    pub const ESCAPE: u16 = 0x1B;
    pub const PRIOR: u16 = 0x21;
    pub const NEXT: u16 = 0x22;
    pub const END: u16 = 0x23;
    pub const HOME: u16 = 0x24;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const INSERT: u16 = 0x2D;
    pub const DELETE: u16 = 0x2E;
    pub const NUMPAD0: u16 = 0x60;
    pub const F1: u16 = 0x70;
    pub const NUM_LOCK: u16 = 0x90;
    pub const SCROLL: u16 = 0x91;
}

/// Un carácter que espera a la siguiente letra.
const fn dead(c: char) -> char {
    // En la zona de uso privado de Unicode, que no usa ninguna tecla.
    match char::from_u32(0xE000 + c as u32) {
        Some(c) => c,
        None => c,
    }
}

const NONE: char = '\0';

/// Tecla virtual y carácter solo, con mayúsculas y con AltGr de cada código.
#[rustfmt::skip]
static LAYOUT: [(u8, u16, [char; 3]); 49] = [
    (0x29, 0xDC, ['º', 'ª', '\\']),
    (0x02, 0x31, ['1', '!', '|']),
    (0x03, 0x32, ['2', '"', '@']),
    (0x04, 0x33, ['3', '·', '#']),
    (0x05, 0x34, ['4', '$', dead('~')]),
    (0x06, 0x35, ['5', '%', '€']),
    (0x07, 0x36, ['6', '&', '¬']),
    (0x08, 0x37, ['7', '/', NONE]),
    (0x09, 0x38, ['8', '(', NONE]),
    (0x0A, 0x39, ['9', ')', NONE]),
    (0x0B, 0x30, ['0', '=', NONE]),
    (0x0C, 0xDB, ['\'', '?', NONE]),
    (0x0D, 0xDD, ['¡', '¿', NONE]),
    (0x10, 0x51, ['q', 'Q', NONE]),
    (0x11, 0x57, ['w', 'W', NONE]),
    (0x12, 0x45, ['e', 'E', '€']),
    (0x13, 0x52, ['r', 'R', NONE]),
    (0x14, 0x54, ['t', 'T', NONE]),
    (0x15, 0x59, ['y', 'Y', NONE]),
    (0x16, 0x55, ['u', 'U', NONE]),
    (0x17, 0x49, ['i', 'I', NONE]),
    (0x18, 0x4F, ['o', 'O', NONE]),
    (0x19, 0x50, ['p', 'P', NONE]),
    (0x1A, 0xBA, [dead('`'), dead('^'), '[']),
    (0x1B, 0xBB, ['+', '*', ']']),
    (0x1E, 0x41, ['a', 'A', NONE]),
    (0x1F, 0x53, ['s', 'S', NONE]),
    (0x20, 0x44, ['d', 'D', NONE]),
    (0x21, 0x46, ['f', 'F', NONE]),
    (0x22, 0x47, ['g', 'G', NONE]),
    (0x23, 0x48, ['h', 'H', NONE]),
    (0x24, 0x4A, ['j', 'J', NONE]),
    (0x25, 0x4B, ['k', 'K', NONE]),
    (0x26, 0x4C, ['l', 'L', NONE]),
    (0x27, 0xC0, ['ñ', 'Ñ', NONE]),
    (0x28, 0xDE, [dead('´'), dead('¨'), '{']),
    (0x2B, 0xBF, ['ç', 'Ç', '}']),
    (0x56, 0xE2, ['<', '>', NONE]),
    (0x2C, 0x5A, ['z', 'Z', NONE]),
    (0x2D, 0x58, ['x', 'X', NONE]),
    (0x2E, 0x43, ['c', 'C', NONE]),
    (0x2F, 0x56, ['v', 'V', NONE]),
    (0x30, 0x42, ['b', 'B', NONE]),
    (0x31, 0x4E, ['n', 'N', NONE]),
    (0x32, 0x4D, ['m', 'M', NONE]),
    (0x33, 0xBC, [',', ';', NONE]),
    (0x34, 0xBE, ['.', ':', NONE]),
    (0x35, 0xBD, ['-', '_', NONE]),
    (0x39, 0x20, [' ', ' ', ' ']),
];

/// Letra con acento, o `None` si no existe.
fn compose(accent: char, letter: char) -> Option<char> {
    const LETTERS: &str = "aeiounyAEIOUNY";
    let row = match accent {
        '´' => "áéíóúñýÁÉÍÓÚÑÝ",
        '`' => "àèìòùñyÀÈÌÒÙÑY",
        '^' => "âêîôûñyÂÊÎÔÛÑY",
        '¨' => "äëïöüñÿÄËÏÖÜÑŸ",
        '~' => "ãeiõuñyÃEIÕUÑY",
        _ => return None,
    };
    let at = LETTERS.chars().position(|c| c == letter)?;
    let composed = row.chars().nth(at)?;
    let is_n = matches!(letter, 'n' | 'N') && accent != '~';
    (composed != letter && !is_n).then_some(composed)
}

/// Estado del teclado entre un código y el siguiente.
pub struct Keyboard {
    /// Queda por llegar el resto de una tecla de varios códigos.
    extended: bool,
    skip: u8,
    /// Modificadoras pulsadas y bloqueos activos.
    state: u32,
    accent: Option<char>,
    /// Segundo carácter de un acento que no se combina con la letra.
    left_over: Option<char>,
}

impl Keyboard {
    pub fn new() -> Self {
        Self {
            extended: false,
            skip: 0,
            // Los PC arrancan con el teclado numérico activado.
            state: NUM_LOCK,
            accent: None,
            left_over: None,
        }
    }

    /// Atiende un código y devuelve el suceso que completa, si lo hay.
    pub fn feed(&mut self, code: u8) -> Option<InputRecord> {
        if self.skip > 0 {
            self.skip -= 1;
            return None;
        }
        match code {
            0xE0 => {
                self.extended = true;
                return None;
            }
            // Pausa: E1 1D 45, y lo mismo al soltarla.
            0xE1 => {
                self.skip = 2;
                return None;
            }
            // Respuestas del teclado a las órdenes.
            0xFA | 0xFE | 0x00 | 0xFF => return None,
            _ => {}
        }
        let extended = core::mem::take(&mut self.extended);
        self.press(code & 0x7F, extended, code & 0x80 == 0)
    }

    /// Lo mismo, con una tecla ya entera.
    pub fn press(&mut self, scan: u8, extended: bool, down: bool) -> Option<InputRecord> {
        if extended && matches!(scan, 0x2A | 0x36) {
            return None; // mayúsculas ficticias alrededor de las teclas de edición
        }
        let (key, characters) = self.identify(scan, extended)?;
        self.update_modifiers(key, extended, down);
        let character = match down {
            true => self.character(key, characters),
            false => self.plain(characters).filter(|&c| !is_dead(c)),
        };
        Some(InputRecord {
            kind: InputRecord::KEY,
            down: down as u32,
            repeat: 1,
            key,
            scan: scan as u16,
            character: character.map_or(0, |c| c as u32 as u16),
            state: self.state | if extended { ENHANCED } else { 0 },
            ..InputRecord::default()
        })
    }

    fn identify(&self, scan: u8, extended: bool) -> Option<(u16, [char; 3])> {
        const NOTHING: [char; 3] = [NONE; 3];
        if extended {
            let key = match scan {
                0x1C => return Some((key::RETURN, ['\r'; 3])),
                0x35 => return Some((0x6F, ['/'; 3])),
                0x1D => key::CONTROL,
                0x38 => key::MENU,
                0x47..=0x53 => navigation(scan)?,
                0x5B => 0x5B,
                0x5C => 0x5C,
                0x5D => 0x5D,
                0x46 => key::PAUSE,
                0x37 => 0x2C,
                _ => return None,
            };
            return Some((key, NOTHING));
        }
        if let Some(&(_, key, characters)) = LAYOUT.iter().find(|(code, ..)| *code == scan) {
            return Some((key, characters));
        }
        Some(match scan {
            0x01 => (key::ESCAPE, ['\x1B'; 3]),
            0x0E => (key::BACK, ['\x08'; 3]),
            0x0F => (key::TAB, ['\t'; 3]),
            0x1C => (key::RETURN, ['\r'; 3]),
            0x1D => (key::CONTROL, NOTHING),
            0x2A | 0x36 => (key::SHIFT, NOTHING),
            0x38 => (key::MENU, NOTHING),
            0x3A => (key::CAPITAL, NOTHING),
            0x45 => (key::NUM_LOCK, NOTHING),
            0x46 => (key::SCROLL, NOTHING),
            0x3B..=0x44 => (key::F1 + scan as u16 - 0x3B, NOTHING),
            0x57 | 0x58 => (key::F1 + 10 + scan as u16 - 0x57, NOTHING),
            0x37 => (0x6A, ['*'; 3]),
            0x4A => (0x6D, ['-'; 3]),
            0x4E => (0x6B, ['+'; 3]),
            // El teclado numérico escribe números o mueve el cursor.
            0x47..=0x53 if self.state & NUM_LOCK == 0 => {
                (navigation(scan).unwrap_or(0x0C), NOTHING)
            }
            0x53 => (0x6E, ['.'; 3]),
            0x47..=0x52 => {
                let digit = b"789-456+1230"[scan as usize - 0x47];
                let key = key::NUMPAD0 + (digit - b'0') as u16;
                (key, [digit as char; 3])
            }
            _ => return None,
        })
    }

    fn update_modifiers(&mut self, key: u16, extended: bool, down: bool) {
        let held = match (key, extended) {
            (key::SHIFT, _) => SHIFT,
            (key::CONTROL, false) => LEFT_CONTROL,
            (key::CONTROL, true) => RIGHT_CONTROL,
            (key::MENU, false) => LEFT_ALT,
            // AltGr equivale a Control y Alt a la vez.
            (key::MENU, true) => RIGHT_ALT | LEFT_CONTROL,
            _ => 0,
        };
        if down {
            self.state |= held;
            self.state ^= match key {
                key::CAPITAL => CAPS_LOCK,
                key::NUM_LOCK => NUM_LOCK,
                key::SCROLL => SCROLL_LOCK,
                _ => 0,
            };
        } else {
            self.state &= !held;
        }
    }

    /// Carácter de una tecla sin contar los acentos.
    fn plain(&self, [normal, shifted, special]: [char; 3]) -> Option<char> {
        let shift = self.state & SHIFT != 0;
        let control = self.state & (LEFT_CONTROL | RIGHT_CONTROL) != 0;
        if self.state & RIGHT_ALT != 0 {
            return Some(special).filter(|&c| c != NONE);
        }
        if control {
            // Control con una letra da los caracteres del 1 al 26.
            return match normal {
                'a'..='z' => Some((normal as u8 & 0x1F) as char),
                '\r' => Some('\n'),
                '\x08' => Some('\x7F'),
                ' ' | '\x1B' => Some(normal),
                _ => None,
            };
        }
        let caps = self.state & CAPS_LOCK != 0 && normal.is_alphabetic();
        let c = if shift != caps { shifted } else { normal };
        Some(c).filter(|&c| c != NONE)
    }

    fn character(&mut self, key: u16, characters: [char; 3]) -> Option<char> {
        self.left_over = None;
        let c = self.plain(characters)?;
        if is_dead(c) {
            let accent = char::from_u32(c as u32 - 0xE000)?;
            // Dos veces la misma tecla escribe el acento suelto.
            return match self.accent.replace(accent) {
                Some(before) if before == accent => self.accent.take(),
                _ => None,
            };
        }
        let Some(accent) = self.accent.take() else {
            return Some(c);
        };
        if c == ' ' {
            return Some(accent);
        }
        if key == key::BACK || key == key::ESCAPE {
            return None;
        }
        let composed = compose(accent, c);
        if composed.is_none() {
            self.left_over = Some(c);
        }
        Some(composed.unwrap_or(accent))
    }

    /// Letra que va detrás de un acento que no se combina con ella.
    pub fn take_left_over(&mut self) -> Option<char> {
        self.left_over.take()
    }
}

/// Una tecla que no está en el teclado y solo escribe un carácter (`VK_PACKET`).
pub fn packet(character: u16, down: bool) -> InputRecord {
    InputRecord {
        kind: InputRecord::KEY,
        down: down as u32,
        repeat: 1,
        key: 0xE7,
        character,
        ..InputRecord::default()
    }
}

fn is_dead(c: char) -> bool {
    (0xE000..0xE100).contains(&(c as u32))
}

fn navigation(scan: u8) -> Option<u16> {
    Some(match scan {
        0x47 => key::HOME,
        0x48 => key::UP,
        0x49 => key::PRIOR,
        0x4B => key::LEFT,
        0x4D => key::RIGHT,
        0x4F => key::END,
        0x50 => key::DOWN,
        0x51 => key::NEXT,
        0x52 => key::INSERT,
        0x53 => key::DELETE,
        _ => return None,
    })
}
