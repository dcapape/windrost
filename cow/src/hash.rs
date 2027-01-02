//! The checksums of both.

/// CRC-32C, as iSCSI has it, which is that of Btrfs.
pub fn crc32c(data: &[u8]) -> u32 {
    const TABLES: [[u32; 256]; 8] = tables();
    let mut crc = u32::MAX;
    let (words, rest) = data.as_chunks::<8>();
    for word in words {
        let word = u64::from_le_bytes(*word) ^ u64::from(crc);
        crc = (0..8).fold(0, |crc, at| {
            crc ^ TABLES[7 - at][(word >> (at * 8)) as usize & 0xFF]
        });
    }
    for &byte in rest {
        crc = crc >> 8 ^ TABLES[0][(crc as u8 ^ byte) as usize];
    }
    !crc
}

const fn tables() -> [[u32; 256]; 8] {
    let mut tables = [[0; 256]; 8];
    let mut byte = 0;
    while byte < 256 {
        let (mut crc, mut bit) = (byte as u32, 0);
        while bit < 8 {
            crc = crc >> 1 ^ (0x82F6_3B78 & 0_u32.wrapping_sub(crc & 1));
            bit += 1;
        }
        tables[0][byte] = crc;
        byte += 1;
    }
    let mut table = 1;
    while table < 8 {
        let mut byte = 0;
        while byte < 256 {
            let before = tables[table - 1][byte];
            tables[table][byte] = before >> 8 ^ tables[0][(before & 0xFF) as usize];
            byte += 1;
        }
        table += 1;
    }
    tables
}

/// XXH64, without a seed.
pub fn xxh64(data: &[u8]) -> u64 {
    const P1: u64 = 0x9E37_79B1_85EB_CA87;
    const P2: u64 = 0xC2B2_AE3D_27D4_EB4F;
    const P3: u64 = 0x1656_67B1_9E37_79F9;
    const P4: u64 = 0x85EB_CA77_C2B2_AE63;
    const P5: u64 = 0x27D4_EB2F_1656_67C5;
    let round = |sum: u64, word: u64| {
        let sum = sum.wrapping_add(word.wrapping_mul(P2));
        sum.rotate_left(31).wrapping_mul(P1)
    };
    let (blocks, mut rest) = data.as_chunks::<32>();
    let mut hash = P5;
    if !blocks.is_empty() {
        let mut sums = [P1.wrapping_add(P2), P2, 0, 0_u64.wrapping_sub(P1)];
        for block in blocks {
            for (sum, word) in sums.iter_mut().zip(block.as_chunks().0) {
                *sum = round(*sum, u64::from_le_bytes(*word));
            }
        }
        let turns = [1, 7, 12, 18];
        let parts = sums.iter().zip(turns).map(|(sum, by)| sum.rotate_left(by));
        hash = parts.fold(0, u64::wrapping_add);
        for sum in sums {
            hash = (hash ^ round(0, sum)).wrapping_mul(P1).wrapping_add(P4);
        }
    }
    hash = hash.wrapping_add(data.len() as u64);
    while let Some((word, more)) = rest.split_first_chunk() {
        hash ^= round(0, u64::from_le_bytes(*word));
        hash = hash.rotate_left(27).wrapping_mul(P1).wrapping_add(P4);
        rest = more;
    }
    if let Some((word, more)) = rest.split_first_chunk() {
        hash ^= u64::from(u32::from_le_bytes(*word)).wrapping_mul(P1);
        hash = hash.rotate_left(23).wrapping_mul(P2).wrapping_add(P3);
        rest = more;
    }
    for &byte in rest {
        hash ^= u64::from(byte).wrapping_mul(P5);
        hash = hash.rotate_left(11).wrapping_mul(P1);
    }
    hash = (hash ^ hash >> 33).wrapping_mul(P2);
    hash = (hash ^ hash >> 29).wrapping_mul(P3);
    hash ^ hash >> 32
}

/// The bits after the point of the root of a prime: square or cube, as `POWER` says. SHA-2 gets its
/// numbers from there.
const fn root(prime: u64, power: u32) -> u64 {
    // The largest number whose power is not over the prime, with 64 bits after the point. In 256 bits.
    let (mut value, mut bit) = (0_u128, 1_u128 << 68);
    while bit != 0 {
        let next = value | bit;
        if fits(next, prime, power) {
            value = next;
        }
        bit >>= 1;
    }
    value as u64
}

const fn multiply(a: [u64; 5], b: u128) -> [u64; 5] {
    let parts = [b as u64, (b >> 64) as u64];
    let mut result = [0_u64; 5];
    let mut j = 0;
    while j < 2 {
        let (mut carry, mut i) = (0_u128, 0);
        while i + j < 5 {
            let sum = a[i] as u128 * parts[j] as u128 + result[i + j] as u128 + carry;
            result[i + j] = sum as u64;
            carry = sum >> 64;
            i += 1;
        }
        j += 1;
    }
    result
}

const fn fits(value: u128, prime: u64, power: u32) -> bool {
    let mut result = [1, 0, 0, 0, 0];
    let mut times = 0;
    while times < power {
        result = multiply(result, value);
        times += 1;
    }
    // Each factor has 64 bits after the point.
    let whole = result[power as usize] as u128 | (result[power as usize + 1] as u128) << 64;
    whole < prime as u128
}

const fn roots<const N: usize>(power: u32) -> [u64; N] {
    let mut numbers = [0; N];
    let (mut at, mut next) = (0, 2);
    while at < N {
        let (mut divisor, mut is_prime) = (2, true);
        while divisor * divisor <= next {
            is_prime &= next % divisor != 0;
            divisor += 1;
        }
        if is_prime {
            numbers[at] = root(next, power);
            at += 1;
        }
        next += 1;
    }
    numbers
}

static CUBES: [u64; 80] = roots(3);
const SQUARES: [u64; 8] = roots(2);

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state = SQUARES.map(|number| (number >> 32) as u32);
    let (blocks, rest) = data.as_chunks::<64>();
    blocks
        .iter()
        .for_each(|block| sha256_block(&mut state, block));
    let mut last = [0; 128];
    last[..rest.len()].copy_from_slice(rest);
    last[rest.len()] = 0x80;
    let end = if rest.len() < 56 { 64 } else { 128 };
    last[end - 8..end].copy_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    for block in last[..end].as_chunks().0 {
        sha256_block(&mut state, block);
    }
    let mut digest = [0; 32];
    for (out, word) in digest.as_chunks_mut().0.iter_mut().zip(state) {
        *out = word.to_be_bytes();
    }
    digest
}

fn sha256_block(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut words = [0; 64];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks().0) {
        *word = u32::from_be_bytes(*bytes);
    }
    for at in 16..64 {
        let (a, b): (u32, u32) = (words[at - 15], words[at - 2]);
        let a = a.rotate_right(7) ^ a.rotate_right(18) ^ a >> 3;
        let b = b.rotate_right(17) ^ b.rotate_right(19) ^ b >> 10;
        let sum = a.wrapping_add(b).wrapping_add(words[at - 16]);
        words[at] = sum.wrapping_add(words[at - 7]);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (word, key) in words.into_iter().zip(&CUBES) {
        let first = (e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25))
            .wrapping_add(e & f ^ !e & g)
            .wrapping_add(h)
            .wrapping_add((key >> 32) as u32)
            .wrapping_add(word);
        let second = (a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22))
            .wrapping_add(a & b ^ a & c ^ b & c);
        (h, g, f, e) = (g, f, e, d.wrapping_add(first));
        (d, c, b, a) = (c, b, a, first.wrapping_add(second));
    }
    for (old, new) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *old = old.wrapping_add(new);
    }
}

/// SHA-512 cut to 256 bits, with the initial numbers of its own that the standard gives it.
pub fn sha512_256(data: &[u8]) -> [u8; 32] {
    let digest = sha512_from(sha512_256_start(), data);
    *digest.first_chunk().expect("it has 64")
}

pub fn sha512(data: &[u8]) -> [u8; 64] {
    sha512_from(SQUARES, data)
}

fn sha512_256_start() -> [u64; 8] {
    let digest = sha512_from(
        SQUARES.map(|number| number ^ 0xA5A5_A5A5_A5A5_A5A5),
        b"SHA-512/256",
    );
    let mut start = [0; 8];
    for (number, bytes) in start.iter_mut().zip(digest.as_chunks().0) {
        *number = u64::from_be_bytes(*bytes);
    }
    start
}

fn sha512_from(mut state: [u64; 8], data: &[u8]) -> [u8; 64] {
    let (blocks, rest) = data.as_chunks::<128>();
    blocks
        .iter()
        .for_each(|block| sha512_block(&mut state, block));
    let mut last = [0; 256];
    last[..rest.len()].copy_from_slice(rest);
    last[rest.len()] = 0x80;
    let end = if rest.len() < 112 { 128 } else { 256 };
    last[end - 16..end].copy_from_slice(&(data.len() as u128 * 8).to_be_bytes());
    for block in last[..end].as_chunks().0 {
        sha512_block(&mut state, block);
    }
    let mut digest = [0; 64];
    for (out, word) in digest.as_chunks_mut().0.iter_mut().zip(state) {
        *out = word.to_be_bytes();
    }
    digest
}

fn sha512_block(state: &mut [u64; 8], block: &[u8; 128]) {
    let mut words = [0; 80];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks().0) {
        *word = u64::from_be_bytes(*bytes);
    }
    for at in 16..80 {
        let (a, b): (u64, u64) = (words[at - 15], words[at - 2]);
        let a = a.rotate_right(1) ^ a.rotate_right(8) ^ a >> 7;
        let b = b.rotate_right(19) ^ b.rotate_right(61) ^ b >> 6;
        let sum = a.wrapping_add(b).wrapping_add(words[at - 16]);
        words[at] = sum.wrapping_add(words[at - 7]);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (word, key) in words.into_iter().zip(&CUBES) {
        let first = (e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41))
            .wrapping_add(e & f ^ !e & g)
            .wrapping_add(h)
            .wrapping_add(*key)
            .wrapping_add(word);
        let second = (a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39))
            .wrapping_add(a & b ^ a & c ^ b & c);
        (h, g, f, e) = (g, f, e, d.wrapping_add(first));
        (d, c, b, a) = (c, b, a, first.wrapping_add(second));
    }
    for (old, new) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *old = old.wrapping_add(new);
    }
}

/// BLAKE2b of 256 bits, without a key.
pub fn blake2b(data: &[u8]) -> [u8; 32] {
    let mut state = SQUARES;
    state[0] ^= 0x0101_0020;
    let mut count = 0_u128;
    let mut rest = data;
    // The last block is another one, also when it is whole.
    while let Some((block, more)) = rest.split_first_chunk::<128>()
        && !more.is_empty()
    {
        count += 128;
        blake2b_block(&mut state, block, count, false);
        rest = more;
    }
    let mut last = [0; 128];
    last[..rest.len()].copy_from_slice(rest);
    blake2b_block(&mut state, &last, data.len() as u128, true);
    let mut digest = [0; 32];
    for (out, word) in digest.as_chunks_mut().0.iter_mut().zip(state) {
        *out = word.to_le_bytes();
    }
    digest
}

fn blake2b_block(state: &mut [u64; 8], block: &[u8; 128], count: u128, is_last: bool) {
    const ORDER: [[u8; 16]; 10] = [
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
        [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
        [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
        [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
        [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
        [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
        [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
        [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
        [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    ];
    const MIXES: [[usize; 4]; 8] = [
        [0, 4, 8, 12],
        [1, 5, 9, 13],
        [2, 6, 10, 14],
        [3, 7, 11, 15],
        [0, 5, 10, 15],
        [1, 6, 11, 12],
        [2, 7, 8, 13],
        [3, 4, 9, 14],
    ];
    let mut words = [0; 16];
    for (word, bytes) in words.iter_mut().zip(block.as_chunks().0) {
        *word = u64::from_le_bytes(*bytes);
    }
    let mut v = [0_u64; 16];
    v[..8].copy_from_slice(state);
    v[8..].copy_from_slice(&SQUARES);
    v[12] ^= count as u64;
    v[13] ^= (count >> 64) as u64;
    if is_last {
        v[14] = !v[14];
    }
    for round in 0..12 {
        let order = &ORDER[round % 10];
        for (mix, [a, b, c, d]) in MIXES.into_iter().enumerate() {
            let word = |at: usize| words[usize::from(order[mix * 2 + at])];
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(word(0));
            v[d] = (v[d] ^ v[a]).rotate_right(32);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(24);
            v[a] = v[a].wrapping_add(v[b]).wrapping_add(word(1));
            v[d] = (v[d] ^ v[a]).rotate_right(16);
            v[c] = v[c].wrapping_add(v[d]);
            v[b] = (v[b] ^ v[c]).rotate_right(63);
        }
    }
    for (at, old) in state.iter_mut().enumerate() {
        *old ^= v[at] ^ v[at + 8];
    }
}

pub fn fletcher4(data: &[u8]) -> [u64; 4] {
    let mut sums = [0_u64; 4];
    for word in data.as_chunks().0 {
        sums[0] = sums[0].wrapping_add(u32::from_le_bytes(*word).into());
        sums[1] = sums[1].wrapping_add(sums[0]);
        sums[2] = sums[2].wrapping_add(sums[1]);
        sums[3] = sums[3].wrapping_add(sums[2]);
    }
    sums
}

pub fn fletcher2(data: &[u8]) -> [u64; 4] {
    let mut sums = [0_u64; 4];
    for pair in data.as_chunks::<16>().0 {
        for (at, word) in pair.as_chunks().0.iter().enumerate() {
            sums[at] = sums[at].wrapping_add(u64::from_le_bytes(*word));
            sums[at + 2] = sums[at + 2].wrapping_add(sums[at]);
        }
    }
    sums
}
