//! TKIP, with the examples of the standard, IEEE 802.11.

mod in_the_air;

use in_the_air::encrypted;
use wifi_card::tkip::{mix, open, sign};

const FROM: [u8; 6] = [0x10, 0x22, 0x33, 0x44, 0x55, 0x66];

fn key() -> [u8; 16] {
    std::array::from_fn(|at| at as u8)
}

#[test]
fn keys_are_mixed_as_in_the_standard() {
    let first = [
        0x00, 0x20, 0x00, 0x33, 0xEA, 0x8D, 0x2F, 0x60, 0xCA, 0x6D, 0x13, 0x74, 0x23, 0x4A, 0x66,
        0x0B,
    ];
    let second = [
        0x00, 0x20, 0x01, 0x90, 0xFF, 0xDC, 0x31, 0x43, 0x89, 0xA9, 0xD9, 0xD0, 0x74, 0xFD, 0x20,
        0xAA,
    ];
    assert_eq!(mix(&key(), FROM, 0, 0), first);
    assert_eq!(mix(&key(), FROM, 0, 1), second);
}

#[test]
fn signs_as_in_the_standard() {
    // The key of each one is the signature of the one before.
    let all: [(&[u8], u64); 6] = [
        (b"", 0x8292_5C1C_A1D1_30B8),
        (b"M", 0x4347_21CA_4063_9B3F),
        (b"Mi", 0xE8F9_BECA_E97E_5D29),
        (b"Mic", 0x9003_8FC6_CF13_C1DB),
        (b"Mich", 0xD55E_1005_1012_8986),
        (b"Michael", 0x0A94_2B12_4ECA_A546),
    ];
    let mut key = [0; 8];
    for (data, signature) in all {
        key = sign(&key, data);
        assert_eq!(key, signature.to_be_bytes(), "{data:?}");
    }
}

#[test]
fn opens_only_what_is_right() {
    let signing = [1, 2, 3, 4, 5, 6, 7, 8];
    for (kind, header, size) in [(0x08, 24, 100), (0x88, 26, 1), (0x08, 24, 0)] {
        let mut frame = vec![kind, 0x42, 0, 0];
        frame.extend([0xFF; 6]);
        frame.extend(FROM);
        frame.extend([7, 8, 9, 10, 11, 12]);
        frame.extend([0x10, 0]);
        frame.resize(header, 5);
        frame.extend((0..size).map(|at| at as u8));
        let hidden = encrypted(&key(), &signing, &frame, header, 0x0102_0304_0506, 1);
        let mut own = hidden.clone();
        assert_eq!(open(&key(), &signing, &mut own), Some(0x0102_0304_0506));
        assert_eq!(own, frame);

        // Whatever is changed, except the order number and what is not signed, it is noticed.
        for at in (4..16).chain(16..22).chain(header..hidden.len()) {
            // What repeats the number, and which of the keys it is.
            if [header + 1, header + 3].contains(&at) {
                continue;
            }
            let mut other = hidden.clone();
            other[at] ^= 1;
            assert_eq!(open(&key(), &signing, &mut other), None, "{at}");
        }
        let mut short = hidden[..header + 19].to_vec();
        assert_eq!(open(&key(), &signing, &mut short), None);
    }
}
