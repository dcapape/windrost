//! What NTLM needs of a password: whoever comes in over the network does not send it, but an answer
//! that only who knows it can make (MS-NLMP, 3.3.2). Only `lsass.exe` has what it is made from,
//! which is as good as the password, so no other program is ever given it.

use alloc::string::String;
use alloc::vec::Vec;
use hmac::{Hmac, KeyInit, Mac};
use md4::{Digest, Md4};
use md5::Md5;

/// What signing and sealing start from, which both sides work out.
pub type Key = [u8; 16];

/// `NTOWF`: what a password leaves.
#[derive(Clone, PartialEq)]
pub struct Hash(pub(crate) [u8; 16]);

fn mac(key: &[u8], parts: &[&[u8]]) -> Hmac<Md5> {
    let new = Hmac::<Md5>::new_from_slice(key);
    // Any length is good for a key.
    let mut mac = new.unwrap_or_else(|_| unreachable!());
    parts.iter().for_each(|part| mac.update(part));
    mac
}

fn bytes(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// As Windows does, each letter on its own: one that turns into several is left as it is.
fn upper(text: &str) -> String {
    let one = |letter: char| {
        let mut all = letter.to_uppercase();
        match (all.next(), all.next()) {
            (Some(upper), None) => upper,
            _ => letter,
        }
    };
    text.chars().map(one).collect()
}

impl Hash {
    pub fn new(password: &str) -> Self {
        Self(Md4::digest(bytes(password)).into())
    }

    /// Checks an answer of the second version, which is the only one that is accepted. `user` and
    /// `domain` are as the other side wrote them, and `response` is its proof and what it has added.
    /// Gives the key if it is right.
    pub fn check(
        &self,
        user: &str,
        domain: &str,
        challenge: &[u8; 8],
        response: &[u8],
    ) -> Option<Key> {
        let (proof, added) = response.split_first_chunk::<16>()?;
        // At least up to the challenge of the other side.
        const LEAST: usize = 28;
        if added.len() < LEAST || added[..2] != [1, 1] {
            return None;
        }
        let name = [&bytes(&upper(user))[..], &bytes(domain)].concat();
        let own = mac(&self.0, &[&name]).finalize().into_bytes();
        // It takes the same however much of it is right.
        mac(&own, &[challenge, added]).verify_slice(proof).ok()?;
        Some(mac(&own, &[proof]).finalize().into_bytes().into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHALLENGE: [u8; 8] = [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF];

    /// The example of MS-NLMP, 4.2.4.
    fn response() -> Vec<u8> {
        let mut all = alloc::vec![
            0x68, 0xCD, 0x0A, 0xB8, 0x51, 0xE5, 0x1C, 0x96, 0xAA, 0xBC, 0x92, 0x7B, 0xEB, 0xEF,
            0x6A, 0x1C, 1, 1, 0, 0, 0, 0, 0, 0,
        ];
        all.extend([0; 8]);
        all.extend([0xAA; 8]);
        all.extend([0; 4]);
        for (kind, text) in [(2_u16, "Domain"), (1, "Server")] {
            all.extend(kind.to_le_bytes());
            all.extend((text.len() as u16 * 2).to_le_bytes());
            all.extend(bytes(text));
        }
        all.extend([0; 8]);
        all
    }

    #[test]
    fn example_of_the_document() {
        let hash = Hash::new("Password");
        let expected = [
            0xA4, 0xF4, 0x9C, 0x40, 0x65, 0x10, 0xBD, 0xCA, 0xB6, 0x82, 0x4E, 0xE7, 0xC3, 0x0F,
            0xD8, 0x52,
        ];
        assert_eq!(hash.0, expected);
        let key = hash.check("User", "Domain", &CHALLENGE, &response());
        let expected = [
            0x8D, 0xE4, 0x0C, 0xCA, 0xDB, 0xC1, 0x4A, 0x82, 0xF1, 0x5C, 0xB0, 0xAD, 0x0D, 0xE9,
            0x5C, 0xA3,
        ];
        assert_eq!(key, Some(expected));
        // The name does not distinguish case, and the domain does.
        assert_eq!(hash.check("uSER", "Domain", &CHALLENGE, &response()), key);
        assert_eq!(hash.check("User", "DOMAIN", &CHALLENGE, &response()), None);
    }

    #[test]
    fn wrong_ones() {
        let (hash, good) = (Hash::new("Password"), response());
        let other = Hash::new("password");
        assert_eq!(other.check("User", "Domain", &CHALLENGE, &good), None);
        assert_eq!(hash.check("User", "Domain", &[0; 8], &good), None);
        for size in 0..good.len() {
            let cut = &good[..size];
            assert_eq!(hash.check("User", "Domain", &CHALLENGE, cut), None);
        }
        // An answer of the first version.
        assert_eq!(hash.check("User", "Domain", &CHALLENGE, &[0; 24]), None);
    }
}
