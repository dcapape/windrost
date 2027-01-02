fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_icu");
    println!("cargo:rerun-if-changed=build.rs");
}
