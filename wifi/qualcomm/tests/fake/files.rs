//! Files like the real ones: a list of things, each one with its number and its size.

use super::{Dice, Kind};
use wifi_qualcomm as _;

/// Who made the board that there is, and which one it is.
pub const BOARD: (u16, u16) = (0x1A56, 0x1535);

pub struct Files {
    pub first: Vec<u8>,
    pub code: Vec<u8>,
    pub board: Vec<u8>,
    pub all: Vec<Vec<u8>>,
}

fn thing(number: u32, body: &[u8]) -> Vec<u8> {
    let mut thing = number.to_le_bytes().to_vec();
    thing.extend((body.len() as u32).to_le_bytes());
    thing.extend(body);
    thing.resize(thing.len().next_multiple_of(4), 0xEE);
    thing
}

pub fn program(kind: Kind, first: &[u8], code: &[u8]) -> Vec<u8> {
    // What each one says that it can do, as those of linux-firmware.
    let features: u32 = match kind {
        Kind::New21 => 1 << 7 | 1 << 8,
        Kind::New30 | Kind::New32 => 1 << 6 | 1 << 7 | 1 << 12,
        Kind::Small10 | Kind::Small11 => 1 << 6 | 1 << 7,
        Kind::Old => 1 << 3 | 1 << 10 | 1 << 12 | 1 << 16,
        Kind::OldSmall => 1 << 3 | 1 << 7 | 1 << 9 | 1 << 12 | 1 << 16,
    };
    let dialect: u32 = if kind.is_old() { 5 } else { 4 };
    let mut file = b"QCA-ATH10K\0\0".to_vec();
    file.extend(thing(0, b"RM.4.4.1-made-up"));
    file.extend(thing(1, &[1, 2, 3, 4]));
    file.extend(thing(2, &features.to_le_bytes()[..3]));
    file.extend(thing(3, code));
    file.extend(thing(4, first));
    file.extend(thing(5, &dialect.to_le_bytes()));
    if kind != Kind::New21 {
        file.extend(thing(6, &3_u32.to_le_bytes()));
    }
    file
}

pub fn boards(all: &[(&[&str], &[u8])]) -> Vec<u8> {
    let mut file = b"QCA-ATH10K-BOARD\0\0\0\0".to_vec();
    for (names, data) in all {
        let names = names.iter().flat_map(|name| thing(0, name.as_bytes()));
        let body = names.chain(thing(1, data)).collect::<Vec<_>>();
        file.extend(thing(0, &body));
    }
    file
}

pub fn name(kind: Kind) -> String {
    let (maker, model) = BOARD;
    let product = kind.product();
    format!(
        "bus=pci,vendor=168c,device={product:04x},subsystem-vendor={maker:04x},\
         subsystem-device={model:04x}"
    )
}

impl Files {
    pub fn new(kind: Kind) -> Self {
        let mut dice = Dice(0x1234_5678 + kind as u64);
        let (first, code) = (dice.bytes(1000), dice.bytes(5000));
        let size = match kind {
            Kind::Old => 2116,
            Kind::OldSmall => 1024,
            _ => 8124,
        };
        let board = dice.bytes(size);
        let data = match kind.is_old() {
            true => board.clone(),
            false => {
                let other = dice.bytes(size);
                boards(&[
                    (&["bus=pci,vendor=168c,device=003e"], &other),
                    (&["bus=pci,bmi-chip-id=0,bmi-board-id=9"], &other),
                    (&["something else", &name(kind)], &board),
                ])
            }
        };
        Self {
            all: vec![program(kind, &first, &code), data],
            first,
            code,
            board,
        }
    }
}
