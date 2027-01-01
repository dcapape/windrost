//! Images that the card shows without anybody copying them: those of a window that covers the whole
//! screen, when the screen is of the driver of the card. As soon as anything else has to be seen, the
//! windows are composed again.

use crate::process::UserThread;
use crate::sync::Mutex;
use crate::{desktop, println, radeon, window};
use comun::nt::Status;
use comun::window::Rect;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

/// The window whose image is being shown, or zero. It is held while the card is told, so it goes before
/// the lock of the windows, and after that of the screen.
static SHOWN: Mutex<u32> = Mutex::new(0);
/// The same one, for those who cannot wait.
static WINDOW: AtomicU32 = AtomicU32::new(0);
/// Its program has drawn in some other way.
static IS_OLD: AtomicBool = AtomicBool::new(false);

/// Shows what the program has at that address, until it shows something else. With no address, it only
/// says whether an image of that size could be shown.
pub fn show(
    thread: &UserThread,
    handle: u32,
    address: u64,
    pitch: u32,
    (width, height): (u32, u32),
) -> Result<(), Status> {
    static SAID: AtomicBool = AtomicBool::new(false);
    let mut shown = SHOWN.lock();
    if !radeon::has_screen() || !window::is_screen_size(width, height) {
        return Err(Status::NOT_SUPPORTED);
    }
    if address == 0 {
        return Ok(());
    }
    let (start, memory) = {
        let space = thread.process.space.lock();
        space.device_at(address).ok_or(Status::INVALID_PARAMETER)?
    };
    let picture = memory.object().ok_or(Status::INVALID_PARAMETER)?;
    if !window::is_alone(handle, Some(thread.process.id)) {
        return Err(Status::NOT_SUPPORTED);
    }
    let error = radeon::show_picture(picture, address - start, (width, height), pitch);
    if !SAID.swap(true, Relaxed) {
        match error {
            0 => println!("Radeon: una ventana se enseña sin copiarla"),
            _ => println!("Radeon: una ventana no se puede enseñar sin copiarla: {error}"),
        }
    }
    if error != 0 {
        return Err(Status::NOT_SUPPORTED);
    }
    IS_OLD.store(false, Relaxed);
    WINDOW.store(handle, Relaxed);
    *shown = handle;
    Ok(())
}

/// The program has drawn in the window as usual.
pub fn drawn(handle: u32) {
    if WINDOW.load(Relaxed) == handle {
        IS_OLD.store(true, Relaxed);
    }
}

/// Whether what changes in the windows does not matter, because none of it is seen. If it is, the screen
/// shows again what is composed.
pub fn covers_all() -> bool {
    let mut shown = SHOWN.lock();
    if *shown == 0 {
        return false;
    }
    if !IS_OLD.load(Relaxed) && window::is_alone(*shown, None) {
        return true;
    }
    stop(&mut shown);
    false
}

fn stop(shown: &mut u32) {
    if *shown != 0 {
        *shown = 0;
        WINDOW.store(0, Relaxed);
        if radeon::show_windows() != 0 {
            println!("Radeon: la pantalla no vuelve a las ventanas");
        }
        desktop::damage(Rect::sized(0, 0, i32::MAX, i32::MAX));
    }
}

/// Does something with the screen showing what is composed, and nobody changing it.
pub fn without<T>(action: impl FnOnce() -> T) -> T {
    let mut shown = SHOWN.lock();
    stop(&mut shown);
    action()
}
