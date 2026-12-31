//! Listens to what the test machine's sound card has played: VirtualBox saves it in WAV files.

use crate::{Result, read};
use std::f64::consts::TAU;
use std::fs;
use std::path::Path;

/// Hertz, milliseconds and how loud it is on each side.
pub type Tone = (f64, f64, [f64; 2]);

const HALF: [f64; 2] = [0.5; 2];

/// How much a tone can be off: milliseconds, part of its loudness, and decibels of noise.
pub struct Limits {
    milliseconds: f64,
    loudness: f64,
    noise: f64,
}

pub const EXACT: Limits = Limits {
    milliseconds: 3.0,
    loudness: 0.02,
    noise: -40.0,
};

/// AAC itself leaves this noise in the clip of `video.exe`: with FFmpeg, it is -25 dB.
pub const COMPRESSED: Limits = Limits {
    milliseconds: 60.0,
    loudness: 0.05,
    noise: -23.0,
};

/// What `video.exe` plays.
pub const VIDEO_TONES: &[Tone] = &[(440.0, 3000.0, HALF)];

/// The tones of `sound.exe wave` and `sound.exe wasapi`, in order.
pub const TONES: &[Tone] = &[
    // `waveOut` in blocks, in a loop and `PlaySound`.
    (440.0, 500.0, HALF),
    (630.0, 400.0, HALF),
    (880.0, 400.0, HALF),
    // Only on the left, with mono sound.
    (800.0, 400.0, [0.25; 2]),
    // WASAPI with the format of the mix, with another one and with the volume turned down.
    (1000.0, 500.0, HALF),
    (700.0, 500.0, HALF),
    (1200.0, 400.0, [0.125; 2]),
    // WASAPI with all the processors busy.
    (500.0, 1000.0, HALF),
];

/// Those of `sound.exe dsound` and `sound.exe xaudio2`.
pub const GAME_TONES: &[Tone] = &[
    // Once, filled while it plays and at double its rate.
    (440.0, 500.0, HALF),
    (620.0, 700.0, HALF),
    (1600.0, 300.0, HALF),
    // Six decibels down, and another six on the left.
    (1000.0, 400.0, [0.1256, 0.2506]),
    // At five metres, to the right and in front.
    (1200.0, 400.0, [0.0447, 0.0894]),
    // A duplicate.
    (900.0, 300.0, HALF),
    // XAudio2: in parts that are queued one after the other, and in a loop.
    (440.0, 500.0, HALF),
    (600.0, 500.0, HALF),
    // Half the volume, each side with its own, and at double the pitch.
    (1600.0, 300.0, [0.1, 0.2]),
    // Through a filter, with its effects, and compressed.
    (1000.0, 400.0, [0.3536; 2]),
    (700.0, 405.0, HALF),
    (750.0, 406.0, HALF),
    // Two metres away, to the right and in front, coming closer.
    (1000.0, 360.0, [0.1118, 0.2236]),
    // Version 2.7.
    (500.0, 300.0, HALF),
];

/// One side, the other one, and a chord going up on both. It is the sound that comes with windrost.
pub const SAMPLE_TONES: &[Tone] = &[
    (523.25, 700.0, [0.3, 0.0]),
    (783.99, 700.0, [0.0, 0.3]),
    (523.25, 300.0, [0.3; 2]),
    (659.26, 300.0, [0.3; 2]),
    (783.99, 300.0, [0.3; 2]),
    (1046.5, 900.0, [0.3; 2]),
];

/// A WAV file with `SAMPLE_TONES`.
pub fn sample() -> Vec<u8> {
    const RATE: f64 = 48_000.0;
    /// Between one tone and the next, in seconds.
    const GAP: f64 = 0.08;
    /// So that they do not click.
    const FADE: f64 = 0.008;
    let mut data = Vec::new();
    for &(pitch, milliseconds, loud) in SAMPLE_TONES {
        let length = milliseconds / 1000.0;
        for at in 0..((length + GAP) * RATE) as usize {
            let time = at as f64 / RATE;
            let fade = (time.min(length - time) / FADE).clamp(0.0, 1.0);
            let wave = (TAU * pitch * time).sin() * fade * 32767.0;
            for loud in loud {
                data.extend(((wave * loud).round() as i16).to_le_bytes());
            }
        }
    }
    let (rate, size) = (RATE as u32, data.len() as u32);
    let mut file = Vec::from(*b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    file.extend(rate.to_le_bytes());
    file.extend((rate * 4).to_le_bytes());
    file.extend(b"\x04\0\x10\0data");
    file.extend(size.to_le_bytes());
    file.extend(data);
    file
}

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
    for (at, (left, right)) in sound.sides[0].iter().zip(&sound.sides[1]).enumerate() {
        if left.abs().max(right.abs()) < 0.001 {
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

/// Filters and echoes take a while to settle and to fade away: the start and the end only count for
/// the length.
const EDGE: f64 = 0.015;

/// Checks that the tones are there, whole and clean.
pub fn check(folder: &Path, tones: &[Tone], limits: &Limits) -> Result {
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
        let Some(&(pitch, wanted, loud)) = tones.get(index) else {
            println!("  one tone too many, of {length:.0} ms");
            failures += 1;
            continue;
        };
        let edge = ((sound.rate * EDGE) as usize).min((end - start) / 4);
        for (side, loud) in sound.sides.iter().zip(loud) {
            let side = &side[start + edge..end - edge];
            if loud == 0.0 {
                let loudest = side
                    .iter()
                    .fold(0.0, |most: f64, sample| most.max(sample.abs()));
                failures += (loudest >= 0.001) as u32;
                println!("  {pitch} Hz: only on the other side, and here {loudest:.3}");
                continue;
            }
            let (loudness, noise) = fit(side, pitch, sound.rate);
            let is_good = (length - wanted).abs() < limits.milliseconds
                && (loudness / loud - 1.0).abs() < limits.loudness
                && noise < limits.noise;
            failures += !is_good as u32;
            println!(
                "  {pitch} Hz: {length:.1} ms, loudness {loudness:.3}, noise {noise:.0} dB{}",
                if is_good { "" } else { "  <- wrong" }
            );
        }
    }
    if failures > 0 || pieces.len() < tones.len() {
        return Err(format!("the sound is not right: {failures} failures").into());
    }
    Ok(())
}

/// Whether what the loudspeaker of the made-up radio received is a tone. It may have holes: the
/// serial port of the machines does not have room for all of it.
pub fn check_pitch(sound: &[[i16; 2]], pitch: f64) -> Result {
    const RATE: f64 = 48_000.0;
    const WINDOW: usize = 1024;
    // How much of each piece is that tone.
    let mut parts: Vec<f64> = sound
        .chunks_exact(WINDOW)
        .filter_map(|piece| {
            let (mut sine, mut cosine, mut total) = (0.0, 0.0, 0.0);
            for (at, frame) in piece.iter().enumerate() {
                let (value, turn) = (f64::from(frame[0]), at as f64 * pitch / RATE * TAU);
                sine += value * turn.sin();
                cosine += value * turn.cos();
                total += value * value;
            }
            let is_loud = total / WINDOW as f64 > 1000.0 * 1000.0;
            is_loud.then(|| 2.0 * (sine * sine + cosine * cosine) / WINDOW as f64 / total)
        })
        .collect();
    parts.sort_by(f64::total_cmp);
    let seconds = (parts.len() * WINDOW) as f64 / RATE;
    match parts.get(parts.len() / 2) {
        Some(&part) if part > 0.95 && seconds > 0.3 => Ok(()),
        part => Err(format!(
            "the loudspeaker hears {seconds:.1} s, and {part:.2?} of it is {pitch} Hz"
        )
        .into()),
    }
}
