//! The two events by which programs know how much memory is left, as the `LowMemoryCondition` and the
//! `HighMemoryCondition` of Windows: it is scarce while the page file is being used to make room, and
//! there is plenty from three times that on. What the cache of the disk has counts as free.

use super::{frames, swap};
use crate::scheduler;
use crate::sync::Mutex;
use crate::wait::Event;
use alloc::sync::Arc;
use comun::nt::Status;

const PLENTY: usize = 3 * swap::ENOUGH;

/// When there is little, and when there is plenty.
type Events = [Arc<Event>; 2];

static EVENTS: Mutex<Option<Events>> = Mutex::new(None);

fn update(events: &Events) {
    let free = frames::stats().0;
    for (event, is_so) in events.iter().zip([free < swap::ENOUGH, free > PLENTY]) {
        event.set(is_so);
    }
}

/// Nobody looks at it until somebody asks for one of them: 0 for when there is little, and 1 for when
/// there is plenty.
pub fn event(kind: u64) -> Result<Arc<Event>, Status> {
    const EVERY_MS: u64 = 250;
    let mut guard = EVENTS.lock();
    if guard.is_none() {
        let events: Events = [(); 2].map(|()| Arc::new(Event::new(true, false)));
        update(&events);
        let own = events.clone();
        let watch = move || loop {
            scheduler::sleep_ms(EVERY_MS);
            update(&own);
        };
        scheduler::spawn("memoria", scheduler::NORMAL, watch).map_err(|_| Status::NO_MEMORY)?;
        *guard = Some(events);
    }
    let events = guard.as_ref().ok_or(Status::NO_MEMORY)?;
    let event = events.get(kind as usize);
    event.cloned().ok_or(Status::INVALID_PARAMETER)
}
