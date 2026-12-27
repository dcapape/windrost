fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_dwrite");
    println!("cargo:rerun-if-changed=build.rs");
}
