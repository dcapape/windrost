fn main() {
    println!("cargo:rustc-link-arg-bins=--entry=inicio");
    println!("cargo:rustc-link-arg-bins=--subsystem=console");
    println!("cargo:rerun-if-changed=build.rs");
}
