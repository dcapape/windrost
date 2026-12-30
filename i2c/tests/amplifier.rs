//! Made-up amplifiers, with the registers that their datasheet says.

use i2c::Error;
use i2c::amplifier::{Amplifier, Fault};
use i2c::panel::Bus;

const FIRST: u8 = 0x4C;

struct Simulated {
    registers: [u8; 128],
    /// What it has after a reset, where it matters.
    power: u8,
    is_loading: bool,
}

struct Pair([Simulated; 2]);

impl Simulated {
    /// As another system may have left it: in another page, turned on and at the highest level.
    fn used() -> Self {
        let mut registers = [0xAA; 128];
        (registers[0], registers[0x7F]) = (3, 0x8C);
        Self {
            registers,
            power: 0x0E,
            is_loading: false,
        }
    }

    fn write(&mut self, register: u8, value: u8) {
        let is_first = self.registers[0] == 0 && self.registers[0x7F] == 0;
        assert!(!self.is_loading, "it is still starting");
        // The page can always be changed, and the book from the first page of any.
        let is_reached = is_first || register == 0 || register == 0x7F && self.registers[0] == 0;
        assert!(is_reached, "it writes in the program of another page");
        match (register, value) {
            (1, 1) => {
                self.registers = [0; 128];
                self.registers[2] = self.power;
                self.registers[3] = 0x20;
                self.registers[0x30] = 0x19;
                self.is_loading = true;
            }
            (0x30, value) => {
                if value & 4 != 0 {
                    self.registers[0x24] = 0;
                }
                self.registers[0x30] = value & !4;
            }
            (0 | 2 | 3 | 0x7F, value) => self.registers[register as usize] = value,
            _ => panic!("it writes {value:#x} in {register:#x}"),
        }
    }
}

impl Bus for Pair {
    fn exchange(&mut self, address: u8, sent: &[u8], received: &mut [u8]) -> Result<(), Error> {
        let which = address.wrapping_sub(FIRST) as usize;
        let one = self.0.get_mut(which).ok_or(Error::NoAnswer)?;
        match (sent, received) {
            (&[register, value], []) => one.write(register, value),
            (&[register], [value]) => {
                assert!(!one.is_loading, "it is still starting");
                *value = one.registers[register as usize];
            }
            _ => panic!("another kind of exchange"),
        }
        Ok(())
    }

    fn pause(&mut self, ms: u64) {
        assert!(ms >= 1);
        self.0.iter_mut().for_each(|one| one.is_loading = false);
    }
}

#[test]
fn turns_on_quietly() {
    let mut bus = Pair([Simulated::used(), Simulated::used()]);
    let all = [FIRST, FIRST + 1].map(|address| Amplifier::start(&mut bus, address).unwrap());
    let state = |bus: &Pair| [0, 1].map(|at| [bus.0[at].registers[2], bus.0[at].registers[3]]);
    assert_eq!(state(&bus), [[0x0E, 0x02]; 2], "off, and at 8.5 dBV");
    for one in all {
        one.turn_on(&mut bus).unwrap();
        assert_eq!(one.fault(&mut bus), Ok(None));
    }
    assert_eq!(state(&bus), [[0x0C, 0x02]; 2]);
    // That there is no sound arriving is not a fault.
    for (happened, fault) in [
        (0b100, None),
        (0b110, Some(Fault::Current)),
        (0b001, Some(Fault::Heat)),
    ] {
        bus.0[1].registers[0x24] = happened;
        assert_eq!(all[1].fault(&mut bus), Ok(fault));
        assert_eq!(all[0].fault(&mut bus), Ok(None));
    }
    all[1].turn_off(&mut bus).unwrap();
    assert_eq!(state(&bus), [[0x0C, 0x02], [0x0E, 0x02]]);
    all[1].turn_on(&mut bus).unwrap();
    assert_eq!(all[1].fault(&mut bus), Ok(None), "the old one is forgotten");
}

/// Another one in the same place is not turned on.
#[test]
fn others() {
    let mut other = Simulated::used();
    other.power = 0x1A;
    let mut bus = Pair([other, Simulated::used()]);
    let result = Amplifier::start(&mut bus, FIRST).map(|_| ());
    assert_eq!(result, Err(Error::NotTheAmplifier([0x1A, 0x20])));
    assert_eq!(bus.0[0].registers[2], 0x1A);
    let nobody = Amplifier::start(&mut bus, FIRST + 2).map(|_| ());
    assert_eq!(nobody, Err(Error::NoAnswer));
}
