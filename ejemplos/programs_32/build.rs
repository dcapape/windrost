//! How it is linked: with the linker that comes with Rust, and without the libraries of Microsoft.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("x86") {
        return;
    }
    for argument in [
        "/ENTRY:start",
        "/SUBSYSTEM:CONSOLE",
        "/NODEFAULTLIB",
        "/SAFESEH:NO",
    ] {
        println!("cargo::rustc-link-arg-bins={argument}");
    }
}
