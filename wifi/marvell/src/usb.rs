//! The adapters that are plugged into a port of USB, for whoever uses them.
//!
//! Each one is seen twice: first as something that only takes its program, and when it works, as another
//! adapter with another product.

use crate::cable::Cable;
use crate::files::Program;
use crate::wireless::{Traits, Wireless};
use crate::{Failure, Result, Step};
use alloc::vec::Vec;
use wifi::security::Skills;
use wifi::station::Action;
use wifi::wire::Report;
use wifi::{Band, Mac};
use wifi_card::Clock;
use wifi_card::ends::{self, Ends, Point, Setting};

/// How the adapter is reached. Two of its ways are used in each direction: those of the endpoint 1, which can
/// be of bulk or of interrupts, for the orders, their answers and the news; and those of the endpoint 2, of
/// bulk, for the frames. While it does not have its program, only the first ones are used, and there may not
/// be others.
pub trait Bus: Clock {
    type Error;
    /// How much fits in a packet of that output.
    fn packet(&self, way: Way) -> usize;
    /// If there is no room, it waits for it. With nothing, it sends an empty packet.
    fn send(&mut self, way: Way, data: &[u8]) -> core::result::Result<(), Self::Error>;
    /// The next thing that has arrived, as it came, and where: each one has its transfer, of up to
    /// [`LONGEST`] bytes.
    fn receive(&mut self) -> core::result::Result<Option<(Way, Vec<u8>)>, Self::Error>;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// The endpoint 1.
    Orders,
    /// The endpoint 2.
    Frames,
}

/// The least that there has to be room for in each transfer of what arrives. For the orders, half is enough.
pub const LONGEST: usize = 4096;

/// The class of the interface of those that have their program. Those with Bluetooth have others. Without
/// the program, any interface is good.
pub const CLASS: [u8; 3] = [0xFF; 3];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Model {
    name: &'static str,
    file: &'static str,
    traits: Traits,
    /// It already has its program.
    pub is_running: bool,
}

/// Those of an interface that are used, first those of input, if it is the one of the wifi.
///
/// That of the frames, and that of everything else, which is always the last one.
pub fn ends(one: &Setting, model: Model) -> Option<Ends> {
    const NUMBERS: [u8; 2] = [2, 1];
    let all = |is_in| {
        let is_it = |one: &Point, number| (one.address & 0xF, one.is_in()) == (number, is_in);
        let find = |number| one.points.iter().find(|one| is_it(one, number));
        let found = NUMBERS.into_iter().filter_map(find).copied();
        found
            .filter(|one| one.way != ends::Way::Isochronous)
            .collect()
    };
    let ends = Ends {
        inputs: all(true),
        outputs: all(false),
    };
    let (inputs, outputs) = ends.counts();
    // Until it has its program, it may only have the last one.
    let is_right = match model.is_running {
        true => {
            let is_bulk = || ends.inputs[0].way == ends::Way::Bulk;
            one.class == CLASS && (inputs, outputs) == (2, 2) && is_bulk()
        }
        false => {
            let last = ends.inputs.last();
            last.is_some_and(|one| one.address & 0xF == 1) && inputs == outputs
        }
    };
    is_right.then_some(ends)
}

/// Which one an adapter with that maker and product is, if it is one of these.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    const MARVELL: u16 = 0x1286;
    let (name, file, has_long_search) = match product {
        0x2041 | 0x2042 => ("Marvell 88W8766", "mrvl/usb8766_uapsta.bin", true),
        0x2043 | 0x2044 => ("Marvell 88W8797", "mrvl/usb8797_uapsta.bin", false),
        0x2049 | 0x204A => ("Marvell 88W8801", "mrvl/usb8801_uapsta.bin", false),
        0x2052 | 0x204E => ("Marvell 88W8997", "mrvl/usbusb8997_combo_v4.bin", true),
        _ => return None,
    };
    let is_newest = matches!(product, 0x2052 | 0x204E);
    (vendor == MARVELL).then_some(Model {
        name,
        file,
        traits: Traits {
            has_long_search,
            longest: if is_newest { 4096 } else { 2048 },
            may_prove: is_newest,
        },
        is_running: matches!(product, 0x2042 | 0x2044 | 0x204A | 0x204E),
    })
}

pub struct Stick<B> {
    cable: Cable<B>,
    model: Model,
    step: Step,
    wireless: Wireless,
}

impl<B: Bus> Stick<B> {
    /// `model` is what [`find`] says.
    pub fn new(bus: B, model: Model) -> Self {
        Self {
            cable: Cable::new(bus),
            model,
            step: Step::Identify,
            wireless: Wireless::new(model.traits),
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

    /// What it is called, and the file that it needs, as it is called with its folder. If it already has its
    /// program, it needs none.
    pub fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), B::Error> {
        self.step = Step::Identify;
        let files = match self.model.is_running {
            true => Vec::new(),
            false => Vec::from([self.model.file]),
        };
        Ok((self.model.name, files))
    }

    /// Leaves it with its program working. One that does not have it unplugs itself when it receives it and
    /// comes back as another adapter: then this fails as if it had been taken out, and the one that comes
    /// back needs no file.
    pub fn start(&mut self, files: &[Vec<u8>]) -> Result<(), B::Error> {
        self.cable.forget();
        self.wireless.forget();
        if !self.model.is_running {
            self.step = Step::Program;
            let program = Program::read(files.first().ok_or(Failure::File)?)?;
            self.cable.bring(&program)?;
            return Err(self.cable.wait_to_go());
        }
        self.step = Step::Prepare;
        self.wireless.prepare(&mut self.cable, None, true)?;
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
        // Without having been prepared, there is nothing to say to it.
        if self.step == Step::Ready {
            self.wireless.stop(&mut self.cable);
        }
        self.cable.forget();
        self.wireless.forget();
        self.step = Step::Identify;
    }
}
