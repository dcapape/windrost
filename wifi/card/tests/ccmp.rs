//! CCMP, with the example of the standard, IEEE 802.11.

use wifi_card::ccmp::{close, number, open, start};

const KEY: [u8; 16] = [
    0xC9, 0x7C, 0x1F, 0x67, 0xCE, 0x37, 0x11, 0x85, 0x51, 0x4A, 0x8A, 0x19, 0xF2, 0xBD, 0xD5, 0x2F,
];
const NUMBER: u64 = 0xB503_9776_E70C;
const HEADER: [u8; 24] = [
    0x08, 0x48, 0xC3, 0x2C, 0x0F, 0xD2, 0xE1, 0x28, 0xA5, 0x7C, 0x50, 0x30, 0xF1, 0x84, 0x44, 0x08,
    0xAB, 0xAE, 0xA5, 0xB8, 0xFC, 0xBA, 0x80, 0x33,
];
const DATA: [u8; 20] = [
    0xF8, 0xBA, 0x1A, 0x55, 0xD0, 0x2F, 0x85, 0xAE, 0x96, 0x7B, 0xB6, 0x2F, 0xB6, 0xCD, 0xA8, 0xEB,
    0x7E, 0x78, 0xA0, 0x50,
];
const CLOSED: [u8; 36] = [
    0x0C, 0xE7, 0x00, 0x20, 0x76, 0x97, 0x03, 0xB5, 0xF3, 0xD0, 0xA2, 0xFE, 0x9A, 0x3D, 0xBF, 0x23,
    0x42, 0xA6, 0x43, 0xE4, 0x32, 0x46, 0xE8, 0x0C, 0x3C, 0x04, 0xD0, 0x19, 0x78, 0x45, 0xCE, 0x0B,
    0x16, 0xF9, 0x76, 0x23,
];

#[test]
fn encrypts_as_in_the_standard() {
    let mut frame = [&HEADER[..], &DATA].concat();
    close(&KEY, NUMBER, &mut frame).unwrap();
    assert_eq!(frame, [&HEADER[..], &CLOSED].concat());
    assert_eq!(open(&KEY, &mut frame), Some(NUMBER));
    assert_eq!(frame, [&HEADER[..], &DATA].concat());
}

#[test]
fn numbers() {
    assert_eq!(number(start(2, NUMBER)), NUMBER);
    assert_eq!(start(2, NUMBER)[3] >> 6, 2);
}

#[test]
fn opens_only_what_is_right() {
    let farewell = [&[0xC0, 0][..], &HEADER[2..], &[3, 0]].concat();
    let with_priority = [&[0x88][..], &HEADER[1..], &[5, 0], &DATA].concat();
    for plain in [farewell, with_priority] {
        let mut closed = plain.clone();
        close(&KEY, 7, &mut closed).unwrap();
        // What the network repeats says so, and that is not signed.
        let mut again = closed.clone();
        again[1] |= 1 << 3;
        assert_eq!(open(&KEY, &mut again), Some(7));
        for at in (4..22).chain(24..closed.len()) {
            let mut other = closed.clone();
            other[at] ^= 1;
            // Of what goes before, there are bytes that say nothing.
            let header = plain.len() + 16 - closed.len() + if plain[0] == 0x88 { 26 } else { 24 };
            if [header + 2, header + 3].contains(&at) || (plain[0] == 0x88 && at == 25) {
                continue;
            }
            assert_eq!(open(&KEY, &mut other), None, "{at}");
        }
        for size in 0..closed.len() {
            let mut short = closed[..size].to_vec();
            assert_eq!(open(&KEY, &mut short), None);
        }
    }
}
