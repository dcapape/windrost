//! How much of each channel goes to each one of another voice when the program does not say.

use alloc::vec;
use alloc::vec::Vec;

const FRONT_LEFT: u32 = 0x1;
const FRONT_RIGHT: u32 = 0x2;
const CENTRE: u32 = 0x4;
pub const LOW: u32 = 0x8;
const BACK_LEFT: u32 = 0x10;
const BACK_RIGHT: u32 = 0x20;
const BACK_CENTRE: u32 = 0x100;
const SIDE_LEFT: u32 = 0x200;
const SIDE_RIGHT: u32 = 0x400;

/// Which speakers there usually are with that many channels.
pub fn speakers(channels: usize) -> u32 {
    match channels {
        1 => CENTRE,
        2 => 0x3,
        3 => 0xB,
        4 => 0x33,
        5 => 0x3B,
        6 => 0x3F,
        7 => 0x13F,
        8 => 0x63F,
        _ => 0,
    }
}

/// The matrix, with a row for each channel of the target.
pub fn usual(from: usize, to: usize) -> Vec<f32> {
    const HALF: f32 = core::f32::consts::FRAC_1_SQRT_2;
    let mut matrix = vec![0.0; from * to];
    let (sources, targets) = (speakers(from), speakers(to));
    if from == to || sources == 0 || targets == 0 {
        (0..from.min(to)).for_each(|at| matrix[at * from + at] = 1.0);
        return matrix;
    }
    let find = |all: u32, one: u32| (all & one != 0).then(|| (all & (one - 1)).count_ones());
    let each = |all: u32| {
        (0..32)
            .map(|bit| 1 << bit)
            .filter(move |bit| all & bit != 0)
    };
    /// To the two of a pair, just as loud.
    const fn both([left, right]: [u32; 2], loud: f32) -> [(u32, f32); 2] {
        [(left, loud), (right, loud)]
    }
    const FRONT: [u32; 2] = [FRONT_LEFT, FRONT_RIGHT];
    const BACK: [u32; 2] = [BACK_LEFT, BACK_RIGHT];
    for (source, speaker) in each(sources).enumerate() {
        // From behind, the other one that is behind on the same side, or if not, the one in front.
        let behind = |options: [u32; 2], front| {
            let nearest = options.into_iter().find(|&side| targets & side != 0);
            [nearest.map_or((front, HALF), |side| (side, 1.0)), (0, 0.0)]
        };
        let goes = match speaker {
            // A single one is heard whole on both sides.
            _ if from == 1 => both(FRONT, 1.0),
            // The low notes are already in the others.
            LOW if to == 1 => both([0; 2], 0.0),
            _ if to == 1 => [(CENTRE, 1.0 / from as f32), (0, 0.0)],
            _ if targets & speaker != 0 => [(speaker, 1.0), (0, 0.0)],
            CENTRE => both(FRONT, HALF),
            BACK_LEFT | SIDE_LEFT => behind([BACK_LEFT, SIDE_LEFT], FRONT_LEFT),
            BACK_RIGHT | SIDE_RIGHT => behind([BACK_RIGHT, SIDE_RIGHT], FRONT_RIGHT),
            BACK_CENTRE if targets & BACK_LEFT != 0 => both(BACK, HALF),
            BACK_CENTRE => both(FRONT, 0.5),
            _ => both([0; 2], 0.0),
        };
        for (target, loud) in goes {
            if let Some(target) = find(targets, target) {
                matrix[target as usize * from + source] += loud;
            }
        }
    }
    // What comes together must not be louder than what there was.
    for row in matrix.chunks_exact_mut(from) {
        let total: f32 = row.iter().sum();
        if total > 1.0 {
            row.iter_mut().for_each(|loud| *loud /= total);
        }
    }
    matrix
}
