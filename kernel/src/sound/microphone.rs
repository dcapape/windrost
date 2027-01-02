//! The microphone that does not come in through the sound card, as in many laptops: a driver offers it.

use super::{Frame, RATE};
use crate::sync::Mutex;
use alloc::sync::Arc;

/// Frames that are asked for at once: more than there can be between two rounds.
pub const MOST: usize = RATE as usize / 10;

pub trait Microphone: Send + Sync {
    fn id(&self) -> u64;
    fn start(&self) -> bool;
    fn stop(&self);
    /// Takes what there is since the last time. Returns how many frames.
    fn read(&self, room: &mut [Frame]) -> usize;
}

static OFFERED: Mutex<Option<Arc<dyn Microphone>>> = Mutex::new(None);

pub fn offered() -> Option<Arc<dyn Microphone>> {
    OFFERED.lock().clone()
}

/// Returns false if there is another one.
pub fn offer(new: Arc<dyn Microphone>) -> bool {
    let mut offered = OFFERED.lock();
    let is_free = offered.is_none();
    if is_free {
        *offered = Some(new);
    }
    is_free
}

/// Returns whether it was that one.
pub fn take_away(id: u64) -> bool {
    OFFERED.lock().take_if(|one| one.id() == id).is_some()
}
