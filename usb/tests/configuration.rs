//! The descriptor of a configuration, with made-up devices.

use usb::configuration::{Function, Way, functions, part, settings, size};

fn interface(number: u8, other: u8, class: [u8; 3], points: &[[u8; 5]]) -> Vec<u8> {
    let [a, b, c] = class;
    let mut all = vec![9, 4, number, other, points.len() as u8, a, b, c, 0];
    for [address, way, low, high, interval] in points {
        all.extend([7, 5, *address, *way, *low, *high, *interval]);
    }
    all
}

/// A serial port with two interfaces, and another one with two ways of working.
fn composite() -> Vec<u8> {
    let mut all = vec![9, 2, 0, 0, 3, 1, 0, 0x80, 50];
    all.extend([8, 11, 0, 2, 2, 2, 1, 0]);
    all.extend(interface(0, 0, [2, 2, 1], &[[0x83, 3, 8, 0, 10]]));
    all.extend([5, 0x24, 0, 0x10, 1]);
    all.extend(interface(
        1,
        0,
        [10, 0, 0],
        &[[0x81, 2, 64, 0, 0], [0x02, 2, 64, 0, 0]],
    ));
    all.extend(interface(2, 0, [0xFF, 1, 2], &[]));
    all.extend(interface(2, 1, [0xFF, 1, 2], &[[0x84, 1, 0xFF, 0x13, 1]]));
    let size = (all.len() as u16).to_le_bytes();
    all[2..4].copy_from_slice(&size);
    all
}

#[test]
fn reads_the_settings() {
    let all = settings(&composite());
    let names: Vec<_> = all.iter().map(|one| (one.interface, one.number)).collect();
    assert_eq!(names, [(0, 0), (1, 0), (2, 0), (2, 1)]);
    assert_eq!(all[1].points.len(), 2);
    assert!(all[1].points[0].is_in() && !all[1].points[1].is_in());
    let last = all[3].points[0];
    assert_eq!((last.way, last.size()), (Way::Isochronous, 0x3FF));
}

#[test]
fn groups_what_goes_together() {
    let serial = Function {
        first: 0,
        count: 2,
        class: [2, 2, 1],
    };
    let other = Function {
        first: 2,
        count: 1,
        class: [0xFF, 1, 2],
    };
    assert_eq!(functions(&composite()), [serial, other]);
    let own = part(&composite(), &serial);
    assert_eq!(size(&own), Some(own.len()));
    assert_eq!((own[4], settings(&own).len()), (2, 2));
    // What goes after an interface is of that interface.
    assert!(own.windows(2).any(|two| two == [5, 0x24]));
    let own = part(&composite(), &other);
    assert_eq!((own[4], size(&own)), (1, Some(9 + 9 + 9 + 7)));
}

#[test]
fn survives_nonsense() {
    for cut in 0..composite().len() {
        let all = composite()[..cut].to_vec();
        settings(&all);
        for one in functions(&all) {
            part(&all, &one);
        }
    }
    assert!(settings(&[0, 4, 1]).is_empty());
    assert_eq!(size(&[9, 4, 1, 0]), None);
}
