//! Listens to what the test machine's sound card has played: VirtualBox saves it in WAV files.

use crate::{Result, read};
use std::f64::consts::TAU;
use std::fs;
use std::path::Path;

/// What has to be heard: the tones in order, with their hertz, their milliseconds and how loud they
/// are, and how much each thing can be off.
pub struct Wanted {
    tones: &'static [(f64, f64, f64)],
    milliseconds: f64,
    loudness: f64,
    /// Decibels.
    noise: f64,
}

/// What `video.exe` plays. AAC itself leaves this noise in its clip: with FFmpeg, it is -25 dB.
pub const VIDEO: Wanted = Wanted {
    tones: &[(440.0, 3000.0, 0.5)],
    milliseconds: 60.0,
    loudness: 0.05,
    noise: -23.0,
};

/// And `sound.exe`.
pub const TONES: Wanted = Wanted {
    tones: &OWN,
    milliseconds: 3.0,
    loudness: 0.02,
    noise: -40.0,
};

const OWN: [(f64, f64, f64); 7] = [
    // `waveOut` in blocks, in a loop and `PlaySound`.
    (440.0, 500.0, 0.5),
    (630.0, 400.0, 0.5),
    (880.0, 400.0, 0.5),
    // WASAPI with the format of the mix, with another one and with the volume turned down.
    (1000.0, 500.0, 0.5),
    (700.0, 500.0, 0.5),
    (1200.0, 400.0, 0.125),
    // WASAPI with all the processors busy.
    (500.0, 1000.0, 0.5),
];

/// Empties the folder of the sounds.
pub fn prepare(folder: &Path) -> Result {
    if folder.exists() {
        fs::remove_dir_all(folder)?;
    }
    fs::create_dir_all(folder)?;
    Ok(())
}

struct Sound {
    rate: f64,
    /// Left side, and right side.
    sides: [Vec<f64>; 2],
}

fn parse(file: &[u8]) -> Option<Sound> {
    let number = |at: usize| Some(u32::from_le_bytes(*file.get(at..)?.first_chunk()?));
    let short = |at: usize| Some(u16::from_le_bytes(*file.get(at..)?.first_chunk()?));
    if !file.starts_with(b"RIFF") {
        return None;
    }
    let mut at = 12;
    let mut format = None;
    loop {
        let size = number(at + 4)? as usize;
        let start = at + 8;
        match file.get(at..at + 4)? {
            b"fmt " => format = Some((short(start + 2)?, number(start + 4)?, short(start + 14)?)),
            b"data" => {
                let (2, rate, 16) = format? else {
                    return None;
                };
                // VirtualBox leaves the size at zero and writes both sizes, four bytes each,
                // after the sound.
                let end = match size {
                    0 => file.len() - 8,
                    size => start + size,
                };
                let frames = file.get(start..end)?.as_chunks::<4>().0;
                let side = |at: usize| {
                    let samples = frames.iter();
                    samples
                        .map(|frame| {
                            i16::from_le_bytes([frame[at], frame[at + 1]]) as f64 / 32768.0
                        })
                        .collect()
                };
                return Some(Sound {
                    rate: rate as f64,
                    sides: [side(0), side(2)],
                });
            }
            _ => {}
        }
        at = start + size.next_multiple_of(2);
    }
}

/// The pieces with sound, separated by at least 20 ms of silence.
fn pieces(sound: &Sound) -> Vec<(usize, usize)> {
    let silence = (sound.rate * 0.02) as usize;
    let mut pieces: Vec<(usize, usize)> = Vec::new();
    for (at, sample) in sound.sides[0].iter().enumerate() {
        if sample.abs() < 0.001 {
            continue;
        }
        match pieces.last_mut() {
            Some((_, end)) if at - *end < silence => *end = at + 1,
            _ => pieces.push((at, at + 1)),
        }
    }
    pieces
}

/// How loud that pitch is, and what is left over on removing it, in decibels.
fn fit(samples: &[f64], pitch: f64, rate: f64) -> (f64, f64) {
    let turn = TAU * pitch / rate;
    let (mut ss, mut cc, mut sc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (at, sample) in samples.iter().enumerate() {
        let (sin, cos) = (turn * at as f64).sin_cos();
        ss += sin * sin;
        cc += cos * cos;
        sc += sin * cos;
        ys += sample * sin;
        yc += sample * cos;
    }
    let scale = ss * cc - sc * sc;
    let (a, b) = ((ys * cc - yc * sc) / scale, (yc * ss - ys * sc) / scale);
    let rest = samples.iter().enumerate().map(|(at, sample)| {
        let (sin, cos) = (turn * at as f64).sin_cos();
        (sample - a * sin - b * cos).powi(2)
    });
    let rest = rest.sum::<f64>() / samples.len() as f64;
    let loudness = a.hypot(b);
    (
        loudness,
        10.0 * (rest / (loudness * loudness / 2.0)).log10(),
    )
}

/// Checks that the tones are there, whole and clean.
pub fn check(folder: &Path, expected: &Wanted) -> Result {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "wav")
            && let Some(sound) = parse(&read(&path)?)
        {
            let pieces = pieces(&sound);
            println!("  {}: {} tones", path.display(), pieces.len());
            if !pieces.is_empty() {
                found.push((sound, pieces));
            }
        }
    }
    let Some((sound, pieces)) = found.iter().max_by_key(|(_, pieces)| pieces.len()) else {
        return Err("the sound card has played nothing".into());
    };
    let mut failures = 0;
    for (index, &(start, end)) in pieces.iter().enumerate() {
        let length = (end - start) as f64 * 1000.0 / sound.rate;
        let Some(&(pitch, wanted, loud)) = expected.tones.get(index) else {
            println!("  one tone too many, of {length:.0} ms");
            failures += 1;
            continue;
        };
        for side in &sound.sides {
            let (loudness, noise) = fit(&side[start..end], pitch, sound.rate);
            let is_good = (length - wanted).abs() < expected.milliseconds
                && (loudness / loud - 1.0).abs() < expected.loudness
                && noise < expected.noise;
            failures += !is_good as u32;
            println!(
                "  {pitch} Hz: {length:.1} ms, loudness {loudness:.3}, noise {noise:.0} dB{}",
                if is_good { "" } else { "  <- wrong" }
            );
        }
    }
    if failures > 0 || pieces.len() < expected.tones.len() {
        return Err(format!("the sound is not right: {failures} failures").into());
    }
    Ok(())
}
