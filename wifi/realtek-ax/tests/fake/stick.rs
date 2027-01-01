//! The made-up chip in a port of USB: its registers through the control endpoint, and one endpoint for
//! each queue.

use super::names::*;
use super::{Fake, OWN, Reach, Sent, Shared, whole_fuse, word};
use std::cell::RefCell;
use std::rc::Rc;
use wifi_card::Clock;
use wifi_realtek_ax::Model;
use wifi_realtek_ax::usb::{Bus, OUTPUTS, Usb};

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Stall;

pub struct Port {
    /// How much fits in each packet, which is how fast it goes.
    pub packet: usize,
    pub outputs: usize,
    /// How many requests are not going to be answered.
    pub stalls: u32,
    /// It could go faster, if the chip were told.
    pub can_go_faster: bool,
    pub is_gone: bool,
    /// The last thing filled its last packet, so it does not know yet that it has ended.
    is_open: Option<usize>,
}

pub struct Stick {
    fake: Shared,
    port: Rc<RefCell<Port>>,
}

/// Where the newer one has the registers of its port.
const NEWER: u32 = 0x4000;

impl Stick {
    pub fn new(fake: Shared) -> (Self, Rc<RefCell<Port>>) {
        move_address(&mut fake.borrow_mut());
        let port = Rc::new(RefCell::new(Port {
            packet: 512,
            outputs: *OUTPUTS.end(),
            stalls: 0,
            can_go_faster: false,
            is_gone: false,
            is_open: None,
        }));
        let stick = Self {
            fake,
            port: port.clone(),
        };
        (stick, port)
    }

    fn count(&self) -> Result<(), Stall> {
        let mut fake = self.fake.borrow_mut();
        fake.left = fake.left.saturating_sub(1);
        match self.port.borrow().is_gone || fake.left == 0 {
            true => Err(Stall),
            false => Ok(()),
        }
    }
}

/// Which queue each output is for, in each model.
fn queue(model: Model, output: usize) -> u32 {
    let has_few = matches!(model, Model::Rtl8852a | Model::Rtl8852c | Model::Rtl8922a);
    match (has_few, output) {
        (_, 0) => 8,
        (_, 2) => 12,
        (_, 3) => 0,
        (_, 5) => 2,
        (false, 4) => 1,
        (false, 6) => 3,
        _ => panic!("nothing goes through {output}"),
    }
}

/// By USB its address is written in another place, and what is in the usual one is not it.
fn move_address(fake: &mut Fake) {
    let place = match fake.model {
        Model::Rtl8852a => 0x438,
        _ => 0x488,
    };
    if fake.is_seven() {
        return;
    }
    let mut map = whole_fuse();
    map[0x400..0x406].fill(0x44);
    map[place..place + 6].copy_from_slice(&OWN);
    fake.write_fuse(&map);
}

/// What has to have been done for things to go and come.
fn check(fake: &Fake) {
    let newer = if fake.is_newer() { NEWER } else { 0 };
    let moves = match fake.is_newer() {
        true => R_AX_HCI_FUNC_EN_V1,
        false => R_AX_HCI_FUNC_EN,
    };
    let all = B_AX_HCI_TXDMA_EN | B_AX_HCI_RXDMA_EN;
    assert_eq!(fake.register(moves) & all, all);
    if fake.is_seven() {
        return;
    }
    assert_ne!(fake.register(0x1078 + newer) & 1 << 4, 0);
    assert_eq!(fake.register(0x1174 + newer) & 0b11 << 8, 0);
}

impl Bus for Stick {
    type Error = Stall;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize, Stall> {
        self.count()?;
        if self.port.borrow().stalls > 0 {
            self.port.borrow_mut().stalls -= 1;
            return Err(Stall);
        }
        let mut fake = self.fake.borrow_mut();
        let [kind, order, low, high, page, c, size, d] = request;
        assert_eq!((order, c, d), (5, 0, 0));
        assert_eq!(usize::from(size), data.len());
        assert!([1, 2, 4].contains(&size));
        let register = u32::from_le_bytes([low, high, page, 0]);
        match kind {
            0xC0 => {
                let value = fake.read(register, data.len()).to_le_bytes();
                data.copy_from_slice(&value[..data.len()]);
            }
            0x40 => {
                let mut value = [0; 4];
                value[..data.len()].copy_from_slice(data);
                let value = u32::from_le_bytes(value);
                fake.write(register, value, data.len());
                let newer = if fake.is_newer() { NEWER } else { 0 };
                if register & !3 == 0x1068 + newer {
                    // For the endpoint that has been said before.
                    let which = fake.register(0x1060 + newer) & 0xF;
                    fake.bursts.insert(which, value);
                }
                let mut port = self.port.borrow_mut();
                if register == 0xC4 && port.can_go_faster && fake.is_seven() {
                    assert_eq!(value >> 8 & 0xFF, 0xF);
                    assert_eq!(value & 0xF3E3_0000, 0x9003_0000);
                    port.is_gone = true;
                } else if register == 0xC4 && port.can_go_faster && value >> 18 & 0b11 == 2 {
                    assert_eq!(value >> 8 & 0xFF, 0xF);
                    assert_eq!(value >> 16 & 0b11, 0b11);
                    assert_eq!(value >> 20 & 0xF, 0);
                    port.is_gone = true;
                }
            }
            _ => panic!("{request:x?}"),
        }
        Ok(data.len())
    }

    fn outputs(&self) -> usize {
        self.port.borrow().outputs
    }

    fn packet(&self) -> usize {
        self.port.borrow().packet
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result<(), Stall> {
        self.count()?;
        let mut fake = self.fake.borrow_mut();
        let mut port = self.port.borrow_mut();
        assert!(output < port.outputs);
        if data.is_empty() {
            assert_eq!(port.is_open.take(), Some(output), "nothing had to end");
            return Ok(());
        }
        assert_eq!(
            port.is_open, None,
            "it does not know where the last one ended"
        );
        if data.len().is_multiple_of(port.packet) {
            port.is_open = Some(output);
        }
        check(&fake);
        let queue = queue(fake.model, output);
        if queue == 12 {
            assert!(!data.len().is_multiple_of(512));
            let (before, order) = data.split_at(fake.before_order());
            let (mut before, mut order) = (before.to_vec(), order);
            let place = if fake.is_newer() { 0 } else { 8 };
            let said = word(&before, place);
            assert_eq!(said as usize & 0x3FFF, order.len());
            if (data.len() - 4).is_multiple_of(512) {
                let end = order.len() - 4;
                assert_eq!(order[end..], [0; 4]);
                order = &order[..end];
                before[place..place + 4].copy_from_slice(&(said - 4).to_le_bytes());
            }
            fake.take_order(&before, order);
            return Ok(());
        }
        let size = fake.before_frame();
        let (before, frame) = data.split_at(size);
        let mut words: Vec<u32> = (0..size / 4).map(|at| word(before, at * 4)).collect();
        assert_eq!(words[0] >> 16 & 0xF, queue);
        assert_eq!(words[2] as usize & 0x3FFF, frame.len());
        // The frame comes after it, and it is not in other pages.
        assert_ne!(words[0] & 1 << 10, 0);
        assert_eq!(words[1], 0);
        words[0] &= !(1 << 10);
        let frame = frame.to_vec();
        assert!(fake.speakers().0, "the antennas are not its own");
        fake.sent.push(Sent {
            ring: queue as usize,
            words,
            frame,
        });
        Ok(())
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>, Stall> {
        self.count()?;
        let mut fake = self.fake.borrow_mut();
        // Several of them may come together.
        let mut whole = Vec::new();
        for _ in 0..3 {
            let Some(next) = fake.out.pop_front() else {
                break;
            };
            let each = if fake.is_seven() { 16 } else { 8 };
            whole.resize(whole.len().next_multiple_of(each), 0);
            whole.extend(next);
        }
        if whole.is_empty() {
            return Ok(None);
        }
        check(&fake);
        Ok(Some(whole))
    }
}

impl Clock for Stick {
    fn now(&self) -> u64 {
        self.fake.borrow().now
    }

    fn rest(&mut self, _waited: u64) {
        self.fake.borrow_mut().now += 1;
    }

    fn sleep(&mut self, milliseconds: u64) {
        self.fake.borrow_mut().now += milliseconds;
    }
}

impl Reach for Usb<Stick> {
    fn to(fake: Shared) -> Self {
        Usb::new(Stick::new(fake).0)
    }
}

pub fn port(model: Model) -> (Stick, Rc<RefCell<Port>>, Shared) {
    let fake = Rc::new(RefCell::new(Fake::new(model)));
    let (stick, port) = Stick::new(fake.clone());
    (stick, port, fake)
}

/// It was something else before, and it has been left on.
pub fn leave_on(fake: &mut Fake) {
    fake.has_power = true;
    fake.set(R_AX_GPIO_MUXCFG, B_AX_BOOT_MODE);
    fake.put(R_AX_IC_PWR_STATE, B_AX_WLMAC_PWR_STE_MASK, 1);
}
