//! Made-up screens: what they say of themselves and the reports that they give.

use touch::screen::Screen;
use touch::{Finger, WHOLE};
use usb::hid::parse;

/// A finger of eight bits of flags, its number and its place, of 12 bits in each direction.
const FINGER: &[u8] = &[
    0x05, 0x0D, 0x09, 0x22, 0xA1, 0x02, // Digitizer, finger, logical collection
    0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x01, 0x09, 0x42, 0x81, 0x02, // is touching
    0x09, 0x47, 0x81, 0x02, // is a finger
    0x95, 0x06, 0x81, 0x03, // padding
    0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x09, 0x51, 0x81, 0x02, // its number
    0x05, 0x01, 0x26, 0xFF, 0x0F, 0x75, 0x10, 0x09, 0x30, 0x81, 0x02, // X
    0x09, 0x31, 0x81, 0x02, 0xC0, // Y
];

/// With two fingers in each report, how many there are, and its settings in another collection.
fn modern() -> Vec<u8> {
    let mut all = vec![0x05, 0x0D, 0x09, 0x04, 0xA1, 0x01, 0x85, 0x01];
    all.extend(FINGER);
    all.extend(FINGER);
    all.extend([
        0x05, 0x0D, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x09, 0x54, 0x81, 0x02, // count
        0x85, 0x02, 0x09, 0x55, 0xB1, 0x02, 0xC0, // the most there can be
        0x09, 0x0E, 0xA1, 0x01, 0x85, 0x03, 0x09, 0x23, 0xA1, 0x02, // settings
        0x09, 0x52, 0x09, 0x53, 0x25, 0x0A, 0x95, 0x02, 0xB1, 0x02, 0xC0, 0xC0,
    ]);
    all
}

fn report(fingers: [(u8, u8, u16, u16); 2], count: u8) -> Vec<u8> {
    let mut all = vec![1];
    for (flags, number, x, y) in fingers {
        all.extend([flags, number]);
        all.extend(x.to_le_bytes());
        all.extend(y.to_le_bytes());
    }
    all.push(count);
    all
}

const NO: (u8, u8, u16, u16) = (0, 0, 0, 0);

fn screen() -> Screen {
    Screen::find(&parse(&modern()).unwrap(), 0).unwrap()
}

#[test]
fn says_what_it_needs() {
    let all = parse(&modern()).unwrap();
    assert!(
        Screen::find(&all, 1).is_none(),
        "the settings are not a screen"
    );
    let screen = screen();
    assert_eq!(screen.order, Some(vec![3, 2, 0]));
    assert_eq!(screen.question, Some(vec![2, 0]));
}

#[test]
fn one_and_two_fingers() {
    let mut screen = screen();
    let one = screen.read(&report([(3, 7, 0, 4095), NO], 1)).unwrap();
    let corner = Finger {
        number: 7,
        x: 0,
        y: WHOLE - 1,
    };
    assert_eq!(one, [corner]);
    let two = screen.read(&report([(3, 7, 0, 4095), (3, 8, 4095, 0)], 2));
    assert_eq!(two.unwrap().len(), 2);
    // One of them lifts, and then the other one.
    let left = screen.read(&report([(2, 7, 0, 4095), (3, 8, 4095, 0)], 2));
    assert_eq!(left.unwrap()[0].number, 8);
    assert_eq!(screen.read(&report([(2, 8, 0, 0), NO], 1)), Some(vec![]));
}

#[test]
fn more_fingers_than_fit_in_a_report() {
    let mut screen = screen();
    let first = report([(3, 1, 10, 10), (3, 2, 20, 20)], 3);
    assert_eq!(screen.read(&first), None);
    let rest = screen.read(&report([(3, 3, 30, 30), NO], 0)).unwrap();
    let numbers: Vec<u32> = rest.iter().map(|one| one.number).collect();
    assert_eq!(numbers, [1, 2, 3]);
}

#[test]
fn neither_palms_nor_nonsense() {
    let mut screen = screen();
    // A palm, and one that is outside.
    let strange = report([(1, 1, 10, 10), (3, 2, 5000, 10)], 2);
    assert_eq!(screen.read(&strange), Some(vec![]));
    assert_eq!(screen.read(&[]), None);
    assert_eq!(screen.read(&[1, 3]), None, "cut short");
    let mut other = report([(3, 1, 10, 10), NO], 1);
    other[0] = 9;
    assert_eq!(screen.read(&other), None, "the number of another report");
    // It says that there are more than can be: it waits for them, and the next one starts again.
    assert_eq!(screen.read(&report([(3, 1, 1, 1), NO], 200)), None);
    assert_eq!(
        screen.read(&report([(3, 1, 1, 1), NO], 1)).unwrap().len(),
        1
    );
}

#[test]
fn an_old_one_with_a_single_finger() {
    let old = [
        0x05, 0x0D, 0x09, 0x04, 0xA1, 0x01, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x01, 0x09,
        0x42, 0x81, 0x02, 0x95, 0x07, 0x81, 0x03, 0x05, 0x01, 0x26, 0xE8, 0x03, 0x75, 0x10, 0x95,
        0x01, 0x09, 0x30, 0x81, 0x02, 0x09, 0x31, 0x81, 0x02, 0xC0,
    ];
    let mut screen = Screen::find(&parse(&old).unwrap(), 0).unwrap();
    assert_eq!((&screen.order, &screen.question), (&None, &None));
    let finger = screen.read(&[0, 1, 0xF4, 1, 0, 0]).unwrap()[0];
    assert_eq!(
        finger.on((1000, 1000), 0),
        Finger {
            number: 0,
            x: 500,
            y: 0
        }
    );
    assert_eq!(screen.read(&[0, 0, 0xF4, 1, 0, 0]), Some(vec![]));
}

/// VirtualBox counts up to 32767, and rounds down.
#[test]
fn every_pixel_comes_back() {
    let one = [
        0x05, 0x0D, 0x09, 0x04, 0xA1, 0x01, 0x15, 0x00, 0x25, 0x01, 0x75, 0x08, 0x95, 0x01, 0x09,
        0x42, 0x81, 0x02, 0x05, 0x01, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x09, 0x30, 0x81, 0x02, 0x09,
        0x31, 0x81, 0x02, 0xC0,
    ];
    let mut screen = Screen::find(&parse(&one).unwrap(), 0).unwrap();
    for (width, height) in [(1024i32, 768), (1920, 1080), (3840, 2160)] {
        for x in 0..width {
            let y = x % height;
            let [(a, b), (c, d)] = [(x, width), (y, height)].map(|(at, size)| {
                let [low, high, ..] = (at * 32767 / size).to_le_bytes();
                (low, high)
            });
            let finger = screen.read(&[0, 1, a, b, c, d]).unwrap()[0].on((width, height), 0);
            assert_eq!((finger.x, finger.y), (x, y));
        }
    }
}

#[test]
fn a_touchpad_is_not_a_screen() {
    let mut pad = modern();
    pad[3] = 0x05;
    assert!(Screen::find(&parse(&pad).unwrap(), 0).is_none());
}

#[test]
fn turned() {
    let finger = Finger {
        number: 0,
        x: 0,
        y: 0,
    };
    let places = [0, 1, 2, 3].map(|turn| finger.on((100, 50), turn));
    let places = places.map(|one| (one.x, one.y));
    assert_eq!(places, [(0, 0), (99, 0), (99, 49), (0, 49)]);
}
