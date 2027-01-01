//! A made-up file, with the form of the real ones: two programs, and after them the lists that the
//! chip needs.

use wifi_realtek_ax::Model;

/// The registers that the lists write, and what is left in them for the board and the version that the
/// made-up chip has.
pub const SIGNAL: (u32, u32) = (0x5F0, 0x1234_5678);
pub fn radios(model: Model) -> [(u32, u32); 2] {
    // One of the models does not have those that go apart.
    let more = if model == Model::Rtl8852a {
        0
    } else {
        0x1_0000
    };
    [(more | 0x71, 0x5_4321), (more | 0x72, 0x1_2345)]
}

/// The greatest piece of its program that goes at once.
pub fn piece(model: Model) -> usize {
    match model {
        Model::Rtl8922a => super::seven::PIECE,
        _ => 2020,
    }
}

const SECURITY: usize = 960;
const SIGNATURE: usize = 512;

/// Which signature the chip asks for, of the two that there are.
pub const SIGNATURES: [u8; 2] = [0x51, 0x52];

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|word| word.to_le_bytes()).collect()
}

fn aligned(all: &mut Vec<u8>) {
    all.resize(all.len().next_multiple_of(16), 0);
}

/// A program of two sections, the second one with the signatures after it.
pub fn program(mark: u8) -> Vec<u8> {
    const COUNT: u32 = 2;
    const CODE: usize = 5000;
    let mut all = words(&[0, 0, 0, 0, 0, 0, COUNT << 8, 3 << 18]);
    all.extend(words(&[0xB800_0000, CODE as u32 | 1 << 28, 0, 0]));
    all.extend(words(&[0xB810_0000, SECURITY as u32 | 9 << 24, 2, 0]));
    all.extend((0..CODE + 8).map(|at| at as u8 ^ mark));
    all.extend([mark; SECURITY]);
    for signature in SIGNATURES {
        all.extend([signature; SIGNATURE]);
    }
    all
}

/// The same as those of wifi 7 have it, with its version.
fn program_seven(mark: u8) -> Vec<u8> {
    let old = program(mark);
    let mut all = words(&[
        0,
        u32::from_le_bytes([0, 35, 80, 3]),
        0,
        1 << 24,
        0,
        0,
        2 << 8,
        super::seven::PIECE as u32,
        0,
        0,
        0,
        0,
    ]);
    all.extend(&old[32..]);
    all
}

/// What the chip has to receive of it.
pub fn sections(mark: u8, signature: Option<u8>) -> Vec<Vec<u8>> {
    let all = program(mark);
    let code = all[64..64 + 5008].to_vec();
    let mut security = vec![mark; SECURITY];
    if let Some(signature) = signature {
        security[SECURITY - SIGNATURE..].fill(signature);
    }
    vec![code, security]
}

fn element(all: &mut Vec<u8>, kind: u32, about: [u8; 8], body: &[u8]) {
    aligned(all);
    all.extend(words(&[kind, body.len() as u32, 0, 0, 0, 0]));
    all.extend(about);
    all.extend(body);
}

/// A list that only leaves `value` in the board 1 with the second version, or in any other one.
fn list(at: u32, value: u32) -> Vec<u8> {
    const IF: u32 = 8 << 28;
    const OTHERWISE: u32 = 0xA << 28;
    const CHECK: u32 = 4 << 28;
    const END: u32 = 0xB << 28;
    const OWN: u32 = 1 << 16 | 1;
    words(&[
        0xF << 28 | OWN,
        1,
        0xF << 28 | 0xFF_00FF,
        2,
        0xFB,
        0,
        IF | OWN,
        0,
        CHECK,
        0,
        at,
        value,
        OTHERWISE,
        0,
        at,
        0x111,
        END,
        0,
    ])
}

fn table<const N: usize>(all: &mut Vec<u8>, kind: u32, rows: &[[u8; N]]) {
    let mut about = [0, 0, 0, N as u8, 0, 0, 0, 0];
    about[4..].copy_from_slice(&(rows.len() as u32).to_le_bytes());
    element(all, kind, about, &rows.concat());
}

/// What is allowed everywhere in the channel with that place in the lists, in quarters of decibel; and
/// in a country, more.
pub const LIMIT: u8 = 60;
const MORE: u8 = 80;

pub fn whole(model: Model) -> Vec<u8> {
    const NONE: [u8; 8] = [0; 8];
    let mut all = vec![0xFF, 3];
    all.resize(16 + 3 * 16, 0);
    // The one of the first version, the one of the second one, and the kind that is preferred.
    for (number, (cut, kind)) in [(0, 1), (1, 1), (1, 5)].into_iter().enumerate() {
        aligned(&mut all);
        let at = all.len() as u32;
        let code = match model {
            Model::Rtl8922a => program_seven(number as u8),
            _ => program(number as u8),
        };
        let place = 16 + number * 16;
        all[place..place + 2].copy_from_slice(&[cut, kind]);
        all[place + 4..place + 12].copy_from_slice(&words(&[at, code.len() as u32]));
        all.extend(code);
    }
    if model == Model::Rtl8922a {
        // The newest version goes first.
        element(&mut all, 0, [2, 0, 0, 0, 0, 0, 0, 0], &program_seven(8));
        element(&mut all, 0, [1, 0, 0, 0, 0, 0, 0, 0], &program_seven(7));
    }
    element(&mut all, 2, NONE, &list(SIGNAL.0, SIGNAL.1));
    let gains = (0..5u32).flat_map(|band| {
        (0..2u32).flat_map(move |radio| {
            let place = band << 16 | radio << 8;
            let own = [
                (place, 0x0E_FA_E6_D2u32),
                (place | 1, 0x00_36_2E_20),
                (place | 2, 0x00_00_1C_0E),
                (place | 1 << 24, 0),
            ];
            own.into_iter().flat_map(|(at, value)| [at, value])
        })
    });
    // One of the models takes them from the chip, and in another one they go in another order.
    if model == Model::Rtl8922a {
        let gains = (0..4u32).flat_map(|band| {
            (0..4u32).flat_map(move |way| {
                let place = band << 16 | (way & 1 | (way & 2) << 3) << 8;
                let own = [
                    (place, 0x0E_FA_E6_D2u32),
                    (place | 1, 0x00_36_2E_20),
                    (place | 2, 0x00_00_1C_0E),
                    (place | 1 << 24, 0),
                ];
                own.into_iter().flat_map(|(at, value)| [at, value])
            })
        });
        element(&mut all, 3, NONE, &words(&gains.collect::<Vec<_>>()));
    } else if model != Model::Rtl8852a {
        element(&mut all, 3, NONE, &words(&gains.collect::<Vec<_>>()));
    }
    element(
        &mut all,
        4,
        NONE,
        &list(radios(model)[0].0, radios(model)[0].1),
    );
    element(
        &mut all,
        5,
        NONE,
        &list(radios(model)[1].0, radios(model)[1].1),
    );
    element(&mut all, 8, NONE, &list(0x8010, 7));

    let mut speeds = Vec::new();
    for band in 0..2 {
        for (antennas, kind, first) in [
            (0, 0, 0),
            (0, 1, 0),
            (0, 1, 4),
            (0, 2, 0),
            (0, 2, 4),
            (0, 2, 8),
            (1, 2, 0),
            (1, 2, 4),
            (1, 2, 8),
        ] {
            speeds.push([band, antennas, kind, first, 4, 72, 72, 72, 68]);
        }
    }
    if model == Model::Rtl8922a {
        table(&mut all, 0x09, &speeds_seven());
    } else {
        table(&mut all, 0x09, &speeds);
    }
    let limits = |widths: u8, channels: u8| {
        let mut rows = Vec::new();
        for width in 0..widths {
            for antennas in 0..2 {
                for kind in 0..3 {
                    for aimed in 0..2 {
                        for channel in 0..channels {
                            for (country, power) in [(0, LIMIT), (1, MORE)] {
                                rows.push([width, antennas, kind, aimed, country, channel, power]);
                            }
                        }
                    }
                }
            }
        }
        rows
    };
    table(&mut all, 0x0A, &limits(2, 14));
    table(&mut all, 0x0B, &limits(4, 53));
    let parts = |channels: u8| {
        let mut rows = Vec::new();
        for size in 0..if model == Model::Rtl8922a { 5 } else { 3 } {
            for antennas in 0..2 {
                for channel in 0..channels {
                    rows.push([size, antennas, 0, channel, LIMIT / 2]);
                }
            }
        }
        rows
    };
    table(&mut all, 0x0D, &parts(14));
    table(&mut all, 0x0E, &parts(53));
    if model == Model::Rtl8922a {
        // Also four parts of 6 GHz, in four lists.
        let about = [0xFF, 0xFF, 0, 0, 0, 0, 0, 0];
        let rows: Vec<u8> = (0..36).flat_map(|_| 0..30).collect();
        element(&mut all, 18, about, &rows);
        return all;
    }
    // Three parts of 5 GHz in four lists, and eight lists of 2.4 GHz.
    let about = [0xF0, 0xFF, 0, 0, 0, 0, 0, 0];
    let rows: Vec<u8> = (0..20).flat_map(|_| 0..30).collect();
    element(&mut all, 18, about, &rows);
    all
}

/// The powers of each speed of those of wifi 7, which has them by width, and shared out or not.
fn speeds_seven() -> Vec<[u8; 11]> {
    let mut rows = Vec::new();
    for band in 0..2 {
        for width in 0..5 {
            if width < 2 {
                rows.push([band, 0, 0, 0, 4, 72, 72, 72, 72, width, 0]);
            }
            rows.extend([0, 4].map(|first| [band, 0, 1, first, 4, 72, 72, 72, 72, width, 0]));
            for shared in 0..2 {
                for antennas in 0..2 {
                    for first in [0, 4, 8, 12] {
                        rows.push([band, antennas, 2, first, 4, 72, 72, 72, 72, width, shared]);
                    }
                    rows.push([band, antennas, 3, 0, 4, 72, 72, 72, 72, width, shared]);
                }
            }
        }
    }
    rows
}
