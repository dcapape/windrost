//! What pairing with a low energy device needs: AES-128 and the functions that the specification
//! builds with it (volume 3, part H, 2.2). Pairing with the rest is done by the radio itself.
//!
//! The numbers are written from the highest byte, as in the specification; on the way they travel from
//! the lowest one.

use crate::Address;
use crate::wire::Write;
use alloc::vec::Vec;

/// The substitution box, worked out going through the field by multiplying by three.
const BOX: [u8; 256] = {
    let mut result = [0; 256];
    let (mut p, mut q) = (1_u8, 1_u8);
    loop {
        p = p ^ p << 1 ^ if p & 0x80 != 0 { 0x1B } else { 0 };
        q ^= q << 1;
        q ^= q << 2;
        q ^= q << 4;
        if q & 0x80 != 0 {
            q ^= 0x09;
        }
        let mixed = q ^ q.rotate_left(1) ^ q.rotate_left(2) ^ q.rotate_left(3) ^ q.rotate_left(4);
        result[p as usize] = mixed ^ 0x63;
        if p == 1 {
            break;
        }
    }
    result[0] = 0x63;
    result
};

fn double(byte: u8) -> u8 {
    byte << 1 ^ if byte & 0x80 != 0 { 0x1B } else { 0 }
}

/// AES-128 on one block.
pub fn encrypt(key: u128, block: u128) -> u128 {
    let mut key = key.to_be_bytes();
    let mut state = (block ^ u128::from_be_bytes(key)).to_be_bytes();
    let mut constant = 1;
    for round in 1..=10 {
        // The key of this round.
        let last = [key[13], key[14], key[15], key[12]];
        for (at, byte) in last.into_iter().enumerate() {
            key[at] ^= BOX[byte as usize];
        }
        key[0] ^= constant;
        constant = double(constant);
        for at in 4..16 {
            key[at] ^= key[at - 4];
        }
        // Substitutes and moves the rows.
        let before = state;
        for (at, byte) in state.iter_mut().enumerate() {
            *byte = BOX[before[(at + at % 4 * 4) % 16] as usize];
        }
        if round < 10 {
            for column in state.as_chunks_mut::<4>().0 {
                let [a, b, c, d] = *column;
                let all = a ^ b ^ c ^ d;
                *column = [
                    a ^ all ^ double(a ^ b),
                    b ^ all ^ double(b ^ c),
                    c ^ all ^ double(c ^ d),
                    d ^ all ^ double(d ^ a),
                ];
            }
        }
        for (byte, key) in state.iter_mut().zip(key) {
            *byte ^= key;
        }
    }
    u128::from_be_bytes(state)
}

/// AES-CMAC (RFC 4493).
pub fn sign(key: u128, message: &[u8]) -> u128 {
    let half = |number: u128| number << 1 ^ if number >> 127 != 0 { 0x87 } else { 0 };
    let first = half(encrypt(key, 0));
    let whole = !message.is_empty() && message.len().is_multiple_of(16);
    let split = match whole {
        true => message.len() - 16,
        false => message.len() / 16 * 16,
    };
    let (start, end) = message.split_at(split);
    let mut last = [0; 16];
    last[..end.len()].copy_from_slice(end);
    let last = match whole {
        true => u128::from_be_bytes(last) ^ first,
        false => {
            last[end.len()] = 0x80;
            u128::from_be_bytes(last) ^ half(first)
        }
    };
    let blocks = start.as_chunks().0.iter().copied().map(u128::from_be_bytes);
    blocks
        .chain([last])
        .fold(0, |sum, block| encrypt(key, sum ^ block))
}

/// One of the two that pair: whether its address is random, and the address.
pub type Side = (bool, Address);

fn write_side((is_random, address): Side) -> [u8; 7] {
    let [.., a, b, c, d, e, f] = address.to_be_bytes();
    [is_random.into(), a, b, c, d, e, f]
}

/// `c1`: what each side commits to before showing its number. `request` and `response` are the
/// messages with which the pairing started.
pub fn commit(
    key: u128,
    random: u128,
    (request, response): (&[u8; 7], &[u8; 7]),
    (ours, theirs): (Side, Side),
) -> u128 {
    let number = |message: &[u8; 7]| {
        let mut bytes = [0; 16];
        bytes[..7].copy_from_slice(message);
        u128::from_le_bytes(bytes)
    };
    let kinds = u128::from(theirs.0) << 8 | u128::from(ours.0);
    let first = number(response) << 72 | number(request) << 16 | kinds;
    let second = u128::from(ours.1) << 48 | u128::from(theirs.1);
    encrypt(key, encrypt(key, random ^ first) ^ second)
}

/// `s1`: the key until there is another.
pub fn short_term_key(key: u128, theirs: u128, ours: u128) -> u128 {
    encrypt(key, theirs << 64 | ours & u64::MAX as u128)
}

/// `ah`: whether an address that changes belongs to whoever has that key.
pub fn resolves(key: u128, address: Address) -> bool {
    // The two highest bits say that it is one of those.
    address >> 46 == 0b01
        && encrypt(key, u128::from(address >> 24)) & 0xFF_FFFF == u128::from(address & 0xFF_FFFF)
}

/// The horizontal half of a public key, from the highest byte.
pub type Half = [u8; 32];

/// `f4`.
pub fn commit_key(u: &Half, v: &Half, random: u128, bit: u8) -> u128 {
    sign(random, &Vec::new().put(u).put(v).put([bit]))
}

/// `f5`: the key that checks and the one that stays.
pub fn derive(shared: &Half, (ours, theirs): (u128, u128), (a, b): (Side, Side)) -> (u128, u128) {
    const SALT: u128 = 0x6C88_8391_AAF5_A538_6037_0BDB_5A60_83BE;
    let key = sign(SALT, shared);
    let give = |counter: u8| {
        let message = Vec::from([counter])
            .put(b"btle")
            .put(ours.to_be_bytes())
            .put(theirs.to_be_bytes())
            .put(write_side(a))
            .put(write_side(b))
            .put([1, 0]);
        sign(key, &message)
    };
    (give(0), give(1))
}

/// `f6`: what proves that both have arrived at the same key. `abilities` goes from the highest byte.
pub fn check(
    key: u128,
    (first, second, secret): (u128, u128, u128),
    abilities: [u8; 3],
    (a, b): (Side, Side),
) -> u128 {
    let message = Vec::new()
        .put(first.to_be_bytes())
        .put(second.to_be_bytes())
        .put(secret.to_be_bytes())
        .put(abilities)
        .put(write_side(a))
        .put(write_side(b));
    sign(key, &message)
}

/// `g2`: the six digits that both show.
pub fn compare(u: &Half, v: &Half, ours: u128, theirs: u128) -> u32 {
    let message = Vec::new().put(u).put(v).put(theirs.to_be_bytes());
    sign(ours, &message) as u32 % 1_000_000
}

#[cfg(test)]
mod tests {
    use super::*;

    /// That of FIPS 197 and those of RFC 4493.
    #[test]
    fn aes() {
        let key = 0x0001_0203_0405_0607_0809_0A0B_0C0D_0E0F;
        let block = 0x0011_2233_4455_6677_8899_AABB_CCDD_EEFF;
        assert_eq!(
            encrypt(key, block),
            0x69C4_E0D8_6A7B_0430_D8CD_B780_70B4_C55A
        );
        let key = 0x2B7E_1516_28AE_D2A6_ABF7_1588_09CF_4F3C;
        assert_eq!(sign(key, &[]), 0xBB1D_6929_E959_3728_7FA3_7D12_9B75_6746);
        let block = 0x6BC1_BEE2_2E40_9F96_E93D_7E11_7393_172A_u128.to_be_bytes();
        assert_eq!(sign(key, &block), 0x070A_16B4_6B4D_4144_F79B_DD9D_D04A_287C);
    }

    /// The examples of the specification (volume 3, part H, 2.2 and appendix D).
    #[test]
    fn examples() {
        let request = [0x01, 0x01, 0x00, 0x00, 0x10, 0x07, 0x07];
        let response = [0x02, 0x03, 0x00, 0x00, 0x08, 0x00, 0x05];
        let sides = ((true, 0xA1A2_A3A4_A5A6), (false, 0xB1B2_B3B4_B5B6));
        let random = 0x5783_D521_56AD_6F0E_6388_274E_C670_2EE0;
        assert_eq!(
            commit(0, random, (&request, &response), sides),
            0x1E1E_3FEF_8789_88EA_D2A7_4DC5_BEF1_3B86
        );
        let theirs = 0x000F_0E0D_0C0B_0A09_1122_3344_5566_7788;
        let ours = 0x0102_0304_0506_0708_99AA_BBCC_DDEE_FF00;
        assert_eq!(
            short_term_key(0, theirs, ours),
            0x9A1F_E1F0_E8B0_F49B_5B42_16AE_796D_A062
        );
        assert!(resolves(
            0xEC02_34A3_57C8_AD05_3410_10A6_0A39_7D9B,
            0x7081_940D_FBAA
        ));
        assert!(!resolves(
            0xEC02_34A3_57C8_AD05_3410_10A6_0A39_7D9B,
            0x7081_940D_FBAB
        ));

        let half = |text: &str| {
            let byte = |at: usize| u8::from_str_radix(&text[2 * at..][..2], 16).unwrap();
            core::array::from_fn::<u8, 32, _>(byte)
        };
        let u = half("20b003d2f297be2c5e2c83a7e9f9a5b9eff49111acf4fddbcc0301480e359de6");
        let v = half("55188b3d32f6bb9a900afcfbeed4e72a59cb9ac2f19d7cfb6b4fdd49f47fc5fd");
        let x = 0xD5CB_8454_D177_733E_FFFF_B2EC_712B_AEAB;
        assert_eq!(
            commit_key(&u, &v, x, 0),
            0xF2C9_16F1_07A9_BD1C_F1ED_A1BE_A974_872D
        );
        let y = 0xA6E8_E7CC_25A7_5F6E_2165_83F7_FF3D_C4CF;
        // The example gives the 32 bits; what is shown are its last six digits.
        assert_eq!(compare(&u, &v, x, y), 0x2F9E_D5BA % 1_000_000);

        let shared = half("ec0234a357c8ad05341010a60a397d9b99796b13b4f866f1868d34f373bfa698");
        let sides = ((false, 0x5612_3737_BFCE), (false, 0xA713_702D_CFC1));
        let (checks, stays) = derive(&shared, (x, y), sides);
        assert_eq!(checks, 0x2965_F176_A108_4A02_FD3F_6A20_CE63_6E20);
        assert_eq!(stays, 0x6986_7911_69D7_CD23_9805_22B5_9475_0A38);
        let secret = 0x12A3_343B_B453_BB54_08DA_42D2_0C2D_0FC8;
        assert_eq!(
            check(checks, (x, y, secret), [1, 1, 2], sides),
            0xE3C4_7398_9CD0_E8C5_D26C_0B09_DA95_8F61
        );
    }
}
