//! The checksums, with the examples that their specifications give or that other programs calculate.

use cow::hash::*;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn known_ones() {
    assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    assert_eq!(xxh64(b""), 0xEF46_DB37_51D8_E999);
    assert_eq!(xxh64(b"abc"), 0x44BC_2CF5_AD77_0999);
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(hex(&sha256(b"abc")), abc);
    let abc = "53048e2681941ef99b2e29b76b4c7dabe4c2d0c634fc6d46e0e2f13107e7af23";
    assert_eq!(hex(&sha512_256(b"abc")), abc);
    let abc = "bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319";
    assert_eq!(hex(&blake2b(b"abc")), abc);
    assert!(hex(&sha512(b"abc")).starts_with("ddaf35a193617abacc417349ae204131"));
}
