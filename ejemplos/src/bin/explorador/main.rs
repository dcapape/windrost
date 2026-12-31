//! Goes through `shlwapi`, `shell32` and `ole32`. With no arguments it must give the same result on
//! Windows and on windrost. It only touches its own folder inside the temporary files folder, which it
//! deletes at the end, and it does not use the clipboard.
//!
//! With `drag`, which is only for windrost, it opens a window and tests what on Windows would bother
//! whoever was in front: dragging with the mouse, the clipboard and the icons. With `view`, the
//! same with the view of a folder, and with `recycle-bin`, what is deleted and the folder windows.

mod api;
mod bin;
mod com;
mod files;
mod items;
#[path = "../../../../usuario/combase/src/lazy.rs"]
mod lazy;
mod paths;
mod view;
mod window;

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("drag") => return window::run(),
        Some("view") => return view::run(),
        Some("recycle-bin") => return bin::run(),
        _ => {}
    }
    // Before anything else: the Windows folders initialize COM on their own.
    com::run();
    paths::run();
    files::run();
    items::run();
}
