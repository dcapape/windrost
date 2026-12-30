//! A radio on the second serial port, as in the boards that have one soldered.

use super::exchange;
use crate::scheduler;
use crate::second::Second;
use ::bluetooth::hci::{self, Assembler, happening, order};

pub struct Port {
    port: Second,
    assembler: Assembler,
}

impl Port {
    pub fn new(port: Second) -> Self {
        Self {
            port,
            assembler: Assembler::default(),
        }
    }

    /// Tells it to start afresh: only a radio answers that it has done it.
    pub fn is_radio(&mut self) -> bool {
        const TRIES: u32 = 50;
        self.queue(&hci::command(order::RESET, &[]));
        for _ in 0..TRIES {
            self.port.write();
            scheduler::sleep_ms(10);
            self.read();
            while let Some(packet) = self.assembler.take() {
                let [low, high] = order::RESET.to_le_bytes();
                if matches!(packet.data[..], [happening::COMMAND_COMPLETE, _, _, a, b, ..] if [a, b] == [low, high])
                {
                    return true;
                }
            }
        }
        false
    }

    fn read(&mut self) {
        self.port.read(|byte| self.assembler.push(&[byte]));
    }

    fn queue(&mut self, packet: &hci::Packet) {
        self.port.queue(&[packet.kind as u8]);
        self.port.queue(&packet.data);
    }

    pub fn serve(&mut self) {
        self.read();
        let mut received = alloc::vec::Vec::new();
        received.extend(core::iter::from_fn(|| self.assembler.take()));
        for packet in exchange(&received) {
            self.queue(&packet);
        }
        self.port.write();
    }
}
