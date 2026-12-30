use firmware::{checksum, open, wrap};
use miniz_oxide::deflate::compress_to_vec;

fn make(data: &[u8], level: u8) -> Vec<u8> {
    wrap(data, &compress_to_vec(data, level))
}

/// Without order, with repetitions, and with both.
fn samples() -> Vec<Vec<u8>> {
    let mut seed = 1u32;
    let mut noise = |size: usize, kinds: u32| -> Vec<u8> {
        let next = |_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 16) % kinds) as u8
        };
        (0..size).map(next).collect()
    };
    let mixed = [noise(5000, 256), vec![7; 70_000], noise(40_000, 5)].concat();
    let far = [
        noise(300, 256),
        vec![0; 32_300],
        mixed.clone(),
        mixed.clone(),
    ]
    .concat();
    vec![
        vec![],
        b"a".to_vec(),
        noise(200_000, 256),
        noise(100_000, 3),
        mixed,
        far,
    ]
}

#[test]
fn what_goes_in_comes_out() {
    for (number, data) in samples().iter().enumerate() {
        for level in [0, 1, 6, 10] {
            assert!(
                open(&make(data, level)).as_ref() == Some(data),
                "{number} {level}"
            );
        }
    }
}

#[test]
fn known_checksum() {
    assert_eq!(checksum(b"123456789"), 0xCBF4_3926);
}

/// As Python's `gzip` writes it, with the codes that are always the same.
#[test]
fn one_from_elsewhere() {
    let file = [
        0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 2, 0xFF, 0xCB, 0x48, 0xCD, 0xC9, 0xC9, 0x57, 0xC8, 0x40,
        0x27, 0xB9, 0, 0, 0x88, 0x59, 0x0B, 0x18, 0, 0, 0,
    ];
    assert_eq!(open(&file).unwrap(), b"hello hello hello hello\n");
}

#[test]
fn broken_ones_are_refused() {
    // Some of the three kinds: noise, the same byte and few different ones.
    let mixed = &samples()[4];
    let data = &[&mixed[4000..6000], &mixed[75_000..78_000]].concat()[..];
    let file = make(data, 6);
    for size in 0..file.len() {
        assert_eq!(open(&file[..size]), None, "{size}");
    }
    for at in (0..file.len()).filter(|at| !(4..10).contains(at)) {
        let mut file = file.clone();
        file[at] ^= 0x10;
        assert!(open(&file).is_none_or(|out| out == data), "{at}");
    }
}
