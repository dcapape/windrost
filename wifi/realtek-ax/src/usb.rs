//! The chip through USB. Its registers are read and written with requests to the control endpoint, and
//! the rest goes through several endpoints of its own, one for each queue.

use crate::link::{Link, Queue, Way};
use crate::names::*;
use crate::{Failure, Model, Result, air};
use alloc::collections::VecDeque;
use alloc::vec::Vec;
use wifi_card::Clock;
use wifi_card::ends::{self, Ends, Setting};

/// How many endpoints it can have to receive, of which only the first one is used, and to send.
pub const INPUTS: core::ops::RangeInclusive<usize> = 1..=2;
pub const OUTPUTS: core::ops::RangeInclusive<usize> = 6..=7;
/// How much has to fit in what is received at once.
pub const RECEIVED: usize = 20480;

/// How the adapter is reached.
pub trait Bus: Clock {
    type Error;
    /// A request to the control endpoint, with its eight bytes. Returns how many of data there were.
    fn control(
        &mut self,
        request: [u8; 8],
        data: &mut [u8],
    ) -> core::result::Result<usize, Self::Error>;
    /// How many outputs it has.
    fn outputs(&self) -> usize;
    /// How much fits in a packet of one of its outputs, which depends on how fast the port goes.
    fn packet(&self) -> usize;
    /// Sends something through one of the outputs, which are numbered in the order in which the card
    /// says them. If there is no room, it waits for it. With nothing, it sends an empty packet.
    fn send(&mut self, output: usize, data: &[u8]) -> core::result::Result<(), Self::Error>;
    /// The next thing that has arrived.
    fn receive(&mut self) -> core::result::Result<Option<Vec<u8>>, Self::Error>;
}

/// Those of an interface that are used, first those of input, if it is the one of the wifi.
pub fn ends(one: &Setting) -> Option<Ends> {
    let ends = Ends::of(one, ends::Way::Bulk);
    let (inputs, outputs) = ends.counts();
    let is_right = INPUTS.contains(&inputs) && OUTPUTS.contains(&outputs);
    ends.first(1, outputs).filter(|_| is_right)
}

/// Which one an adapter with that maker and product is. They do not say it in any other way: their
/// class is that of each manufacturer.
pub fn find(vendor: u16, product: u16) -> Option<Model> {
    const RTL8851B: [(u16, u16); 6] = [
        (0x0BDA, 0xB831),
        (0x0BDA, 0xB851),
        (0x2001, 0x332A),
        (0x2C4E, 0x0128),
        (0x3625, 0x010B),
        (0x7392, 0xE611),
    ];
    const RTL8852A: [(u16, u16); 15] = [
        (0x0411, 0x0312),
        (0x056E, 0x4020),
        (0x0B05, 0x1997),
        (0x0BDA, 0x8832),
        (0x0BDA, 0x885A),
        (0x0BDA, 0x885C),
        (0x2001, 0x3321),
        (0x2001, 0x3323),
        (0x2001, 0x332C),
        (0x2357, 0x013F),
        (0x2357, 0x0140),
        (0x2357, 0x0141),
        (0x2C4E, 0x0124),
        (0x3625, 0x010D),
        (0x3625, 0x010F),
    ];
    const RTL8852B: [(u16, u16); 15] = [
        (0x0BDA, 0xB832),
        (0x0BDA, 0xB83A),
        (0x0BDA, 0xB852),
        (0x0BDA, 0xB85A),
        (0x0BDA, 0xA85B),
        (0x0586, 0x3428),
        (0x0B05, 0x1A62),
        (0x0B05, 0x1CB6),
        (0x0DB0, 0x6931),
        (0x0DB0, 0xF0C8),
        (0x2001, 0x3327),
        (0x3574, 0x6121),
        (0x35BC, 0x0100),
        (0x35BC, 0x0108),
        (0x7392, 0x6822),
    ];
    // The guide also knows 28DE:2432, which must not be used in 2.4 GHz: it is not here.
    const RTL8852C: [(u16, u16); 11] = [
        (0x0411, 0x03A6),
        (0x056E, 0x4024),
        (0x0BDA, 0xC832),
        (0x0BDA, 0xC85A),
        (0x0BDA, 0xC85D),
        (0x0DB0, 0x991D),
        (0x2C7C, 0x8206),
        (0x35B2, 0x0502),
        (0x35BC, 0x0101),
        (0x35BC, 0x0102),
        (0x37AD, 0x0103),
    ];
    const RTL8922A: [(u16, u16); 19] = [
        (0x0411, 0x03EF),
        (0x0502, 0x76D7),
        (0x056E, 0x4025),
        (0x056E, 0x4026),
        (0x057C, 0x8701),
        (0x0B05, 0x1BCF),
        (0x0B05, 0x1BD2),
        (0x0B05, 0x1D84),
        (0x0BDA, 0x8912),
        (0x0DB0, 0xDA0E),
        (0x2001, 0x332B),
        (0x3625, 0x010A),
        (0x37AD, 0x0100),
        (0x37AD, 0x0101),
        (0x37AD, 0x0104),
        (0x37AD, 0x0106),
        (0x7392, 0x3822),
        (0x7392, 0x4822),
        (0x7392, 0x5822),
    ];
    let own = (vendor, product);
    let all = [
        (Model::Rtl8851b, &RTL8851B[..]),
        (Model::Rtl8852a, &RTL8852A),
        (Model::Rtl8852b, &RTL8852B),
        (Model::Rtl8852c, &RTL8852C),
        (Model::Rtl8922a, &RTL8922A),
    ];
    let is_own = |(_, known): &(Model, &[(u16, u16)])| known.contains(&own);
    all.into_iter().find(is_own).map(|(model, _)| model)
}

/// The registers that are not in the same place in all of them.
struct Places {
    how: u32,
    restarts: u32,
    moves: u32,
    signals: u32,
    which: u32,
    bursts: u32,
}

fn places(model: Model) -> Places {
    match model {
        Model::Rtl8852c => Places {
            how: R_AX_USB_HOST_REQUEST_2_V1,
            restarts: R_AX_USB_WLAN0_1_V1,
            moves: R_AX_HCI_FUNC_EN_V1,
            signals: R_AX_USB3_MAC_NPI_CONFIG_INTF_0_V1,
            which: R_AX_USB_ENDPOINT_0_V1,
            bursts: R_AX_USB_ENDPOINT_2_V1,
        },
        _ => Places {
            how: R_AX_USB_HOST_REQUEST_2,
            restarts: R_AX_USB_WLAN0_1,
            moves: R_AX_HCI_FUNC_EN,
            signals: R_AX_USB3_MAC_NPI_CONFIG_INTF_0,
            which: R_AX_USB_ENDPOINT_0,
            bursts: R_AX_USB_ENDPOINT_2,
        },
    }
}

/// Through which of its outputs each queue goes.
fn output(queue: Queue) -> usize {
    match queue {
        Queue::Management => 0,
        Queue::Orders => 2,
        Queue::Usual => 3,
        Queue::Background => 4,
        Queue::Video => 5,
        Queue::Voice => 6,
    }
}

/// The way, which chip there is behind once it is known, and what has arrived and nobody has asked for
/// yet.
pub struct Usb<B> {
    bus: B,
    model: Option<Model>,
    arrived: VecDeque<Vec<u8>>,
}

impl<B: Bus> Usb<B> {
    pub fn new(bus: B) -> Self {
        Self {
            bus,
            model: None,
            arrived: VecDeque::new(),
        }
    }

    /// Some are not answered the first time.
    fn request(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, B::Error> {
        const TRIES: u32 = 5;
        let mut tries = 1;
        loop {
            match self.bus.control(request, data) {
                Ok(size) => return Ok(size),
                Err(_) if tries < TRIES => tries += 1,
                Err(error) => return Err(error.into()),
            }
            self.sleep(5);
        }
    }

    fn ask<const N: usize>(&mut self, register: u32) -> Result<[u8; N], B::Error> {
        let [low, high, page, _] = register.to_le_bytes();
        let mut value = [0; N];
        let size = self.request([0xC0, 5, low, high, page, 0, N as u8, 0], &mut value)?;
        if size != N {
            return Err(Failure::Nonsense);
        }
        Ok(value)
    }

    fn tell<const N: usize>(&mut self, register: u32, mut value: [u8; N]) -> Result<(), B::Error> {
        let [low, high, page, _] = register.to_le_bytes();
        self.request([0x40, 5, low, high, page, 0, N as u8, 0], &mut value)?;
        Ok(())
    }

    /// The registers of the part that speaks can lose their clock, and then they read a known number.
    /// They are only read whole.
    fn read_speaker(&mut self, register: u32) -> Result<u32, B::Error> {
        let at = register & !3;
        let mut value = u32::from_le_bytes(self.ask(at)?);
        for _ in 0..MAC_REG_POOL_COUNT {
            if value != RTW89_R32_DEAD {
                break;
            }
            self.write(R_AX_CK_EN, B_AX_CMAC_ALLCKEN)?;
            value = u32::from_le_bytes(self.ask(at)?);
        }
        Ok(value >> ((register & 3) * 8))
    }

    fn change(&mut self, register: u32, off: u32, on: u32) -> Result<(), B::Error> {
        let old = self.read(register)?;
        self.write(register, old & !off | on)
    }

    fn speed_up_seven(&mut self) -> Result<bool, B::Error> {
        const WAIT: u32 = B_BE_MATCH_CNT.trailing_zeros();
        const FASTER: u32 = B_BE_RSM_EN_V1
            | B_BE_NO_PDN_CHIPOFF_V1
            | B_BE_USB_AUTO_INSTALL_MASK
            | B_BE_USB23_SW_MODE
            | USB_SWITCH_DELAY << WAIT;
        const FORCED: u32 = B_BE_USB3_FORCE
            | B_BE_USB2_FORCE
            | B_BE_FORCE_U3_CK
            | B_BE_FORCE_U2_CK
            | B_BE_FORCE_CLK_U2
            | B_BE_USB3_GEN_MODE
            | B_BE_USB3_LANE_MODE
            | B_BE_MATCH_CNT;
        if self.is_super() {
            return Ok(false);
        }
        let pads = self.read(R_BE_PAD_CTRL2)?;
        if (pads & B_BE_MATCH_CNT) >> WAIT == USB_SWITCH_DELAY {
            return Ok(false);
        }
        // It may already have gone.
        _ = self.write(R_BE_PAD_CTRL2, pads & !FORCED | FASTER);
        Ok(true)
    }

    /// How several things that arrive are put together, so that the computer is asked for fewer.
    fn set_together(&mut self, model: Model) -> Result<(), B::Error> {
        const TIME: u32 = B_AX_RXAGG_0_TIME_32US_TH.trailing_zeros();
        const SIZE: u32 = B_AX_RXAGG_0_BUF_SZ_4K.trailing_zeros();
        const SMALL_SIZE: u32 = B_AX_RXAGG_0_BUF_SZ_1K.trailing_zeros();
        const LONG: u32 = 32 << TIME;
        if !matches!(model, Model::Rtl8852c | Model::Rtl8922a) {
            return self.write(R_AX_RXAGG_0, B_AX_RXAGG_0_EN | LONG | 5 << SIZE);
        }
        let time = if self.is_super() { 1 << TIME } else { LONG };
        let all = B_AX_RXAGG_0_EN | B_AX_RXAGG_0_NUM_TH | time | 20 << SMALL_SIZE;
        self.write(R_AX_RXAGG_0_V1, all)?;
        self.write(R_AX_RXAGG_1_V1, 0x1F)
    }
}

impl<B: Bus> Link for Usb<B> {
    type Error = B::Error;
    const WAY: Way = Way::Usb;

    fn read_byte(&mut self, register: u32) -> Result<u8, B::Error> {
        if air::is_speaker(register) {
            return Ok(self.read_speaker(register)? as u8);
        }
        self.ask(register).map(u8::from_le_bytes)
    }

    fn read_half(&mut self, register: u32) -> Result<u16, B::Error> {
        if air::is_speaker(register) {
            return Ok(self.read_speaker(register)? as u16);
        }
        self.ask(register).map(u16::from_le_bytes)
    }

    fn read(&mut self, register: u32) -> Result<u32, B::Error> {
        if air::is_speaker(register) {
            return self.read_speaker(register);
        }
        self.ask(register).map(u32::from_le_bytes)
    }

    fn write_byte(&mut self, register: u32, value: u8) -> Result<(), B::Error> {
        self.tell(register, [value])
    }

    fn write_half(&mut self, register: u32, value: u16) -> Result<(), B::Error> {
        self.tell(register, value.to_le_bytes())
    }

    fn write(&mut self, register: u32, value: u32) -> Result<(), B::Error> {
        self.tell(register, value.to_le_bytes())
    }

    fn is_super(&self) -> bool {
        self.bus.packet() == 1024
    }

    fn speed_up(&mut self, model: Model) -> Result<bool, B::Error> {
        const WAIT: u32 = B_AX_MATCH_CNT.trailing_zeros();
        const SPEED: u32 = B_AX_USB23_SW_MODE_V1.trailing_zeros();
        const FORCED: u32 = B_AX_FORCE_U3_CK
            | B_AX_USB2_FORCE
            | B_AX_USB3_FORCE
            | B_AX_USB3_USB2_TRANSITION
            | B_AX_USB23_SW_MODE_V1
            | B_AX_MATCH_CNT;
        if model == Model::Rtl8922a {
            return self.speed_up_seven();
        }
        // None of the first ones is known to have USB 3.
        if model == Model::Rtl8851b || self.is_super() {
            return Ok(false);
        }
        let pads = self.read(R_AX_PAD_CTRL2)?;
        // If it has already been told, the port does not go faster.
        if (pads & B_AX_MATCH_CNT) >> WAIT == USB_SWITCH_DELAY {
            return Ok(false);
        }
        let new = USB_SWITCH_DELAY << WAIT | USB_MODE_U3 << SPEED;
        let stays = B_AX_NO_PDN_CHIPOFF_V1 | B_AX_RSM_EN_V1;
        // It may already have gone.
        _ = self.write(R_AX_PAD_CTRL2, pads & !FORCED | new | stays);
        Ok(true)
    }

    fn prepare(&mut self, model: Model, _cut: u8) -> Result<(), B::Error> {
        const MOST_LEFT: u32 = 100;
        self.model = Some(model);
        // What it had to say belongs to before.
        self.arrived.clear();
        for _ in 0..MOST_LEFT {
            if self.bus.receive()?.is_none() {
                break;
            }
        }
        if model == Model::Rtl8922a {
            return Ok(());
        }
        let places = places(model);
        self.change(places.how, 0, B_AX_R_USBIO_MODE)?;
        // Without this and what follows it can stop answering.
        self.change(places.restarts, B_AX_USBRX_RST | B_AX_USBTX_RST, 0)?;
        const MOVES: u32 = B_AX_HCI_RXDMA_EN | B_AX_HCI_TXDMA_EN;
        self.change(places.moves, MOVES, 0)?;
        self.change(places.moves, 0, MOVES)
    }

    fn open(&mut self, model: Model) -> Result<(), B::Error> {
        /// How many packets each endpoint can take in a row.
        const IN_A_ROW: u8 = 1;
        if model == Model::Rtl8922a {
            return self.set_together(model);
        }
        let places = places(model);
        self.change(places.signals, B_AX_SSPHY_LFPS_FILTER, 0)?;
        let size = match self.bus.packet() {
            1024 => USB3_BULKSIZE,
            512 => USB2_BULKSIZE,
            _ => USB11_BULKSIZE,
        };
        self.write_byte(R_AX_RXDMA_SETTING, size as u8)?;
        for endpoint in [5, 6, 7, 9, 10, 11, 12] {
            let old = self.read_byte(places.which)?;
            self.write_byte(places.which, old & !(B_AX_EP_IDX as u8) | endpoint)?;
            self.write_byte(places.bursts + 1, IN_A_ROW)?;
        }
        self.set_together(model)
    }

    fn close(&mut self) -> Result<(), B::Error> {
        self.model = None;
        self.arrived.clear();
        Ok(())
    }

    fn send(&mut self, queue: Queue, before: &[u8], data: &[u8]) -> Result<(), B::Error> {
        /// An order that fills all its packets is not taken well.
        const WHOLE: usize = 512;
        const FILLER: [u8; 4] = [0; 4];
        let Some(model) = self.model else {
            return Err(Failure::SwitchedOff);
        };
        let queue = air::real_queue(model.chip().chip_id, Way::Usb, queue);
        let output = output(queue);
        if output >= self.bus.outputs() {
            return Err(Failure::Nonsense);
        }
        let mut whole = Vec::with_capacity(before.len() + data.len() + FILLER.len());
        whole.extend(before);
        whole.extend(data);
        if queue == Queue::Orders {
            if whole.len().is_multiple_of(WHOLE) {
                whole.extend(FILLER);
                let size = data.len() + FILLER.len();
                air::set_order_size(model.chip().chip_id, &mut whole, size);
            }
        } else {
            air::set_together(&mut whole);
        }
        self.bus.send(output, &whole)?;
        if whole.len().is_multiple_of(self.bus.packet().max(1)) {
            // Otherwise it would not know that it has ended.
            self.bus.send(output, &[])?;
        }
        Ok(())
    }

    /// Several things come together, each one from a place that is a multiple of eight.
    fn receive(&mut self) -> Result<Option<Vec<u8>>, B::Error> {
        // Those of wifi 7, of sixteen.
        const EACH: usize = 8;
        let Some(chip) = self.model.map(|model| model.chip().chip_id) else {
            return Ok(None);
        };
        let each = if chip == RTL8922A { 2 * EACH } else { EACH };
        if self.arrived.is_empty()
            && let Some(all) = self.bus.receive()?
        {
            let mut rest = &all[..];
            while let Some((_, size)) = air::read(chip, rest) {
                self.arrived.push_back(rest[..size].into());
                rest = rest.get(size.next_multiple_of(each)..).unwrap_or(&[]);
            }
        }
        Ok(self.arrived.pop_front())
    }

    fn pause(&mut self, microseconds: u32) -> Result<(), B::Error> {
        // Any request already lasts longer than the short ones.
        const SHORT: u32 = 100;
        if microseconds > SHORT {
            self.sleep(u64::from(microseconds.div_ceil(1000)));
        }
        Ok(())
    }
}

impl<B: Bus> Clock for Usb<B> {
    fn now(&self) -> u64 {
        self.bus.now()
    }

    fn rest(&mut self, waited: u64) {
        self.bus.rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.bus.sleep(milliseconds);
    }
}
