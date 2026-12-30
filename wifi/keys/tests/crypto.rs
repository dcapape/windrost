//! With the published examples.

use wifi_keys::crypto::*;

fn hex(text: &str) -> Vec<u8> {
    let byte = |at| u8::from_str_radix(&text[at..at + 2], 16).unwrap();
    (0..text.len()).step_by(2).map(byte).collect()
}

/// IEEE 802.11-2020, J.4.
#[test]
fn password_keys() {
    let key = hex("f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e");
    assert_eq!(password_key(b"password", b"IEEE")[..], key);
    let key = hex("0dc0d6eb90555ed6419756b9a15ec3e3209b63df707dd508d14581f8982721af");
    assert_eq!(password_key(b"ThisIsAPassword", b"ThisIsASSID")[..], key);
}

/// J.3.
#[test]
fn expansion_with_sha1() {
    let mut out = [0; 64];
    expand_sha1(&[0x0B; 20], "prefix", b"Hi There", &mut out);
    let expected = "bcd4c650b30b9684951829e0d75f9d54b862175ed9f00606e17d8da35402ffee\
                    75df78c3d31e0f889f012120c0862beb67753e7439ae242edb8373698356cf5a";
    assert_eq!(out[..], hex(expected));
    let mut out = [0; 24];
    expand_sha1(&[0x0B; 20], "prefix", b"Hi There", &mut out);
    assert_eq!(out[..], hex(expected)[..24]);
}

/// RFC 4493.
#[test]
fn signatures() {
    let key = hex("2b7e151628aed2a6abf7158809cf4f3c").try_into().unwrap();
    let message = hex(
        "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51\
         30c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710",
    );
    for (size, expected) in [
        (0, "bb1d6929e95937287fa37d129b756746"),
        (16, "070a16b46b4d4144f79bdd9dd04a287c"),
        (40, "dfa66747de9ae63030ca32611497c827"),
        (64, "51f0bebf7e3b9d92fc49741779363cfe"),
    ] {
        assert_eq!(cmac(&key, &message[..size])[..], hex(expected), "{size}");
    }
}

/// RFC 3394, 4.1, 4.3 and 4.6.
#[test]
fn wrapped_keys() {
    let long = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    let data = "00112233445566778899aabbccddeeff000102030405060708090a0b0c0d0e0f";
    for (key, data, wrapped) in [
        (
            &long[..32],
            &data[..32],
            "1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5",
        ),
        (
            long,
            &data[..32],
            "64e8c3f9ce0f5ba263e9777905818a2a93c8191e7d6e8ae7",
        ),
        (
            long,
            data,
            "28c9f404c4b810f4cbccb35cfb87f8263f5786e2d80ed326cbc7f0e71a99f43bfb988b9b7a02dd21",
        ),
    ] {
        let (key, data, wrapped) = (hex(key), hex(data), hex(wrapped));
        assert_eq!(wrap(&key, &data).unwrap(), wrapped);
        assert_eq!(unwrap(&key, &wrapped).unwrap(), data);
        for at in 0..wrapped.len() {
            let mut wrong = wrapped.clone();
            wrong[at] ^= 1;
            assert_eq!(unwrap(&key, &wrong), None);
        }
    }
    assert_eq!(unwrap(&[0; 16], &[0; 16]), None);
    assert_eq!(unwrap(&[0; 16], &[]), None);
}
