fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_msvcp140");
    println!("cargo:rerun-if-changed=build.rs");
}
