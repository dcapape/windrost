//! Los iconos, dibujados punto a punto: planos, como los de Windows 10.

use crate::native;

pub const COMPUTER: i32 = 0;
pub const FOLDER: i32 = 1;
pub const OPEN_FOLDER: i32 = 2;
pub const TEXT: i32 = 3;
pub const NUMBERS: i32 = 4;

const SIDE: usize = 16;

const IMAGES: [[&str; SIDE]; 5] = [
    [
        "................",
        ".gggggggggggggg.",
        ".gbbbbbbbbbbbbg.",
        ".gbllllbbbbbbbg.",
        ".gblllbbbbbbbbg.",
        ".gbllbbbbbbbbbg.",
        ".gblbbbbbbbbbbg.",
        ".gbbbbbbbbbbbbg.",
        ".gbbbbbbbbbbbbg.",
        ".gbbbbbbbbbbbbg.",
        ".gggggggggggggg.",
        "......gggg......",
        "......gggg......",
        "....gggggggg....",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        ".oooooo.........",
        ".ooooooo........",
        ".oooooooooooooo.",
        ".oyyyyyyyyyyyyo.",
        ".yyyyyyyyyyyyyy.",
        ".yyyyyyyyyyyyyy.",
        ".yyyyyyyyyyyyyy.",
        ".yyyyyyyyyyyyyy.",
        ".yyyyyyyyyyyyyy.",
        ".yyyyyyyyyyyyyy.",
        ".yyyyyyyyyyyyyy.",
        ".oooooooooooooo.",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        ".oooooo.........",
        ".ooooooo........",
        ".oooooooooooo...",
        ".oooooooooooo...",
        ".oo.............",
        ".oo.yyyyyyyyyyyy",
        ".oo.yyyyyyyyyyyy",
        ".o.yyyyyyyyyyyy.",
        ".o.yyyyyyyyyyyy.",
        ".o.yyyyyyyyyyyy.",
        "..yyyyyyyyyyyy..",
        "..oooooooooooo..",
        "................",
        "................",
    ],
    [
        "................",
        ".ssssssssssssss.",
        ".swwwwwwwwwwwws.",
        ".swwwwwwrwwwwws.",
        ".swwwwwwrwwwwws.",
        ".swwwwwwrwwwwws.",
        ".swrrrwwrrrrwws.",
        ".swwwwrwrwwwrws.",
        ".swrrrrwrwwwrws.",
        ".srwwwrwrwwwrws.",
        ".srwwrrwrwwwrws.",
        ".swrrwrwrrrrwws.",
        ".swwwwwwwwwwwws.",
        ".ssssssssssssss.",
        "................",
        "................",
    ],
    [
        "................",
        ".ssssssssssssss.",
        ".swwwwwwwwwwwws.",
        ".swnnnwwnwwnwws.",
        ".snwwwnnnwnnwws.",
        ".snwwwnwnwwnwws.",
        ".snwwwnwnwwnwws.",
        ".snwwwnwnwwnwws.",
        ".snwwwnwnwwnwws.",
        ".snwwwnwnwwnwws.",
        ".swnnnwnnnnnnws.",
        ".swwwwwwwwwwwws.",
        ".swwwwwwwwwwwws.",
        ".ssssssssssssss.",
        "................",
        "................",
    ],
];

fn color(letter: u8) -> u32 {
    match letter {
        b'g' => 0xFF5A_6470,
        b'b' => 0xFF00_78D7,
        b'l' => 0xFF4C_A9EE,
        b'y' => 0xFFFF_D975,
        b'o' => 0xFFE3_AE3C,
        b's' => 0xFF9A_A5B1,
        b'w' => 0xFFFF_FFFF,
        b'r' => 0xFFC4_3B1D,
        b'n' => 0xFF00_5A9E,
        _ => 0,
    }
}

pub fn load() -> usize {
    let images = IMAGES.map(|rows| rows.join("").bytes().map(color).collect());
    native::images(SIDE, &images)
}
