//! A touchpad: how it is started and how what it says is read.

use crate::Error;
use crate::acpi::Place;
use crate::fingers::Fingers;
pub use crate::hid::Bus;
use crate::hid::{Kind, Link};
use crate::report::{Description, Mouse, Movement};
use crate::touch::Touch;
use alloc::vec::Vec;

pub struct Panel {
    pub address: u8,
    pub vendor: u16,
    pub product: u16,
    /// Whether the pin tells when it has something to say. If not, it has to be asked now and then.
    pub has_signal: bool,
    mouse: Option<Mouse>,
    /// What it does in its finger mode, if it has gone into it.
    touch: Option<(Touch, Fingers)>,
    link: Link,
}

impl Panel {
    /// Looks for it in the places where it may be and starts it. `signal` tells whether its pin is
    /// active, if it is known which one it is.
    pub fn start(
        bus: &mut impl Bus,
        place: &Place,
        mut signal: Option<impl FnMut() -> bool>,
    ) -> Result<Self, Error> {
        let (link, reports) = Link::start(bus, place, signal.as_mut())?;
        let reports = Description::read(&reports);
        let mouse = Mouse::find_in(&reports);
        // As a mouse it only sees one finger. If it does not go into the other mode, it stays like that.
        let touch = Touch::find(&reports).filter(|touch| link.fits(touch.size()));
        let touch = touch.filter(|touch| {
            let mut orders = touch.orders.iter();
            orders.all(|(id, data)| link.set(bus, Kind::Feature, *id, data).is_ok())
        });
        let touch = touch.map(|touch| {
            let fingers = Fingers::new(touch.area(), !touch.has_right_button());
            (touch, fingers)
        });
        match &mouse {
            None if touch.is_none() => return Err(Error::NotAMouse),
            Some(mouse) if !link.fits(mouse.size()) => return Err(Error::Strange),
            _ => {}
        }
        Ok(Self {
            address: link.address,
            vendor: link.vendor,
            product: link.product,
            has_signal: link.has_signal,
            mouse,
            touch,
            link,
        })
    }

    /// Whether it tells about each finger.
    pub fn has_fingers(&self) -> bool {
        self.touch.is_some()
    }

    /// Something that it said before may mean something only now: the time is in milliseconds.
    pub fn wait(&mut self, now: u64) -> Option<Movement> {
        self.touch.as_mut()?.1.wait(now)
    }

    /// What it has to say, if there is anything, which may mean several things or none.
    pub fn read(&mut self, bus: &mut impl Bus, now: u64) -> Result<Option<Vec<Movement>>, Error> {
        let Some(report) = self.link.read(bus)? else {
            return Ok(None);
        };
        let all = match &mut self.touch {
            Some((touch, fingers)) if touch.is_its(report) => match touch.read(report) {
                Some(frame) => fingers.follow(frame.fingers, frame.buttons, now),
                None => Vec::new(),
            },
            _ => {
                let mouse = self.mouse.as_ref();
                mouse
                    .and_then(|mouse| mouse.read(report))
                    .into_iter()
                    .collect()
            }
        };
        Ok(Some(all))
    }
}
