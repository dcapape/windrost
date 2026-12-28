fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_d2d1");
    println!("cargo:rerun-if-changed=build.rs");
}
