//! `touchscreen.exe`: the driver of the touch screens. It is outside the kernel, which only gives it the
//! reports of the device, as to any program: if it fails, the screen stops being a touch one until
//! `services.exe` opens it again, and nothing else happens.
//!
//! It is a service, with the name that the one of Windows has. It looks for the screens that say what
//! they are as HID asks, and attends each one in threads of its own. What the reports say is in
//! `touch/src/screen.rs`. Each finger is for the program where it falls (`contact.rs`) and, if it does
//! not want it, for the mouse: what they mean then is in `touch/src/gestures.rs`.

#![windows_subsystem = "windows"]

mod contact;
mod device;
mod pointer;
#[path = "../../lanman/src/service.rs"]
mod service;

use device::Device;
use ordenes::manager::Answer;
use std::collections::HashSet;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};
use touch::Finger;
use touch::gestures::Gestures;

/// How often it looks for new ones.
const PAUSE: Duration = Duration::from_secs(2);

/// Gives what the fingers do until the screen goes.
fn read(mut device: Device, give: &Sender<Vec<Finger>>) {
    while let Some(report) = device.next() {
        if let Some(fingers) = device.screen.read(&report)
            && give.send(fingers).is_err()
        {
            return;
        }
    }
}

#[derive(PartialEq)]
enum Owner {
    Nobody,
    Program,
    Mouse,
}

/// Does what the fingers of a screen ask for.
fn follow(take: &Receiver<Vec<Finger>>) {
    let start = Instant::now();
    let now = || start.elapsed().as_millis() as u64;
    let mut gestures = Gestures::new();
    let mut glass = pointer::Glass::default();
    let screen = contact::screen();
    // Who has the fingers, from the first one until there are none.
    let mut owner = Owner::Nobody;
    loop {
        let next = match gestures.due() {
            Some(due) => take.recv_timeout(Duration::from_millis(due.saturating_sub(now()))),
            None => take.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let actions = match next {
            Ok(fingers) => {
                if owner == Owner::Nobody && !fingers.is_empty() {
                    glass = pointer::Glass::now();
                }
                let fingers: Vec<Finger> = fingers.iter().map(|one| glass.place(*one)).collect();
                if let (Owner::Nobody, Some(first)) = (&owner, fingers.first()) {
                    owner = match contact::begin(screen, first) {
                        true => Owner::Program,
                        false => Owner::Mouse,
                    };
                    if owner == Owner::Mouse {
                        gestures.set_style(pointer::style_at(first));
                    }
                }
                let actions = match owner {
                    Owner::Program => {
                        contact::follow(screen, &fingers);
                        Vec::new()
                    }
                    _ => gestures.touch(&fingers, now()),
                };
                if fingers.is_empty() {
                    owner = Owner::Nobody;
                }
                actions
            }
            Err(RecvTimeoutError::Timeout) => gestures.tick(now()),
            Err(RecvTimeoutError::Disconnected) => break,
        };
        glass.perform(&actions);
    }
    // It may have been unplugged with a finger on it.
    glass.perform(&gestures.touch(&[], now()));
    contact::follow(screen, &[]);
}

fn attend(device: Device) {
    let (give, take) = channel();
    thread::spawn(move || read(device, &give));
    follow(&take);
}

/// Looks for them all the time: nobody tells when one is plugged in.
fn watch() {
    let mut known: HashSet<String> = HashSet::new();
    loop {
        let here: HashSet<String> = device::all().into_iter().collect();
        for path in here.difference(&known) {
            if let Some(device) = Device::open(path) {
                thread::spawn(move || attend(device));
            }
        }
        known = here;
        thread::sleep(PAUSE);
    }
}

fn start() -> Answer {
    thread::spawn(watch);
    Ok(())
}

fn let_go() {
    contact::let_go();
    pointer::let_go();
}

fn main() -> ExitCode {
    match service::run("TabletInputService", start, let_go) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
