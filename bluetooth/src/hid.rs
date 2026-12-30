//! Keyboards and mice, in the simple mode that they all have for when a computer is starting: a
//! keyboard says which keys are pressed and a mouse how much it has moved. What comes out is what the
//! PS/2 ones say, which is what the kernel understands.

use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Input {
    /// Its code, whether it is one of the extended ones, and whether it is pressed.
    Key(u8, bool, bool),
    /// To the right, down, the buttons and the wheel, upwards.
    Mouse(i32, i32, u8, i32),
}

const EXTENDED: u16 = 0xE000;

/// The codes of the keys, from the number 4, which is the A.
const KEYS: [u16; 98] = [
    0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, // A-M
    0x31, 0x18, 0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C, // N-Z
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, // 1-0
    0x1C, 0x01, 0x0E, 0x0F, 0x39, // Enter, Escape, Backspace, Tab, Space
    0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x2B, 0x27, 0x28, 0x29, 0x33, 0x34, 0x35,
    0x3A, // signs, Caps Lock
    0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x57, 0x58, // F1-F12
    0xE037, 0x46, 0xE046, 0xE052, 0xE047,
    0xE049, // Print Screen, Scroll Lock, Pause, Ins, Home, PgUp
    0xE053, 0xE04F, 0xE051, 0xE04D, 0xE04B, 0xE050, 0xE048, // Del, End, PgDn, arrows
    0x45, 0xE035, 0x37, 0x4A, 0x4E, 0xE01C, // Num Lock / * - + Enter
    0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x52, 0x53, // the numeric keypad
    0x56, 0xE05D, // the one next to the left Shift, and the menu one
];
const MODIFIERS: [u16; 8] = [0x1D, 0x2A, 0x38, 0xE05B, 0xE01D, 0x36, 0xE038, 0xE05C];

fn code(usage: u8) -> Option<u16> {
    KEYS.get((usage as usize).checked_sub(4)?).copied()
}

fn input(code: u16, is_down: bool) -> Input {
    Input::Key(code as u8, code & EXTENDED != 0, is_down)
}

/// How long a key takes to repeat, and then how often it does, in milliseconds.
pub type Repetition = (u32, u32);

#[derive(Default)]
pub struct Keyboard {
    modifiers: u8,
    keys: Vec<u8>,
    /// The last one that was pressed, and when it is pressed again.
    repeated: Option<(u16, u64)>,
}

impl Keyboard {
    /// The modifiers, a gap and up to six keys.
    pub fn report(&mut self, data: &[u8], now: u64, (delay, _): Repetition, all: &mut Vec<Input>) {
        const TOO_MANY: u8 = 1;
        let [modifiers, _, keys @ ..] = data else {
            return;
        };
        if keys.contains(&TOO_MANY) {
            return;
        }
        for (bit, &code) in MODIFIERS.iter().enumerate() {
            if (modifiers ^ self.modifiers) >> bit & 1 != 0 {
                all.push(input(code, modifiers >> bit & 1 != 0));
            }
        }
        self.modifiers = *modifiers;
        for &key in self.keys.iter().filter(|key| !keys.contains(key)) {
            let Some(code) = code(key) else { continue };
            all.push(input(code, false));
            self.repeated.take_if(|(repeated, _)| *repeated == code);
        }
        for &key in keys.iter().filter(|key| !self.keys.contains(key)) {
            let Some(code) = code(key) else { continue };
            all.push(input(code, true));
            self.repeated = Some((code, now + u64::from(delay)));
        }
        self.keys = keys.into();
    }

    /// These do not repeat on their own.
    pub fn tick(&mut self, now: u64, (_, every): Repetition, all: &mut Vec<Input>) {
        if let Some((code, at)) = &mut self.repeated
            && now >= *at
        {
            // Whoever is late does not make up for it.
            *at = now + u64::from(every.max(1));
            all.push(input(*code, true));
        }
    }

    /// It has gone away: nothing is pressed any more.
    pub fn release(&mut self, all: &mut Vec<Input>) {
        self.report(&[0; 8], 0, (0, 0), all);
    }
}

/// The buttons, how much it has moved and, if it says so, how much the wheel has turned.
pub fn mouse(data: &[u8]) -> Option<Input> {
    let [buttons, x, y, rest @ ..] = data else {
        return None;
    };
    let number = |byte: u8| i32::from(byte as i8);
    let wheel = rest.first().copied().map_or(0, number);
    Some(Input::Mouse(number(*x), number(*y), buttons & 0b111, wheel))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        const REPETITION: Repetition = (500, 40);
        let mut keyboard = Keyboard::default();
        let mut all = Vec::new();
        // Shift and A, then also the right arrow, and then only it.
        keyboard.report(&[2, 0, 4, 0, 0, 0, 0, 0], 0, REPETITION, &mut all);
        keyboard.report(&[2, 0, 4, 0x4F, 0, 0, 0, 0], 100, REPETITION, &mut all);
        keyboard.report(&[0, 0, 0x4F, 0, 0, 0, 0, 0], 200, REPETITION, &mut all);
        let right = Input::Key(0x4D, true, true);
        let expected = [
            Input::Key(0x2A, false, true),
            Input::Key(0x1E, false, true),
            right,
            Input::Key(0x2A, false, false),
            Input::Key(0x1E, false, false),
        ];
        assert_eq!(all, expected);
        all.clear();
        for now in [599, 600, 639, 640] {
            keyboard.tick(now, REPETITION, &mut all);
        }
        assert_eq!(all, [right, right]);
        all.clear();
        keyboard.release(&mut all);
        keyboard.tick(5000, REPETITION, &mut all);
        assert_eq!(all, [Input::Key(0x4D, true, false)]);
    }

    #[test]
    fn places_of_the_keys() {
        let expected = [
            (0x1D, 0x2C),
            (0x27, 0x0B),
            (0x2C, 0x39),
            (0x39, 0x3A),
            (0x45, 0x58),
            (0x52, 0xE048),
            (0x53, 0x45),
            (0x58, 0xE01C),
            (0x62, 0x52),
            (0x65, 0xE05D),
        ];
        for (usage, place) in expected {
            assert_eq!(code(usage), Some(place), "{usage:#x}");
        }
        assert_eq!((code(3), code(0x66)), (None, None));
    }

    #[test]
    fn mice() {
        assert_eq!(mouse(&[1, 0xFF, 2]), Some(Input::Mouse(-1, 2, 1, 0)));
        assert_eq!(mouse(&[0, 0, 0, 0xFE]), Some(Input::Mouse(0, 0, 0, -2)));
        assert_eq!(mouse(&[1, 2]), None);
    }
}
