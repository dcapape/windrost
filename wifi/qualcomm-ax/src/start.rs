//! What has to be done with the chip before it can be used, and each time that it fails.

use crate::boot::program;
use crate::chip::Chip;
use crate::country;
use crate::engines::Engines;
use crate::files::{self, About};
use crate::frames::Frames;
use crate::messages::{Card, Given, Messages};
use crate::pci::{Board, Family, Model, QUALCOMM};
use crate::rings::{self, Rings};
use crate::wmi::{self, card, own, service};
use crate::{Failure, Result};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use wifi_card::Slot;

/// What is being done with it, to know where it has failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Identify,
    /// Leaving it as when it is turned on.
    Open,
    /// Giving it its program.
    Program,
    /// Finding out which board it is, and giving it memory.
    Board,
    /// Giving it what is known of its board.
    Data,
    /// Coming to an agreement with the program that has just started.
    Agree,
    FindOut,
    /// The part that takes care of the frames.
    Frames,
    Prepare,
    Ready,
}

/// What a board is called in its file, without what tells apart those that say that they are the same.
/// For the first family, only what the chip says of itself is there.
fn name(family: Family, board: &Board, card: Card) -> String {
    let Board {
        product,
        maker,
        model,
        ..
    } = board;
    let Card { chip, board, .. } = card;
    let which = match family {
        Family::Qca6390 => String::new(),
        Family::Wcn6855 | Family::Wcn7850 => format!(
            ",vendor={QUALCOMM:04x},device={product:04x},subsystem-vendor={maker:04x},\
             subsystem-device={model:04x}"
        ),
    };
    format!("bus=pci{which},qmi-chip-id={chip},qmi-board-id={board}")
}

impl<S: Slot> Chip<S> {
    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Which one it is, and the files that it needs, as they are called inside of its
    /// [`folder`](crate::pci::folder).
    pub fn identify(&mut self) -> Result<(&'static str, &'static [&'static str])> {
        let model = self.find_model()?;
        Ok((model.name, model.files))
    }

    /// The folder of linux-firmware where those files are.
    pub fn folder(&self) -> &'static str {
        crate::pci::folder(self.board.product)
    }

    fn find_model(&mut self) -> Result<&'static Model> {
        self.step = Step::Identify;
        self.link.bus.forget_window();
        self.link.bus.model(self.family)
    }

    /// Leaves it as when the computer is turned on, and with its program working. The files go in the
    /// order in which they were asked for.
    pub fn start(&mut self, files: &[Vec<u8>]) -> Result<()> {
        const TRIES: u32 = 3;
        let mut tries = 1;
        loop {
            match self.start_once(files) {
                Err(error @ (Failure::File | Failure::Model(_) | Failure::SwitchedOff)) => {
                    return Err(error);
                }
                Err(_) if tries < TRIES => tries += 1,
                result => return result,
            }
        }
    }

    fn start_once(&mut self, files: &[Vec<u8>]) -> Result<()> {
        let [program, boards, second, rules @ ..] = files else {
            return Err(Failure::File);
        };
        self.forget();
        let model = self.find_model()?;
        self.step = Step::Open;
        self.link.bus.restart(model.family, true)?;
        self.step = Step::Program;
        self.give_program(program)?;

        self.step = Step::Board;
        let link = &mut self.link;
        link.messages.meet(&mut link.bus, model.family)?;
        link.messages.lend(&mut link.bus)?;
        let card = link.messages.card(&mut link.bus)?;
        self.step = Step::Data;
        self.give_board(card, boards, rules.first().map(Vec::as_slice))?;
        let places = model.family.places();
        let link = &mut self.link;
        link.messages.give_second(&mut link.bus, second)?;
        let seen = rings::seen(places);
        link.messages.begin(&mut link.bus, model.family, &seen)?;

        self.step = Step::Agree;
        let mut rings = Rings::default();
        link.engines = Some(Engines::open(&mut link.bus, places, &mut rings)?);
        let frames = Frames::open(&mut link.bus, rings, model.family, places, card.inside)?;
        self.frames = Some(Box::new(frames));
        link.open()?;
        self.step = Step::FindOut;
        self.find_out()?;
        self.step = Step::Frames;
        self.open_frames()?;
        self.step = Step::Prepare;
        self.prepare()?;
        self.create()?;
        self.step = Step::Ready;
        Ok(())
    }

    /// Its first program takes the second one from the start of the file, and that one takes the rest.
    fn give_program(&mut self, file: &[u8]) -> Result<()> {
        const PATIENCE: u64 = 5000;
        let link = &mut self.link;
        let bus = &mut link.bus;
        link.messages = Messages::new();
        let talk = &mut link.messages.talk;
        bus.leave_program(file)?;
        talk.lay(bus);
        bus.begin()?;
        if bus.program()? != program::FIRST {
            return Err(Failure::Refused);
        }
        bus.give_start()?;
        talk.wait(bus, PATIENCE, |_, bus| bus.has_start())?;
        bus.give_rest(file.len())?;
        talk.wait(bus, PATIENCE, |_, bus| bus.has_rest())?;
        talk.wait(bus, PATIENCE, |talk, bus| {
            Ok(talk.is_told() && bus.program()? == program::LAST)
        })?;
        // If it is spoken to at once, it may not hear it.
        bus.slot.sleep(1);
        talk.open(bus)
    }

    /// Gives it what is known of its board, and the rules of the countries if there are any.
    fn give_board(&mut self, card: Card, file: &[u8], rules: Option<&[u8]>) -> Result<()> {
        const LONGEST: usize = 256 << 10;
        let usual = name(self.family, &self.board, card);
        let variant = &self.board.variant;
        let name = match variant.is_empty() {
            true => usual.clone(),
            false => format!("{usual},variant={variant}"),
        };
        let family = self.family;
        let find = |about, name: &str| {
            files::find(file, family, about, name.as_bytes()).map_err(|()| Failure::File)
        };
        let is_right = |data: &&[u8]| !data.is_empty() && data.len() <= LONGEST;
        // If it does not know that variant, the usual one of that same board.
        let data = match find(About::Board, &name)? {
            Some(data) => Some(data),
            None => find(About::Board, &usual)?,
        };
        let data = data.ok_or(Failure::Model(card.board))?;
        if !is_right(&data) {
            return Err(Failure::File);
        }
        let link = &mut self.link;
        let own = match find(About::Rules, &name)? {
            Some(own) => Some(own),
            None => find(About::Rules, "bus=pci")?,
        };
        if let Some(rules) = own.or(rules).filter(is_right) {
            // Its program has its own ones too.
            match link
                .messages
                .give(&mut link.bus, Given::Rules, card.board, rules)
            {
                Err(Failure::Refused) | Ok(()) => {}
                error => return error,
            }
        }
        link.messages
            .give(&mut link.bus, Given::Board, card.board, data)
    }

    /// What its program can do, and where it can be.
    fn find_out(&mut self) -> Result<()> {
        const PATIENCE: u64 = 5000;
        const RULES: u64 = 1000;
        self.wait(PATIENCE, |own| {
            let noted = &own.noted;
            let has_more = noted.has(service::SAYS_MORE);
            noted.services.is_some() && noted.has_radios && (!has_more || noted.has_all)
        })?;
        self.services = self.noted.services.take().unwrap_or_default();
        self.services.more = core::mem::take(&mut self.noted.more);
        [self.services.two, self.services.five] = self.noted.radios;
        if self.services.two.is_none() && self.services.five.is_none() {
            return Err(Failure::Nonsense);
        }
        if let Some(frames) = &mut self.frames {
            frames.open_in(&mut self.link.bus)?;
        }
        let more = wmi::More::new(&self.services, self.noted.more_flags);
        self.order(wmi::init(self.family, self.antennas(), more))?;
        self.wait(PATIENCE, |own| own.noted.ready.is_some())?;
        let mac = self.noted.ready.unwrap_or_default();
        // It has one, and it is not one of those of a group.
        if mac == [0; 6] || mac[0] & 1 != 0 {
            return Err(Failure::Nonsense);
        }
        self.mac = mac;
        self.until(RULES, |own| own.noted.rules.is_some())?;
        let has_five = self.services.five.is_some();
        let rules = self.noted.rules.take().unwrap_or_default();
        self.allowed = match rules.is_empty() {
            true => country::everywhere(has_five),
            false => country::allowed(&rules, has_five),
        };
        if self.services.two.is_none() {
            self.allowed
                .retain(|one| one.channel.band != wifi::Band::Two);
        }
        if self.allowed.is_empty() {
            return Err(Failure::Refused);
        }
        self.order(wmi::use_both())
    }

    /// The way in and out of the frames.
    fn open_frames(&mut self) -> Result<()> {
        const PATIENCE: u64 = 3000;
        const KNOWN: u8 = 3;
        if let Some(frames) = &self.frames {
            frames.ask(&mut self.link)?;
        }
        self.wait(PATIENCE, |own| own.noted.version.is_some())?;
        if self.noted.version != Some(KNOWN) {
            return Err(Failure::Nonsense);
        }
        match &self.frames {
            Some(frames) => frames.tell(&mut self.link),
            None => Err(Failure::Silent),
        }
    }

    /// How the whole card works.
    fn prepare(&mut self) -> Result<()> {
        self.order(wmi::set_card(card::PROTECTS_PRIORITIES, 1))?;
        self.order(wmi::set_card(card::CHANGES_WIDTH, 1))?;
        if self.family != Family::Wcn7850 && self.services.has(service::OTHER_ADDRESS) {
            self.order(wmi::maker(self.mac))?;
        }
        self.order(wmi::set_card(card::ARP_PRIORITY, 0))?;
        self.order(wmi::mind_radars())?;
        self.order(wmi::set_card(card::FOR_EVERYONE, 1))?;
        let antennas = wmi::every_antenna(self.antennas());
        self.order(wmi::set_card(card::SENDS_WITH, antennas))?;
        self.order(wmi::set_card(card::RECEIVES_WITH, antennas))?;
        self.order(wmi::channels(&self.allowed))?;
        self.order(wmi::give_apart())
    }

    /// The network interface, which is always the same one.
    fn create(&mut self) -> Result<()> {
        /// It never asks for room because of how long a frame is.
        const NEVER: u32 = 2347;
        /// It listens all the time.
        const AWAKE: [(u32, u32); 3] = [(0, 0), (1, 1), (2, 0)];
        const NATIVE: u32 = 1;
        let of = |radio: Option<wmi::Radio>| radio.map_or(0, |one| one.antennas.min(2));
        let antennas = [of(self.services.two), of(self.services.five)];
        self.order(wmi::create(self.family, self.mac, antennas))?;
        self.order(wmi::set_own(own::TAKES, NATIVE))?;
        self.order(wmi::set_own(own::GIVES, NATIVE))?;
        self.order(wmi::set_own(own::ANTENNAS, self.antennas().into()))?;
        for (which, value) in AWAKE {
            self.order(wmi::save_power_how(which, value))?;
        }
        self.order(wmi::save_power(false))?;
        let [least, most] = self.services.power;
        let power = u32::from(country::POWER).max(least).min(most) * 2;
        if self.services.two.is_some() {
            self.order(wmi::set_card(card::POWER_TWO, power))?;
        }
        if self.services.five.is_some() {
            self.order(wmi::set_card(card::POWER_FIVE, power))?;
        }
        self.order(wmi::set_own(own::ASKS_FIRST_FROM, NEVER))
    }

    /// Leaves it without working.
    pub fn stop(&mut self) {
        let link = &mut self.link;
        link.engines = None;
        link.messages.end(&mut link.bus);
        // It may no longer answer. In any case it is restarted, so that it does not touch the memory.
        let _ = link.messages.talk.close(&mut link.bus);
        let _ = link.bus.restart(self.family, false);
        link.messages = Messages::new();
        self.forget();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_boards_are_called() {
        let board = Board {
            product: 0x1103,
            maker: 0x105B,
            model: 0xE0CE,
            ..Board::default()
        };
        let card = Card {
            chip: 18,
            board: 255,
            inside: None,
        };
        let known = "bus=pci,vendor=17cb,device=1103,subsystem-vendor=105b,subsystem-device=e0ce,\
                     qmi-chip-id=18,qmi-board-id=255";
        assert_eq!(name(Family::Wcn6855, &board, card), known);
        let known = "bus=pci,qmi-chip-id=18,qmi-board-id=255";
        assert_eq!(name(Family::Qca6390, &board, card), known);
    }
}
