//! What is on the other side of the second serial port of the machines of the tests: a made-up
//! Bluetooth radio, with devices around, or a made-up wifi card (in `air`). Those of this computer are
//! not used.

use crate::Result;
use bluetooth::hci::Assembler;
use bluetooth::simulator::{self, Simulator};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Something made up that is on the port.
pub trait Side: Send {
    /// What the machine has sent, which may be nothing, and what it is answered.
    fn serve(&mut self, bytes: &[u8], now: u64) -> Vec<u8>;
    /// Another machine has been plugged in.
    fn restart(&mut self);
    /// Something happens in it: a verb and what goes with it.
    fn act(&mut self, action: &str) -> Result;
    fn log(&self) -> Vec<String>;
    /// What a loudspeaker has received.
    fn heard(&self) -> Vec<[i16; 2]> {
        Vec::new()
    }
}

pub struct Radio {
    pub port: u16,
    is_over: Arc<AtomicBool>,
    side: Arc<Mutex<dyn Side>>,
}

impl Radio {
    pub fn bluetooth() -> Result<Self> {
        Self::start(Bluetooth::default())
    }

    pub fn start(side: impl Side + 'static) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let radio = Self {
            port: listener.local_addr()?.port(),
            is_over: Arc::default(),
            side: Arc::new(Mutex::new(side)),
        };
        let (is_over, side) = (radio.is_over.clone(), radio.side.clone());
        thread::spawn(move || {
            while !is_over.load(Ordering::Relaxed) {
                match listener.accept() {
                    // It ends when the machine is turned off.
                    Ok((machine, _)) => _ = serve(machine, &*side, &is_over),
                    Err(_) => thread::sleep(Duration::from_millis(50)),
                }
            }
        });
        Ok(radio)
    }

    /// Something happens to one of the devices: `press 4` in the keyboard, `move 5 -3`, `call`…
    /// Several, one after the other, separated by `;`.
    pub fn act(&self, actions: &str) -> Result {
        for action in actions.split(';') {
            let mut side = self.side.lock().map_err(|_| "the radio has failed")?;
            side.act(action)?;
            drop(side);
            // A key is released before the next one is pressed.
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    pub fn heard(&self) -> Vec<[i16; 2]> {
        self.side.lock().map_or(Vec::new(), |side| side.heard())
    }

    pub fn log(&self) -> Vec<String> {
        self.side.lock().map_or(Vec::new(), |side| side.log())
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
    }
}

fn serve(
    mut machine: TcpStream,
    side: &Mutex<dyn Side>,
    is_over: &AtomicBool,
) -> std::io::Result<()> {
    machine.set_nonblocking(false)?;
    machine.set_nodelay(true)?;
    machine.set_read_timeout(Some(Duration::from_millis(5)))?;
    let start = Instant::now();
    if let Ok(mut side) = side.lock() {
        side.restart();
    }
    let mut bytes = [0; 4096];
    while !is_over.load(Ordering::Relaxed) {
        let count = match machine.read(&mut bytes) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if [ErrorKind::WouldBlock, ErrorKind::TimedOut].contains(&error.kind()) => 0,
            Err(error) => return Err(error),
        };
        let out = {
            let Ok(mut side) = side.lock() else {
                break;
            };
            side.serve(&bytes[..count], start.elapsed().as_millis() as u64)
        };
        machine.write_all(&out)?;
    }
    Ok(())
}

#[derive(Default)]
struct Bluetooth {
    simulator: Simulator,
    assembler: Assembler,
}

impl Side for Bluetooth {
    fn restart(&mut self) {
        self.assembler = Assembler::default();
    }

    fn serve(&mut self, bytes: &[u8], now: u64) -> Vec<u8> {
        self.assembler.push(bytes);
        while let Some(packet) = self.assembler.take() {
            self.simulator.receive(&packet);
        }
        self.simulator.tick(now);
        let mut out = Vec::new();
        while let Some(packet) = self.simulator.send_next() {
            out.push(packet.kind as u8);
            out.extend(packet.data);
        }
        out
    }

    fn heard(&self) -> Vec<[i16; 2]> {
        self.simulator.sound.clone()
    }

    fn log(&self) -> Vec<String> {
        self.simulator.log.clone()
    }

    fn act(&mut self, action: &str) -> Result {
        const AT_ONCE: u64 = 0;
        let mut words = action.split(' ');
        let verb = words.next().unwrap_or_default();
        let numbers: Vec<i64> = words
            .map(str::parse)
            .collect::<std::result::Result<_, _>>()?;
        let simulator = &mut self.simulator;
        match (verb, &numbers[..]) {
            // In the numbers of the keyboards: with which others, and which one.
            ("press", &[modifiers, key]) => {
                simulator.press(simulator::KEYBOARD, modifiers as u8, key as u8, AT_ONCE);
            }
            ("move", &[buttons, x, y, wheel]) => {
                let report = [buttons, x, y, wheel].map(|value| value as u8);
                simulator.move_mouse(simulator::LOW_MOUSE, report, AT_ONCE);
            }
            ("pin", &[pin]) => simulator.pin = pin.to_string(),
            ("call", []) => simulator.call(simulator::PHONE),
            ("leave", []) => simulator.turn_off(simulator::KEYBOARD),
            ("return", []) => {
                simulator.device(simulator::KEYBOARD).is_on = true;
                simulator.call(simulator::KEYBOARD);
            }
            _ => return Err(format!("the radio does not know how to do «{action}»").into()),
        }
        Ok(())
    }
}
