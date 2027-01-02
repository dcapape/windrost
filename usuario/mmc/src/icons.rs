//! The icons, drawn pixel by pixel.

use crate::native;

pub const CONSOLE: i32 = 0;
pub const SERVICE: i32 = 1;
/// The same one, for those that are not running.
pub const STOPPED: i32 = 2;
/// Those of the toolbar, first as they are and then those that cannot be pressed.
pub const START: i32 = 3;
pub const STOP: i32 = 4;
pub const PAUSE: i32 = 5;
pub const RESTART: i32 = 6;
pub const REFRESH: i32 = 7;
pub const EXPORT: i32 = 8;
pub const PROPERTIES: i32 = 9;
/// Added to one of those of the toolbar.
pub const OFF: i32 = 7;

/// Those of the scheduled tasks, after the ones of the toolbar.
pub const TASK: i32 = 17;
/// One that is disabled.
pub const OLD_TASK: i32 = 18;
pub const FOLDER: i32 = 19;

/// Those of the event log.
pub const LOG: i32 = 20;
pub const ERROR: i32 = 21;
pub const WARNING: i32 = 22;
pub const INFORMATION: i32 = 23;
/// What has been let, and what has not.
pub const KEY: i32 = 24;
pub const LOCK: i32 = 25;
/// An account, one that is disabled, and a group.
pub const USER: i32 = 26;
pub const DISABLED_USER: i32 = 27;
pub const GROUP: i32 = 28;

const SIDE: usize = 16;

type Image = [&'static str; SIDE];

const GEAR: Image = [
    "................",
    ".......gg.......",
    "..gg..gggg..gg..",
    "..gggggllggggg..",
    "...ggllllllgg...",
    "..ggllllllllgg..",
    "..glllggggllg...",
    ".ggllgg..ggllgg.",
    ".ggllgg..ggllgg.",
    "..glllggggllg...",
    "..ggllllllllgg..",
    "...ggllllllgg...",
    "..gggggllggggg..",
    "..gg..gggg..gg..",
    ".......gg.......",
    "................",
];

const TOOLS: [Image; 7] = [
    [
        "................",
        "...v............",
        "...vvv..........",
        "...vvvvv........",
        "...vvvvvvv......",
        "...vvvvvvvvv....",
        "...vvvvvvvvvvv..",
        "...vvvvvvvvvvvv.",
        "...vvvvvvvvvvvv.",
        "...vvvvvvvvvvv..",
        "...vvvvvvvvv....",
        "...vvvvvvv......",
        "...vvvvv........",
        "...vvv..........",
        "...v............",
        "................",
    ],
    [
        "................",
        "................",
        "................",
        "...nnnnnnnnnn...",
        "...nnnnnnnnnn...",
        "...nnnnnnnnnn...",
        "...nnnnnnnnnn...",
        "...nnnnnnnnnn...",
        "...nnnnnnnnnn...",
        "...nnnnnnnnnn...",
        "...nnnnnnnnnn...",
        "...nnnnnnnnnn...",
        "...nnnnnnnnnn...",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "...nnn....nnn...",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        "..nnn.v.........",
        "..nnn.vv........",
        "..nnn.vvvv......",
        "..nnn.vvvvv.....",
        "..nnn.vvvvvvv...",
        "..nnn.vvvvvvvv..",
        "..nnn.vvvvvvvv..",
        "..nnn.vvvvvvv...",
        "..nnn.vvvvv.....",
        "..nnn.vvvv......",
        "..nnn.vv........",
        "..nnn.v.........",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        ".....vvvvv...v..",
        "...vvvvvvvvv.v..",
        "..vvv.....vvvv..",
        "..vv.......vvv..",
        ".vv......vvvvv..",
        ".vv.............",
        ".............vv.",
        "..vvvvv......vv.",
        "..vvv.......vv..",
        "..vvvv.....vvv..",
        "..v.vvvvvvvvv...",
        "..v...vvvvv.....",
        "................",
        "................",
    ],
    [
        "................",
        "..gggggggg......",
        "..gwwwwwwgg.....",
        "..gwwwwwwggg....",
        "..gwggggwwwg....",
        "..gwwwwwwwwg....",
        "..gwgggwwvwg....",
        "..gwwwwwwvvg....",
        "..gwggvvvvvvv...",
        "..gwwwvvvvvvvv..",
        "..gwggvvvvvvv...",
        "..gwwwwwwvvg....",
        "..gwwwwwwvwg....",
        "..gwwwwwwwwg....",
        "..gggggggggg....",
        "................",
    ],
    [
        "................",
        "..gggggggggggg..",
        "..gbbbbbbbbbbg..",
        "..gggggggggggg..",
        "..gwwwwwwwwwwg..",
        "..gwvwgggggwwg..",
        "..gwwwwwwwwwwg..",
        "..gwvwgggggwwg..",
        "..gwwwwwwwwwwg..",
        "..gwvwgggggwwg..",
        "..gwwwwwwwwwwg..",
        "..gwwwwwwwwwwg..",
        "..gwwwwwwwwwwg..",
        "..gggggggggggg..",
        "................",
        "................",
    ],
];

const CONSOLE_IMAGE: Image = [
    "................",
    ".gggggggggggggg.",
    ".gbbbbbbbbbbbbg.",
    ".gggggggggggggg.",
    ".gwwwgwwwwwwwwg.",
    ".gwnwgwnnnnnnwg.",
    ".gwwwgwwwwwwwwg.",
    ".gwnwgwnnnnnwwg.",
    ".gwwwgwwwwwwwwg.",
    ".gwnwgwnnnnnnwg.",
    ".gwwwgwwwwwwwwg.",
    ".gwwwgwnnnnwwwg.",
    ".gwwwgwwwwwwwwg.",
    ".gggggggggggggg.",
    "................",
    "................",
];

const CLOCK: Image = [
    "................",
    ".....gggggg.....",
    "...ggwwwwwwgg...",
    "..gwwwwbwwwwwg..",
    "..gwwwwbwwwwwg..",
    ".gwwwwwbwwwwwwg.",
    ".gwwwwwbwwwwwwg.",
    ".gwwwwwbwwwwwwg.",
    ".gwwwwwbbbbbwwg.",
    ".gwwwwwwwwwwwwg.",
    ".gwwwwwwwwwwwwg.",
    "..gwwwwwwwwwwg..",
    "..gwwwwwwwwwwg..",
    "...ggwwwwwwgg...",
    ".....gggggg.....",
    "................",
];

const FOLDER_IMAGE: Image = [
    "................",
    "................",
    ".yyyyyy.........",
    ".yyyyyyy........",
    ".yyyyyyyyyyyyyy.",
    ".yyyyyyyyyyyyyy.",
    ".yyyyyyyyyyyyyy.",
    ".yyyyyyyyyyyyyy.",
    ".yyyyyyyyyyyyyy.",
    ".yyyyyyyyyyyyyy.",
    ".yyyyyyyyyyyyyy.",
    ".yyyyyyyyyyyyyy.",
    ".yyyyyyyyyyyyyy.",
    ".yyyyyyyyyyyyyy.",
    "................",
    "................",
];

/// Someone, and several.
const PEOPLE_IMAGES: [Image; 2] = [
    [
        "................",
        "......nnnn......",
        ".....nlllln.....",
        "....nlllllln....",
        "....nlllllln....",
        "....nlllllln....",
        ".....nlllln.....",
        "......nnnn......",
        "...nnnnnnnnnn...",
        "..nbbbbbbbbbbn..",
        ".nbbbbbbbbbbbbn.",
        ".nbbbbbbbbbbbbn.",
        ".nbbbbbbbbbbbbn.",
        ".nbbbbbbbbbbbbn.",
        ".nnnnnnnnnnnnnn.",
        "................",
    ],
    [
        "................",
        "...vvvv.........",
        "..vvvvvv.nnnn...",
        "..vvvvvvnlllln..",
        "..vvvvvvnllllln.",
        "...vvvv.nllllln.",
        "........nlllln..",
        ".vvvvvvv.nnnn...",
        "vvvvvvnnnnnnnnn.",
        "vvvvvnbbbbbbbbbn",
        "vvvvvnbbbbbbbbbn",
        "vvvvvnbbbbbbbbbn",
        "vvvvvnbbbbbbbbbn",
        "vvvvvnbbbbbbbbbn",
        ".....nnnnnnnnnnn",
        "................",
    ],
];

const LOG_IMAGES: [Image; 6] = [
    [
        "................",
        "...gggggggggg...",
        "..ggwwwwwwwwwg..",
        "..gbwwwwwwwwwg..",
        "..ggwrrwnnnnwg..",
        "..gbwwwwwwwwwg..",
        "..ggwwwwwwwwwg..",
        "..gbwyywnnnnwg..",
        "..ggwwwwwwwwwg..",
        "..gbwwwwwwwwwg..",
        "..ggwbbwnnnnwg..",
        "..gbwwwwwwwwwg..",
        "..ggwwwwwwwwwg..",
        "..gbwwwwwwwwwg..",
        "...gggggggggg...",
        "................",
    ],
    [
        "................",
        ".....rrrrrr.....",
        "...rrrrrrrrrr...",
        "..rrrrrrrrrrrr..",
        "..rrrwrrrrwrrr..",
        ".rrrrwwrrwwrrrr.",
        ".rrrrrwwwwrrrrr.",
        ".rrrrrrwwrrrrrr.",
        ".rrrrrrwwrrrrrr.",
        ".rrrrrwwwwrrrrr.",
        ".rrrrwwrrwwrrrr.",
        "..rrrwrrrrwrrr..",
        "..rrrrrrrrrrrr..",
        "...rrrrrrrrrr...",
        ".....rrrrrr.....",
        "................",
    ],
    [
        "................",
        ".......yy.......",
        "......yyyy......",
        "......yyyy......",
        ".....yyggyy.....",
        ".....yyggyy.....",
        "....yyyggyyy....",
        "....yyyggyyy....",
        "...yyyyggyyyy...",
        "...yyyyggyyyy...",
        "..yyyyyyyyyyyy..",
        "..yyyyyggyyyyy..",
        ".yyyyyyggyyyyyy.",
        ".yyyyyyyyyyyyyy.",
        "................",
        "................",
    ],
    [
        "................",
        ".....bbbbbb.....",
        "...bbbbbbbbbb...",
        "..bbbbbwwbbbbb..",
        "..bbbbbwwbbbbb..",
        ".bbbbbbbbbbbbbb.",
        ".bbbbbwwwbbbbbb.",
        ".bbbbbbwwbbbbbb.",
        ".bbbbbbwwbbbbbb.",
        ".bbbbbbwwbbbbbb.",
        ".bbbbbbwwbbbbbb.",
        "..bbbbwwwwbbbb..",
        "..bbbbbbbbbbbb..",
        "...bbbbbbbbbb...",
        ".....bbbbbb.....",
        "................",
    ],
    [
        "................",
        "................",
        "...yyyy.........",
        "..yyyyyy........",
        ".yyy..yyy.......",
        ".yy....yy.......",
        ".yy....yyyyyyyy.",
        ".yy....yyyyyyyy.",
        ".yyy..yyy...yyy.",
        "..yyyyyy....yyy.",
        "...yyyy.....yy..",
        "................",
        "................",
        "................",
        "................",
        "................",
    ],
    [
        "................",
        ".....gggggg.....",
        "....gg....gg....",
        "...gg......gg...",
        "...gg......gg...",
        "...gg......gg...",
        "..yyyyyyyyyyyy..",
        "..yyyyyyyyyyyy..",
        "..yyyyyggyyyyy..",
        "..yyyyyggyyyyy..",
        "..yyyyyggyyyyy..",
        "..yyyyyyyyyyyy..",
        "..yyyyyyyyyyyy..",
        "..yyyyyyyyyyyy..",
        "................",
        "................",
    ],
];

fn color(letter: u8) -> u32 {
    match letter {
        b'g' => 0xFF5A_6470,
        b'l' => 0xFF4C_A9EE,
        b'b' => 0xFF00_78D7,
        b'n' => 0xFF00_5A9E,
        b'v' => 0xFF2E_9E4F,
        b'r' => 0xFFC4_3B1D,
        b'w' => 0xFFFF_FFFF,
        b'y' => 0xFFF2_C04C,
        _ => 0,
    }
}

/// The same one, pale.
fn faded(letter: u8) -> u32 {
    match letter {
        b'.' => 0,
        b'w' => 0xFFFF_FFFF,
        b'l' => 0xFFE2_E5E9,
        _ => 0xFFB4_BAC2,
    }
}

pub fn load() -> usize {
    let draw = |rows: &Image, color: fn(u8) -> u32| -> Vec<u32> {
        rows.join("").into_bytes().into_iter().map(color).collect()
    };
    let mut images = vec![
        draw(&CONSOLE_IMAGE, color),
        draw(&GEAR, color),
        draw(&GEAR, faded),
    ];
    images.extend(TOOLS.iter().map(|one| draw(one, color)));
    images.extend(TOOLS.iter().map(|one| draw(one, faded)));
    images.extend([draw(&CLOCK, color), draw(&CLOCK, faded)]);
    images.push(draw(&FOLDER_IMAGE, color));
    images.extend(LOG_IMAGES.iter().map(|one| draw(one, color)));
    let [user, group] = &PEOPLE_IMAGES;
    images.extend([draw(user, color), draw(user, faded), draw(group, color)]);
    native::images(SIDE, &images)
}
