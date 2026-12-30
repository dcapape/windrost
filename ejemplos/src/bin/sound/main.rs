//! Sound, which `cargo xtask test sound` listens to: with `wave`, tones through `waveOut` and
//! `PlaySound`; with `wasapi`, through WASAPI, with `dsound`, through DirectSound, and with
//! `xaudio2`, through XAudio2. With `record`, it records. What it writes does not depend on how long each
//! thing takes. The tones go with silences in between, and `xtask` checks their pitch, their
//! length and that they have no cuts.

mod com;
mod dsound;
mod record;
mod wasapi;
mod wave;
mod xaudio2;

use std::error::Error;
use std::f64::consts::TAU;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// What there is of a tone at each instant, between -1 and 1: it starts and ends at zero.
fn tone(pitch: u32, rate: u32, at: usize) -> f64 {
    0.5 * (TAU * pitch as f64 * at as f64 / rate as f64).sin()
}

fn main() -> Result {
    match std::env::args().nth(1).as_deref() {
        Some("wave") => wave::run(),
        Some("wasapi") => wasapi::run(),
        Some("dsound") => dsound::run(),
        Some("xaudio2") => xaudio2::run(),
        Some("record") => record::run(),
        _ => Err("sound wave | wasapi | dsound | xaudio2 | record".into()),
    }
}
