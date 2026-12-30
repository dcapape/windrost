//! The icons, drawn pixel by pixel.

use crate::native;

pub const SHIELD: i32 = 0;
pub const INBOUND: i32 = 1;
pub const OUTBOUND: i32 = 2;
pub const WATCH: i32 = 3;
pub const CONNECTIONS: i32 = 4;
pub const ALLOWS: i32 = 5;
pub const BLOCKS: i32 = 6;
/// The same two, for the rules that are not in use.
pub const ALLOWS_OFF: i32 = 7;
pub const BLOCKS_OFF: i32 = 8;

const SIDE: usize = 16;

type Image = [&'static str; SIDE];

const TICK: Image = [
    "................",
    ".....ffffff.....",
    "...ffffffffff...",
    "..ffffffffffff..",
    "..fffffffffwff..",
    ".fffffffffwwfff.",
    ".ffffffffwwffff.",
    ".fffwfffwwfffff.",
    ".fffwwfwwffffff.",
    ".ffffwwwfffffff.",
    ".fffffwffffffff.",
    "..ffffffffffff..",
    "..ffffffffffff..",
    "...ffffffffff...",
    ".....ffffff.....",
    "................",
];

const FORBIDDEN: Image = [
    "................",
    ".....ffffff.....",
    "...ffffffffff...",
    "..ffwwwwwwffff..",
    "..fwwwffffwwff..",
    ".ffwwwwffffwfff.",
    ".fwwfwwwfffwwff.",
    ".fwffffwwwffwff.",
    ".fwfffffwwwfwff.",
    ".fwwffffffwwwff.",
    ".ffwfffffffwwff.",
    "..fwwffffwwwff..",
    "..fffwwwwwffff..",
    "...ffffffffff...",
    ".....ffffff.....",
    "................",
];

const IMAGES: [(Image, u32); 9] = [
    (
        [
            "................",
            ".......bb.......",
            ".....bbbbll.....",
            "..bbbbbbllllll..",
            "..bbbbbbllllll..",
            "..bbbbbbllllll..",
            "..bbbbbbllllll..",
            "..bbbbbbllllll..",
            "..llllllbbbbbb..",
            "..llllllbbbbbb..",
            "...lllllbbbbb...",
            "...lllllbbbbb...",
            "....llllbbbb....",
            ".....lllbbb.....",
            ".......lb.......",
            "................",
        ],
        0,
    ),
    (
        [
            "................",
            ".......ggggggg..",
            ".......g.....g..",
            ".......g.....g..",
            "......n......g..",
            "......nn.....g..",
            ".nnnnnnnn....g..",
            ".nnnnnnnnn...g..",
            ".nnnnnnnnn...g..",
            ".nnnnnnnn....g..",
            "......nn.....g..",
            "......n......g..",
            ".......g.....g..",
            ".......g.....g..",
            ".......ggggggg..",
            "................",
        ],
        0,
    ),
    (
        [
            "................",
            ".ggggggg........",
            ".g.....g........",
            ".g.....g........",
            ".g........o.....",
            ".g........oo....",
            ".g...oooooooo...",
            ".g...ooooooooo..",
            ".g...ooooooooo..",
            ".g...oooooooo...",
            ".g........oo....",
            ".g........o.....",
            ".g.....g........",
            ".g.....g........",
            ".ggggggg........",
            "................",
        ],
        0,
    ),
    (
        [
            "................",
            ".gggggggggggggg.",
            ".gwwwwwwwwwwwwg.",
            ".gwwwwwnwwwwwwg.",
            ".gwwwwwnwwwwwwg.",
            ".gwwwwnwnwwwwwg.",
            ".gwwwwnwnwwwwwg.",
            ".gnnnnwwwnwnnng.",
            ".gwwwwwwwnwnwwg.",
            ".gwwwwwwwwnwwwg.",
            ".gwwwwwwwwwwwwg.",
            ".gggggggggggggg.",
            "......gggg......",
            "....gggggggg....",
            "................",
            "................",
        ],
        0,
    ),
    (
        [
            "................",
            ".gggggg.........",
            ".gbbbbg.........",
            ".gbbbbg.........",
            ".gbbbbg.........",
            ".gggggg.........",
            "...gg...........",
            "...gg...........",
            "...ggggggggg....",
            "...........g....",
            ".........gggggg.",
            ".........gbbbbg.",
            ".........gbbbbg.",
            ".........gbbbbg.",
            ".........gggggg.",
            "................",
        ],
        0,
    ),
    (TICK, 0xFF2E_9E4F),
    (FORBIDDEN, 0xFFC4_3B1D),
    (TICK, 0xFFB4_BAC2),
    (FORBIDDEN, 0xFFB4_BAC2),
];

/// `f` is the background of each one.
fn color(letter: u8, background: u32) -> u32 {
    match letter {
        b'f' => background,
        b'g' => 0xFF5A_6470,
        b'b' => 0xFF00_78D7,
        b'l' => 0xFF4C_A9EE,
        b'o' => 0xFFD9_822B,
        b'w' => 0xFFFF_FFFF,
        b'n' => 0xFF00_5A9E,
        _ => 0,
    }
}

pub fn load() -> usize {
    let images = IMAGES.map(|(rows, background)| {
        let letters = rows.join("").into_bytes().into_iter();
        letters.map(|letter| color(letter, background)).collect()
    });
    native::images(SIDE, &images)
}
