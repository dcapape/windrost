//! Outside Windows there is no clipboard for the tests: those that need it are left out.

use crate::Result;

pub const COMMAND: &str = "clipboard-station";

fn nothing() -> Result {
    Err("the clipboard of the tests needs Windows".into())
}

pub fn serve(_: &str) -> Result {
    nothing()
}

pub fn start(_: &str) -> Result {
    nothing()
}

pub fn is_started() -> bool {
    false
}

pub fn stop() {}

pub fn copy(_: &str) -> Result {
    nothing()
}

pub fn wait_for(_: &str) -> Result {
    nothing()
}

pub fn copy_image(_: &str) -> Result {
    nothing()
}

pub fn wait_for_image(_: &str) -> Result {
    nothing()
}
