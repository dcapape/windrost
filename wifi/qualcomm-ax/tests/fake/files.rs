//! Files like the real ones, but with nothing that works inside.

use super::Dice;

/// Who made the board, and which one it is.
pub const BOARD: (u16, u16) = (0x105B, 0xE0CE);
/// What the chip says of itself.
pub const CHIP: u32 = 18;
pub const NUMBER: u32 = 255;

#[derive(Clone)]
pub struct Files {
    pub chip: u32,
    pub number: u32,
    pub program: Vec<u8>,
    pub board: Vec<u8>,
    pub second: Vec<u8>,
    pub rules: Vec<u8>,
    /// In the order in which they are asked for.
    pub all: Vec<Vec<u8>>,
}

fn thing(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut all = [kind.to_le_bytes(), (body.len() as u32).to_le_bytes()].concat();
    all.extend(body);
    all.resize(all.len().next_multiple_of(4), 0);
    all
}

/// What there is of a board, or its rules: of which ones it is, and the data.
pub fn about(kind: u32, names: &[&str], data: &[u8]) -> Vec<u8> {
    let mut body: Vec<u8> = names
        .iter()
        .flat_map(|name| thing(0, name.as_bytes()))
        .collect();
    body.extend(thing(1, data));
    thing(kind, &body)
}

pub fn boards_of(product: u16, all: &[Vec<u8>]) -> Vec<u8> {
    let mut file = match product {
        0x1107 => b"QCA-ATH12K-BOARD\0",
        _ => b"QCA-ATH11K-BOARD\0",
    }
    .to_vec();
    file.resize(20, 0);
    file.extend(all.concat());
    file
}

pub fn name(product: u16) -> String {
    if product == 0x1101 {
        return format!("bus=pci,qmi-chip-id={CHIP},qmi-board-id={NUMBER}");
    }
    let (maker, model) = BOARD;
    let bus = format!("bus=pci,vendor=17cb,device={product:04x}");
    let whole = format!("{bus},subsystem-vendor={maker:04x},subsystem-device={model:04x}");
    format!("{whole},qmi-chip-id={CHIP},qmi-board-id={NUMBER}")
}

impl Files {
    pub fn new(product: u16) -> Self {
        let mut dice = Dice(0xF11E + u64::from(product));
        // A part of it does not fill its place.
        let program = dice.bytes((1 << 20) + 0x1_2345);
        let [board, other] = [0; 2].map(|_| dice.bytes(60_000));
        let second = dice.bytes(266_684);
        let rules = dice.bytes(24_310);
        let name = name(product);
        let more = format!("{name},variant=XX_12");
        let mut list = vec![
            about(0, &["bus=pci,vendor=17cb", &more], &other),
            about(0, &[&name, "another"], &board),
        ];
        if product == 0x1107 {
            // Here they are in the same file.
            list.push(about(1, &["bus=pci"], &rules));
        }
        let file = boards_of(product, &list);
        let mut all = vec![program.clone(), file, second.clone()];
        if product == 0x1103 {
            all.push(rules.clone());
        }
        Self {
            chip: CHIP,
            number: NUMBER,
            program,
            board,
            second,
            rules,
            all,
        }
    }
}
