//! The program that comes with windrost: it shows the camera and takes a photo.

use crate::{check, wait};
use ordenes::registry::wide;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::ptr::null;
use std::thread;
use std::time::Duration;

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn SendMessageW(window: usize, message: u32, w: usize, l: isize) -> isize;
    fn PostMessageW(window: usize, message: u32, w: usize, l: isize) -> i32;
}

fn photos() -> Vec<PathBuf> {
    let user = std::env::var("USERPROFILE").unwrap_or_default();
    let all = fs::read_dir(format!(r"{user}\Pictures\Camera Roll"));
    let all = all.into_iter().flatten().flatten();
    all.map(|one| one.path()).collect()
}

pub fn check_all() {
    const PHOTO: usize = 1000;
    const COMMAND: u32 = 0x111;
    const CLOSE: u32 = 0x10;
    for photo in photos() {
        let _ = fs::remove_file(photo);
    }
    let mut program = Command::new("camera.exe").spawn().expect("it starts");
    let class = wide("WindrostCamera");
    // SAFETY: the text ends in a null, and the others carry no pointers.
    unsafe {
        let window = || FindWindowW(class.as_ptr(), null());
        check("its window", wait(|| window() != 0), true);
        let window = window();
        // Until it shows the camera, it does nothing.
        let has_photo = || {
            SendMessageW(window, COMMAND, PHOTO, 0);
            !photos().is_empty()
        };
        check("it shows the camera", wait(has_photo), true);
        println!("Mira la cámara.");
        thread::sleep(Duration::from_secs(4));
        let photos = photos();
        check("a photo", photos.len(), 1);
        let data = photos.first().and_then(|one| fs::read(one).ok());
        let data = data.unwrap_or_default();
        check("it is a JPEG", data.starts_with(&[0xFF, 0xD8, 0xFF]), true);
        PostMessageW(window, CLOSE, 0, 0);
    }
    let ended = wait(|| program.try_wait().is_ok_and(|end| end.is_some()));
    check("it closes", ended, true);
}
