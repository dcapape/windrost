//! SAE, the way in of WPA3 (12.4): both sides show that they know the password without anyone who
//! listens being able to try others later. Only with group 19, the P-256 curve, which every network
//! has to have.

use crate::Mac;
use crate::crypto::{expand_sha256, same, sha256};
use alloc::vec::Vec;
use hash2curve::MapToCurve;
use p256::elliptic_curve::PrimeField;
use p256::elliptic_curve::group::Group as _;
use p256::elliptic_curve::ops::Reduce;
use p256::elliptic_curve::point::DecompressPoint;
use p256::elliptic_curve::sec1::{FromSec1Point, ToSec1Point};
use p256::elliptic_curve::subtle::{Choice, ConditionallySelectable, CtOption};
use p256::{AffinePoint, FieldBytes, NistP256, ProjectivePoint, Scalar, Sec1Point};

pub const GROUP: u16 = 19;
/// The scalar and the point.
const COMMIT: usize = 32 + 64;

/// How the point that comes from the password is found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// Trying until one is on the curve, as the first WPA3 networks do.
    Loop,
    /// Directly. It is the one that has to be used if the network says that it knows it.
    Direct,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Failure {
    /// The message is not one of these, or its numbers are not valid.
    Nonsense,
    /// The network wants another curve.
    Group(u16),
    /// Its own message has come back.
    Reflected,
    /// The other one does not have the same password.
    WrongPassword,
}

/// The point of a password in a network, which is the same for everyone. It is worth keeping.
#[derive(Clone, Copy)]
pub struct PasswordPoint(ProjectivePoint);

impl PasswordPoint {
    pub fn new(password: &[u8], identifier: &[u8], name: &[u8]) -> Self {
        let seed = sha256(name, &[password, identifier]);
        let part = |label: &str| {
            // HKDF-Expand, of 48 bytes.
            let first = sha256(&seed, &[label.as_bytes(), &[1]]);
            let second = sha256(&seed, &[&first, label.as_bytes(), &[2]]);
            let mut value = [0; 48];
            value[..32].copy_from_slice(&first);
            value[32..].copy_from_slice(&second[..16]);
            let element = <NistP256 as MapToCurve>::FieldElement::reduce(&value.into());
            NistP256::map_to_curve(element)
        };
        Self(part("SAE Hash to Element u1 P1") + part("SAE Hash to Element u2 P2"))
    }

    /// The one between two cards.
    fn between(&self, one: Mac, other: Mac) -> ProjectivePoint {
        let value = sha256(&[0; 32], &[&one.max(other), &one.min(other)]);
        self.0 * less_one(value)
    }

    #[doc(hidden)]
    pub fn bytes(&self) -> [u8; 64] {
        bytes(&self.0)
    }
}

/// `value mod (r - 1) + 1`, with `r` the order of the curve.
fn less_one(value: [u8; 32]) -> Scalar {
    // Since `value` is less than twice `r - 1`, it is enough to take it away once.
    let one = Scalar::ONE;
    let largest = -one;
    let number = u256(value);
    let limit = u256(largest.to_repr().into());
    let rest = match number >= limit {
        true => subtract(number, limit),
        false => number,
    };
    let rest = Option::<Scalar>::from(Scalar::from_repr(from_u256(rest).into()));
    rest.expect("it is less than the order") + one
}

fn u256(bytes: [u8; 32]) -> (u128, u128) {
    let half = |at: usize| u128::from_be_bytes(bytes[at..at + 16].try_into().expect("it fits"));
    (half(0), half(16))
}

fn from_u256((high, low): (u128, u128)) -> [u8; 32] {
    let mut bytes = [0; 32];
    bytes[..16].copy_from_slice(&high.to_be_bytes());
    bytes[16..].copy_from_slice(&low.to_be_bytes());
    bytes
}

fn subtract(a: (u128, u128), b: (u128, u128)) -> (u128, u128) {
    let (low, borrows) = a.1.overflowing_sub(b.1);
    (a.0 - b.0 - u128::from(borrows), low)
}

/// Always tries the same number of times, so that the time it takes says nothing of the password.
fn try_points(password: &[u8], one: Mac, other: Mac) -> Option<ProjectivePoint> {
    const TRIES: u8 = 40;
    let mut key = [0; 12];
    key[..6].copy_from_slice(&one.max(other));
    key[6..].copy_from_slice(&one.min(other));
    let mut found = CtOption::new(AffinePoint::GENERATOR, Choice::from(0));
    for count in 1..=TRIES {
        let seed = sha256(&key, &[password, &[count]]);
        let mut x = [0; 32];
        // The prime of the curve.
        const PRIME: [u8; 32] = [
            0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF,
            0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        ];
        expand_sha256(&seed, "SAE Hunting and Pecking", &PRIME, &mut x);
        let is_odd = Choice::from(seed[31] & 1);
        let point = AffinePoint::decompress(&FieldBytes::from(x), is_odd);
        let is_first = point.is_some() & !found.is_some();
        let point = point.unwrap_or(AffinePoint::GENERATOR);
        let known = found.unwrap_or(AffinePoint::GENERATOR);
        found = CtOption::new(
            AffinePoint::conditional_select(&known, &point, is_first),
            found.is_some() | is_first,
        );
    }
    Option::<AffinePoint>::from(found).map(Into::into)
}

/// The two coordinates, one after the other.
fn bytes(point: &ProjectivePoint) -> [u8; 64] {
    let whole = point.to_affine().to_sec1_point(false);
    let mut bytes = [0; 64];
    // The first one says that they are not compressed.
    bytes.copy_from_slice(&whole.as_bytes()[1..]);
    bytes
}

fn point(bytes: &[u8]) -> Option<ProjectivePoint> {
    let mut whole = [4; 65];
    whole[1..].copy_from_slice(bytes);
    let whole = Sec1Point::from_bytes(whole).ok()?;
    let point: Option<AffinePoint> = AffinePoint::from_sec1_point(&whole).into();
    point.map(Into::into)
}

/// What comes out of it if everything goes well.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Keys {
    /// The main one, from which those of each connection come.
    pub main: [u8; 32],
    /// What it is known by.
    pub id: [u8; 16],
}

pub struct Sae {
    pub way: Way,
    password: ProjectivePoint,
    secret: Scalar,
    scalar: Scalar,
    commit: [u8; COMMIT],
    peer: Option<Peer>,
    count: u16,
}

struct Peer {
    commit: [u8; COMMIT],
    confirm: [u8; 32],
    keys: Keys,
}

impl Sae {
    /// `random` gives bytes that nobody can guess. `None` if it does not have them.
    pub fn new(
        way: Way,
        password: &[u8],
        known: &PasswordPoint,
        [own, peer]: [Mac; 2],
        mut random: impl FnMut(&mut [u8; 32]) -> bool,
    ) -> Option<Self> {
        let password = match way {
            Way::Loop => try_points(password, own, peer)?,
            Way::Direct => known.between(own, peer),
        };
        // A good source gives one that is worth it the first time, or almost.
        for _ in 0..16 {
            let mut number = || {
                let mut bytes = [0; 32];
                let is_there = random(&mut bytes);
                is_there.then(|| Option::<Scalar>::from(Scalar::from_repr(bytes.into())))
            };
            let (Some(secret), Some(mask)) = (number()?, number()?) else {
                continue;
            };
            let is_small = |scalar: Scalar| scalar == Scalar::ZERO || scalar == Scalar::ONE;
            if !is_small(secret) && !is_small(mask) && !is_small(secret + mask) {
                return Some(Self::with(way, password, secret, mask));
            }
        }
        None
    }

    fn with(way: Way, password: ProjectivePoint, secret: Scalar, mask: Scalar) -> Self {
        let scalar = secret + mask;
        let mut commit = [0; COMMIT];
        commit[..32].copy_from_slice(&scalar.to_repr());
        commit[32..].copy_from_slice(&bytes(&-(password * mask)));
        Self {
            way,
            password,
            secret,
            scalar,
            commit,
            peer: None,
            count: 0,
        }
    }

    /// The first message. The `token` is what a busy network asks to be told again.
    pub fn commit(&self, token: &[u8]) -> Vec<u8> {
        let mut message = Vec::from(GROUP.to_le_bytes());
        if self.way == Way::Loop {
            message.extend(token);
        }
        message.extend(self.commit);
        if self.way == Way::Direct && !token.is_empty() {
            const EXTENDED: u8 = 255;
            const TOKEN: u8 = 93;
            message.extend([EXTENDED, token.len() as u8 + 1, TOKEN]);
            message.extend(token);
        }
        message
    }

    /// The other one's first message.
    pub fn receive_commit(&mut self, message: &[u8]) -> Result<(), Failure> {
        let (group, rest) = message.split_first_chunk().ok_or(Failure::Nonsense)?;
        let group = u16::from_le_bytes(*group);
        if group != GROUP {
            return Err(Failure::Group(group));
        }
        let (commit, _) = rest
            .split_first_chunk::<COMMIT>()
            .ok_or(Failure::Nonsense)?;
        if *commit == self.commit {
            return Err(Failure::Reflected);
        }
        let (scalar, element) = commit.split_at(32);
        let repr = FieldBytes::try_from(scalar).map_err(|_| Failure::Nonsense)?;
        let scalar: Option<Scalar> = Scalar::from_repr(repr).into();
        let scalar = scalar.filter(|&scalar| scalar != Scalar::ZERO && scalar != Scalar::ONE);
        let scalar = scalar.ok_or(Failure::Nonsense)?;
        let element = point(element).ok_or(Failure::Nonsense)?;
        let shared = (self.password * scalar + element) * self.secret;
        if shared.is_identity().into() {
            return Err(Failure::Nonsense);
        }
        let seed = sha256(&[0; 32], &[&bytes(&shared)[..32]]);
        let both: [u8; 32] = (self.scalar + scalar).to_repr().into();
        let mut keys = [0; 64];
        expand_sha256(&seed, "SAE KCK and PMK", &both, &mut keys);
        let (confirm, main) = keys.split_at(32);
        self.peer = Some(Peer {
            commit: *commit,
            confirm: confirm.try_into().expect("it is half"),
            keys: Keys {
                main: main.try_into().expect("and the other half"),
                id: both[..16].try_into().expect("it fits"),
            },
        });
        Ok(())
    }

    /// The second message, once the other one's first has arrived.
    pub fn confirm(&mut self) -> Option<Vec<u8>> {
        let peer = self.peer.as_ref()?;
        self.count = self.count.saturating_add(1);
        let count = self.count.to_le_bytes();
        let mut message = Vec::from(count);
        message.extend(sha256(&peer.confirm, &[&count, &self.commit, &peer.commit]));
        Some(message)
    }

    /// The other one's second message. If it fits, they both have the same password.
    pub fn receive_confirm(&self, message: &[u8]) -> Result<Keys, Failure> {
        let peer = self.peer.as_ref().ok_or(Failure::Nonsense)?;
        let (count, proof) = message.split_first_chunk::<2>().ok_or(Failure::Nonsense)?;
        let proof = proof.get(..32).ok_or(Failure::Nonsense)?;
        let expected = sha256(&peer.confirm, &[count, &peer.commit, &self.commit]);
        match same(proof, &expected) {
            true => Ok(peer.keys),
            false => Err(Failure::WrongPassword),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex<const N: usize>(text: &str) -> [u8; N] {
        let byte = |at: usize| u8::from_str_radix(&text[2 * at..2 * at + 2], 16).unwrap();
        core::array::from_fn(byte)
    }

    /// IEEE 802.11-2020, J.10.
    #[test]
    fn points_of_the_standard() {
        let (one, other) = (hex("4d3f2fffe387"), hex("a5d8aa958e3c"));
        let point = try_points(b"mekmitasdigoat", one, other).unwrap();
        let expected = hex::<64>(concat!(
            "da6eb7b06a1ac5624974f90afdd6a8e9d5722634cf987c34defc91a9874e5658",
            "f4fefd130bd5be08fe68af3e4a290272ec065fd3671f3c25bf8ec419ddc9b822"
        ));
        assert_eq!(bytes(&point), expected);

        let point = PasswordPoint::new(b"mekmitasdigoat", b"psk4internet", b"byteme");
        let expected = hex::<64>(concat!(
            "b6e38c98750c684b5d17c3d8c9a4100b39931279187ca6cced5f37ef46ddfa97",
            "5687e972e50f73e3898861e7edad21bea7d5f622df88243bb804920ae8e647fa"
        ));
        assert_eq!(point.bytes(), expected);
        let expected = hex::<64>(concat!(
            "c93049b9e64000f848201649e999f2b5c22dea69b5632c9df4d633b8aa1f6c1e",
            "73634e94b53d82e7383a8d258199d9dc1a5ee8269d060382ccbf33e614ff59a0"
        ));
        let between = point.between(hex("00095b66ec1e"), hex("000b6bd90246"));
        assert_eq!(bytes(&between), expected);
    }

    /// IEEE 802.11-18/1104r0, "New Test Vectors for SAE".
    #[test]
    fn whole_exchange_of_the_standard() {
        let scalar = |text: &str| Scalar::from_repr(hex::<32>(text).into()).unwrap();
        let macs = [hex("827b919dd4b9"), hex("1eec49ea6488")];
        let password = try_points(b"mekmitasdigoatpsk4internet", macs[0], macs[1]).unwrap();
        // Only the secret and the sum of both numbers are published.
        let start = |secret: &str, sum: &str| {
            let secret = scalar(secret);
            Sae::with(Way::Loop, password, secret, scalar(sum) - secret)
        };
        let mut a = start(
            "a906f61e4d3a5d4eb2965ff34cf917dd044445c878c17ca5d5b93786da9f83cf",
            "eb3bab1964e4a0ab05925ddf3339519138bc65d6cdc0f813dd6fd4344eb4bfe4",
        );
        let mut b = start(
            "a47d07bbd3d1b618b325dfde02413a450a90fd1ee1ac35f4d3856cc9cb77128c",
            "5564f045b2ea1e566cf1dd741f70d9be35d2df5b9a5502946ee03cf8dae27e1e",
        );
        let (first, second) = (a.commit(&[]), b.commit(&[]));
        let element = hex::<64>(concat!(
            "4b5c21597658f4e3eddfb4b99f25b4d6540f32ff1fd5c530c60a794448610bc6",
            "de3d92bdbbd47d935980ca6cf8988ab6630be6764c885ceb9793970f695217ee"
        ));
        assert_eq!(first[34..], element);
        let element = hex::<64>(concat!(
            "05b8430eb7a99e24877ce69baf3dc580e309633d6b385f83ee1c3ec3591f1a53",
            "93c06e805ddceb2fde50930dd7cfebb987c6ff9666af164eb5184d8e6662ed6a"
        ));
        assert_eq!(second[34..], element);
        a.receive_commit(&second).unwrap();
        b.receive_commit(&first).unwrap();
        let (first, second) = (a.confirm().unwrap(), b.confirm().unwrap());
        let proof = "12d9d5c78c500526d36c41dbc56aedf2914cedddd7cad4a58c48f83dbde9fc77";
        assert_eq!(
            (&first[..2], &first[2..]),
            (&[1, 0][..], &hex::<32>(proof)[..])
        );
        let proof = "02871cf906898b8060ec184143be77b8c08a8019b13eb6d0aef0d8383dfac2fd";
        assert_eq!(second[2..], hex::<32>(proof));
        let keys = Keys {
            main: hex("7aead86fba4c3221fc437f5f14d70d854ea5d5aac1690116793081eda4d557c5"),
            id: hex("40a09b6017cebf0072843b5352aa2b4f"),
        };
        assert_eq!(a.receive_confirm(&second), Ok(keys));
        assert_eq!(b.receive_confirm(&first), Ok(keys));
    }

    #[test]
    fn numbers_around_the_order() {
        let order = "ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551";
        let mut below = hex::<32>(order);
        below[31] -= 1;
        assert_eq!(less_one(below), Scalar::ONE);
        assert_eq!(less_one(hex(order)), Scalar::from(2u64));
        assert_eq!(less_one([0; 32]), Scalar::ONE);
        below[31] -= 1;
        assert_eq!(less_one(below), -Scalar::ONE);
    }
}
