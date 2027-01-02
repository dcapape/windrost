//! What goes between the kernel and the drivers arrives as it was.

use wifi::apart::*;
use wifi::security::{Kind, Method, Skills};
use wifi::station::{Action, Heard, Key, KeyKind, Network};
use wifi::wire::Report;
use wifi::{Band, Channel};

fn actions() -> Vec<Action> {
    let kinds = [
        Kind::Open,
        Kind::Password(Method::Password),
        Kind::Password(Method::PasswordSha256),
        Kind::Password(Method::Sae),
        Kind::Enhanced,
        Kind::Company,
        Kind::Old,
        Kind::Unknown,
    ];
    let bands = [Band::Two, Band::Five, Band::Six];
    let joins = kinds.into_iter().enumerate().map(|(at, kind)| {
        Action::Join(Network {
            mac: [1, 2, 3, 4, 5, at as u8],
            name: b"a network".to_vec(),
            channel: Channel {
                band: bands[at % 3],
                number: 149,
            },
            signal: -71,
            kind,
            abilities: 0x1234,
            interval: 100,
            elements: vec![7; 700],
            seen: u64::MAX - 5,
        })
    });
    let keys = [KeyKind::Pairwise, KeyKind::Group, KeyKind::Management];
    let installs = keys.into_iter().zip([None, Some([9; 16]), None]);
    let installs = installs.map(|(kind, signing)| {
        Action::Install(Key {
            kind,
            number: 4,
            key: [8; 16],
            signing,
            sequence: [1, 2, 3, 4, 5, 6],
        })
    });
    let others = [
        Action::Scan(Vec::new()),
        Action::Scan(b"hidden".to_vec()),
        Action::Send {
            frame: vec![3; 70_000],
            is_protected: true,
        },
        Action::Enter {
            number: 2007,
            elements: vec![1, 2, 3],
            has_priorities: true,
        },
        Action::Leave,
    ];
    others.into_iter().chain(joins).chain(installs).collect()
}

#[test]
fn actions_arrive_as_they_were() {
    for action in actions() {
        let written = write_action(&action);
        assert_eq!(read_action(&written).as_ref(), Some(&action));
    }
}

#[test]
fn what_is_cut_or_has_something_else_is_not_read() {
    for action in actions() {
        let mut written = write_action(&action);
        for size in (0..written.len()).take(900) {
            assert_eq!(read_action(&written[..size]), None);
        }
        written.push(0);
        assert_eq!(read_action(&written), None);
    }
    assert_eq!(read_action(&[200]), None);
    assert!(read_report(&[200]).is_none() && read_report(&[]).is_none());
}

#[test]
fn reports_arrive_as_they_were() {
    let heard = Heard {
        channel: Channel {
            band: Band::Six,
            number: 37,
        },
        signal: -90,
        was_protected: true,
    };
    for report in [
        Report::Hello([6; 6]),
        Report::Frame(vec![5; 2000], heard),
        Report::Scanned,
        Report::Lost,
    ] {
        let read = read_report(&write_report(&report));
        // They cannot be compared in any other way.
        assert_eq!(format!("{:?}", Some(report)), format!("{read:?}"));
    }
}

#[test]
fn so_does_what_the_card_can_do() {
    for bits in 0..8 {
        assert_eq!(write_skills(read_skills(bits)), bits);
    }
    assert_eq!(read_skills(write_skills(Skills::ALL)), Skills::ALL);
    let all = vec![(Band::Two, vec![1, 2]), (Band::Six, Vec::new())];
    assert_eq!(read_abilities(&write_abilities(&all)), Some(all));
    assert_eq!(read_abilities(&[0, 9, 0, 0, 0]), None);
}
