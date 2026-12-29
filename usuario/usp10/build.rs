fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_usp10");
    println!("cargo:rerun-if-changed=build.rs");
}
