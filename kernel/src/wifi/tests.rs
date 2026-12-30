//! Cards that are plugged in and unplugged while everything else goes on.

use super::{Card, information, is_there, look_around, plug};
use crate::net::Mac;
use crate::scheduler;
use ::wifi::frame::{self, kind};
use ::wifi::station::{self, Action, Heard};
use ::wifi::wire::Report;
use ::wifi::{Band, Channel, EVERYONE};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

#[derive(Default)]
struct Hand {
    is_gone: AtomicBool,
    turns: AtomicU64,
}

struct Fake {
    last: u8,
    /// What it has found and has not said yet.
    found: Vec<Report>,
    hand: Arc<Hand>,
}

impl Card for Fake {
    fn name(&self) -> &'static str {
        "de prueba"
    }

    fn mac(&self) -> Mac {
        [2, 0, 0, 0, 1, self.last]
    }

    fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        [(Band::Two, station::rates(Band::Two).into())].into()
    }

    fn receive(&mut self) -> Vec<Report> {
        self.hand.turns.fetch_add(1, Relaxed);
        core::mem::take(&mut self.found)
    }

    /// It finds two networks in one band and one in the other.
    fn perform(&mut self, action: &Action) {
        if !matches!(action, Action::Scan(_)) {
            return;
        }
        for (last, band, number) in [(1, Band::Two, 6), (2, Band::Five, 36), (3, Band::Two, 11)] {
            let mac = [2, 0, 0, 0, 2, last];
            let body = [&[0; 8][..], &[100, 0, 1, 0], &[0, 1, b'a']].concat();
            let heard = Heard {
                channel: Channel { band, number },
                signal: -50,
                was_protected: false,
            };
            let beacon = frame::management(kind::BEACON, EVERYONE, mac, mac, &body);
            self.found.push(Report::Frame(beacon, heard));
        }
        self.found.push(Report::Scanned);
    }

    fn is_gone(&self) -> bool {
        self.hand.is_gone.load(Relaxed)
    }
}

pub fn unplugging() {
    let until = |done: &dyn Fn() -> bool| {
        for _ in 0..1000 {
            if done() {
                return;
            }
            scheduler::sleep_ms(1);
        }
        panic!("no llega a pasar");
    };
    assert!(!is_there());
    assert_eq!(look_around(), None);
    for last in 1..=5 {
        let new = |last| {
            let hand = Arc::new(Hand::default());
            let card = Fake {
                last,
                found: Vec::new(),
                hand: hand.clone(),
            };
            (Box::new(card), hand)
        };
        let (card, hand) = new(last);
        assert!(plug(card));
        // Only one is used.
        assert!(!plug(new(100).0));
        let now = information();
        assert_eq!((now.is_present, now.mac), (1, [2, 0, 0, 0, 1, last]));
        until(&|| hand.turns.load(Relaxed) >= 3);
        assert_eq!(look_around(), Some([2, 1]));
        hand.is_gone.store(true, Relaxed);
        until(&|| !is_there());
        assert_eq!(information().is_present, 0);
        // Its thread lets go of it.
        until(&|| Arc::strong_count(&hand) == 1);
    }
}
