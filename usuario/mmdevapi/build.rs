fn main() {
    println!("cargo:rustc-link-arg-cdylib=--entry=inicio_mmdevapi");
    println!("cargo:rerun-if-changed=build.rs");
}
