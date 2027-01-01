fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=DriverEntry");
    println!("cargo:rustc-link-arg-cdylib=--subsystem=native");
    println!("cargo:rerun-if-changed=build.rs");
}
