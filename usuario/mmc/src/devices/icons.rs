//! The icons of the devices and of the toolbar, drawn here in 16 by 16 pixels. Those of the devices
//! are also seen twice as big in their properties.

use crate::native;

const SIDE: usize = 16;
type Image = [&'static str; SIDE];

/// How a device is, which is seen in its icon. Each image has one of each.
pub const NORMAL: i32 = 0;
pub const WRONG: i32 = 1;
pub const DISABLED: i32 = 2;
pub const HIDDEN: i32 = 3;
const LOOKS: i32 = 4;

/// The classes of devices of each image, by their English names. The last one is for the rest.
const KINDS: [(&[&str], Image); 22] = [
    (
        &["Computer"],
        [
            "................",
            ".kkkkkkkkkkkkk..",
            ".kbbbbbbbbbbbk..",
            ".kblllbbbbbbbk..",
            ".kbllbbbbbbbbk..",
            ".kblbbbbbbbbbk..",
            ".kbbbbbbbbbbbk..",
            ".kbbbbbbbbbbbk..",
            ".kbbbbbbbbbbbk..",
            ".kkkkkkkkkkkkk..",
            ".....dssd.......",
            "...ddddddddd....",
            "................",
            "..dddddddddddd..",
            ".dswswswswswssd.",
            ".dddddddddddddd.",
        ],
    ),
    (
        &["Bluetooth"],
        [
            "................",
            "....nbbbbbbn....",
            "...nbbbwbbbbn...",
            "...bbbbwwbbbb...",
            "...bbbbwbwbbb...",
            "...bwbbwbbwbb...",
            "...bbwbwbwbbb...",
            "...bbbwwwbbbb...",
            "...bbbwwwbbbb...",
            "...bbwbwbwbbb...",
            "...bwbbwbbwbb...",
            "...bbbbwbwbbb...",
            "...bbbbwwbbbb...",
            "...nbbbwbbbbn...",
            "....nbbbbbbn....",
            "................",
        ],
    ),
    (
        &["DiskDrive", "Volume", "FloppyDisk", "WPD"],
        [
            "................",
            "................",
            "................",
            "..ddddddddddd...",
            ".dwwwwwwwwwwwd..",
            ".dwsssssssssssd.",
            "dwssssssssssssd.",
            "dddddddddddddddd",
            "dsssssssssssssgd",
            "dsssssssssssssgd",
            "dssssssssssvvsgd",
            "dssssssssssvvsgd",
            "dsssssssssssssgd",
            "dddddddddddddddd",
            "................",
            "................",
        ],
    ),
    (
        &["CDROM"],
        [
            "................",
            ".....dddddd.....",
            "...ddsswwlldd...",
            "..dsssswwlllsd..",
            ".dssssswwllsssd.",
            ".dssssswwlssssd.",
            "dsssssddddsssssd",
            "dsssssdwwdsssssd",
            "dsssssdwwdsssssd",
            "dsssssddddsssssd",
            ".dssssowwsssssd.",
            ".dsssoowwsssssd.",
            "..dsooowwssssd..",
            "...ddoowwssdd...",
            ".....dddddd.....",
            "................",
        ],
    ),
    (
        &["Display"],
        [
            "................",
            "gkkkkkkkkkkkk...",
            "gkbbbbbbbbbbk...",
            "gkbllbbbbbbbk...",
            "gkblbbbbbbbbk...",
            "gkbbbbbbbbbbk...",
            "gkbbbbvvvvvvvvv.",
            "gkbbbbvssvvvssv.",
            "gkkkkkvssvvvssv.",
            "g....dvvvvvvvvv.",
            "g..dddvkkkvkkkv.",
            "g.....vkkkvkkkv.",
            "......vvvvvvvvv.",
            ".......yyyyyyy..",
            "................",
            "................",
        ],
    ),
    (
        &["HDC", "SCSIAdapter", "FDC"],
        [
            "................",
            "................",
            "...ddddddddddd..",
            "..dwwwwwwwwwwsd.",
            ".dwsssssssssssd.",
            ".dddddddddddddd.",
            ".dssssssssssvsd.",
            ".dddddddddddddd.",
            ".......kk.......",
            ".......kk.......",
            "..vvvvvvvvvvvv..",
            "..vkkkvvvvkkkv..",
            "..vkkkvyyvkkkv..",
            "..vvvvvvvvvvvv..",
            "...y.y.y.y.y.y..",
            "................",
        ],
    ),
    (
        &["HIDClass"],
        [
            "................",
            "................",
            "...........dd...",
            "..........d.....",
            ".......ddd......",
            ".......d........",
            "..kkkkkkkkkkkk..",
            ".kgggggggggggggk",
            ".kggwgggggggrggk",
            ".kgwwwgggggyggbk",
            ".kggwgggggggvggk",
            ".kgggggggggggggk",
            ".kgggkkkkkkkgggk",
            ".kggk.......kggk",
            "..kk.........kk.",
            "................",
        ],
    ),
    (
        &["Keyboard"],
        [
            "................",
            "................",
            "................",
            "........dd......",
            "..........dd....",
            "...........d....",
            ".dddddddddddddd.",
            "dwwwwwwwwwwwwwwd",
            "dwgwgwgwgwgwgwwd",
            "dwwwwwwwwwwwwwwd",
            "dwwgwgwgwgwgwgwd",
            "dwwwwwwwwwwwwwwd",
            "dwgwgggggggwgwwd",
            "dwwwwwwwwwwwwwwd",
            ".dddddddddddddd.",
            "................",
        ],
    ),
    (
        &["MEDIA", "AudioEndpoint", "AudioProcessingObject"],
        [
            "................",
            ".......k........",
            "......kk....b...",
            ".....ksk..b..b..",
            "....kssk...b..b.",
            ".kkkkssk.b..b.b.",
            ".kssksskb.b.b..b",
            ".ksskssk.bb.bb.b",
            ".ksskssk.bb.bb.b",
            ".kssksskb.b.b..b",
            ".kkkkssk.b..b.b.",
            "....kssk...b..b.",
            ".....ksk..b..b..",
            "......kk....b...",
            ".......k........",
            "................",
        ],
    ),
    (
        &["Monitor"],
        [
            "................",
            "kkkkkkkkkkkkkkkk",
            "kbbbbbbbbbbbbbbk",
            "kblllbbbbbbbbbbk",
            "kbllbbbbbbbbbbbk",
            "kblbbbbbbbbbbbbk",
            "kbbbbbbbbbbbbbbk",
            "kbbbbbbbbbbbbbbk",
            "kbbbbbbbbbbbbbbk",
            "kbbbbbbbbbbbbbbk",
            "kkkkkkkkkkkkkkkk",
            "......dssd......",
            "......dssd......",
            "....dddddddd....",
            "................",
            "................",
        ],
    ),
    (
        &["Mouse"],
        [
            ".......d........",
            ".......d........",
            "........d.......",
            ".....ddddd......",
            "....dwwdwwd.....",
            "...dwwwdwwwd....",
            "...dwwwgwwwd....",
            "...dwwwgwwwd....",
            "...dwwwdwwwd....",
            "...ddddddddd....",
            "...dwwwwwwsd....",
            "...dwwwwwwsd....",
            "...dwwwwwssd....",
            "....dwwwssd.....",
            ".....ddddd......",
            "................",
        ],
    ),
    (
        &["Net"],
        [
            "................",
            "......kkkkkkkkk.",
            "......kbbbbbbbk.",
            "......kbllbbbbk.",
            ".kkkkkkkkkbbbbk.",
            ".kbbbbbbbkbbbbk.",
            ".kbllbbbbkbbbbk.",
            ".kblbbbbbkkkkkk.",
            ".kbbbbbbbk.dd...",
            ".kbbbbbbbkddddd.",
            ".kkkkkkkkk......",
            "....dd..........",
            "..dddddd........",
            "....vv..........",
            ".vvvvvvvvvvvvvv.",
            "................",
        ],
    ),
    (
        &["Ports"],
        [
            "................",
            "................",
            "................",
            ".dddddddddddddd.",
            "dsssssssssssssgd",
            "dskkkkkkkkkkksgd",
            "dskwkwkwkwkwksgd",
            ".dskkkkkkkkksgd.",
            ".dskkwkwkwkksgd.",
            "..dskkkkkkksgd..",
            "..dsssssssssgd..",
            "...ddddddddddd..",
            "......dssd......",
            "......dssd......",
            "......dssd......",
            "................",
        ],
    ),
    (
        &["Processor"],
        [
            "................",
            "...y.y.y.y.y....",
            "..ggggggggggg...",
            ".ygsssssssssgy..",
            "..gswwwwwwwsg...",
            ".ygswsssssgsgy..",
            "..gswsssssgsg...",
            ".ygswsssssgsgy..",
            "..gswsssssgsg...",
            ".ygswsssssgsgy..",
            "..gsgggggggsg...",
            ".ygsssssssssgy..",
            "..ggggggggggg...",
            "...y.y.y.y.y....",
            "................",
            "................",
        ],
    ),
    (
        &[
            "System",
            "Firmware",
            "Battery",
            "SoftwareComponent",
            "SoftwareDevice",
        ],
        [
            "................",
            "................",
            "..kkkkkkkkkkkk..",
            "..kbbbbbbbbbbk..",
            "..kbllbbbbbbbk..",
            "..kblbbbbbbbbk..",
            "..kbbbbbbbbbbk..",
            "..kbbbbbbbbbbk..",
            "..kkkkkkkkkkkk..",
            "......dssd......",
            ".dddddddddddddd.",
            ".dssssssssssssd.",
            ".dswwwwwwsvsssd.",
            ".dssssssssssssd.",
            ".dddddddddddddd.",
            "................",
        ],
    ),
    (
        &["USB", "USBDevice"],
        [
            "................",
            ".......kk.......",
            "......kkkk......",
            ".......kk.......",
            ".......kk..kkk..",
            "...k...kk..kkk..",
            "..kkk..kk..kkk..",
            "..kkk..kk...k...",
            "...k...kk..kk...",
            "...kk..kkkkk....",
            "....kkkkk.......",
            ".......kk.......",
            "......kkkk......",
            "......kkkk......",
            ".......kk.......",
            "................",
        ],
    ),
    (
        &["Camera", "Image"],
        [
            "................",
            "................",
            "................",
            "....kkkk........",
            ".kkkkkkkkkkkkkk.",
            ".kggggddddggyyk.",
            ".kgggdkkkkdgggk.",
            ".kggdkbbbbkdggk.",
            ".kggdkblbbkdggk.",
            ".kggdkbbbbkdggk.",
            ".kggdkbbbbkdggk.",
            ".kgggdkkkkdgggk.",
            ".kggggddddggggk.",
            ".kkkkkkkkkkkkkk.",
            "................",
            "................",
        ],
    ),
    (
        &["Printer", "PrintQueue"],
        [
            "................",
            "....dddddddd....",
            "....dwwwwwwd....",
            "....dwggggwd....",
            "....dwwwwwwd....",
            ".dddddddddddddd.",
            ".dssssssssssssd.",
            ".dssssssssssvsd.",
            ".dkkkkkkkkkkkkd.",
            ".dssssssssssssd.",
            ".ddddwwwwwwdddd.",
            "....dwggggwd....",
            "....dwwwwwwd....",
            "....dddddddd....",
            "................",
            "................",
        ],
    ),
    (
        &["SecurityDevices", "SmartCardReader", "Biometric"],
        [
            "................",
            "................",
            "................",
            "...yyyy.........",
            "..yyyyyy........",
            ".yyy..yyy.......",
            ".yy....yyyyyyyy.",
            ".yy....yyyyyyyy.",
            ".yyy..yyy..y.yy.",
            "..yyyyyy...y.yy.",
            "...yyyy.........",
            "................",
            "................",
            "................",
            "................",
            "................",
        ],
    ),
    // What the views of the resources have: the memory, the lines and the ports.
    (
        &["Resources"],
        [
            "................",
            "................",
            "................",
            "..d.d.d.d.d.d...",
            ".vvvvvvvvvvvvvv.",
            ".vkkkvkkkvkkkvv.",
            ".vkkkvkkkvkkkvv.",
            ".vkkkvkkkvkkkvv.",
            ".vkkkvkkkvkkkvv.",
            ".vvvvvvvvvvvvvv.",
            "..y.y.y.y.y.y...",
            "..y.y.y.y.y.y...",
            "................",
            "................",
            "................",
            "................",
        ],
    ),
    (
        &["SDHost", "MTD", "MemoryTechnologyDevices"],
        [
            "................",
            "...kkkkkkkk.....",
            "...kyyyyyykk....",
            "...kykykyyykk...",
            "...kykykyyyyk...",
            "...kbbbbbbbbk...",
            "...kbbbbbbbbk...",
            "...kbwwwwwwbk...",
            "...kbwwwwwwbk...",
            "...kbwggggwbk...",
            "...kbwwwwwwbk...",
            "...kbwgggwwbk...",
            "...kbwwwwwwbk...",
            "...kbbbbbbbbk...",
            "...kkkkkkkkkk...",
            "................",
        ],
    ),
    (
        &["Unknown"],
        [
            "................",
            "...ddddddddd....",
            "...dwwwwwwwdd...",
            "...dwwwwwwwwd...",
            "...dwwbbbbwwd...",
            "...dwbbwwbbwd...",
            "...dwbbwwbbwd...",
            "...dwwwwwbbwd...",
            "...dwwwwbbwwd...",
            "...dwwwbbwwwd...",
            "...dwwwbbwwwd...",
            "...dwwwwwwwwd...",
            "...dwwwbbwwwd...",
            "...dwwwwwwwwd...",
            "...dddddddddd...",
            "................",
        ],
    ),
];

/// The image of a class, by its English name.
pub fn of_class(name: &str) -> i32 {
    let has =
        |(names, _): &(&[&str], Image)| names.iter().any(|one| one.eq_ignore_ascii_case(name));
    let at = KINDS.iter().position(has).unwrap_or(KINDS.len() - 1);
    at as i32 * LOOKS
}

const TOOLS_START: i32 = KINDS.len() as i32 * LOOKS;
pub const PROPERTIES: i32 = TOOLS_START;
pub const HELP: i32 = TOOLS_START + 1;
pub const SCAN: i32 = TOOLS_START + 2;
pub const UPDATE: i32 = TOOLS_START + 3;
pub const UNINSTALL: i32 = TOOLS_START + 4;
pub const DISABLE: i32 = TOOLS_START + 5;
pub const ENABLE: i32 = TOOLS_START + 6;
/// Plus this, the one of a tool that cannot be used.
pub const OFF: i32 = TOOLS.len() as i32;

const TOOLS: [Image; 7] = [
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
    [
        "................",
        ".....bbbbbb.....",
        "...bbbbbbbbbb...",
        "..bbbbwwwwbbbb..",
        "..bbbwwbbwwbbb..",
        ".bbbbwwbbwwbbbb.",
        ".bbbbbbbbwwbbbb.",
        ".bbbbbbbwwbbbbb.",
        ".bbbbbbwwbbbbbb.",
        ".bbbbbbwwbbbbbb.",
        ".bbbbbbbbbbbbbb.",
        "..bbbbbwwbbbbb..",
        "..bbbbbwwbbbbb..",
        "...bbbbbbbbbb...",
        ".....bbbbbb.....",
        "................",
    ],
    [
        "................",
        "kkkkkkkkkkkk....",
        "kbbbbbbbbbbk....",
        "kbllbbbbbbbk....",
        "kblbbbbbbbbk....",
        "kbbbbbbggggg....",
        "kbbbbbgwwwwwg...",
        "kbbbbgwwwwwwwg..",
        "kkkkkgwwwwwwwg..",
        "...ddgwwwwwwwg..",
        ".ddddgwwwwwwwg..",
        "......gwwwwwg...",
        ".......gggggoo..",
        "............ooo.",
        ".............oo.",
        "................",
    ],
    [
        "................",
        "...........v....",
        "..........vvv...",
        ".........vvvvv..",
        "........vvvvvvv.",
        "..........vvv...",
        "..........vvv...",
        ".ddddddd..vvv...",
        "dwwwwwwwd.vvv...",
        "ddddddddddvvvdd.",
        "dssssssssssssgd.",
        "dsssssssssvvsgd.",
        "dssssssssssssgd.",
        "ddddddddddddddd.",
        "................",
        "................",
    ],
    [
        "................",
        "................",
        "..rr........rr..",
        "..rrr......rrr..",
        "...rrr....rrr...",
        "....rrr..rrr....",
        ".....rrrrrr.....",
        "......rrrr......",
        "......rrrr......",
        ".....rrrrrr.....",
        "....rrr..rrr....",
        "...rrr....rrr...",
        "..rrr......rrr..",
        "..rr........rr..",
        "................",
        "................",
    ],
    [
        "................",
        ".....gggggg.....",
        "...ggwwwwwwgg...",
        "..gwwwwkkwwwwg..",
        "..gwwwwkkwwwwg..",
        ".gwwwwwkkwwwwwg.",
        ".gwwwwwkkwwwwwg.",
        ".gwwkkkkkkkkwwg.",
        ".gwwwkkkkkkwwwg.",
        ".gwwwwkkkkwwwwg.",
        ".gwwwwwkkwwwwwg.",
        "..gwwwwwwwwwwg..",
        "..gwwwwwwwwwwg..",
        "...ggwwwwwwgg...",
        ".....gggggg.....",
        "................",
    ],
    [
        "................",
        ".....vvvvvv.....",
        "...vvwwwwwwvv...",
        "..vwwwwwwwwwwv..",
        "..vwwwwvvwwwwv..",
        ".vwwwwvvvvwwwwv.",
        ".vwwwvvvvvvwwwv.",
        ".vwwvvvvvvvvwwv.",
        ".vwwwwwvvwwwwwv.",
        ".vwwwwwvvwwwwwv.",
        ".vwwwwwvvwwwwwv.",
        "..vwwwwvvwwwwv..",
        "..vwwwwwwwwwwv..",
        "...vvwwwwwwvv...",
        ".....vvvvvv.....",
        "................",
    ],
];

/// What goes over the corner of a device that has a problem, and of one that is disabled.
const WARNING: [&str; 9] = [
    "....k....",
    "...kyk...",
    "...kyk...",
    "..kykyk..",
    "..kykyk..",
    ".kyykyyk.",
    ".kyyyyyk.",
    "kyyykyyyk",
    "kkkkkkkkk",
];
const ARROW: [&str; 9] = [
    "..kkkkk..",
    ".kwwwwwk.",
    "kwwwkwwwk",
    "kwwwkwwwk",
    "kwkkkkkwk",
    "kwwkkkwwk",
    "kwwwkwwwk",
    ".kwwwwwk.",
    "..kkkkk..",
];

fn color(letter: u8) -> u32 {
    match letter {
        b'k' => 0xFF2F_363D,
        b'g' => 0xFF5A_6470,
        b'd' => 0xFF86_8F99,
        b's' => 0xFFCD_D3D9,
        b'w' => 0xFFFF_FFFF,
        b'l' => 0xFF8F_CDF7,
        b'b' => 0xFF1B_84D8,
        b'n' => 0xFF0B_5A9E,
        b'v' => 0xFF2E_9E4F,
        b'y' => 0xFFFF_C928,
        b'o' => 0xFFE0_8A2C,
        b'r' => 0xFFD1_3438,
        _ => 0,
    }
}

/// The same one, pale.
fn faded(letter: u8) -> u32 {
    match letter {
        b'.' => 0,
        b'w' => 0xFFFF_FFFF,
        b's' | b'l' | b'y' => 0xFFE2_E5E9,
        _ => 0xFFB4_BAC2,
    }
}

fn draw(rows: &Image, color: fn(u8) -> u32) -> Vec<u32> {
    let letters = rows.iter().flat_map(|row| row.bytes());
    letters.map(color).collect()
}

/// Puts a mark in the corner at the bottom on the left, as Windows does.
fn mark(mut image: Vec<u32>, mark: &[&str; 9]) -> Vec<u32> {
    let top = SIDE - mark.len();
    for (y, row) in mark.iter().enumerate() {
        for (x, letter) in row.bytes().enumerate() {
            if letter != b'.' {
                image[(top + y) * SIDE + x] = color(letter);
            }
        }
    }
    image
}

fn devices() -> impl Iterator<Item = Vec<u32>> {
    KINDS.iter().flat_map(|(_, rows)| {
        let normal = draw(rows, color);
        [
            normal.clone(),
            mark(normal.clone(), &WARNING),
            mark(normal, &ARROW),
            draw(rows, faded),
        ]
    })
}

/// All of them, of the size of the lists.
pub fn load() -> usize {
    let mut images: Vec<_> = devices().collect();
    images.extend(TOOLS.iter().map(|one| draw(one, color)));
    images.extend(TOOLS.iter().map(|one| draw(one, faded)));
    native::images(SIDE, &images)
}

/// The one of a device, twice as big: the handle of an icon.
pub fn large(at: i32) -> usize {
    let small = devices().nth(at as usize).unwrap_or_default();
    let rows = small.chunks(SIDE);
    let image: Vec<u32> = rows
        .flat_map(|row| [row, row])
        .flat_map(|row| row.iter().flat_map(|&pixel| [pixel, pixel]))
        .collect();
    native::icon(native::images(2 * SIDE, &[image]), 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_whole() {
        let all = KINDS.iter().map(|one| &one.1).chain(&TOOLS);
        for (at, image) in all.enumerate() {
            for row in image {
                assert_eq!(row.len(), SIDE, "imagen {at}: {row}");
            }
        }
        for row in WARNING.iter().chain(&ARROW) {
            assert_eq!(row.len(), 9, "{row}");
        }
    }

    #[test]
    fn by_name() {
        assert_eq!(of_class("computer"), 0);
        assert_eq!(of_class("lo que sea"), of_class("Unknown"));
    }
}
