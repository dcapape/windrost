//! What is said to the first program, the one that the chip has inside: it reads and writes its memory,
//! and it brings the other one.

use crate::engines::{Engines, engine};
use crate::files::{self, Program, feature, word};
use crate::pci::{Board, Family, MODELS, Model};
use crate::wake::INTEREST;
use crate::{Failure, Result};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use wifi_card::Slot;
use wifi_card::network::Body;

/// The most that it is told at once, with what goes before.
const MOST: usize = 256;

mod order {
    pub const DONE: u32 = 1;
    pub const READ: u32 = 2;
    pub const WRITE: u32 = 3;
    pub const RUN: u32 = 4;
    pub const READ_REGISTER: u32 = 6;
    pub const WRITE_REGISTER: u32 = 7;
    pub const VERSION: u32 = 8;
    pub const LOAD_AT: u32 = 13;
    pub const LOAD: u32 = 14;
}

/// Where the program is loaded, whichever it is: it knows where it goes.
const PROGRAM: u32 = 0x1234;

impl<S: Slot> Engines<S> {
    fn tell(&mut self, order: Body) -> Result<()> {
        self.put(engine::START_OUT, &order.0, 0)
    }

    fn ask(&mut self, order: Body) -> Result<Vec<u8>> {
        const PATIENCE: u64 = 3000;
        // Nothing of before is an answer to this.
        while self.collect(engine::START_IN).is_some() {}
        self.tell(order)?;
        let mut answer = None;
        self.until(PATIENCE, |own| {
            answer = own.collect(engine::START_IN);
            answer.is_some()
        });
        match answer {
            Some(answer) => Ok(answer),
            None => {
                self.check()?;
                Err(Failure::Silent)
            }
        }
    }

    fn ask_number(&mut self, order: Body) -> Result<u32> {
        word(&self.ask(order)?, 0).ok_or(Failure::Nonsense)
    }

    /// Which chip it is, as its first program says.
    pub fn version(&mut self) -> Result<u32> {
        let answer = self.ask(Body::default().word(order::VERSION))?;
        word(&answer, 4).ok_or(Failure::Nonsense)
    }

    fn read_far(&mut self, address: u32) -> Result<u32> {
        self.ask_number(Body::default().word(order::READ).word(address).word(4))
    }

    fn write_far(&mut self, address: u32, value: u32) -> Result<()> {
        self.write_all_far(address, &value.to_le_bytes())
    }

    fn write_all_far(&mut self, address: u32, data: &[u8]) -> Result<()> {
        for (at, piece) in data.chunks(MOST - 12).enumerate() {
            let address = address.wrapping_add((at * (MOST - 12)) as u32);
            let size = piece.len().next_multiple_of(4);
            let body = Body::default().word(order::WRITE).word(address);
            let body = body.word(size as u32).bytes(piece);
            self.tell(body.zeros(size - piece.len()))?;
        }
        Ok(())
    }

    fn run(&mut self, how: u32) -> Result<u32> {
        self.ask_number(Body::default().word(order::RUN).word(PROGRAM).word(how))
    }

    fn load(&mut self, program: &[u8]) -> Result<()> {
        let at = |address: u32| Body::default().word(order::LOAD_AT).word(address);
        self.tell(at(PROGRAM))?;
        for piece in program.chunks(MOST - 8) {
            let size = piece.len().next_multiple_of(4);
            let body = Body::default().word(order::LOAD).word(size as u32);
            self.tell(body.bytes(piece).zeros(size - piece.len()))?;
        }
        // This says that it is over.
        self.tell(at(0))
    }

    /// Changes some bits of a register, which the first program reaches by itself.
    fn change_far(&mut self, register: u32, clear: u32, set: u32) -> Result<()> {
        let value = self.read_register(register)?;
        let body = Body::default().word(order::WRITE_REGISTER);
        self.tell(body.word(register).word(value & !clear | set))
    }

    fn read_register(&mut self, register: u32) -> Result<u32> {
        self.ask_number(Body::default().word(order::READ_REGISTER).word(register))
    }

    /// Makes the clock of the chip go fast.
    fn speed_up(&mut self) -> Result<()> {
        /// With each of the crystals that there can be, by how much it is multiplied, with the fraction,
        /// and how long it takes to settle.
        const CRYSTALS: [(u32, u32, u32); 8] = [
            (0xE, 0x2_AAA8, 2400),
            (0x24, 0x2_AAA8, 960),
            (0x1D, 0x1_5551, 1200),
            (0x1B, 0x4EC4, 1300),
            (0x12, 0x3_4B49, 1870),
            (0x12, 0x1_5551, 1920),
            (0x12, 0x2_6665, 2000),
            (0x1B, 0x4EC4, 2600),
        ];
        const FAST: u32 = 176_000_000;
        const IS_SET: u32 = 0x40_4020;
        const SPEED: u32 = 0x40_4024;
        const DIVIDER: u32 = 0x40_4028;
        const STAYS_ON: u32 = 1 << 18;
        const GOES_AROUND: u32 = 1 << 16;
        let (clock, radio) = (self.places.clock, self.places.radio_clock);
        let control = radio + 0x14;
        let which = self.read_register(clock + 0x32C)? >> 8 & 0b111;
        let (times, fraction, settles) = CRYSTALS[which as usize];
        self.change_far(clock + 0x2F4, 0x1F_FFFF, fraction | 1 << 18)?;
        self.change_far(radio + 0x18, 0x7FF, settles)?;
        self.change_far(clock + 0x114, 0b111, 1)?;
        self.write_far(DIVIDER, 1)?;
        self.change_far(control, 0, times | STAYS_ON)?;
        self.settle(radio)?;
        self.change_far(control, GOES_AROUND, 0)?;
        self.settle(radio)?;
        self.change_far(clock + 0x20, 0b11, 1)?;
        self.change_far(control, STAYS_ON, 0)?;
        self.write_far(IS_SET, 1)?;
        self.write_far(SPEED, FAST)
    }

    fn settle(&mut self, radio: u32) -> Result<()> {
        const PATIENCE: u64 = 1000;
        const IS_CHANGING: u32 = 1 << 5;
        let start = self.slot.now();
        while self.read_register(radio + 0x244)? & IS_CHANGING != 0 {
            let waited = self.slot.now().saturating_sub(start);
            if waited >= PATIENCE {
                return Err(Failure::Silent);
            }
            self.slot.rest(waited);
        }
        Ok(())
    }

    /// What is known of the board, as its maker measured it.
    fn give_board(&mut self, data: &[u8], most: usize) -> Result<()> {
        const MORE: u32 = INTEREST + 0xAC;
        const WHERE: u32 = INTEREST + 0x54;
        const IS_THERE: u32 = INTEREST + 0x58;
        // It wants a second part, which none of these has.
        if self.read_far(MORE)? != 0 && data.len() != most {
            return Err(Failure::File);
        }
        let place = self.read_far(WHERE)?;
        self.write_all_far(place, &data[..data.len().min(most)])?;
        self.write_far(IS_THERE, 1)
    }

    /// What this board is called, by what the first program says of it or, if it says nothing, by who
    /// made it. After this it has to be restarted.
    pub fn name(&mut self, file: &[u8], board: &Board) -> Result<String> {
        const SAY_WHICH: u32 = 0x10;
        let program = Program::read(file).ok_or(Failure::File)?;
        self.load(program.first)?;
        let said = self.run(SAY_WHICH)?;
        let (number, chip) = (said >> 10 & 0x1F, said >> 15 & 0b11);
        Ok(if said & 0xFF == 0 && number != 0 {
            format!("bus=pci,bmi-chip-id={chip},bmi-board-id={number}")
        } else {
            let Board {
                product,
                maker,
                model,
                ..
            } = board;
            format!(
                "bus=pci,vendor=168c,device={product:04x},\
                 subsystem-vendor={maker:04x},subsystem-device={model:04x}"
            )
        })
    }

    /// Brings its program and lets it start. Returns what that program can do.
    pub fn bring(
        &mut self,
        model: &Model,
        files: &[Vec<u8>],
        board: &Board,
        name: Option<&str>,
    ) -> Result<u32> {
        const TALKS: u32 = 2;
        const OPTIONS: u32 = INTEREST + 0x10;
        /// There is one device, that works as an access point, which is what the driver of Linux says even
        /// if it is not, and it finds out its own address.
        const HOW: u32 = 1 << 9 | 2 << 12 | 1 << 3;
        const KEEPS_CLOCK: u32 = INTEREST + 0x20;
        const SPEAKS: u32 = INTEREST + 0x14;
        /// How much is measured of each QCA9887.
        const MEASURED: usize = 2116;
        let [program, about] = files else {
            return Err(Failure::File);
        };
        let program = Program::read(program).ok_or(Failure::File)?;
        if program.dialect != model.dialect {
            return Err(Failure::File);
        }
        if self.version()? != model.version {
            return Err(Failure::Nonsense);
        }
        let data = match name {
            Some(name) => find(about, name, board)?,
            None => about,
        };
        if data.is_empty() {
            return Err(Failure::File);
        }
        if model.is_slow {
            // If it does not, everything is slower, and nothing else.
            if let Err(Failure::Bus(gone)) = self.speed_up() {
                return Err(gone.into());
            }
        }
        self.write_far(INTEREST, TALKS)?;
        let options = self.read_far(OPTIONS)?;
        self.write_far(OPTIONS, options | HOW)?;
        // How the bytes of a number go, and that nothing has to be turned around.
        self.write_far(INTEREST + 0x44, 0)?;
        self.write_far(INTEREST + 0x104, 0)?;
        self.write_far(INTEREST + 0xBC, board.product.into())?;

        let measured = match model.family {
            Family::Qca9887 => self.read_measured(MEASURED)?,
            _ => None,
        };
        if let Some(measured) = measured {
            self.give_board(&measured, model.board)?;
        } else {
            self.give_board(data, model.board)?;
            self.load(program.first)?;
            // It puts in its place what was measured of this chip when it was made.
            let result = self.run(0)?;
            if result != 0 && program.features & feature::IGNORES_FIRST == 0 {
                return Err(Failure::Refused);
            }
        }
        if program.features & feature::KEEPS_CLOCK != 0 {
            self.write_far(KEEPS_CLOCK, 1)?;
        }
        self.load(program.code)?;
        self.write_far(SPEAKS, 0)?;
        self.tell(Body::default().word(order::DONE))?;
        Ok(program.features)
    }
}

/// What is known of the board that has that name.
fn find<'a>(file: &'a [u8], name: &str, board: &Board) -> Result<&'a [u8]> {
    // The same card can be measured in another way in the computers of some makers.
    let longer = format!("{name},variant={}", board.variant);
    let longer = (!board.variant.is_empty()).then_some(longer.as_str());
    for name in longer.into_iter().chain([name]) {
        let found = files::board(file, name.as_bytes()).map_err(|()| Failure::File)?;
        if let Some(data) = found {
            return Ok(data);
        }
    }
    let [maker, model] = [board.maker, board.model].map(u32::from);
    Err(Failure::Model(maker << 16 | model))
}

/// The one that says that it is that version.
pub fn model(family: Family, version: u32) -> Result<&'static Model> {
    let mut all = MODELS.iter();
    let found = all.find(|one| (one.family, one.version) == (family, version));
    found.ok_or(Failure::Model(version))
}
