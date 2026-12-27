fn main() {
    println!("cargo:rustc-link-arg-bins=--entry=inicio");
    println!("cargo:rustc-link-arg-bins=--subsystem=windows");
    println!("cargo:rerun-if-changed=build.rs");
}
