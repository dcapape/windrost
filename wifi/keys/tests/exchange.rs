//! Both sides, from the password to the keys.

use wifi_keys::Method;
use wifi_keys::handshake::{Agreed, Failure, Handshake, Install, Shared};
use wifi_keys::network::Network;
use wifi_keys::sae::{self, Keys, PasswordPoint, Sae, Way};

const OWN: [u8; 6] = [2, 0, 0, 0, 0, 1];
const NETWORK: [u8; 6] = [2, 0, 0, 0, 0, 9];
const NAME: &[u8] = b"casa";
const METHODS: [Method; 3] = [Method::Password, Method::PasswordSha256, Method::Sae];
/// The security elements do not have to make sense here: they are only compared.
const ANNOUNCED: [u8; 6] = [48, 4, 1, 0, 9, 9];
const ANNOUNCED_MORE: [u8; 3] = [244, 1, 0x20];
const ASKED: [u8; 6] = [48, 4, 1, 0, 7, 7];

fn random() -> impl FnMut(&mut [u8; 32]) -> bool {
    use std::hash::{BuildHasher, RandomState};
    |target| {
        for part in target.chunks_mut(8) {
            part.copy_from_slice(&RandomState::new().hash_one(0).to_ne_bytes());
        }
        true
    }
}

fn number() -> [u8; 32] {
    let mut bytes = [0; 32];
    random()(&mut bytes);
    bytes
}

fn group(number: u8, fill: u8) -> Shared {
    Shared {
        number,
        key: [fill; 16],
        signing: None,
        sequence: [fill, 0, 0, 0, 0, 0],
    }
}

fn start(method: Method, own: &[u8; 32], other: &[u8; 32]) -> (Handshake, Network) {
    let agreed = Agreed {
        method,
        main: *own,
        own: OWN,
        network: NETWORK,
        asked: ASKED.into(),
        announced: ANNOUNCED.into(),
        announced_more: Some(ANNOUNCED_MORE.into()),
    };
    let network = Network {
        method,
        main: *other,
        own: NETWORK,
        guest: OWN,
        nonce: number(),
        announced: [&ANNOUNCED[..], &ANNOUNCED_MORE].concat(),
        group: group(1, 0x11),
        management: (method == Method::Sae).then(|| group(4, 0x44)),
        counter: 0,
        asked: None,
        keys: None,
        is_done: false,
    };
    (Handshake::new(agreed, number()), network)
}

#[test]
fn four_messages() {
    for method in METHODS {
        let main = number();
        let (mut own, mut network) = start(method, &main, &main);
        let first = network.first();
        let second = own.receive(&first).unwrap();
        assert!(second.install.is_empty() && !second.is_ready);
        assert!(network.receive(&second.answer.unwrap()));
        assert_eq!(network.asked.as_deref(), Some(&ASKED[..]));
        let third = network.third().unwrap();
        let fourth = own.receive(&third).unwrap();
        assert!(fourth.is_ready);
        assert!(network.receive(&fourth.answer.unwrap()) && network.is_done);
        let mut expected = vec![
            Install::Pairwise(network.keys.unwrap().data),
            Install::Group(group(1, 0x11)),
        ];
        expected.extend(network.management.clone().map(Install::Management));
        assert_eq!(fourth.install, expected);

        // The same one again, as it is, says nothing.
        assert_eq!(own.receive(&third).unwrap(), Default::default());
        // If the network has not received the answer it repeats it with another number: it is
        // answered, but the card does not start to count again (what KRACK took advantage of).
        let again = own.receive(&network.third().unwrap()).unwrap();
        assert!(
            again.answer.is_some() && again.install.is_empty(),
            "{method:?}"
        );

        // Another shared key.
        let change = network.change(group(2, 0x22)).unwrap();
        let changed = own.receive(&change).unwrap();
        assert_eq!(changed.install, [Install::Group(group(2, 0x22))]);
        assert!(network.receive(&changed.answer.unwrap()));
        let again = network.change(group(2, 0x22)).unwrap();
        assert!(own.receive(&again).unwrap().install.is_empty());
    }
}

/// The key of everyone has to be of the kind that the network has announced.
#[test]
fn an_old_key_for_everyone() {
    const OLD: [u8; 8] = [48, 6, 1, 0, 0x00, 0x0F, 0xAC, 2];
    let main = number();
    let old_group = || Shared {
        signing: Some([0x99; 16]),
        ..group(1, 0x11)
    };
    for (announces_old, has_old) in [(true, true), (true, false), (false, true)] {
        let (_, mut network) = start(Method::Password, &main, &main);
        let announced = if announces_old { &OLD[..] } else { &ANNOUNCED };
        let agreed = Agreed {
            method: Method::Password,
            main,
            own: OWN,
            network: NETWORK,
            asked: ASKED.into(),
            announced: announced.into(),
            announced_more: None,
        };
        let mut own = Handshake::new(agreed, number());
        network.announced = announced.into();
        if has_old {
            network.group = old_group();
        }
        let second = own.receive(&network.first()).unwrap().answer.unwrap();
        assert!(network.receive(&second));
        let result = own.receive(&network.third().unwrap());
        if announces_old != has_old {
            assert_eq!(result, Err(Failure::Kind));
            continue;
        }
        let expected = [
            Install::Pairwise(network.keys.unwrap().data),
            Install::Group(old_group()),
        ];
        assert_eq!(result.unwrap().install, expected);
    }
}

#[test]
fn another_password() {
    let (mut own, mut network) = start(Method::Password, &[1; 32], &[2; 32]);
    let second = own.receive(&network.first()).unwrap().answer.unwrap();
    assert!(!network.receive(&second) && network.third().is_none());
}

/// Someone in the middle announces less than what there is.
#[test]
fn a_network_that_has_been_changed() {
    let main = number();
    for change in 0..2 {
        let (mut own, mut network) = start(Method::Sae, &main, &main);
        network.announced = match change {
            0 => ANNOUNCED.into(),
            _ => [&ASKED[..], &ANNOUNCED_MORE].concat(),
        };
        let second = own.receive(&network.first()).unwrap().answer.unwrap();
        assert!(network.receive(&second));
        let third = network.third().unwrap();
        assert_eq!(own.receive(&third), Err(Failure::Changed));
    }
}

#[test]
fn what_is_broken_is_ignored() {
    for method in METHODS {
        let main = number();
        let (mut own, mut network) = start(method, &main, &main);
        let second = own.receive(&network.first()).unwrap().answer.unwrap();
        assert!(network.receive(&second));
        let third = network.third().unwrap();
        for size in 0..third.len() {
            assert_eq!(own.receive(&third[..size]).unwrap(), Default::default());
        }
        // The version of the header is the only thing that is not looked at.
        for at in 4..third.len() {
            let mut wrong = third.clone();
            wrong[at] ^= 0x80;
            let outcome = own.receive(&wrong).unwrap();
            assert!(
                outcome.install.is_empty() && !outcome.is_ready,
                "{method:?} {at}"
            );
        }
        assert!(own.receive(&third).unwrap().is_ready);
    }
}

fn enter(way: Way, own: &[u8], other: &[u8], token: &[u8]) -> Result<Keys, sae::Failure> {
    let side = |password: &[u8], macs| {
        let point = PasswordPoint::new(password, b"", NAME);
        Sae::new(way, password, &point, macs, random()).unwrap()
    };
    let mut own = side(own, [OWN, NETWORK]);
    let mut other = side(other, [NETWORK, OWN]);
    let commit = own.commit(token);
    if token.is_empty() {
        other.receive_commit(&commit)?;
    } else {
        // The token goes before the numbers or after them.
        let has = commit.windows(token.len()).any(|part| part == token);
        assert!(has && commit.len() > 98);
        other.receive_commit(&own.commit(&[]))?;
    }
    own.receive_commit(&other.commit(&[]))?;
    let keys = own.receive_confirm(&other.confirm().unwrap())?;
    assert_eq!(other.receive_confirm(&own.confirm().unwrap()), Ok(keys));
    Ok(keys)
}

#[test]
fn wpa3() {
    for way in [Way::Loop, Way::Direct] {
        let one = enter(way, b"contrasena", b"contrasena", b"").unwrap();
        let other = enter(way, b"contrasena", b"contrasena", b"espera").unwrap();
        assert_ne!(one, other, "each connection has its own");
        let wrong = enter(way, b"contrasena", b"Contrasena", b"");
        assert_eq!(wrong, Err(sae::Failure::WrongPassword));
    }
}

#[test]
fn wrong_numbers_in_wpa3() {
    let point = PasswordPoint::new(b"clave", b"", NAME);
    let new = || Sae::new(Way::Direct, b"clave", &point, [OWN, NETWORK], random()).unwrap();
    let (mut own, other) = (new(), new());
    let right = other.commit(&[]);
    assert_eq!(
        own.receive_commit(&own.commit(&[])),
        Err(sae::Failure::Reflected)
    );
    assert_eq!(own.receive_commit(&[20, 0]), Err(sae::Failure::Group(20)));
    for size in 0..right.len() {
        assert_eq!(
            own.receive_commit(&right[..size]),
            Err(sae::Failure::Nonsense)
        );
    }
    let mut one = [0; 32];
    one[31] = 1;
    for scalar in [[0; 32], one, [0xFF; 32]] {
        let mut wrong = right.clone();
        wrong[2..34].copy_from_slice(&scalar);
        assert_eq!(own.receive_commit(&wrong), Err(sae::Failure::Nonsense));
    }
    // A point that is not on the curve.
    let mut wrong = right.clone();
    wrong[97] ^= 1;
    assert_eq!(own.receive_commit(&wrong), Err(sae::Failure::Nonsense));
    assert!(own.confirm().is_none());
    assert_eq!(own.receive_commit(&right), Ok(()));
    // Without a source of random numbers, nothing is done.
    let without = Sae::new(Way::Direct, b"clave", &point, [OWN, NETWORK], |_| false);
    assert!(without.is_none());
}
