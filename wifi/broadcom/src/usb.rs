//! The adapters that are plugged into a port of USB, for whoever uses them.

use crate::cable::Cable;
use crate::orders::{Orders, number};
use crate::wireless::Wireless;
use crate::{Failure, Result, Step};
use alloc::vec::Vec;
use wifi::security::Skills;
use wifi::station::Action;
use wifi::wire::Report;
use wifi::{Band, Mac};
use wifi_card::Clock;
use wifi_card::ends::{Ends, Setting, Way};

/// How the adapter is reached. Its interface is of the class of each maker, 0xFF, with the subclass 2 and
/// the protocol 0xFF, and of its endpoints the first ones of bulk in each direction are used.
pub trait Bus: Clock {
    type Error;
    /// A request to the control endpoint, with its eight bytes. Returns how many of data there were. The
    /// answers to the orders can take up to two seconds.
    fn control(
        &mut self,
        request: [u8; 8],
        data: &mut [u8],
    ) -> core::result::Result<usize, Self::Error>;
    /// The number of its interface.
    fn interface(&self) -> u8;
    /// How much fits in a packet of its output, which depends on how fast the port goes.
    fn packet(&self) -> usize;
    /// If there is no room, it waits for it. With nothing, it sends an empty packet.
    fn send(&mut self, data: &[u8]) -> core::result::Result<(), Self::Error>;
    /// The next thing that has arrived, as it came: each one has its transfer, of up to [`LONGEST`] bytes.
    fn receive(&mut self) -> core::result::Result<Option<Vec<u8>>, Self::Error>;
}

/// The least that there has to be room for in each transfer of what arrives.
pub const LONGEST: usize = 1600;

/// Those of an interface that are used, first those of input, if it is the one of the wifi.
pub fn ends(one: &Setting) -> Option<Ends> {
    /// Those of a maker, and for wifi.
    const CLASS: [u8; 3] = [0xFF, 2, 0xFF];
    let ends = Ends::of(one, Way::Bulk).first(1, 1);
    ends.filter(|_| one.class == CLASS)
}

/// Whether an adapter with that maker and product is one of these. One that already has its program may
/// come back as another product.
pub fn is_one(vendor: u16, product: u16) -> bool {
    const ALL: [(u16, u16); 9] = [
        (0x0A5C, 0xBD1E),
        (0x0A5C, 0xBD17),
        (0x0A5C, 0xBD1F),
        (0x0A5C, 0xBD27),
        (0x13B1, 0x0039),
        (0x043E, 0x3101),
        (0x04B4, 0xBD29),
        (0x0A5C, 0x0BDC),
        (0x04B4, 0x0BDC),
    ];
    ALL.contains(&(vendor, product))
}

fn find(chip: u32, revision: u32) -> Option<(&'static str, &'static str)> {
    Some(match (chip, revision) {
        (43143, _) => ("Broadcom BCM43143", "brcm/brcmfmac43143.bin"),
        // Of the other revisions there is no program.
        (43235, 3) => ("Broadcom BCM43235", "brcm/brcmfmac43236b.bin"),
        (43236, 3) => ("Broadcom BCM43236", "brcm/brcmfmac43236b.bin"),
        (43238, 3) => ("Broadcom BCM43238", "brcm/brcmfmac43236b.bin"),
        (43242, _) => ("Broadcom BCM43242", "brcm/brcmfmac43242a.bin"),
        (43566, _) => ("Broadcom BCM43566", "brcm/brcmfmac43569.bin"),
        (43569, _) => ("Broadcom BCM43569", "brcm/brcmfmac43569.bin"),
        // In linux-firmware it is in the other folder, but its license is that of Cypress.
        (0x4373, _) => ("Cypress CYW4373", "cypress/brcmfmac4373.bin"),
        _ => return None,
    })
}

/// These programs come with a header, that the chip also reads.
fn check_program<E>(data: &[u8]) -> Result<(), E> {
    const HEADER: usize = 28;
    const IS_PLAIN: u32 = 0x20;
    let word = |at| crate::orders::word(data, at).ok_or(Failure::File);
    let is_whole = word(4)? as usize == data.len();
    let is_plain = word(12)? & IS_PLAIN != 0;
    let fits = (word(16)? as usize) < data.len().saturating_sub(HEADER);
    match data.starts_with(b"HDR0") && is_whole && is_plain && fits {
        true => Ok(()),
        false => Err(Failure::File),
    }
}

pub struct Stick<B> {
    cable: Cable<B>,
    spare: Mac,
    step: Step,
    wireless: Wireless,
}

impl<B: Bus> Stick<B> {
    /// `spare` is an address made up for this adapter, that nobody else has: some do not have one of
    /// their own.
    pub fn new(bus: B, spare: Mac) -> Self {
        Self {
            cable: Cable::new(bus),
            spare,
            step: Step::Identify,
            wireless: Wireless::new(),
        }
    }

    /// The last thing that was begun with it.
    pub fn step(&self) -> Step {
        self.step
    }

    pub fn mac(&self) -> Mac {
        self.wireless.mac
    }

    /// The elements that say what it can do, in each band.
    pub fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        self.wireless.abilities()
    }

    /// What it can do about how a network is protected, once it has started.
    pub fn skills(&self) -> Skills {
        self.wireless.skills()
    }

    /// Which one it is, and the file that it needs, as it is called with its folder. If it already has
    /// its program, it needs none.
    pub fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), B::Error> {
        self.step = Step::Identify;
        let Some((chip, revision)) = self.cable.who()? else {
            return Ok(("Broadcom", Vec::new()));
        };
        let (name, file) = find(chip, revision).ok_or(Failure::Model(chip))?;
        Ok((name, Vec::from([file])))
    }

    /// Leaves it with its program working. When it receives it, it may unplug itself and come back with
    /// another product: then this fails as if it had been taken out, and the one that comes back needs no
    /// file.
    pub fn start(&mut self, files: &[Vec<u8>]) -> Result<(), B::Error> {
        self.cable.forget();
        self.wireless.forget();
        let (_, names) = self.identify()?;
        self.step = Step::Program;
        if names.is_empty() {
            self.cable.settle()?;
            // It may be in the middle of something, from the last time.
            self.cable.change(number::LEAVE, &[])?.ok();
            self.cable.change(number::DOWN, &[1, 0, 0, 0])?.ok();
        } else {
            let program = files.first().ok_or(Failure::File)?;
            check_program(program)?;
            self.cable.bring(program)?;
        }
        self.step = Step::Prepare;
        // What it was saying is not of now.
        self.cable.forget();
        self.wireless.prepare(&mut self.cable, None, self.spare)?;
        self.step = Step::Ready;
        Ok(())
    }

    /// Everything that has happened. If it fails, it has to be started again, and then this says what has
    /// been lost.
    pub fn receive(&mut self) -> Result<Vec<Report>, B::Error> {
        self.wireless.receive(&mut self.cable)
    }

    pub fn perform(&mut self, action: &Action) -> Result<(), B::Error> {
        self.wireless.perform(&mut self.cable, action)
    }

    /// Leaves it silent. It can be started again.
    pub fn stop(&mut self) {
        // If it is no longer there, it is already silent.
        let _ = self.wireless.perform(&mut self.cable, &Action::Leave);
        let _ = self.cable.change(number::DOWN, &[1, 0, 0, 0]);
        self.cable.forget();
        self.wireless.forget();
        self.step = Step::Identify;
    }
}
