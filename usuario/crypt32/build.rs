//! Joins the roots of those who vouch for signed programs (`raices/*.pem`) into a single file,
//! without repeating the ones that are in both lists.

use std::path::Path;

/// What each list is for: `trust.rs` knows them by the same numbers.
/// `drivers.pem` has those of `windrost-drivers`. While it is empty, no driver is of windrost.
const LISTS: [(&str, u8); 3] = [
    ("codesignctl.pem", 1),
    ("timestampctl.pem", 2),
    ("drivers.pem", 4),
];

fn decode(text: &str) -> Vec<u8> {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut bits, mut count, mut data) = (0u32, 0, Vec::new());
    for byte in text.bytes().filter(|byte| !b"\r\n=".contains(byte)) {
        let value = LETTERS.iter().position(|&letter| letter == byte);
        bits = bits << 6 | value.expect("letra que no es de base64") as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            data.push((bits >> count) as u8);
        }
    }
    data
}

fn main() {
    const START: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_crypt32");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=raices");
    let mut roots: Vec<(Vec<u8>, u8)> = Vec::new();
    for (name, use_) in LISTS {
        let text = std::fs::read_to_string(Path::new("raices").join(name)).expect(name);
        for piece in text.split(START).skip(1) {
            let (body, _) = piece.split_once(END).expect("certificado sin terminar");
            let root = decode(body);
            match roots.iter_mut().find(|(other, _)| *other == root) {
                Some((_, uses)) => *uses |= use_,
                None => roots.push((root, use_)),
            }
        }
    }
    let mut all = Vec::new();
    for (root, uses) in roots {
        all.push(uses);
        all.extend((root.len() as u32).to_le_bytes());
        all.extend(root);
    }
    let folder = std::env::var_os("OUT_DIR").expect("sin OUT_DIR");
    std::fs::write(Path::new(&folder).join("raices.bin"), all).expect("no se pueden escribir");
}
