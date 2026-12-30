//! Cards that are plugged in and unplugged while everything else goes on.

use super::{Card, information, is_there, plug};
use crate::net::Mac;
use crate::scheduler;
use ::wifi::Band;
use ::wifi::station::{self, Action};
use ::wifi::wire::Report;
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
        Vec::new()
    }

    fn perform(&mut self, _: &Action) {}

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
    for last in 1..=5 {
        let new = |last| {
            let hand = Arc::new(Hand::default());
            let card = Fake {
                last,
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
        hand.is_gone.store(true, Relaxed);
        until(&|| !is_there());
        assert_eq!(information().is_present, 0);
        // Its thread lets go of it.
        until(&|| Arc::strong_count(&hand) == 1);
    }
}
