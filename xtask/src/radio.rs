//! A made-up Bluetooth radio, with devices around, for the machines of the tests: it is on the other
//! side of their second serial port. The one of this computer is not used.

use crate::Result;
use bluetooth::hci::Assembler;
use bluetooth::simulator::{self, Simulator};
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub struct Radio {
    pub port: u16,
    is_over: Arc<AtomicBool>,
    simulator: Arc<Mutex<Simulator>>,
}

impl Radio {
    pub fn start() -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let radio = Self {
            port: listener.local_addr()?.port(),
            is_over: Arc::default(),
            simulator: Arc::default(),
        };
        let (is_over, simulator) = (radio.is_over.clone(), radio.simulator.clone());
        thread::spawn(move || {
            while !is_over.load(Ordering::Relaxed) {
                match listener.accept() {
                    // It ends when the machine is turned off.
                    Ok((machine, _)) => _ = serve(machine, &simulator, &is_over),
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
            self.act_once(action)?;
            // A key is released before the next one is pressed.
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    fn act_once(&self, action: &str) -> Result {
        const AT_ONCE: u64 = 0;
        let mut words = action.split(' ');
        let verb = words.next().unwrap_or_default();
        let numbers: Vec<i64> = words
            .map(str::parse)
            .collect::<std::result::Result<_, _>>()?;
        let mut simulator = self.simulator.lock().map_err(|_| "the radio has failed")?;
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

    /// What the loudspeaker has received.
    pub fn heard(&self) -> Vec<[i16; 2]> {
        self.simulator
            .lock()
            .map_or(Vec::new(), |simulator| simulator.sound.clone())
    }

    pub fn log(&self) -> Vec<String> {
        self.simulator
            .lock()
            .map_or(Vec::new(), |simulator| simulator.log.clone())
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
    }
}

fn serve(
    mut machine: TcpStream,
    simulator: &Mutex<Simulator>,
    is_over: &AtomicBool,
) -> std::io::Result<()> {
    machine.set_nonblocking(false)?;
    machine.set_nodelay(true)?;
    machine.set_read_timeout(Some(Duration::from_millis(5)))?;
    let start = Instant::now();
    let mut assembler = Assembler::default();
    let mut bytes = [0; 4096];
    while !is_over.load(Ordering::Relaxed) {
        match machine.read(&mut bytes) {
            Ok(0) => break,
            Ok(count) => assembler.push(&bytes[..count]),
            Err(error) if [ErrorKind::WouldBlock, ErrorKind::TimedOut].contains(&error.kind()) => {}
            Err(error) => return Err(error),
        }
        let mut out = Vec::new();
        {
            let Ok(mut simulator) = simulator.lock() else {
                break;
            };
            while let Some(packet) = assembler.take() {
                simulator.receive(&packet);
            }
            simulator.tick(start.elapsed().as_millis() as u64);
            while let Some(packet) = simulator.send_next() {
                out.push(packet.kind as u8);
                out.extend(packet.data);
            }
        }
        machine.write_all(&out)?;
    }
    Ok(())
}
