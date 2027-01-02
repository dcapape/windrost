//! What is done with the fingers, and what the programs see.

use touch::Finger;
use touch::gestures::{Action, Button, Gestures, Style};

use Action::*;
use Button::*;

fn on(number: u32, x: i32, y: i32) -> Finger {
    Finger { number, x, y }
}

fn click(x: i32, y: i32, button: Button) -> Vec<Action> {
    vec![Move(x, y), Press(button), Release(button)]
}

#[test]
fn a_tap_and_a_double_one() {
    let mut all = Gestures::new();
    assert!(all.touch(&[on(1, 100, 100)], 0).is_empty());
    // It trembles.
    assert!(all.touch(&[on(1, 103, 98)], 40).is_empty());
    assert_eq!(all.touch(&[], 80), click(100, 100, Left));
    all.touch(&[on(2, 110, 95)], 200);
    assert_eq!(all.touch(&[], 260), click(100, 100, Left));
    // Far, or late, it is another one.
    all.touch(&[on(3, 110, 95)], 300);
    assert_eq!(all.touch(&[], 360), click(110, 95, Left));
    all.touch(&[on(4, 300, 95)], 400);
    assert_eq!(all.touch(&[], 460), click(300, 95, Left));
}

#[test]
fn dragging() {
    let mut all = Gestures::new();
    all.touch(&[on(1, 100, 100)], 0);
    let start = all.touch(&[on(1, 130, 100)], 20);
    assert_eq!(start, [Move(100, 100), Press(Left), Move(130, 100)]);
    assert_eq!(all.touch(&[on(1, 200, 150)], 40), [Move(200, 150)]);
    // Another one does not disturb.
    let both = all.touch(&[on(1, 210, 150), on(2, 5, 5)], 60);
    assert_eq!(both, [Move(210, 150)]);
    assert_eq!(all.touch(&[on(2, 5, 5)], 80), [Release(Left)]);
    assert!(all.touch(&[on(2, 50, 50)], 100).is_empty());
    assert!(all.touch(&[], 120).is_empty());
    assert!(all.is_idle());
}

#[test]
fn held() {
    let mut all = Gestures::new();
    all.touch(&[on(1, 100, 100)], 1000);
    assert_eq!(all.due(), Some(1600));
    assert!(all.tick(1599).is_empty());
    assert_eq!(all.tick(1600), click(100, 100, Right));
    assert_eq!(all.due(), None);
    assert!(all.touch(&[on(1, 200, 100)], 1700).is_empty());
    assert!(all.touch(&[], 1800).is_empty());
    // Whoever does not want it has a long tap.
    all.set_style(Style::NoHold);
    all.touch(&[on(1, 100, 100)], 2000);
    assert_eq!(all.due(), None);
    assert_eq!(all.touch(&[], 9000), click(100, 100, Left));
}

#[test]
fn two_fingers_scroll() {
    let mut all = Gestures::new();
    all.touch(&[on(1, 100, 100)], 0);
    assert!(
        all.touch(&[on(1, 100, 100), on(2, 200, 100)], 10)
            .is_empty()
    );
    let mut turned = 0;
    for step in 1..=20 {
        let y = 100 + step * 8;
        for action in all.touch(&[on(1, 100, y), on(2, 200, y)], 10 + step as u64) {
            match action {
                Move(x, y) => assert_eq!((x, y), (150, 100)),
                Wheel(by) => turned += by,
                other => panic!("{other:?}"),
            }
        }
    }
    // 160 pixels downwards, which are ten lines: what is above comes into view.
    assert_eq!(turned, 400);
    assert!(all.touch(&[on(1, 100, 260)], 50).is_empty());
    assert!(all.touch(&[], 60).is_empty());
}

#[test]
fn two_fingers_zoom_and_tap() {
    let mut all = Gestures::new();
    all.touch(&[on(1, 100, 100), on(2, 200, 100)], 0);
    let out = all.touch(&[on(1, 60, 100), on(2, 240, 100)], 20);
    assert_eq!(out, [Move(150, 100), Zoom(120)]);
    all.touch(&[], 40);
    all.touch(&[on(1, 100, 100), on(2, 200, 100)], 1000);
    assert_eq!(all.touch(&[on(2, 200, 100)], 1100), click(150, 100, Right));
    assert!(all.touch(&[], 1110).is_empty());
}

#[test]
fn typing_with_two_hands() {
    let mut all = Gestures::new();
    all.set_style(Style::Direct);
    let press = |x, y| vec![Move(x, y), Press(Left)];
    assert_eq!(all.touch(&[on(1, 10, 10)], 0), press(10, 10));
    // The second one arrives before the first one lifts.
    let second = all.touch(&[on(1, 10, 10), on(2, 90, 10)], 30);
    assert_eq!(second, [Release(Left), Move(90, 10), Press(Left)]);
    assert_eq!(all.touch(&[on(2, 90, 10)], 50), [Move(90, 10)]);
    assert_eq!(all.touch(&[], 70), [Release(Left)]);
    assert!(all.is_idle());
    // The last one lifts first, and presses again while the other one rests.
    all.touch(&[on(1, 10, 10)], 100);
    all.touch(&[on(1, 10, 10), on(2, 90, 10)], 110);
    assert_eq!(all.touch(&[on(1, 10, 10)], 120), [Release(Left)]);
    let again = all.touch(&[on(1, 10, 10), on(2, 95, 10)], 130);
    assert_eq!(again, press(95, 10));
    assert_eq!(all.touch(&[], 140), [Release(Left)]);
}

/// Whatever happens, what is pressed is released.
#[test]
fn nothing_stays_pressed() {
    let mut seed = 7u32;
    let mut next = |most: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % most
    };
    let mut all = Gestures::new();
    let (mut pressed, mut now) = (Vec::new(), 0);
    for _ in 0..50_000 {
        now += u64::from(next(300));
        let count = next(4) as usize;
        let mut fingers: Vec<Finger> = Vec::new();
        for _ in 0..count {
            let one = on(next(5), next(800) as i32, next(600) as i32);
            if fingers.iter().all(|other| other.number != one.number) {
                fingers.push(one);
            }
        }
        if all.is_idle() {
            all.set_style([Style::Usual, Style::NoHold, Style::Direct][next(3) as usize]);
        }
        for action in all.touch(&fingers, now) {
            match action {
                Press(button) => {
                    assert!(!pressed.contains(&button));
                    pressed.push(button);
                }
                Release(button) => {
                    let at = pressed.iter().position(|one| *one == button);
                    pressed.remove(at.expect("it was pressed"));
                }
                _ => {}
            }
        }
        if fingers.is_empty() {
            assert!(pressed.is_empty() && all.is_idle());
        }
    }
}
