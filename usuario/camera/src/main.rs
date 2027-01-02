//! `camera.exe`: what a camera sees, and photos of it. It only uses the camera while its window is seen.

#![windows_subsystem = "windows"]

// They are shared with the registry editor and the firewall, which use other parts of them.
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
#[allow(dead_code)]
#[path = "../../firewall/src/paint.rs"]
mod paint;
mod photo;
mod view;
mod window;

ordenes::manifest!("manifest.xml");

fn title() -> &'static str {
    ordenes::either!("Cámara", "Camera")
}

fn main() {
    ordenes::language::follow_user();
    window::run();
}
